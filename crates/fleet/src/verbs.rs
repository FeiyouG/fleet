//! The task grammar (spec: tasks, "Command grammar"): `fleet new`, `ls`, `show`, `attach`,
//! `send`, `model`, `stop`, `restart`, `close`, `diff`, `pull`, `push`, `agent add`,
//! `term add` and `task edit|rename|reopen|gc|adopt`. Every verb takes an address
//! `task[/workspace[/terminal]]`.

use anyhow::{bail, Context, Result};
use clap::{Args, Subcommand};
use fleet_core::address::Address;
use fleet_core::agents::SendMsg;
use fleet_core::cmd::{self, close_addr, task};
use fleet_core::model::{Fleet, TaskView};
use fleet_core::{Config, Engine};
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;

/// One line on stderr naming the new command (old commands, for one release).
pub fn hint(new: &str) {
    eprintln!("fleet: use {new}");
}

fn progress() -> cmd::Progress {
    Box::new(|s| eprintln!("  {s}"))
}

fn engine(cfg: Config) -> Engine {
    Engine::new(cfg).merged_lookups(false)
}

fn addr(s: &str) -> Result<Address> {
    Address::parse(s)
}

fn print_json<T: serde::Serialize>(v: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

/// `[y/N]` on a terminal; without one, `false` with a note that `--yes` applies it.
pub fn confirm(q: &str) -> Result<bool> {
    if !std::io::stdin().is_terminal() {
        println!("(dry run; pass --yes to apply)");
        return Ok(false);
    }
    print!("{q} [y/N] ");
    std::io::stdout().flush()?;
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(matches!(s.trim(), "y" | "Y" | "yes"))
}

// ───────────────────────── fleet new ─────────────────────────

#[derive(Args, Clone, Default)]
pub struct NewArgs {
    /// `[preset] [prompt…]`: the first word is a preset only when it is exactly a preset's
    /// name (`-p` forces it). A review preset takes the MR/PR id or URL next.
    pub words: Vec<String>,
    /// The preset (`presets.<name>`), whatever the first word is
    #[arg(short = 'p', long = "preset")]
    pub preset: Option<String>,
    /// Prompt text (else the words, -f FILE, or $EDITOR)
    #[arg(short = 'm', long)]
    pub message: Option<String>,
    /// Read the prompt from a file (`-` = stdin)
    #[arg(short = 'f', long)]
    pub file: Option<PathBuf>,
    /// Task name (default: a temp `wip-xxxx` the agent renames)
    #[arg(long)]
    pub name: Option<String>,
    /// Background the agent gets in its brief (`fleet task edit --context` changes it)
    #[arg(long)]
    pub context: Option<String>,
    #[arg(long)]
    pub agent: Option<String>,
    #[arg(long)]
    pub model: Option<String>,
    /// plan | build | yolo, or a harness mode
    #[arg(long)]
    pub mode: Option<String>,
    /// Machine profile (default: the preset's, else defaults.machine)
    #[arg(long)]
    pub machine: Option<String>,
    #[arg(long)]
    pub base: Option<String>,
    #[arg(long = "skill", value_name = "PATH")]
    pub skills: Vec<PathBuf>,
    #[arg(long, conflicts_with = "skills")]
    pub no_skills: bool,
    #[arg(long)]
    pub no_attach: bool,
    /// Deprecated `--repo` of `fleet start` (same as `--project`)
    #[arg(long, hide = true)]
    pub repo: Option<String>,
}

pub fn skills_opt(skills: Vec<PathBuf>, none: bool) -> Option<Vec<PathBuf>> {
    if none {
        Some(vec![])
    } else if skills.is_empty() {
        None
    } else {
        Some(skills)
    }
}

pub fn cwd_repo(cfg: &Config) -> Option<String> {
    let cwd = std::env::current_dir().ok()?;
    cfg.project_for_path(&cwd)
        .map(|r| r.name.clone())
        .or_else(|| (cfg.projects.len() == 1).then(|| cfg.projects[0].name.clone()))
}

fn edit_prompt(name: &str, repo: &str) -> Result<String> {
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| "vi".into());
    let path = std::env::temp_dir().join(format!("fleet-prompt-{}.md", std::process::id()));
    std::fs::write(
        &path,
        format!("\n<!-- fleet: first prompt for task `{name}` in project `{repo}`. Lines inside this comment are removed. Save empty to abort. -->\n"),
    )?;
    let parts = shell_words::split(&editor)?;
    let st = std::process::Command::new(&parts[0])
        .args(&parts[1..])
        .arg(&path)
        .status()
        .context("running $EDITOR")?;
    if !st.success() {
        bail!("editor exited with {st}");
    }
    let s = std::fs::read_to_string(&path)?;
    std::fs::remove_file(&path).ok();
    let body = s
        .lines()
        .filter(|l| !(l.trim_start().starts_with("<!--") && l.trim_end().ends_with("-->")))
        .collect::<Vec<_>>()
        .join("\n");
    if body.trim().is_empty() {
        bail!("empty prompt, aborted");
    }
    Ok(body)
}

/// Split `fleet new` words into (preset, rest). Pure, for tests.
pub fn split_preset(
    words: &[String],
    forced: Option<&str>,
    is_preset: impl Fn(&str) -> bool,
) -> (Option<String>, Vec<String>) {
    if let Some(p) = forced {
        return (Some(p.to_string()), words.to_vec());
    }
    match words.first() {
        Some(w) if is_preset(w) => (Some(w.clone()), words[1..].to_vec()),
        _ => (None, words.to_vec()),
    }
}

pub async fn new(a: NewArgs, cfg: Config, project: Option<String>) -> Result<()> {
    let repo = a
        .repo
        .clone()
        .or(project)
        .or_else(|| cwd_repo(&cfg))
        .context(
        "pass --project <name>: the cwd is not inside a configured project and config has several",
    )?;
    let proj = cfg.project(&repo);
    let (preset, rest) = split_preset(&a.words, a.preset.as_deref(), |w| cfg.task(w, proj).is_ok());
    let on_review = preset
        .as_deref()
        .and_then(|p| cfg.task(p, proj).ok())
        .is_some_and(|t| t.on == fleet_core::config::On::Review);
    let (review, rest) = if on_review {
        let id = rest
            .first()
            .cloned()
            .context("a review preset needs the MR/PR: fleet new review <id or url>")?;
        (Some(id), rest[1..].to_vec())
    } else {
        (None, rest)
    };
    let preset_prompt = preset
        .as_deref()
        .and_then(|p| cfg.task(p, proj).ok())
        .and_then(|t| t.prompt);
    let prompt = match (&a.message, &a.file, rest.is_empty()) {
        (Some(m), _, _) => m.clone(),
        (None, Some(f), _) if f.as_os_str() == "-" => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s)?;
            s
        }
        (None, Some(f), _) => {
            std::fs::read_to_string(f).with_context(|| format!("reading {}", f.display()))?
        }
        (None, None, false) => rest.join(" "),
        (None, None, true) if on_review => String::new(),
        (None, None, true) => match preset_prompt {
            Some(p) => p,
            None => edit_prompt(a.name.as_deref().unwrap_or("(agent will pick)"), &repo)?,
        },
    };
    let attach = !a.no_attach && std::io::stdout().is_terminal();
    let c = task::new_task(
        &engine(cfg),
        task::NewOpts {
            name: a.name,
            prompt,
            project: repo,
            preset,
            choice: task::AgentChoice {
                agent: a.agent,
                mode: a.mode,
                model: a.model,
                skills: skills_opt(a.skills, a.no_skills),
                machine: a.machine,
            },
            base: a.base,
            context: a.context,
            review,
            attach,
        },
        &progress(),
    )
    .await?;
    match &c.rereviewed {
        Some((old, new)) => println!(
            "re-review of {}: {} -> {}",
            c.task,
            &old[..old.len().min(8)],
            &new[..new.len().min(8)]
        ),
        None => println!(
            "{}  ({}{} on {})",
            c.address,
            c.branch
                .as_deref()
                .map(|b| format!("branch {b}"))
                .unwrap_or_else(|| "detached".into()),
            c.port.map(|p| format!(", port {p}")).unwrap_or_default(),
            c.machine
        ),
    }
    Ok(())
}

// ───────────────────────── fleet ls / show ─────────────────────────

#[derive(Args, Clone, Default)]
pub struct LsArgs {
    /// Only this task (or a prefix of its name)
    pub address: Option<String>,
    /// One line per agent
    #[arg(long)]
    pub agents: bool,
    /// One line per workspace
    #[arg(long)]
    pub workspaces: bool,
    /// The host processes (tmux windows) with what runs in them
    #[arg(long)]
    pub host: bool,
    #[arg(short = 'j', long)]
    pub json: bool,
}

fn matches(t: &TaskView, filter: Option<&str>) -> bool {
    match filter {
        None => true,
        Some(f) => {
            let task = f.split('/').next().unwrap_or(f);
            t.name.starts_with(task) || t.old_names.iter().any(|o| o == task)
        }
    }
}

fn review_label(t: &TaskView) -> String {
    t.review
        .as_ref()
        .map(|r| format!("{} {}", r.display_id, r.status.label()))
        .unwrap_or_default()
}

pub fn ls(f: &Fleet, a: &LsArgs) -> Result<()> {
    let tasks: Vec<&TaskView> = f
        .task_views
        .iter()
        .filter(|t| matches(t, a.address.as_deref()))
        .collect();
    if a.host {
        if a.json {
            return print_json(&f.panes);
        }
        for v in &f.panes {
            println!(
                "{:<36} {} {:<10} {}",
                v.pane.target(),
                if v.pane.attached { "●" } else { "○" },
                v.pane.command,
                v.agent
                    .as_ref()
                    .and_then(|a| a.address.clone())
                    .unwrap_or_default()
            );
        }
        return Ok(());
    }
    if a.agents {
        let rows: Vec<_> = tasks.iter().flat_map(|t| t.agents()).collect();
        if a.json {
            return print_json(&rows);
        }
        for ag in rows {
            println!(
                "{} {:<32} {:<10} {:<16} {:>8}  {:<24} {}",
                ag.glyph(),
                ag.address,
                ag.harness,
                ag.state_label(),
                ag.memory_label().unwrap_or_else(|| "—".into()),
                ag.model_now().unwrap_or("—"),
                ag.conversation_id.as_deref().unwrap_or("—")
            );
        }
        return Ok(());
    }
    if a.workspaces {
        let rows: Vec<_> = tasks.iter().flat_map(|t| t.workspaces.iter()).collect();
        if a.json {
            return print_json(&rows);
        }
        for w in rows {
            println!(
                "{:<32} {:<18} {:<30} {}",
                w.address,
                w.machine_name,
                w.local_branch.as_deref().unwrap_or("(detached)"),
                w.path.display()
            );
        }
        return Ok(());
    }
    if a.json {
        return print_json(&tasks);
    }
    if tasks.is_empty() {
        println!("no tasks (fleet new \"…\" starts one)");
    }
    for t in tasks {
        println!(
            "{} {:<28} {:<10} {:<14} {:<28} {}{}",
            t.state.glyph(),
            t.name,
            t.state.label().to_lowercase(),
            t.project.as_deref().unwrap_or("—"),
            t.branch.as_deref().unwrap_or("(detached)"),
            review_label(t),
            if t.untracked { "  (untracked)" } else { "" }
        );
        for w in &t.workspaces {
            let agent = w
                .agent
                .as_ref()
                .map(|ag| {
                    format!(
                        "{} {:<12} {}",
                        ag.glyph(),
                        ag.state_label(),
                        ag.model_now().unwrap_or("")
                    )
                })
                .unwrap_or_else(|| "(no agent)".into());
            let terms: Vec<&str> = w.terminals.iter().map(|t| t.name.as_str()).collect();
            println!(
                "    {:<32} {:<16} {:<40} {}",
                if w.address.is_empty() {
                    w.path.display().to_string()
                } else {
                    w.address.clone()
                },
                w.machine_name,
                agent,
                terms.join(" ")
            );
            for p in &w.pending {
                println!("      pending: {p}");
            }
        }
    }
    for w in &f.warnings {
        eprintln!("warning: {w}");
    }
    Ok(())
}

pub fn show(f: &Fleet, address: &str, json: bool) -> Result<()> {
    let a = addr(address)?;
    let t = f
        .task_views
        .iter()
        .find(|t| t.name == a.task || t.old_names.contains(&a.task))
        .or_else(|| {
            let m: Vec<_> = f
                .task_views
                .iter()
                .filter(|t| t.name.starts_with(&a.task))
                .collect();
            (m.len() == 1).then(|| m[0])
        })
        .with_context(|| format!("no task `{}` (fleet ls lists them)", a.task))?;
    if json {
        return print_json(t);
    }
    println!("{} {}  {}", t.state.glyph(), t.name, t.state.label());
    let kv = |k: &str, v: Option<&str>| {
        if let Some(v) = v.filter(|v| !v.trim().is_empty()) {
            println!("  {k:<9} {v}");
        }
    };
    kv("title", t.title.as_deref());
    kv("project", t.project.as_deref());
    kv("branch", t.branch.as_deref());
    kv("base", t.base.as_deref());
    kv("preset", t.preset.as_deref());
    let review = review_label(t);
    kv("review", Some(&review));
    if let Some(r) = &t.review {
        kv("", Some(&r.url));
    }
    kv("context", t.context.as_deref());
    kv("prompt", t.prompt.as_deref());
    if !t.old_names.is_empty() {
        kv("was", Some(&t.old_names.join(", ")));
    }
    for w in &t.workspaces {
        if a.workspace.as_deref().is_some_and(|x| x != w.name) {
            continue;
        }
        println!();
        println!(
            "  {}  on {}  {}",
            w.address,
            w.machine_name,
            w.path.display()
        );
        if let Some(b) = &w.local_branch {
            println!("    branch    {b}");
        }
        if let Some(ag) = &w.agent {
            println!(
                "    agent     {} {} {}  {}",
                ag.glyph(),
                ag.harness,
                ag.state_label(),
                ag.model_now().unwrap_or("")
            );
            if let Some(c) = &ag.conversation_id {
                println!("    conversation {c}");
            }
            if let Some(u) = ag.run.as_ref().and_then(|r| r.plan_url.as_deref()) {
                println!("    plan      {u}");
            }
        }
        for term in &w.terminals {
            println!(
                "    {:<9} {}{}",
                term.name,
                term.command.as_deref().unwrap_or("shell"),
                if term.running { "" } else { " (ended)" }
            );
        }
        for p in &w.pending {
            println!("    pending   {p}");
        }
    }
    Ok(())
}

// ───────────────────────── per-address verbs ─────────────────────────

#[derive(Args, Clone)]
pub struct SendArgs {
    pub address: String,
    pub text: Vec<String>,
    /// This message only: another mode
    #[arg(long)]
    pub mode: Option<String>,
    /// This message only: another model
    #[arg(long)]
    pub model: Option<String>,
}

pub async fn send(a: SendArgs, cfg: Config) -> Result<()> {
    let text = if a.text.is_empty() {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        s
    } else {
        a.text.join(" ")
    };
    task::send(
        &engine(cfg),
        &addr(&a.address)?,
        &SendMsg {
            text,
            model: a.model,
            mode: a.mode,
        },
        &progress(),
    )
    .await
}

#[derive(Args, Clone)]
pub struct ModelArgs {
    pub address: String,
    /// The new model; the agent resumes its conversation on it
    pub model: Option<String>,
    /// List the harness's models
    #[arg(long)]
    pub list: bool,
    /// Do not ask when the agent is working
    #[arg(long, short = 'y')]
    pub yes: bool,
    #[arg(short = 'j', long)]
    pub json: bool,
}

pub async fn model(a: ModelArgs, cfg: Config) -> Result<()> {
    let e = engine(cfg);
    let ad = addr(&a.address)?;
    match (a.list, &a.model) {
        (true, _) | (false, None) => {
            let m = task::models(&e, &ad).await?;
            if a.json {
                return print_json(&m);
            }
            if m.is_empty() {
                println!("(the harness cannot list its models; any name is passed through)");
            }
            for x in m {
                println!("{x}");
            }
            Ok(())
        }
        (false, Some(m)) => {
            task::set_model(&e, &ad, m, a.yes, &progress()).await?;
            println!("{} now on {m}", a.address);
            Ok(())
        }
    }
}

pub async fn stop(address: &str, cfg: Config) -> Result<()> {
    task::stop(&engine(cfg), &addr(address)?, &progress()).await?;
    println!("stopped {address} (fleet restart {address} brings it back)");
    Ok(())
}

pub async fn restart(address: &str, mode: Option<String>, yes: bool, cfg: Config) -> Result<()> {
    task::restart(
        &engine(cfg),
        &addr(address)?,
        mode.as_deref(),
        None,
        yes,
        &progress(),
    )
    .await?;
    println!("restarted {address}");
    Ok(())
}

pub async fn attach(address: &str, viewer: Option<&str>, print: bool, cfg: Config) -> Result<()> {
    let e = engine(cfg);
    let a = addr(address)?;
    if print {
        let p = task::attach_command(&e, &a, viewer).await?;
        println!("{}", shell_words::join(&p.argv));
        return Ok(());
    }
    task::attach(&e, &a, viewer).await
}

pub async fn diff(address: &str, cfg: Config) -> Result<()> {
    let out = task::diff(&engine(cfg), &addr(address)?).await?;
    print!("{out}");
    if !out.ends_with('\n') && !out.is_empty() {
        println!();
    }
    Ok(())
}

pub async fn pull(address: &str, from: Option<&str>, yes: bool, cfg: Config) -> Result<()> {
    task::pull(&engine(cfg), &addr(address)?, from, yes, &progress()).await?;
    println!("pulled into {address}");
    Ok(())
}

pub async fn push(address: &str, cfg: Config) -> Result<()> {
    let out = task::push(&engine(cfg), &addr(address)?, &progress()).await?;
    println!("{out}");
    Ok(())
}

// ───────────────────────── close ─────────────────────────

/// Whether `target` names a task (exactly, or as a prefix that the exact rule will reject
/// with candidates) rather than a worktree path, branch or session.
pub fn is_task_address(target: &str) -> bool {
    if target.starts_with('/') || target.starts_with('.') || target.starts_with('~') {
        return false;
    }
    let Ok(a) = Address::parse(target) else {
        return false;
    };
    let Ok(reg) = fleet_core::registry::Registry::open() else {
        return false;
    };
    fleet_core::address::resolve_task(&reg, &a.task, fleet_core::address::Match::Prefix).is_ok()
}

pub async fn close(address: &str, force: bool, yes: bool, json: bool, cfg: Config) -> Result<()> {
    let e = engine(cfg);
    let plan = close_addr::plan(&e, &addr(address)?, force).await?;
    if json {
        print_json(&plan)?;
    } else {
        for l in plan.lines() {
            println!("{l}");
        }
    }
    if plan.blocked() {
        bail!("{} not closed", plan.address);
    }
    if !yes && !confirm(&format!("close {}?", plan.address))? {
        return Ok(());
    }
    close_addr::apply(&e, &plan, &progress()).await?;
    println!(
        "closed {}{}",
        plan.address,
        if plan.parks {
            format!(" ({} is parked)", plan.task.name)
        } else {
            String::new()
        }
    );
    Ok(())
}

// ───────────────────────── agent add / term add ─────────────────────────

#[derive(Args, Clone)]
pub struct AgentAddArgs {
    pub task: String,
    #[arg(long)]
    pub agent: Option<String>,
    #[arg(long)]
    pub model: Option<String>,
    #[arg(long)]
    pub mode: Option<String>,
    /// What to tell it first (default: the task's prompt and brief)
    #[arg(long, short = 'm')]
    pub prompt: Option<String>,
    /// Machine profile (default: the task's machine)
    #[arg(long)]
    pub machine: Option<String>,
    /// Workspace name (default: the agent's name)
    #[arg(long)]
    pub name: Option<String>,
    #[arg(long)]
    pub no_attach: bool,
}

pub async fn agent_add(a: AgentAddArgs, cfg: Config) -> Result<()> {
    let c = task::add_agent(
        &engine(cfg),
        task::AddAgentOpts {
            task: a.task,
            choice: task::AgentChoice {
                agent: a.agent,
                mode: a.mode,
                model: a.model,
                machine: a.machine,
                skills: None,
            },
            prompt: a.prompt,
            name: a.name,
            attach: !a.no_attach && std::io::stdout().is_terminal(),
        },
        &progress(),
    )
    .await?;
    println!(
        "{}  ({} on {})",
        c.address,
        c.branch.as_deref().unwrap_or("detached"),
        c.machine
    );
    Ok(())
}

#[derive(Subcommand, Clone)]
pub enum TermCmd {
    /// A terminal: in a workspace; on a task next to its only agent; `--mine` in your own
    /// workspace on `--machine`
    Add {
        address: String,
        #[arg(long)]
        mine: bool,
        #[arg(long)]
        machine: Option<String>,
        #[arg(long)]
        name: Option<String>,
        /// Run this instead of a shell
        #[arg(long)]
        cmd: Option<String>,
    },
}

pub async fn term(t: TermCmd, cfg: Config) -> Result<()> {
    match t {
        TermCmd::Add {
            address,
            mine,
            machine,
            name,
            cmd,
        } => {
            let out = task::add_terminal(
                &engine(cfg),
                &addr(&address)?,
                mine,
                machine.as_deref(),
                name.as_deref(),
                cmd.as_deref(),
                &progress(),
            )
            .await?;
            println!("{out}");
            Ok(())
        }
    }
}

// ───────────────────────── fleet task … ─────────────────────────

#[derive(Subcommand)]
pub enum TaskCmd {
    /// Change a task's title or context (agents get the new context in their brief)
    Edit {
        task: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        context: Option<String>,
    },
    /// Rename a task: folders, host sessions, and the branch while it is not pushed
    Rename { old: String, new: String },
    /// Give a parked or closed task a new workspace (with an agent unless --mine)
    Reopen {
        task: String,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        machine: Option<String>,
        /// Your own workspace, no agent
        #[arg(long)]
        mine: bool,
    },
    /// Close the tasks whose review merged (dry run unless --yes)
    Gc {
        #[arg(long, short = 'y')]
        yes: bool,
        #[arg(long)]
        force: bool,
        #[arg(short = 'j', long)]
        json: bool,
    },
    /// Register an untracked worktree (and its running agent) as a task
    Adopt {
        path: PathBuf,
        #[arg(long)]
        name: Option<String>,
    },
    /// Old form: `fleet task <preset> [name] …` (use `fleet new <preset> --name <name>`)
    #[command(external_subcommand)]
    Old(Vec<String>),
}

pub async fn task_cmd(t: TaskCmd, cfg: Config) -> Result<()> {
    match t {
        TaskCmd::Edit {
            task,
            title,
            context,
        } => {
            if title.is_none() && context.is_none() {
                bail!("pass --title and/or --context");
            }
            task::edit(&task, title.as_deref(), context.as_deref())?;
            println!("updated {task}");
            Ok(())
        }
        TaskCmd::Rename { old, new } => {
            let r = cmd::rename::rename(&cfg, &old, &new, &progress()).await?;
            println!(
                "renamed to {} ({}) at {}",
                r.slug,
                r.branch.as_deref().unwrap_or("detached"),
                r.path.display()
            );
            Ok(())
        }
        TaskCmd::Reopen {
            task,
            agent,
            machine,
            mine,
        } => {
            let c = task::reopen(
                &engine(cfg),
                &task,
                task::AgentChoice {
                    agent,
                    machine,
                    ..Default::default()
                },
                !mine,
                &progress(),
            )
            .await?;
            println!("{}  (on {})", c.address, c.machine);
            Ok(())
        }
        TaskCmd::Gc { yes, force, json } => {
            let e = engine(cfg);
            let plans = close_addr::gc_plans(&e, force).await?;
            if json {
                print_json(&plans)?;
            } else if plans.is_empty() {
                println!("no task whose review merged");
            } else {
                for p in &plans {
                    for l in p.lines() {
                        println!("{l}");
                    }
                }
            }
            let ready: Vec<_> = plans.iter().filter(|p| !p.blocked()).collect();
            if ready.is_empty() || (!yes && !confirm(&format!("close {} task(s)?", ready.len()))?) {
                return Ok(());
            }
            let mut failed = 0;
            for p in ready {
                match close_addr::apply(&e, p, &progress()).await {
                    Ok(()) => println!("closed {}", p.address),
                    Err(err) => {
                        failed += 1;
                        eprintln!("{}: {err:#}", p.address)
                    }
                }
            }
            if failed > 0 {
                bail!("{failed} task(s) not closed");
            }
            Ok(())
        }
        TaskCmd::Adopt { path, name } => {
            let a = task::adopt(&engine(cfg), &path, name.as_deref()).await?;
            println!("{a}");
            Ok(())
        }
        TaskCmd::Old(_) => unreachable!("handled by the caller"),
    }
}

/// The old `fleet task <preset> [name] [opts]`, re-read as `fleet new`.
#[derive(clap::Parser)]
#[command(name = "fleet task", no_binary_name = true)]
pub struct OldTask {
    pub preset: String,
    /// Review presets: the MR/PR id or URL; project presets: the task name.
    pub target: Option<String>,
    #[arg(short = 'm', long)]
    pub message: Option<String>,
    #[arg(short = 'f', long)]
    pub file: Option<PathBuf>,
    #[arg(long)]
    pub repo: Option<String>,
    #[arg(long)]
    pub agent: Option<String>,
    #[arg(long)]
    pub mode: Option<String>,
    #[arg(long)]
    pub model: Option<String>,
    #[arg(long = "skill", value_name = "PATH")]
    pub skills: Vec<PathBuf>,
    #[arg(long, conflicts_with = "skills")]
    pub no_skills: bool,
    #[arg(long)]
    pub machine: Option<String>,
    #[arg(long)]
    pub no_attach: bool,
}

pub async fn old_task(argv: Vec<String>, cfg: Config, project: Option<String>) -> Result<()> {
    use clap::Parser;
    let o = OldTask::try_parse_from(argv)?;
    let repo = o
        .repo
        .clone()
        .or(project.clone())
        .or_else(|| cwd_repo(&cfg));
    let proj = repo.as_deref().and_then(|r| cfg.project(r));
    let on_review = cfg
        .task(&o.preset, proj)?
        .on
        .eq(&fleet_core::config::On::Review);
    let mut a = NewArgs {
        preset: Some(o.preset.clone()),
        message: o.message,
        file: o.file,
        repo: o.repo,
        agent: o.agent,
        mode: o.mode,
        model: o.model,
        skills: o.skills,
        no_skills: o.no_skills,
        machine: o.machine,
        no_attach: o.no_attach,
        ..Default::default()
    };
    if on_review {
        let id = o.target.context(
            "this preset runs on a review: pass the MR/PR id or URL, e.g. `fleet new review 514`",
        )?;
        hint(&format!("fleet new {} {id}", o.preset));
        a.words = vec![id];
    } else {
        hint(&match &o.target {
            Some(n) => format!("fleet new {} --name {n}", o.preset),
            None => format!("fleet new {}", o.preset),
        });
        a.name = o.target;
    }
    new(a, cfg, project).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn first_word_is_a_preset_only_when_exact() {
        let is = |x: &str| x == "bugfix" || x == "review";
        assert_eq!(
            split_preset(&w(&["fix the limiter"]), None, is),
            (None, w(&["fix the limiter"]))
        );
        assert_eq!(
            split_preset(&w(&["refactor"]), None, is),
            (None, w(&["refactor"]))
        );
        assert_eq!(
            split_preset(&w(&["bugfix", "off", "by", "one"]), None, is),
            (Some("bugfix".into()), w(&["off", "by", "one"]))
        );
        assert_eq!(
            split_preset(&w(&["bugfix"]), Some("explain"), is),
            (Some("explain".into()), w(&["bugfix"]))
        );
    }

    #[test]
    fn old_task_form_parses() {
        use clap::Parser;
        let o = OldTask::try_parse_from(["bugfix", "fix-a", "-m", "go"]).unwrap();
        assert_eq!(o.preset, "bugfix");
        assert_eq!(o.target.as_deref(), Some("fix-a"));
        assert_eq!(o.message.as_deref(), Some("go"));
    }
}
