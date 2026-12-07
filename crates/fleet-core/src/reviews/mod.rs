//! The reviews collector family. One adapter instance per configured source
//! (`gitlab:group/project`, `github:owner/repo`).

pub mod github;
pub mod gitlab;

use crate::model::ReviewRow;
use anyhow::{bail, Result};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Lines of one file's diff kept in a [`ReviewDetail`]; the rest is cut and marked
/// `truncated` (the full diff is one click away on the forge).
pub const DIFF_LINES: usize = 2000;

/// One MR/PR with what a review screen shows, the same shape for every forge.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewDetail {
    pub review: ReviewRow,
    /// Markdown, as written on the forge.
    pub description: String,
    pub pipeline: Vec<Job>,
    pub threads: Vec<Thread>,
    pub files: Vec<FileChange>,
}

/// One CI job (GitLab) or check run (GitHub).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Job {
    pub name: String,
    pub stage: Option<String>,
    /// `success`, `failed`, `running`, `pending`, `skipped`, `canceled`, `manual`.
    pub status: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Thread {
    pub resolved: bool,
    pub resolvable: bool,
    /// File and line it is attached to, for a code comment.
    pub path: Option<String>,
    pub line: Option<u32>,
    pub comments: Vec<Comment>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Comment {
    pub author: String,
    pub body: String,
    pub created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FileChange {
    pub path: String,
    /// The path before a rename.
    pub old_path: Option<String>,
    /// `added`, `modified`, `removed`, `renamed`.
    pub status: String,
    pub added: u32,
    pub removed: u32,
    /// Unified diff hunks (no file header).
    pub diff: String,
    pub truncated: bool,
}

/// Cut a diff to [`DIFF_LINES`] lines.
pub fn cap_diff(diff: &str) -> (String, bool) {
    let n = diff.lines().count();
    if n <= DIFF_LINES {
        return (diff.to_string(), false);
    }
    let kept: Vec<&str> = diff.lines().take(DIFF_LINES).collect();
    (kept.join("\n"), true)
}

/// Count `+`/`-` lines of a unified diff (hunk headers excluded).
pub fn diff_stats(diff: &str) -> (u32, u32) {
    let mut a = 0;
    let mut r = 0;
    for l in diff.lines() {
        if l.starts_with('+') && !l.starts_with("+++") {
            a += 1;
        } else if l.starts_with('-') && !l.starts_with("---") {
            r += 1;
        }
    }
    (a, r)
}

/// Review details fetched on demand, newest last. Bounded: at most `cap` entries, each kept
/// `ttl`; the oldest goes first when full.
#[derive(Default)]
pub struct DetailCache {
    inner: Mutex<VecDeque<(String, Instant, Arc<ReviewDetail>)>>,
}

impl DetailCache {
    pub fn get(&self, key: &str, ttl: Duration) -> Option<Arc<ReviewDetail>> {
        let mut q = self.inner.lock().expect("detail cache");
        q.retain(|(_, at, _)| at.elapsed() < ttl);
        q.iter()
            .find(|(k, _, _)| k == key)
            .map(|(_, _, d)| d.clone())
    }

    pub fn put(&self, key: &str, d: Arc<ReviewDetail>, cap: usize) {
        let mut q = self.inner.lock().expect("detail cache");
        q.retain(|(k, _, _)| k != key);
        q.push_back((key.to_string(), Instant::now(), d));
        while q.len() > cap.max(1) {
            q.pop_front();
        }
    }

    pub fn len(&self) -> usize {
        self.inner.lock().expect("detail cache").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[async_trait]
pub trait ReviewAdapter: Send + Sync {
    /// `gitlab:group/project`
    fn source(&self) -> &str;

    /// Every open review of the source.
    async fn open_reviews(&self) -> Result<Vec<ReviewRow>>;

    /// One review by id, any state.
    async fn review(&self, id: u64) -> Result<ReviewRow>;

    /// The most recently merged review whose source branch is `branch`, if any. Not enriched
    /// (no approvals/threads): callers only need its status, id and head sha. The open-review
    /// list never contains merged ones, so `close` and gc ask for them per branch.
    async fn merged_for_branch(&self, branch: &str) -> Result<Option<ReviewRow>>;

    /// The refspec that fetches the review's head into `FETCH_HEAD`.
    fn fetch_refspec(&self, id: u64) -> String;

    /// Parse an id or URL belonging to this source.
    fn parse_id(&self, s: &str) -> Option<u64>;

    /// The forge's id prefix (`!` GitLab, `#` GitHub).
    fn id_prefix(&self) -> &'static str;

    /// One review with its description, CI jobs, threads with their comments, and changed
    /// files with (capped) diffs: what the desktop app's review screen draws.
    async fn detail(&self, id: u64) -> Result<ReviewDetail>;
}

pub fn adapter_for(source: &str) -> Result<Box<dyn ReviewAdapter>> {
    match source.split_once(':') {
        Some(("gitlab", project)) => Ok(Box::new(gitlab::GitLab::new(project))),
        Some(("github", repo)) => Ok(Box::new(github::GitHub::new(repo))),
        Some((kind, _)) => {
            bail!("unknown review source kind `{kind}` in `{source}` (known: gitlab, github)")
        }
        None => bail!("review source must look like `gitlab:group/project`, got `{source}`"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_cache_is_bounded_and_expires() {
        let c = DetailCache::default();
        let d = |n: u64| {
            Arc::new(ReviewDetail {
                review: serde_json::from_value(serde_json::json!({
                    "source":"gitlab:a/b","id":n,"display_id":"!1","title":"","author":"",
                    "source_branch":"","target_branch":"","draft":false,"ci":"none",
                    "approvals":[],"threads":{"total":0,"resolved":0,"unresolved":0},
                    "status":"open","head_sha":"","url":"","updated_at":null
                }))
                .unwrap(),
                description: String::new(),
                pipeline: vec![],
                threads: vec![],
                files: vec![],
            })
        };
        let long = Duration::from_secs(60);
        c.put("a", d(1), 2);
        c.put("b", d(2), 2);
        c.put("c", d(3), 2);
        assert_eq!(c.len(), 2);
        assert!(c.get("a", long).is_none(), "oldest dropped first");
        assert_eq!(c.get("c", long).unwrap().review.id, 3);
        assert!(c.get("b", Duration::ZERO).is_none(), "expired");
    }

    #[test]
    fn diff_capped_and_counted() {
        let big: String = (0..DIFF_LINES + 5).map(|i| format!("+{i}\n")).collect();
        let (d, t) = cap_diff(&big);
        assert!(t);
        assert_eq!(d.lines().count(), DIFF_LINES);
        assert_eq!(diff_stats("@@ -1 +1 @@\n-a\n+b\n+c\n context"), (2, 1));
    }
}
