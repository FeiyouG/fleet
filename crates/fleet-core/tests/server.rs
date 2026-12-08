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
        config_path: None,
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

    // Lists: an ETag, 304 when it matches, 404 for the old /v1/fleet.
    let get = |path: &str| {
        raw.get(format!("{}{path}", d.url))
            .bearer_auth(token.trim())
            .header("accept-encoding", "gzip")
    };
    let r = get("/v1/agents").send().await.unwrap();
    assert_eq!(r.status(), 200);
    let etag = r.headers()["etag"].to_str().unwrap().to_string();
    let r = get("/v1/agents")
        .header("if-none-match", &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 304);
    let r = get("/v1/reviews").send().await.unwrap();
    let body: serde_json::Value = r.json().await.unwrap();
    assert!(body["items"].is_array());
    assert_eq!(get("/v1/fleet").send().await.unwrap().status(), 404);
    // An MR of a source no project configures.
    let r = get("/v1/reviews/gitlab:nobody%2Fnothing!1")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);

    // Filtered lists (spec: server, "Filtered lists"): their own ETag, a problem on a bad
    // value, and nothing remembered between requests.
    let r = get("/v1/agents?status=working").send().await.unwrap();
    assert_eq!(r.status(), 200);
    let filtered: serde_json::Value = r.json().await.unwrap();
    assert!(filtered["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|a| a["activity"] == "working"));
    let r = get("/v1/tasks?status=busy").send().await.unwrap();
    assert_eq!(r.status(), 400);
    assert_eq!(
        r.headers()["content-type"].to_str().unwrap(),
        "application/problem+json"
    );
    let p: serde_json::Value = r.json().await.unwrap();
    assert!(p["detail"].as_str().unwrap().contains("needs_you"));
    let r = get("/v1/agents")
        .header("if-none-match", &etag)
        .send()
        .await
        .unwrap();
    assert!(
        r.status() == 304 || r.status() == 200,
        "unfiltered list unaffected by the filtered one"
    );

    // Writes (spec: server, "Write routes"): the project order, then a plan applied once.
    // Stay attached meanwhile: this server exits 1 s after its last client leaves.
    let hold = c.events().await.unwrap();
    let send = |m: reqwest::Method, path: &str| {
        raw.request(m, format!("{}{path}", d.url))
            .bearer_auth(token.trim())
    };
    let r = send(reqwest::Method::PUT, "/v1/projects")
        .json(&serde_json::json!({ "order": ["b", "a"], "pinned": ["a"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 204);
    let r = send(reqwest::Method::PATCH, "/v1/projects/c")
        .json(&serde_json::json!({ "pinned": true, "position": 0 }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 204);
    let mut order = serde_json::Value::Null;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let v: serde_json::Value = get("/v1/projects")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if v["items"].as_array().is_some_and(|i| i.len() == 3) {
            order = v;
            break;
        }
    }
    let names: Vec<&str> = order["items"]
        .as_array()
        .expect("projects listed after a tick")
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["c", "b", "a"]);
    let r = send(reqwest::Method::POST, "/v1/gc-plans")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let plan: serde_json::Value = r.json().await.unwrap();
    let id = plan["id"].as_str().unwrap().to_string();
    let apply = format!("/v1/plans/{id}/apply");
    assert_eq!(
        send(reqwest::Method::POST, &apply)
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        send(reqwest::Method::POST, &apply)
            .send()
            .await
            .unwrap()
            .status(),
        409,
        "a plan is applied once"
    );
    assert_eq!(
        send(reqwest::Method::POST, "/v1/plans/plan_nope/apply")
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let r = send(reqwest::Method::POST, "/v1/addresses/no-such-task/stop")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    let r = send(reqwest::Method::POST, "/v1/tasks")
        .json(&serde_json::json!({ "prompt": "x" }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400, "project is required");
    let r = raw
        .put(format!("{}/v1/projects", d.url))
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401, "writes need the token");
    drop(hold);

    // Attaching: one `changed` event within refresh_secs + 1, naming lists.
    let mut ev = c.events().await.unwrap();
    let first = timeout(Duration::from_secs(5), ev.next()).await.unwrap();
    match first {
        Some(Event::Changed { resources, .. }) => {
            assert!(resources
                .iter()
                .all(|r| fleet_core::lists::RESOURCES.contains(&r.as_str())))
        }
        other => panic!("expected a changed event, got {other:?}"),
    }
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
            config_path: None,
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
        build: server::build_id().into(),
        started_by: StartedBy::Hand,
        started_at: chrono::Utc::now(),
    })
    .unwrap();
    assert!(matches!(
        client::probe(None).await,
        client::Probe::Unreachable { .. }
    ));
    assert!(client::connect(None, None).await.is_none());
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

    // 6. Hot reload: a server with a config file picks up an edit within a tick, and keeps
    // the running config (reporting the error) when the edit does not load.
    let cfg_dir = tempfile::tempdir().unwrap();
    let cfg_path = cfg_dir.path().join("init.lua");
    let repo = cfg_dir.path().join("second");
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .args(args)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@x")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@x")
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q", "-b", "main", repo.to_str().unwrap()]);
    git(&[
        "-C",
        repo.to_str().unwrap(),
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "init",
    ]);
    let lua = |projects: &str| {
        format!(
            r#"return {{
            defaults = {{ agent = "opencode", refresh_secs = 1 }},
            agents = {{ opencode = {{ harness = "opencode" }} }},
            server = {{ unattached_refresh_secs = 1 }},
            projects = {{ {projects} }},
        }}"#
        )
    };
    std::fs::write(&cfg_path, lua("")).unwrap();
    discovery::remove();
    let run = tokio::spawn(server::run(
        Config::load_from(&cfg_path).unwrap(),
        server::Opts {
            config_path: Some(cfg_path.clone()),
            ..opts(None)
        },
    ));
    wait_for_discovery().await;
    let c = match client::probe(None).await {
        client::Probe::Ok(c) => c,
        other => panic!("expected a usable server, got {other:?}"),
    };
    assert_eq!(c.server_config.as_deref(), Some(cfg_path.as_path()));
    let loaded = c.health().await.unwrap().config_loaded_at;
    std::fs::write(
        &cfg_path,
        lua(&format!(
            r#"{{ name = "second", repo = "{}" }}"#,
            repo.display()
        )),
    )
    .unwrap();
    let mut seen = false;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let f = c.fleet().await.unwrap();
        if f.worktrees.iter().any(|w| w.worktree.repo == "second") {
            seen = true;
            break;
        }
    }
    assert!(seen, "the reloaded config's project never showed up");
    let h = c.health().await.unwrap();
    assert!(h.config_loaded_at > loaded);
    assert!(h.config_error.is_none());

    std::fs::write(&cfg_path, "return {").unwrap();
    let mut err = None;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Some(e) = c.health().await.unwrap().config_error {
            err = Some(e);
            break;
        }
    }
    assert!(err.is_some(), "a broken config should be reported");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let f = c.fleet().await.unwrap();
    assert!(
        f.worktrees.iter().any(|w| w.worktree.repo == "second"),
        "the running config is kept"
    );

    // A client using another config file does not read this server.
    let other = cfg_dir.path().join("other.lua");
    assert!(client::connect(None, Some(&other)).await.is_none());
    assert!(client::connect(None, Some(&cfg_path)).await.is_some());
    run.abort();

    // 7. exit-unattached counts from the LAST detach: detach, re-attach, detach does not let
    // the timer armed by the first detach end the server early. The server notices a client
    // left on its next write (one per tick, about 1 s here), hence the wide margins.
    discovery::remove();
    let run = tokio::spawn(server::run(
        test_config(),
        opts(Some(Duration::from_secs(4))),
    ));
    wait_for_discovery().await;
    let c = match client::probe(None).await {
        client::Probe::Ok(c) => c,
        other => panic!("expected a usable server, got {other:?}"),
    };
    let ev = c.events().await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(ev); // t = 0, noticed by 1.5: first timer fires by 5.5
    tokio::time::sleep(Duration::from_millis(2000)).await;
    let ev = c.events().await.unwrap(); // t = 2.0
    tokio::time::sleep(Duration::from_millis(500)).await;
    drop(ev); // t = 2.5, noticed by 4: second timer fires at 6.5 or later
    tokio::time::sleep(Duration::from_millis(3200)).await; // t = 5.7
    assert!(!run.is_finished(), "exited on the first detach's timer");
    let done = timeout(Duration::from_secs(8), run).await;
    assert!(done.is_ok(), "server did not exit after the last detach");
}
