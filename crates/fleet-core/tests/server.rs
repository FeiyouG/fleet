//! The fleet server end to end inside one process: bind, token, health, fleet, events,
//! second instance refused, exit-unattached, persist. One test so the shared
//! `FLEET_DATA_DIR` is set once; the snapshot runs against this machine read-only (no
//! projects configured, so no git; `tmux list-panes` and the process table are reads).

use fleet_core::server::{self, client, discovery, Event, StartedBy};
use fleet_core::Config;
use futures::StreamExt;
use std::time::Duration;
use tokio::time::timeout;

fn test_config() -> Config {
    config_ticking_every(1)
}

fn config_ticking_every(secs: u64) -> Config {
    Config::from_lua(
        &format!(
            r#"return {{
            defaults = {{ agent = "opencode", refresh_secs = {secs} }},
            agents = {{ opencode = {{ harness = "opencode" }} }},
            server = {{ unattached_refresh_secs = {secs} }},
        }}"#
        ),
        "test.lua",
    )
    .expect("test config")
}

fn opts(exit_unattached: Option<Duration>) -> server::Opts {
    server::Opts {
        bind: "127.0.0.1:0".parse().unwrap(),
        exit_unattached,
        started_by: StartedBy::Tui { pid: 1 },
        verbose: false,
    }
}

async fn wait_for_discovery() -> discovery::Discovery {
    for _ in 0..50 {
        if let Some(d) = discovery::read() {
            return d;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("server.json never appeared");
}

#[tokio::test]
async fn server_lifecycle() {
    let data = tempfile::tempdir().unwrap();
    std::env::set_var("FLEET_DATA_DIR", data.path());
    std::env::remove_var("FLEET_SERVER");
    std::env::remove_var("FLEET_SERVER_TOKEN");

    // No server yet: absent, not an error.
    assert!(matches!(client::probe(None).await, client::Probe::Absent));

    // 1. A forked-style server with exit-unattached 1 s.
    let run = tokio::spawn(server::run(
        test_config(),
        opts(Some(Duration::from_secs(1))),
    ));
    let d = wait_for_discovery().await;
    assert_eq!(d.version, server::VERSION);
    assert!(d.url.starts_with("http://127.0.0.1:"));
    let token = std::fs::read_to_string(discovery::token_path()).unwrap();
    assert_eq!(token.trim().len(), 64, "32 random bytes as hex");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(discovery::token_path())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // Without the token: 401 with a JSON error naming the token file.
    let raw = reqwest::Client::new();
    let r = raw
        .get(format!("{}/v1/health", d.url))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    let body: serde_json::Value = r.json().await.unwrap();
    assert!(body["error"].as_str().unwrap().contains("server.token"));

    // With it: health, then the snapshot (waits for the first tick).
    let c = match client::probe(None).await {
        client::Probe::Ok(c) => c,
        other => panic!("expected a usable server, got {other:?}"),
    };
    let h = c.health().await.unwrap();
    assert_eq!(h.pid, std::process::id());
    assert_eq!(h.exit_unattached_secs, Some(1));
    assert!(!h.persist);
    let f = timeout(Duration::from_secs(30), c.fleet())
        .await
        .unwrap()
        .unwrap();
    assert!(f.taken_at.is_some());
    let h = c.health().await.unwrap();
    assert!(h.last_snapshot_ms.is_some());
    assert!(h.served_requests >= 3);

    // Attaching: one snapshot event within refresh_secs + 1.
    let mut ev = c.events().await.unwrap();
    let first = timeout(Duration::from_secs(5), ev.next()).await.unwrap();
    assert!(matches!(first, Some(Event::Snapshot { .. })));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(c.health().await.unwrap().attached, 1);

    // A second server on the same address is refused and names the running one.
    let bound: std::net::SocketAddr = d.url.trim_start_matches("http://").parse().unwrap();
    let second = server::run(
        test_config(),
        server::Opts {
            bind: bound,
            exit_unattached: None,
            started_by: StartedBy::Hand,
            verbose: false,
        },
    )
    .await;
    let msg = format!("{:#}", second.unwrap_err());
    assert!(msg.contains("already running"), "{msg}");
    assert!(msg.contains("fleet server kill"), "{msg}");

    // 2. Drop the stream: the last client is gone, the server exits after ~1 s and removes
    // its discovery file.
    drop(ev);
    let done = timeout(Duration::from_secs(6), run).await;
    assert!(
        done.is_ok(),
        "server did not exit after its last client left"
    );
    assert!(
        discovery::read().is_none(),
        "server.json should be removed on exit"
    );
    assert!(matches!(client::probe(None).await, client::Probe::Absent));

    // 3. Same again, but detach (persist) before leaving: the server stays.
    let run = tokio::spawn(server::run(
        test_config(),
        opts(Some(Duration::from_secs(1))),
    ));
    let d = wait_for_discovery().await;
    let c = match client::probe(None).await {
        client::Probe::Ok(c) => c,
        other => panic!("expected a usable server, got {other:?}"),
    };
    let ev = c.events().await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    c.persist().await.unwrap();
    assert!(c.health().await.unwrap().persist);
    drop(ev);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(
        !run.is_finished(),
        "a persisted server must outlive its clients"
    );
    assert_eq!(discovery::read().map(|x| x.url), Some(d.url));
    run.abort();

    // 4. A stale discovery file (nothing listening) reads as absent.
    discovery::write(&discovery::Discovery {
        url: "http://127.0.0.1:1".into(),
        pid: 1,
        version: server::VERSION.into(),
        started_by: StartedBy::Hand,
        started_at: chrono::Utc::now(),
    })
    .unwrap();
    assert!(matches!(
        client::probe(None).await,
        client::Probe::Unreachable { .. }
    ));
    assert!(client::connect(None).await.is_none());
    // The strict client (an explicit --server) is an error, never a fallback.
    assert!(client::connect_strict(Some("http://127.0.0.1:1"))
        .await
        .is_err());

    // 5. POST /v1/refresh: a server that would sleep 30 s ticks at once; 401 without token.
    discovery::remove();
    let run = tokio::spawn(server::run(config_ticking_every(30), opts(None)));
    let d = wait_for_discovery().await;
    let c = match client::probe(None).await {
        client::Probe::Ok(c) => c,
        other => panic!("expected a usable server, got {other:?}"),
    };
    let first = timeout(Duration::from_secs(30), c.fleet())
        .await
        .unwrap()
        .unwrap()
        .taken_at;
    let r = raw
        .post(format!("{}/v1/refresh", d.url))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    c.refresh(server::api::Refresh::default()).await.unwrap();
    let mut ticked = false;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if c.health().await.unwrap().last_snapshot_at != first {
            ticked = true;
            break;
        }
    }
    assert!(ticked, "refresh did not trigger a tick within 4 s");
    run.abort();
}
