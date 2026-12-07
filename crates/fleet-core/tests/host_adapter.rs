//! tmux is reached only through the process-host adapter (spec: process-host): the local
//! helpers in `tmux.rs` and the `ProcessHost` in `hosts.rs`. Anything else that runs a tmux
//! command bypasses names, viewer sessions and layouts, so this fails the build.
//!
//! A line may opt out with a `host-adapter: ok` comment saying why (a tool check that tmux is
//! installed, not a call into it). Test code is skipped.

use std::path::{Path, PathBuf};

/// A tmux command spelled out: an argv literal or a process started as `tmux`.
fn runs_tmux(line: &str) -> bool {
    let l = line.replace(' ', "");
    l.contains("[\"tmux\",")
        || l.contains("&[\"tmux\"")
        || l.contains("new(\"tmux\")")
        || l.contains("\"tmux\".into()")
        || l.contains("vec![\"tmux\"")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn tmux_is_reached_only_through_the_host_adapter() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = vec![];
    for d in [
        "crates/fleet-core/src",
        "crates/fleet/src",
        "apps/desktop/src-tauri/src",
    ] {
        rust_files(&root.join(d), &mut files);
    }
    let adapter = ["src/tmux.rs", "src/hosts.rs"];
    let mut found = vec![];
    for f in &files {
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(f)
            .to_string_lossy()
            .replace('\\', "/");
        if adapter.iter().any(|a| rel.ends_with(a)) || rel.ends_with("tests.rs") {
            continue;
        }
        let text = std::fs::read_to_string(f).unwrap();
        // Test modules sit at the end of a file in this codebase: stop there.
        let code = text.split("#[cfg(test)]").next().unwrap_or(&text);
        for (i, line) in code.lines().enumerate() {
            if runs_tmux(line) && !line.contains("host-adapter: ok") {
                found.push(format!("{rel}:{}: {}", i + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "tmux called outside the host adapter (move it into tmux.rs or hosts.rs):\n{}",
        found.join("\n")
    );
}

#[test]
fn the_check_sees_a_call() {
    assert!(runs_tmux(r#"Command::new("tmux").args(["ls"])"#));
    assert!(runs_tmux(r#"on.run(&["tmux", "kill-session"], None)"#));
    assert!(!runs_tmux(r#"tool("tmux", &["-V"], "sessions")"#));
}
