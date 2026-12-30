use super::mock::{serve, Mock};
use super::*;
use crate::machines::interfaces::MachineAdapter;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn adapter(m: &Mock, dir: &Path) -> InstaBox {
    let mut api = Api::new(&m.url, "FLEET_TEST_NO_SUCH_ENV");
    api.key = Some("ibk_test".into());
    api.poll = Duration::from_millis(5);
    api.op_timeout = Duration::from_secs(5);
    api.retry_cap = Duration::from_millis(5);
    InstaBox {
        api,
        keys_dir: dir.to_path_buf(),
        mosh: false,
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fleet-ibx-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn machine(id: &str, name: &str, state: &str) -> Value {
    json!({
        "id": id, "name": name, "state": state, "spec": {"vcpus": 4, "memMiB": 8192},
        "autoSuspendAfterSeconds": 1800, "maxRunMinutes": -1, "metadata": {"fleet.profile": "ibx"},
        "cooldownUntil": null, "createdAt": "2026-11-09T05:00:00Z"
    })
}

fn argv(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

#[test]
fn maps_states() {
    let r = to_row(&machine("box_1", "ibx-a", "running"));
    assert_eq!(r.state, MachineState::Running);
    assert_eq!(r.size.unwrap().label(), "4/8");
    assert_eq!(r.idle_after, Some(Duration::from_secs(1800)));
    assert_eq!(r.max_run, None);
    assert_eq!(r.profile(), Some("ibx"));

    let mut idle = machine("box_1", "a", "suspended");
    idle["autoSuspendedAt"] = json!("2026-11-09T06:00:00Z");
    assert_eq!(
        to_row(&idle).state,
        MachineState::Paused { by: PausedBy::Idle }
    );
    assert_eq!(
        to_row(&machine("b", "a", "suspended")).state,
        MachineState::Paused { by: PausedBy::User }
    );

    let mut cool = machine("b", "a", "suspended");
    cool["cooldownUntil"] = json!((Utc::now() + chrono::Duration::minutes(5)).to_rfc3339());
    assert!(matches!(to_row(&cool).state, MachineState::Cooldown { .. }));

    assert_eq!(
        to_row(&machine("b", "a", "stopped")).state,
        MachineState::Stopped
    );
    assert_eq!(
        to_row(&machine("b", "a", "resuming")).state,
        MachineState::Starting
    );
    let mut err = machine("b", "a", "error");
    err["lastError"] = json!({"code": "host_oom", "message": "host ran out of memory"});
    assert_eq!(
        to_row(&err).state,
        MachineState::Error {
            reason: "host ran out of memory".into()
        }
    );
}

#[tokio::test]
async fn create_sends_profile_and_waits_for_the_operation() {
    let m = serve(|r| match (r.method.as_str(), r.path.as_str()) {
        ("POST", "/v1/machines") => (
            202,
            json!({"id": "op_1", "machineId": "box_1", "type": "create", "state": "queued"}),
        ),
        ("GET", "/v1/operations/op_1") => (
            200,
            json!({"id": "op_1", "machineId": "box_1", "type": "create", "state": "succeeded"}),
        ),
        ("GET", "/v1/machines/box_1") => (200, machine("box_1", "ibx-fix-a", "running")),
        ("GET", "/v1/snapshots") => (
            200,
            json!({"snapshots": [{"id": "sn_42", "name": "fleet-monid-services", "status": "ready"}]}),
        ),
        _ => (
            404,
            json!({"error": {"code": "not_found", "message": "no"}}),
        ),
    })
    .await;
    let dir = tmp("create");
    let ib = adapter(&m, &dir);
    let spec = MachineSpec {
        name: "ibx-fix-a".into(),
        profile: "ibx".into(),
        snapshot: Some("fleet-monid-services".into()),
        template: Some("agent-browser".into()),
        size: Some(Size {
            vcpus: 4,
            mem_mib: 8192,
        }),
        secrets: vec!["GITLAB_TOKEN".into()],
        files: [(
            ".local/share/opencode/auth.json".to_string(),
            "OPENCODE_AUTH".to_string(),
        )]
        .into(),
        ..MachineSpec::default()
    };
    let row = ib.create(&spec).await.unwrap();
    assert_eq!(row.id, "box_1");
    assert!(row.state.is_running());

    let post = &m.find("POST", "/v1/machines")[0];
    assert_eq!(post.headers["x-api-key"], "ibk_test");
    assert!(!post.headers["idempotency-key"].is_empty());
    let b = &post.body;
    assert_eq!(b["name"], "ibx-fix-a");
    assert_eq!(
        b["snapshotId"], "sn_42",
        "the snapshot's name resolves to its id"
    );
    assert!(b.get("templateId").is_none(), "snapshot wins over template");
    assert_eq!(b["vcpus"], 4);
    assert_eq!(b["memMiB"], 8192);
    assert_eq!(b["secrets"], json!(["GITLAB_TOKEN"]));
    assert_eq!(
        b["directSecrets"],
        json!([{"secret": "OPENCODE_AUTH", "file": ".local/share/opencode/auth.json"}])
    );
    assert_eq!(b["metadata"]["fleet.profile"], "ibx");
    assert!(
        b.get("autoSuspendAfterSeconds").is_none(),
        "unset settings are not sent"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn failed_operation_is_an_error() {
    let m = serve(|r| match r.path.as_str() {
        "/v1/machines" => (
            202,
            json!({"id": "op_1", "machineId": "box_1", "state": "failed", "type": "create",
                   "error": {"code": "no_capacity", "message": "no host has room"}}),
        ),
        _ => (404, json!({})),
    })
    .await;
    let dir = tmp("fail");
    let e = adapter(&m, &dir)
        .create(&MachineSpec {
            name: "x".into(),
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert!(e.to_string().contains("no host has room"), "{e}");
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn exec_maps_result_and_resolves_names() {
    let m = serve(|r| match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/v1/machines/ibx-fix-a") => {
            (404, json!({"error": {"code": "not_found", "message": "no"}}))
        }
        ("GET", "/v1/machines") => (
            200,
            json!({"machines": [machine("box_1", "ibx-fix-a", "running")], "nextCursor": null}),
        ),
        ("POST", "/v1/machines/box_1/exec") => (
            200,
            json!({"exitCode": 0, "stdout": "fix-a\n", "stderr": "", "timedOut": false, "truncated": false}),
        ),
        _ => (404, json!({})),
    })
    .await;
    let dir = tmp("exec");
    let ib = adapter(&m, &dir);
    let out = ib
        .exec(
            "ibx-fix-a",
            &argv(&["tmux", "ls"]),
            Some(Path::new("/data/home/wt/fix-a")),
        )
        .await
        .unwrap();
    assert_eq!(out.code, 0);
    assert_eq!(out.stdout, "fix-a\n");
    let req = &m.find("POST", "/v1/machines/box_1/exec")[0];
    assert_eq!(req.body["argv"], json!(["tmux", "ls"]));
    assert_eq!(req.body["cwd"], "/data/home/wt/fix-a");
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn retryable_errors_retry_with_the_same_idempotency_key() {
    let n = Arc::new(AtomicUsize::new(0));
    let n2 = n.clone();
    let m = serve(move |r| match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/v1/machines/box_1") => (200, machine("box_1", "a", "running")),
        ("POST", "/v1/machines/box_1/suspend") => {
            if n2.fetch_add(1, Ordering::SeqCst) == 0 {
                (
                    503,
                    json!({"error": {"code": "host_unavailable", "message": "later", "retryable": true, "retryAfterSeconds": 0}}),
                )
            } else {
                (
                    202,
                    json!({"id": "op_2", "machineId": "box_1", "type": "suspend", "state": "succeeded"}),
                )
            }
        }
        _ => (404, json!({})),
    })
    .await;
    let dir = tmp("retry");
    adapter(&m, &dir).pause("box_1").await.unwrap();
    let posts = m.find("POST", "/v1/machines/box_1/suspend");
    assert_eq!(posts.len(), 2);
    assert_eq!(
        posts[0].headers["idempotency-key"],
        posts[1].headers["idempotency-key"]
    );
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn non_retryable_error_carries_its_code() {
    let m = serve(|_| {
        (
            403,
            json!({"error": {"code": "missing_scope", "message": "key lacks machines:write", "retryable": false}}),
        )
    })
    .await;
    let dir = tmp("noretry");
    let e = adapter(&m, &dir).list().await.unwrap_err();
    assert_eq!(api::api_code(&e), Some("missing_scope"));
    assert_eq!(m.requests().len(), 1);
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn destroy_confirms_the_id() {
    let m = serve(|r| match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/v1/machines/box_1") => (200, machine("box_1", "a", "running")),
        ("DELETE", "/v1/machines/box_1") => (
            202,
            json!({"id": "op_3", "machineId": "box_1", "type": "delete", "state": "succeeded"}),
        ),
        _ => (404, json!({})),
    })
    .await;
    let dir = tmp("rm");
    adapter(&m, &dir).destroy("box_1").await.unwrap();
    let d = &m.find("DELETE", "/v1/machines/box_1")[0];
    assert_eq!(d.headers["x-confirm-delete"], "box_1");
    assert!(d.headers.contains_key("idempotency-key"));
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn settings_leases_metadata_and_ports() {
    let m = serve(|r| match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/v1/machines/box_1") => (200, machine("box_1", "a", "running")),
        ("PATCH", "/v1/machines/box_1") => (200, machine("box_1", "a", "running")),
        ("PUT", "/v1/machines/box_1/activity-leases/fleet-fix-a") => (
            200,
            json!({"id": "fleet-fix-a", "machineId": "box_1", "expiresAt": "x"}),
        ),
        ("POST", "/v1/machines/box_1/ports") => {
            if r.body["rotateToken"] == json!(true) {
                (200, json!({"url": "https://4000-a.instabox.app", "tokenUrl": "https://4000-a.instabox.app/?_token=ibp_x"}))
            } else {
                (200, json!({"url": "https://4000-a.instabox.app"}))
            }
        }
        _ => (404, json!({})),
    })
    .await;
    let dir = tmp("settings");
    let ib = adapter(&m, &dir);

    ib.set_idle("box_1", Some(Duration::from_secs(600)))
        .await
        .unwrap();
    ib.set_idle("box_1", None).await.unwrap();
    ib.set_max_run("box_1", None).await.unwrap();
    let patches = m.find("PATCH", "/v1/machines/box_1");
    assert_eq!(patches[0].body, json!({"autoSuspendAfterSeconds": 600}));
    assert_eq!(patches[1].body, json!({"autoSuspendAfterSeconds": 0}));
    assert_eq!(patches[2].body, json!({"maxRunMinutes": -1}));

    ib.keepalive("box_1", "fleet-fix-a", Duration::from_secs(7200))
        .await
        .unwrap();
    let lease = &m.find("PUT", "/v1/machines/box_1/activity-leases/fleet-fix-a")[0];
    assert_eq!(
        lease.body["ttlSeconds"], 3600,
        "clamped to InstaBox's 1h max"
    );

    let kv: BTreeMap<String, String> = [
        ("fleet.fix-a.state".to_string(), "wait_plan".to_string()),
        ("fleet.profile".to_string(), String::new()),
    ]
    .into();
    ib.publish("box_1", &kv).await.unwrap();
    let meta = &m.find("PATCH", "/v1/machines/box_1")[3].body["metadata"];
    assert_eq!(meta, &json!({"fleet.fix-a.state": "wait_plan"}));

    let url = ib.port_url("box_1", 4000).await.unwrap();
    assert_eq!(url, "https://4000-a.instabox.app/?_token=ibp_x");
    let ports = m.find("POST", "/v1/machines/box_1/ports");
    assert_eq!(ports[0].body["access"], "private");
    std::fs::remove_dir_all(dir).ok();
}

/// A full box: the first publish answers `first` (the live 429 by default), the port list
/// answers `list`, and each DELETE answers what `delete` says for its port. 43000 listens.
async fn full_box(
    first: (u16, Value),
    list: (u16, Value),
    delete: fn(&str) -> u16,
) -> (Mock, Arc<AtomicUsize>) {
    let posts = Arc::new(AtomicUsize::new(0));
    let p2 = posts.clone();
    let m = serve(move |r| match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/v1/machines/box_1") => (200, machine("box_1", "a", "running")),
        ("POST", "/v1/machines/box_1/ports") => {
            if p2.fetch_add(1, Ordering::SeqCst) == 0 {
                first.clone()
            } else {
                (200, json!({"url": "https://4000-a.instabox.app", "tokenUrl": "https://4000-a.instabox.app/?_token=ibp_x"}))
            }
        }
        ("GET", "/v1/machines/box_1/ports") => list.clone(),
        ("POST", "/v1/machines/box_1/exec") => (
            200,
            json!({"exitCode": 0, "stdout": "LISTEN 0 511 127.0.0.1:43000 0.0.0.0:*\nLISTEN 0 128 [::]:22 [::]:*\n", "stderr": ""}),
        ),
        ("DELETE", p) => match delete(p) {
            204 => (204, Value::Null),
            s => (s, json!({"error": {"code": "not_found", "message": "no such port"}})),
        },
        _ => (404, json!({})),
    })
    .await;
    (m, posts)
}

/// The 429 the live API answers when a box holds 16 published ports.
fn port_limit() -> (u16, Value) {
    (
        429,
        json!({"error": {"code": "quota_exceeded", "message": "The sandbox already has 16 published ports.", "retryable": false}}),
    )
}

/// A port list in the live shape (`GET /v1/machines/{id}/ports`, checked Dec 29 2026).
fn port_list(ports: &[u16]) -> (u16, Value) {
    let ports: Vec<Value> = ports
        .iter()
        .map(|p| json!({"id": format!("pp_{p}"), "machineId": "box_1", "port": p, "name": format!("Port {p}"), "protocol": "http", "url": format!("https://{p}-a.instabox.app"), "access": "private", "createdAt": "2026-12-15T00:00:00Z", "expiresAt": null}))
        .collect();
    (200, json!({"enabled": true, "ports": ports}))
}

fn deletes(m: &Mock) -> Vec<String> {
    m.requests()
        .into_iter()
        .filter(|r| r.method == "DELETE")
        .map(|r| r.path)
        .collect()
}

#[tokio::test]
async fn a_full_box_frees_the_ports_nothing_listens_on() {
    // 41000 and 42000 belong to agents that are gone, 43000 still listens, 4000 is the one
    // being opened, and 45000 is the machine's app (its links are not fleet's).
    let mut list = port_list(&[41000, 42000, 43000, 4000]);
    list.1["ports"]
        .as_array_mut()
        .unwrap()
        .push(json!({"port": 45000, "appTitle": "Web", "access": "private"}));
    let (m, posts) = full_box(port_limit(), list, |_| 204).await;
    let dir = tmp("ports");
    let url = adapter(&m, &dir).port_url("box_1", 4000).await.unwrap();
    assert_eq!(url, "https://4000-a.instabox.app/?_token=ibp_x");
    assert_eq!(
        deletes(&m),
        vec![
            "/v1/machines/box_1/ports/41000",
            "/v1/machines/box_1/ports/42000"
        ],
        "only the stale ports go; the listening, requested and app ones stay"
    );
    assert_eq!(
        posts.load(Ordering::SeqCst),
        2,
        "published again after freeing"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn a_failed_unpublish_does_not_stop_the_others() {
    // 41000 is already gone (another client freed it: 404), 42000 fails (500), 44000 goes.
    let (m, posts) = full_box(
        port_limit(),
        port_list(&[41000, 42000, 43000, 44000]),
        |p| match p.rsplit('/').next() {
            Some("41000") => 404,
            Some("42000") => 500,
            _ => 204,
        },
    )
    .await;
    let dir = tmp("ports-fail");
    let url = adapter(&m, &dir).port_url("box_1", 4000).await.unwrap();
    assert_eq!(url, "https://4000-a.instabox.app/?_token=ibp_x");
    let d = deletes(&m);
    assert!(d.contains(&"/v1/machines/box_1/ports/44000".to_string()));
    assert_eq!(posts.load(Ordering::SeqCst), 2);
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn other_429s_do_not_unpublish_anything() {
    let rate = (
        429,
        json!({"error": {"code": "rate_limited", "message": "Too many machine starts.", "retryable": false}}),
    );
    let (m, _) = full_box(rate, port_list(&[41000]), |_| 204).await;
    let dir = tmp("ports-rate");
    let e = adapter(&m, &dir).port_url("box_1", 4000).await.unwrap_err();
    assert!(format!("{e:#}").contains("rate_limited"), "{e:#}");
    assert!(
        !m.requests()
            .iter()
            .any(|r| r.path == "/v1/machines/box_1/ports" && r.method == "GET"),
        "no cleanup on a rate limit"
    );
    assert!(deletes(&m).is_empty());
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn a_failed_port_list_keeps_the_429() {
    let (m, _) = full_box(
        port_limit(),
        (200, json!({"items": [{"port": 41000}]})),
        |_| 204,
    )
    .await;
    let dir = tmp("ports-list");
    let e = adapter(&m, &dir).port_url("box_1", 4000).await.unwrap_err();
    let msg = format!("{e:#}");
    assert!(msg.contains("16 published ports"), "{msg}");
    assert!(msg.contains("unexpected answer to the port list"), "{msg}");
    assert!(deletes(&m).is_empty());
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn a_box_full_of_listening_ports_says_so() {
    let (m, posts) = full_box(port_limit(), port_list(&[43000, 4000]), |_| 204).await;
    let dir = tmp("ports-busy");
    let e = adapter(&m, &dir).port_url("box_1", 4000).await.unwrap_err();
    let msg = format!("{e:#}");
    assert!(msg.contains("still in use"), "{msg}");
    assert!(msg.contains("16 published ports"), "{msg}");
    assert!(deletes(&m).is_empty());
    assert_eq!(posts.load(Ordering::SeqCst), 1);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn reads_listening_ports() {
    let ss = "LISTEN 0 4096 127.0.0.1:4000 0.0.0.0:*\nLISTEN 0 128 [::]:22 [::]:*\nLISTEN 0 5 *:5901 *:*\n";
    assert_eq!(
        listening_ports(ss).into_iter().collect::<Vec<_>>(),
        vec![22, 4000, 5901]
    );
}

#[tokio::test]
async fn tty_wakes_an_idle_machine_then_uses_a_pinned_certificate() {
    let woke = Arc::new(AtomicUsize::new(0));
    let w2 = woke.clone();
    let m = serve(move |r| match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/v1/machines/box_1") => {
            if w2.load(Ordering::SeqCst) == 0 {
                let mut v = machine("box_1", "a", "suspended");
                v["autoSuspendedAt"] = json!("2026-11-09T06:00:00Z");
                (200, v)
            } else {
                (200, machine("box_1", "a", "running"))
            }
        }
        ("POST", "/v1/machines/box_1/wake") => {
            w2.fetch_add(1, Ordering::SeqCst);
            (200, machine("box_1", "a", "running"))
        }
        ("POST", "/v1/machines/box_1/connections") => (
            201,
            json!({"id": "cn_1", "machineId": "box_1", "transport": "ssh", "host": "ssh.instabox.sh",
                   "port": 2222, "username": "box_1", "certificate": "ssh-ed25519-cert-v01@openssh.com AAAA",
                   "expiresAt": (Utc::now() + chrono::Duration::hours(1)).to_rfc3339(),
                   "hostTrust": {"type": "cert-authority", "publicKey": "ssh-ed25519 CAKEY", "principals": []}}),
        ),
        _ => (404, json!({})),
    })
    .await;
    let dir = tmp("tty");
    let ib = adapter(&m, &dir);
    let cmd = ib
        .tty_command("box_1", &argv(&["tmux", "attach", "-t", "fix a"]))
        .await
        .unwrap();
    assert_eq!(
        woke.load(Ordering::SeqCst),
        1,
        "an idle-paused machine is woken"
    );
    assert_eq!(cmd[0], "ssh");
    assert!(cmd.contains(&"-t".to_string()));
    assert!(cmd.contains(&"StrictHostKeyChecking=yes".to_string()));
    assert!(cmd.contains(&"box_1@ssh.instabox.sh".to_string()));
    assert_eq!(cmd.last().unwrap(), "tmux attach -t 'fix a'");
    let kh = std::fs::read_to_string(dir.join("box_1.known_hosts")).unwrap();
    assert_eq!(
        kh,
        "@cert-authority [ssh.instabox.sh]:2222 ssh-ed25519 CAKEY\n"
    );
    assert!(dir.join("id_ed25519.pub").exists());

    // Cached: a second attach asks for no new certificate.
    ib.tty_command("box_1", &argv(&["true"])).await.unwrap();
    assert_eq!(m.find("POST", "/v1/machines/box_1/connections").len(), 1);
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn cooldown_blocks_attach() {
    let m = serve(|r| match r.path.as_str() {
        "/v1/machines/box_1" => {
            let mut v = machine("box_1", "a", "suspended");
            v["cooldownUntil"] = json!((Utc::now() + chrono::Duration::minutes(9)).to_rfc3339());
            (200, v)
        }
        _ => (404, json!({})),
    })
    .await;
    let dir = tmp("cool");
    let e = adapter(&m, &dir)
        .tty_command("box_1", &argv(&["true"]))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("cooling down"), "{e}");
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn missing_key_names_the_env_var() {
    let api = Api::new("http://127.0.0.1:9", "FLEET_TEST_NO_SUCH_ENV");
    let e = api.get("/v1/machines").await.unwrap_err();
    assert!(e.to_string().contains("$FLEET_TEST_NO_SUCH_ENV"), "{e}");
}

/// Credentials reach a machine through the InstaBox adapter's `exec` + `files` only, the
/// value never appears in an exec argv, and an unchanged digest writes nothing.
#[tokio::test]
async fn credentials_are_delivered_through_exec_and_files() {
    use crate::credentials;
    let installed = Arc::new(std::sync::Mutex::new(String::new()));
    let inst = installed.clone();
    let m = serve(move |r| {
        let path = r.path.split('?').next().unwrap_or("");
        match (r.method.as_str(), path) {
            ("GET", "/v1/machines/box_1") => (200, machine("box_1", "ibx-fix-a", "running")),
            ("PUT", "/v1/machines/box_1/files") => (200, json!({})),
            ("POST", "/v1/machines/box_1/exec") => {
                let script = r.body["argv"][2].as_str().unwrap_or("").to_string();
                // The check prints the digest while the machine is intact (a mock: always).
                let stdout = if script.contains("then cat .digest") {
                    inst.lock().unwrap().clone()
                } else {
                    // The install script: remember the digest it records.
                    let d = script
                        .lines()
                        .find_map(|l| l.strip_prefix("printf %s "))
                        .and_then(|l| l.strip_suffix(" > .digest"))
                        .unwrap_or("")
                        .to_string();
                    *inst.lock().unwrap() = d;
                    String::new()
                };
                (
                    200,
                    json!({"exitCode": 0, "stdout": stdout, "stderr": "", "timedOut": false, "truncated": false}),
                )
            }
            _ => (404, json!({})),
        }
    })
    .await;
    let dir = tmp("creds");
    let ib = adapter(&m, &dir);
    let mut cfg = crate::config::Config::from_lua(
        r#"return { agents = { opencode = { harness = "opencode" } }, defaults = { agent = "opencode" },
             credentials = { gitlab = { cmd = "printf glpat-secret", env = "GITLAB_TOKEN" } } }"#,
        "t",
    )
    .unwrap();
    cfg.warnings.clear();
    let store = credentials::store(&cfg);
    let names = vec!["gitlab".to_string()];

    let r = credentials::push(&ib, "box_1", store.as_ref(), &names)
        .await
        .unwrap();
    assert_eq!(r, credentials::Pushed::Written(vec!["gitlab".into()]));
    let puts: Vec<_> = m
        .requests()
        .into_iter()
        .filter(|r| r.method == "PUT")
        .map(|r| r.path)
        .collect();
    assert_eq!(puts.len(), 2, "{puts:?}");
    assert!(
        puts[0].contains("path=/dev/shm/fleet/creds/gitlab.new-"),
        "{puts:?}"
    );
    assert!(puts[1].contains("env.sh.new-"), "{puts:?}");
    for e in m.find("POST", "/v1/machines/box_1/exec") {
        assert!(!e.body.to_string().contains("glpat-secret"));
    }

    // Second push: same digest on the machine, one exec, nothing written.
    let before = m.requests().len();
    let r = credentials::push(&ib, "box_1", store.as_ref(), &names)
        .await
        .unwrap();
    assert_eq!(r, credentials::Pushed::Unchanged);
    let new: Vec<_> = m.requests()[before..]
        .iter()
        .filter(|r| r.method != "GET")
        .map(|r| r.path.clone())
        .collect();
    assert_eq!(new, vec!["/v1/machines/box_1/exec".to_string()]);
    std::fs::remove_dir_all(dir).ok();
}

/// `api_key` from a credential: sent as `X-API-Key`, read once across calls, and read again
/// once after a 401 (a rotated key works without restarting fleet).
#[tokio::test]
async fn api_key_comes_from_a_credential() {
    let dir = tmp("apikey");
    let counter = dir.join("reads");
    let keyfile = dir.join("key");
    std::fs::write(&keyfile, "ibk_one").unwrap();
    let m = serve(|r| {
        if r.headers.get("x-api-key").map(String::as_str) == Some("ibk_one") {
            (200, json!({"machines": [], "nextCursor": null}))
        } else {
            (
                401,
                json!({"error": {"code": "unauthorized", "message": "bad key"}}),
            )
        }
    })
    .await;
    let cfg = crate::config::Config::from_lua(
        &format!(
            r#"return {{ agents = {{ opencode = {{ harness = "opencode" }} }}, defaults = {{ agent = "opencode" }},
                 credentials = {{ ibx_key = {{ cmd = "echo x >> {c}; cat {k}" }} }},
                 machines = {{ instabox = {{ provider = "instabox", api_url = "{u}", api_key = "ibx_key" }} }} }}"#,
            c = counter.display(),
            k = keyfile.display(),
            u = m.url
        ),
        "t",
    )
    .unwrap();
    let mut ib = InstaBox::from_config(&cfg.machine("instabox").unwrap()).unwrap();
    ib.keys_dir = dir.clone();
    ib.api.retry_cap = Duration::from_millis(5);
    let reads = || {
        std::fs::read_to_string(&counter)
            .unwrap_or_default()
            .lines()
            .count()
    };

    ib.list().await.unwrap();
    ib.list().await.unwrap();
    assert_eq!(reads(), 1, "the key is read once, then cached");
    assert!(m
        .requests()
        .iter()
        .all(|r| r.headers["x-api-key"] == "ibk_one"));

    // Rotated on the laptop and revoked at the provider: one 401, one re-read, success.
    std::fs::write(&keyfile, "ibk_two").unwrap();
    // The provider now refuses the old key.
    drop(m);
    let m2 = serve(|r| {
        if r.headers.get("x-api-key").map(String::as_str) == Some("ibk_two") {
            (200, json!({"machines": [], "nextCursor": null}))
        } else {
            (
                401,
                json!({"error": {"code": "unauthorized", "message": "bad key"}}),
            )
        }
    })
    .await;
    ib.api.base = m2.url.clone();
    ib.list().await.unwrap();
    assert_eq!(reads(), 2);
    let keys: Vec<String> = m2
        .requests()
        .iter()
        .map(|r| r.headers["x-api-key"].clone())
        .collect();
    assert_eq!(keys[0], "ibk_one");
    assert!(keys[1..].iter().all(|k| k == "ibk_two"), "{keys:?}");

    // A provider that refuses every key: one re-read, then the 401 is reported.
    let m3 = serve(|_| {
        (
            401,
            json!({"error": {"code": "unauthorized", "message": "bad key"}}),
        )
    })
    .await;
    ib.api.base = m3.url.clone();
    let e = ib.list().await.unwrap_err().to_string();
    assert!(e.contains("401"), "{e}");
    assert_eq!(reads(), 3);
    assert_eq!(m3.requests().len(), 2);
    std::fs::remove_dir_all(dir).ok();
}

/// Two adapters built from one profile (what the TUI does on every machine-list refresh)
/// read the `api_key` credential once between them.
#[tokio::test]
async fn api_key_is_read_once_per_process_not_per_adapter() {
    let dir = tmp("apikey-shared");
    let counter = dir.join("reads");
    let m = serve(|_| (200, json!({"machines": [], "nextCursor": null}))).await;
    let cfg = crate::config::Config::from_lua(
        &format!(
            r#"return {{ agents = {{ opencode = {{ harness = "opencode" }} }}, defaults = {{ agent = "opencode" }},
                 credentials = {{ ibx_shared = {{ cmd = "echo x >> {c}; echo ibk_s" }} }},
                 machines = {{ instabox = {{ provider = "instabox", api_url = "{u}", api_key = "ibx_shared" }} }} }}"#,
            c = counter.display(),
            u = m.url
        ),
        "t",
    )
    .unwrap();
    for _ in 0..3 {
        let ib = InstaBox::from_config(&cfg.machine("instabox").unwrap()).unwrap();
        ib.list().await.unwrap();
    }
    let reads = std::fs::read_to_string(&counter).unwrap().lines().count();
    assert_eq!(reads, 1, "three adapters, one read");
    std::fs::remove_dir_all(dir).ok();
}

/// The server's refresh loop: pushes to running machines whose profile lists credentials,
/// then nothing while the values stay the same, again when one changes; never to a paused
/// machine.
#[tokio::test]
async fn refresh_pushes_changes_and_repairs_drift_on_running_machines() {
    let installed = Arc::new(std::sync::Mutex::new(String::new()));
    let inst = installed.clone();
    let m = serve(move |r| {
        let path = r.path.split('?').next().unwrap_or("");
        match (r.method.as_str(), path) {
            ("GET", "/v1/machines/box_1") => (200, machine("box_1", "ibx-a", "running")),
            ("PUT", "/v1/machines/box_1/files") => (200, json!({})),
            ("POST", "/v1/machines/box_1/exec") => {
                let script = r.body["argv"][2].as_str().unwrap_or("").to_string();
                let stdout = if script.contains("then cat .digest") {
                    inst.lock().unwrap().clone()
                } else {
                    *inst.lock().unwrap() = script
                        .lines()
                        .find_map(|l| l.strip_prefix("printf %s "))
                        .and_then(|l| l.strip_suffix(" > .digest"))
                        .unwrap_or("")
                        .to_string();
                    String::new()
                };
                (200, json!({"exitCode": 0, "stdout": stdout, "stderr": ""}))
            }
            _ => (404, json!({})),
        }
    })
    .await;
    let dir = tmp("refresh");
    let tok = dir.join("tok");
    std::fs::write(&tok, "glpat-1").unwrap();
    let cfg = crate::config::Config::from_lua(
        &format!(
            r#"return {{ agents = {{ opencode = {{ harness = "opencode" }} }}, defaults = {{ agent = "opencode" }},
                 credentials = {{ gitlab = {{ file = "{t}", env = "GITLAB_TOKEN" }},
                                  ibx_refresh_key = {{ cmd = "echo ibk_test" }} }},
                 machines = {{ ibx = {{ provider = "instabox", api_url = "{u}", api_key = "ibx_refresh_key",
                                        credentials = {{ "gitlab" }} }} }} }}"#,
            t = tok.display(),
            u = m.url
        ),
        "t",
    )
    .unwrap();
    let view = |id: &str, state: &str| crate::model::MachineView {
        profile: "ibx".into(),
        row: to_row(&machine(id, &format!("ibx-{id}"), state)),
        tasks: vec![],
    };
    let rows = || vec![view("box_1", "running"), view("box_2", "suspended")];
    let mut last = crate::cmd::creds::LastPushed::default();
    let execs = || m.find("POST", "/v1/machines/box_1/exec").len();

    let r = crate::cmd::creds::refresh_rows(&cfg, rows(), &mut last).await;
    assert_eq!(r.len(), 1, "the paused machine is skipped");
    assert_eq!(
        r[0].result,
        Ok(crate::credentials::Pushed::Written(vec!["gitlab".into()]))
    );
    assert_eq!(execs(), 2, "check + install");

    let r = crate::cmd::creds::refresh_rows(&cfg, rows(), &mut last).await;
    assert!(r.is_empty(), "unchanged values: nothing reported");
    assert_eq!(execs(), 3, "one check, no install");

    // Another fleet process (an older build) overwrote the machine: the next pass repairs it.
    *installed.lock().unwrap() = "someone-else".into();
    let r = crate::cmd::creds::refresh_rows(&cfg, rows(), &mut last).await;
    assert_eq!(
        r[0].result,
        Ok(crate::credentials::Pushed::Written(vec!["gitlab".into()])),
        "drift on the machine is repaired"
    );
    assert_eq!(execs(), 5, "check + install");

    std::fs::write(&tok, "glpat-2").unwrap();
    let r = crate::cmd::creds::refresh_rows(&cfg, rows(), &mut last).await;
    assert_eq!(
        r[0].result,
        Ok(crate::credentials::Pushed::Written(vec!["gitlab".into()]))
    );
    assert!(m.find("POST", "/v1/machines/box_2/exec").is_empty());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn snapshot_status_reads_status_and_waits_without_one() {
    assert_eq!(snapshot_status(&json!({"status": "ready"})), "ready");
    assert_eq!(snapshot_status(&json!({"status": "pending"})), "pending");
    // The bug: a missing field counted as ready, and the source machine was deleted while
    // its disks were still being saved.
    assert_eq!(snapshot_status(&json!({"id": "sn_1"})), "pending");
    assert_eq!(
        snapshot_error(&json!({"status": "failed", "error": "deleting before saved"})),
        "deleting before saved"
    );
}

#[test]
fn a_snapshot_name_resolves_to_its_newest_ready_id() {
    let list = json!({"snapshots": [
        {"id": "sn_old", "name": "fleet-x", "status": "ready", "createdAt": "2026-12-01T00:00:00Z"},
        {"id": "sn_new", "name": "fleet-x", "status": "ready", "createdAt": "2026-12-08T00:00:00Z"},
        {"id": "sn_bad", "name": "fleet-x", "status": "failed", "createdAt": "2026-12-09T00:00:00Z"},
        {"id": "sn_other", "name": "other", "status": "ready", "createdAt": "2026-12-09T00:00:00Z"},
    ]});
    assert_eq!(snapshot_by_name(&list, "fleet-x").unwrap(), "sn_new");
    let failed = json!({"snapshots": [
        {"id": "sn_bad", "name": "fleet-y", "status": "failed", "error": "the machine was deleting"}
    ]});
    let e = snapshot_by_name(&failed, "fleet-y")
        .unwrap_err()
        .to_string();
    assert!(e.contains("is failed (the machine was deleting)"), "{e}");
    let e = snapshot_by_name(&failed, "nope").unwrap_err().to_string();
    assert!(e.contains("no instabox snapshot named `nope`"), "{e}");
}
