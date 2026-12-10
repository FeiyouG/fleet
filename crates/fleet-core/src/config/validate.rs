//! Config validation. Two classes:
//!
//! - **fatal**: fleet cannot run (no agents, the default agent is not defined, an unknown
//!   harness, two tasks on one key, …). The TUI shows them in a blocking popup and quits;
//!   the CLI exits 1.
//! - **warnings**: fleet runs, the affected item is skipped or greyed (binary not on PATH, a
//!   skill or repo path that does not exist, an unknown key — probably a typo).

use super::{Config, On};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Default, Clone)]
pub struct Issues {
    pub fatal: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn check(cfg: &Config) -> Issues {
    let mut i = Issues::default();
    let known = crate::agents::KNOWN;

    // No agents / no default agent: fleet still opens (you can add projects and look around),
    // but nothing can be started. Starting a task says exactly what to add.
    if cfg.agents.is_empty() {
        i.warnings.push(format!(
            "no agent configured: add agents = {{ opencode = {{ harness = \"opencode\" }} }} and defaults = {{ agent = \"opencode\" }} to init.lua (harnesses: {}; see README › Getting started)",
            known.join(", ")
        ));
    }
    for (name, a) in &cfg.agents {
        match &a.harness {
            None => i.fatal.push(format!(
                "agents.{name}: `harness` is required (one of {}); only an agent named after a harness may omit it",
                known.join(", ")
            )),
            Some(h) if !known.contains(&h.as_str()) => i.fatal.push(format!(
                "agents.{name}: unknown harness \"{h}\" (known: {})",
                known.join(", ")
            )),
            _ => {}
        }
        if a.sandbox.is_some() {
            i.warnings.push(format!(
                "agents.{name}.sandbox is no longer used: modes (plan | build | yolo) decide the harness's sandbox; remove it"
            ));
        }
    }
    for p in &cfg.projects {
        for (name, a) in &p.agents {
            if let Some(h) = &a.harness {
                if !known.contains(&h.as_str()) {
                    i.fatal.push(format!(
                        "projects.{}.agents.{name}: unknown harness \"{h}\"",
                        p.name
                    ));
                }
            }
            if cfg.agent(name, Some(p)).is_none() {
                i.fatal.push(format!(
                    "projects.{}.agents.{name}: not a global agent and no `harness` given",
                    p.name
                ));
            }
        }
    }

    // defaults.agent (global and per project) must resolve to an agent.
    let check_default_agent = |where_: &str, d: &super::Defaults, project| -> Option<String> {
        match cfg.agent(&d.agent, project) {
            Some(_) => None,
            None => Some(format!(
                "{where_}: agent \"{}\" is not defined (agents: {})",
                d.agent,
                cfg.agent_names(project).join(", ")
            )),
        }
    };
    if cfg.defaults.agent.is_empty() {
        if !cfg.agents.is_empty() {
            i.fatal.push(format!(
                "defaults.agent is not set; pick one of your agents: defaults = {{ agent = \"{}\" }}",
                cfg.agents.keys().next().unwrap()
            ));
        }
    } else if let Some(e) = check_default_agent("defaults.agent", &cfg.defaults, None) {
        i.fatal.push(e);
    }
    if crate::agents::Mode::parse(&cfg.defaults.mode).is_none() {
        i.fatal
            .push("defaults.mode is empty; use plan, build, yolo or a harness mode name".into());
    }
    for p in &cfg.projects {
        let d = cfg.defaults_for(Some(p));
        if d.agent.is_empty() {
            continue;
        }
        if let Some(e) =
            check_default_agent(&format!("projects.{}.defaults.agent", p.name), &d, Some(p))
        {
            i.fatal.push(e);
        }
    }

    // machines: a built-in provider each; defaults.machine (global and per project) resolves.
    let providers = crate::machines::PROVIDERS;
    for (name, m) in &cfg.machines {
        match &m.provider {
            None => i.fatal.push(format!(
                "machines.{name}: `provider` is required (one of {})",
                providers.join(", ")
            )),
            Some(p) if !providers.contains(&p.as_str()) => i.fatal.push(format!(
                "machines.{name}: unknown provider \"{p}\" (known: {})",
                providers.join(", ")
            )),
            _ => {}
        }
    }
    // credentials: one source and a target each; profiles name defined ones.
    i.fatal.extend(crate::credentials::adapters::problems(cfg));
    for (name, m) in &cfg.machines {
        let listed = m.credentials.clone().unwrap_or_default();
        for c in &listed {
            if !cfg.credentials.contains_key(c) {
                i.fatal.push(format!(
                    "machines.{name}.credentials: \"{c}\" is not defined (credentials: {})",
                    if cfg.credentials.is_empty() {
                        "none".to_string()
                    } else {
                        cfg.credentials
                            .keys()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                ));
            }
        }
        if !listed.is_empty() && m.provider.as_deref() == Some("local") {
            i.warnings.push(format!(
                "machines.{name}.credentials: not pushed to a `local` machine (this computer already has them)"
            ));
        }
        // Resolved targets of the listed credentials (definition errors are reported above).
        let resolved: Vec<(String, crate::credentials::Targets)> = listed
            .iter()
            .filter_map(|c| {
                let d = cfg.credentials.get(c)?;
                let r = crate::credentials::adapters::resolve(c, d).ok()?;
                Some((c.clone(), r.credential.targets))
            })
            .collect();
        let files = m.files.clone().unwrap_or_default();
        let secrets = m.secrets.clone().unwrap_or_default();
        let mut paths: BTreeMap<String, String> = BTreeMap::new();
        let mut envs: BTreeMap<String, String> = BTreeMap::new();
        let mut hosts: BTreeMap<String, String> = BTreeMap::new();
        for (c, t) in &resolved {
            // A pushed credential needs somewhere to go on the machine.
            if t.is_empty() {
                i.fatal.push(format!(
                    "machines.{name}.credentials: \"{c}\" has no target; give credentials.{c} env = \"VAR\", path = \"home/relative/path\" and/or git = \"host\""
                ));
            }
            if let Some(p) = &t.path {
                // A credential and an InstaBox file secret writing the same file: two sources
                // for one file, and fleet would move the provider's mounted copy aside.
                if files.contains_key(p) {
                    i.fatal.push(format!(
                        "machines.{name}: credential \"{c}\" and files both write ~/{p}; remove one (credentials replaces files)"
                    ));
                }
                if let Some(other) = paths.insert(p.clone(), c.clone()) {
                    i.fatal.push(format!(
                        "machines.{name}.credentials: \"{other}\" and \"{c}\" both write ~/{p}"
                    ));
                }
            }
            if let Some(e) = &t.env {
                // The pushed value would replace the proxy's placeholder in every shell, so
                // the agent would see the real token the proxy secret exists to hide.
                if secrets.contains(e) {
                    i.fatal.push(format!(
                        "machines.{name}: credential \"{c}\" exports ${e}, which is also a proxy secret in secrets; the pushed value would replace the placeholder, so remove one"
                    ));
                }
                if let Some(other) = envs.insert(e.clone(), c.clone()) {
                    i.fatal.push(format!(
                        "machines.{name}.credentials: \"{other}\" and \"{c}\" both export ${e}"
                    ));
                }
            }
            for h in &t.git {
                if let Some(other) = hosts.insert(h.clone(), c.clone()) {
                    i.fatal.push(format!(
                        "machines.{name}.credentials: \"{other}\" and \"{c}\" both answer git for {h}"
                    ));
                }
            }
        }
        if let Some(k) = &m.api_key {
            if !cfg.credentials.contains_key(k) {
                i.fatal.push(format!(
                    "machines.{name}.api_key: \"{k}\" is not defined (a name under credentials)"
                ));
            }
            if m.provider.as_deref() == Some("local") {
                i.warnings.push(format!(
                    "machines.{name}.api_key: a `local` machine has no API"
                ));
            }
            // fleet's own key reaches every machine of the provider account: an agent holding
            // it could create, read and delete all of them.
            if listed.contains(k) {
                i.warnings.push(format!(
                    "machines.{name}: \"{k}\" is both the api_key and pushed to the machines, so every agent holds the key to all of them; push a separate restricted key instead"
                ));
            }
        }
    }
    let machine_where = std::iter::once(("defaults.machine".to_string(), None)).chain(
        cfg.projects
            .iter()
            .map(|p| (format!("projects.{}.defaults.machine", p.name), Some(p))),
    );
    for (where_, project) in machine_where {
        let d = cfg.defaults_for(project);
        if cfg.machine(&d.machine).is_none() {
            i.fatal.push(format!(
                "{where_}: machine \"{}\" is not defined (machines: {})",
                d.machine,
                cfg.machines.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
    }

    // projects: unique names, existing repos.
    let mut seen = BTreeMap::new();
    for p in &cfg.projects {
        if seen.insert(p.name.clone(), ()).is_some() {
            i.fatal
                .push(format!("projects: name \"{}\" is used twice", p.name));
        }
        if !p.repo.exists() {
            i.warnings.push(format!(
                "projects.{}: repo {} does not exist",
                p.name,
                p.repo.display()
            ));
        }
    }

    // tasks: resolvable, valid `on`, unique keys per project scope.
    let scopes: Vec<Option<&super::Project>> = std::iter::once(None)
        .chain(cfg.projects.iter().map(Some))
        .collect();
    for scope in scopes {
        let where_ = match scope {
            None => String::new(),
            Some(p) => format!(" (project {})", p.name),
        };
        let mut by_key: BTreeMap<String, String> = BTreeMap::new();
        for (name, _) in cfg.tasks_for(scope) {
            if RESERVED_PRESETS.contains(&name.as_str()) {
                i.fatal.push(format!(
                    "preset name \"{name}\" is reserved{where_} (it is a `fleet task` verb); rename it"
                ));
            }
        }
        for (name, r) in cfg.tasks_for(scope) {
            match r {
                Err(e) if cfg.agents.is_empty() => {
                    let _ = (name, e); // already one warning for the whole config
                }
                Err(e) => i.fatal.push(format!("tasks.{name}{where_}: {e:#}")),
                Ok(t) => {
                    debug_assert!(matches!(t.on, On::Project | On::Review));
                    if let Some(k) = &t.key {
                        if t.enabled {
                            if let Some(other) = by_key.insert(k.clone(), name.clone()) {
                                i.fatal.push(format!(
                                    "tasks{where_}: `{other}` and `{name}` both use key \"{k}\""
                                ));
                            }
                        }
                    }
                    for s in &t.skills {
                        if let Some(w) = skill_problem(s) {
                            i.warnings.push(format!("tasks.{name}{where_}: {w}"));
                        }
                    }
                }
            }
        }
    }

    // agents: binaries on PATH (a missing one greys the agent out, it does not stop fleet).
    for a in cfg.agents_for(None) {
        if a.enabled && !on_path(&a.bin) {
            i.warnings.push(format!(
                "agents.{}: `{}` not found on PATH — install {} or set bin",
                a.name, a.bin, a.harness
            ));
        }
    }

    i.fatal.sort();
    i.fatal.dedup();
    i.warnings.sort();
    i.warnings.dedup();
    i
}

/// A skill must be an existing `SKILL.md` with a `name:` front-matter line (what every harness
/// uses to register it).
pub fn skill_problem(path: &Path) -> Option<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Some(format!("skill {} does not exist", path.display()));
    };
    let has_name = text
        .lines()
        .take(20)
        .any(|l| l.trim_start().starts_with("name:"));
    (!has_name).then(|| {
        format!(
            "skill {} has no `name:` front-matter; agents will not find it",
            path.display()
        )
    })
}

/// Name of the skill from its front-matter, else the folder name.
pub fn skill_name(path: &Path) -> String {
    if let Ok(text) = std::fs::read_to_string(path) {
        for l in text.lines().take(20) {
            if let Some(n) = l.trim_start().strip_prefix("name:") {
                return n.trim().trim_matches('"').to_string();
            }
        }
    }
    path.parent()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

pub fn on_path(bin: &str) -> bool {
    if bin.contains('/') {
        return Path::new(bin).exists();
    }
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}

/// Preset names that would clash with `fleet task <verb>` while `fleet task <preset>` works.
pub const RESERVED_PRESETS: &[&str] = &["edit", "rename", "reopen", "gc", "adopt"];

// ───────────────────────── unknown keys ─────────────────────────

const TOP: &[&str] = &[
    "defaults",
    "agents",
    "tasks",
    "presets",
    "keys",
    "projects",
    "machines",
    "credentials",
    "server",
    "agent_args",
];
const CREDENTIAL: &[&str] = &[
    "cmd",
    "file",
    "from_env",
    "env",
    "path",
    "git",
    "git_user",
    "strip_refresh",
];
const SERVER: &[&str] = &[
    "enabled",
    "auto_start",
    "exit_unattached_secs",
    "unattached_refresh_secs",
    "listen",
    "review_detail_cache",
    "credentials_secs",
    "stop_agents_after_hours",
];
const DEFAULTS: &[&str] = &[
    "agent",
    "machine",
    "mode",
    "left_pane",
    "terminal",
    "preset",
    "brief",
    "brief_review",
    "nvim_pane",
    "notify",
    "refresh_secs",
    "review_ttl_secs",
    "system",
];
const AGENT: &[&str] = &[
    "harness", "enabled", "bin", "args", "model", "skills", "system", "sandbox",
];
const TASK: &[&str] = &[
    "key",
    "on",
    "enabled",
    "agent",
    "machine",
    "mode",
    "model",
    "skills",
    "instructions",
    "prompt",
    "label",
];
const MACHINE: &[&str] = &[
    "provider",
    "api_key",
    "api_key_env",
    "api_url",
    "template",
    "snapshot",
    "size",
    "per_task",
    "idle_min",
    "max_run_min",
    "secrets",
    "files",
    "env",
    "workdir",
    "mosh",
    "publish_key",
    "publish_secs",
    "fleet_source",
    "fleet_ref",
    "setup",
    "credentials",
];
const PROJECT: &[&str] = &[
    "name",
    "repo",
    "worktrees",
    "reviews",
    "base",
    "defaults",
    "agents",
    "tasks",
    "presets",
    "keys",
];

/// Keys the schema does not know, each with the closest known one — a typo would otherwise
/// be silently ignored.
pub fn unknown_keys(v: &Value) -> Vec<String> {
    let mut out = vec![];
    let obj = |v: &Value, path: &str, allowed: &[&str], out: &mut Vec<String>| {
        if let Value::Object(m) = v {
            for k in m.keys() {
                if !allowed.contains(&k.as_str()) {
                    out.push(match closest(k, allowed) {
                        Some(c) => format!("{path}{k}: unknown key (did you mean `{c}`?)"),
                        None => format!("{path}{k}: unknown key"),
                    });
                }
            }
        }
    };
    obj(v, "", TOP, &mut out);
    obj(&v["defaults"], "defaults.", DEFAULTS, &mut out);
    obj(&v["server"], "server.", SERVER, &mut out);
    if let Value::Object(agents) = &v["agents"] {
        for (n, a) in agents {
            obj(a, &format!("agents.{n}."), AGENT, &mut out);
        }
    }
    if let Value::Object(tasks) = &v["tasks"] {
        for (n, t) in tasks {
            obj(t, &format!("tasks.{n}."), TASK, &mut out);
        }
    }
    if let Value::Object(machines) = &v["machines"] {
        for (n, m) in machines {
            obj(m, &format!("machines.{n}."), MACHINE, &mut out);
        }
    }
    if let Value::Object(creds) = &v["credentials"] {
        for (n, c) in creds {
            obj(c, &format!("credentials.{n}."), CREDENTIAL, &mut out);
        }
    }
    if let Value::Array(projects) = &v["projects"] {
        for p in projects {
            let name = p["name"].as_str().unwrap_or("?");
            let pre = format!("projects.{name}.");
            obj(p, &pre, PROJECT, &mut out);
            obj(
                &p["defaults"],
                &format!("{pre}defaults."),
                DEFAULTS,
                &mut out,
            );
            if let Value::Object(agents) = &p["agents"] {
                for (n, a) in agents {
                    obj(a, &format!("{pre}agents.{n}."), AGENT, &mut out);
                }
            }
            if let Value::Object(tasks) = &p["tasks"] {
                for (n, t) in tasks {
                    obj(t, &format!("{pre}tasks.{n}."), TASK, &mut out);
                }
            }
        }
    }
    out
}

fn closest<'a>(k: &str, allowed: &[&'a str]) -> Option<&'a str> {
    allowed
        .iter()
        .map(|a| (edit_distance(k, a), *a))
        .filter(|(d, _)| *d <= 2)
        .min_by_key(|(d, _)| *d)
        .map(|(_, a)| a)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur.push((prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_keys_with_suggestions() {
        let v = json!({"defualts": {}, "defaults": {"moed": 1}, "tasks": {"x": {"skilz": []}},
                       "projects": [{"name": "p", "repo": "/r", "revews": "x"}]});
        let w = unknown_keys(&v);
        assert!(w
            .iter()
            .any(|s| s.contains("defualts") && s.contains("`defaults`")));
        assert!(w
            .iter()
            .any(|s| s.contains("defaults.moed") && s.contains("`mode`")));
        assert!(w
            .iter()
            .any(|s| s.contains("tasks.x.skilz") && s.contains("`skills`")));
        assert!(w
            .iter()
            .any(|s| s.contains("projects.p.revews") && s.contains("`reviews`")));
    }

    #[test]
    fn skill_front_matter() {
        let d = std::env::temp_dir().join(format!("fleet-skill-{}", std::process::id()));
        std::fs::create_dir_all(d.join("good")).unwrap();
        std::fs::write(d.join("good/SKILL.md"), "---\nname: good-skill\n---\n# x").unwrap();
        std::fs::write(d.join("bad.md"), "# no front matter").unwrap();
        assert_eq!(skill_problem(&d.join("good/SKILL.md")), None);
        assert_eq!(skill_name(&d.join("good/SKILL.md")), "good-skill");
        assert!(skill_problem(&d.join("bad.md")).unwrap().contains("name:"));
        assert!(skill_problem(&d.join("none.md"))
            .unwrap()
            .contains("does not exist"));
        std::fs::remove_dir_all(d).ok();
    }
}
