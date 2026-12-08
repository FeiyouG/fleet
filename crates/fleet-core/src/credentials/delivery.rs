//! Delivery: put credential values onto one machine through the machine interface only.
//!
//! Layout on the machine (memory only: survives a pause, gone when the machine stops):
//!
//! ```text
//! /dev/shm/fleet/creds/          0700
//!   <name>                       0600  one value per credential
//!   env.sh                       0600  `export VAR="$(cat …/<name>)"` per env target (no values)
//!   .links                             home-relative paths fleet symlinked last time
//!   .digest                            what is installed (names, targets, values)
//! ~/<path>  -> /dev/shm/fleet/creds/<name>     per path target
//! ~/.profile, ~/.bashrc (and ~/.bash_profile if present): one line sourcing env.sh
//! ```
//!
//! Values travel only through `write_file`, never in an `exec` argv. An unchanged digest
//! means one `exec` and nothing written.

use super::interfaces::{Credential, CredentialStore, Secret};
use crate::machines::MachineAdapter;
use anyhow::{bail, Context, Result};
use std::hash::{Hash, Hasher};

/// Where values live on a machine.
pub const DIR: &str = "/dev/shm/fleet/creds";
/// The marker on the line fleet adds to shell startup files.
const MARK: &str = "# fleet credentials";

/// What a push did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pushed {
    /// The machine already held exactly these credentials.
    Unchanged,
    /// These credentials were written.
    Written(Vec<String>),
    /// The profile lists no credentials.
    Nothing,
}

impl Pushed {
    /// `pushed gitlab, opencode` | `unchanged` | `none configured`.
    pub fn label(&self) -> String {
        match self {
            Pushed::Unchanged => "unchanged".into(),
            Pushed::Written(n) => format!("pushed {}", n.join(", ")),
            Pushed::Nothing => "none configured".into(),
        }
    }
}

/// Credentials read and ready to deliver.
pub type Values = Vec<(Credential, Secret)>;

/// Read every credential in `names` from `store`; all must resolve.
pub async fn read_all(store: &dyn CredentialStore, names: &[String]) -> Result<Values> {
    let defs = store.list();
    let mut items = vec![];
    for n in names {
        let c = defs
            .iter()
            .find(|c| &c.name == n)
            .with_context(|| format!("credentials.{n} is not defined"))?
            .clone();
        let v = store.read(n).await?;
        items.push((c, v));
    }
    Ok(items)
}

/// [`read_all`] then [`deliver`].
pub async fn push(
    adapter: &dyn MachineAdapter,
    id: &str,
    store: &dyn CredentialStore,
    names: &[String],
) -> Result<Pushed> {
    let items = read_all(store, names).await?;
    deliver(adapter, id, &items).await
}

/// Install `items` on machine `id`. Credentials installed earlier but no longer listed are
/// removed.
pub async fn deliver(adapter: &dyn MachineAdapter, id: &str, items: &Values) -> Result<Pushed> {
    if items.is_empty() {
        return Ok(Pushed::Nothing);
    }
    let want = digest(items);
    let check = format!(
        "umask 077; mkdir -p {DIR} && chmod 700 {DIR} && cat {DIR}/.digest 2>/dev/null || true"
    );
    let have = adapter
        .exec(id, &["sh".into(), "-c".into(), check], None)
        .await?
        .ok("preparing the credentials directory")?;
    if have.trim() == want {
        return Ok(Pushed::Unchanged);
    }
    for (c, v) in items {
        adapter
            .write_file(id, &format!("{DIR}/{}.new", c.name), v.expose().to_vec())
            .await
            .with_context(|| format!("writing credentials.{}", c.name))?;
    }
    let creds: Vec<Credential> = items.iter().map(|(c, _)| c.clone()).collect();
    adapter
        .write_file(
            id,
            &format!("{DIR}/env.sh.new"),
            env_sh(&creds).into_bytes(),
        )
        .await
        .context("writing env.sh")?;
    let out = adapter
        .exec(
            id,
            &["bash".into(), "-c".into(), install_script(&creds, &want)],
            None,
        )
        .await?;
    if !out.success() {
        bail!(
            "installing credentials failed ({}): {}",
            out.code,
            out.stderr.trim()
        );
    }
    Ok(Pushed::Written(creds.into_iter().map(|c| c.name).collect()))
}

/// Take every credential fleet delivered off machine `id`: the values, the symlinks to them
/// (a file kept as `*.fleet-bak` comes back). The startup line stays; it does nothing
/// without `env.sh`. Used before a machine is saved as a snapshot.
pub async fn remove_all(adapter: &dyn MachineAdapter, id: &str) -> Result<()> {
    adapter
        .exec(id, &["bash".into(), "-c".into(), remove_script()], None)
        .await?
        .ok("removing credentials")
        .map(|_| ())
}

fn remove_script() -> String {
    format!(
        r#"D={DIR}
if [ -f "$D/.links" ]; then
  while IFS= read -r p; do
    [ -n "$p" ] || continue
    t="$HOME/$p"
    if [ -L "$t" ]; then case "$(readlink "$t")" in "$D"/*) rm -f -- "$t" ;; esac; fi
    [ -e "$t" ] || [ ! -e "$t.fleet-bak" ] || mv -- "$t.fleet-bak" "$t"
  done < "$D/.links"
fi
rm -rf -- "$D"
"#
    )
}

/// A stable digest of names, targets and values (a change in any re-installs).
pub fn digest(items: &[(Credential, Secret)]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // A format version, so a change to the layout re-installs everywhere.
    1u8.hash(&mut h);
    for (c, v) in items {
        c.name.hash(&mut h);
        c.targets.env.hash(&mut h);
        c.targets.path.hash(&mut h);
        v.expose().hash(&mut h);
    }
    format!("{:016x}", h.finish())
}

/// The shell file every login shell sources. It names files, never values.
pub fn env_sh(creds: &[Credential]) -> String {
    let mut s =
        String::from("# written by fleet (fleet creds push); values live next to this file\n");
    for c in creds {
        if let Some(var) = &c.targets.env {
            s.push_str(&format!(
                "if [ -r {DIR}/{n} ]; then export {var}=\"$(cat {DIR}/{n})\"; fi\n",
                n = c.name
            ));
        }
    }
    s
}

/// Move the new files into place, refresh symlinks, add the startup line, record the digest.
fn install_script(creds: &[Credential], digest: &str) -> String {
    let q = |s: &str| shell_words::quote(s).into_owned();
    let names: Vec<String> = creds.iter().map(|c| q(&c.name)).collect();
    let links: Vec<(String, String)> = creds
        .iter()
        .filter_map(|c| c.targets.path.as_ref().map(|p| (p.clone(), c.name.clone())))
        .collect();
    let mut s = format!(
        r#"set -e
umask 077
D={DIR}
cd "$D"
keep=" env.sh .digest .links {names} "
"#,
        names = creds
            .iter()
            .map(|c| c.name.clone())
            .collect::<Vec<_>>()
            .join(" ")
    );
    for n in &names {
        s.push_str(&format!("chmod 600 {n}.new && mv -f {n}.new {n}\n"));
    }
    s.push_str("chmod 600 env.sh.new && mv -f env.sh.new env.sh\n");
    // Credentials dropped from the profile: their values and their old symlinks go.
    s.push_str(
        r#"for f in * .[!.]*; do [ -e "$f" ] || continue; case "$keep" in *" $f "*) ;; *) rm -f -- "$f" ;; esac; done
if [ -f .links ]; then while IFS= read -r p; do [ -n "$p" ] && [ -L "$HOME/$p" ] && case "$(readlink "$HOME/$p")" in "$D"/*) rm -f -- "$HOME/$p" ;; esac; done < .links; fi
: > .links
"#,
    );
    for (path, name) in &links {
        let p = q(path);
        s.push_str(&format!(
            r#"t="$HOME"/{p}
mkdir -p "$(dirname "$t")"
if [ -e "$t" ] && [ ! -L "$t" ]; then rm -f -- "$t.fleet-bak"; mv -- "$t" "$t.fleet-bak"; fi
ln -sfn "$D"/{n} "$t"
printf '%s\n' {p} >> .links
"#,
            n = q(name)
        ));
    }
    let line = format!("[ -r {DIR}/env.sh ] && . {DIR}/env.sh {MARK}");
    s.push_str(&format!(
        r#"for f in "$HOME/.profile" "$HOME/.bashrc" "$HOME/.bash_profile"; do
  [ "$f" = "$HOME/.bash_profile" ] && [ ! -e "$f" ] && continue
  grep -qF {mark} "$f" 2>/dev/null || printf '%s\n' {line} >> "$f"
done
printf %s {digest} > .digest
"#,
        mark = q(MARK),
        line = q(&line),
        digest = q(digest),
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::interfaces::Targets;

    fn cred(name: &str, env: Option<&str>, path: Option<&str>) -> Credential {
        Credential {
            name: name.into(),
            source_kind: "cmd".into(),
            source: "x".into(),
            targets: Targets {
                env: env.map(String::from),
                path: path.map(String::from),
            },
            strip_refresh: false,
        }
    }

    #[test]
    fn env_sh_names_files_not_values() {
        let s = env_sh(&[
            cred("gitlab", Some("GITLAB_TOKEN"), None),
            cred("opencode", None, Some(".local/share/opencode/auth.json")),
        ]);
        assert!(s.contains(
            r#"if [ -r /dev/shm/fleet/creds/gitlab ]; then export GITLAB_TOKEN="$(cat /dev/shm/fleet/creds/gitlab)"; fi"#
        ));
        assert!(!s.contains("opencode"));
    }

    #[test]
    fn digest_changes_with_value_and_target() {
        let a = [(cred("g", Some("T"), None), Secret::new("1"))];
        let b = [(cred("g", Some("T"), None), Secret::new("2"))];
        let c = [(cred("g", Some("U"), None), Secret::new("1"))];
        assert_eq!(digest(&a), digest(&a));
        assert_ne!(digest(&a), digest(&b));
        assert_ne!(digest(&a), digest(&c));
    }

    /// The script really installs: run it against a fake home and a scratch dir.
    #[test]
    fn install_script_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let d = tmp.path().join("creds");
        std::fs::create_dir_all(home.join(".local/share/opencode")).unwrap();
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(home.join(".local/share/opencode/auth.json"), "old").unwrap();
        std::fs::write(home.join(".profile"), "# mine\n").unwrap();
        std::fs::write(d.join("gitlab.new"), "glpat-1").unwrap();
        std::fs::write(d.join("opencode.new"), "{}").unwrap();
        std::fs::write(d.join("stale"), "x").unwrap();
        let creds = [
            cred("gitlab", Some("GITLAB_TOKEN"), None),
            cred("opencode", None, Some(".local/share/opencode/auth.json")),
        ];
        std::fs::write(
            d.join("env.sh.new"),
            env_sh(&creds).replace(DIR, &d.to_string_lossy()),
        )
        .unwrap();
        let script = install_script(&creds, "abc").replace(DIR, &d.to_string_lossy());
        let run = || {
            let o = std::process::Command::new("bash")
                .args(["-c", &script])
                .env("HOME", &home)
                .output()
                .unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        };
        run();
        assert_eq!(
            std::fs::read_to_string(d.join("gitlab")).unwrap(),
            "glpat-1"
        );
        assert!(!d.join("stale").exists());
        assert_eq!(std::fs::read_to_string(d.join(".digest")).unwrap(), "abc");
        let link = home.join(".local/share/opencode/auth.json");
        assert_eq!(std::fs::read_link(&link).unwrap(), d.join("opencode"));
        assert_eq!(
            std::fs::read_to_string(home.join(".local/share/opencode/auth.json.fleet-bak"))
                .unwrap(),
            "old"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(d.join("gitlab"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // The startup line is added once, even on a second run.
        std::fs::write(d.join("gitlab.new"), "glpat-2").unwrap();
        std::fs::write(d.join("opencode.new"), "{}").unwrap();
        std::fs::write(
            d.join("env.sh.new"),
            env_sh(&creds).replace(DIR, &d.to_string_lossy()),
        )
        .unwrap();
        run();
        let profile = std::fs::read_to_string(home.join(".profile")).unwrap();
        assert_eq!(profile.matches(MARK).count(), 1, "{profile}");
        assert_eq!(
            std::fs::read_to_string(d.join("gitlab")).unwrap(),
            "glpat-2"
        );
        // Sourcing env.sh exports the value.
        let env = std::fs::read_to_string(d.join("env.sh")).unwrap();
        let o = std::process::Command::new("bash")
            .args(["-c", &format!("{env}\nprintf %s \"$GITLAB_TOKEN\"")])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), "glpat-2");

        // Dropping `opencode` removes its value and its symlink.
        let only = [cred("gitlab", Some("GITLAB_TOKEN"), None)];
        std::fs::write(d.join("gitlab.new"), "glpat-2").unwrap();
        std::fs::write(
            d.join("env.sh.new"),
            env_sh(&only).replace(DIR, &d.to_string_lossy()),
        )
        .unwrap();
        let script = install_script(&only, "def").replace(DIR, &d.to_string_lossy());
        let o = std::process::Command::new("bash")
            .args(["-c", &script])
            .env("HOME", &home)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert!(!d.join("opencode").exists());
        assert!(std::fs::symlink_metadata(&link).is_err());

        // Removing everything (before a snapshot): values gone, the old file back.
        std::fs::write(d.join("gitlab.new"), "glpat-3").unwrap();
        std::fs::write(d.join("opencode.new"), "{}").unwrap();
        std::fs::write(
            d.join("env.sh.new"),
            env_sh(&creds).replace(DIR, &d.to_string_lossy()),
        )
        .unwrap();
        let script = install_script(&creds, "ghi").replace(DIR, &d.to_string_lossy());
        let o = std::process::Command::new("bash")
            .args(["-c", &script])
            .env("HOME", &home)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert!(std::fs::read_link(&link).is_ok());
        let o = std::process::Command::new("bash")
            .args(["-c", &remove_script().replace(DIR, &d.to_string_lossy())])
            .env("HOME", &home)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert!(!d.exists());
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "old");
    }
}
