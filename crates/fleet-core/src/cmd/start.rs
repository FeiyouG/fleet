//! `fleet new` as the older callers (TUI popups, the desktop app, `fleet agent start`) call
//! it: options in, a [`Started`] out. The work is [`super::task::new_task`].

use super::task::{self, AgentChoice, NewOpts};
use super::Progress;
use crate::registry::Registry;
use crate::snapshot::Engine;
use anyhow::Result;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct StartOpts {
    pub name: Option<String>,
    pub prompt: String,
    pub repo: String,
    /// Preset (`presets.<name>`); `None` = `defaults.preset`.
    pub task: Option<String>,
    /// Agent name; `None` = the preset's / defaults.agent.
    pub agent: Option<String>,
    /// `plan` | `build` | `yolo` | a harness mode; `None` = the preset's / defaults.mode.
    pub mode: Option<String>,
    /// Model in the harness's naming; `None` = the preset's / agent's, else the CLI's default.
    pub model: Option<String>,
    /// `Some(list)` replaces the preset's skills (`Some(vec![])` = none).
    pub skills: Option<Vec<PathBuf>>,
    pub base: Option<String>,
    /// Override `defaults.terminal` for this start: `Some(None)` = bare shell. (Kept for the
    /// callers; the terminal command now comes from config.)
    pub left_pane: Option<Option<String>>,
    /// Machine profile (`machines.<name>`); `None` = the preset's / defaults.machine.
    pub machine: Option<String>,
    pub attach: bool,
}

#[derive(Debug, Clone)]
pub struct Started {
    pub agent: String,
    pub slug: String,
    pub branch: String,
    pub path: PathBuf,
    /// The workspace's host session.
    pub tmux_session: String,
    pub port: u16,
    /// The machine it runs on (`laptop`, `instabox-fix-a`).
    pub machine: String,
    /// `task/workspace`.
    pub address: String,
}

/// Fail when an open task already uses `slug`, on any machine.
pub fn check_unique(reg: &Registry, slug: &str) -> Result<()> {
    task::check_unique(reg, slug)
}

pub async fn start(engine: &Engine, opts: StartOpts, log: &Progress) -> Result<Started> {
    let c = task::new_task(
        engine,
        NewOpts {
            name: opts.name,
            prompt: opts.prompt,
            project: opts.repo,
            preset: opts.task,
            choice: AgentChoice {
                agent: opts.agent,
                mode: opts.mode,
                model: opts.model,
                skills: opts.skills,
                machine: opts.machine,
            },
            base: opts.base,
            context: None,
            review: None,
            attach: opts.attach,
        },
        log,
    )
    .await?;
    Ok(Started {
        agent: c.agent.unwrap_or_default(),
        slug: c.task,
        branch: c.branch.unwrap_or_default(),
        path: c.path,
        tmux_session: c.host,
        port: c.port.unwrap_or(0),
        machine: c.machine,
        address: c.address,
    })
}
