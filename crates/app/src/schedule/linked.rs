// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Rows of linked models in a project schedule. A loaded link is a project file in the link
//! cache; its category tables are built by the same functions as the host's, from a copy in
//! memory: the cache file is never written. A table is built once per file, category, language
//! and units: the name of the file is the hash of its content.

use super::{build_scope, col, tl, Cat, Edit, Kind, Scope, Table, Val};
use crate::editor::Editor;
use crate::units::{precision, Look, Units};
use ddc_model::Model;
use ddc_ui::i18n::Lang;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// Key of the column that names the linked model; empty for the project's own elements.
pub const KEY: &str = "link";

/// Above this many tables those of files no link names now are dropped.
const KEEP: usize = 64;

#[derive(Clone, Debug, PartialEq)]
struct Key {
    file: PathBuf,
    cat: Cat,
    lang: Lang,
    units: Units,
    precision: (usize, usize),
}

#[derive(Clone)]
enum Got {
    Ready(Arc<Table>),
    Reading,
    /// The file is there but could not be read.
    Bad,
}

static STORE: Mutex<Vec<(Key, Got)>> = Mutex::new(Vec::new());
/// Grows when a table arrives: the window lays the schedule out again.
static ARRIVED: AtomicU64 = AtomicU64::new(0);

/// A linked model's table of one category.
pub struct Part {
    pub link: i64,
    pub table: Table,
}

#[derive(Default)]
pub struct Linked {
    pub parts: Vec<Part>,
    /// Links that are not loaded or cannot be read: their elements are missing from the rows.
    pub missing: Vec<String>,
    /// Links a background thread reads now.
    pub reading: Vec<String>,
}

pub fn arrived() -> u64 {
    ARRIVED.load(Relaxed)
}

fn stored(k: &Key) -> Option<Got> {
    let s = STORE.lock().unwrap_or_else(|e| e.into_inner());
    s.iter().find(|x| x.0 == *k).map(|x| x.1.clone())
}

fn store(k: Key, g: Got) {
    let mut s = STORE.lock().unwrap_or_else(|e| e.into_inner());
    s.retain(|x| x.0 != k);
    s.push((k, g));
}

fn prune(now: &[&Path]) {
    let mut s = STORE.lock().unwrap_or_else(|e| e.into_inner());
    if s.len() > KEEP {
        s.retain(|x| now.contains(&x.0.file.as_path()));
    }
}

/// The tables of `cats` from every link of `ed`'s model, whole building; the read copies of the
/// links lie beside the file `project`. With `wait` they are
/// read here and now (paper and files hold all rows); without, a thread reads the new ones.
pub fn tables(ed: &Editor, project: Option<&Path>, cats: &[Cat], lang: Lang, wait: bool) -> Linked {
    let mut out = Linked::default();
    let dir = project.map(crate::links_ui::cache::dir_for);
    let links = ed.model.links().unwrap_or_default().into_iter().map(|l| {
        // the name comes from the project file: nothing outside the cache folder is read
        let plain = !l.cache.is_empty() && Path::new(&l.cache).file_name().is_some_and(|n| n == l.cache.as_str());
        let file = dir.as_ref().filter(|_| plain).map(|d| d.join(&l.cache)).filter(|f| f.is_file());
        (l, file)
    });
    let links: Vec<_> = links.collect();
    prune(&links.iter().filter_map(|l| l.1.as_deref()).collect::<Vec<_>>());
    for (l, file) in links {
        let Some(file) = file else {
            out.missing.push(l.name);
            continue;
        };
        let keys: Vec<Key> = cats
            .iter()
            .map(|&cat| Key { file: file.clone(), cat, lang, units: ed.tool.units, precision: precision() })
            .collect();
        let new: Vec<Key> = keys
            .iter()
            .filter(|k| match stored(k) {
                None => true,
                Some(Got::Ready(_)) => false,
                Some(_) => wait,
            })
            .cloned()
            .collect();
        if wait {
            read(&new);
        } else {
            start(new);
        }
        let got: Vec<Option<Got>> = keys.iter().map(stored).collect();
        if got.iter().any(|g| matches!(g, Some(Got::Reading))) {
            out.reading.push(l.name);
            continue;
        }
        let ready: Vec<Part> = got
            .into_iter()
            .filter_map(|g| match g {
                Some(Got::Ready(t)) => Some(Part { link: l.id, table: named(&t, &l.name, lang) }),
                _ => None,
            })
            .collect();
        // all categories or none: half a model in a sum would look like a whole one
        match ready.len() == keys.len() {
            true => out.parts.extend(ready),
            false => out.missing.push(l.name),
        }
    }
    out
}

fn start(new: Vec<Key>) {
    if new.is_empty() {
        return;
    }
    for k in &new {
        store(k.clone(), Got::Reading);
    }
    let (look, lost) = (Look::now(), new.clone());
    let fail = new.clone();
    let made = crate::jobs::spawn_guarded(
        "link-schedule",
        move || {
            let _look = look.enter();
            read(&new);
        },
        move |_| {
            lost.into_iter().for_each(|k| store(k, Got::Bad));
            ARRIVED.fetch_add(1, Relaxed);
        },
    );
    if made.is_err() {
        fail.into_iter().for_each(|k| store(k, Got::Bad));
    }
}

/// Builds the tables of `keys`, all of one file.
fn read(keys: &[Key]) {
    let Some(first) = keys.first() else { return };
    let opened = open(&first.file, first.units);
    for k in keys {
        let got = match &opened {
            Ok(ed) => Got::Ready(Arc::new(build_scope(ed, k.cat, k.lang, &Scope::Building))),
            Err(_) => Got::Bad,
        };
        store(k.clone(), got);
    }
    ARRIVED.fetch_add(1, Relaxed);
}

/// The file is read into memory: nothing can write it, and nothing is left behind.
fn open(file: &Path, units: Units) -> Result<Editor, String> {
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let mut ed = Editor::new_in_memory().map_err(|e| e.to_string())?;
    ed.model = Model::from_bytes(&bytes).map_err(|e| e.to_string())?;
    ed.tool.units = units;
    ed.reload().map_err(|e| e.to_string())?;
    if let Some(l) = ed.levels().first() {
        ed.level = l.0;
        ed.reload().map_err(|e| e.to_string())?;
    }
    Ok(ed)
}

/// `t` with the column that names its model.
pub fn named(t: &Table, name: &str, lang: Lang) -> Table {
    let mut t = t.clone();
    t.cols.push(col(KEY, tl(lang, "schm.links.col"), Kind::Text, Edit::No));
    t.rows.iter_mut().for_each(|r| r.vals.push(Val::T(name.to_string())));
    t
}

/// Parameter numbers are the model's own: a parameter of the link stands in the host's column of
/// the same name and kind; one the host does not have loses its key, so no column shows it.
pub fn match_params(t: &mut Table, host: &Table) {
    let own = |k: &str| k.starts_with("p:");
    let mut taken: Vec<&str> = vec![];
    for c in t.cols.iter_mut().filter(|c| own(&c.key)) {
        let same = host
            .cols
            .iter()
            .find(|h| own(&h.key) && h.title == c.title && h.kind == c.kind && !taken.contains(&h.key.as_str()));
        c.key = match same {
            Some(h) => {
                taken.push(&h.key);
                h.key.clone()
            }
            None => Default::default(),
        };
    }
}

#[cfg(test)]
#[path = "linked_tests.rs"]
mod tests;
