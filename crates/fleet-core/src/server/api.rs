//! The HTTP API, every route behind the bearer token, gzip when the client accepts it:
//!
//! ```text
//! GET  /v1/health   -> Health
//! GET  /v1/meta, /v1/agents, /v1/panes, /v1/worktrees, /v1/reviews, /v1/machines, /v1/tasks,
//!      /v1/workspaces, /v1/terminals, /v1/projects
//!                   -> one list of the last snapshot (see `crate::lists`), with an ETag;
//!                      304 when `If-None-Match` matches
//! GET  /v1/reviews/{key} -> ReviewDetail of one MR/PR (`gitlab:group/project!514`), fetched
//!                      from the forge on demand and cached
//! GET  /v1/events   -> text/event-stream: `event: changed` per tick with the lists whose
//!                      ETag changed, `: ping` every 15 s. Holding it open = attached.
//! POST /v1/persist  -> 204: turn exit-unattached off (what detach does)
//! POST /v1/refresh  -> 202: body {"reviews": bool, "machines": bool} (both optional): drop
//!                      those caches and tick now; the result arrives as the next event
//! GET  /v1/openapi.json -> the OpenAPI document of every route (no token)
//! ```
//!
//! Lists take `project`, `status`, `machine`, `task` and `q` (`crate::filter`). Writes are in
//! [`super::ops`]. Errors are `application/problem+json`.

use super::{Event, State};
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path as AxPath, Query, State as AxState};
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
    let mut r = Router::new()
        .route("/v1/health", get(health))
        .route("/v1/events", get(events))
        .route("/v1/persist", post(persist))
        .route("/v1/refresh", post(refresh))
        .route("/v1/reviews/{*key}", get(review_detail))
        .route("/v1/openapi.json", get(openapi));
    for name in crate::lists::RESOURCES {
        r = r.route(
            &format!("/v1/{name}"),
            get(
                move |st: AxState<Arc<State>>,
                      h: HeaderMap,
                      q: Result<Query<crate::filter::ListQuery>, QueryRejection>| {
                    list(st, h, q, name)
                },
            ),
        );
    }
    r.merge(super::ops::routes())
        .layer(middleware::from_fn_with_state(state.clone(), auth))
        // Server-Sent Events are never compressed (tower-http skips text/event-stream).
        .layer(tower_http::compression::CompressionLayer::new())
        .with_state(state)
}

/// `GET /v1/openapi.json`: the API's contract (no data, so no token).
async fn openapi() -> Response {
    (
        [(header::CONTENT_TYPE, "application/json")],
        super::openapi::pretty(),
    )
        .into_response()
}

async fn auth(
    AxState(st): AxState<Arc<State>>,
    headers: HeaderMap,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    if req.uri().path() == "/v1/openapi.json" {
        return next.run(req).await;
    }
    let ok = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.trim() == st.token)
        .unwrap_or(false);
    if !ok {
        return problem(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            format!(
                "missing or wrong token; the server's token is in {}",
                super::discovery::token_path().display()
            ),
        );
    }
    st.served.fetch_add(1, Ordering::Relaxed);
    next.run(req).await
}

async fn health(AxState(st): AxState<Arc<State>>) -> Json<super::Health> {
    Json(st.health())
}

/// An error as `application/problem+json` (RFC 9457). `error` repeats `detail` for clients of
/// 0.4, which read that field.
pub fn problem(status: StatusCode, title: &str, detail: impl Into<String>) -> Response {
    let detail = detail.into();
    (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        Json(serde_json::json!({
            "type": "about:blank",
            "title": title,
            "status": status.as_u16(),
            "detail": detail,
            "error": detail,
        })),
    )
        .into_response()
}

/// One list of the last snapshot, filtered by the query (spec: server, "Filtered lists").
/// Right after start there is none yet: wait for the first tick (bounded).
async fn list(
    AxState(st): AxState<Arc<State>>,
    headers: HeaderMap,
    query: Result<Query<crate::filter::ListQuery>, QueryRejection>,
    name: &'static str,
) -> Response {
    let query = match query {
        Ok(Query(q)) => q,
        Err(e) => return problem(StatusCode::BAD_REQUEST, "bad query", e.body_text()),
    };
    let mut rx = st.published.subscribe();
    let waited = tokio::time::timeout(Duration::from_secs(60), rx.wait_for(|v| v.is_some())).await;
    let p = match waited {
        Ok(Ok(v)) => match v.as_ref() {
            Some(p) => p.clone(),
            None => return no_snapshot(),
        },
        _ => return no_snapshot(),
    };
    let Some((_, etag, body)) = p.get(name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let (etag, body) = if query.is_empty() {
        (etag.clone(), body.clone())
    } else {
        let cx = crate::filter::Context::of(&st.engine().config);
        match crate::filter::body(&p.data, name, &query, &cx) {
            Ok(b) => (super::etag(&b), Bytes::from(b)),
            Err(e) => return problem(StatusCode::BAD_REQUEST, "bad filter", e),
        }
    };
    let matches = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == etag));
    if matches {
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response();
    }
    (
        [
            (header::CONTENT_TYPE, "application/json".to_string()),
            (header::ETAG, etag),
        ],
        body,
    )
        .into_response()
}

/// `GET /v1/reviews/{key}`: one MR/PR in detail, from the forge (cached).
async fn review_detail(AxState(st): AxState<Arc<State>>, AxPath(key): AxPath<String>) -> Response {
    let err = |code: StatusCode, msg: String| problem(code, "review", msg);
    let Some((source, id)) = key.rsplit_once('!') else {
        return err(StatusCode::NOT_FOUND, format!("no review {key}"));
    };
    let Ok(id) = id.parse::<u64>() else {
        return err(StatusCode::NOT_FOUND, format!("no review {key}"));
    };
    let engine = st.engine();
    let cfg = &engine.config;
    let ttl = Duration::from_secs(cfg.defaults.review_ttl_secs.max(1));
    if let Some(d) = st.review_details.get(&key, ttl) {
        return Json(d.as_ref().clone()).into_response();
    }
    let Some(adapter) = engine.review_adapter(source) else {
        return err(StatusCode::NOT_FOUND, format!("no review {key}"));
    };
    match adapter.detail(id).await {
        Ok(d) => {
            let d = Arc::new(d);
            st.review_details
                .put(&key, d.clone(), cfg.server.review_detail_cache);
            Json(d.as_ref().clone()).into_response()
        }
        Err(e) => err(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

fn no_snapshot() -> Response {
    problem(
        StatusCode::SERVICE_UNAVAILABLE,
        "no snapshot yet",
        "the server has not finished its first snapshot",
    )
}

/// The `data` of one `changed` event. A lagged client missed ticks, and with them which lists
/// changed: it is told every list changed (with its ETags, an unchanged list costs a 304).
pub fn changed_payload(
    r: Result<Event, tokio_stream::wrappers::errors::BroadcastStreamRecvError>,
) -> serde_json::Value {
    match r {
        Ok(Event::Changed {
            taken_at,
            resources,
        }) => serde_json::json!({ "taken_at": taken_at, "resources": resources }),
        Err(_) => serde_json::json!({
            "taken_at": null,
            "resources": crate::lists::RESOURCES,
        }),
    }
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
        let v = changed_payload(r);
        Some(Ok(SseEvent::default().event("changed").data(v.to_string())))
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
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Refresh {
    /// Ask the forge again (the TUI's `R`).
    pub reviews: bool,
    /// List the machines again (after a machine action).
    pub machines: bool,
}

/// Answers at once; the caches are refreshed and a tick runs in the background, and clients
/// see the result as the next `changed` event. An empty or unparsable body = no cache.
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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_stream::wrappers::errors::BroadcastStreamRecvError;

    #[test]
    fn a_lagged_client_is_told_every_list_changed() {
        let v = changed_payload(Err(BroadcastStreamRecvError::Lagged(3)));
        assert_eq!(
            v["resources"],
            serde_json::json!(crate::lists::RESOURCES.to_vec())
        );
        let v = changed_payload(Ok(Event::Changed {
            taken_at: None,
            resources: vec!["agents".into()],
        }));
        assert_eq!(v["resources"], serde_json::json!(["agents"]));
    }
}
