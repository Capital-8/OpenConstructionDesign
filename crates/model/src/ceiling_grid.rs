// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Tile grid of a ceiling: module, start point and rotation in one property of the ceiling
//! ([`CEILING_GRID`]), laid out on its outline after shafts and openings are cut. Nothing but the
//! property is stored: tiles and lines follow the outline.

use ddc_geom::{poly, v2, V2};
use rusqlite::types::Value;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::ops::Inv;
use crate::{CeilingSpec, Error, Model};

/// Property of a ceiling holding its [`CeilingGrid`] (JSON).
pub const CEILING_GRID: &str = "DDC_Ceiling.Grid";

/// Smallest and largest tile side, m.
pub const MODULE: (f64, f64) = (0.05, 10.0);

/// Cells laid out at most; a finer grid on a larger ceiling is refused.
const MOST: usize = 100_000;

/// A strip this wide (m) is no tile and no cut: it is rounding.
const HAIR: f64 = 1e-4;

/// Tile grid: a line crossing at `origin`, module sides along `angle` and across it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CeilingGrid {
    pub module: (f64, f64),
    pub origin: (f64, f64),
    /// Direction of the first module side, degrees counter-clockwise from the x axis.
    pub angle: f64,
}

/// Where a new grid starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridStart {
    /// Centred: opposite edge tiles are equal and as wide as the module allows.
    Centre,
    /// The lower left corner of the outline's box, seen along the grid.
    Corner,
    At((f64, f64)),
}

/// Tiles of a laid out grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tiles {
    pub full: usize,
    /// Tiles cut at the edge, a hole or a column: each takes one whole tile.
    pub cut: usize,
    /// Area of the cut tiles as placed, m2.
    pub cut_area: f64,
    /// Joints between tiles, without the edge; model coordinates.
    pub lines: Vec<((f64, f64), (f64, f64))>,
}

impl Tiles {
    /// Length of all joints, m.
    pub fn line_length(&self) -> f64 {
        self.lines.iter().map(|(a, b)| (b.0 - a.0).hypot(b.1 - a.1)).sum()
    }
}

type Pieces = [(Vec<V2>, Vec<Vec<V2>>)];

impl CeilingGrid {
    pub fn check(&self) -> Result<(), Error> {
        let (x, y) = self.module;
        if !(MODULE.0..=MODULE.1).contains(&x) || !(MODULE.0..=MODULE.1).contains(&y) {
            return Err(Error::Invalid(format!("ceiling grid: a module side is {} to {} m", MODULE.0, MODULE.1)));
        }
        if ![self.origin.0, self.origin.1, self.angle].iter().all(|v| v.is_finite()) {
            return Err(Error::Invalid("ceiling grid: start point and rotation must be numbers".into()));
        }
        Ok(())
    }

    fn local(&self, p: V2) -> V2 {
        let (s, c) = self.angle.to_radians().sin_cos();
        let d = p - v2(self.origin.0, self.origin.1);
        v2(d.x * c + d.y * s, d.y * c - d.x * s)
    }

    fn world(&self, q: V2) -> (f64, f64) {
        let (s, c) = self.angle.to_radians().sin_cos();
        (self.origin.0 + q.x * c - q.y * s, self.origin.1 + q.x * s + q.y * c)
    }

    /// A grid of this module and angle started at `start` on the region `pieces`.
    pub(crate) fn started(self, pieces: &Pieces, start: GridStart) -> CeilingGrid {
        if let GridStart::At(p) = start {
            return CeilingGrid { origin: p, ..self };
        }
        let g = CeilingGrid { origin: (0.0, 0.0), ..self };
        let Some((lo, hi)) = bounds(&g.rings(pieces)) else { return self };
        let o = if start == GridStart::Corner {
            lo
        } else {
            v2(centred(lo.x, hi.x, self.module.0), centred(lo.y, hi.y, self.module.1))
        };
        CeilingGrid { origin: g.world(o), ..self }
    }

    /// Rings of every piece in grid coordinates, outer first.
    fn rings(&self, pieces: &Pieces) -> Vec<Vec<Vec<V2>>> {
        pieces
            .iter()
            .map(|(o, hs)| {
                std::iter::once(o)
                    .chain(hs)
                    .map(|r| r.iter().map(|p| self.local(*p)).collect())
                    .collect()
            })
            .collect()
    }

    /// Tiles on the region `pieces`; `None` when there would be more than can be laid out.
    pub(crate) fn lay(&self, pieces: &Pieces) -> Option<Tiles> {
        let rings = self.rings(pieces);
        let mut out = Tiles::default();
        let Some((lo, hi)) = bounds(&rings) else { return Some(out) };
        let (mx, my) = self.module;
        let range = |a: f64, b: f64, m: f64| (((a + HAIR) / m).floor(), ((b - HAIR) / m).ceil());
        let ((x0, x1), (y0, y1)) = (range(lo.x, hi.x, mx), range(lo.y, hi.y, my));
        if (x1 - x0).max(1.0) * (y1 - y0).max(1.0) > MOST as f64 {
            return None;
        }
        let (x0, x1, y0, y1) = (x0 as i64, x1 as i64, y0 as i64, y1 as i64);
        let (whole, sliver) = (mx * my, HAIR * mx.max(my));
        for i in x0..x1 {
            for j in y0..y1 {
                let a = v2(i as f64 * mx, j as f64 * my);
                let area = covered(&rings, a, v2(a.x + mx, a.y + my));
                if area >= whole - sliver {
                    out.full += 1;
                } else if area > sliver {
                    out.cut += 1;
                    out.cut_area += area;
                }
            }
        }
        for i in x0 + 1..x1 {
            let x = i as f64 * mx;
            self.joints(&rings, v2(x, lo.y), v2(x, hi.y), &mut out.lines);
        }
        for j in y0 + 1..y1 {
            let y = j as f64 * my;
            self.joints(&rings, v2(lo.x, y), v2(hi.x, y), &mut out.lines);
        }
        Some(out)
    }

    /// Parts of the grid line `a`-`b` with ceiling on both sides.
    fn joints(&self, pieces: &[Vec<Vec<V2>>], a: V2, b: V2, out: &mut Vec<((f64, f64), (f64, f64))>) {
        let d = b - a;
        let len = d.len();
        if len < HAIR {
            return;
        }
        let u = d * (1.0 / len);
        let side = v2(-u.y, u.x) * HAIR;
        for rings in pieces {
            let mut ts = poly::crossings(a, b, rings);
            // an outline edge along the line ends the joint at its corners
            for p in rings.iter().flatten() {
                let off = (*p - a).dot(side) / HAIR;
                let t = (*p - a).dot(u) / len;
                if off.abs() <= HAIR && (0.0..=1.0).contains(&t) {
                    ts.push(t);
                }
            }
            ts.sort_by(f64::total_cmp);
            let mut run: Option<(f64, f64)> = None;
            let mut put = |r: Option<(f64, f64)>| {
                if let Some((s, e)) = r.filter(|r| (r.1 - r.0) * len > HAIR) {
                    out.push((self.world(a + d * s), self.world(a + d * e)));
                }
            };
            for w in ts.windows(2).filter(|w| (w[1] - w[0]) * len > 1e-9) {
                let m = a + d * ((w[0] + w[1]) * 0.5);
                if !(poly::contains(rings, m + side) && poly::contains(rings, m - side)) {
                    put(run.take());
                    continue;
                }
                run = Some((run.map_or(w[0], |r| r.0), w[1]));
            }
            put(run);
        }
    }
}

/// Start of the centred grid between `lo` and `hi`: a joint or a tile in the middle, whichever
/// leaves the wider edge tile.
fn centred(lo: f64, hi: f64, m: f64) -> f64 {
    let (half, mid) = ((hi - lo) / 2.0, (lo + hi) / 2.0);
    let edge = |w: f64| {
        let r = w.rem_euclid(m);
        if r < HAIR || m - r < HAIR { m } else { r }
    };
    if half <= m / 2.0 + HAIR || edge(half - m / 2.0) > edge(half) + HAIR {
        mid + m / 2.0
    } else {
        mid
    }
}

fn bounds(pieces: &[Vec<Vec<V2>>]) -> Option<(V2, V2)> {
    let mut b: Option<(V2, V2)> = None;
    for p in pieces.iter().filter_map(|r| r.first()).flatten() {
        let (lo, hi) = b.unwrap_or((*p, *p));
        b = Some((v2(lo.x.min(p.x), lo.y.min(p.y)), v2(hi.x.max(p.x), hi.y.max(p.y))));
    }
    b
}

/// Area of the region inside the box `a`-`b`.
fn covered(pieces: &[Vec<Vec<V2>>], a: V2, b: V2) -> f64 {
    let cell = [a, v2(b.x, a.y), b, v2(a.x, b.y)];
    let mut sum = 0.0;
    for rings in pieces {
        let touched = rings.iter().any(|r| {
            (0..r.len()).any(|i| {
                let (p, q) = (r[i], r[(i + 1) % r.len()]);
                p.x.min(q.x) < b.x && p.x.max(q.x) > a.x && p.y.min(q.y) < b.y && p.y.max(q.y) > a.y
            })
        });
        if !touched {
            if poly::contains(rings, (a + b) * 0.5) {
                sum += (b.x - a.x) * (b.y - a.y);
            }
            continue;
        }
        for (k, r) in rings.iter().enumerate() {
            let s = poly::area(&poly::clip_convex(r, &cell)).abs();
            sum += if k == 0 { s } else { -s };
        }
    }
    sum
}

fn read(db: &Connection, id: i64) -> Result<Option<CeilingGrid>, Error> {
    let t: Option<Value> = db
        .prepare_cached("SELECT value FROM prop WHERE kind='ceiling' AND ref=?1 AND key=?2")?
        .query_row(params![id, CEILING_GRID], |r| r.get(0))
        .optional()?;
    // an unreadable value is no grid: the ceiling itself still opens
    Ok(match t {
        Some(Value::Text(t)) => serde_json::from_str::<CeilingGrid>(&t).ok().filter(|g| g.check().is_ok()),
        _ => None,
    })
}

/// The grid of a moved, turned or mirrored ceiling; `p`, `dir`: images of a point and a direction.
pub(crate) fn transform(
    db: &Connection,
    id: i64,
    p: impl Fn((f64, f64)) -> (f64, f64),
    dir: impl Fn((f64, f64)) -> (f64, f64),
) -> Result<(), Error> {
    let Some(g) = read(db, id)? else { return Ok(()) };
    let (s, c) = g.angle.to_radians().sin_cos();
    let d = dir((c, s));
    let turned = (d.0 * s - d.1 * c).abs() > 1e-12 || d.0 * c + d.1 * s < 0.0;
    let angle = if turned { d.1.atan2(d.0).to_degrees() } else { g.angle };
    let g = CeilingGrid { origin: p(g.origin), angle, ..g };
    db.execute(
        "UPDATE prop SET value=?3 WHERE kind='ceiling' AND ref=?1 AND key=?2",
        params![id, CEILING_GRID, serde_json::to_string(&g)?],
    )?;
    Ok(())
}

/// The stored grid `text` moved by `dx`, `dy`; None when it is unreadable or stays in place.
pub(crate) fn shifted(text: &str, dx: f64, dy: f64) -> Option<String> {
    if dx == 0.0 && dy == 0.0 {
        return None;
    }
    let g = serde_json::from_str::<CeilingGrid>(text).ok()?;
    serde_json::to_string(&CeilingGrid { origin: (g.origin.0 + dx, g.origin.1 + dy), ..g }).ok()
}

type Rings = [Vec<(f64, f64)>];

/// A move, turn or mirror by the images of an edge: start, direction, normal before and after.
struct Rigid([V2; 3], [V2; 3]);

impl Rigid {
    fn v(&self, d: V2) -> V2 {
        self.1[1] * d.dot(self.0[1]) + self.1[2] * d.dot(self.0[2])
    }

    fn p(&self, p: V2) -> V2 {
        self.1[0] + self.v(p - self.0[0])
    }

    /// The motion that takes the outline `a` to `b` point by point; None: another shape, or no motion.
    fn between(a: &Rings, b: &Rings) -> Option<Rigid> {
        if a.len() != b.len() || a.iter().zip(b).any(|(x, y)| x.len() != y.len()) {
            return None;
        }
        let pairs: Vec<(V2, V2)> =
            a.iter().flatten().zip(b.iter().flatten()).map(|(p, q)| (v2(p.0, p.1), v2(q.0, q.1))).collect();
        if pairs.iter().all(|(p, q)| (*p - *q).len() < 1e-9) {
            return None;
        }
        let (a0, b0) = *pairs.first()?;
        let far = pairs.iter().max_by(|x, y| (x.0 - a0).len().total_cmp(&(y.0 - a0).len()))?;
        let (da, db) = (far.0 - a0, far.1 - b0);
        if da.len() < 1e-6 || db.len() < 1e-6 {
            return None;
        }
        let (u, w) = (da * (1.0 / da.len()), db * (1.0 / db.len()));
        [1.0, -1.0].into_iter().find_map(|side| {
            let r = Rigid([a0, u, v2(-u.y, u.x)], [b0, w, v2(-w.y, w.x) * side]);
            pairs.iter().all(|(p, q)| (r.p(*p) - *q).len() < 1e-6).then_some(r)
        })
    }
}

/// The grid of ceiling `from` for ceiling `id`, itself or its copy, whose outline goes from `was`
/// to `now`: it follows a moved, turned or mirrored outline and stays under one of another shape.
pub(crate) fn follow(db: &Connection, mut inv: Inv, from: i64, id: i64, was: &Rings, now: &Rings) -> Result<Inv, Error> {
    let Some(g) = read(db, from)? else { return Ok(inv) };
    let by = Rigid::between(was, now);
    if from == id && by.is_none() {
        return Ok(inv);
    }
    inv = inv.then(crate::imported::prop_restore(db, "ceiling", id, CEILING_GRID)?);
    put(db, id, &g)?;
    if let Some(r) = by {
        let xy = |v: V2| (v.x, v.y);
        transform(db, id, |p| xy(r.p(v2(p.0, p.1))), |d| xy(r.v(v2(d.0, d.1))))?;
    }
    Ok(inv)
}

fn put(db: &Connection, id: i64, g: &CeilingGrid) -> Result<(), Error> {
    db.execute("DELETE FROM prop WHERE kind='ceiling' AND ref=?1 AND key=?2", params![id, CEILING_GRID])?;
    db.execute(
        "INSERT INTO prop(kind,ref,key,value,unit) VALUES ('ceiling',?1,?2,?3,'')",
        params![id, CEILING_GRID, serde_json::to_string(g)?],
    )?;
    Ok(())
}

/// Ceiling `id` less the columns that pass its height; None when none does. A column that would
/// part the ceiling in two stays in it.
fn off_columns(db: &Connection, id: i64) -> Result<Option<CeilingSpec>, Error> {
    let xy = |r: &[V2]| r.iter().map(|p| (p.x, p.y)).collect::<Vec<_>>();
    let mut rings: Vec<Vec<V2>> = crate::shafts::ceiling_rings(db, id)?
        .iter()
        .map(|r| r.iter().map(|p| v2(p.0, p.1)).collect())
        .collect();
    let Some((lo, hi)) = bounds(std::slice::from_ref(&rings)) else { return Ok(None) };
    let z = crate::shafts::ceiling_z(db, id)?.0;
    let (level, slab_type, height) = db.query_row("SELECT level, stype, height FROM ceiling WHERE id=?1", [id], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    let spec = |rings: &[Vec<V2>]| CeilingSpec {
        level,
        slab_type,
        height,
        outer: xy(&rings[0]),
        holes: rings[1..].iter().map(|r| xy(r)).collect(),
    };
    let net = |rings: &[Vec<V2>]| {
        let a = |r: &Vec<V2>| poly::area(r).abs();
        rings.split_first().map_or(0.0, |(o, hs)| a(o) - hs.iter().map(a).sum::<f64>())
    };
    // no section reaches further from its column's point than this, m
    const REACH: f64 = 5.0;
    let near: Vec<i64> = db
        .prepare("SELECT id FROM col WHERE x BETWEEN ?1 AND ?2 AND y BETWEEN ?3 AND ?4 ORDER BY id")?
        .query_map(params![lo.x - REACH, hi.x + REACH, lo.y - REACH, hi.y + REACH], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut cut = false;
    for c in near {
        let Some((foot, z0, z1)) = crate::structure::column_section(db, c)? else { continue };
        if z0 >= z || z1 <= z || foot.len() < 3 {
            continue;
        }
        let Some(parts) = poly::subtract(&rings, &[foot]) else { continue };
        let mut parts: Vec<Vec<Vec<V2>>> =
            parts.into_iter().map(|(o, hs)| std::iter::once(o).chain(hs).collect()).collect();
        parts.retain(|p| net(p) > 1e-4);
        let [part] = &parts[..] else { continue };
        if net(&rings) - net(part) > 1e-4 && crate::shafts::check_ceiling(db, &spec(part), Some(id)).is_ok() {
            rings = part.clone();
            cut = true;
        }
    }
    Ok(cut.then(|| spec(&rings)))
}

impl Model {
    /// Tile grid of a ceiling, if it has one.
    pub fn ceiling_grid(&self, id: i64) -> Result<Option<CeilingGrid>, Error> {
        read(&self.db, id)
    }

    /// `g` started at `start` on ceiling `id`.
    pub fn ceiling_grid_start(&self, id: i64, g: CeilingGrid, start: GridStart) -> Result<CeilingGrid, Error> {
        g.check()?;
        Ok(crate::cuts::ceiling_cut(&self.db, id)?.map_or(g, |c| g.started(&c.pieces, start)))
    }

    /// Sets or removes the tile grid of ceiling `id`: one undo step. A first grid also cuts the
    /// columns that pass the ceiling out of its outline.
    pub fn set_ceiling_grid(&mut self, id: i64, g: Option<&CeilingGrid>) -> Result<(), Error> {
        let Some(cut) = crate::cuts::ceiling_cut(&self.db, id)? else {
            return Err(Error::Invalid(format!("no such ceiling {id}")));
        };
        let text = match g {
            Some(g) => {
                g.check()?;
                if g.lay(&cut.pieces).is_none() {
                    return Err(Error::Invalid(format!("ceiling grid: more than {MOST} tiles, take a larger module")));
                }
                Some(serde_json::to_string(g)?)
            }
            None => None,
        };
        if let (Some(g), None) = (g, read(&self.db, id)?) {
            if let Some(s) = off_columns(&self.db, id)? {
                return self.op("ceiling_edit", |db| {
                    let inv = Inv::default()
                        .delete("ceiling_vertex", "ceiling", id)
                        .restore(db, "ceiling", "id", id)?
                        .restore(db, "ceiling_vertex", "ceiling", id)?
                        .then(crate::imported::prop_restore(db, "ceiling", id, CEILING_GRID)?);
                    crate::shafts::write_ceiling(db, &s, Some(id))?;
                    put(db, id, g)?;
                    Ok(((), id, inv))
                });
            }
        }
        self.set_prop("ceiling", id, CEILING_GRID, text.map(|t| (Value::Text(t), "")))
    }

    /// Tiles of ceiling `id`; `None` without a grid.
    pub fn ceiling_tiles(&self, id: i64) -> Result<Option<Tiles>, Error> {
        self.read_cached("ceiling_tiles", id, 0, || {
            let Some(g) = read(&self.db, id)? else { return Ok(None) };
            Ok(crate::cuts::ceiling_cut(&self.db, id)?.and_then(|c| g.lay(&c.pieces)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LayerSpec, Target};

    type Ring = Vec<(f64, f64)>;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Ring {
        vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    fn hung(outer: Ring, holes: Vec<Ring>) -> (Model, i64) {
        let mut m = Model::open(":memory:").unwrap();
        let layer = LayerSpec { material: "Mineral board".into(), thickness: 0.02 };
        let slab_type = m.add_slab_type("ceiling", &[layer]).unwrap();
        let level = m.add_level("L0", 0.0).unwrap();
        let id = m.add_ceiling(&CeilingSpec { level, slab_type, height: 2.7, outer, holes }).unwrap();
        (m, id)
    }

    const TILE: CeilingGrid = CeilingGrid { module: (0.6, 0.6), origin: (0.0, 0.0), angle: 0.0 };

    fn lay(m: &mut Model, id: i64, g: CeilingGrid, start: GridStart) -> Tiles {
        let g = m.ceiling_grid_start(id, g, start).unwrap();
        m.set_ceiling_grid(id, Some(&g)).unwrap();
        m.ceiling_tiles(id).unwrap().unwrap()
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    }

    #[test]
    fn a_centred_grid_leaves_equal_edge_tiles() {
        // 5.6 x 3.6 m. Along 5.6: a joint in the middle leaves 2.8 - 4 x 0.6 = 0.4 at each end, a
        // tile in the middle 2.8 - 0.3 - 4 x 0.6 = 0.1, so the joint: 8 whole and 2 cut. Along
        // 3.6: 6 whole. Whole 8 x 6 = 48, cut 2 x 6 = 12 of 0.4 x 0.6.
        let (mut m, id) = hung(rect(0.1, 0.1, 5.7, 3.7), vec![]);
        let t = lay(&mut m, id, TILE, GridStart::Centre);
        assert_eq!((t.full, t.cut), (48, 12));
        near(t.cut_area, 12.0 * 0.4 * 0.6);
        near(t.cut_area + 48.0 * 0.36, 5.6 * 3.6);
        // joints: 9 across of 3.6 m and 5 along of 5.6 m
        near(t.line_length(), 9.0 * 3.6 + 5.0 * 5.6);
        near(m.ceiling_grid(id).unwrap().unwrap().origin.0, 2.9);
    }

    #[test]
    fn a_tile_in_the_middle_where_its_edge_is_wider() {
        // 3.8 m: a joint leaves 1.9 - 3 x 0.6 = 0.1, a tile 1.6 - 2 x 0.6 = 0.4: 5 whole, 2 cut
        let (mut m, id) = hung(rect(0.0, 0.0, 3.8, 0.6), vec![]);
        let t = lay(&mut m, id, TILE, GridStart::Centre);
        assert_eq!((t.full, t.cut), (5, 2));
        near(t.cut_area, 2.0 * 0.4 * 0.6);
        // narrower than a tile: one cut tile, not two halves
        let (mut m, id) = hung(rect(0.0, 0.0, 0.5, 0.6), vec![]);
        let t = lay(&mut m, id, TILE, GridStart::Centre);
        assert_eq!((t.full, t.cut, t.lines.len()), (0, 1, 0));
    }

    #[test]
    fn a_grid_from_the_corner_of_a_room_with_a_niche() {
        // 3.0 x 2.4 with a niche 1.2 wide and 0.3 deep above x 0.6..1.8: 5 x 4 whole and 2 halves
        let outer = vec![(0.0, 0.0), (3.0, 0.0), (3.0, 2.4), (1.8, 2.4), (1.8, 2.7), (0.6, 2.7), (0.6, 2.4), (0.0, 2.4)];
        let (mut m, id) = hung(outer, vec![]);
        let t = lay(&mut m, id, TILE, GridStart::Corner);
        assert_eq!((t.full, t.cut), (20, 2));
        near(t.cut_area, 1.2 * 0.3);
        // 4 upright joints of 2.4, the one inside the niche 0.3 longer; 3 level ones of 3.0 and
        // the line y = 2.4, which is a joint only where the niche opens
        near(t.line_length(), 4.0 * 2.4 + 0.3 + 3.0 * 3.0 + 1.2);
    }

    #[test]
    fn a_column_cuts_the_tiles_around_it() {
        // 3.0 x 3.0 from the corner: 25 tiles. A 0.4 x 0.4 column centred on the joint crossing
        // (1.2, 1.2) takes 0.2 x 0.2 of four of them.
        let (mut m, id) = hung(rect(0.0, 0.0, 3.0, 3.0), vec![rect(1.0, 1.0, 1.4, 1.4)]);
        let t = lay(&mut m, id, TILE, GridStart::Corner);
        assert_eq!((t.full, t.cut), (21, 4));
        near(t.cut_area, 4.0 * (0.36 - 0.04));
        near(t.line_length(), 8.0 * 3.0 - 2.0 * 0.4);
        // a column that fills a tile leaves no tile there
        let (mut m, id) = hung(rect(0.0, 0.0, 3.0, 3.0), vec![rect(1.2, 1.2, 1.8, 1.8)]);
        let t = lay(&mut m, id, TILE, GridStart::Corner);
        assert_eq!((t.full, t.cut), (24, 0));
        near(t.line_length(), 8.0 * 3.0 - 4.0 * 0.6);
    }

    #[test]
    fn a_turned_grid_and_an_oblong_module() {
        // 2.4 x 2.4 with 1.2 x 0.6 tiles: 2 x 4 either way round
        let (mut m, id) = hung(rect(0.0, 0.0, 2.4, 2.4), vec![]);
        let g = CeilingGrid { module: (1.2, 0.6), ..TILE };
        assert_eq!(lay(&mut m, id, g, GridStart::Corner).full, 8);
        let t = lay(&mut m, id, CeilingGrid { angle: 90.0, ..g }, GridStart::Corner);
        assert_eq!((t.full, t.cut), (8, 0));
        // at 45 degrees from the middle: whatever the cuts, the tiles cover the ceiling once
        let t = lay(&mut m, id, CeilingGrid { angle: 45.0, ..TILE }, GridStart::At((1.2, 1.2)));
        near(t.full as f64 * 0.36 + t.cut_area, 2.4 * 2.4);
        // half diagonal 1.697 m: a tile is whole when |x| + |y| of its far corner is under it,
        // in tiles 1+1 = 1.2 (4 tiles); 2+1 = 1.8 is over
        assert_eq!(t.full, 4);
    }

    #[test]
    fn the_grid_follows_the_ceiling_and_undo_takes_one_step() {
        let (mut m, id) = hung(rect(0.0, 0.0, 5.6, 3.6), vec![]);
        let t0 = lay(&mut m, id, TILE, GridStart::Centre);
        let g0 = m.ceiling_grid(id).unwrap().unwrap();
        let counts = |t: &Tiles| (t.full, t.cut);
        m.move_elements(&[Target::Ceiling(id)], (10.0, 5.0)).unwrap();
        let g = m.ceiling_grid(id).unwrap().unwrap();
        near(g.origin.0, g0.origin.0 + 10.0);
        near(g.origin.1, g0.origin.1 + 5.0);
        assert_eq!(counts(&m.ceiling_tiles(id).unwrap().unwrap()), counts(&t0));
        m.undo().unwrap();
        assert_eq!(m.ceiling_grid(id).unwrap(), Some(g0));
        m.rotate_elements(&[Target::Ceiling(id)], (0.0, 0.0), 30f64.to_radians(), false).unwrap();
        near(m.ceiling_grid(id).unwrap().unwrap().angle, 30.0);
        assert_eq!(counts(&m.ceiling_tiles(id).unwrap().unwrap()), counts(&t0));
        m.undo().unwrap();
        let copy = m.mirror_elements(&[Target::Ceiling(id)], (0.0, 0.0), (1.0, 1.0), true).unwrap();
        let [Target::Ceiling(c)] = copy[..] else { panic!("{copy:?}") };
        assert_eq!(counts(&m.ceiling_tiles(c).unwrap().unwrap()), counts(&t0));
        assert_eq!(m.ceiling_grid(id).unwrap(), Some(g0), "the source keeps its own");
        m.undo().unwrap();
        // an edit of the outline keeps the grid
        let (level, slab_type) = m
            .sql()
            .query_row("SELECT level, stype FROM ceiling WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        let outer = rect(0.0, 0.0, 5.6, 3.0);
        m.update_ceiling(id, &CeilingSpec { level, slab_type, height: 2.7, outer, holes: vec![] }).unwrap();
        assert_eq!(m.ceiling_grid(id).unwrap(), Some(g0));
        m.undo().unwrap();
        m.undo().unwrap();
        assert_eq!(m.ceiling_grid(id).unwrap(), None, "setting the grid was one step");
        assert!(m.ceiling_tiles(id).unwrap().is_none());
    }

    #[test]
    fn a_grid_that_cannot_be_laid_is_refused() {
        let (mut m, id) = hung(rect(0.0, 0.0, 50.0, 50.0), vec![]);
        for module in [(0.0, 0.6), (0.6, f64::NAN), (0.6, 11.0), (0.05, 0.05)] {
            assert!(m.set_ceiling_grid(id, Some(&CeilingGrid { module, ..TILE })).is_err(), "{module:?}");
        }
        assert_eq!(m.ceiling_grid(id).unwrap(), None);
        assert!(m.set_ceiling_grid(999, Some(&TILE)).is_err());
    }

    #[test]
    fn a_pasted_ceiling_keeps_its_tiles_in_place() {
        let (mut m, id) = hung(rect(0.0, 0.0, 5.6, 3.6), vec![]);
        let t0 = lay(&mut m, id, TILE, GridStart::Centre);
        let g0 = m.ceiling_grid(id).unwrap().unwrap();
        let clip = m.clip_copy(&[("ceiling", id)]).unwrap();
        // 0.25 m off the module, so tiles left behind would be cut another way
        let o = crate::PasteOpts { dx: 10.25, dy: 5.1, level: crate::PlaceLevel::Same };
        let made = m.clip_paste(&clip, &o).unwrap().created;
        let c = made.iter().find(|c| c.0 == "ceiling").unwrap().1;
        let g = m.ceiling_grid(c).unwrap().unwrap();
        near(g.origin.0, g0.origin.0 + 10.25);
        near(g.origin.1, g0.origin.1 + 5.1);
        let t = m.ceiling_tiles(c).unwrap().unwrap();
        assert_eq!((t.full, t.cut), (t0.full, t0.cut));
        assert_eq!(m.ceiling_grid(id).unwrap(), Some(g0));
    }

    #[test]
    fn the_grid_follows_an_outline_written_anew_in_another_place() {
        let (mut m, id) = hung(rect(0.0, 0.0, 5.6, 3.6), vec![]);
        let t0 = lay(&mut m, id, TILE, GridStart::Centre);
        let g0 = m.ceiling_grid(id).unwrap().unwrap();
        let (level, slab_type) = m
            .sql()
            .query_row("SELECT level, stype FROM ceiling WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        let at = |f: fn((f64, f64)) -> (f64, f64)| CeilingSpec {
            level,
            slab_type,
            height: 2.9,
            outer: rect(0.0, 0.0, 5.6, 3.6).into_iter().map(f).collect(),
            holes: vec![],
        };
        // a copy turned a quarter and shifted
        let c = m.add_ceiling_copy(id, &at(|p| (10.25 - p.1, p.0))).unwrap();
        let g = m.ceiling_grid(c).unwrap().unwrap();
        near(g.origin.0, 10.25 - g0.origin.1);
        near(g.origin.1, g0.origin.0);
        let t = m.ceiling_tiles(c).unwrap().unwrap();
        assert_eq!((t.full, t.cut), (t0.full, t0.cut));
        m.undo().unwrap();
        assert_eq!(m.ceiling_grid(c).unwrap(), None);
        m.update_ceiling(id, &at(|p| (p.0 + 0.25, p.1))).unwrap();
        near(m.ceiling_grid(id).unwrap().unwrap().origin.0, g0.origin.0 + 0.25);
        m.undo().unwrap();
        assert_eq!(m.ceiling_grid(id).unwrap(), Some(g0));
        m.update_ceiling(id, &at(|p| p)).unwrap();
        assert_eq!(m.ceiling_grid(id).unwrap(), Some(g0), "another height only");
    }

    #[test]
    fn a_first_grid_cuts_the_columns_out_of_the_ceiling() {
        let (mut m, id) = hung(rect(0.0, 0.0, 6.0, 6.0), vec![]);
        let level: i64 = m.sql().query_row("SELECT level FROM ceiling WHERE id=?1", [id], |r| r.get(0)).unwrap();
        let member_type = m.add_member_type("C", &ddc_geom::member::Shape::Rect { b: 0.4, h: 0.4 }, "Concrete").unwrap();
        // one column through the ceiling, one that ends below it, one beside it
        for (at, top_offset) in [((3.0, 3.0), 3.0), ((1.0, 1.0), 2.0), ((8.0, 3.0), 3.0)] {
            let top_level = Some(level);
            m.add_column(&crate::ColumnSpec {
                level, top_level, member_type, structural: true, at, base_offset: 0.0, top_offset, rotation: 0.0, top_at: None,
            })
            .unwrap();
        }
        let t = lay(&mut m, id, TILE, GridStart::Corner);
        assert_eq!(m.ceiling_rings(id).unwrap().len(), 2, "one hole");
        near(t.full as f64 * 0.36 + t.cut_area, 36.0 - 0.16);
        // another module cuts nothing more; the first grid was one step
        let g = m.ceiling_grid(id).unwrap().unwrap();
        m.set_ceiling_grid(id, Some(&CeilingGrid { module: (1.2, 0.6), ..g })).unwrap();
        assert_eq!(m.ceiling_rings(id).unwrap().len(), 2);
        m.undo().unwrap();
        m.undo().unwrap();
        assert_eq!(m.ceiling_rings(id).unwrap().len(), 1);
        assert_eq!(m.ceiling_grid(id).unwrap(), None);
    }
}
