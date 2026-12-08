//! Credentials: defined once, in fleet's own terms, and delivered to any machine of any
//! provider the same way (spec: credentials).
//!
//! `interfaces/` is what the rest of fleet depends on: [`CredentialSource`] (one value) and
//! [`CredentialStore`] (a set of named credentials). `adapters/` holds the `cmd`, `file` and
//! `env` sources and the `local` store built from the config. `delivery` puts values onto a
//! machine through the machine interface only (`exec` + `write_file`), so a new provider gets
//! credentials without any code of its own.

pub mod adapters;
pub mod delivery;
pub mod interfaces;

pub use adapters::LocalStore;
pub use delivery::{deliver, push, read_all, remove_all, Pushed, Values};
pub use interfaces::*;

use crate::config::{Config, MachineConfig};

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
pub fn strip_refresh(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(m) => {
            m.retain(|k, _| {
                let k = k.to_ascii_lowercase().replace(['_', '-'], "");
                k != "refresh" && k != "refreshtoken"
            });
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
    }

    #[test]
    fn non_json_is_unchanged() {
        let v = strip_refresh_bytes(Secret::new("glpat-abc"));
        assert_eq!(v.expose(), b"glpat-abc");
    }
}
