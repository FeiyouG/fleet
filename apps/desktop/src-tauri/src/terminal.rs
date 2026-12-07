//! The Terminal tab: a pseudo-terminal (PTY) running `tmux attach` to an agent's session (or
//! a shell in a worktree), its output streamed to xterm.js as `pty://data` events. Closing the
//! tab ends the PTY only: tmux keeps the session, the same as a detach.

use base64::Engine as _;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, State};

struct Pty {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
}

#[derive(Default)]
pub struct Ptys {
    open: Mutex<HashMap<String, Pty>>,
}

/// What to run in the PTY.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Spec {
    /// Attach to a tmux target (`session:window.pane`) on this computer.
    Tmux { target: String },
    /// `fleet agent attach <name>`: a cloud task (ssh/mosh to its machine).
    Fleet { name: String },
    /// A login shell in a directory.
    Shell { cwd: String },
    /// A process of a task by address (`task/ws` = its agent, `task/ws/term-2`), viewed
    /// through its own grouped viewer session: closing the view ends the viewer only.
    Address { address: String, viewer: String },
}

#[derive(Serialize, Clone)]
struct Data {
    id: String,
    data: String,
}

/// The argv that views an address (a local tmux client, or the machine's tty command).
async fn address_argv(address: &str, viewer: &str) -> Result<Vec<String>, String> {
    let cfg = fleet_core::config::Config::load().map_err(|e| format!("{e:#}"))?;
    let engine = fleet_core::Engine::new(cfg).merged_lookups(false);
    let a = fleet_core::address::Address::parse(address).map_err(|e| format!("{e:#}"))?;
    let plan = fleet_core::cmd::task::attach_command(&engine, &a, Some(viewer))
        .await
        .map_err(|e| format!("{e:#}"))?;
    Ok(plan.argv)
}

fn argv_command(argv: &[String]) -> Result<CommandBuilder, String> {
    let (first, rest) = argv.split_first().ok_or("nothing to run")?;
    let mut c = CommandBuilder::new(first);
    c.args(rest);
    Ok(c)
}

fn command(spec: &Spec) -> Result<CommandBuilder, String> {
    Ok(match spec {
        Spec::Address { .. } => unreachable!("resolved in pty_open"),
        Spec::Tmux { target } => {
            let session = target.split(':').next().unwrap_or(target);
            // Point the session at the agent's pane first, then attach as a new client.
            let mut c = CommandBuilder::new("tmux");
            c.args([
                "attach",
                "-t",
                &fleet_core::tmux::session_target(session),
                ";",
                "select-window",
                "-t",
                target,
                ";",
                "select-pane",
                "-t",
                target,
            ]);
            c
        }
        Spec::Fleet { name } => {
            let bin = crate::connect::fleet_bin().map_err(|e| format!("{e:#}"))?;
            let mut c = CommandBuilder::new(bin);
            c.args(["agent", "attach", name]);
            c
        }
        Spec::Shell { cwd } => {
            let sh = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
            let mut c = CommandBuilder::new(sh);
            c.arg("-l");
            c.cwd(cwd);
            c
        }
    })
}

#[tauri::command]
pub async fn pty_open(
    app: AppHandle,
    ptys: State<'_, Ptys>,
    id: String,
    spec: Spec,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let mut cmd = match &spec {
        Spec::Address { address, viewer } => argv_command(&address_argv(address, viewer).await?)?,
        other => command(other)?,
    };
    let pair = native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| e.to_string())?;
    cmd.env("TERM", "xterm-256color");
    cmd.env_remove("TMUX");
    let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let rid = id.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let data = base64::engine::general_purpose::STANDARD.encode(&buf[..n]);
                    let _ = app.emit(
                        "pty://data",
                        Data {
                            id: rid.clone(),
                            data,
                        },
                    );
                }
            }
        }
        let _ = app.emit("pty://exit", rid);
    });
    ptys.open.lock().expect("ptys").insert(
        id,
        Pty {
            master: pair.master,
            writer,
            child,
        },
    );
    Ok(())
}

#[tauri::command]
pub fn pty_write(ptys: State<'_, Ptys>, id: String, data: String) -> Result<(), String> {
    let mut open = ptys.open.lock().expect("ptys");
    let p = open.get_mut(&id).ok_or("no such terminal")?;
    p.writer
        .write_all(data.as_bytes())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn pty_resize(ptys: State<'_, Ptys>, id: String, cols: u16, rows: u16) -> Result<(), String> {
    let open = ptys.open.lock().expect("ptys");
    let p = open.get(&id).ok_or("no such terminal")?;
    p.master
        .resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn pty_close(ptys: State<'_, Ptys>, id: String) -> Result<(), String> {
    if let Some(mut p) = ptys.open.lock().expect("ptys").remove(&id) {
        let _ = p.child.kill();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmux_attach_points_at_the_agent_pane() {
        let c = command(&Spec::Tmux {
            target: "fix-login-redirect:1.1".into(),
        })
        .unwrap();
        let argv: Vec<String> = c
            .get_argv()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            argv,
            [
                "tmux",
                "attach",
                "-t",
                "=fix-login-redirect:",
                ";",
                "select-window",
                "-t",
                "fix-login-redirect:1.1",
                ";",
                "select-pane",
                "-t",
                "fix-login-redirect:1.1"
            ]
        );
    }
}
