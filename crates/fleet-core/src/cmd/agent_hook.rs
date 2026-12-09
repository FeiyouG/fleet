//! `fleet agent-hook <agent>`: the Claude Code / Codex hook handler. See `agents::hooks`.

use crate::agents::hooks;

use anyhow::Result;

pub fn run(agent: &str, hold: bool) -> Result<()> {
    // The hook runs as `sh -c "fleet agent-hook claude"` (shell form) or directly (exec
    // form). The agent process is the nearest ancestor that is not a shell.
    let pid = agent_pid();
    if hold {
        return run_hold(pid);
    }
    hooks::run_from_stdin(agent, pid)
}

/// `fleet agent-hook <agent> --hold`: while a chat is open for the agent and no terminal shows
/// it, wait for the chat to answer this prompt (`agents::held`). Prints the decision, or
/// nothing to let the harness ask in its dialog (at once when nobody watches the chat).
/// Never fails the harness: any error means "ask in the dialog".
fn run_hold(pid: u32) -> Result<()> {
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)?;
    let Ok(event) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(());
    };
    use crate::agents::held;
    if let Ok(Some(out)) = held::hold(pid, &event, held::HOLD, held::terminal_in_view) {
        println!("{out}");
    }
    Ok(())
}

#[cfg(unix)]
fn agent_pid() -> u32 {
    let procs = crate::procs::ProcTable::snapshot();
    let mut cur = std::os::unix::process::parent_id();
    for _ in 0..8 {
        match procs.get(cur) {
            Some(p) if matches!(p.name.as_str(), "sh" | "bash" | "zsh" | "dash" | "fish") => {
                match p.ppid {
                    Some(pp) => cur = pp,
                    None => break,
                }
            }
            _ => break,
        }
    }
    cur
}

#[cfg(not(unix))]
fn agent_pid() -> u32 {
    0
}
