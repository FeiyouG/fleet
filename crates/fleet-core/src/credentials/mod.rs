//! Credentials: defined once, in fleet's own terms, and delivered to any machine of any
//! provider the same way (spec: credentials).
//!
//! - `interfaces/` is what the rest of fleet depends on: [`CredentialSource`] (one value) and
//!   [`CredentialStore`] (a set of named credentials). A read returns a [`Lease`].
//! - `adapters/` holds the `cmd`, `file` and `env` sources and the `local` store built from
//!   the config.
//! - `layout` is what fleet installs on a machine (paths, `env.sh`, git helpers, the check and
//!   install scripts). It is pure text, so a later in-machine agent can install the same way.
//! - `delivery` puts values onto a machine through the machine interface only (`exec` +
//!   `write_file`), so a new provider gets credentials without any code of its own.
//! - `keys` caches provider API keys for the whole process.

pub mod adapters;
pub mod delivery;
pub mod interfaces;
pub mod keys;
pub mod layout;

pub use adapters::LocalStore;
pub use delivery::{deliver, push, read_all, remove_all, Pushed, Values};
pub use interfaces::*;

use crate::config::{Config, MachineConfig};
use chrono::{DateTime, TimeZone, Utc};

/// The store fleet reads credentials from. Today the config on this computer; a shared team
/// store would be chosen here.
pub fn store(cfg: &Config) -> Box<dyn CredentialStore> {
    Box::new(LocalStore::from_config(cfg))
}

/// Read the credentials machine profile `profile` lists. A `local` profile gets none (this
/// computer already has them). Called before a machine is acquired, so a broken credential
/// stops a start before anything is created.
pub async fn read_for_profile(cfg: &Config, profile: &MachineConfig) -> anyhow::Result<Values> {
    if profile.provider == "local" {
        return Ok(vec![]);
    }
    read_all(store(cfg).as_ref(), &profile.credentials).await
}

/// [`read_for_profile`] then deliver to machine `id`.
pub async fn push_for_profile(
    cfg: &Config,
    profile: &MachineConfig,
    adapter: &dyn crate::machines::MachineAdapter,
    id: &str,
) -> anyhow::Result<Pushed> {
    let items = read_for_profile(cfg, profile).await?;
    deliver(adapter, id, &items).await
}

/// Logins with every refresh token removed, so only the computer that owns them refreshes.
/// A string token becomes `""` rather than disappearing: opencode drops an OAuth login whose
/// `refresh` field is missing (its schema requires the string), so a login without the key
/// is not used at all and opencode quietly picks another provider.
pub fn strip_refresh(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(m) => {
            let is_refresh = |k: &str| {
                let k = k.to_ascii_lowercase().replace(['_', '-'], "");
                k == "refresh" || k == "refreshtoken"
            };
            m.retain(|k, x| !is_refresh(k) || x.is_string());
            for (k, x) in m.iter_mut() {
                if is_refresh(k) {
                    *x = serde_json::Value::String(String::new());
                }
            }
            for x in m.values_mut() {
                strip_refresh(x);
            }
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(strip_refresh),
        _ => {}
    }
}

/// [`strip_refresh`] on a value that may be JSON; anything else is returned unchanged.
pub fn strip_refresh_bytes(v: Secret) -> Secret {
    match serde_json::from_slice::<serde_json::Value>(v.expose()) {
        Ok(mut j) if j.is_object() || j.is_array() => {
            strip_refresh(&mut j);
            Secret::new(serde_json::to_vec(&j).expect("a JSON value serialises"))
        }
        _ => v,
    }
}

/// When a JSON login stops working: the earliest expiry key (`expires`, `expires_at`,
/// `expiresAt`, `expiry`) still after `now`, else the latest one before it (everything
/// expired). Numbers above 10^11 are milliseconds, others seconds; 0 means "never" and is
/// ignored. `None` for a value that is not JSON or names no expiry.
pub fn expiry_of(bytes: &[u8], now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    fn walk(v: &serde_json::Value, out: &mut Vec<DateTime<Utc>>) {
        match v {
            serde_json::Value::Object(m) => {
                for (k, x) in m {
                    let key = k.to_ascii_lowercase().replace(['_', '-'], "");
                    if matches!(key.as_str(), "expires" | "expiresat" | "expiry") {
                        if let Some(n) = x.as_f64().filter(|n| *n > 0.0) {
                            let ms = if n > 1e11 { n } else { n * 1000.0 };
                            if let chrono::LocalResult::Single(t) =
                                Utc.timestamp_millis_opt(ms as i64)
                            {
                                out.push(t);
                            }
                        }
                    }
                    walk(x, out);
                }
            }
            serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let mut all = vec![];
    walk(&v, &mut all);
    let future = all.iter().filter(|t| **t > now).min().copied();
    future.or_else(|| all.into_iter().max())
}

/// `in 1h40m`, `in 12m`, `expired 3h ago`: for people.
pub fn expiry_label(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let d = at.signed_duration_since(now);
    let human = |mins: i64| {
        let mins = mins.abs();
        if mins >= 48 * 60 {
            format!("{}d", mins / (24 * 60))
        } else if mins >= 60 {
            format!("{}h{:02}m", mins / 60, mins % 60)
        } else {
            format!("{mins}m")
        }
    };
    if d.num_seconds() >= 0 {
        format!("expires in {}", human(d.num_minutes()))
    } else {
        format!("expired {} ago", human(d.num_minutes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_tokens_are_removed() {
        let mut v = serde_json::json!({
            "anthropic": {"type": "oauth", "access": "a", "refresh": "r", "expires": 1},
            "mcp": {"grafana": {"tokens": {"accessToken": "x", "refreshToken": "y", "refresh_token": "z", "Refresh-Token": "w"}}}
        });
        strip_refresh(&mut v);
        let s = v.to_string();
        for gone in ["\"r\"", "\"y\"", "\"z\"", "\"w\""] {
            assert!(!s.contains(gone), "{s}");
        }
        assert!(s.contains("\"access\":\"a\"") && s.contains("\"accessToken\":\"x\""));
        // The key stays, empty: opencode ignores an OAuth login without `refresh`.
        assert_eq!(v["anthropic"]["refresh"], "");
        assert_eq!(v["mcp"]["grafana"]["tokens"]["refreshToken"], "");
        let mut o = serde_json::json!({"a": {"refresh": {"token": "t"}}});
        strip_refresh(&mut o);
        assert!(
            o["a"].get("refresh").is_none(),
            "a non-string token goes entirely"
        );
    }

    #[test]
    fn non_json_is_unchanged() {
        let v = strip_refresh_bytes(Secret::new("glpat-abc"));
        assert_eq!(v.expose(), b"glpat-abc");
    }

    #[test]
    fn expiry_from_logins() {
        let now = Utc.timestamp_opt(1_800_000_000, 0).unwrap();
        // opencode: milliseconds; MCP: seconds (float); a client secret's 0 = never.
        let v = br#"{"anthropic":{"expires":1800003600000},
                     "mcp":{"a":{"tokens":{"expiresAt":1800000600.5}},
                            "b":{"clientInfo":{"clientSecretExpiresAt":0}},
                            "old":{"tokens":{"expiresAt":1700000000}}}}"#;
        let t = expiry_of(v, now).unwrap();
        assert_eq!(t.timestamp(), 1_800_000_600, "earliest future one wins");
        assert_eq!(expiry_label(t, now), "expires in 10m");
        let gone = br#"{"a":{"expires_at":1799996400}}"#;
        let t = expiry_of(gone, now).unwrap();
        assert_eq!(expiry_label(t, now), "expired 1h00m ago");
        assert_eq!(expiry_of(b"glpat-abc", now), None);
        assert_eq!(expiry_of(br#"{"key":"sk-1"}"#, now), None);
    }
}
