//! Running fleet's tmux and git commands on a machine, plus the one-time machine setup.
//!
//! These are the same commands the local helpers (`tmux.rs`, `worktrees/git.rs`) run, sent
//! through [`MachineAdapter::exec`]. tmux is required on every machine; `prepare` installs it
//! when missing and sets `base-index 1` (panes stay 0-based) so `<slug>:1.0` is the shell and
//! `<slug>:1.1` the agent, as fleet addresses them on the laptop.

use super::interfaces::{ExecOut, MachineAdapter, MachineRow, MachineSpec, MachineState, Size};
use crate::config::MachineConfig;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where a profile keeps repos and worktrees (InstaBox HOME is `/data/home`).
pub const DEFAULT_WORKDIR: &str = "/data/home/src";

/// A machine plus the id of one machine of it: what commands run on.
pub struct On<'a> {
    pub adapter: &'a dyn MachineAdapter,
    pub id: String,
}

impl On<'_> {
    pub async fn exec(&self, argv: &[&str], cwd: Option<&Path>) -> Result<ExecOut> {
        let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        self.adapter.exec(&self.id, &argv, cwd).await
    }

    /// Run and return stdout; a non-zero exit is an error naming the command.
    pub async fn run(&self, argv: &[&str], cwd: Option<&Path>) -> Result<String> {
        let out = self.exec(argv, cwd).await?;
        out.ok(&argv.join(" "))
    }

    pub async fn bash(&self, script: &str) -> Result<String> {
        self.run(&["bash", "-lc", script], None).await
    }

    pub fn is_local(&self) -> bool {
        self.adapter.provider() == "local"
    }

    /// Write `bytes` to the absolute `path` on the machine (parent folders made).
    pub async fn write_file(&self, path: &str, bytes: Vec<u8>) -> Result<()> {
        self.adapter.write_file(&self.id, path, bytes).await
    }

    /// fleet's data folder on the machine: this computer's [`crate::config::data_dir`], else
    /// `$HOME/.local/share/fleet` there.
    pub async fn data_dir(&self) -> Result<String> {
        if self.is_local() {
            return Ok(crate::config::data_dir().to_string_lossy().into_owned());
        }
        let home = self.run(&["sh", "-c", "printf %s \"$HOME\""], None).await?;
        let home = home.trim_end();
        if home.is_empty() {
            bail!("no $HOME on the machine");
        }
        Ok(format!("{home}/.local/share/fleet"))
    }

    // ── git (same arguments as `crate::worktrees::git`) ──

    pub async fn fetch(&self, repo: &Path, remote: &str, refspec: &str) -> Result<()> {
        self.run(&["git", "fetch", "--quiet", remote, refspec], Some(repo))
            .await
            .map(|_| ())
    }

    pub async fn worktree_add_branch(
        &self,
        repo: &Path,
        path: &Path,
        branch: &str,
        start: &str,
    ) -> Result<()> {
        let p = path.to_string_lossy();
        self.run(
            &["git", "worktree", "add", "-b", branch, &p, start],
            Some(repo),
        )
        .await
        .map(|_| ())
    }

    pub async fn worktree_add_detached(&self, repo: &Path, path: &Path, rev: &str) -> Result<()> {
        let p = path.to_string_lossy();
        self.run(&["git", "worktree", "add", "--detach", &p, rev], Some(repo))
            .await
            .map(|_| ())
    }
}

/// Paths of a project on a machine.
pub struct Layout {
    pub workdir: PathBuf,
    /// The main clone.
    pub repo: PathBuf,
}

impl Layout {
    pub fn new(cfg: &MachineConfig, project: &str) -> Self {
        let workdir = PathBuf::from(cfg.workdir.as_deref().unwrap_or(DEFAULT_WORKDIR));
        Self {
            repo: workdir.join(project),
            workdir,
        }
    }
    pub fn worktree(&self, slug: &str) -> PathBuf {
        self.workdir.join("wt").join(slug)
    }
}

/// `git@host:group/repo.git` / `ssh://git@host/group/repo` -> `https://host/group/repo.git`.
/// Machines reach forges over HTTPS with a proxied token, never with your SSH key.
pub fn https_url(origin: &str) -> String {
    let o = origin.trim();
    if o.starts_with("https://") {
        return o.to_string();
    }
    let rest = o
        .strip_prefix("ssh://")
        .map(|r| {
            r.split_once('@')
                .map(|(_, h)| h)
                .unwrap_or(r)
                .replacen('/', ":", 1)
        })
        .or_else(|| o.split_once('@').map(|(_, h)| h.to_string()))
        .unwrap_or_else(|| o.to_string());
    let (host, path) = rest.split_once(':').unwrap_or((&rest, ""));
    // `host:2222:path` from an ssh:// URL with a port: drop the port.
    let path = match path.split_once(':') {
        Some((port, p)) if port.chars().all(|c| c.is_ascii_digit()) => p,
        _ => path,
    };
    let path = path.trim_start_matches('/');
    let path = if path.ends_with(".git") {
        path.to_string()
    } else {
        format!("{path}.git")
    };
    format!("https://{host}/{path}")
}

/// Deliver credentials read earlier to the machine, logging what happened
/// (`credentials on instabox-fix-a: pushed gitlab, opencode`). Nothing to deliver logs nothing.
pub async fn deliver_credentials(
    on: &On<'_>,
    machine_name: &str,
    creds: &crate::credentials::Values,
    log: &crate::cmd::Progress,
) -> Result<()> {
    if creds.is_empty() {
        return Ok(());
    }
    let r = crate::credentials::deliver(on.adapter, &on.id, creds)
        .await
        .with_context(|| format!("pushing credentials to {machine_name}"))?;
    log(&format!("credentials on {machine_name}: {}", r.label()));
    Ok(())
}

/// Shell text that loads fleet-pushed credentials, for the variable-based git credential
/// helpers below (which run outside login shells): a rotated token reaches running agents on
/// their next git call. A host with a credential's own `git` target keeps that helper.
const LOAD_CREDS: &str = "[ -r /dev/shm/fleet/creds/env.sh ] && . /dev/shm/fleet/creds/env.sh";

/// One-time, idempotent machine setup for a project: tmux (window base-index 1), lsof (the publisher finds a waiting plan by its port), git
/// credentials that read the pushed or proxied tokens, and the main clone.
pub async fn prepare(on: &On<'_>, layout: &Layout, origin: &str) -> Result<()> {
    let url = https_url(origin);
    let q = |p: &Path| shell_words::quote(&p.to_string_lossy()).into_owned();
    let script = format!(
        r#"set -e
{load}
missing=""
command -v tmux >/dev/null 2>&1 || missing="$missing tmux"
command -v lsof >/dev/null 2>&1 || missing="$missing lsof"
[ -z "$missing" ] || {{ sudo apt-get update -qq && sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq $missing >/dev/null; }}
[ -f ~/.tmux.conf ] || printf "set -g base-index 1\n" > ~/.tmux.conf
fleet_git() {{ git config --global --get-all "credential.https://$1.helper" 2>/dev/null | grep -q {mark}; }}
if [ -n "$GITLAB_TOKEN" ] && ! fleet_git gitlab.com; then git config --global credential.https://gitlab.com.helper '!f() {{ {load}; echo username=oauth2; echo "password=$GITLAB_TOKEN"; }}; f'; fi
if [ -n "${{GITHUB_TOKEN:-$GH_TOKEN}}" ] && ! fleet_git github.com; then git config --global credential.https://github.com.helper '!f() {{ {load}; echo username=x-access-token; echo "password=${{GITHUB_TOKEN:-$GH_TOKEN}}"; }}; f'; fi
mkdir -p {wt}
[ -d {repo}/.git ] || git clone --quiet {url} {repo}
"#,
        load = LOAD_CREDS,
        mark = crate::credentials::layout::GIT_MARK,
        wt = q(&layout.workdir.join("wt")),
        repo = q(&layout.repo),
        url = shell_words::quote(&url),
    );
    on.bash(&script)
        .await
        .with_context(|| format!("preparing {} for {}", on.id, layout.repo.display()))?;
    Ok(())
}

/// What the in-machine fleet needs to know about itself (`~/.config/fleet/machine.json`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MachineFile {
    pub id: String,
    pub provider: String,
    pub api_url: Option<String>,
    pub api_key_env: String,
    pub workdir: String,
    pub publish_secs: u64,
}

impl MachineFile {
    pub fn path() -> PathBuf {
        crate::config::config_dir().join("machine.json")
    }
    pub fn load() -> Result<Self> {
        let p = Self::path();
        let s = std::fs::read_to_string(&p)
            .with_context(|| format!("{} (not a fleet machine?)", p.display()))?;
        Ok(serde_json::from_str(&s)?)
    }
}

/// Give the machine its own fleet config (the agent and project of this task, merged with
/// what earlier tasks added) and start the state publisher when fleet is installed there
/// and the machine holds a provider key. Returns whether the publisher runs.
pub async fn configure_fleet(
    on: &On<'_>,
    cfg: &MachineConfig,
    layout: &Layout,
    project: &str,
    agent: &crate::config::ResolvedAgent,
) -> Result<bool> {
    let key_env = cfg
        .api_key_env
        .clone()
        .unwrap_or_else(|| "INSTABOX_API_KEY".into());
    let mf = MachineFile {
        id: on.id.clone(),
        provider: cfg.provider.clone(),
        api_url: cfg.api_url.clone(),
        api_key_env: key_env.clone(),
        workdir: layout.workdir.to_string_lossy().into_owned(),
        publish_secs: cfg.publish_secs,
    };
    let lua_str = |s: &str| format!("{s:?}");
    let agent_line = format!(
        "[{}] = {{ harness = {}, bin = {} }},\n",
        lua_str(&agent.name),
        lua_str(&agent.harness),
        lua_str(&agent.bin)
    );
    let project_line = format!(
        "{{ name = {}, repo = {}, worktrees = {} }},\n",
        lua_str(project),
        lua_str(&layout.repo.to_string_lossy()),
        lua_str(&layout.workdir.join("wt").to_string_lossy())
    );
    let q = |s: &str| shell_words::quote(s).into_owned();
    let script = format!(
        r#"set -e
d="${{XDG_CONFIG_HOME:-$HOME/.config}}/fleet"
mkdir -p "$d/agents" "$d/projects"
printf %s {agent_line} > "$d/agents/{agent_file}.lua"
printf %s {project_line} > "$d/projects/{project_file}.lua"
printf %s {machine_json} > "$d/machine.json"
first=$(ls "$d/agents" | head -1 | sed 's/\.lua$//')
{{ echo "return {{"; echo "  agents = {{"; cat "$d"/agents/*.lua; echo "  }},";
   echo "  defaults = {{ agent = \"$first\" }},"; echo "  projects = {{"; cat "$d"/projects/*.lua; echo "  }},"; echo "}}"; }} > "$d/init.lua"
{start}"#,
        start = publisher_start(&key_env),
        agent_line = q(&agent_line),
        project_line = q(&project_line),
        machine_json = q(&serde_json::to_string(&mf)?),
        agent_file = if crate::slug::is_valid(&agent.name) {
            agent.name.as_str()
        } else {
            "agent"
        },
        project_file = if crate::slug::is_valid(project) {
            project
        } else {
            "project"
        },
    );
    let out = on.bash(&script).await?;
    Ok(out.contains("publishing"))
}

/// A name no other fleet process uses right now (temporary files).
fn unique() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{n}", std::process::id())
}

/// A gzipped tar of the folder `dir` (archived under its own name), symlinks resolved: a
/// skill linked from elsewhere on this computer arrives as plain files. `excludes` are tar
/// patterns.
pub async fn tar_folder(dir: &Path, excludes: &[&str]) -> Result<Vec<u8>> {
    let dir = dir
        .canonicalize()
        .with_context(|| format!("{} does not exist", dir.display()))?;
    let parent = dir.parent().context("no parent folder")?;
    let base = dir.file_name().context("no folder name")?.to_string_lossy();
    let tgz = std::env::temp_dir().join(format!("fleet-{}.tgz", unique()));
    let mut cmd = tokio::process::Command::new("tar");
    cmd.arg("czhf").arg(&tgz);
    for e in excludes {
        cmd.args(["--exclude", e]);
    }
    cmd.arg("-C").arg(parent).arg(&*base);
    let st = cmd.status().await.context("running tar")?;
    let bytes = std::fs::read(&tgz);
    std::fs::remove_file(&tgz).ok();
    if !st.success() {
        bail!("tar of {} failed", dir.display());
    }
    Ok(bytes?)
}

/// Unpack a [`tar_folder`] archive of folder `src_name` to `$HOME/<dest_rel>` on the machine,
/// replacing what was there. (Renaming happens on the machine: bsdtar and GNU tar spell
/// "store under another name" differently.)
pub async fn unpack_folder(
    on: &On<'_>,
    bytes: Vec<u8>,
    src_name: &str,
    dest_rel: &str,
) -> Result<()> {
    let tmp = format!("/tmp/fleet-upload-{}.tgz", unique());
    on.adapter.write_file(&on.id, &tmp, bytes).await?;
    let q = |s: &str| shell_words::quote(s).into_owned();
    let script = format!(
        r#"set -e
dest="$HOME"/{dest}
x=$(mktemp -d)
tar xzf {tmp} -C "$x"
rm -f {tmp}
rm -rf "$dest"
mkdir -p "$(dirname "$dest")"
mv "$x"/{src} "$dest"
rm -rf "$x"
"#,
        dest = q(dest_rel),
        tmp = q(&tmp),
        src = q(src_name),
    );
    on.bash(&script).await.map(|_| ())
}

/// Copy each skill (an absolute `SKILL.md` path on this computer) into `skills_rel` (a skill
/// folder of the harness, relative to the machine's home) as `<name>/`, symlinks resolved.
/// Returns the names the agent loads them by; a skill that fails to copy is logged and left
/// out (as on the laptop, where a skill that can't be linked is not loaded).
pub async fn ship_skills(
    on: &On<'_>,
    skills: &[PathBuf],
    skills_rel: &str,
    log: &crate::cmd::Progress,
) -> Vec<String> {
    let mut names = vec![];
    for sk in skills {
        let name = crate::config::validate::skill_name(sk);
        let r = async {
            let folder = sk.parent().context("the skill has no folder")?;
            let src = folder
                .canonicalize()
                .with_context(|| format!("{} does not exist", folder.display()))?;
            let src_name = src
                .file_name()
                .context("no folder name")?
                .to_string_lossy()
                .into_owned();
            let bytes = tar_folder(&src, &[".git", "node_modules"]).await?;
            unpack_folder(on, bytes, &src_name, &format!("{skills_rel}/{name}")).await
        }
        .await;
        match r {
            Ok(()) => names.push(name),
            Err(e) => log(&format!("skill {}: {e:#}; not loaded", sk.display())),
        }
    }
    names
}

/// `dir` (a harness skill folder on this computer) relative to this computer's home, which
/// is where the same folder is on a machine; `None` when it is outside home.
pub fn home_relative(dir: &Path) -> Option<String> {
    dir.strip_prefix(crate::config::home())
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
}

/// The `provider/model` names `opencode models` lists on the machine, from `cwd` (a repo's
/// `opencode.json` can add providers).
pub async fn opencode_models(on: &On<'_>, bin: &str, cwd: &Path) -> Result<Vec<String>> {
    let out = on
        .run(
            &[
                "bash",
                "-lc",
                &format!("{} models", shell_words::quote(bin)),
            ],
            Some(cwd),
        )
        .await?;
    Ok(out
        .lines()
        .map(str::trim)
        .filter(|l| l.contains('/') && !l.contains(' '))
        .map(String::from)
        .collect())
}

/// Why `model` can't run on `machine`, or `None` when `models` lists it. opencode does not
/// refuse an unknown `--model`: it falls back to any provider it has a login for (a pushed
/// `GITLAB_TOKEN` is enough for GitLab Duo), so fleet checks first.
pub fn missing_model(model: &str, models: &[String], machine: &str) -> Option<String> {
    if models.iter().any(|m| m == model) {
        return None;
    }
    let provider = model.split('/').next().unwrap_or(model);
    let mut providers: Vec<&str> = models.iter().filter_map(|m| m.split('/').next()).collect();
    providers.dedup();
    providers.sort_unstable();
    providers.dedup();
    let offers = if providers.is_empty() {
        "no model at all".to_string()
    } else {
        format!("models of {}", providers.join(", "))
    };
    Some(format!(
        "opencode on {machine} can't use {model} (it offers {offers}). Give the machine the \
         `{provider}` login and the plugin that provides it: list the login file in \
         `credentials` (e.g. opencode = {{ file = \"~/.local/share/opencode/auth.json\" }}) and \
         build the profile's snapshot with `fleet machine snapshot` (it copies your opencode \
         config and plugins)"
    ))
}

/// Your opencode config made fit for a machine: plugins given as a path on this computer are
/// dropped (they don't exist there), and MCP servers the machine's own config defines (e.g. a
/// template's) are kept when yours doesn't name them. Returns the config and the dropped
/// plugins; `None` when your config is not plain JSON (then it is copied as is).
pub fn machine_opencode_config(
    laptop: &str,
    machine: Option<&str>,
) -> Option<(String, Vec<String>)> {
    let mut cfg: serde_json::Value = serde_json::from_str(laptop).ok()?;
    let mut dropped = vec![];
    if let Some(list) = cfg.get_mut("plugin").and_then(|p| p.as_array_mut()) {
        list.retain(|p| match p.as_str() {
            Some(s) if s.starts_with('/') || s.starts_with("~/") || s.starts_with("file:") => {
                dropped.push(s.to_string());
                false
            }
            _ => true,
        });
    }
    let theirs = machine
        .and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok())
        .and_then(|m| m.get("mcp").and_then(|x| x.as_object()).cloned());
    if let (Some(theirs), Some(obj)) = (theirs, cfg.as_object_mut()) {
        let mcp = obj.entry("mcp").or_insert_with(|| serde_json::json!({}));
        if let Some(mcp) = mcp.as_object_mut() {
            for (k, v) in theirs {
                mcp.entry(k).or_insert(v);
            }
        }
    }
    Some((serde_json::to_string_pretty(&cfg).ok()?, dropped))
}

/// Shell text that starts `fleet machine publish` once (when fleet is installed and the
/// provider key variable is set) and prints `publishing`. A pid file says whether it runs, not
/// `pgrep -f`: the script's own command line holds the words pgrep would look for, so it
/// always matched itself and the publisher never started.
pub fn publisher_start(key_env: &str) -> String {
    format!(
        r#"if command -v fleet >/dev/null 2>&1 && [ -n "${{{key_env}:-}}" ]; then
  pf="$HOME/.local/share/fleet/publish.pid"
  if ! {{ [ -f "$pf" ] && kill -0 "$(cat "$pf")" 2>/dev/null; }}; then
    mkdir -p "$HOME/.local/share/fleet"
    nohup fleet machine publish >"$HOME/.local/share/fleet/publish.log" 2>&1 </dev/null &
    echo $! > "$pf"
  fi
  echo publishing
fi
"#
    )
}

/// What `fleet machine doctor` checks: (tool, present).
pub async fn doctor(on: &On<'_>, harness: &str) -> Result<Vec<(String, bool)>> {
    let mut out = vec![];
    // doctor checks these are installed; it never runs tmux.
    let tools = ["tmux", "git", harness]; // host-adapter: ok
    for tool in tools {
        let ok = on
            .exec(&["bash", "-lc", &format!("command -v {tool}")], None)
            .await?
            .success();
        out.push((tool.to_string(), ok));
    }
    Ok(out)
}

/// Run a terminal command from [`MachineAdapter::tty_command`] for the user: in a new
/// window of your tmux when fleet runs inside tmux, else in this terminal.
pub async fn open_tty(cmd: &[String], title: &str) -> Result<()> {
    if cmd.is_empty() {
        bail!("empty terminal command");
    }
    if crate::tmux::inside_tmux() {
        return crate::tmux::open_window(title, &shell_words::join(cmd)).await;
    }
    let st = std::process::Command::new(&cmd[0])
        .args(&cmd[1..])
        .status()
        .with_context(|| format!("running {}", cmd[0]))?;
    if !st.success() {
        bail!("{} exited with {st}", cmd[0]);
    }
    Ok(())
}

/// A create request from a profile.
pub fn spec_for(cfg: &MachineConfig, name: &str) -> MachineSpec {
    MachineSpec {
        name: name.to_string(),
        profile: cfg.name.clone(),
        template: cfg.template.clone(),
        snapshot: cfg.snapshot.clone(),
        size: cfg.size.map(|s| Size {
            vcpus: s.vcpus,
            mem_mib: s.mem_mib,
        }),
        idle_after: cfg.idle_min.map(|m| Duration::from_secs(m as u64 * 60)),
        max_run_min: cfg.max_run_min,
        secrets: cfg.secrets.clone(),
        files: cfg.files.clone(),
        env_secrets: cfg
            .publish_key
            .iter()
            .map(|k| {
                (
                    cfg.api_key_env
                        .clone()
                        .unwrap_or_else(|| "INSTABOX_API_KEY".into()),
                    k.clone(),
                )
            })
            .collect(),
        env: cfg.env.clone(),
        metadata: Default::default(),
    }
}

/// Metadata key a per-task sandbox carries: the task's record id (spec: tasks, "Cloud
/// sandboxes per task"). The sandbox is found by it, never by its name.
pub const TASK_TAG: &str = "fleet.task";

/// The machine for a new workspace of task `task_id` (named `task_name` now): for `per_task`,
/// the sandbox tagged with the task (woken when paused), else a new one named after the task
/// and tagged; otherwise a live machine of the profile (woken when paused) or a new
/// `<profile>-<n>`.
pub async fn acquire(
    cfg: &MachineConfig,
    adapter: &dyn MachineAdapter,
    task_id: &str,
    task_name: &str,
    log: &crate::cmd::Progress,
) -> Result<MachineRow> {
    let existing = adapter.list().await?;
    if cfg.per_task {
        let mine = existing.iter().find(|m| {
            m.metadata.get(TASK_TAG).map(String::as_str) == Some(task_id)
                && !matches!(m.state, MachineState::Gone)
        });
        if let Some(m) = mine {
            if !m.state.is_running() {
                log(&format!("resume machine {} (task {task_name})", m.name));
                adapter.resume(&m.id).await?;
            }
            return adapter.get(&m.id).await;
        }
        // Fixed at creation: a later rename of the task does not rename the sandbox.
        let mut name = machine_name(&cfg.name, task_name);
        if existing.iter().any(|m| m.name == name) {
            // Another task once had this name: keep both apart.
            name = machine_name(&cfg.name, &format!("{task_name}-{}", short_hash(task_id)));
        }
        log(&format!("create machine {name} ({})", cfg.provider));
        let mut spec = spec_for(cfg, &name);
        spec.metadata.insert(TASK_TAG.into(), task_id.into());
        return adapter.create(&spec).await;
    }
    let live = existing.iter().find(|m| {
        m.profile() == Some(cfg.name.as_str())
            && !matches!(m.state, MachineState::Gone | MachineState::Error { .. })
    });
    if let Some(m) = live {
        if !m.state.is_running() {
            log(&format!("resume machine {}", m.name));
            adapter.resume(&m.id).await?;
        }
        return adapter.get(&m.id).await;
    }
    let name = (1..)
        .map(|n| machine_name(&cfg.name, &n.to_string()))
        .find(|n| !existing.iter().any(|m| &m.name == n))
        .expect("an unused name");
    log(&format!("create machine {name} ({})", cfg.provider));
    adapter.create(&spec_for(cfg, &name)).await
}

/// Longest machine name a provider takes (InstaBox: 63).
pub const NAME_MAX: usize = 63;

fn short_hash(s: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    format!("{:06x}", h.finish() & 0xff_ffff)
}

/// A machine name: `<profile>-<name>`; when that is too long, cut and ended with a short
/// hash of the whole, so two long names never cut to the same one.
pub fn machine_name(profile: &str, name: &str) -> String {
    let full = format!("{profile}-{name}");
    if full.len() <= NAME_MAX {
        return full;
    }
    let hash = short_hash(&full);
    let mut cut: String = full.chars().take(NAME_MAX - hash.len() - 1).collect();
    while cut.ends_with('-') {
        cut.pop();
    }
    format!("{cut}-{hash}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::ExecOut;
    use std::sync::Mutex;

    /// A provider that keeps machines in memory.
    #[derive(Default)]
    struct Fake {
        machines: Mutex<Vec<MachineRow>>,
    }

    #[async_trait::async_trait]
    impl MachineAdapter for Fake {
        fn provider(&self) -> &'static str {
            "fake"
        }
        async fn list(&self) -> Result<Vec<MachineRow>> {
            Ok(self.machines.lock().unwrap().clone())
        }
        async fn get(&self, id: &str) -> Result<MachineRow> {
            Ok(self.list().await?.into_iter().find(|m| m.id == id).unwrap())
        }
        async fn create(&self, spec: &MachineSpec) -> Result<MachineRow> {
            let mut v = self.machines.lock().unwrap();
            let m = MachineRow {
                provider: "fake".into(),
                id: format!("box_{}", v.len()),
                name: spec.name.clone(),
                state: MachineState::Running,
                size: None,
                idle_after: None,
                max_run: None,
                oom_kills: None,
                cost_usd: None,
                metadata: spec.metadata.clone(),
                created_at: None,
            };
            v.push(m.clone());
            Ok(m)
        }
        async fn destroy(&self, _id: &str) -> Result<()> {
            Ok(())
        }
        async fn exec(&self, _id: &str, _argv: &[String], _cwd: Option<&Path>) -> Result<ExecOut> {
            Ok(ExecOut::default())
        }
        async fn tty_command(&self, _id: &str, argv: &[String]) -> Result<Vec<String>> {
            Ok(argv.to_vec())
        }
    }

    #[tokio::test]
    async fn a_task_keeps_its_sandbox_found_by_its_id() {
        let cfg = crate::config::MachineConfig {
            name: "instabox".into(),
            provider: "fake".into(),
            api_key: None,
            api_key_env: None,
            api_url: None,
            template: None,
            snapshot: None,
            size: None,
            per_task: true,
            idle_min: None,
            max_run_min: None,
            secrets: vec![],
            files: Default::default(),
            env: Default::default(),
            workdir: None,
            mosh: false,
            publish_key: None,
            publish_secs: 30,
            fleet_source: String::new(),
            fleet_ref: String::new(),
            setup: vec![],
            credentials: vec![],
        };
        let f = Fake::default();
        let q = crate::cmd::quiet();
        let a = acquire(&cfg, &f, "t_1", "fix-a", &q).await.unwrap();
        assert_eq!(a.name, "instabox-fix-a");
        assert_eq!(a.metadata.get(TASK_TAG).map(String::as_str), Some("t_1"));
        // A second workspace of the task, after a rename: the same sandbox, by its id.
        let b = acquire(&cfg, &f, "t_1", "fix-limit", &q).await.unwrap();
        assert_eq!(b.id, a.id);
        assert_eq!(b.name, "instabox-fix-a", "the name is fixed at creation");
        // Another task that reuses the name gets its own sandbox.
        let c = acquire(&cfg, &f, "t_2", "fix-a", &q).await.unwrap();
        assert_ne!(c.id, a.id);
        assert!(c.name.starts_with("instabox-fix-a-"), "{}", c.name);
    }

    #[test]
    fn origin_to_https() {
        assert_eq!(
            https_url("git@gitlab.com:monid-ai/monid-services.git"),
            "https://gitlab.com/monid-ai/monid-services.git"
        );
        assert_eq!(
            https_url("ssh://git@gitlab.com/monid-ai/monid-services"),
            "https://gitlab.com/monid-ai/monid-services.git"
        );
        assert_eq!(
            https_url("ssh://git@gitlab.com:2222/g/r.git"),
            "https://gitlab.com/g/r.git"
        );
        assert_eq!(
            https_url("https://github.com/FeiyouG/fleet.git"),
            "https://github.com/FeiyouG/fleet.git"
        );
    }

    #[test]
    fn names_and_layout() {
        assert_eq!(machine_name("ibx", "fix-a"), "ibx-fix-a");
        let long = machine_name("ibx", &"x".repeat(80));
        assert!(long.len() <= 63, "{long}");
        assert_ne!(
            long,
            machine_name("ibx", &format!("{}y", "x".repeat(80))),
            "cut with a hash"
        );
        assert_eq!(machine_name("instabox", "fix-a"), "instabox-fix-a");
        let cfg = crate::config::MachineConfig {
            name: "ibx".into(),
            provider: "instabox".into(),
            api_key: None,
            api_key_env: None,
            api_url: None,
            template: None,
            snapshot: None,
            size: None,
            per_task: true,
            idle_min: None,
            max_run_min: None,
            secrets: vec![],
            files: Default::default(),
            env: Default::default(),
            workdir: None,
            mosh: false,
            publish_key: None,
            publish_secs: 10,
            fleet_source: String::new(),
            fleet_ref: String::new(),
            setup: vec![],
            credentials: vec![],
        };
        let l = Layout::new(&cfg, "monid-services");
        assert_eq!(l.repo, PathBuf::from("/data/home/src/monid-services"));
        assert_eq!(
            l.worktree("fix-a"),
            PathBuf::from("/data/home/src/wt/fix-a")
        );
    }

    /// The publisher starts once, even though the script names it (the old `pgrep -f` matched
    /// the script's own shell, so it never started).
    #[test]
    fn the_publisher_starts_once() {
        let t = tempfile::tempdir().unwrap();
        let bin = t.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = bin.join("fleet");
        std::fs::write(&fake, "#!/bin/sh\necho run >> \"$HOME/runs\"\nsleep 30\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let script = publisher_start("FLEET_TEST_KEY");
        let run = || {
            let o = std::process::Command::new("bash")
                .args(["-c", &script])
                .env("HOME", t.path())
                .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
                .env("FLEET_TEST_KEY", "k")
                .output()
                .unwrap();
            assert!(o.status.success());
            String::from_utf8_lossy(&o.stdout).to_string()
        };
        assert!(run().contains("publishing"));
        std::thread::sleep(Duration::from_millis(500));
        run();
        std::thread::sleep(Duration::from_millis(500));
        let runs = std::fs::read_to_string(t.path().join("runs")).unwrap();
        assert_eq!(runs.lines().count(), 1, "started once: {runs}");
        let pid = std::fs::read_to_string(t.path().join(".local/share/fleet/publish.pid")).unwrap();
        std::process::Command::new("kill")
            .arg(pid.trim())
            .status()
            .unwrap();
    }

    #[test]
    fn a_model_the_machine_lacks_is_refused_with_what_it_offers() {
        let models = vec![
            "gitlab/duo-chat-gpt-5-6-terra".to_string(),
            "gitlab/duo-chat-haiku-5-5".to_string(),
            "openai/gpt-5.6".to_string(),
        ];
        let why = missing_model("anthropic/claude-opus-5-5", &models, "instabox-1").unwrap();
        assert!(why.contains("can't use anthropic/claude-opus-5-5"), "{why}");
        assert!(why.contains("models of gitlab, openai"), "{why}");
        assert!(why.contains("`anthropic` login"), "{why}");
        assert_eq!(missing_model("openai/gpt-5.6", &models, "m"), None);
        assert!(missing_model("a/b", &[], "m")
            .unwrap()
            .contains("no model at all"));
    }

    #[test]
    fn machine_config_drops_local_plugins_and_keeps_the_machines_mcp() {
        let mine = r#"{"model":"anthropic/x","plugin":["@plannotator/opencode@1","/Users/me/meridian.ts","@ex/auth@1"],
            "mcp":{"notion":{"type":"remote","url":"https://n"},"instabox":{"type":"remote","url":"mine"}}}"#;
        let theirs = r#"{"mcp":{"instabox":{"type":"local","command":["x"]},"computer-use":{"type":"local","command":["y"]}}}"#;
        let (text, dropped) = machine_opencode_config(mine, Some(theirs)).unwrap();
        assert_eq!(dropped, vec!["/Users/me/meridian.ts"]);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            v["plugin"],
            serde_json::json!(["@plannotator/opencode@1", "@ex/auth@1"])
        );
        assert_eq!(v["mcp"]["instabox"]["url"], "mine", "yours wins on a clash");
        assert_eq!(v["mcp"]["computer-use"]["command"][0], "y");
        assert_eq!(v["model"], "anthropic/x");
        assert!(machine_opencode_config("{ // jsonc\n}", None).is_none());
    }

    #[test]
    fn harness_folders_are_found_again_under_the_machines_home() {
        let h = crate::config::home();
        assert_eq!(
            home_relative(&h.join(".config/opencode/skills")).as_deref(),
            Some(".config/opencode/skills")
        );
        assert_eq!(home_relative(Path::new("/opt/skills")), None);
        assert_eq!(home_relative(&h), None);
    }

    #[tokio::test]
    async fn a_linked_skill_is_archived_as_files() {
        let t = tempfile::tempdir().unwrap();
        let real = t.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("SKILL.md"), "---\nname: s\n---\n").unwrap();
        let skills = t.path().join("skills");
        std::fs::create_dir_all(&skills).unwrap();
        std::os::unix::fs::symlink(&real, skills.join("s")).unwrap();
        let bytes = tar_folder(&skills, &[".git"]).await.unwrap();
        let out = t.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("a.tgz"), bytes).unwrap();
        let st = std::process::Command::new("tar")
            .args(["xzf", "a.tgz"])
            .current_dir(&out)
            .status()
            .unwrap();
        assert!(st.success());
        let got = out.join("skills/s/SKILL.md");
        assert!(got.is_file());
        assert!(!std::fs::symlink_metadata(out.join("skills/s"))
            .unwrap()
            .file_type()
            .is_symlink());
    }
}
