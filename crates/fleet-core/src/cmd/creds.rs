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
    /// When the value read now stops working (an OAuth login's expiry), when known.
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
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
        let (error, expires_at) = match store.read(&c.name).await {
            Ok(lease) => (None, lease.expires_at),
            Err(e) => {
                // Drop the `credentials.<name>: ` prefix; the row already names it.
                let s = format!("{e:#}");
                let s = s
                    .strip_prefix(&format!("credentials.{}: ", c.name))
                    .map(String::from)
                    .unwrap_or(s);
                (Some(s), None)
            }
        };
        out.push(Listed {
            credential: c,
            used_by,
            error,
            expires_at,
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

/// What the server's refresh loop pushed last, per machine id: the digest of the values.
pub type LastPushed = std::collections::HashMap<String, String>;

/// One pass of the server's refresh loop: read the credentials of every running cloud
/// machine whose profile lists some, check each machine (one command; nothing is written
/// when it holds these values intact) and deliver where it differs, including when another
/// fleet process overwrote them. Only writes, errors and a machine's first check are
/// returned. Paused machines are never woken: their next attach or start pushes. Sources are
/// read once per profile per pass.
pub async fn refresh(cfg: &Config, last: &mut LastPushed) -> Vec<MachinePush> {
    if !cfg
        .machine_profiles()
        .iter()
        .any(|p| p.provider != "local" && !p.credentials.is_empty())
    {
        return vec![];
    }
    let (rows, _warnings) = super::machine::list(cfg).await;
    refresh_rows(cfg, rows, last).await
}

/// [`refresh`] on a machine list already fetched.
pub async fn refresh_rows(
    cfg: &Config,
    rows: Vec<crate::model::MachineView>,
    last: &mut LastPushed,
) -> Vec<MachinePush> {
    let running: std::collections::HashSet<String> = rows
        .iter()
        .filter(|v| v.row.state == MachineState::Running)
        .map(|v| v.row.id.clone())
        .collect();
    // Machines gone or no longer running are forgotten: a wake re-checks them.
    last.retain(|id, _| running.contains(id));
    let mut read: std::collections::HashMap<String, Result<credentials::Values, String>> =
        Default::default();
    let mut out = vec![];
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
        if !read.contains_key(&profile.name) {
            let r = credentials::read_for_profile(cfg, &profile)
                .await
                .map_err(|e| format!("{e:#}"));
            read.insert(profile.name.clone(), r);
        }
        let items = match &read[&profile.name] {
            Ok(items) => items,
            Err(e) => {
                out.push(MachinePush {
                    machine: v.row.name.clone(),
                    result: Err(e.clone()),
                });
                continue;
            }
        };
        // Always ask the machine (one check, nothing written when it matches): another
        // fleet process, e.g. an older build of the app or TUI, may have overwritten what
        // this loop pushed, and the next pass must repair that.
        let want = credentials::delivery::digest(items);
        let seen = last.get(&v.row.id) == Some(&want);
        let result = match adapter_for(&profile) {
            Ok(a) => credentials::deliver(a.as_ref(), &v.row.id, items)
                .await
                .map_err(|e| format!("{e:#}")),
            Err(e) => Err(format!("{e:#}")),
        };
        if result.is_ok() {
            last.insert(v.row.id.clone(), want);
        }
        // Reported: a write, an error, or the first look at a machine; not a quiet check.
        if seen && result == Ok(credentials::Pushed::Unchanged) {
            continue;
        }
        out.push(MachinePush {
            machine: v.row.name.clone(),
            result,
        });
    }
    out
}
