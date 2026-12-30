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

/// A source file the person opened: kept only for one on another computer, the only kind asked about.
pub(crate) fn picked_source(m: &Model, source: &Path) {
    if is_network_path(&source.to_string_lossy()) {
        remember(m, source);
    }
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

/// Test switch: the checks answer as if they were not there.
fn plain() -> bool {
    cfg!(test) && std::env::var_os("DDC_TEST_PLAIN").is_some()
}

/// Whether a stored source and the target the person chose are one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Same {
    Yes,
    No,
    /// Two names that may lead to one file: ask.
    Unsure,
}

/// A path as written, without the disk: whether it is on another computer, and its parts in
/// lower case, the long prefix gone and dot segments resolved.
fn written(p: &Path) -> (bool, Vec<String>) {
    let mut s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    if let Some(rest) = [r"\\?\unc\", r"\\.\unc\", r"\??\unc\"].iter().find_map(|x| s.strip_prefix(x)) {
        s = format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    for part in s.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            x => parts.push(x.to_string()),
        }
    }
    (s.starts_with(r"\\"), parts)
}

fn this_computer(server: &str) -> bool {
    ["localhost", "127.0.0.1", "::1", "0--1.ipv6-literal.net"].contains(&server)
        || std::env::var("COMPUTERNAME").is_ok_and(|n| n.eq_ignore_ascii_case(server))
}

/// `stored` is on another computer and is not asked; `chosen` is in its resolved form.
fn by_name(stored: &Path, chosen: &Path) -> Same {
    let (a_far, a) = written(stored);
    let (b_far, b) = written(chosen);
    if a == b && a_far == b_far {
        return Same::Yes;
    }
    if a.last() != b.last() {
        return Same::No;
    }
    let open = if b_far {
        // inside one share the written folders say it; another server or share may be the same
        a.get(..2) != b.get(..2)
    } else {
        a.first().is_some_and(|s| this_computer(s))
    };
    if open {
        Same::Unsure
    } else {
        Same::No
    }
}

/// Is `target`, just chosen, the `stored` source? Only the chosen path is asked when the source
/// is on another computer.
pub(crate) fn same_file(stored: &Path, target: &Path) -> Same {
    let yes_no = |y| if y { Same::Yes } else { Same::No };
    if plain() || !is_network_path(&stored.to_string_lossy()) {
        return yes_no(crate::project::same_path(stored, target));
    }
    // a file that is not there yet is nobody's source; a mapped drive resolves to its share
    match std::fs::canonicalize(target) {
        Ok(full) => by_name(stored, &full),
        Err(_) => yes_no(written(stored) == written(target)),
    }
}

/// Whether a save may read the original it patches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    Yes,
    No,
    /// On a server nobody answered for: the person is asked.
    Ask,
}

/// The server of a path on another computer.
pub(crate) fn server_of(p: &Path) -> Option<String> {
    let (far, parts) = written(p);
    parts.into_iter().next().filter(|_| far)
}

/// Kept per project and server.
fn answer_line(m: &Model, server: &str, read: bool) -> String {
    let word = if read { "read" } else { "full" };
    entry(m, Path::new(&format!("{word} {server}")))
}

pub(crate) fn answer(m: &Model, server: &str, read: bool) {
    store::add(answer_line(m, server, read));
}

/// A window somebody looks at.
pub(crate) fn person_here() -> bool {
    cfg!(test) || !crate::file_pick::native_blocked()
}

/// The source is read when it is on this computer, was picked here, or sits on a server the
/// person works with already (the target, the project) or said yes to.
pub(crate) fn source_read(a: &EditorApp, source: &Path, target: &Path, person: bool) -> Read {
    let text = source.to_string_lossy().replace('/', "\\");
    let m = &a.ed.model;
    let kept = store::read();
    if plain() || !is_network_path(&text) || kept.contains(&entry(m, source)) {
        return Read::Yes;
    }
    // a step up may change which server is named: no clear server, no reading
    let mut parts = text.split('\\');
    let up = parts.any(|p| p != "." && !p.is_empty() && p.trim_end_matches(['.', ' ']).is_empty());
    let Some(server) = server_of(source).filter(|_| !up) else {
        return Read::No;
    };
    let works_there = |p: &Path| server_of(p).as_ref() == Some(&server);
    if works_there(target)
        || a.ed.project.path().is_some_and(works_there)
        || kept.contains(&answer_line(m, &server, true))
    {
        Read::Yes
    } else if !person || kept.contains(&answer_line(m, &server, false)) {
        Read::No
    } else {
        Read::Ask
    }
}

fn is_chosen(a: &EditorApp, target: &Path) -> bool {
    let read: BTreeSet<String> = store::read();
    read.contains(&entry(&a.ed.model, target))
}

/// An unasked save may replace what is there.
pub(crate) fn may_replace(a: &EditorApp, target: &Path) -> bool {
    plain() || is_chosen(a, target)
}

/// The dialog may open in `target`'s folder.
pub(crate) fn offers_folder(a: &EditorApp, target: &Path) -> bool {
    let near = a.ed.project.path().is_some_and(|p| beside(p, target));
    silent(a, target) || (near && !is_network_path(&target.to_string_lossy()))
}

/// A save to `target` needs no dialog: chosen here before, or a new file beside the project.
pub(crate) fn silent(a: &EditorApp, target: &Path) -> bool {
    if plain() || is_chosen(a, target) {
        return true;
    }
    let ifc = target.extension().is_some_and(|e| e.eq_ignore_ascii_case(super::FORMAT));
    if !ifc || is_network_path(&target.to_string_lossy()) || target.symlink_metadata().is_ok() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_without_a_clear_server_is_not_read() {
        let ed = crate::editor::Editor::start_project().unwrap();
        let a = EditorApp::new(ed, None, "test".into());
        let target = Path::new(r"\\b\s\copy.ifc");
        for p in [r"\\?\GLOBALROOT\Device\x\h\s\x.ifc", r"\??\UNC\..\x.ifc", r"\\a\..\b\s\x.ifc"] {
            assert_eq!(source_read(&a, Path::new(p), target, true), Read::No, "{p}");
        }
    }

    #[test]
    fn a_source_elsewhere_is_compared_by_name() {
        let d = std::env::temp_dir().join(format!("ddc-same-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let here = d.join("x.ifc");
        std::fs::write(&here, b"x").unwrap();
        // this computer under another name: cannot be told from the written form
        assert_eq!(same_file(Path::new(r"\\localhost\s\x.ifc"), &here), Same::Unsure);
        assert_eq!(same_file(Path::new(r"\\host.invalid\s\x.ifc"), &here), Same::No);
        assert_eq!(same_file(Path::new(r"\\localhost\s\y.ifc"), &here), Same::No);
        assert_eq!(same_file(Path::new(r"\\host.invalid\s\new.ifc"), &d.join("new.ifc")), Same::No);
        let name = Path::new(r"\\srv\s\a\x.ifc");
        assert_eq!(by_name(name, Path::new(r"\\?\UNC\SRV\s\a\X.ifc")), Same::Yes);
        assert_eq!(by_name(name, Path::new(r"\\srv\s\b\x.ifc")), Same::No);
        assert_eq!(by_name(name, Path::new(r"\\10.0.0.1\s\a\x.ifc")), Same::Unsure);
        let _ = std::fs::remove_dir_all(&d);
    }
}
