//! The credential interfaces: what fleet needs from wherever credentials come from.
//!
//! - [`CredentialSource`] reads ONE value (a command, a file, an environment variable).
//! - [`CredentialStore`] is a set of named credentials: their definitions, and a way to read
//!   each value. The `local` store is built from the config; a shared team store is another
//!   adapter of the same trait, so machine profiles and delivery never change.
//!
//! A value only ever exists as a [`Secret`], which never prints and never serialises.

use anyhow::Result;
use async_trait::async_trait;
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

/// Where a credential appears on a machine. A pushed credential has at least one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Targets {
    /// A variable exported in every shell (`GITLAB_TOKEN`).
    pub env: Option<String>,
    /// A file relative to the machine's home (`.local/share/opencode/auth.json`).
    pub path: Option<String>,
}

impl Targets {
    pub fn is_empty(&self) -> bool {
        self.env.is_none() && self.path.is_none()
    }

    /// `$GITLAB_TOKEN`, `~/.local/share/opencode/auth.json`, or both joined by `, `.
    pub fn label(&self) -> String {
        let mut v = vec![];
        if let Some(e) = &self.env {
            v.push(format!("${e}"));
        }
        if let Some(p) = &self.path {
            v.push(format!("~/{p}"));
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
    async fn read(&self) -> Result<Secret>;
}

/// A set of named credentials.
#[async_trait]
pub trait CredentialStore: Send + Sync {
    /// `local` (and later e.g. a team server).
    fn name(&self) -> &'static str;
    /// Every definition. Reads no value.
    fn list(&self) -> Vec<Credential>;
    /// The value of `name`, ready to deliver (refresh tokens already removed when asked).
    async fn read(&self, name: &str) -> Result<Secret>;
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
        };
        assert_eq!(t.label(), "$GITLAB_TOKEN, ~/a/b.json");
    }
}
