//! How clients find the server: `<data dir>/server.json` says where it listens and
//! `<data dir>/server.token` is the bearer token every request must carry. Both are mode
//! 0600. The discovery file is written on bind and removed on a clean exit; a reader treats
//! it as stale when the server at its URL does not answer `/v1/health`.

use super::StartedBy;
use crate::config::data_dir;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Discovery {
    pub url: String,
    pub pid: u32,
    pub version: String,
    /// The server's [`super::build_id`].
    #[serde(default)]
    pub build: String,
    pub started_by: StartedBy,
    pub started_at: DateTime<Utc>,
}

pub fn path() -> PathBuf {
    data_dir().join("server.json")
}

pub fn token_path() -> PathBuf {
    data_dir().join("server.token")
}

pub fn log_path() -> PathBuf {
    data_dir().join("server.log")
}

pub fn read() -> Option<Discovery> {
    let text = fs::read_to_string(path()).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write(d: &Discovery) -> Result<()> {
    let p = path();
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir)?;
    }
    write_private(&p, &serde_json::to_string_pretty(d)?)
        .with_context(|| format!("write {}", p.display()))
}

pub fn remove() {
    let _ = fs::remove_file(path());
}

/// The token, created on first use (32 random bytes as hex).
pub fn load_or_create_token() -> Result<String> {
    let p = token_path();
    if let Ok(t) = fs::read_to_string(&p) {
        let t = t.trim().to_string();
        if !t.is_empty() {
            return Ok(t);
        }
    }
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let t: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    write_private(&p, &t).with_context(|| format!("write {}", p.display()))?;
    Ok(t)
}

/// The token a client should present: `$FLEET_SERVER_TOKEN`, else the token file.
pub fn client_token() -> Option<String> {
    if let Ok(t) = std::env::var("FLEET_SERVER_TOKEN") {
        if !t.trim().is_empty() {
            return Some(t.trim().to_string());
        }
    }
    fs::read_to_string(token_path())
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

fn write_private(p: &PathBuf, contents: &str) -> std::io::Result<()> {
    let tmp = p.with_extension("tmp");
    fs::write(&tmp, contents)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, p)
}
