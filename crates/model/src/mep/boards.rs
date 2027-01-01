// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The boards of a project: load and phases of each, places taken and spare, and which board
//! feeds which. A fed board is a device of a circuit of the one above; its load is what it feeds.

use ddc_geom::mep::Domain;
use rusqlite::{params, Connection, OptionalExtension};

use super::{CircuitDevice, CircuitKind, CircuitSpec};
use crate::ops::Inv;
use crate::{Error, Model};

/// `meta` key of the number of pole places a board has, as the user typed it.
const PLACES_KEY: &str = "elec_board_places:";
const MAX_PLACES: u32 = 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct BoardRow {
    pub id: i64,
    pub name: String,
    pub circuits: usize,
    /// Pole places taken: a one-pole circuit takes one, a three-pole circuit three.
    pub taken: u32,
    /// Places the board has; `None` until typed.
    pub places: Option<u32>,
    /// W, with everything downstream.
    pub load: f64,
    /// Current per phase L1..L3, A.
    pub phases: [f64; 3],
    /// (board above, its way number).
    pub fed_by: Option<(i64, u32)>,
}

impl BoardRow {
    /// Places left; below zero when the board is over-filled.
    pub fn spare(&self) -> Option<i64> {
        self.places.map(|p| i64::from(p) - i64::from(self.taken))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Boards {
    pub rows: Vec<BoardRow>,
    /// W of the boards nothing feeds, so a fed board is counted once.
    pub total: f64,
}

/// Places typed for a deleted board go in the same entry: a component that reuses its id
/// starts with none.
pub(super) fn prune_places(db: &Connection) -> Result<Inv, Error> {
    let stale: Vec<(String, rusqlite::types::Value)> = db
        .prepare_cached(
            "SELECT key, value FROM meta WHERE key LIKE ?1 || '%' \
             AND CAST(substr(key, length(?1) + 1) AS INTEGER) NOT IN (SELECT id FROM comp)",
        )?
        .query_map([PLACES_KEY], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut inv = Inv::default();
    for (key, was) in stale {
        db.execute("DELETE FROM meta WHERE key=?1", [&key])?;
        inv = inv.meta(&key, Some(was));
    }
    Ok(inv)
}

impl Model {
    /// Load of one connector as the family has it; a board that feeds circuits takes their sum.
    pub(super) fn own_load(&self, comp: i64, connector: &str, seen: &mut Vec<i64>) -> Result<f64, Error> {
        // a loop can only come from a file; it is counted once
        if seen.contains(&comp) {
            return Ok(0.0);
        }
        let feeds: bool = self
            .db
            .prepare_cached("SELECT 1 FROM elec_circuit WHERE panel=?1 LIMIT 1")?
            .exists([comp])?;
        if !feeds {
            return self.mep_port_flow(comp, connector);
        }
        seen.push(comp);
        let mut sum = 0.0;
        for c in self.circuits(Some(comp))? {
            for d in &c.spec.devices {
                sum += match d.load {
                    Some(l) => l,
                    None => self.own_load(d.comp, &d.connector, seen)?,
                };
            }
        }
        seen.pop();
        Ok(sum)
    }

    pub fn board_places(&self, panel: i64) -> Result<Option<u32>, Error> {
        let v: Option<i64> = self
            .db
            .query_row("SELECT CAST(value AS INTEGER) FROM meta WHERE key=?1", [format!("{PLACES_KEY}{panel}")], |r| r.get(0))
            .optional()?;
        Ok(v.and_then(|v| u32::try_from(v).ok()).filter(|&v| v > 0))
    }

    /// Types how many pole places a board has; `None` forgets it. One undo step.
    pub fn set_board_places(&mut self, panel: i64, places: Option<u32>) -> Result<(), Error> {
        self.need_board(panel)?;
        if places.is_some_and(|p| p == 0 || p > MAX_PLACES) {
            return Err(Error::Invalid("mep.err.board_places".into()));
        }
        self.set_meta_number("elec_board_places", format!("{PLACES_KEY}{panel}"), places.map(i64::from))
    }

    /// A number under a `meta` key, one undo step; `None` removes the key.
    pub(super) fn set_meta_number(&mut self, kind: &str, key: String, v: Option<i64>) -> Result<(), Error> {
        self.op(kind, |db| {
            let was: Option<rusqlite::types::Value> =
                db.query_row("SELECT value FROM meta WHERE key=?1", [&key], |r| r.get(0)).optional()?;
            match v {
                Some(v) => db.execute(
                    "INSERT INTO meta(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    params![key, v],
                )?,
                None => db.execute("DELETE FROM meta WHERE key=?1", [&key])?,
            };
            Ok(((), 0, Inv::default().meta(&key, was)))
        })
    }

    /// The board above `child` and the circuit that feeds it.
    fn feeder_of(&self, child: i64) -> Result<Option<(i64, i64, u32)>, Error> {
        Ok(self
            .db
            .prepare_cached(
                "SELECT c.panel, c.id, c.number FROM elec_circuit_dev d JOIN elec_circuit c ON c.id=d.circuit \
                 WHERE d.comp=?1 ORDER BY c.id LIMIT 1",
            )?
            .query_row([child], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u32)))
            .optional()?)
    }

    /// (board above, its way number) of a fed board.
    pub(super) fn boards_above(&self, child: i64) -> Result<Option<(i64, u32)>, Error> {
        Ok(self.feeder_of(child)?.map(|(p, _, way)| (p, way)))
    }

    /// Whether `above` is `board` or feeds it through any number of boards.
    fn is_above(&self, above: i64, board: i64) -> Result<bool, Error> {
        let (mut at, mut seen) = (board, vec![]);
        loop {
            if at == above {
                return Ok(true);
            }
            seen.push(at);
            match self.feeder_of(at)? {
                Some((p, ..)) if !seen.contains(&p) => at = p,
                _ => return Ok(false),
            }
        }
    }

    /// Takes `child` off the circuit that feeds it; a circuit left without devices goes too.
    fn drop_feed(&mut self, child: i64) -> Result<(), Error> {
        let Some((panel, id, _)) = self.feeder_of(child)? else {
            return Ok(());
        };
        let Some(c) = self.circuits(Some(panel))?.into_iter().find(|c| c.id == id) else {
            return Ok(());
        };
        let mut s = c.spec;
        s.devices.retain(|d| d.comp != child);
        if s.devices.is_empty() {
            return self.delete_circuit(id);
        }
        self.op("elec_board_unfeed", |db| Ok(((), id, super::circuit::rewrite_circuit(db, id, &s)?)))
    }

    fn need_board(&self, comp: i64) -> Result<(), Error> {
        if self.distribution_boards()?.iter().any(|b| b.0 == comp) {
            return Ok(());
        }
        Err(Error::Invalid("mep.err.sld_no_board".into()))
    }

    /// `child` is fed from `parent` by a three-pole circuit of its own; `None` feeds it from
    /// nowhere. A board cannot feed one that feeds it. A feeder circuit of its own moves with its
    /// name, breaker and cable. One undo step.
    pub fn feed_board(&mut self, child: i64, parent: Option<i64>) -> Result<(), Error> {
        self.need_board(child)?;
        let Some(parent) = parent else {
            return self.compound("elec_board_feed", |m| m.drop_feed(child));
        };
        self.need_board(parent)?;
        if self.is_above(child, parent)? {
            return Err(Error::Invalid("mep.err.board_loop".into()));
        }
        if self.feeder_of(child)?.is_some_and(|f| f.0 == parent) {
            return Ok(());
        }
        let ports = self.component_ports(Some(child))?;
        let Some(port) = ports.iter().find(|p| matches!(p.domain, Domain::Conduit | Domain::CableTray)) else {
            return Err(Error::Invalid("mep.err.board_no_power".into()));
        };
        let device = CircuitDevice { comp: child, connector: port.name.clone(), load: None };
        let mut spec = CircuitSpec::new(parent, CircuitKind::Power, vec![device]);
        (spec.poles, spec.voltage) = (3, 400.0);
        if let Some(b) = self.distribution_boards()?.into_iter().find(|b| b.0 == child) {
            spec.name = format!("{} #{child}", b.1);
        }
        if let Some((old, id, _)) = self.feeder_of(child)? {
            let alone = self
                .circuits(Some(old))?
                .into_iter()
                .find(|c| c.id == id && c.spec.devices.len() == 1);
            if let Some(c) = alone {
                let devices = std::mem::take(&mut spec.devices);
                spec = CircuitSpec { panel: parent, number: spec.number, system: None, devices, ..c.spec };
            }
        }
        self.compound("elec_board_feed", |m| {
            m.drop_feed(child)?;
            m.add_circuit(&spec).map(|_| ())
        })
    }

    /// Every board with its sums.
    pub fn boards(&self) -> Result<Boards, Error> {
        let mut out = Boards::default();
        for (id, name) in self.distribution_boards()? {
            let s = self.panel_schedule(id)?;
            let fed_by = self.boards_above(id)?;
            if fed_by.is_none() {
                out.total += s.load;
            }
            out.rows.push(BoardRow {
                id,
                name,
                circuits: s.rows.len(),
                taken: s.rows.iter().map(|r| r.poles).sum(),
                places: self.board_places(id)?,
                load: s.load,
                phases: s.phases,
                fed_by,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "boards_tests.rs"]
mod tests;
