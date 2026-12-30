// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What a wall measures from its start: sweeps, the edited profile, end settings, dimensions.
//! Splitting, trimming, stretching, flipping and mirroring keep each of these where it was.

use crate::annot::{parse_ref, refs_text, DimRef};
use crate::ops::Inv;
use crate::sketch::{parse_profile, profile_text};
use crate::wall_edit::has_table;
use crate::Error;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;

const EPS: f64 = 1e-6;

/// Axis length of a wall, along the arc for an arc one.
pub(crate) fn length(db: &Connection, wall: i64) -> Result<f64, Error> {
    let (ax, ay, bx, by, bulge): (f64, f64, f64, f64, f64) = db.query_row(
        "SELECT ax,ay,bx,by,bulge FROM wall WHERE id=?1",
        [wall],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    Ok(ddc_geom::arc::axis_length(
        ddc_geom::v2(ax, ay),
        ddc_geom::v2(bx, by),
        bulge,
    ))
}

fn profile(
    db: &Connection,
    wall: i64,
) -> Result<Option<ddc_geom::sketch::ElevationProfile>, Error> {
    if !has_table(db, "wall_profile")? {
        return Ok(None);
    }
    let text: Option<String> = db
        .query_row("SELECT data FROM wall_profile WHERE wall=?1", [wall], |r| {
            r.get(0)
        })
        .optional()?;
    text.map(|t| parse_profile(&t)).transpose()
}

fn put_profile(
    db: &Connection,
    wall: i64,
    p: &ddc_geom::sketch::ElevationProfile,
) -> Result<(), Error> {
    db.execute(
        "UPDATE wall_profile SET data=?2 WHERE wall=?1",
        params![wall, profile_text(p)],
    )?;
    Ok(())
}

/// The start of `wall` moved `shift` along the old axis and its length went `old` -> `new`: sweeps
/// and the profile stay where they stand, what reached an end still reaches it. The caller has
/// saved `wall_sweep` and `wall_profile` of the wall for undo.
pub(crate) fn stretch(
    db: &Connection,
    wall: i64,
    shift: f64,
    old: f64,
    new: f64,
) -> Result<(), Error> {
    if shift.abs() <= EPS && (new - old).abs() <= EPS {
        return Ok(());
    }
    let at = |u: f64| match u {
        u if u <= EPS => u,
        u if u >= old - EPS => new + (u - old),
        u => (u - shift).clamp(0.0, new),
    };
    if has_table(db, "wall_sweep")? {
        let runs: Vec<(i64, f64, f64)> = db
            .prepare("SELECT id,s0,s1 FROM wall_sweep WHERE wall=?1 ORDER BY id")?
            .query_map([wall], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        for (id, s0, s1) in runs {
            let (n0, n1) = (at(s0), at(s1));
            if n1 - n0 > EPS {
                db.execute(
                    "UPDATE wall_sweep SET s0=?2, s1=?3 WHERE id=?1",
                    params![id, n0, n1],
                )?;
            } else {
                db.execute("DELETE FROM wall_sweep WHERE id=?1", [id])?;
            }
        }
    }
    if let Some(mut p) = profile(db, wall)? {
        p.outer
            .iter_mut()
            .chain(p.holes.iter_mut().flatten())
            .for_each(|q| q.0 = at(q.0));
        put_profile(db, wall, &p)?;
    }
    Ok(())
}

/// The profile of a wall that now runs the other way, `len` long.
pub(crate) fn mirror_profile(db: &Connection, wall: i64, len: f64) -> Result<(), Error> {
    let Some(mut p) = profile(db, wall)? else {
        return Ok(());
    };
    for ring in std::iter::once(&mut p.outer).chain(p.holes.iter_mut()) {
        ring.iter_mut().for_each(|q| q.0 = len - q.0);
        ring.reverse();
    }
    put_profile(db, wall, &p)
}

/// The part of `ring` on one side of the vertical line `u = t`.
fn clip(ring: &[(f64, f64)], t: f64, left: bool) -> Vec<(f64, f64)> {
    let inside = |p: (f64, f64)| if left { p.0 <= t } else { p.0 >= t };
    let mut out: Vec<(f64, f64)> = vec![];
    for (k, &b) in ring.iter().enumerate() {
        let a = ring[(k + ring.len() - 1) % ring.len()];
        if inside(a) != inside(b) {
            out.push((t, a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0)));
        }
        if inside(b) {
            out.push(b);
        }
    }
    out.dedup_by(|a, b| (a.0 - b.0).abs() < EPS && (a.1 - b.1).abs() < EPS);
    if out.len() > 1
        && (out[0].0 - out[out.len() - 1].0).abs() < EPS
        && (out[0].1 - out[out.len() - 1].1).abs() < EPS
    {
        out.pop();
    }
    out
}

/// Profile elements running along `wall`, with their host lists.
pub(crate) fn sweeps_on(db: &Connection, wall: i64) -> Result<Vec<(i64, Vec<i64>)>, Error> {
    if !has_table(db, "sweep")? {
        return Ok(vec![]);
    }
    let rows: Vec<(i64, String)> = db
        .prepare("SELECT id,hosts FROM sweep WHERE host_kind='wall' ORDER BY id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, h)| Some((id, serde_json::from_str::<Vec<i64>>(&h).ok()?)))
        .filter(|(_, h)| h.contains(&wall))
        .collect())
}

/// Wall `wall` was cut at `t` into itself and `new`: the profile is cut with it and the settings
/// of the far end go to the new part. Returns the inverse.
pub(crate) fn split(
    db: &Connection,
    mut inv: Inv,
    wall: i64,
    new: i64,
    t: f64,
) -> Result<Inv, Error> {
    if let Some(p) = profile(db, wall)? {
        inv = inv.restore(db, "wall_profile", "wall", wall)?;
        let straddles = |h: &Vec<(f64, f64)>| {
            h.iter().any(|q| q.0 < t - EPS) && h.iter().any(|q| q.0 > t + EPS)
        };
        if p.holes.iter().any(straddles) {
            return Err(Error::Geom(format!(
                "wall {wall}: a hole of its profile straddles the split at {t}"
            )));
        }
        for (id, left) in [(wall, true), (new, false)] {
            let dx = if left { 0.0 } else { t };
            let outer: Vec<(f64, f64)> = clip(&p.outer, t, left)
                .iter()
                .map(|q| (q.0 - dx, q.1))
                .collect();
            let holes = p
                .holes
                .iter()
                .filter(|h| {
                    h.iter()
                        .all(|q| if left { q.0 <= t + EPS } else { q.0 >= t - EPS })
                })
                .map(|h| h.iter().map(|q| (q.0 - dx, q.1)).collect())
                .collect();
            let part = ddc_geom::sketch::ElevationProfile { outer, holes };
            if part.outer.len() < 3 {
                db.execute("DELETE FROM wall_profile WHERE wall=?1", [id])?;
            } else {
                db.execute(
                    "INSERT OR REPLACE INTO wall_profile(wall,data) VALUES (?1,?2)",
                    params![id, profile_text(&part)],
                )?;
            }
        }
        inv = inv.delete("wall_profile", "wall", new);
    }
    // cornices and reveals run along the new part too
    for (id, hosts) in sweeps_on(db, wall)? {
        inv = inv.restore(db, "sweep", "id", id)?;
        let mut hs = hosts;
        if let Some(k) = hs.iter().position(|h| *h == wall) {
            hs.insert(k + 1, new);
        }
        db.execute(
            "UPDATE sweep SET hosts=?2 WHERE id=?1",
            params![id, serde_json::to_string(&hs)?],
        )?;
    }
    if has_table(db, "wall_join")? {
        inv = inv.restore(db, "wall_join", "wall", wall)?;
        db.execute(
            "UPDATE wall_join SET wall=?2 WHERE wall=?1 AND end_=1",
            params![wall, new],
        )?;
        inv = inv.delete("wall_join", "wall", new);
    }
    Ok(inv)
}

/// Dimensions on walls that now run the other way: start and end, near and far edge change names,
/// so each stays on the same point. Returns the changed dimensions as (id, new refs).
pub(crate) fn turned_dims(
    db: &Connection,
    walls: &HashSet<i64>,
) -> Result<Vec<(i64, String)>, Error> {
    if walls.is_empty() || !has_table(db, "dim")? {
        return Ok(vec![]);
    }
    let dims: Vec<(i64, String)> = db
        .prepare("SELECT id,refs FROM dim WHERE kind<>'tag'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut out = vec![];
    for (id, refs) in dims {
        let mut rs: Vec<DimRef> = refs
            .split(';')
            .filter(|x| !x.is_empty())
            .filter_map(parse_ref)
            .collect();
        let mut hit = false;
        for r in &mut rs {
            let turn = match r {
                DimRef::WallEnd { wall, end, .. } | DimRef::AxisEnd { wall, end } => {
                    walls.contains(wall).then_some(end)
                }
                DimRef::OpeningEdge { opening, edge, .. } => {
                    let host: Option<i64> = db
                        .query_row("SELECT wall FROM opening WHERE id=?1", [*opening], |x| {
                            x.get(0)
                        })
                        .optional()?;
                    host.is_some_and(|w| walls.contains(&w)).then_some(edge)
                }
                _ => None,
            };
            if let Some(e) = turn {
                *e = 1 - *e;
                hit = true;
            }
        }
        if hit {
            out.push((id, refs_text(&rs)));
        }
    }
    Ok(out)
}
