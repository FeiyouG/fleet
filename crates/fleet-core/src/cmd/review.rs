//! `fleet new review ID|URL` (and `fleet review start`): a review task, one workspace
//! detached at the review head, the review agent. An MR has at most one open review task:
//! starting it again re-reviews every workspace, or gives a parked one a new review workspace
//! (spec: tasks, "Review tasks").

use super::task::{self, AgentPlan, Checkout, Created};
use super::Progress;
use crate::agents::SendMsg;
use crate::config::{Project, ResolvedTask};
use crate::model::ReviewRow;
use crate::registry::{new_id, Registry, TaskRec};
use crate::snapshot::Engine;
use anyhow::{bail, Context, Result};
use chrono::Utc;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct ReviewOpts {
    pub id_or_url: String,
    /// Preset (`presets.<name>`, an `on = "review"` one); `None` = `review`.
    pub task: Option<String>,
    /// Agent name; `None` = the preset's / defaults.agent.
    pub agent: Option<String>,
    /// `Some(list)` replaces the preset's skills.
    pub skills: Option<Vec<std::path::PathBuf>>,
    /// Project; when `None`, the first project whose source parses the id/url is used.
    pub repo: Option<String>,
    /// Machine profile (`machines.<name>`); `None` = the preset's / defaults.machine.
    pub machine: Option<String>,
    pub attach: bool,
}

#[derive(Debug, Clone)]
pub enum ReviewOutcome {
    Started {
        slug: String,
        path: PathBuf,
        port: u16,
    },
    ReReviewed {
        slug: String,
        old_sha: String,
        new_sha: String,
    },
}

fn resolve_project<'a>(
    engine: &'a Engine,
    repo: Option<&str>,
    id_or_url: &str,
) -> Result<(&'a Project, u64)> {
    let cfg = &engine.config;
    let candidates: Vec<&Project> = match repo {
        Some(n) => vec![cfg
            .project(n)
            .with_context(|| format!("project `{n}` not in config"))?],
        None => cfg.projects.iter().collect(),
    };
    for p in candidates {
        let Some(src) = &p.reviews else { continue };
        let Some(adapter) = engine.review_adapter(src) else {
            continue;
        };
        if let Some(id) = adapter.parse_id(id_or_url) {
            return Ok((p, id));
        }
    }
    bail!("could not resolve `{id_or_url}` to a review of a configured project")
}

fn short(s: &str) -> &str {
    &s[..s.len().min(8)]
}

/// `fleet review start`: a new review task, or a re-review of the open one.
pub async fn start(engine: &Engine, opts: ReviewOpts, log: &Progress) -> Result<ReviewOutcome> {
    let cfg = &engine.config;
    let (project, _) = resolve_project(engine, opts.repo.as_deref(), &opts.id_or_url)?;
    let preset_name = opts.task.clone().unwrap_or_else(|| "review".into());
    let preset = task::resolve_preset(
        cfg,
        project,
        &preset_name,
        &task::AgentChoice {
            agent: opts.agent.clone(),
            skills: opts.skills.clone(),
            machine: opts.machine.clone(),
            ..Default::default()
        },
    )?;
    let c = start_review(engine, project, &opts.id_or_url, preset, opts.attach, log).await?;
    Ok(match c.rereviewed {
        Some((old_sha, new_sha)) => ReviewOutcome::ReReviewed {
            slug: c.task,
            old_sha,
            new_sha,
        },
        None => ReviewOutcome::Started {
            slug: c.task,
            path: c.path,
            port: c.port.unwrap_or(0),
        },
    })
}

/// A review task for `id_or_url` in `project` with `preset`, or a re-review.
pub async fn start_review(
    engine: &Engine,
    project: &Project,
    id_or_url: &str,
    preset: ResolvedTask,
    attach: bool,
    log: &Progress,
) -> Result<Created> {
    if preset.on != crate::config::On::Review {
        bail!(
            "preset `{}` runs on a project, not a review; use `fleet new {} \"…\"`",
            preset.name,
            preset.name
        );
    }
    let source = project
        .reviews
        .clone()
        .with_context(|| format!("project {} has no `reviews` source", project.name))?;
    let forge = engine.review_adapter(&source).context("review adapter")?;
    let id = forge
        .parse_id(id_or_url)
        .with_context(|| format!("`{id_or_url}` is not a review of {}", project.name))?;
    let review = forge.review(id).await?;
    let reg = Registry::open()?;
    if let Some(t) = reg.review_task(&source, id)? {
        if !reg.workspaces(&t.id, true)?.is_empty() {
            return rereview(engine, project, &t, &review, attach, log).await;
        }
        // Parked (every workspace closed): review it again from scratch in a new workspace,
        // as a new review would, keeping the task.
        log(&format!("{} is parked: a new review workspace", t.name));
        let failed = launch_report(project, &preset, id);
        let c = spawn_review(
            engine,
            project,
            &t,
            preset,
            &review,
            forge.fetch_refspec(id),
            log,
        )
        .await
        // The task stays parked: nothing to close.
        .map_err(|e| failed(e, &t))?;
        // Only once the workspace exists: a failed start leaves the head it last reviewed.
        reg.set_head(&t.id, &review.head_sha)?;
        return attach_to(engine, c, attach).await;
    }
    let name = review_task_name(&reg, &project.name, id)?;
    task::check_unique(&reg, &name)?;
    let rec = TaskRec {
        id: new_id("t"),
        name: name.clone(),
        old_names: vec![],
        project: project.name.clone(),
        kind: "review".into(),
        branch: None,
        base: Some(review.target_branch.clone()),
        title: Some(review.title.clone()),
        prompt: None,
        context: None,
        preset: Some(preset.name.clone()),
        machine: preset.machine.name.clone(),
        review_source: Some(source.clone()),
        review_id: Some(id),
        head_sha: Some(review.head_sha.clone()),
        created_at: Utc::now(),
        closed_at: None,
    };
    let mut reg = reg;
    reg.create_task(&rec, None)?;
    let failed = launch_report(project, &preset, id);
    let r = spawn_review(
        engine,
        project,
        &rec,
        preset,
        &review,
        forge.fetch_refspec(id),
        log,
    )
    .await;
    let c = match r {
        Ok(c) => c,
        Err(e) => {
            // Best effort: a registry error must not replace the launch's own.
            if let Ok(r) = Registry::open() {
                r.close_task(&rec.id).ok();
            }
            return Err(failed(e, &rec));
        }
    };
    attach_to(engine, c, attach).await
}

/// A new review task's name: `review-<id>`, or `review-<project>-<id>` when an open task
/// already has that name. The number alone is unique only within one project: MR !349 of
/// one project and PR #349 of another are different reviews (spec: tasks, "Review tasks").
fn review_task_name(reg: &Registry, project: &str, id: u64) -> Result<String> {
    let mut err = None;
    let name = pick_review_name(project, id, |n| match reg.task_by_name(n) {
        Ok(t) => t.is_some(),
        // stop at the first error; it is returned below
        Err(e) => {
            err.get_or_insert(e);
            false
        }
    });
    match err {
        Some(e) => Err(e),
        None => Ok(name),
    }
}

/// The first name not `taken`: `review-<id>`, `review-<project>-<id>`, then
/// `review-<project>-<id>-2`, `-3`, …
fn pick_review_name(project: &str, id: u64, mut taken: impl FnMut(&str) -> bool) -> String {
    let short = format!("review-{id}");
    if !taken(&short) {
        return short;
    }
    let project: String = project
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '_' | '.' => c,
            _ => '-',
        })
        .collect();
    let long = format!("review-{}-{id}", project.trim_matches('-'));
    std::iter::once(long.clone())
        .chain((2..).map(|n| format!("{long}-{n}")))
        .find(|c| !taken(c))
        .unwrap()
}

/// Turns a failed review start into the one launch error every client shows. The retry is
/// `fleet review start`, not `fleet task reopen`: that would start an agent without the
/// review prompt.
fn launch_report(
    project: &Project,
    preset: &ResolvedTask,
    id: u64,
) -> impl Fn(anyhow::Error, &TaskRec) -> anyhow::Error {
    let machine = preset.machine.name.clone();
    let remote = preset.machine.provider != "local";
    let retry = format!(
        "fleet review start {id} --repo {}",
        shell_words::quote(&project.name)
    );
    move |e, t| {
        super::launch::report(
            e,
            super::launch::Report {
                task: &t.name,
                project: &t.project,
                machine: &machine,
                step: "preparing the launch",
                retry: retry.clone(),
                prompt_kept: false,
                remote,
            },
        )
    }
}

/// Attach to a started review when asked. Called after the start's own error handling: the
/// review runs by now, so a failed attach (an ssh drop) must not close its task.
async fn attach_to(engine: &Engine, c: Created, attach: bool) -> Result<Created> {
    if attach {
        task::attach(engine, &crate::address::Address::parse(&c.address)?, None)
            .await
            .with_context(|| format!("{} started, but attaching to it failed", c.address))?;
    }
    Ok(c)
}

/// A review workspace with its agent in `rec`, checked out detached at `refspec`.
async fn spawn_review(
    engine: &Engine,
    project: &Project,
    rec: &TaskRec,
    preset: ResolvedTask,
    review: &ReviewRow,
    refspec: String,
    log: &Progress,
) -> Result<Created> {
    let facts = super::prompt::Facts {
        slug: rec.name.clone(),
        repo: project.name.clone(),
        review_id: review.display_id.clone(),
        review_url: review.url.clone(),
        review_title: review.title.clone(),
        source_branch: review.source_branch.clone(),
        target_branch: review.target_branch.clone(),
        ..Default::default()
    };
    let prompt = super::prompt::fill(preset.prompt.as_deref().unwrap_or(""), &facts);
    let place = task::place_for(
        engine,
        project,
        preset.machine.clone(),
        rec,
        Some(&preset.agent),
        log,
    )
    .await?;
    let ws = preset.agent.name.clone();
    let s = task::spawn_workspace(
        engine,
        project,
        rec,
        &place,
        &ws,
        Checkout::Detached { refspec },
        Some(AgentPlan {
            preset,
            prompt,
            review: Some(review.clone()),
        }),
        log,
    )
    .await?;
    let out = Created {
        task: s.task.clone(),
        address: s.address.clone(),
        branch: None,
        path: s.workspace.path.clone(),
        machine: s.workspace.machine_name.clone(),
        host: s.workspace.host.clone(),
        port: s.agent.as_ref().and_then(|a| a.port),
        agent: s.agent.as_ref().map(|a| a.profile.clone()),
        rereviewed: None,
    };
    Ok(out)
}

/// Move every workspace of an open review task to the review's new head and tell each agent
/// what changed since the commit it last reviewed. A workspace with uncommitted files is
/// skipped and reported, never reset.
async fn rereview(
    engine: &Engine,
    project: &Project,
    t: &TaskRec,
    review: &ReviewRow,
    attach: bool,
    log: &Progress,
) -> Result<Created> {
    let cfg = &engine.config;
    let reg = Registry::open()?;
    let forge = engine
        .review_adapter(t.review_source.as_deref().unwrap_or_default())
        .context("review adapter")?;
    let id = t.review_id.context("review id")?;
    let refspec = forge.fetch_refspec(id);
    let snap = engine.snapshot(false).await;
    let old_task_sha = t.head_sha.clone().unwrap_or_default();
    let mut first: Option<Created> = None;
    let mut skipped = vec![];
    for ws in reg.workspaces(&t.id, true)? {
        let place = task::place_of(cfg, &ws, project).await?;
        let on = place.on();
        let dirty = on
            .run(&["git", "status", "--porcelain"], Some(&ws.path))
            .await
            .unwrap_or_default();
        if !dirty.trim().is_empty() {
            skipped.push(format!("{}/{} (uncommitted files)", t.name, ws.name));
            continue;
        }
        log(&format!("fetch origin {refspec} on {}", place.name));
        on.run(
            &["git", "fetch", "--quiet", "origin", &refspec],
            Some(&place.repo),
        )
        .await?;
        let sha = on
            .run(&["git", "rev-parse", "FETCH_HEAD"], Some(&place.repo))
            .await?
            .trim()
            .to_string();
        let old = ws
            .reviewed_sha
            .clone()
            .unwrap_or_else(|| old_task_sha.clone());
        log(&format!(
            "reset --hard {} in {}/{}",
            short(&sha),
            t.name,
            ws.name
        ));
        on.run(&["git", "reset", "--hard", &sha], Some(&ws.path))
            .await?;
        reg.set_reviewed(&ws.id, &sha)?;
        if let Some(a) = reg.agent_of(&ws.id)? {
            let text = format!(
                "Re-review {}: new commits since {} (now at {}). Diff only what changed, verify your own threads, then plan.",
                review.display_id,
                short(&old),
                short(&review.head_sha)
            );
            match task::run_of(&snap, &a.id) {
                Some(_) => {
                    task::send(
                        engine,
                        &crate::address::Address::parse(&format!("{}/{}", t.name, ws.name))?,
                        &SendMsg::text(text),
                        log,
                    )
                    .await?;
                }
                None => log(&format!(
                    "{}/{} is stopped: restart it to continue the re-review",
                    t.name, ws.name
                )),
            }
        }
        if first.is_none() {
            first = Some(Created {
                task: t.name.clone(),
                address: format!("{}/{}", t.name, ws.name),
                branch: None,
                path: ws.path.clone(),
                machine: ws.machine_name.clone(),
                host: ws.host.clone(),
                port: None,
                agent: None,
                rereviewed: Some((old_task_sha.clone(), review.head_sha.clone())),
            });
        }
    }
    for s in &skipped {
        log(&format!("not moved: {s}"));
    }
    reg.set_head(&t.id, &review.head_sha)?;
    let out = first.with_context(|| {
        format!(
            "no workspace of {} could be moved: {}",
            t.name,
            if skipped.is_empty() {
                "it has none (fleet task reopen)".to_string()
            } else {
                skipped.join(", ")
            }
        )
    })?;
    if attach {
        task::attach(engine, &crate::address::Address::parse(&out.address)?, None).await?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::pick_review_name;

    #[test]
    fn review_names_are_unique_across_projects() {
        let taken = |names: &'static [&'static str]| move |n: &str| names.contains(&n);
        assert_eq!(pick_review_name("monid", 349, taken(&[])), "review-349");
        // MR !349 of monid-services is parked as review-349: PR #349 of monid gets its own name
        assert_eq!(
            pick_review_name("monid", 349, taken(&["review-349"])),
            "review-monid-349"
        );
        assert_eq!(
            pick_review_name(
                "monid",
                349,
                taken(&["review-349", "review-monid-349", "review-monid-349-2"])
            ),
            "review-monid-349-3"
        );
        // a project name that is not a valid task name
        let name = pick_review_name("My Repo/API", 7, taken(&["review-7"]));
        assert_eq!(name, "review-my-repo-api-7");
        assert!(crate::slug::is_valid(&name));
    }
}
