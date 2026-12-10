//! Delivery: put credential values onto one machine through the machine interface only
//! (`exec` + `write_file`). What is installed, and how, is in [`super::layout`].
//!
//! Values travel only through `write_file`, never in an `exec` argv. A machine that still
//! holds exactly these values, untouched, costs one `exec` and nothing is written.

use super::interfaces::{Credential, CredentialStore, Lease, Secret};
use super::layout::{self, DIR};
use crate::machines::MachineAdapter;
use anyhow::{bail, Context, Result};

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
pub type Values = Vec<(Credential, Lease)>;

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

/// The digest of what [`deliver`] would install for `items`.
pub fn digest(items: &Values) -> String {
    let pairs: Vec<(Credential, Secret)> = items
        .iter()
        .map(|(c, l)| (c.clone(), l.value.clone()))
        .collect();
    layout::digest(&pairs)
}

/// Install `items` on machine `id`. Credentials installed earlier but no longer listed are
/// removed.
pub async fn deliver(adapter: &dyn MachineAdapter, id: &str, items: &Values) -> Result<Pushed> {
    if items.is_empty() {
        return Ok(Pushed::Nothing);
    }
    let want = digest(items);
    let have = adapter
        .exec(
            id,
            &["sh".into(), "-c".into(), layout::check_script()],
            None,
        )
        .await?
        .ok("preparing the credentials directory")?;
    if have.trim() == want {
        return Ok(Pushed::Unchanged);
    }
    // This push's own upload names, so a push running at the same time (the server's loop
    // and an attach) never moves or deletes them.
    let tag = layout::pending_tag();
    for (c, v) in items {
        adapter
            .write_file(
                id,
                &format!("{DIR}/{}.{tag}", c.name),
                v.value.expose().to_vec(),
            )
            .await
            .with_context(|| format!("writing credentials.{}", c.name))?;
    }
    let creds: Vec<Credential> = items.iter().map(|(c, _)| c.clone()).collect();
    adapter
        .write_file(
            id,
            &format!("{DIR}/env.sh.{tag}"),
            layout::env_sh(&creds).into_bytes(),
        )
        .await
        .context("writing env.sh")?;
    let out = adapter
        .exec(
            id,
            &[
                "bash".into(),
                "-c".into(),
                layout::install_script(&creds, &want, &tag),
            ],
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

/// Take every credential fleet delivered off machine `id` ([`layout::remove_script`]).
/// Used before a machine is saved as a snapshot.
pub async fn remove_all(adapter: &dyn MachineAdapter, id: &str) -> Result<()> {
    adapter
        .exec(
            id,
            &["bash".into(), "-c".into(), layout::remove_script()],
            None,
        )
        .await?
        .ok("removing credentials")
        .map(|_| ())
}
