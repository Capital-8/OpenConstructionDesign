// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The `prop` rows one element at a time, in key order, so the export never holds the table.
//! A component filling an opening is read with that opening, before the opening's own rows.

use std::collections::{btree_set, BTreeMap, BTreeSet};

use rusqlite::types::Value;
use rusqlite::{Rows, Statement};

/// (kind, id) of an element.
pub(super) type Key = (String, i64);
/// Stored key, value and unit.
pub(super) type Row = (String, Value, String);

pub(super) const ALL: &str = "SELECT kind, ref, key, value, unit FROM prop ORDER BY kind, ref, key";
pub(super) const OF_COMP: &str =
    "SELECT key, value, unit FROM prop WHERE kind = 'comp' AND ref = ?1 ORDER BY key";

pub(super) struct Groups<'a, 'c> {
    main: Rows<'a>,
    comp: &'a mut Statement<'c>,
    ahead: Option<(Key, Row)>,
    /// Elements that may have no row of their own.
    extra: btree_set::IntoIter<Key>,
    next_extra: Option<Key>,
    /// component → the opening it fills
    fill_of: BTreeMap<i64, i64>,
    comps_of: BTreeMap<i64, Vec<i64>>,
}

impl<'a, 'c> Groups<'a, 'c> {
    /// `all` is [`ALL`], `comp` is [`OF_COMP`]; `extra` elements come out even without rows.
    pub(super) fn new(
        all: &'a mut Statement<'c>,
        comp: &'a mut Statement<'c>,
        fill_of: BTreeMap<i64, i64>,
        mut extra: BTreeSet<Key>,
    ) -> rusqlite::Result<Self> {
        let mut comps_of: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        for (part, opening) in &fill_of {
            comps_of.entry(*opening).or_default().push(*part);
            extra.insert(("opening".to_string(), *opening));
        }
        let mut extra = extra.into_iter();
        let next_extra = extra.next();
        let mut g = Self {
            main: all.query([])?,
            comp,
            ahead: None,
            extra,
            next_extra,
            fill_of,
            comps_of,
        };
        g.advance()?;
        Ok(g)
    }

    fn advance(&mut self) -> rusqlite::Result<()> {
        self.ahead = None;
        while let Some(r) = self.main.next()? {
            let (kind, id): (String, i64) = (r.get(0)?, r.get(1)?);
            if kind == "comp" && self.fill_of.contains_key(&id) {
                continue;
            }
            self.ahead = Some(((kind, id), (r.get(2)?, r.get(3)?, r.get(4)?)));
            break;
        }
        Ok(())
    }

    /// The element [`Self::next`] gives.
    pub(super) fn peek(&self) -> Option<&Key> {
        let stored = self.ahead.as_ref().map(|a| &a.0);
        match (stored, self.next_extra.as_ref()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub(super) fn next(&mut self) -> rusqlite::Result<Option<(Key, Vec<Row>)>> {
        let Some(key) = self.peek().cloned() else {
            return Ok(None);
        };
        if self.next_extra.as_ref() == Some(&key) {
            self.next_extra = self.extra.next();
        }
        let mut rows = vec![];
        if key.0 == "opening" {
            for part in self.comps_of.get(&key.1).into_iter().flatten() {
                let mut q = self.comp.query([part])?;
                while let Some(r) = q.next()? {
                    rows.push((r.get(0)?, r.get(1)?, r.get(2)?));
                }
            }
        }
        while self.ahead.as_ref().is_some_and(|a| a.0 == key) {
            rows.extend(self.ahead.take().map(|a| a.1));
            self.advance()?;
        }
        Ok(Some((key, rows)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_model::Model;

    /// The whole table gathered into one map, as the export did before.
    fn gathered(m: &Model, fill_of: &BTreeMap<i64, i64>) -> BTreeMap<Key, Vec<Row>> {
        let mut st = m.sql().prepare(ALL).unwrap();
        let mut q = st.query([]).unwrap();
        let mut by: BTreeMap<Key, Vec<Row>> = BTreeMap::new();
        while let Some(r) = q.next().unwrap() {
            let (kind, id): (String, i64) = (r.get(0).unwrap(), r.get(1).unwrap());
            let key = match fill_of.get(&id).filter(|_| kind == "comp") {
                Some(&o) => ("opening".to_string(), o),
                None => (kind, id),
            };
            by.entry(key).or_default().push((
                r.get(2).unwrap(),
                r.get(3).unwrap(),
                r.get(4).unwrap(),
            ));
        }
        by
    }

    #[test]
    fn elements_come_one_at_a_time_with_the_same_rows_in_the_same_order() {
        let m = Model::open(":memory:").unwrap();
        // openings 3 (filled by components 9 and 11, own rows too), 4 (filled, no own row),
        // 5 (filled by a component without rows); component 10 fills nothing
        for (kind, id, key, value, unit) in [
            ("comp", 9, "Pset_A.Брандшутц", "да", ""),
            ("comp", 10, "Pset_A.Höhe", "2,1", "m"),
            ("comp", 11, "Pset_A.Brand", "墙", ""),
            ("comp", 12, "Pset_A.Width", "900", "mm"),
            ("opening", 3, "Pset_A.Brand", "own", ""),
            ("opening", 7, "Pset_A.Area", "1.5", "m²"),
            ("project", 1, "Site.Name", "Площадка", ""),
            ("wall", 2, "Pset_B.Note", "Wände", ""),
        ] {
            m.sql()
                .execute(
                    "INSERT INTO prop(kind, ref, key, value, unit) VALUES(?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![kind, id, key, value, unit],
                )
                .unwrap();
        }
        let fill_of = BTreeMap::from([(9, 3), (11, 3), (12, 4), (13, 5)]);
        let extra = BTreeSet::from([("wall".to_string(), 99), ("comp".to_string(), 10)]);
        let mut want = gathered(&m, &fill_of);
        for k in extra.iter().cloned().chain([("opening".to_string(), 5)]) {
            want.entry(k).or_default();
        }
        let mut all = m.sql().prepare(ALL).unwrap();
        let mut comp = m.sql().prepare(OF_COMP).unwrap();
        let mut g = Groups::new(&mut all, &mut comp, fill_of, extra).unwrap();
        let mut got = vec![];
        while let Some(x) = g.next().unwrap() {
            got.push(x);
        }
        assert_eq!(got, want.into_iter().collect::<Vec<_>>());
    }
}
