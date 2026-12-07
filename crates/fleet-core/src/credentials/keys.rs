//! Provider API keys (`machines.<p>.api_key = "<credential>"`), cached for the whole process.
//!
//! Every fleet command, the TUI and the server build adapters often (the machine list runs
//! every few seconds), so the cache cannot live in an adapter: it lives here, keyed by the
//! credential's name and source. A key is read once per process and read again after the
//! provider answers 401 ([`forget`]), so a rotated key needs no restart.

use super::interfaces::CredentialSource;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::sync::OnceLock;

type Cache = tokio::sync::Mutex<HashMap<String, String>>;

fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// The cache key: the name and what the source reads, so a config edit that changes the
/// source is a different key.
fn key(name: &str, source: &dyn CredentialSource) -> String {
    format!("{name}\0{}\0{}", source.kind(), source.describe())
}

/// The key credential `name` holds, read from `source` the first time in this process. The
/// lock is held while reading, so concurrent first calls run the source once.
pub async fn get(name: &str, source: &dyn CredentialSource) -> Result<String> {
    let k = key(name, source);
    let mut c = cache().lock().await;
    if let Some(v) = c.get(&k) {
        return Ok(v.clone());
    }
    let lease = source
        .read()
        .await
        .with_context(|| format!("reading the API key (credentials.{name})"))?;
    let v = String::from_utf8_lossy(lease.value.expose())
        .trim()
        .to_string();
    c.insert(k, v.clone());
    Ok(v)
}

/// Forget the cached key (the provider refused it). True when there was one, so a caller
/// knows a retry would read it again.
pub async fn forget(name: &str, source: &dyn CredentialSource) -> bool {
    cache().lock().await.remove(&key(name, source)).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::adapters::CmdSource;

    #[tokio::test]
    async fn one_read_per_process_and_again_after_forget() {
        let dir = tempfile::tempdir().unwrap();
        let n = dir.path().join("n");
        let src = CmdSource {
            cmd: format!("echo x >> {}; echo ibk_1", n.display()),
        };
        // Two independent "adapters" (separate source objects with the same definition).
        let src2 = CmdSource {
            cmd: src.cmd.clone(),
        };
        assert_eq!(get("k", &src).await.unwrap(), "ibk_1");
        assert_eq!(get("k", &src2).await.unwrap(), "ibk_1");
        let reads = || std::fs::read_to_string(&n).unwrap().lines().count();
        assert_eq!(reads(), 1);
        assert!(forget("k", &src2).await);
        assert!(!forget("k", &src2).await);
        get("k", &src).await.unwrap();
        assert_eq!(reads(), 2);
    }
}
