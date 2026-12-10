//! What the app does on this computer's own desktop. Every change to fleet goes to the fleet
//! server's write routes (`fleet_core::server::ops`) from the window, through
//! `connect::request`, like any other client. What stays here acts on the desktop session the
//! window runs in: a cloud plan's local URL, an agent's last screen line, opening an editor,
//! and the old shared view settings the window seeds itself from once.

use fleet_core::address::Address;
use fleet_core::cmd::{remote_task, task};
use fleet_core::config::Config;
use fleet_core::Engine;
use std::collections::HashMap;

type Res<T> = Result<T, String>;

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

fn config() -> Res<Config> {
    Config::load().map_err(err)
}

fn engine() -> Res<Engine> {
    Ok(Engine::new(config()?).merged_lookups(false))
}

fn addr(a: &str) -> Res<Address> {
    Address::parse(a).map_err(err)
}

/// A cloud plan link (`remote:<port>`) as a URL the window can load.
#[tauri::command]
pub async fn plan_url(task: String, url: String) -> Res<String> {
    let Some(port) = url
        .strip_prefix("remote:")
        .and_then(|p| p.parse::<u16>().ok())
    else {
        return Ok(url);
    };
    let cfg = config()?;
    let t = remote_task::find(&task)
        .map_err(err)?
        .ok_or_else(|| format!("no fleet task `{task}` for this cloud plan"))?;
    let r = remote_task::reach(&cfg, t).map_err(err)?;
    remote_task::plan_url(&r, port).await.map_err(err)
}

/// The 0.4 shared `views.json`, read once to seed the window's own settings (spec: views,
/// "Client-owned view settings"). Never written.
#[tauri::command]
pub fn views_seed() -> Res<fleet_core::views::Views> {
    match fleet_core::views::load() {
        (v, None) => Ok(v),
        (_, Some(e)) => Err(e),
    }
}

/// The last line on each agent's screen, for the Overview. Addresses that fail are left out
/// (a stopped agent, a machine that went away).
#[tauri::command]
pub async fn screen_lines(addresses: Vec<String>) -> Res<HashMap<String, String>> {
    let e = engine()?;
    let mut out = HashMap::new();
    for a in addresses {
        if let Ok(ad) = Address::parse(&a) {
            if let Ok(l) = task::screen_line(&e, &ad).await {
                out.insert(a, l);
            }
        }
    }
    Ok(out)
}

/// Open a workspace in the editor: the folder on this Mac (VS Code when installed, else
/// Finder); a sandbox workspace through VS Code's remote SSH link to its machine.
#[tauri::command]
pub async fn open_editor(address: String) -> Res<String> {
    let (path, local, machine) = task::workspace_path(&engine()?, &addr(&address)?)
        .await
        .map_err(err)?;
    let p = path.to_string_lossy().into_owned();
    if local {
        let has_code = std::process::Command::new("sh")
            .args(["-c", "command -v code"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        let st = if has_code {
            std::process::Command::new("code").arg(&p).status()
        } else {
            std::process::Command::new("open").arg(&p).status()
        };
        st.map_err(|e| e.to_string())?;
        return Ok(format!("opened {p}"));
    }
    let url = format!("vscode://vscode-remote/ssh-remote+{machine}{p}");
    std::process::Command::new("open")
        .arg(&url)
        .status()
        .map_err(|e| e.to_string())?;
    Ok(format!("opened {address} on {machine}"))
}
