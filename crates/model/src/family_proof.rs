// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What a family load builds before it writes: every type, and every placed set of values of the
//! families it changes. Each outcome is kept by what it follows from (text and values), so a
//! [`FamilyChecks`] run on another thread leaves only the write to the thread that has the model.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use ddc_geom::cancel;
use ddc_geom::component::{name::canon, parts, Family, FamilyError, Lod, Value};
use ddc_geom::V3;
use rusqlite::Connection;
use sha2::{Digest, Sha256};

use crate::{Error, Model};

type Key = [u8; 32];
type Values = [(String, Value)];

fn key(parts: &[&[u8]]) -> Key {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p);
    }
    h.finalize().into()
}

/// One kept build.
#[derive(Clone)]
struct Kept {
    /// The box of the body, or why it does not build.
    made: Result<[V3; 2], FamilyError>,
    /// Stop checks made on the way; taking the outcome makes them again (`cancel::passed`).
    checks: u64,
}

/// Outcomes kept at a time, the oldest dropped first.
const MOST: usize = 1 << 15;

struct Store<T> {
    by: HashMap<Key, T>,
    order: VecDeque<Key>,
}

impl<T: Clone> Store<T> {
    fn put(&mut self, k: Key, v: T) {
        if self.by.insert(k, v).is_none() {
            self.order.push_back(k);
        }
        while self.order.len() > MOST {
            if let Some(old) = self.order.pop_front() {
                self.by.remove(&old);
            }
        }
    }
}

type Slot<T> = Mutex<Option<Store<T>>>;
static BUILDS: Slot<Kept> = Mutex::new(None);
/// Whole [`FamilyChecks`] that ran to their end.
static RUNS: Slot<()> = Mutex::new(None);

fn kept<T: Clone>(s: &Slot<T>, k: &Key) -> Option<T> {
    s.lock().unwrap_or_else(|p| p.into_inner()).as_ref()?.by.get(k).cloned()
}

fn keep<T: Clone>(s: &Slot<T>, k: Key, v: T) {
    let mut g = s.lock().unwrap_or_else(|p| p.into_inner());
    g.get_or_insert_with(|| Store { by: HashMap::new(), order: VecDeque::new() }).put(k, v);
}

thread_local! {
    static MADE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Family builds the checks of a load made on this thread, not taken from the kept ones.
pub fn family_builds_made() -> u64 {
    MADE.with(|m| m.get())
}

/// A definition text whose builds are looked up; hashed once for all its types.
pub(crate) struct Text(Key);

impl Text {
    pub fn of(def: &str) -> Text {
        Text(key(&[def.as_bytes()]))
    }

    fn key(&self, f: &Family, tv: &Values, iv: &Values) -> Key {
        key(&[&self.0, f.assignments_text(tv).as_bytes(), f.assignments_text(iv).as_bytes()])
    }

    /// Whether `f`, parsed from this text, builds with these type and instance values.
    pub fn builds(&self, f: &Family, tv: &Values, iv: &Values) -> Result<(), FamilyError> {
        // metered work is counted as made, whatever was built before
        if cancel::metered() {
            return build(f, tv, iv).map(|_| ());
        }
        let k = self.key(f, tv, iv);
        if let Some(x) = kept(&BUILDS, &k) {
            if !cancel::passed(x.checks) {
                return x.made.map(|_| ());
            }
        }
        let from = cancel::checks();
        let made = build(f, tv, iv);
        // a stopped build says nothing about the family
        if !cancel::requested() {
            let checks = cancel::checks().saturating_sub(from);
            keep(&BUILDS, k, Kept { made: made.clone(), checks });
        }
        made.map(|_| ())
    }
}

fn build(f: &Family, tv: &Values, iv: &Values) -> Result<[V3; 2], FamilyError> {
    MADE.with(|m| m.set(m.get() + 1));
    let r = f.resolve(tv, iv)?;
    Ok(f.build_check(&r, Lod::Medium)?.bbox)
}

/// The body box a load of `def` found for the type values `tv` of `f`, when it was built.
pub fn family_box(def: &str, f: &Family, tv: &Values) -> Option<[V3; 2]> {
    kept(&BUILDS, &Text::of(&parts::embed(def)).key(f, tv, &[]))?.made.ok()
}

/// Every type of `def` resolves and builds; without types, its defaults do.
pub fn check_family_def(def: &str) -> Result<(), FamilyError> {
    let f = Family::parse(def)?;
    check_all(&Text::of(def), &f)
}

pub(crate) fn check_all(text: &Text, f: &Family) -> Result<(), FamilyError> {
    if f.types.is_empty() {
        return text.builds(f, &[], &[]);
    }
    f.types.iter().try_for_each(|t| text.builds(f, &t.values, &[]))
}

/// How the checked text will be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FamilyWrite {
    /// `Model::load_family`: a family the project does not have.
    New,
    /// `Model::load_family_def`: a new family, or a new text of one the project has.
    Edit { overwrite_types: bool },
}

/// What the project holds of one family.
#[derive(Clone, Debug, Default)]
struct Rows {
    /// Name and value text of each type.
    types: Vec<(String, String)>,
    /// Index of the type and own value text of each different placed instance.
    placed: Vec<(usize, String)>,
}

fn rows(db: &Connection, family: i64) -> Result<Rows, Error> {
    let mut st = db.prepare_cached("SELECT id, name, vals FROM comp_type WHERE family=?1 ORDER BY id")?;
    let all: Vec<(i64, String, String)> =
        st.query_map([family], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    let mut st = db.prepare_cached(
        "SELECT DISTINCT ctype, vals FROM comp WHERE ctype IN (SELECT id FROM comp_type WHERE family=?1)",
    )?;
    let placed: Vec<(i64, String)> =
        st.query_map([family], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let at: HashMap<i64, usize> = all.iter().enumerate().map(|(i, t)| (t.0, i)).collect();
    Ok(Rows {
        placed: placed.into_iter().filter_map(|(t, v)| Some((*at.get(&t)?, v))).collect(),
        types: all.into_iter().map(|t| (t.1, t.2)).collect(),
    })
}

/// Families that take the new text `def` of family `id` into theirs (a `begin … end` block of its
/// name), down the nesting chain: (id, new text). `all`: id, name and text of every family.
pub(crate) fn embedding(
    all: &[(i64, String, String)],
    id: i64,
    name: &str,
    def: &str,
) -> Result<Vec<(i64, String)>, FamilyError> {
    let mut work = vec![(name.to_string(), def.to_string())];
    let mut out: Vec<(i64, String)> = vec![];
    while let Some((name, text)) = work.pop() {
        for (pid, pname, pdef) in all {
            if *pid == id || out.iter().any(|o| o.0 == *pid) || !pdef.contains("begin") {
                continue;
            }
            let mut doc = ddc_geom::component::doc::FamDoc::new(pdef.clone());
            if !doc.stmts().iter().any(|s| s.head == "begin" && s.name == name) {
                continue;
            }
            doc.add_nested(&text)?;
            let ptext = doc.text().to_string();
            out.push((*pid, ptext.clone()));
            work.push((pname.clone(), ptext));
        }
    }
    Ok(out)
}

pub(crate) fn family_texts(db: &Connection) -> Result<Vec<(i64, String, String)>, Error> {
    let mut st = db.prepare_cached("SELECT id, name, def FROM comp_family")?;
    let all = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    Ok(all)
}

/// The builds one family load needs, read from the project and able to run on any thread.
/// Running them changes nothing in the project.
#[derive(Clone, Debug)]
pub struct FamilyChecks {
    def: String,
    write: FamilyWrite,
    /// The family the text replaces, with every family text of the project.
    old: Option<(i64, Rows)>,
    texts: Vec<(i64, String, String)>,
    /// Rows of the families that may nest it.
    others: HashMap<i64, Rows>,
    key: Key,
}

impl Model {
    /// What loading `def`, a family called `name`, builds before it writes. Reads rows only.
    pub fn family_checks(&self, name: &str, def: &str, write: FamilyWrite) -> Result<FamilyChecks, Error> {
        let id = self.family_id(name)?.filter(|_| write != FamilyWrite::New);
        let mut c = FamilyChecks {
            def: def.to_string(),
            write,
            old: None,
            texts: vec![],
            others: HashMap::new(),
            key: [0; 32],
        };
        if let Some(id) = id {
            c.old = Some((id, rows(&self.db, id)?));
            c.texts = family_texts(&self.db)?;
            // whoever nests it holds its name in the text; so on for those that nest them
            let mut names = vec![name.to_string()];
            while let Some(n) = names.pop() {
                for (pid, pname, pdef) in &c.texts {
                    if *pid != id && !c.others.contains_key(pid) && pdef.contains("begin") && pdef.contains(n.as_str()) {
                        c.others.insert(*pid, rows(&self.db, *pid)?);
                        names.push(pname.clone());
                    }
                }
            }
            c.texts.retain(|t| c.others.contains_key(&t.0));
        }
        let mut others: Vec<_> = c.others.iter().collect();
        others.sort_by_key(|o| o.0);
        let facts = format!("{write:?} {:?} {others:?} {:?}", c.old, c.texts);
        c.key = key(&[def.as_bytes(), facts.as_bytes()]);
        Ok(c)
    }
}

/// One text with the value texts it is built with.
struct Part {
    f: Family,
    text: Text,
    vals: Vec<(String, String)>,
}

impl Part {
    /// A family as the project will hold it: its types, those of the text added, and what is placed.
    fn project(def: &str, r: &Rows, overwrite: bool, add: bool) -> Result<Part, FamilyError> {
        let f = Family::parse(def)?;
        let of_text = |n: &str| f.types.iter().find(|t| t.name == n).map(|t| f.assignments_text(&t.values));
        let mut types: Vec<String> = r
            .types
            .iter()
            .map(|(n, v)| of_text(n).filter(|_| overwrite).unwrap_or_else(|| v.clone()))
            .collect();
        let placed: Vec<_> = r.placed.iter().map(|(t, v)| (types[*t].clone(), v.clone())).collect();
        if add {
            let new = f.types.iter().filter(|t| !r.types.iter().any(|o| o.0 == t.name));
            types.extend(new.map(|t| f.assignments_text(&t.values)));
        }
        let vals = types.into_iter().map(|t| (t, String::new())).chain(placed).collect();
        Ok(Part { text: Text::of(def), f, vals })
    }
}

impl FamilyChecks {
    /// Same key: the same builds.
    pub fn key(&self) -> [u8; 32] {
        self.key
    }

    /// They ran to the end: the load takes their outcome and builds nothing.
    pub fn ready(&self) -> bool {
        kept(&RUNS, &self.key).is_some()
    }

    /// Parses the texts, then builds; `on` hears builds done and their number. A refusal of the
    /// family is not an error here: the load meets the kept one and says it in its own words.
    pub fn run(&self, on: &mut dyn FnMut(usize, usize)) -> Result<(), Error> {
        self.build_all(on);
        cancel::check().map_err(|_| Error::Cancelled)?;
        keep(&RUNS, self.key, ());
        Ok(())
    }

    fn build_all(&self, on: &mut dyn FnMut(usize, usize)) -> Option<()> {
        let def = match self.write {
            FamilyWrite::New => parts::embed(&self.def),
            FamilyWrite::Edit { .. } => self.def.clone(),
        };
        let f = Family::parse(&def).ok()?;
        let mut all = vec![];
        if let Some((id, r)) = &self.old {
            let overwrite = self.write == FamilyWrite::Edit { overwrite_types: true };
            // the project keeps the canonical text
            let def = &*canon(&def);
            all.push(Part::project(def, r, overwrite, true).ok()?);
            for (pid, ptext) in embedding(&self.texts, *id, &f.name, def).ok()? {
                let r = self.others.get(&pid)?;
                all.push(Part::project(&ptext, r, false, false).ok()?);
            }
        }
        // a family without types loads unchecked, an edited one with its defaults
        let own = f.types.len().max(usize::from(self.write != FamilyWrite::New));
        let total = own + all.iter().map(|p| p.vals.len()).sum::<usize>();
        let mut done = 0;
        let mut step = |r: Result<(), FamilyError>| -> Option<()> {
            done += 1;
            on(done, total);
            // the load stops at the first refusal too
            r.ok().filter(|_| !cancel::requested())
        };
        let text = Text::of(&def);
        if f.types.is_empty() && own > 0 {
            step(text.builds(&f, &[], &[]))?;
        }
        for t in &f.types {
            step(text.builds(&f, &t.values, &[]))?;
        }
        for p in &all {
            for (tv, iv) in &p.vals {
                let (t, i) = (p.f.assignments(tv).ok()?, p.f.assignments(iv).ok()?);
                step(p.text.builds(&p.f, &t, &i))?;
            }
        }
        Some(())
    }
}

#[cfg(test)]
#[path = "family_proof_tests.rs"]
mod tests;
