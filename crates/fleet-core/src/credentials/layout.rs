//! What fleet installs on a machine, as shell text. Pure: no I/O, so the same scripts serve a
//! push over the machine interface today and an agent installing on the machine later.
//!
//! ```text
//! /dev/shm/fleet/creds/          0700  memory only: kept across a pause, gone on a stop
//!   <name>                       0600  one value per credential
//!   env.sh                       0600  `export VAR="$(cat …/<name>)"` per env target (no values)
//!   .links                             home-relative paths fleet symlinked
//!   .git-hosts                         hosts fleet added a git credential helper for
//!   .state                             what the files, links and helpers looked like after install
//!   .digest                            what was installed (names, targets, values)
//!   <name>.new-<tag>, env.sh.new-<tag>       a push's uploads before its install moves them
//!                                            (each push has its own tag, so two at once never
//!                                            take each other's files)
//! ~/<path>  -> /dev/shm/fleet/creds/<name>     per path target
//! ~/.gitconfig: credential.https://<host>.helper reading /dev/shm/fleet/creds/<name>
//! ~/.profile, ~/.bashrc (and ~/.bash_profile if present): one line sourcing env.sh
//! ```
//!
//! The check reports the digest only while `.state` still matches what is on the machine, so
//! a login file a tool rewrote, a symlink replaced by a regular file, or a removed helper is
//! repaired by the next push instead of being reported `unchanged`.

use super::interfaces::{Credential, Secret};
use std::hash::{Hash, Hasher};

/// Where values live on a machine.
pub const DIR: &str = "/dev/shm/fleet/creds";
/// The marker on the line fleet adds to shell startup files.
pub const MARK: &str = "# fleet credentials";
/// The marker inside every git credential helper fleet installs.
pub const GIT_MARK: &str = "fleet-credential";
/// File names fleet uses for itself in [`DIR`]; a credential may not take them (dot files are
/// refused by the name rule already).
pub const RESERVED: &[&str] = &["env.sh"];
/// The marker in a pending upload's name (`gitlab.new-k3x9q2ab`).
pub const PENDING: &str = ".new-";

/// A fresh tag for one push's pending uploads: `new-` and 8 random letters or digits.
pub fn pending_tag() -> String {
    use rand::distributions::Alphanumeric;
    use rand::Rng;
    let r: String = rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(8)
        .map(|c| char::from(c).to_ascii_lowercase())
        .collect();
    format!("new-{r}")
}

/// Bumped when the layout changes, so every machine re-installs once.
const FORMAT: u8 = 2;

/// The user name git sends with a token: what the forge expects for tokens, unless set.
pub fn git_user(c: &Credential, host: &str) -> String {
    if let Some(u) = &c.targets.git_user {
        return u.clone();
    }
    if host.contains("github") {
        "x-access-token".into()
    } else if host.contains("bitbucket") {
        "x-token-auth".into()
    } else {
        "oauth2".into()
    }
}

/// A stable digest of names, targets and values (a change in any re-installs).
pub fn digest(items: &[(Credential, Secret)]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    FORMAT.hash(&mut h);
    for (c, v) in items {
        c.name.hash(&mut h);
        c.targets.hash_into(&mut h);
        v.expose().hash(&mut h);
    }
    format!("{:016x}", h.finish())
}

impl super::interfaces::Targets {
    fn hash_into(&self, h: &mut impl Hasher) {
        self.env.hash(h);
        self.path.hash(h);
        self.git.hash(h);
        self.git_user.hash(h);
    }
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

/// The git credential helper for credential `name`: answers `get` with the token read from
/// its file on every call, so a pushed new token is used by the next git command.
pub fn git_helper(name: &str, user: &str) -> String {
    format!(
        "!f() {{ : {GIT_MARK}; test \"$1\" = get || exit 0; echo username={user}; printf password=; cat {DIR}/{name}; echo; }}; f"
    )
}

/// A shell function printing what the installed files, links and helpers look like now.
/// Portable (`cksum`, `readlink`): it runs on the machine and in tests on macOS.
const STATE_FN: &str = r#"fleet_state() {
  for f in *; do case "$f" in *.new-*) continue ;; esac; [ -f "$f" ] && [ ! -L "$f" ] && printf '%s %s\n' "$f" "$(cksum < "$f")"; done
  if [ -f .links ]; then while IFS= read -r p; do [ -n "$p" ] && printf '%s -> %s\n' "$p" "$(readlink "$HOME/$p" 2>/dev/null)"; done < .links; fi
  if [ -f .git-hosts ]; then while IFS= read -r h; do [ -n "$h" ] && printf 'git %s %s\n' "$h" "$(git config --global --get-all "credential.https://$h.helper" 2>/dev/null | grep -c fleet-credential)"; done < .git-hosts; fi
  return 0
}
"#;

/// One `exec`: make the directory, and print the installed digest only while the machine
/// still looks the way the last install left it (else nothing, which forces a re-install).
pub fn check_script() -> String {
    format!(
        "umask 077\nmkdir -p {DIR} && chmod 700 {DIR} && cd {DIR} || exit 1\n{STATE_FN}\
         if [ -f .digest ] && [ \"$(fleet_state)\" = \"$(cat .state 2>/dev/null)\" ]; then cat .digest; fi\nexit 0\n"
    )
}

/// Move this push's uploads (tagged `tag`, see [`pending_tag`]) into place, refresh symlinks
/// and git helpers, add the startup line, record the state and the digest. Another push's
/// pending uploads are left alone; ones older than 10 minutes (a push that died halfway) go.
pub fn install_script(creds: &[Credential], digest: &str, tag: &str) -> String {
    let q = |s: &str| shell_words::quote(s).into_owned();
    let mut s = format!(
        "set -e\numask 077\nD={DIR}\ncd \"$D\"\nkeep=\" env.sh {names} \"\n{STATE_FN}",
        names = creds
            .iter()
            .map(|c| c.name.clone())
            .collect::<Vec<_>>()
            .join(" ")
    );
    for c in creds {
        let n = q(&c.name);
        let p = q(&format!("{}.{tag}", c.name));
        s.push_str(&format!("chmod 600 {p} && mv -f {p} {n}\n"));
    }
    let e = q(&format!("env.sh.{tag}"));
    s.push_str(&format!("chmod 600 {e} && mv -f {e} env.sh\n"));
    // Credentials dropped from the profile: their values, old symlinks and helpers go.
    s.push_str(
        r#"find . -maxdepth 1 -name '*.new-*' -mmin +10 -exec rm -f {} + 2>/dev/null || true
for f in *; do [ -e "$f" ] || continue; case "$f" in *.new-*) continue ;; esac; case "$keep" in *" $f "*) ;; *) rm -f -- "$f" ;; esac; done
if [ -f .links ]; then while IFS= read -r p; do [ -n "$p" ] && [ -L "$HOME/$p" ] && case "$(readlink "$HOME/$p")" in "$D"/*) rm -f -- "$HOME/$p" ;; esac; done < .links; fi
: > .links
has_git=0; command -v git >/dev/null 2>&1 && has_git=1
if [ -f .git-hosts ] && [ $has_git = 1 ]; then while IFS= read -r h; do [ -n "$h" ] && git config --global --unset-all "credential.https://$h.helper" fleet-credential || true; done < .git-hosts; fi
: > .git-hosts
"#,
    );
    for c in creds {
        if let Some(path) = &c.targets.path {
            let p = q(path);
            // An existing file is kept once as `.fleet-bak`; a later regular file there (a
            // tool replaced the link) is a stale copy and is removed.
            s.push_str(&format!(
                r#"t="$HOME"/{p}
mkdir -p "$(dirname "$t")"
if [ -e "$t" ] && [ ! -L "$t" ]; then if [ -e "$t.fleet-bak" ]; then rm -f -- "$t"; else mv -- "$t" "$t.fleet-bak"; fi; fi
ln -sfn "$D"/{n} "$t"
printf '%s\n' {p} >> .links
"#,
                n = q(&c.name)
            ));
        }
        for host in &c.targets.git {
            s.push_str(&format!(
                "if [ $has_git = 1 ]; then git config --global --add {key} {helper}; printf '%s\\n' {h} >> .git-hosts; fi\n",
                key = q(&format!("credential.https://{host}.helper")),
                helper = q(&git_helper(&c.name, &git_user(c, host))),
                h = q(host),
            ));
        }
    }
    let line = format!("[ -r {DIR}/env.sh ] && . {DIR}/env.sh {MARK}");
    s.push_str(&format!(
        r#"for f in "$HOME/.profile" "$HOME/.bashrc" "$HOME/.bash_profile"; do
  [ "$f" = "$HOME/.bash_profile" ] && [ ! -e "$f" ] && continue
  grep -qF {mark} "$f" 2>/dev/null || printf '%s\n' {line} >> "$f"
done
fleet_state > .state
printf %s {digest} > .digest
"#,
        mark = q(MARK),
        line = q(&line),
        digest = q(digest),
    ));
    s
}

/// Take everything an install put on the machine off again: the values, the links to them (a
/// file kept as `*.fleet-bak` comes back) and the git helpers. The startup line stays; it
/// does nothing without `env.sh`. Run before a machine is saved as a snapshot.
pub fn remove_script() -> String {
    format!(
        r#"D={DIR}
[ -d "$D" ] || exit 0
cd "$D"
if [ -f .links ]; then
  while IFS= read -r p; do
    [ -n "$p" ] || continue
    t="$HOME/$p"
    if [ -L "$t" ]; then case "$(readlink "$t")" in "$D"/*) rm -f -- "$t" ;; esac; fi
    [ -e "$t" ] || [ ! -e "$t.fleet-bak" ] || mv -- "$t.fleet-bak" "$t"
  done < .links
fi
if [ -f .git-hosts ] && command -v git >/dev/null 2>&1; then
  while IFS= read -r h; do [ -n "$h" ] && git config --global --unset-all "credential.https://$h.helper" {GIT_MARK} || true; done < .git-hosts
fi
cd /
rm -rf -- "$D"
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::interfaces::Targets;
    use std::path::Path;
    use std::process::Command;

    fn cred(name: &str, env: Option<&str>, path: Option<&str>, git: &[&str]) -> Credential {
        Credential {
            name: name.into(),
            source_kind: "cmd".into(),
            source: "x".into(),
            targets: Targets {
                env: env.map(String::from),
                path: path.map(String::from),
                git: git.iter().map(|s| s.to_string()).collect(),
                git_user: None,
            },
            strip_refresh: false,
        }
    }

    #[test]
    fn env_sh_names_files_not_values() {
        let s = env_sh(&[
            cred("gitlab", Some("GITLAB_TOKEN"), None, &[]),
            cred(
                "opencode",
                None,
                Some(".local/share/opencode/auth.json"),
                &[],
            ),
        ]);
        assert!(s.contains(
            r#"if [ -r /dev/shm/fleet/creds/gitlab ]; then export GITLAB_TOKEN="$(cat /dev/shm/fleet/creds/gitlab)"; fi"#
        ));
        assert!(!s.contains("opencode"));
    }

    #[test]
    fn digest_changes_with_value_and_target() {
        let a = [(cred("g", Some("T"), None, &[]), Secret::new("1"))];
        let b = [(cred("g", Some("T"), None, &[]), Secret::new("2"))];
        let c = [(cred("g", Some("U"), None, &[]), Secret::new("1"))];
        let d = [(cred("g", Some("T"), None, &["h.com"]), Secret::new("1"))];
        assert_eq!(digest(&a), digest(&a));
        assert_ne!(digest(&a), digest(&b));
        assert_ne!(digest(&a), digest(&c));
        assert_ne!(digest(&a), digest(&d));
    }

    #[test]
    fn git_users() {
        let c = cred("g", None, None, &["x"]);
        assert_eq!(git_user(&c, "github.com"), "x-access-token");
        assert_eq!(git_user(&c, "gitlab.example.com"), "oauth2");
        assert_eq!(git_user(&c, "bitbucket.org"), "x-token-auth");
    }

    /// A scratch machine: a home, a creds dir and a private git config.
    struct Scratch {
        _tmp: tempfile::TempDir,
        home: std::path::PathBuf,
        d: std::path::PathBuf,
    }

    impl Scratch {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let home = tmp.path().join("home");
            let d = tmp.path().join("creds");
            std::fs::create_dir_all(&home).unwrap();
            Self { _tmp: tmp, home, d }
        }
        fn sh(&self, script: &str) -> std::process::Output {
            let script = script.replace(DIR, &self.d.to_string_lossy());
            Command::new("bash")
                .args(["-c", &script])
                .env("HOME", &self.home)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_CONFIG_GLOBAL", self.home.join(".gitconfig"))
                .output()
                .unwrap()
        }
        fn check(&self) -> String {
            let o = self.sh(&check_script());
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        }
        /// What `delivery::deliver` uploads: `<name>.<tag>` and `env.sh.<tag>`.
        fn upload(&self, items: &[(Credential, &str)]) -> String {
            std::fs::create_dir_all(&self.d).unwrap();
            let tag = pending_tag();
            for (c, v) in items {
                std::fs::write(self.d.join(format!("{}.{tag}", c.name)), v).unwrap();
            }
            let creds: Vec<Credential> = items.iter().map(|(c, _)| c.clone()).collect();
            std::fs::write(
                self.d.join(format!("env.sh.{tag}")),
                env_sh(&creds).replace(DIR, &self.d.to_string_lossy()),
            )
            .unwrap();
            tag
        }
        fn install_tagged(&self, items: &[(Credential, &str)], digest: &str, tag: &str) {
            let creds: Vec<Credential> = items.iter().map(|(c, _)| c.clone()).collect();
            let o = self.sh(&install_script(&creds, digest, tag));
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        }
        /// Upload then install, as one push.
        fn install(&self, items: &[(Credential, &str)], digest: &str) {
            let tag = self.upload(items);
            self.install_tagged(items, digest, &tag);
        }
        fn read(&self, p: impl AsRef<Path>) -> String {
            std::fs::read_to_string(p).unwrap()
        }
    }

    /// Two pushes at once (the server's loop and an attach): both upload, then both install.
    /// Neither takes the other's files, and the later install is what stays.
    #[test]
    fn concurrent_pushes_do_not_clobber() {
        let b = Scratch::new();
        let gl = cred("gitlab", Some("GITLAB_TOKEN"), None, &[]);
        let first = b.upload(&[(gl.clone(), "glpat-1")]);
        let second = b.upload(&[(gl.clone(), "glpat-2")]);
        b.install_tagged(&[(gl.clone(), "glpat-1")], "d1", &first);
        assert!(
            b.d.join(format!("gitlab.{second}")).exists(),
            "the first install left the second push's upload alone"
        );
        assert_eq!(b.check(), "d1", "a pending upload is not drift");
        b.install_tagged(&[(gl.clone(), "glpat-2")], "d2", &second);
        assert_eq!(b.read(b.d.join("gitlab")), "glpat-2");
        assert_eq!(b.check(), "d2");
        let left: Vec<_> = std::fs::read_dir(&b.d)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(PENDING))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn pending_tags_are_unique_and_shaped() {
        let (a, b) = (pending_tag(), pending_tag());
        assert_ne!(a, b);
        assert!(a.starts_with("new-") && a.len() == 12, "{a}");
        assert!(format!("gitlab.{a}").contains(PENDING));
    }

    #[test]
    fn install_check_and_repair() {
        let b = Scratch::new();
        let oc = b.home.join(".local/share/opencode/auth.json");
        std::fs::create_dir_all(oc.parent().unwrap()).unwrap();
        std::fs::write(&oc, "old").unwrap();
        std::fs::write(b.home.join(".profile"), "# mine\n").unwrap();
        assert_eq!(b.check(), "", "nothing installed yet");
        std::fs::write(b.d.join("stale"), "x").unwrap();

        let gl = cred(
            "gitlab",
            Some("GITLAB_TOKEN"),
            None,
            &["gitlab.example.com"],
        );
        let opencode = cred(
            "opencode",
            None,
            Some(".local/share/opencode/auth.json"),
            &[],
        );
        b.install(&[(gl.clone(), "glpat-1"), (opencode.clone(), "{}")], "abc");
        assert_eq!(b.read(b.d.join("gitlab")), "glpat-1");
        assert!(!b.d.join("stale").exists());
        assert_eq!(std::fs::read_link(&oc).unwrap(), b.d.join("opencode"));
        assert_eq!(b.read(oc.with_file_name("auth.json.fleet-bak")), "old");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&b.d.join("gitlab")), 0o600);
        }
        assert_eq!(b.check(), "abc", "intact: the digest is reported");

        // git asks the helper and gets the token, read from the file on each call.
        let ask = || {
            let o = b.sh(
                "printf 'protocol=https\\nhost=gitlab.example.com\\n\\n' | git credential fill",
            );
            String::from_utf8_lossy(&o.stdout).to_string()
        };
        let got = ask();
        assert!(got.contains("username=oauth2"), "{got}");
        assert!(got.contains("password=glpat-1"), "{got}");

        // Second install with a new token: one startup line, one helper, the new value.
        b.install(&[(gl.clone(), "glpat-2"), (opencode.clone(), "{}")], "def");
        let profile = b.read(b.home.join(".profile"));
        assert_eq!(profile.matches(MARK).count(), 1, "{profile}");
        assert!(ask().contains("password=glpat-2"));
        let helpers =
            b.sh("git config --global --get-all credential.https://gitlab.example.com.helper");
        assert_eq!(String::from_utf8_lossy(&helpers.stdout).lines().count(), 1);
        let env = b.read(b.d.join("env.sh"));
        let o = Command::new("bash")
            .args(["-c", &format!("{env}\nprintf %s \"$GITLAB_TOKEN\"")])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), "glpat-2");

        // Drift: a tool edits the login through the link, or replaces the link with a file.
        std::fs::write(b.d.join("opencode"), r#"{"edited":1}"#).unwrap();
        assert_eq!(b.check(), "", "an edited value is not reported unchanged");
        b.install(&[(gl.clone(), "glpat-2"), (opencode.clone(), "{}")], "def");
        assert_eq!(b.check(), "def");
        std::fs::remove_file(&oc).unwrap();
        std::fs::write(&oc, "a regular file").unwrap();
        assert_eq!(b.check(), "", "a replaced link is not reported unchanged");
        b.install(&[(gl.clone(), "glpat-2"), (opencode.clone(), "{}")], "def");
        assert_eq!(std::fs::read_link(&oc).unwrap(), b.d.join("opencode"));
        assert_eq!(
            b.read(oc.with_file_name("auth.json.fleet-bak")),
            "old",
            "the first backup is kept"
        );

        // Dropping both: values, link and helper go.
        let other = cred("other", Some("OTHER"), None, &[]);
        b.install(&[(other, "x")], "ghi");
        assert!(!b.d.join("opencode").exists() && !b.d.join("gitlab").exists());
        assert!(std::fs::symlink_metadata(&oc).is_err());
        let helpers =
            b.sh("git config --global --get-all credential.https://gitlab.example.com.helper");
        assert_eq!(String::from_utf8_lossy(&helpers.stdout).trim(), "");
        assert_eq!(b.check(), "ghi");
    }

    /// Before a snapshot: values, links and helpers go; a file fleet set aside comes back.
    #[test]
    fn remove_takes_everything_off() {
        let b = Scratch::new();
        let oc = b.home.join(".local/share/opencode/auth.json");
        std::fs::create_dir_all(oc.parent().unwrap()).unwrap();
        std::fs::write(&oc, "old").unwrap();
        let gl = cred(
            "gitlab",
            Some("GITLAB_TOKEN"),
            None,
            &["gitlab.example.com"],
        );
        let opencode = cred(
            "opencode",
            None,
            Some(".local/share/opencode/auth.json"),
            &[],
        );
        b.install(&[(gl, "glpat-1"), (opencode, "{}")], "abc");
        assert!(std::fs::read_link(&oc).is_ok());
        let o = b.sh(&remove_script());
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert!(!b.d.exists());
        assert_eq!(b.read(&oc), "old");
        let helpers =
            b.sh("git config --global --get-all credential.https://gitlab.example.com.helper");
        assert_eq!(String::from_utf8_lossy(&helpers.stdout).trim(), "");
        // Nothing installed: a no-op.
        assert!(b.sh(&remove_script()).status.success());
    }
}
