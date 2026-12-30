//! The process host (spec: process-host): keeps a workspace's agent and terminals running on
//! its machine while nobody watches, and tells clients how to view them. tmux is the only
//! implementation. Nothing outside this module (and the TUI's own tmux client) speaks of
//! sessions, windows or panes.
//!
//! Layout: one host session per workspace (its name stored on the workspace row), one window
//! per process: `agent` and each terminal (`term-1`, …). A login shell runs in every window
//! and the program is typed into it, so a process that exits leaves its last screen and a
//! prompt behind (restart types it again). Workspaces made before 0.4 use one window with two
//! panes: `.0` is `term-1`, `.1` the agent. Every viewer (a desktop tab, a phone later)
//! attaches through its own grouped session, `<host>~<viewer>`, so viewers never switch each
//! other's window; viewer sessions hide the status bar and vanish when detached.

use crate::machines::remote::On;
use crate::registry::Layout;
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::path::Path;

/// The agent's process name in its workspace.
pub const AGENT: &str = "agent";

/// A workspace's host group on a machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRef {
    pub group: String,
    pub layout: Layout,
}

impl HostRef {
    pub fn new(group: &str, layout: Layout) -> Self {
        Self {
            group: group.to_string(),
            layout,
        }
    }
}

/// One process the host knows of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostProcess {
    pub group: String,
    pub name: String,
    pub pid: u32,
    /// The foreground command (`zsh` when the program exited and the shell is back).
    pub command: String,
    pub cwd: String,
}

/// A host session name for workspace `ws` of task `task`: `<task>+<ws>` with the characters
/// tmux rejects (`.`, `:`) replaced.
pub fn group_name(task: &str, ws: &str) -> String {
    format!("{task}+{ws}").replace(['.', ':'], "_")
}

/// A viewer session is `<group>~<viewer>`: hidden from listings.
pub fn is_viewer_session(name: &str) -> bool {
    name.contains('~')
}

#[async_trait]
pub trait ProcessHost: Send + Sync {
    /// Start `command` (typed into a login shell; `None` = just the shell) as `name`. A live
    /// process of that name is left alone; a gone window is made again.
    async fn spawn(
        &self,
        at: &HostRef,
        name: &str,
        cwd: &Path,
        command: Option<&str>,
    ) -> Result<()>;
    /// Type `text` into a process and press Enter.
    async fn send_text(&self, at: &HostRef, name: &str, text: &str) -> Result<()>;
    /// End what runs in `name` and leave a fresh shell (stop). The window stays.
    async fn reset(&self, at: &HostRef, name: &str) -> Result<()>;
    /// End one process (`Some`) or the whole group (`None`).
    async fn kill(&self, at: &HostRef, name: Option<&str>) -> Result<()>;
    async fn rename(&self, at: &HostRef, to: &str) -> Result<()>;
    async fn exists(&self, at: &HostRef) -> bool;
    /// The last `lines` of a process's screen.
    async fn capture(&self, at: &HostRef, name: &str, lines: u32) -> Result<String>;
    /// The argv a terminal on the machine runs to view `name` as `viewer` (wrapped by the
    /// machine's tty command for a remote machine).
    fn attach_argv(&self, at: &HostRef, name: &str, viewer: Option<&str>) -> Vec<String>;
    /// fleet's processes and every other session on the machine.
    async fn list(&self) -> Result<Vec<HostProcess>>;
    /// Set a variable for the processes started in the group from now on.
    async fn set_env(&self, at: &HostRef, key: &str, value: &str) -> Result<()>;
    /// A variable of the group (`FLEET_WORKSPACE`: which workspace it hosts).
    async fn env(&self, at: &HostRef, key: &str) -> Option<String>;
}

/// tmux on one machine (this computer through the local adapter, or a cloud machine).
pub struct Tmux<'a> {
    pub on: &'a On<'a>,
}

/// The tmux target of process `name` in a group.
pub fn target(at: &HostRef, name: &str) -> String {
    match (at.layout, name) {
        (Layout::Panes, AGENT) => format!("={}:1.1", at.group),
        (Layout::Panes, "term-1") => format!("={}:1.0", at.group),
        _ => format!("={}:={name}", at.group),
    }
}

/// [`target`] in the form [`crate::tmux::attach`] takes on this computer (`host:window` or
/// `host:1.1`, no `=` markers).
pub fn local_target(at: &HostRef, name: &str) -> String {
    target(at, name)
        .trim_start_matches('=')
        .replacen(":=", ":", 1)
}

fn session(group: &str) -> String {
    format!("={group}:")
}

impl Tmux<'_> {
    async fn tmux(&self, args: &[&str]) -> Result<String> {
        let mut argv = vec!["tmux"];
        argv.extend_from_slice(args);
        self.on.run(&argv, None).await
    }

    async fn ok(&self, args: &[&str]) -> bool {
        let mut argv = vec!["tmux"];
        argv.extend_from_slice(args);
        self.on
            .exec(&argv, None)
            .await
            .map(|o| o.success())
            .unwrap_or(false)
    }

    async fn window_exists(&self, at: &HostRef, name: &str) -> bool {
        if at.layout == Layout::Panes && (name == AGENT || name == "term-1") {
            // Its pane, not just the session: a pane whose shell exited is gone. (A target
            // naming a missing pane resolves to the active one, so compare the index.)
            let want = if name == AGENT { "1" } else { "0" };
            return self
                .tmux(&[
                    "list-panes",
                    "-t",
                    &format!("={}:1", at.group),
                    "-F",
                    "#{pane_index}",
                ])
                .await
                .map(|s| s.lines().any(|l| l.trim() == want))
                .unwrap_or(false);
        }
        self.tmux(&[
            "list-windows",
            "-t",
            &session(&at.group),
            "-F",
            "#{window_name}",
        ])
        .await
        .map(|s| s.lines().any(|l| l == name))
        .unwrap_or(false)
    }
}

fn gone_ok(r: Result<String>) -> Result<()> {
    match r {
        Ok(_) => Ok(()),
        Err(e) if crate::tmux::is_gone(&format!("{e:#}")) => Ok(()),
        Err(e) => Err(e),
    }
}

#[async_trait]
impl ProcessHost for Tmux<'_> {
    async fn spawn(
        &self,
        at: &HostRef,
        name: &str,
        cwd: &Path,
        command: Option<&str>,
    ) -> Result<()> {
        let c = cwd.to_string_lossy().into_owned();
        if !self.exists(at).await {
            self.tmux(&["new-session", "-d", "-s", &at.group, "-n", name, "-c", &c])
                .await?;
            // Keep our window names: programs must not rename them.
            self.tmux(&[
                "set-option",
                "-t",
                &session(&at.group),
                "allow-rename",
                "off",
            ])
            .await
            .ok();
            if at.layout == Layout::Panes && name == AGENT {
                // A two-pane session made anew (its old one is gone, e.g. after a reboot):
                // the session's only pane is `1.0`, the terminal's, so add the agent's `1.1`.
                let win = format!("={}:1", at.group);
                self.tmux(&["split-window", "-h", "-d", "-t", &win, "-c", &c])
                    .await?;
            }
        } else if self.window_exists(at, name).await {
            return Ok(());
        } else if at.layout == Layout::Panes && name == AGENT {
            // An older two-pane session whose agent pane was closed: split it again beside
            // the terminal pane, so it is `1.1` once more.
            let win = format!("={}:1", at.group);
            self.tmux(&["split-window", "-h", "-d", "-t", &win, "-c", &c])
                .await?;
        } else {
            self.tmux(&[
                "new-window",
                "-d",
                "-t",
                &session(&at.group),
                "-n",
                name,
                "-c",
                &c,
            ])
            .await?;
        }
        if let Some(cmd) = command.filter(|c| !c.is_empty()) {
            self.send_text(at, name, cmd).await?;
        }
        Ok(())
    }

    async fn send_text(&self, at: &HostRef, name: &str, text: &str) -> Result<()> {
        let t = target(at, name);
        self.tmux(&["send-keys", "-t", &t, "-l", text]).await?;
        self.tmux(&["send-keys", "-t", &t, "Enter"])
            .await
            .map(|_| ())
    }

    async fn reset(&self, at: &HostRef, name: &str) -> Result<()> {
        let t = target(at, name);
        let verb = if t.contains('.') {
            "respawn-pane"
        } else {
            "respawn-window"
        };
        gone_ok(self.tmux(&[verb, "-k", "-t", &t]).await)
    }

    async fn kill(&self, at: &HostRef, name: Option<&str>) -> Result<()> {
        match name {
            None => gone_ok(
                self.tmux(&["kill-session", "-t", &session(&at.group)])
                    .await,
            ),
            Some(n) => {
                let t = target(at, n);
                let verb = if t.contains('.') {
                    "kill-pane"
                } else {
                    "kill-window"
                };
                gone_ok(self.tmux(&[verb, "-t", &t]).await)
            }
        }
    }

    async fn rename(&self, at: &HostRef, to: &str) -> Result<()> {
        if !self.exists(at).await {
            return Ok(());
        }
        if self.ok(&["has-session", "-t", &format!("={to}")]).await {
            bail!("a host session `{to}` already exists");
        }
        self.tmux(&["rename-session", "-t", &session(&at.group), to])
            .await
            .map(|_| ())
    }

    async fn exists(&self, at: &HostRef) -> bool {
        self.ok(&["has-session", "-t", &format!("={}", at.group)])
            .await
    }

    async fn capture(&self, at: &HostRef, name: &str, lines: u32) -> Result<String> {
        let start = format!("-{lines}");
        self.tmux(&["capture-pane", "-p", "-t", &target(at, name), "-S", &start])
            .await
    }

    fn attach_argv(&self, at: &HostRef, name: &str, viewer: Option<&str>) -> Vec<String> {
        attach_argv(at, name, viewer)
    }

    async fn set_env(&self, at: &HostRef, key: &str, value: &str) -> Result<()> {
        self.tmux(&[
            "set-environment",
            "-t",
            &format!("={}", at.group),
            key,
            value,
        ])
        .await
        .map(|_| ())
    }

    async fn env(&self, at: &HostRef, key: &str) -> Option<String> {
        let out = self
            .tmux(&["show-environment", "-t", &format!("={}", at.group), key])
            .await
            .ok()?;
        // `KEY=value`, or `-KEY` when it was removed.
        out.trim()
            .strip_prefix(&format!("{key}="))
            .map(str::to_string)
    }

    async fn list(&self) -> Result<Vec<HostProcess>> {
        let fmt = "#{session_name}\u{1f}#{window_name}\u{1f}#{pane_index}\u{1f}#{pane_pid}\u{1f}#{pane_current_command}\u{1f}#{pane_current_path}";
        let out = match self.tmux(&["list-panes", "-a", "-F", fmt]).await {
            Ok(s) => s,
            Err(_) => return Ok(vec![]),
        };
        Ok(out
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\u{1f}').collect();
                if f.len() < 6 || is_viewer_session(f[0]) {
                    return None;
                }
                Some(HostProcess {
                    group: f[0].to_string(),
                    name: f[1].to_string(),
                    pid: f[3].parse().ok()?,
                    command: f[4].to_string(),
                    cwd: f[5].to_string(),
                })
            })
            .collect())
    }
}

/// The argv that views `name` in a group: with a viewer id, through its own grouped session
/// (no status bar, destroyed when detached); without, by attaching to the group itself.
pub fn attach_argv(at: &HostRef, name: &str, viewer: Option<&str>) -> Vec<String> {
    let mut v: Vec<String> = vec!["tmux".into()];
    let s = |x: &str| x.to_string();
    match viewer {
        Some(id) => {
            let vs = format!("{}~{id}", at.group);
            v.extend([
                s("new-session"),
                s("-A"),
                s("-t"),
                format!("={}", at.group),
                s("-s"),
                vs.clone(),
                s(";"),
                s("set-option"),
                s("destroy-unattached"),
                s("on"),
                s(";"),
                s("set-option"),
                s("status"),
                s("off"),
            ]);
            let base = at.clone();
            let mine = HostRef {
                group: vs,
                layout: base.layout,
            };
            push_select(&mut v, &mine, name);
        }
        None => {
            v.extend([s("attach"), s("-t"), session(&at.group)]);
            push_select(&mut v, at, name);
        }
    }
    v
}

fn push_select(v: &mut Vec<String>, at: &HostRef, name: &str) {
    let t = target(at, name);
    let (win, pane) = match t.rsplit_once('.') {
        Some((w, _)) if at.layout == Layout::Panes && (name == AGENT || name == "term-1") => {
            (w.to_string(), Some(t.clone()))
        }
        _ => (t.clone(), None),
    };
    v.extend([";".into(), "select-window".into(), "-t".into(), win]);
    if let Some(p) = pane {
        v.extend([";".into(), "select-pane".into(), "-t".into(), p]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_targets() {
        assert_eq!(group_name("fix-a", "claude"), "fix-a+claude");
        assert_eq!(group_name("v1.2", "x:y"), "v1_2+x_y");
        let w = HostRef::new("fix-a+claude", Layout::Windows);
        assert_eq!(target(&w, AGENT), "=fix-a+claude:=agent");
        assert_eq!(target(&w, "term-2"), "=fix-a+claude:=term-2");
        let p = HostRef::new("fix-a", Layout::Panes);
        assert_eq!(target(&p, AGENT), "=fix-a:1.1");
        assert_eq!(target(&p, "term-1"), "=fix-a:1.0");
        assert_eq!(target(&p, "term-2"), "=fix-a:=term-2");
        assert!(is_viewer_session("fix-a+claude~desk1"));
    }

    /// A machine with no tmux sessions that records every command it is asked to run.
    #[derive(Default)]
    struct Recorder {
        calls: std::sync::Mutex<Vec<String>>,
    }

    #[async_trait]
    impl crate::machines::MachineAdapter for Recorder {
        fn provider(&self) -> &'static str {
            "recorder"
        }
        async fn list(&self) -> Result<Vec<crate::machines::MachineRow>> {
            Ok(vec![])
        }
        async fn get(&self, _id: &str) -> Result<crate::machines::MachineRow> {
            bail!("none")
        }
        async fn create(
            &self,
            _spec: &crate::machines::MachineSpec,
        ) -> Result<crate::machines::MachineRow> {
            bail!("none")
        }
        async fn destroy(&self, _id: &str) -> Result<()> {
            Ok(())
        }
        async fn exec(
            &self,
            _id: &str,
            argv: &[String],
            _cwd: Option<&Path>,
        ) -> Result<crate::machines::ExecOut> {
            let line = argv.join(" ");
            let code = i32::from(line.starts_with("tmux has-session"));
            self.calls.lock().unwrap().push(line);
            Ok(crate::machines::ExecOut {
                code,
                ..Default::default()
            })
        }
        async fn tty_command(&self, _id: &str, argv: &[String]) -> Result<Vec<String>> {
            Ok(argv.to_vec())
        }
    }

    #[tokio::test]
    async fn spawn_in_a_new_two_pane_session_makes_the_agent_pane() {
        let rec = Recorder::default();
        let on = On {
            adapter: &rec,
            id: "m".into(),
        };
        let host = Tmux { on: &on };
        let p = HostRef::new("fix-a", Layout::Panes);
        host.spawn(&p, AGENT, Path::new("/w"), Some("opencode"))
            .await
            .unwrap();
        let calls = rec.calls.lock().unwrap().clone();
        let new = calls.iter().position(|c| c.starts_with("tmux new-session"));
        let split = calls
            .iter()
            .position(|c| c == "tmux split-window -h -d -t =fix-a:1 -c /w");
        let typed = calls
            .iter()
            .position(|c| c == "tmux send-keys -t =fix-a:1.1 -l opencode");
        assert!(
            new < split && split < typed && typed.is_some(),
            "new session, then the agent pane 1.1, then the command typed into it: {calls:#?}"
        );

        // The windows layout is unchanged: no split, the command goes to the `agent` window.
        let rec = Recorder::default();
        let on = On {
            adapter: &rec,
            id: "m".into(),
        };
        let w = HostRef::new("fix-a+opencode", Layout::Windows);
        Tmux { on: &on }
            .spawn(&w, AGENT, Path::new("/w"), Some("opencode"))
            .await
            .unwrap();
        let calls = rec.calls.lock().unwrap().clone();
        assert!(!calls.iter().any(|c| c.contains("split-window")));
        assert!(calls.contains(&"tmux send-keys -t =fix-a+opencode:=agent -l opencode".into()));
    }

    #[test]
    fn local_targets() {
        let w = HostRef::new("fix-a+claude", Layout::Windows);
        assert_eq!(local_target(&w, AGENT), "fix-a+claude:agent");
        let p = HostRef::new("fix-a", Layout::Panes);
        assert_eq!(local_target(&p, AGENT), "fix-a:1.1");
        assert_eq!(local_target(&p, "term-1"), "fix-a:1.0");
    }

    #[test]
    fn viewer_argv() {
        let w = HostRef::new("fix-a+claude", Layout::Windows);
        let a = attach_argv(&w, "term-1", Some("d1"));
        assert_eq!(
            a.join(" "),
            "tmux new-session -A -t =fix-a+claude -s fix-a+claude~d1 ; set-option destroy-unattached on ; set-option status off ; select-window -t =fix-a+claude~d1:=term-1"
        );
        let p = HostRef::new("fix-a", Layout::Panes);
        let a = attach_argv(&p, AGENT, None);
        assert_eq!(
            a.join(" "),
            "tmux attach -t =fix-a: ; select-window -t =fix-a:1 ; select-pane -t =fix-a:1.1"
        );
    }
}
