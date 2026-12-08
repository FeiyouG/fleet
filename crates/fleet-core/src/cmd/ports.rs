//! An agent's `--port` (spec: agents, "Agent port").
//!
//! opencode 1.18 hangs without drawing its TUI when its port is taken, and `fleet restart`
//! reuses the recorded port. So before every launch fleet asks the machine who listens on the
//! port: nobody → use it; a leftover run of this agent → stop it; anybody else → a fresh port.

use super::{free_port, Progress};
use crate::machines::remote::On;
use crate::procs::canon;
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The process listening on a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub pid: u32,
    pub cwd: Option<PathBuf>,
    pub command: String,
}

/// Prints `pid<TAB>cwd<TAB>command` for the listener on `$1`, nothing when the port is free.
/// macOS has `lsof` and no `/proc`; Linux sandboxes may lack `lsof`, then `ss`.
const HOLDER_SCRIPT: &str = r#"p="$1"
pid=$(lsof -nP -iTCP:"$p" -sTCP:LISTEN -t 2>/dev/null | head -1)
if [ -z "$pid" ] && command -v ss >/dev/null 2>&1; then
  pid=$(ss -ltnpH "sport = :$p" 2>/dev/null | sed -n 's/.*pid=\([0-9]*\).*/\1/p' | head -1)
fi
[ -z "$pid" ] && exit 0
cwd=$(readlink "/proc/$pid/cwd" 2>/dev/null || lsof -a -p "$pid" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p' | head -1)
cmd=$(ps -o command= -p "$pid" 2>/dev/null)
printf '%s\t%s\t%s\n' "$pid" "$cwd" "$cmd""#;

pub fn parse_holder(out: &str) -> Option<Holder> {
    let line = out.lines().find(|l| !l.trim().is_empty())?;
    let mut it = line.splitn(3, '\t');
    let pid = it.next()?.trim().parse().ok()?;
    let cwd = it
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let command = it.next().unwrap_or("").trim().to_string();
    Some(Holder { pid, cwd, command })
}

/// Who listens on `port` on the machine; `None` when nobody does (or it cannot tell).
pub async fn holder(on: &On<'_>, port: u16) -> Option<Holder> {
    let p = port.to_string();
    let out = on
        .run(&["sh", "-c", HOLDER_SCRIPT, "fleet-port", &p], None)
        .await
        .ok()?;
    parse_holder(&out)
}

/// Is `h` a run of the agent that lives in `paths` (its workspace and old paths) on
/// `harness`? Its working directory must be in the workspace and its command the harness.
pub fn owned_by(h: &Holder, harness: &str, paths: &[PathBuf]) -> bool {
    let Some(cwd) = &h.cwd else { return false };
    let cwd = canon(cwd);
    let in_ws = paths.iter().any(|p| {
        let p = canon(p);
        cwd == p || cwd.starts_with(&p)
    });
    let cmd_is_harness = h
        .command
        .split_whitespace()
        .take(2)
        .any(|w| Path::new(w).file_name().is_some_and(|n| n == harness));
    in_ws && cmd_is_harness
}

/// What to do before launching an agent on `port`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortPlan {
    pub port: u16,
    /// A leftover run of this agent to stop first.
    pub stale: Option<u32>,
    /// The port differs from the recorded one: record it.
    pub changed: bool,
}

/// Decide the port for a launch. `recorded` is the agent's port, if any.
pub async fn plan(
    on: &On<'_>,
    recorded: Option<u16>,
    harness: &str,
    paths: &[PathBuf],
    log: &Progress,
) -> Result<PortPlan> {
    if let Some(port) = recorded {
        match holder(on, port).await {
            None => {
                return Ok(PortPlan {
                    port,
                    stale: None,
                    changed: false,
                })
            }
            Some(h) if owned_by(&h, harness, paths) => {
                return Ok(PortPlan {
                    port,
                    stale: Some(h.pid),
                    changed: false,
                })
            }
            Some(h) => log(&format!(
                "port {port} is taken by pid {} ({}); picking another",
                h.pid,
                h.command.split_whitespace().next().unwrap_or("?")
            )),
        }
    }
    for _ in 0..5 {
        let port = free_port()?;
        if holder(on, port).await.is_none() {
            return Ok(PortPlan {
                port,
                stale: None,
                changed: true,
            });
        }
    }
    bail!("no free port found for the agent")
}

/// Stop a leftover agent process: wait `grace` for it to go on its own (a restart just reset
/// its window), then TERM, then KILL. Fails when it is still alive.
pub async fn stop_stale(on: &On<'_>, pid: u32, grace: Duration, log: &Progress) -> Result<()> {
    let p = pid.to_string();
    let alive = |p: String| async move {
        on.exec(&["kill", "-0", &p], None)
            .await
            .map(|o| o.success())
            .unwrap_or(false)
    };
    let wait = |d: Duration, p: String| {
        let alive = &alive;
        async move {
            let steps = (d.as_millis() / 100).max(1);
            for _ in 0..steps {
                if !alive(p.clone()).await {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            !alive(p).await
        }
    };
    if wait(grace, p.clone()).await {
        return Ok(());
    }
    log(&format!("stop leftover agent process {pid}"));
    on.exec(&["kill", "-TERM", &p], None).await.ok();
    if wait(Duration::from_secs(5), p.clone()).await {
        return Ok(());
    }
    on.exec(&["kill", "-KILL", &p], None).await.ok();
    if wait(Duration::from_secs(2), p.clone()).await {
        return Ok(());
    }
    bail!("agent process {pid} still runs after TERM and KILL; stop it and try again")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_holder_lines() {
        assert_eq!(parse_holder(""), None);
        assert_eq!(
            parse_holder("47664\t/w/fix-a\t/opt/homebrew/bin/opencode --port 64380\n"),
            Some(Holder {
                pid: 47664,
                cwd: Some("/w/fix-a".into()),
                command: "/opt/homebrew/bin/opencode --port 64380".into()
            })
        );
        assert_eq!(
            parse_holder("12\t\tnode server.js").unwrap().cwd,
            None,
            "no cwd"
        );
    }

    #[test]
    fn owns_only_its_harness_in_its_workspace() {
        let ws = std::env::temp_dir().join("fleet-ports-ws");
        std::fs::create_dir_all(ws.join("sub")).unwrap();
        let h = |cwd: &Path, cmd: &str| Holder {
            pid: 1,
            cwd: Some(cwd.to_path_buf()),
            command: cmd.into(),
        };
        let paths = vec![ws.clone()];
        assert!(owned_by(
            &h(&ws, "/usr/local/bin/opencode --port 1"),
            "opencode",
            &paths
        ));
        assert!(owned_by(
            &h(&ws.join("sub"), "opencode"),
            "opencode",
            &paths
        ));
        assert!(!owned_by(&h(&ws, "node dev.js"), "opencode", &paths));
        assert!(!owned_by(
            &h(Path::new("/elsewhere"), "opencode"),
            "opencode",
            &paths
        ));
        assert!(!owned_by(
            &Holder {
                pid: 1,
                cwd: None,
                command: "opencode".into()
            },
            "opencode",
            &paths
        ));
    }

    /// A leftover "opencode" listening in its workspace is found as stale and stopped; the
    /// same port held by a stranger is replaced.
    #[tokio::test]
    async fn stale_run_is_stopped_and_strangers_avoided() {
        if std::process::Command::new("lsof")
            .arg("-v")
            .output()
            .is_err()
            || std::process::Command::new("sh")
                .args(["-c", "command -v nc"])
                .output()
                .map(|o| !o.status.success())
                .unwrap_or(true)
        {
            return;
        }
        let adapter = crate::machines::adapters::local::Local::new("laptop");
        let on = On {
            adapter: &adapter,
            id: "laptop".into(),
        };
        let ws = tempfile::tempdir().unwrap();
        let port = free_port().unwrap();
        let child = std::process::Command::new("bash")
            .arg("-c")
            .arg(format!("exec -a opencode nc -l 127.0.0.1 {port}"))
            .current_dir(ws.path())
            .spawn()
            .unwrap();
        // Wait until the listener is fully visible (its cwd and name can lag under load).
        let mut ready = false;
        for _ in 0..100 {
            if holder(&on, port)
                .await
                .is_some_and(|h| owned_by(&h, "opencode", &[ws.path().into()]))
            {
                ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(ready, "listener up");
        let q = super::super::quiet();
        let mine = plan(&on, Some(port), "opencode", &[ws.path().into()], &q)
            .await
            .unwrap();
        assert_eq!(mine.stale, Some(child.id()));
        assert_eq!(mine.port, port);
        let other = plan(&on, Some(port), "claude", &[ws.path().into()], &q)
            .await
            .unwrap();
        assert!(other.changed && other.port != port && other.stale.is_none());
        let pid = child.id();
        // Reap it as its parent would, or it stays a zombie that `kill -0` still sees.
        let mut child = child;
        let reaper = std::thread::spawn(move || child.wait());
        stop_stale(&on, pid, Duration::ZERO, &q).await.unwrap();
        reaper.join().ok();
        assert_eq!(holder(&on, port).await, None);
    }

    /// The real script against a real listener on this machine.
    #[tokio::test]
    async fn finds_a_listener() {
        let adapter = crate::machines::adapters::local::Local::new("laptop");
        let on = On {
            adapter: &adapter,
            id: "laptop".into(),
        };
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        if std::process::Command::new("lsof")
            .arg("-v")
            .output()
            .is_err()
        {
            return; // no lsof here
        }
        let h = holder(&on, port).await.expect("listener found");
        assert_eq!(h.pid, std::process::id());
        drop(l);
        assert_eq!(holder(&on, port).await, None);
        let p = plan(&on, Some(port), "opencode", &[], &super::super::quiet())
            .await
            .unwrap();
        assert_eq!(
            p,
            PortPlan {
                port,
                stale: None,
                changed: false
            }
        );
    }
}
