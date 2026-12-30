// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Where a save may go without asking: where this computer's user has sent this project before,
//! or beside the project file.

use std::collections::BTreeSet;
use std::path::Path;

use ddc_model::source::file::is_network_path;
use ddc_model::Model;

use crate::shell::EditorApp;

#[cfg(not(test))]
mod store {
    use std::collections::BTreeSet;
    use std::sync::Mutex;

    /// Kept for the session when the settings folder cannot be written.
    static SESSION: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

    fn path() -> Option<std::path::PathBuf> {
        crate::gfx::data_dir().map(|d| d.join("save_targets.txt"))
    }

    pub fn read() -> BTreeSet<String> {
        let mut all = SESSION.lock().map(|s| s.clone()).unwrap_or_default();
        let text = path().and_then(|p| std::fs::read_to_string(p).ok());
        all.extend(text.iter().flat_map(|t| t.lines()).map(str::to_string));
        all
    }

    pub fn add(line: String) {
        let mut all = read();
        all.insert(line.clone());
        if let Ok(mut s) = SESSION.lock() {
            s.insert(line);
        }
        let Some(p) = path() else { return };
        let text: String = all.iter().map(|l| format!("{l}\n")).collect();
        let tmp = p.with_extension("tmp");
        let done = p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&tmp, text));
        if let Err(e) = done.and_then(|()| std::fs::rename(&tmp, &p)) {
            eprintln!("the save target is remembered for this session only: {e}");
        }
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

    pub fn add(line: String) {
        ALL.with(|a| a.borrow_mut().insert(line));
    }
}

/// One line per choice: the project's identity and the file.
fn entry(m: &Model, target: &Path) -> String {
    let project = m
        .sql()
        .query_row("SELECT value FROM meta WHERE key='project_uid'", [], |r| r.get::<_, rusqlite::types::Value>(0))
        .map_or_else(|_| "none".to_string(), |v| format!("{v:?}"));
    let target = target.display().to_string();
    let target = if cfg!(windows) { target.replace('/', "\\").to_lowercase() } else { target };
    format!("{project} {target}")
}

/// The user of this computer sent this project to `target`.
pub(crate) fn remember(m: &Model, target: &Path) {
    store::add(entry(m, target));
}

/// Both in one folder, compared as written: no disk is asked.
fn beside(project: &Path, target: &Path) -> bool {
    let dir = |p: &Path| {
        let full = std::path::absolute(p).ok()?;
        let d = full.parent()?.to_string_lossy().into_owned();
        Some(if cfg!(windows) { d.to_lowercase() } else { d })
    };
    dir(project).is_some_and(|d| Some(d) == dir(target))
}

/// A save to `target` needs no dialog.
pub(crate) fn silent(a: &EditorApp, target: &Path) -> bool {
    // test switch
    #[cfg(test)]
    if std::env::var_os("DDC_TEST_PLAIN").is_some() {
        return true;
    }
    let read: BTreeSet<String> = store::read();
    if read.contains(&entry(&a.ed.model, target)) {
        return true;
    }
    let ifc = target.extension().is_some_and(|e| e.eq_ignore_ascii_case(super::FORMAT));
    if !ifc || is_network_path(&target.to_string_lossy()) {
        return false;
    }
    match a.ed.project.path() {
        Some(p) => beside(p, target),
        // no project file yet: only the name this program derives, never one a file carried
        None => {
            a.ed.project.recovered_from().is_none()
                && a.ed.model.save_target(super::FORMAT).ok().flatten().is_none()
        }
    }
}
