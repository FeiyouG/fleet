//! The HTTP API. Four routes, all behind the bearer token:
//!
//! ```text
//! GET  /v1/health   -> Health
//! GET  /v1/fleet    -> Fleet (the last snapshot; identical to `fleet status --json`)
//! GET  /v1/events   -> text/event-stream: `event: snapshot` per tick, `: ping` every 15 s.
//!                      Holding it open = attached.
//! POST /v1/persist  -> 204: turn exit-unattached off (what detach does)
//! POST /v1/refresh  -> 202: body {"reviews": bool, "machines": bool} (both optional): drop
//!                      those caches and tick now; the result arrives as the next event
//! ```

use super::{Event, State};
use axum::extract::State as AxState;
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use futures::Stream;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

pub fn router(state: Arc<State>) -> Router {
    Router::new()
        .route("/v1/health", get(health))
        .route("/v1/fleet", get(fleet))
        .route("/v1/events", get(events))
        .route("/v1/persist", post(persist))
        .route("/v1/refresh", post(refresh))
        .layer(middleware::from_fn_with_state(state.clone(), auth))
        .with_state(state)
}

async fn auth(
    AxState(st): AxState<Arc<State>>,
    headers: HeaderMap,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    let ok = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.trim() == st.token)
        .unwrap_or(false);
    if !ok {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": format!(
                    "missing or wrong token; the server's token is in {}",
                    super::discovery::token_path().display()
                )
            })),
        )
            .into_response();
    }
    st.served.fetch_add(1, Ordering::Relaxed);
    next.run(req).await
}

async fn health(AxState(st): AxState<Arc<State>>) -> Json<super::Health> {
    Json(st.health())
}

/// The last snapshot. Right after start there is none yet: wait for the first tick (bounded).
async fn fleet(AxState(st): AxState<Arc<State>>) -> Response {
    let mut rx = st.latest.subscribe();
    let waited = tokio::time::timeout(Duration::from_secs(60), rx.wait_for(|v| v.is_some())).await;
    match waited {
        Ok(Ok(v)) => match v.as_ref() {
            Some(f) => Json(f.as_ref().clone()).into_response(),
            None => no_snapshot(),
        },
        _ => no_snapshot(),
    }
}

fn no_snapshot() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(serde_json::json!({ "error": "no snapshot yet" })),
    )
        .into_response()
}

/// Decrements the attached count when the stream is dropped (client gone).
struct Attached(Arc<State>);

impl Drop for Attached {
    fn drop(&mut self) {
        self.0.detach();
    }
}

async fn events(
    AxState(st): AxState<Arc<State>>,
) -> Sse<impl Stream<Item = Result<SseEvent, std::convert::Infallible>>> {
    st.attach();
    let guard = Attached(st.clone());
    let rx = st.events.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(move |r| {
        // Keep the guard alive for as long as the stream is.
        let _g = &guard;
        match r {
            Ok(Event::Snapshot { taken_at }) => Some(Ok(SseEvent::default()
                .event("snapshot")
                .data(serde_json::json!({ "taken_at": taken_at }).to_string()))),
            // Lagged: the client missed ticks; the next one tells it to pull again.
            Err(_) => None,
        }
    });
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    )
}

async fn persist(AxState(st): AxState<Arc<State>>) -> StatusCode {
    st.persist.store(true, Ordering::Relaxed);
    tracing::info!("persist: exit-unattached off");
    StatusCode::NO_CONTENT
}

/// `POST /v1/refresh`: which caches to drop before the tick it triggers.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct Refresh {
    /// Ask the forge again (the TUI's `R`).
    pub reviews: bool,
    /// List the machines again (after a machine action).
    pub machines: bool,
}

/// Answers at once; the caches are refreshed and a tick runs in the background, and clients
/// see the result as the next `snapshot` event. An empty or unparsable body = no cache.
async fn refresh(AxState(st): AxState<Arc<State>>, body: Bytes) -> StatusCode {
    let r: Refresh = serde_json::from_slice(&body).unwrap_or_default();
    tokio::spawn(async move {
        let engine = st.engine();
        if r.machines {
            engine.refresh_machines().await;
        }
        if r.reviews {
            // Awaits the forge, so the tick below already carries the new list.
            engine.refresh_reviews().await;
        }
        st.wake.notify_one();
    });
    StatusCode::ACCEPTED
}
