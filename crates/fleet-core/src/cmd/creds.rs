//! `fleet creds ls | push`: check credentials and push them to machines by hand (spec:
//! credentials). Values are never printed.

use crate::config::Config;
use crate::credentials::{self, Credential, Pushed};
use crate::machines::{adapter_for, MachineState};
use anyhow::{bail, Context, Result};
use serde::Serialize;

/// One credential as `fleet creds ls` shows it.
#[derive(Debug, Clone, Serialize)]
pub struct Listed {
    #[serde(flatten)]
    pub credential: Credential,
    /// Machine profiles that list it.
    pub used_by: Vec<String>,
    /// `None` = it resolves now; else why not.
    pub error: Option<String>,
}

/// Every credential, with the profiles using it and whether it resolves now (each source is
/// read once; the value is dropped).
pub async fn list(cfg: &Config) -> Vec<Listed> {
    let store = credentials::store(cfg);
    let mut out = vec![];
    for c in store.list() {
        // `instabox` (pushed to its machines), `instabox (api_key)` (fleet's provider key), or
        // both.
        let used_by = cfg
            .machine_profiles()
            .into_iter()
            .filter_map(|p| {
                let pushed = p.credentials.contains(&c.name);
                let key = p
                    .api_key
                    .as_ref()
                    .map(|(n, _)| n == &c.name)
                    .unwrap_or(false);
                match (pushed, key) {
                    (false, false) => None,
                    (true, false) => Some(p.name),
                    (false, true) => Some(format!("{} (api_key)", p.name)),
                    (true, true) => Some(format!("{} (+api_key)", p.name)),
                }
            })
            .collect();
        let error = store.read(&c.name).await.err().map(|e| {
            // Drop the `credentials.<name>: ` prefix; the row already names it.
            let s = format!("{e:#}");
            s.strip_prefix(&format!("credentials.{}: ", c.name))
                .map(String::from)
                .unwrap_or(s)
        });
        out.push(Listed {
            credential: c,
            used_by,
            error,
        });
    }
    out
}

/// One machine's push result.
#[derive(Debug, Clone)]
pub struct MachinePush {
    pub machine: String,
    pub result: std::result::Result<Pushed, String>,
}

/// Push to machine `target` (id or name), or to every running machine whose profile lists
/// credentials.
pub async fn push(cfg: &Config, target: Option<&str>) -> Result<Vec<MachinePush>> {
    if let Some(t) = target {
        let (profile, adapter, row) = super::machine::find(cfg, t).await?;
        // The machine's own profile (it may differ from the endpoint profile that listed it).
        let profile = row
            .profile()
            .and_then(|p| cfg.machine(p))
            .unwrap_or(profile);
        if profile.provider == "local" {
            bail!(
                "`{}` is this computer; it already has its credentials",
                row.name
            );
        }
        if profile.credentials.is_empty() {
            bail!(
                "machines.{} lists no credentials (add credentials = {{ \"…\" }})",
                profile.name
            );
        }
        let r = credentials::push_for_profile(cfg, &profile, adapter.as_ref(), &row.id)
            .await
            .map_err(|e| format!("{e:#}"));
        return Ok(vec![MachinePush {
            machine: row.name,
            result: r,
        }]);
    }
    let (rows, warnings) = super::machine::list(cfg).await;
    let mut out: Vec<MachinePush> = warnings
        .into_iter()
        .map(|w| MachinePush {
            machine: "?".into(),
            result: Err(w),
        })
        .collect();
    for v in rows {
        if v.row.state != MachineState::Running {
            continue;
        }
        let Some(profile) = v.row.profile().and_then(|p| cfg.machine(p)) else {
            continue;
        };
        if profile.provider == "local" || profile.credentials.is_empty() {
            continue;
        }
        let adapter = adapter_for(&profile).context("machine adapter")?;
        let r = credentials::push_for_profile(cfg, &profile, adapter.as_ref(), &v.row.id)
            .await
            .map_err(|e| format!("{e:#}"));
        out.push(MachinePush {
            machine: v.row.name.clone(),
            result: r,
        });
    }
    Ok(out)
}
