//! Process tree: find agent processes, their cwd, and which tmux pane hosts them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Debug, Clone)]
pub struct Proc {
    pub pid: u32,
    pub ppid: Option<u32>,
    pub name: String,
    pub cwd: Option<PathBuf>,
    pub cmdline: Vec<String>,
}

pub struct ProcTable {
    by_pid: HashMap<u32, Proc>,
}

impl ProcTable {
    pub fn snapshot() -> Self {
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cwd(UpdateKind::Always)
                .with_cmd(UpdateKind::Always),
        );
        let by_pid = sys
            .processes()
            .iter()
            .map(|(pid, p)| {
                let pid = pid.as_u32();
                (
                    pid,
                    Proc {
                        pid,
                        ppid: p.parent().map(Pid::as_u32),
                        name: p.name().to_string_lossy().into_owned(),
                        cwd: p.cwd().map(Path::to_path_buf),
                        cmdline: p
                            .cmd()
                            .iter()
                            .map(|a| a.to_string_lossy().into_owned())
                            .collect(),
                    },
                )
            })
            .collect();
        Self { by_pid }
    }

    pub fn from_procs(procs: Vec<Proc>) -> Self {
        Self {
            by_pid: procs.into_iter().map(|p| (p.pid, p)).collect(),
        }
    }

    pub fn get(&self, pid: u32) -> Option<&Proc> {
        self.by_pid.get(&pid)
    }

    /// Processes whose name equals `name` (exact, e.g. `opencode`).
    pub fn named(&self, name: &str) -> Vec<&Proc> {
        let mut v: Vec<_> = self.by_pid.values().filter(|p| p.name == name).collect();
        v.sort_by_key(|p| p.pid);
        v
    }

    /// Walk up the parent chain from `pid`; return the first ancestor (or self) whose pid
    /// is in `candidates`. Used to map an agent process to the tmux pane shell that spawned it.
    pub fn ancestor_in(&self, pid: u32, candidates: &HashMap<u32, usize>) -> Option<usize> {
        let mut cur = Some(pid);
        let mut hops = 0;
        while let Some(p) = cur {
            if let Some(&i) = candidates.get(&p) {
                return Some(i);
            }
            cur = self
                .by_pid
                .get(&p)
                .and_then(|x| x.ppid)
                .filter(|&pp| pp != p && pp != 0);
            hops += 1;
            if hops > 64 {
                break;
            }
        }
        None
    }

    /// `pid` and every ancestor of it, nearest first.
    pub fn ancestors(&self, pid: u32) -> Vec<u32> {
        let mut v = vec![];
        let mut cur = Some(pid);
        while let Some(p) = cur {
            if v.contains(&p) || v.len() > 64 {
                break;
            }
            v.push(p);
            cur = self
                .by_pid
                .get(&p)
                .and_then(|x| x.ppid)
                .filter(|&pp| pp != 0);
        }
        v
    }

    pub fn is_alive(&self, pid: u32) -> bool {
        self.by_pid.contains_key(&pid)
    }

    /// `pid` plus every process below it in the tree.
    pub fn descendants(&self, pid: u32) -> Vec<u32> {
        let mut out = vec![pid];
        let mut i = 0;
        while i < out.len() {
            let cur = out[i];
            for p in self.by_pid.values() {
                if p.ppid == Some(cur) && !out.contains(&p.pid) {
                    out.push(p.pid);
                }
            }
            i += 1;
        }
        out
    }
}

/// Memory a process owns, in bytes: on macOS its physical footprint (what Activity Monitor
/// shows as "Memory", compressed and swapped pages included), elsewhere its resident set.
/// `None` when the process is gone or not readable.
#[cfg(target_os = "macos")]
pub fn footprint(pid: u32) -> Option<u64> {
    let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
    let r = unsafe {
        libc::proc_pid_rusage(
            pid as libc::c_int,
            libc::RUSAGE_INFO_V2,
            &mut info as *mut libc::rusage_info_v2 as *mut libc::rusage_info_t,
        )
    };
    (r == 0 && info.ri_phys_footprint > 0).then_some(info.ri_phys_footprint)
}

#[cfg(not(target_os = "macos"))]
pub fn footprint(pid: u32) -> Option<u64> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let kb: u64 = s
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()?;
    Some(kb * 1024)
}

/// When `pid` started, `None` when it is gone.
pub fn started_at(pid: u32) -> Option<chrono::DateTime<chrono::Utc>> {
    let mut sys = System::new();
    let p = Pid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[p]),
        true,
        ProcessRefreshKind::nothing(),
    );
    let secs = sys.process(p)?.start_time();
    chrono::DateTime::from_timestamp(secs as i64, 0)
}

/// `1.1 GB`, `412 MB`: the memory column of `fleet ls --agents` and the TUI.
pub fn human_bytes(b: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let f = b as f64;
    if f >= GB {
        format!("{:.1} GB", f / GB)
    } else {
        format!("{:.0} MB", f / MB)
    }
}

/// Canonicalise, falling back to the input when the path no longer exists.
pub fn canon(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// Canonicalise the parent only, keeping the last component as written. Needed for a path
/// that is itself a symlink (a renamed worktree's old path): `canon` would follow it.
pub fn canon_keep_leaf(p: &Path) -> PathBuf {
    match (p.parent(), p.file_name()) {
        (Some(parent), Some(leaf)) => canon(parent).join(leaf),
        _ => canon(p),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footprint_of_self() {
        let b = footprint(std::process::id()).expect("own footprint");
        assert!(b > 1024 * 1024, "{b}");
        assert_eq!(footprint(u32::MAX - 1), None);
        let s = started_at(std::process::id()).expect("own start");
        assert!(s <= chrono::Utc::now() && s > chrono::Utc::now() - chrono::Duration::hours(1));
    }

    #[test]
    fn human() {
        assert_eq!(human_bytes(1_181_116_006), "1.1 GB");
        assert_eq!(human_bytes(412 * 1024 * 1024), "412 MB");
    }

    #[test]
    fn ancestor_walk() {
        let t = ProcTable::from_procs(vec![
            Proc {
                pid: 1,
                ppid: None,
                name: "launchd".into(),
                cwd: None,
                cmdline: vec![],
            },
            Proc {
                pid: 10,
                ppid: Some(1),
                name: "zsh".into(),
                cwd: None,
                cmdline: vec![],
            },
            Proc {
                pid: 20,
                ppid: Some(10),
                name: "opencode".into(),
                cwd: None,
                cmdline: vec![],
            },
            Proc {
                pid: 30,
                ppid: Some(20),
                name: "bun".into(),
                cwd: None,
                cmdline: vec![],
            },
        ]);
        let mut c = HashMap::new();
        c.insert(10u32, 7usize);
        assert_eq!(t.ancestor_in(30, &c), Some(7));
        assert_eq!(t.ancestor_in(20, &c), Some(7));
        assert_eq!(t.ancestor_in(1, &c), None);
    }
}
