//! Credential adapters: the `cmd`, `file` and `env` sources, and the `local` store built from
//! the config.

use super::interfaces::{Credential, CredentialSource, CredentialStore, Lease, Secret, Targets};
use crate::config::{Config, CredentialDef};
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a `cmd` source may run. A command that waits for a person (a password prompt, a
/// biometric check) fails instead of hanging a start or the server's refresh loop.
pub const CMD_TIMEOUT: Duration = Duration::from_secs(30);

/// A shell command's stdout, trailing newline removed.
pub struct CmdSource {
    pub cmd: String,
}

#[async_trait]
impl CredentialSource for CmdSource {
    fn kind(&self) -> &'static str {
        "cmd"
    }
    fn describe(&self) -> String {
        self.cmd.clone()
    }
    async fn read(&self) -> Result<Lease> {
        let run = tokio::process::Command::new("sh")
            .args(["-c", &self.cmd])
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output();
        let out = match tokio::time::timeout(CMD_TIMEOUT, run).await {
            Ok(r) => r.context("running the command")?,
            Err(_) => bail!(
                "command timed out after {} s (does it wait for a prompt?)",
                CMD_TIMEOUT.as_secs()
            ),
        };
        if !out.status.success() {
            bail!(
                "command failed ({}): {}",
                out.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        let mut v = out.stdout;
        while matches!(v.last(), Some(b'\n' | b'\r')) {
            v.pop();
        }
        if v.is_empty() {
            bail!("command printed nothing");
        }
        Ok(Lease::new(Secret::new(v)))
    }
}

/// A file on this computer.
pub struct FileSource {
    pub path: PathBuf,
}

#[async_trait]
impl CredentialSource for FileSource {
    fn kind(&self) -> &'static str {
        "file"
    }
    fn describe(&self) -> String {
        tilde(&self.path)
    }
    async fn read(&self) -> Result<Lease> {
        let v = tokio::fs::read(&self.path)
            .await
            .with_context(|| format!("reading {}", tilde(&self.path)))?;
        if v.is_empty() {
            bail!("{} is empty", tilde(&self.path));
        }
        Ok(Lease::new(Secret::new(v)))
    }
}

/// A variable in fleet's own environment.
pub struct EnvSource {
    pub var: String,
}

#[async_trait]
impl CredentialSource for EnvSource {
    fn kind(&self) -> &'static str {
        "env"
    }
    fn describe(&self) -> String {
        format!("${}", self.var)
    }
    async fn read(&self) -> Result<Lease> {
        match std::env::var_os(&self.var) {
            Some(v) if !v.is_empty() => {
                Ok(Lease::new(Secret::new(v.to_string_lossy().into_owned())))
            }
            _ => bail!("${} is not set", self.var),
        }
    }
}

/// `/Users/me/x` -> `~/x`, for people.
fn tilde(p: &Path) -> String {
    match p.strip_prefix(crate::config::home()) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => p.display().to_string(),
    }
}

/// A shell variable name: `[A-Za-z_][A-Za-z0-9_]*`.
pub fn valid_env_name(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_')
        && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// A credential name: a letter or digit, then `[A-Za-z0-9_.-]*` (it becomes a file name on
/// the machine). Names fleet uses for its own files there are refused.
pub fn valid_name(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphanumeric())
        && c.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-'))
        && !super::layout::RESERVED.contains(&s)
        && !s.contains(super::layout::PENDING)
}

/// A git host: `gitlab.example.com` or `host:8443`, no scheme or path.
fn valid_host(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
        && !s.starts_with(['.', '-', ':'])
}

/// A home-relative target path: relative, no `..`, not empty.
fn valid_rel_path(s: &str) -> bool {
    let p = Path::new(s);
    !s.is_empty()
        && p.is_relative()
        && p.components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// One credential from config: its definition and its source.
pub struct Resolved {
    pub credential: Credential,
    pub source: Box<dyn CredentialSource>,
}

fn nonempty(o: &Option<String>) -> Option<&str> {
    o.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// The source of one definition: exactly one of `cmd`, `file`, `from_env`.
pub fn resolve_source(d: &CredentialDef) -> Result<Box<dyn CredentialSource>> {
    let sources = [
        nonempty(&d.cmd).is_some(),
        nonempty(&d.file).is_some(),
        nonempty(&d.from_env).is_some(),
    ];
    if sources.iter().filter(|b| **b).count() != 1 {
        bail!("exactly one of cmd, file, from_env");
    }
    Ok(if let Some(c) = nonempty(&d.cmd) {
        Box::new(CmdSource { cmd: c.into() })
    } else if let Some(f) = nonempty(&d.file) {
        Box::new(FileSource {
            path: crate::config::expand(Path::new(f)),
        })
    } else {
        let v = nonempty(&d.from_env).unwrap();
        if !valid_env_name(v) {
            bail!("from_env `{v}` is not a variable name");
        }
        Box::new(EnvSource { var: v.into() })
    })
}

/// Check and resolve one definition. Errors name the problem, not the credential (callers
/// prefix `credentials.<name>: `). Targets are optional here: a credential used only as a
/// provider `api_key` needs none; one a profile pushes needs one (`config::validate`).
pub fn resolve(name: &str, d: &CredentialDef) -> Result<Resolved> {
    if !valid_name(name) {
        bail!(
            "the name must start with a letter or digit, use only letters, digits, `_`, `.` and `-`, \
             not contain `.new-`, and not be {}",
            super::layout::RESERVED.join(", ")
        );
    }
    let source = resolve_source(d)?;
    let mut path = nonempty(&d.path).map(|p| p.trim_start_matches("~/").to_string());
    let env = nonempty(&d.env).map(String::from);
    if let Some(f) = nonempty(&d.file) {
        if env.is_none() && path.is_none() && d.git.as_ref().is_none_or(|g| g.is_empty()) {
            // A login file goes to the same place on the machine.
            let full = crate::config::expand(Path::new(f));
            if let Ok(rest) = full.strip_prefix(crate::config::home()) {
                path = Some(rest.to_string_lossy().into_owned());
            }
        }
    }
    if let Some(e) = &env {
        if !valid_env_name(e) {
            bail!("env `{e}` is not a variable name");
        }
    }
    if let Some(p) = &path {
        if !valid_rel_path(p) {
            bail!("path `{p}` must be relative to the machine's home, without `..`");
        }
    }
    let mut git = vec![];
    for h in d.git.iter().flatten() {
        let h = h
            .trim()
            .trim_start_matches("https://")
            .trim_end_matches('/')
            .to_ascii_lowercase();
        if !valid_host(&h) {
            bail!("git `{h}` is not a host name (e.g. \"gitlab.example.com\")");
        }
        if !git.contains(&h) {
            git.push(h);
        }
    }
    let git_user = nonempty(&d.git_user).map(String::from);
    if let Some(u) = &git_user {
        if git.is_empty() {
            bail!("git_user needs git = \"<host>\"");
        }
        if u.contains(['\n', '\'', '"', '\\', '$', '`']) {
            bail!("git_user `{u}` has a character git helpers cannot carry");
        }
    }
    Ok(Resolved {
        credential: Credential {
            name: name.to_string(),
            source_kind: source.kind().to_string(),
            source: source.describe(),
            targets: Targets {
                env,
                path,
                git,
                git_user,
            },
            strip_refresh: d.strip_refresh.unwrap_or(false),
        },
        source,
    })
}

/// Every definition problem in config: `credentials.<name>: …`.
pub fn problems(cfg: &Config) -> Vec<String> {
    cfg.credentials
        .iter()
        .filter_map(|(n, d)| {
            resolve(n, d)
                .err()
                .map(|e| format!("credentials.{n}: {e:#}"))
        })
        .collect()
}

/// The credentials defined in this computer's config, read here.
pub struct LocalStore {
    items: BTreeMap<String, Resolved>,
}

impl LocalStore {
    /// Definitions that fail to resolve are left out (config validation already reported
    /// them as fatal, so this only happens in tests).
    pub fn from_config(cfg: &Config) -> Self {
        let items = cfg
            .credentials
            .iter()
            .filter_map(|(n, d)| resolve(n, d).ok().map(|r| (n.clone(), r)))
            .collect();
        Self { items }
    }
}

#[async_trait]
impl CredentialStore for LocalStore {
    fn name(&self) -> &'static str {
        "local"
    }
    fn list(&self) -> Vec<Credential> {
        self.items.values().map(|r| r.credential.clone()).collect()
    }
    async fn read(&self, name: &str) -> Result<Lease> {
        let r = self
            .items
            .get(name)
            .with_context(|| format!("credentials.{name} is not defined"))?;
        let lease = r
            .source
            .read()
            .await
            .with_context(|| format!("credentials.{name}"))?;
        Ok(if r.credential.strip_refresh {
            Lease {
                value: super::strip_refresh_bytes(lease.value),
                ..lease
            }
        } else {
            lease
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(f: impl FnOnce(&mut CredentialDef)) -> CredentialDef {
        let mut d = CredentialDef::default();
        f(&mut d);
        d
    }

    #[test]
    fn exactly_one_source_and_a_target() {
        let err = |d: CredentialDef| resolve("x", &d).err().unwrap().to_string();
        assert_eq!(
            err(def(|d| {
                d.cmd = Some("a".into());
                d.from_env = Some("B".into());
                d.env = Some("T".into());
            })),
            "exactly one of cmd, file, from_env"
        );
        // No target is fine for a definition (an `api_key`); pushing it needs one.
        assert!(resolve("x", &def(|d| d.cmd = Some("a".into()))).is_ok());
        assert!(err(def(|d| {
            d.cmd = Some("a".into());
            d.env = Some("1BAD".into());
        }))
        .contains("not a variable name"));
        assert!(err(def(|d| {
            d.cmd = Some("a".into());
            d.path = Some("../etc/x".into());
        }))
        .contains("relative"));
        assert!(resolve("a/b", &def(|d| d.cmd = Some("a".into()))).is_err());
        for reserved in ["env.sh", ".digest", ".x", "gitlab.new-x1", "-x"] {
            assert!(
                resolve(reserved, &def(|d| d.cmd = Some("a".into()))).is_err(),
                "{reserved}"
            );
        }
    }

    #[test]
    fn git_targets() {
        let r = resolve(
            "gl",
            &def(|d| {
                d.cmd = Some("a".into());
                d.git = Some(vec![
                    "https://GitLab.example.com/".into(),
                    "gitlab.example.com".into(),
                ]);
            }),
        )
        .unwrap();
        assert_eq!(r.credential.targets.git, vec!["gitlab.example.com"]);
        assert!(!r.credential.targets.is_empty());
        let err = |d: CredentialDef| resolve("x", &d).err().unwrap().to_string();
        assert!(err(def(|d| {
            d.cmd = Some("a".into());
            d.git = Some(vec!["gitlab.com/group".into()]);
        }))
        .contains("not a host"));
        assert!(err(def(|d| {
            d.cmd = Some("a".into());
            d.env = Some("T".into());
            d.git_user = Some("me".into());
        }))
        .contains("git_user needs git"));
    }

    #[test]
    fn login_file_defaults_to_the_same_home_path() {
        let r = resolve(
            "opencode",
            &def(|d| d.file = Some("~/.local/share/opencode/auth.json".into())),
        )
        .unwrap();
        assert_eq!(
            r.credential.targets.path.as_deref(),
            Some(".local/share/opencode/auth.json")
        );
        assert_eq!(r.credential.source_kind, "file");
        assert_eq!(r.credential.source, "~/.local/share/opencode/auth.json");
    }

    #[tokio::test]
    async fn sources_read_and_fail_without_the_value() {
        let ok = CmdSource {
            cmd: "printf 'tok\\n'".into(),
        };
        assert_eq!(ok.read().await.unwrap().value.expose(), b"tok");
        let bad = CmdSource {
            cmd: "echo nope >&2; exit 3".into(),
        };
        let e = bad.read().await.unwrap_err().to_string();
        assert_eq!(e, "command failed (3): nope");
        let missing = EnvSource {
            var: "FLEET_TEST_SURELY_UNSET_VAR".into(),
        };
        assert!(missing.read().await.is_err());
    }

    #[tokio::test]
    async fn local_store_strips_refresh_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("auth.json");
        std::fs::write(&f, r#"{"a":{"access":"x","refresh":"r"}}"#).unwrap();
        let mut cfg = crate::config::Config::from_lua(
            r#"return { agents = { opencode = { harness = "opencode" } }, defaults = { agent = "opencode" } }"#,
            "t",
        )
        .unwrap();
        cfg.credentials.insert(
            "oc".into(),
            def(|d| {
                d.file = Some(f.to_string_lossy().into_owned());
                d.path = Some("x/auth.json".into());
                d.strip_refresh = Some(true);
            }),
        );
        let s = LocalStore::from_config(&cfg);
        assert_eq!(s.list().len(), 1);
        let v = s.read("oc").await.unwrap();
        assert_eq!(v.value.expose(), br#"{"a":{"access":"x","refresh":""}}"#);
        assert!(s.read("nope").await.is_err());
    }
}
