//! The credential interfaces: what fleet needs from wherever credentials come from.
//!
//! - [`CredentialSource`] reads ONE value (a command, a file, an environment variable).
//! - [`CredentialStore`] is a set of named credentials: their definitions, and a way to read
//!   each value. The `local` store is built from the config; a shared team store is another
//!   adapter of the same trait, so machine profiles and delivery never change.
//!
//! A value only ever exists as a [`Secret`], which never prints and never serialises. A read
//! returns a [`Lease`]: the value and, when it is known, when it stops working.

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Serialize;

/// A credential value. `Debug` shows its length only; there is no `Display` or `Serialize`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Vec<u8>);

impl Secret {
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }
    pub fn expose(&self) -> &[u8] {
        &self.0
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Secret({} bytes)", self.0.len())
    }
}

/// A credential value with the time it stops working, when known (an OAuth login's
/// `expires`). A store may hand out short-lived values; callers renew before `expires_at`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub value: Secret,
    pub expires_at: Option<DateTime<Utc>>,
}

impl Lease {
    /// A value whose expiry is read from it: the earliest `expires` / `expires_at` /
    /// `expiresAt` / `expiry` (seconds or milliseconds) in a JSON login that is still in the
    /// future, else the latest one that has passed. `None` for anything else.
    pub fn new(value: Secret) -> Self {
        let expires_at = super::expiry_of(value.expose(), Utc::now());
        Self { value, expires_at }
    }
}

/// Where a credential appears on a machine. A pushed credential has at least one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Targets {
    /// A variable exported in every shell (`GITLAB_TOKEN`).
    pub env: Option<String>,
    /// A file relative to the machine's home (`.local/share/opencode/auth.json`).
    pub path: Option<String>,
    /// Git hosts this token answers for over HTTPS (`gitlab.example.com`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub git: Vec<String>,
    /// The user name git sends with the token on those hosts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_user: Option<String>,
}

impl Targets {
    pub fn is_empty(&self) -> bool {
        self.env.is_none() && self.path.is_none() && self.git.is_empty()
    }

    /// `$GITLAB_TOKEN`, `~/.local/share/opencode/auth.json`, `git gitlab.com`, joined by `, `.
    pub fn label(&self) -> String {
        let mut v = vec![];
        if let Some(e) = &self.env {
            v.push(format!("${e}"));
        }
        if let Some(p) = &self.path {
            v.push(format!("~/{p}"));
        }
        if !self.git.is_empty() {
            v.push(format!("git {}", self.git.join(" ")));
        }
        if v.is_empty() {
            return "(not pushed)".into();
        }
        v.join(", ")
    }
}

/// A credential's definition, without its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Credential {
    /// The name machine profiles list (`gitlab`).
    pub name: String,
    /// The kind of source (`cmd`, `file`, `env`; a team store names itself).
    pub source_kind: String,
    /// What the source reads, for people (`glab config get token`, `~/x/auth.json`).
    pub source: String,
    pub targets: Targets,
    /// OAuth refresh tokens are removed before delivery.
    pub strip_refresh: bool,
}

/// Reads one credential value.
#[async_trait]
pub trait CredentialSource: Send + Sync {
    /// `cmd` | `file` | `env`.
    fn kind(&self) -> &'static str;
    /// What it reads, for people. Never the value.
    fn describe(&self) -> String;
    async fn read(&self) -> Result<Lease>;
}

/// A set of named credentials.
#[async_trait]
pub trait CredentialStore: Send + Sync {
    /// `local` (and later e.g. a team server).
    fn name(&self) -> &'static str;
    /// Every definition. Reads no value.
    fn list(&self) -> Vec<Credential>;
    /// The value of `name`, ready to deliver (refresh tokens already removed when asked).
    /// Always read fresh: a store does not cache, so a rotated value is seen at once.
    async fn read(&self, name: &str) -> Result<Lease>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_never_prints() {
        let s = Secret::new("glpat-very-secret");
        assert_eq!(format!("{s:?}"), "Secret(17 bytes)");
    }

    #[test]
    fn target_labels() {
        let t = Targets {
            env: Some("GITLAB_TOKEN".into()),
            path: Some("a/b.json".into()),
            git: vec!["gitlab.com".into()],
            git_user: None,
        };
        assert_eq!(t.label(), "$GITLAB_TOKEN, ~/a/b.json, git gitlab.com");
        assert_eq!(Targets::default().label(), "(not pushed)");
    }
}
