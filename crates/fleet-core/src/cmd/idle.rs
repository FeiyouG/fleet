//! Stop agents left idle or waiting on you (spec: server, "Stop agents left idle or
//! waiting"). An idle opencode keeps the memory it once grabbed (1 to 8 GB seen); only ending
//! the process frees it. The conversation stays, and a restart picks the wait up again.

use crate::model::{Activity, AgentView, Fleet};
use chrono::{DateTime, Utc};

/// One agent the server should stop now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    /// `task/workspace`.
    pub address: String,
    pub agent_id: String,
    /// What it was doing: `Idle` or a wait.
    pub activity: Activity,
    /// Whole hours since its last activity.
    pub hours: i64,
    pub memory_bytes: Option<u64>,
}

/// Whether `a` (on a remote machine when `remote`) has been idle or waiting for longer than
/// `limit_hours` at `now`. `0` = never. A working agent, a remote one, one fleet did not
/// start, one with no run or no known last activity is never due. The clock runs from the
/// later of its last activity and `started` (when its process started: a run restarted
/// without a prompt has an old last activity but is in use again).
pub fn due(
    a: &AgentView,
    remote: bool,
    limit_hours: u64,
    now: DateTime<Utc>,
    started: impl Fn(u32) -> Option<DateTime<Utc>>,
) -> Option<Due> {
    if limit_hours == 0 || remote || a.id.is_empty() || a.untracked || a.paused {
        return None;
    }
    let run = a.run.as_ref()?;
    if run.machine.is_some() || !(run.activity == Activity::Idle || run.activity.is_waiting()) {
        return None;
    }
    let limit = chrono::Duration::hours(limit_hours.min(i64::MAX as u64 / 3600) as i64);
    let since = run.last_activity?;
    if now.signed_duration_since(since) <= limit {
        return None;
    }
    let since = since.max(started(run.pid)?);
    let idle = now.signed_duration_since(since);
    (idle > limit).then(|| Due {
        address: a.address.clone(),
        agent_id: a.id.clone(),
        activity: run.activity,
        hours: idle.num_hours(),
        memory_bytes: run.memory_bytes,
    })
}

/// Every agent of a snapshot that is due (process start times read from this computer).
pub fn due_in(f: &Fleet, limit_hours: u64, now: DateTime<Utc>) -> Vec<Due> {
    f.task_views
        .iter()
        .filter(|t| !t.untracked)
        .flat_map(|t| t.workspaces.iter())
        .filter_map(|w| {
            due(
                w.agent.as_ref()?,
                w.remote,
                limit_hours,
                now,
                crate::procs::started_at,
            )
        })
        .collect()
}

/// The log line for a stop: `stopped review-597/opencode after 14 h plan waits (1.1 GB freed)`.
pub fn describe(d: &Due) -> String {
    let what = match d.activity.wait_word() {
        Some(w) => format!("waiting on a {w}"),
        None => "idle".into(),
    };
    let mem = d
        .memory_bytes
        .map(|b| format!(" ({} freed)", crate::procs::human_bytes(b)))
        .unwrap_or_default();
    format!("stopped {} after {} h {what}{mem}", d.address, d.hours)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AgentRow;

    fn agent(act: Activity, hours_ago: i64, now: DateTime<Utc>) -> AgentView {
        let mut run: AgentRow = serde_json::from_value(serde_json::json!({
            "adapter": "opencode", "pid": 42, "cwd": "/w/fix-a", "activity": act,
        }))
        .unwrap();
        run.last_activity = Some(now - chrono::Duration::hours(hours_ago));
        run.memory_bytes = Some(1_181_116_006);
        AgentView {
            id: "a_1".into(),
            name: "opencode".into(),
            address: "fix-a/opencode".into(),
            harness: "opencode".into(),
            profile: "opencode".into(),
            model: None,
            mode: None,
            conversation_id: Some("ses_1".into()),
            activity: act,
            stopped: None,
            paused: false,
            untracked: false,
            run: Some(run),
        }
    }

    /// Every process started 30 days ago.
    fn old(_: u32) -> Option<DateTime<Utc>> {
        Some(Utc::now() - chrono::Duration::days(30))
    }

    #[test]
    fn restarted_without_a_prompt_is_in_use_again() {
        let now = Utc::now();
        let a = agent(Activity::Idle, 100, now);
        let fresh = |_| Some(now - chrono::Duration::hours(1));
        assert!(due(&a, false, 12, now, fresh).is_none());
        assert!(due(&a, false, 12, now, |_| None).is_none(), "process gone");
    }

    #[test]
    fn idle_or_waiting_past_the_limit() {
        let now = Utc::now();
        let d = due(&agent(Activity::Idle, 13, now), false, 12, now, old).unwrap();
        assert_eq!(d.activity, Activity::Idle);
        assert_eq!(d.hours, 13);
        assert!(due(&agent(Activity::Idle, 11, now), false, 12, now, old).is_none());
        let d = due(&agent(Activity::WaitPlan, 14, now), false, 12, now, old).unwrap();
        assert_eq!(
            describe(&d),
            "stopped fix-a/opencode after 14 h waiting on a plan (1.1 GB freed)"
        );
        assert!(due(&agent(Activity::WaitQuestion, 13, now), false, 12, now, old).is_some());
    }

    #[test]
    fn never_due() {
        let now = Utc::now();
        // working, a limit of 0, remote, untracked, paused, no run, no last activity
        assert!(due(&agent(Activity::Working, 100, now), false, 12, now, old).is_none());
        assert!(due(&agent(Activity::Idle, 100, now), false, 0, now, old).is_none());
        assert!(due(&agent(Activity::Idle, 100, now), true, 12, now, old).is_none());
        let mut a = agent(Activity::Idle, 100, now);
        a.id.clear();
        assert!(due(&a, false, 12, now, old).is_none());
        let mut a = agent(Activity::Idle, 100, now);
        a.paused = true;
        assert!(due(&a, false, 12, now, old).is_none());
        let mut a = agent(Activity::Idle, 100, now);
        a.run = None;
        assert!(due(&a, false, 12, now, old).is_none());
        let mut a = agent(Activity::Idle, 100, now);
        a.run.as_mut().unwrap().last_activity = None;
        assert!(due(&a, false, 12, now, old).is_none());
        let mut a = agent(Activity::Idle, 100, now);
        a.run.as_mut().unwrap().machine = Some("box".into());
        assert!(due(&a, false, 12, now, old).is_none());
    }
}
