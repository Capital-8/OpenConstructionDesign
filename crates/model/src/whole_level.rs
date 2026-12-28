// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! When a whole storey moves. What is drawn over a storey and is no element of its own follows
//! only then: a move of some walls leaves it in place.

use std::collections::HashSet;

use rusqlite::Connection;

use crate::{Error, Target};

/// Elements on the faces and floors of the forms in `ts`, as (kind, id): the forms take them along.
/// A pinned one stays, and so does one that lost its face.
pub(crate) fn carried(db: &Connection, ts: &[Target]) -> Result<HashSet<(String, i64)>, Error> {
    let forms: Vec<i64> = ts.iter().filter_map(|t| if let Target::Mass(i) = t { Some(*i) } else { None }).collect();
    let mut out = HashSet::new();
    if forms.is_empty() {
        return Ok(out);
    }
    let mut st = db.prepare_cached("SELECT kind,ref FROM mass_host WHERE mass=?1 AND orphan=0")?;
    for form in crate::mass::bool_link::moved_with(db, &forms)? {
        let rows: Vec<(String, i64)> =
            st.query_map([form], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        for (kind, id) in rows {
            if !crate::groups::is_pinned_in(db, &kind, id)? {
                out.insert((kind, id));
            }
        }
    }
    Ok(out)
}

/// True when `ts` holds every wall, curtain wall, column and slab of `level`, and these are a
/// building rather than a loose part: a slab, or three walls. What hangs on a form in `ts` counts
/// as held.
pub(crate) fn moves(db: &Connection, ts: &[Target], level: i64) -> Result<bool, Error> {
    let of = |f: fn(&Target) -> Option<i64>| ts.iter().filter_map(f).collect::<HashSet<i64>>();
    let picked = [
        ("wall", of(|t| if let Target::Wall(i) = t { Some(*i) } else { None })),
        ("curtain_wall", of(|t| if let Target::Curtain(i) = t { Some(*i) } else { None })),
        ("slab", of(|t| if let Target::Slab(i) = t { Some(*i) } else { None })),
        ("col", of(|t| if let Target::Column(i) = t { Some(*i) } else { None })),
    ];
    let hosted = carried(db, ts)?;
    let (mut walls, mut slabs) = (0, 0);
    for (table, ids) in &picked {
        let mut st = db.prepare_cached(&format!("SELECT id FROM {table} WHERE level=?1"))?;
        let mut rows = st.query([level])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            if !ids.contains(&id) && !hosted.contains(&(table.to_string(), id)) {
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
