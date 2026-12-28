// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! When a whole storey moves. What is drawn over a storey and is no element of its own follows
//! only then: a move of some walls leaves it in place.

use std::collections::HashSet;

use rusqlite::Connection;

use crate::{Error, Target};

/// True when `ts` holds every wall, curtain wall, column and slab of `level`, and these are a
/// building rather than a loose part: a slab, or three walls.
pub(crate) fn moves(db: &Connection, ts: &[Target], level: i64) -> Result<bool, Error> {
    let of = |f: fn(&Target) -> Option<i64>| ts.iter().filter_map(f).collect::<HashSet<i64>>();
    let picked = [
        ("wall", of(|t| if let Target::Wall(i) = t { Some(*i) } else { None })),
        ("curtain_wall", of(|t| if let Target::Curtain(i) = t { Some(*i) } else { None })),
        ("slab", of(|t| if let Target::Slab(i) = t { Some(*i) } else { None })),
        ("col", of(|t| if let Target::Column(i) = t { Some(*i) } else { None })),
    ];
    let (mut walls, mut slabs) = (0, 0);
    for (table, ids) in &picked {
        let mut st = db.prepare_cached(&format!("SELECT id FROM {table} WHERE level=?1"))?;
        let mut rows = st.query([level])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            if !ids.contains(&id) {
                return Ok(false);
            }
            match *table {
                "slab" => slabs += 1,
                "col" => {}
                _ => walls += 1,
            }
        }
    }
    Ok(slabs > 0 || walls > 2)
}
