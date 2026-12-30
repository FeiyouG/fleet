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
use anyhow::{bail, Context, Result};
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

/// A name as it goes into a launch file's name: only letters, digits, `-`, `_` and `+` (no
/// `/`, no `..`).
fn file_part(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The folder launch files are saved in on the machine: `<data>/launch`.
async fn launch_dir(on: &On<'_>) -> Result<String> {
    Ok(format!("{}/launch", on.data_dir().await?))
}

/// The file a process's launch line is saved in on its machine: `<data>/launch/<group>.sh`
/// for the agent, `<group>.<name>.sh` for a terminal. It stays after the launch (it shows
/// what the process was started with) and is replaced by the next launch.
pub async fn launch_file(on: &On<'_>, group: &str, name: &str) -> Result<String> {
    let dir = launch_dir(on).await?;
    let g = file_part(group);
    Ok(if name == AGENT {
        format!("{dir}/{g}.sh")
    } else {
        format!("{dir}/{g}.{}.sh", file_part(name))
    })
}

/// Save `line` to `file`, readable by its owner only (it holds the prompt), in a folder only
/// the owner can open.
async fn save_line(on: &On<'_>, file: &str, line: &str) -> Result<()> {
    let bytes = format!("{line}\n").into_bytes();
    let dir = Path::new(file)
        .parent()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    if on.is_local() {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        std::fs::create_dir_all(&dir)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(file)?;
        // A file from an older fleet keeps its mode on open: set it.
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f.write_all(&bytes)?;
        return Ok(());
    }
    on.run(
        &["sh", "-c", r#"mkdir -p "$1" && chmod 700 "$1""#, "sh", &dir],
        None,
    )
    .await?;
    on.write_file(file, bytes).await?;
    on.run(&["chmod", "600", file], None).await.map(|_| ())
}

/// What is typed to run a saved launch line in the window's shell, as if the line itself had
/// been typed (same shell, its exports kept). Not `. <file>`: bash and sh run a sourced
/// command so that it outlives the window's hangup, and `fleet stop` would leave it running.
/// `command cat --`: an alias or function named `cat` (to `bat`, say) is not used.
pub fn run_file(file: &str) -> String {
    format!("eval \"$(command cat -- {})\"", shell_words::quote(file))
}

/// Remove a group's launch files (its workspace is closed). Best effort.
pub async fn remove_launch_files(on: &On<'_>, group: &str) {
    let Ok(dir) = launch_dir(on).await else {
        return;
    };
    let script = r#"rm -f "$1/$2.sh" "$1/$2".*.sh"#;
    on.exec(&["sh", "-c", script, "sh", &dir, &file_part(group)], None)
        .await
        .ok();
}

/// [`remove_launch_files`] on this computer, without a machine adapter (local close).
pub fn remove_local_launch_files(group: &str) {
    let dir = crate::config::data_dir().join("launch");
    let g = file_part(group);
    std::fs::remove_file(dir.join(format!("{g}.sh"))).ok();
    let pre = format!("{g}.");
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with(&pre) && n.ends_with(".sh") {
                std::fs::remove_file(e.path()).ok();
            }
        }
    }
}

/// Rename a group's launch files with the group (`fleet task rename`). Best effort.
pub async fn rename_launch_files(on: &On<'_>, from: &str, to: &str) {
    let Ok(dir) = launch_dir(on).await else {
        return;
    };
    let script = r#"for f in "$1/$2.sh" "$1/$2".*.sh; do [ -e "$f" ] && mv -f "$f" "$1/$3${f#"$1/$2"}"; done; true"#;
    on.exec(
        &[
            "sh",
            "-c",
            script,
            "sh",
            &dir,
            &file_part(from),
            &file_part(to),
        ],
        None,
    )
    .await
    .ok();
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
    /// Run `line` in the shell of process `name` (a launch, a restart): saved to its launch
    /// file and run from there, since one tmux command is capped at about 16 KB and a long
    /// prompt is part of the line.
    pub async fn run_saved(&self, at: &HostRef, name: &str, line: &str) -> Result<()> {
        let file = launch_file(self.on, &at.group, name).await?;
        save_line(self.on, &file, line)
            .await
            .with_context(|| format!("saving the launch line to {file}"))?;
        self.send_text(at, name, &run_file(&file)).await
    }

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
            self.run_saved(at, name, cmd).await?;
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

    /// A machine that records every command and file write; no session exists yet.
    #[derive(Default)]
    struct Rec {
        calls: std::sync::Mutex<Vec<Vec<String>>>,
        files: std::sync::Mutex<Vec<(String, Vec<u8>)>>,
    }

    #[async_trait]
    impl crate::machines::MachineAdapter for Rec {
        fn provider(&self) -> &'static str {
            "rec"
        }
        async fn list(&self) -> Result<Vec<crate::machines::interfaces::MachineRow>> {
            Ok(vec![])
        }
        async fn get(&self, _id: &str) -> Result<crate::machines::interfaces::MachineRow> {
            bail!("no")
        }
        async fn create(
            &self,
            _spec: &crate::machines::interfaces::MachineSpec,
        ) -> Result<crate::machines::interfaces::MachineRow> {
            bail!("no")
        }
        async fn destroy(&self, _id: &str) -> Result<()> {
            Ok(())
        }
        async fn exec(
            &self,
            _id: &str,
            argv: &[String],
            _cwd: Option<&Path>,
        ) -> Result<crate::machines::interfaces::ExecOut> {
            self.calls.lock().unwrap().push(argv.to_vec());
            let (code, stdout) = match argv.get(1).map(String::as_str) {
                Some("has-session") | Some("list-windows") => (1, String::new()),
                Some("-c") => (0, "/home/u".to_string()),
                _ => (0, String::new()),
            };
            Ok(crate::machines::interfaces::ExecOut {
                code,
                stdout,
                stderr: String::new(),
            })
        }
        async fn tty_command(&self, _id: &str, argv: &[String]) -> Result<Vec<String>> {
            Ok(argv.to_vec())
        }
        async fn write_file(&self, _id: &str, path: &str, bytes: Vec<u8>) -> Result<()> {
            self.files.lock().unwrap().push((path.into(), bytes));
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_long_launch_line_is_saved_and_only_the_file_is_typed() {
        let rec = Rec::default();
        let on = On {
            adapter: &rec,
            id: "m".into(),
        };
        // 20 KB with a newline inside, as a long prompt makes it.
        let line = format!(
            "opencode --prompt '{}\n{}'",
            "a".repeat(10_000),
            "b".repeat(10_000)
        );
        let at = HostRef::new("wip-oqi0+opencode", Layout::Windows);
        Tmux { on: &on }
            .spawn(&at, AGENT, Path::new("/w"), Some(&line))
            .await
            .unwrap();
        let file = "/home/u/.local/share/fleet/launch/wip-oqi0+opencode.sh";
        let files = rec.files.lock().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, file);
        assert_eq!(files[0].1, format!("{line}\n").into_bytes());
        let calls = rec.calls.lock().unwrap();
        let typed: Vec<&Vec<String>> = calls
            .iter()
            .filter(|c| c.get(1).map(String::as_str) == Some("send-keys"))
            .collect();
        assert_eq!(
            typed[0].last().unwrap(),
            &format!("eval \"$(command cat -- {file})\"")
        );
        assert_eq!(typed[1].last().unwrap(), "Enter");
        // No tmux command comes near tmux's limit.
        assert!(calls.iter().filter(|c| c[0] == "tmux").all(|c| c
            .iter()
            .map(String::len)
            .sum::<usize>()
            < 1000));
    }

    /// A restart (the window is there, its shell waits) also runs a long line from its file:
    /// a resumed agent hears the whole brief again when it changed, prompt included.
    #[tokio::test]
    async fn a_long_restart_line_is_saved_too() {
        let rec = Rec::default();
        let on = On {
            adapter: &rec,
            id: "m".into(),
        };
        let line = format!("opencode --session s --prompt '{}'", "c".repeat(17_000));
        let at = HostRef::new("v1_2+opencode", Layout::Windows);
        Tmux { on: &on }.run_saved(&at, AGENT, &line).await.unwrap();
        let files = rec.files.lock().unwrap();
        assert_eq!(
            files[0].0,
            "/home/u/.local/share/fleet/launch/v1_2+opencode.sh"
        );
        assert_eq!(files[0].1.len(), line.len() + 1);
        let calls = rec.calls.lock().unwrap();
        // The folder is made private before the file is written, the file after.
        assert!(calls
            .iter()
            .any(|c| c.iter().any(|a| a.contains("chmod 700"))));
        assert!(calls
            .iter()
            .any(|c| c[..2] == ["chmod".to_string(), "600".into()]));
        assert!(calls.iter().filter(|c| c[0] == "tmux").all(|c| c
            .iter()
            .map(String::len)
            .sum::<usize>()
            < 1000));
    }

    #[test]
    fn launch_file_names_stay_in_the_folder() {
        assert_eq!(file_part("a/../b+c"), "a____b+c");
        assert_eq!(file_part("fix-a+opencode"), "fix-a+opencode");
    }

    /// A two-pane session made anew gets its agent pane `1.1` before the line is typed.
    #[tokio::test]
    async fn spawn_in_a_new_two_pane_session_makes_the_agent_pane() {
        let rec = Rec::default();
        let on = On {
            adapter: &rec,
            id: "m".into(),
        };
        let p = HostRef::new("fix-a", Layout::Panes);
        Tmux { on: &on }
            .spawn(&p, AGENT, Path::new("/w"), Some("opencode"))
            .await
            .unwrap();
        let calls: Vec<String> = rec
            .calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.join(" "))
            .collect();
        let typed_line =
            "tmux send-keys -t =fix-a:1.1 -l eval \"$(command cat -- /home/u/.local/share/fleet/launch/fix-a.sh)\"";
        let new = calls.iter().position(|c| c.starts_with("tmux new-session"));
        let split = calls
            .iter()
            .position(|c| c == "tmux split-window -h -d -t =fix-a:1 -c /w");
        let typed = calls.iter().position(|c| c == typed_line);
        assert!(
            new.is_some() && new < split && split < typed,
            "new session, then the agent pane 1.1, then the line typed into it: {calls:#?}"
        );

        // The windows layout is unchanged: no split, the line goes to the `agent` window.
        let rec = Rec::default();
        let on = On {
            adapter: &rec,
            id: "m".into(),
        };
        let w = HostRef::new("fix-a+opencode", Layout::Windows);
        Tmux { on: &on }
            .spawn(&w, AGENT, Path::new("/w"), Some("opencode"))
            .await
            .unwrap();
        let calls: Vec<String> = rec
            .calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.join(" "))
            .collect();
        assert!(!calls.iter().any(|c| c.contains("split-window")));
        assert!(calls.contains(
            &"tmux send-keys -t =fix-a+opencode:=agent -l eval \"$(command cat -- /home/u/.local/share/fleet/launch/fix-a+opencode.sh)\"".to_string()
        ));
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
