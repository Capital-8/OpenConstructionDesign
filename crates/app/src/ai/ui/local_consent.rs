// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The permission to send a project to a cloud address belongs to this computer's user. The
//! project file records it too (the settings list and revoking work on that), but a file alone
//! permits nothing: it may come from somebody else.

use std::collections::BTreeSet;

use ddc_model::Model;

use super::logic;

/// One line per grant: the project's identity and the address.
fn entry(m: &Model, host: &str) -> String {
    let project = m
        .sql()
        .query_row("SELECT value FROM meta WHERE key='project_uid'", [], |r| r.get::<_, rusqlite::types::Value>(0))
        .map_or_else(|_| "none".to_string(), |v| format!("{v:?}"));
    format!("{project} {host}")
}

#[cfg(not(test))]
mod store {
    use std::collections::BTreeSet;

    fn path() -> Option<std::path::PathBuf> {
        ddc_ai::profile::default_data_dir().map(|d| d.join("ai_consent.txt"))
    }

    pub fn read() -> BTreeSet<String> {
        let text = path().and_then(|p| std::fs::read_to_string(p).ok());
        text.map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default()
    }

    pub fn write(all: &BTreeSet<String>) -> std::io::Result<()> {
        let Some(p) = path() else {
            return Err(std::io::Error::other("no settings folder"));
        };
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = p.with_extension("tmp");
        std::fs::write(&tmp, all.iter().map(|l| format!("{l}\n")).collect::<String>())?;
        std::fs::rename(tmp, p)
    }
}

/// Unit tests never touch the real settings: each thread has its own list.
#[cfg(test)]
mod store {
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    thread_local!(static ALL: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) });

    pub fn read() -> BTreeSet<String> {
        ALL.with(|a| a.borrow().clone())
    }

    pub fn write(all: &BTreeSet<String>) -> std::io::Result<()> {
        ALL.with(|a| a.borrow_mut().clone_from(all));
        Ok(())
    }
}

/// What this session granted, for a settings folder that cannot be written.
static SESSION: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());

/// This computer's user has allowed this project to send to `host`.
pub(crate) fn given_here(m: &Model, host: &str) -> bool {
    let e = entry(m, host);
    store::read().contains(&e) || (!cfg!(test) && SESSION.lock().is_ok_and(|s| s.contains(&e)))
}

/// The user took the permission back: a later copy of the file cannot bring it back.
pub(crate) fn revoke(m: &Model, host: &str) -> Result<(), ddc_model::Error> {
    m.set_ai_policy(&logic::consent_policy(host), "0")?;
    let e = entry(m, host);
    let mut all = store::read();
    if all.remove(&e) {
        if let Err(err) = store::write(&all) {
            eprintln!("the permission is withdrawn in the project only: {err}");
        }
    }
    if let Ok(mut s) = SESSION.lock() {
        s.remove(&e);
    }
    Ok(())
}

/// The user's yes: recorded here and in the project. A first yes on this computer does not
/// take over the file's answer on images: that is asked about again.
pub(crate) fn grant(m: &Model, host: &str) -> Result<(), ddc_model::Error> {
    let policy = logic::consent_policy(host);
    if !given_here(m, host) && super::connect::policy_flag(m, "egress.snapshots", false) {
        m.set_ai_policy("egress.snapshots", "0")?;
    }
    m.set_ai_policy(&policy, "1")?;
    let e = entry(m, host);
    let mut all = store::read();
    all.insert(e.clone());
    if let Err(err) = store::write(&all) {
        eprintln!("the permission is kept for this session only: {err}");
    }
    if let Ok(mut s) = SESSION.lock() {
        s.insert(e);
    }
    Ok(())
}
