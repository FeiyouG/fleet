//! A failed launch (spec: tasks, "Failed launch"): what the launch had made, what was undone,
//! and the one error every client shows. The undo itself is in [`super::task`]; this module
//! holds the record, its message and the log file it is appended to.
//!
//! Launches run in the process that asked for them (the CLI, the TUI, the server), so the log
//! is a file of its own: `<data>/launch-errors.log`.

use super::Progress;
use crate::hosts::HostRef;
use chrono::{DateTime, Utc};
use std::fmt;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

/// What a launch made so far, step by step, so a failure can undo exactly that.
#[derive(Debug, Default)]
pub struct Made {
    /// The step running now (the failed one, after a failure).
    pub step: String,
    /// Every step started, with when.
    steps: Vec<(String, Instant)>,
    /// The workspace row reserved for this launch.
    pub ws_id: Option<String>,
    /// The workspace's host session, once fleet asked tmux for it.
    pub session: Option<HostRef>,
    /// The worktree folder, once `git worktree add` succeeded.
    pub worktree: Option<PathBuf>,
    /// A branch this launch created and that nothing else has: deleted on undo. Never set
    /// for a review (detached) or for an existing branch checked out again.
    pub branch: Option<String>,
    /// Warnings during the launch (a model listing that timed out, …): logged as they
    /// happen and kept for the failure record.
    pub notes: Vec<String>,
}

impl Made {
    /// A new step starts (its plain name is what a failure reports).
    pub fn step(&mut self, s: impl Into<String>) {
        let s = s.into();
        self.steps.push((s.clone(), Instant::now()));
        self.step = s;
    }

    /// Log a warning and keep it for the failure record.
    pub fn note(&mut self, log: &Progress, s: String) {
        log(&s);
        self.notes.push(s);
    }

    /// Each step with how long it took (the last one: until now).
    pub fn timeline(&self) -> Vec<String> {
        let now = Instant::now();
        self.steps
            .iter()
            .enumerate()
            .map(|(i, (s, at))| {
                let end = self.steps.get(i + 1).map(|(_, t)| *t).unwrap_or(now);
                format!("{s} ({:.1} s)", end.duration_since(*at).as_secs_f64())
            })
            .collect()
    }
}

/// One cleanup step of a failed launch.
#[derive(Debug, Clone)]
pub struct Cleanup {
    /// `tmux session x`, `worktree ~/…`, `branch wip/x`.
    pub what: String,
    /// `Err(reason)` when it could not be undone.
    pub result: Result<(), String>,
    /// The command that finishes it by hand (shown when it failed).
    pub manual: String,
}

/// A launch that failed: the error every client shows, and what `launch-errors.log` keeps.
#[derive(Debug, Clone)]
pub struct LaunchFailed {
    pub at: DateTime<Utc>,
    pub task: String,
    pub project: String,
    pub machine: String,
    /// The plain name of the step that failed.
    pub step: String,
    /// The full error, with its causes.
    pub cause: String,
    pub cleanup: Vec<Cleanup>,
    /// The command that retries the launch.
    pub retry: String,
    /// The task keeps its prompt (a start task): a retry starts with it again.
    pub prompt_kept: bool,
    pub notes: Vec<String>,
    pub steps: Vec<String>,
    /// What the launch made and deliberately keeps (a cloud machine), said so the user
    /// knows it is there.
    pub kept: Option<String>,
}

impl std::error::Error for LaunchFailed {}

/// Where failures are recorded.
pub fn log_path() -> PathBuf {
    crate::config::data_dir().join("launch-errors.log")
}

fn indent(s: &str, pad: &str) -> String {
    s.lines().collect::<Vec<_>>().join(&format!("\n{pad}"))
}

impl LaunchFailed {
    fn cleanup_line(&self) -> String {
        if self.cleanup.is_empty() {
            return "nothing to undo (no workspace was made)".into();
        }
        self.cleanup
            .iter()
            .map(|c| match &c.result {
                Ok(()) => format!("{} ✓", c.what),
                Err(e) => format!("{} ✗ {e}", c.what),
            })
            .collect::<Vec<_>>()
            .join("  ")
    }

    /// Append this failure to [`log_path`] (best effort) and return it.
    pub fn record(self) -> Self {
        let path = log_path();
        let mut s = format!(
            "=== {}  could not start {} ({}) on {}\nfailed at:  {}\ncause:      {}\ncleaned up: {}\n",
            self.at.to_rfc3339(),
            self.task,
            self.project,
            self.machine,
            self.step,
            indent(&self.cause, "            "),
            self.cleanup_line(),
        );
        for c in self.cleanup.iter().filter(|c| c.result.is_err()) {
            s.push_str(&format!("by hand:    {}\n", c.manual));
        }
        if let Some(k) = &self.kept {
            s.push_str(&format!("kept:       {k}\n"));
        }
        for n in &self.notes {
            s.push_str(&format!("warning:    {}\n", indent(n, "            ")));
        }
        s.push_str(&format!("retry:      {}\nsteps:\n", self.retry));
        for st in &self.steps {
            s.push_str(&format!("  {st}\n"));
        }
        s.push('\n');
        let _ = path
            .parent()
            .map(std::fs::create_dir_all)
            .unwrap_or(Ok(()))
            .and_then(|_| {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
            })
            .and_then(|mut f| f.write_all(s.as_bytes()));
        self
    }
}

impl fmt::Display for LaunchFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const PAD: &str = "              ";
        writeln!(f, "could not start {} ({})", self.task, self.project)?;
        writeln!(f, "  failed at:  {}", self.step)?;
        writeln!(f, "  cause:      {}", indent(&self.cause, PAD))?;
        for n in &self.notes {
            writeln!(f, "  warning:    {}", indent(n, PAD))?;
        }
        writeln!(f, "  cleaned up: {}", self.cleanup_line())?;
        for c in self.cleanup.iter().filter(|c| c.result.is_err()) {
            writeln!(f, "  by hand:    {}", c.manual)?;
        }
        if let Some(k) = &self.kept {
            writeln!(f, "  kept:       {k}")?;
        }
        if self.prompt_kept {
            writeln!(f, "  your prompt is kept. Retry: {}", self.retry)?;
        } else {
            writeln!(f, "  retry: {}", self.retry)?;
        }
        write!(f, "  details: {}", super::txn::tilde(&log_path()))
    }
}

/// Who a failure is reported for: set by the command that started the launch.
pub struct Report<'a> {
    pub task: &'a str,
    pub project: &'a str,
    pub machine: &'a str,
    /// The step to name for an error that happened before [`Made`] tracked anything.
    pub step: &'a str,
    pub retry: String,
    pub prompt_kept: bool,
    /// The machine profile is a cloud one: a machine may have been made for the task, and
    /// it is kept.
    pub remote: bool,
}

/// What a cloud launch keeps when it fails: the task's machine, for the next try.
pub fn kept_machine(name: &str) -> String {
    format!("machine {name} (the task's machine, reused by a retry; `fleet machine ls`)")
}

/// Turn any error of a launch into a recorded [`LaunchFailed`] (one routine for the CLI, the
/// TUI and the server): one from [`super::task::spawn_workspace`] gets the caller's retry
/// command; any other (the machine could not be prepared) names `r.step` and undid nothing.
pub fn report(e: anyhow::Error, r: Report<'_>) -> anyhow::Error {
    let lf = match e.downcast::<LaunchFailed>() {
        Ok(mut lf) => {
            lf.retry = r.retry;
            lf.prompt_kept = r.prompt_kept;
            lf
        }
        Err(e) => LaunchFailed {
            at: Utc::now(),
            task: r.task.into(),
            project: r.project.into(),
            machine: r.machine.into(),
            step: r.step.into(),
            cause: format!("{e:#}"),
            cleanup: vec![],
            retry: r.retry,
            prompt_kept: r.prompt_kept,
            notes: vec![],
            steps: vec![],
            kept: r.remote.then(|| {
                format!(
                    "any {} machine made for this task (`fleet machine ls`)",
                    r.machine
                )
            }),
        },
    };
    anyhow::Error::new(lf.record())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> LaunchFailed {
        LaunchFailed {
            at: Utc::now(),
            task: "wip-oqi0".into(),
            project: "monid-cli".into(),
            machine: "laptop".into(),
            step: "starting the agent in tmux session wip-oqi0+opencode".into(),
            cause: "tmux send-keys: command too long".into(),
            cleanup: vec![
                Cleanup {
                    what: "tmux session wip-oqi0+opencode".into(),
                    result: Ok(()),
                    manual: "tmux kill-session -t =wip-oqi0+opencode".into(),
                },
                Cleanup {
                    what: "branch wip/wip-oqi0".into(),
                    result: Err("not removed: busy".into()),
                    manual: "git -C /r branch -D wip/wip-oqi0".into(),
                },
            ],
            retry: "fleet task reopen wip-oqi0".into(),
            prompt_kept: true,
            notes: vec![
                "could not list opencode modes/models (`opencode models` timed out); not checking"
                    .into(),
            ],
            steps: vec!["creating the worktree (0.2 s)".into()],
            kept: None,
        }
    }

    #[test]
    fn the_message_names_the_step_the_cleanup_and_the_retry() {
        let s = sample().to_string();
        assert!(
            s.starts_with("could not start wip-oqi0 (monid-cli)\n"),
            "{s}"
        );
        assert!(s.contains("failed at:  starting the agent in tmux session wip-oqi0+opencode"));
        assert!(s.contains("cause:      tmux send-keys: command too long"));
        assert!(s.contains("tmux session wip-oqi0+opencode ✓"));
        assert!(s.contains("branch wip/wip-oqi0 ✗ not removed: busy"));
        assert!(s.contains("by hand:    git -C /r branch -D wip/wip-oqi0"));
        assert!(s.contains("warning:    could not list opencode modes/models"));
        assert!(s.contains("your prompt is kept. Retry: fleet task reopen wip-oqi0"));
        assert!(s.contains("details: "));
    }

    #[test]
    fn an_early_error_becomes_a_failure_that_undid_nothing() {
        let e = anyhow::anyhow!("inner").context("outer");
        let lf = match e.downcast::<LaunchFailed>() {
            Ok(_) => panic!(),
            Err(e) => format!("{e:#}"),
        };
        assert_eq!(lf, "outer: inner");
        let mut f = sample();
        f.cleanup.clear();
        f.kept = Some(kept_machine("instabox-x"));
        let s = f.to_string();
        assert!(s.contains("nothing to undo (no workspace was made)"), "{s}");
        assert!(s.contains("kept:       machine instabox-x"), "{s}");
    }
}
