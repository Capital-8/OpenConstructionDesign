// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Issued piece numbers: a piece keeps its number while it stays on its run where it was, a
//! changed one gets a new revision, and a number once withdrawn is never given again.

use rusqlite::{params, Connection};

use super::fab::{cut_list, CutList, CutPiece, Rules};
use super::fab_spool::Spool;
use crate::ops::Inv;
use crate::{Error, Model};

/// Additive tables of format 72.
pub(crate) const DDL: &str = "
CREATE TABLE IF NOT EXISTS fab_rule(id INTEGER PRIMARY KEY, material TEXT, dn INTEGER, joint TEXT NOT NULL,
    gap REAL NOT NULL, insertion REAL NOT NULL, takeoff TEXT NOT NULL, kg_per_m REAL);
CREATE TABLE IF NOT EXISTS fab_spool(id INTEGER PRIMARY KEY, number INTEGER NOT NULL UNIQUE, name TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS fab_piece(id INTEGER PRIMARY KEY, number INTEGER NOT NULL UNIQUE,
    run INTEGER NOT NULL, s0 REAL NOT NULL, s1 REAL NOT NULL, spool INTEGER, rev INTEGER NOT NULL,
    withdrawn INTEGER NOT NULL, what TEXT NOT NULL);";

pub(crate) fn migrate(db: &Connection) -> Result<(), Error> {
    Ok(db.execute_batch(DDL)?)
}

/// A number as it was issued.
#[derive(Clone, Debug, PartialEq)]
pub struct Issued {
    pub number: i64,
    pub run: i64,
    pub s0: f64,
    pub s1: f64,
    pub spool: Option<i64>,
    pub rev: i64,
    pub withdrawn: bool,
    /// What the workshop was told: material, size, cut length in mm, ends, joint.
    pub what: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Same,
    Changed,
    New,
    Withdrawn,
}

/// What issuing does to one number.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub change: Change,
    /// As it will be stored.
    pub row: Issued,
    /// Index into the cut list; none for a withdrawn number.
    pub piece: Option<usize>,
}

fn what(p: &CutPiece) -> String {
    let mm = (p.cut * 1000.0).round() as i64;
    let material = p.material.as_deref().unwrap_or("");
    format!("{material}|{}|{mm}|{:?}|{:?}|{:?}", p.size, p.ends.0, p.ends.1, p.joint)
}

/// Matches the pieces of now with the numbers issued before: on one run, an unchanged piece
/// first, then the longest common stretch.
pub fn plan_issue(old: &[Issued], pieces: &[CutPiece]) -> Vec<Planned> {
    let now: Vec<String> = pieces.iter().map(what).collect();
    let mut pairs = vec![];
    for (i, o) in old.iter().enumerate().filter(|x| !x.1.withdrawn) {
        for (j, p) in pieces.iter().enumerate().filter(|x| x.1.run == o.run) {
            let common = o.s1.min(p.s1) - o.s0.max(p.s0);
            if common > 1e-3 {
                pairs.push((o.what != now[j], -common, (o.s0 - p.s0).abs(), i, j));
            }
        }
    }
    pairs.sort_by(|a, b| {
        a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.total_cmp(&b.2)).then((a.3, a.4).cmp(&(b.3, b.4)))
    });
    let mut of_piece: Vec<Option<usize>> = vec![None; pieces.len()];
    let mut taken = vec![false; old.len()];
    for (_, _, _, i, j) in pairs {
        if !taken[i] && of_piece[j].is_none() {
            taken[i] = true;
            of_piece[j] = Some(i);
        }
    }
    let mut order: Vec<usize> = (0..pieces.len()).collect();
    order.sort_by(|&a, &b| pieces[a].run.cmp(&pieces[b].run).then(pieces[a].s0.total_cmp(&pieces[b].s0)));
    let mut next = old.iter().map(|o| o.number).max().unwrap_or(0);
    let mut out = vec![];
    for j in order {
        let p = &pieces[j];
        let (change, number, rev, spool) = match of_piece[j] {
            Some(i) if old[i].what == now[j] => (Change::Same, old[i].number, old[i].rev, old[i].spool),
            Some(i) => (Change::Changed, old[i].number, old[i].rev + 1, old[i].spool),
            None => {
                next += 1;
                (Change::New, next, 0, None)
            }
        };
        let row = Issued { number, run: p.run, s0: p.s0, s1: p.s1, spool, rev, withdrawn: false, what: now[j].clone() };
        out.push(Planned { change, row, piece: Some(j) });
    }
    for (i, o) in old.iter().enumerate() {
        if !o.withdrawn && !taken[i] {
            let row = Issued { withdrawn: true, ..o.clone() };
            out.push(Planned { change: Change::Withdrawn, row, piece: None });
        }
    }
    out.sort_by_key(|p| p.row.number);
    out
}

/// Gives each spool the number most of its pieces already carry, else one never used; a piece
/// that moves to another spool is a changed piece.
fn number_spools(plan: &mut [Planned], old: &[Issued], spools: &[Spool], mut last: i64) {
    let was = |number: i64| old.iter().find(|o| o.number == number).and_then(|o| o.spool);
    let mut of_piece = std::collections::HashMap::new();
    let mut taken = std::collections::HashSet::new();
    for s in spools {
        let mut votes = std::collections::BTreeMap::new();
        for p in plan.iter().filter(|p| p.piece.is_some_and(|i| s.pieces.contains(&i))) {
            if let Some(n) = was(p.row.number).filter(|n| !taken.contains(n)) {
                *votes.entry(n).or_insert(0) += 1;
            }
        }
        let number = votes.into_iter().max_by_key(|v| (v.1, -v.0)).map_or_else(
            || {
                last += 1;
                last
            },
            |v| v.0,
        );
        taken.insert(number);
        of_piece.extend(s.pieces.iter().map(|&i| (i, number)));
    }
    for p in plan {
        let Some(i) = p.piece else { continue };
        let spool = of_piece.get(&i).copied();
        if p.change != Change::New && spool != p.row.spool {
            if p.change == Change::Same {
                p.row.rev += 1;
            }
            p.change = Change::Changed;
        }
        p.row.spool = spool;
    }
}

fn read(db: &Connection) -> Result<Vec<Issued>, Error> {
    let mut st = db.prepare(
        "SELECT number,run,s0,s1,spool,rev,withdrawn,what FROM fab_piece ORDER BY number",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Issued {
            number: r.get(0)?,
            run: r.get(1)?,
            s0: r.get(2)?,
            s1: r.get(3)?,
            spool: r.get(4)?,
            rev: r.get(5)?,
            withdrawn: r.get(6)?,
            what: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl Model {
    /// Every number ever issued, withdrawn ones included.
    pub fn fab_issued(&self) -> Result<Vec<Issued>, Error> {
        read(&self.db)
    }

    /// The cut list of the model as it is and what issuing it would do; writes nothing.
    pub fn fab_preview(&self, rules: &Rules) -> Result<(CutList, Vec<Planned>), Error> {
        super::fab_store::check(rules)?;
        let list = cut_list(&self.fab_lines(None)?, rules);
        let old = read(&self.db)?;
        let mut plan = plan_issue(&old, &list.pieces);
        let last: i64 = self.db.query_row("SELECT ifnull(max(number),0) FROM fab_spool", [], |r| r.get(0))?;
        number_spools(&mut plan, &old, &list.spools, last);
        Ok((list, plan))
    }

    /// "Issue": stores the numbers of [`Self::fab_preview`] as one step to undo.
    pub fn fab_issue(&mut self, rules: &Rules) -> Result<(CutList, Vec<Planned>), Error> {
        let (list, plan) = self.fab_preview(rules)?;
        let stored = plan.clone();
        self.op("fab_issue", move |db| {
            let inv = Inv::default()
                .sql("DELETE FROM fab_piece", vec![])
                .restore_where(db, "fab_piece", "1=1", &[])?
                .sql("DELETE FROM fab_spool", vec![])
                .restore_where(db, "fab_spool", "1=1", &[])?;
            let mut spool = db.prepare("INSERT OR IGNORE INTO fab_spool(number,name) VALUES (?1,'S'||?1)")?;
            for n in stored.iter().filter_map(|p| p.row.spool) {
                spool.execute([n])?;
            }
            let mut st = db.prepare(
                "INSERT INTO fab_piece(number,run,s0,s1,spool,rev,withdrawn,what) VALUES (?1,?2,?3,?4,?5,?6,?7,?8) \
                 ON CONFLICT(number) DO UPDATE SET run=?2,s0=?3,s1=?4,spool=?5,rev=?6,withdrawn=?7,what=?8",
            )?;
            for p in &stored {
                let r = &p.row;
                st.execute(params![r.number, r.run, r.s0, r.s1, r.spool, r.rev, r.withdrawn, r.what])?;
            }
            Ok(((), 0, inv))
        })?;
        Ok((list, plan))
    }
}

#[cfg(test)]
#[path = "fab_issue_tests.rs"]
mod tests;
