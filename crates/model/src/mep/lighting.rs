// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Luminaires of a room laid out in rows: by count or by the largest spacing, aligned to the
//! longest wall, with the distance to the walls half the spacing unless typed.

use crate::{CompSpec, Error, Model};

/// More luminaires than this in one room is a typing mistake.
const MOST: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightRule {
    /// Rows across the room, luminaires along each row.
    Count { rows: u32, per_row: u32 },
    /// As few as keep neighbours no farther apart than this, m.
    Spacing { max: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct LightLayout {
    /// Plan positions.
    pub points: Vec<(f64, f64)>,
    pub rows: u32,
    pub per_row: u32,
    /// Between neighbours along a row and between rows, m; zero for a single one.
    pub spacing: (f64, f64),
    /// From the first luminaire to the wall, along a row and across, m.
    pub wall: (f64, f64),
    /// Of the rows, radians.
    pub angle: f64,
    /// Positions of the grid that fall outside the room.
    pub dropped: usize,
}

/// Offsets from one side of a span, the pitch and the distance to the wall.
fn axis(len: f64, rule: Result<u32, f64>, wall: Option<f64>) -> Option<(Vec<f64>, f64, f64)> {
    let n = match rule {
        Ok(n) => n,
        Err(max) => {
            let n = match wall {
                None => (len / max - 1e-9).ceil(),
                Some(w) if len - 2.0 * w <= 1e-9 => 1.0,
                Some(w) => ((len - 2.0 * w) / max - 1e-9).ceil() + 1.0,
            };
            if !(n <= MOST as f64) {
                return None;
            }
            (n as u32).max(1)
        }
    };
    if n == 0 || n as usize > MOST {
        return None;
    }
    let (first, pitch) = match wall {
        _ if n == 1 => (len / 2.0, 0.0),
        None => (len / f64::from(n) / 2.0, len / f64::from(n)),
        Some(w) if 2.0 * w < len => (w, (len - 2.0 * w) / f64::from(n - 1)),
        Some(_) => return None,
    };
    Some(((0..n).map(|i| first + f64::from(i) * pitch).collect(), pitch, first))
}

/// Even-odd over all rings, so a point in a hole is outside.
fn inside(rings: &[Vec<(f64, f64)>], p: (f64, f64)) -> bool {
    let mut odd = false;
    for r in rings {
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                odd = !odd;
            }
        }
    }
    odd
}

/// Where on the line at `y` a point is closer than `r` to the edge `a`-`b`. The region within
/// `r` of a segment is convex, so this is one stretch.
fn near_edge(a: (f64, f64), b: (f64, f64), y: f64, r: f64) -> Option<(f64, f64)> {
    let mut out: Option<(f64, f64)> = None;
    let mut take = |lo: f64, hi: f64| {
        if lo < hi {
            out = Some(out.map_or((lo, hi), |o| (o.0.min(lo), o.1.max(hi))));
        }
    };
    for p in [a, b] {
        let h = r * r - (y - p.1) * (y - p.1);
        if h > 0.0 {
            take(p.0 - h.sqrt(), p.0 + h.sqrt());
        }
    }
    // beside the segment: within `r` of its line and projecting onto it
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 > 1e-18 {
        let (rise, reach) = (y - a.1, r * len2.sqrt());
        let line = if dy.abs() > 1e-12 {
            let (p, q) = (a.0 + (rise * dx - reach) / dy, a.0 + (rise * dx + reach) / dy);
            Some((p.min(q), p.max(q)))
        } else {
            (rise.abs() < r).then_some((f64::MIN, f64::MAX))
        };
        let foot = if dx.abs() > 1e-12 {
            let (p, q) = (a.0 - rise * dy / dx, a.0 + (len2 - rise * dy) / dx);
            Some((p.min(q), p.max(q)))
        } else {
            (0.0..=len2).contains(&(rise * dy)).then_some((f64::MIN, f64::MAX))
        };
        if let (Some(l), Some(f)) = (line, foot) {
            take(l.0.max(f.0), l.1.min(f.1));
        }
    }
    out
}

/// The stretches of the line at `y` inside the outline and clear of its walls: by `wall` from
/// every edge, or, with no distance typed, by `beside` from the edges that run along the rows.
fn free(rings: &[Vec<(f64, f64)>], y: f64, wall: Option<f64>, beside: f64) -> Vec<(f64, f64)> {
    let edges: Vec<((f64, f64), (f64, f64))> = rings
        .iter()
        .flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()])))
        .collect();
    let mut cuts: Vec<f64> = edges
        .iter()
        .filter(|(a, b)| (a.1 > y) != (b.1 > y))
        .map(|(a, b)| a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0))
        .collect();
    cuts.sort_by(f64::total_cmp);
    let mut out: Vec<(f64, f64)> = cuts.chunks_exact(2).map(|c| (c[0], c[1])).collect();
    for &(a, b) in &edges {
        let r = match wall {
            Some(w) => w,
            None if (b.1 - a.1).abs() <= (b.0 - a.0).abs() * 0.1 => beside,
            None => continue,
        };
        // a row exactly at the distance stays, also after the rounding of a turned room
        let gap = if (a.1 - y) * (b.1 - y) <= 0.0 { 0.0 } else { (a.1 - y).abs().min((b.1 - y).abs()) };
        if gap >= r - 1e-6 {
            continue;
        }
        let Some((lo, hi)) = near_edge(a, b, y, r) else { continue };
        out = out
            .into_iter()
            .flat_map(|s| [(s.0, s.1.min(lo)), (s.0.max(hi), s.1)])
            .filter(|s| s.1 - s.0 > 1e-9)
            .collect();
    }
    out
}

/// The grid for a room of `rings` (outer first). `None`: no room, or the rule does not fit it.
pub fn light_layout(rings: &[Vec<(f64, f64)>], rule: LightRule, wall: Option<f64>) -> Option<LightLayout> {
    let outer = rings.first().filter(|r| r.len() >= 3)?;
    if wall.is_some_and(|w| !(w.is_finite() && w >= 0.0)) {
        return None;
    }
    let (rows, per_row) = match rule {
        LightRule::Count { rows, per_row } => (Ok(rows), Ok(per_row)),
        LightRule::Spacing { max } if max.is_finite() && max > 0.0 => (Err(max), Err(max)),
        LightRule::Spacing { .. } => return None,
    };
    let edges = (0..outer.len()).map(|i| (outer[i], outer[(i + 1) % outer.len()]));
    let (a, b) = edges.max_by(|x, y| {
        let len = |e: &((f64, f64), (f64, f64))| (e.1 .0 - e.0 .0).hypot(e.1 .1 - e.0 .1);
        len(x).total_cmp(&len(y))
    })?;
    // the rows run along the wall nearest to the x axis of the two directions of the room
    let quarter = std::f64::consts::FRAC_PI_2;
    let mut angle = (b.1 - a.1).atan2(b.0 - a.0).rem_euclid(quarter);
    if angle > quarter / 2.0 + 1e-9 {
        angle -= quarter;
    }
    let (s, c) = angle.sin_cos();
    let to = |p: &(f64, f64)| (p.0 * c + p.1 * s, p.1 * c - p.0 * s);
    let back = |p: (f64, f64)| (p.0 * c - p.1 * s, p.0 * s + p.1 * c);
    let turned: Vec<(f64, f64)> = outer.iter().map(to).collect();
    let span = |k: fn(&(f64, f64)) -> f64| {
        turned.iter().map(k).fold((f64::MAX, f64::MIN), |m, v| (m.0.min(v), m.1.max(v)))
    };
    let (u, v) = (span(|p| p.0), span(|p| p.1));
    let (xs, dx, wx) = axis(u.1 - u.0, per_row, wall)?;
    let (ys, dy, wy) = axis(v.1 - v.0, rows, wall)?;
    if xs.len() * ys.len() > MOST {
        return None;
    }
    let true_rings: Vec<Vec<(f64, f64)>> = rings.iter().map(|r| r.iter().map(to).collect()).collect();
    // what a stretch as long as the whole room would keep clear at its two ends
    let full = u.1 - u.0 - 2.0 * wall.unwrap_or(0.0);
    let (mut points, mut dropped) = (vec![], 0);
    for y in &ys {
        let y = v.0 + y;
        let mut placed = 0;
        for (lo, hi) in free(&true_rings, y, wall, wy / 2.0) {
            let len = hi - lo;
            // a shorter stretch takes its share of the row
            let share = match per_row {
                Ok(n) => Ok(((f64::from(n) * (len / full).min(1.0)).round() as u32).max(1)),
                Err(max) => Err(max),
            };
            let along = match wall {
                // the distance is already taken off: the outer ones stand at the ends
                Some(_) => axis(len, share, Some(0.0)),
                None => axis(len, share, None),
            };
            let Some((at, ..)) = along else { continue };
            placed += at.len();
            points.extend(at.iter().map(|x| back((lo + x, y))));
        }
        dropped += xs.len().saturating_sub(placed);
    }
    if points.is_empty() || points.len() > MOST {
        return None;
    }
    Some(LightLayout {
        points,
        dropped,
        rows: ys.len() as u32,
        per_row: xs.len() as u32,
        spacing: (dx, dy),
        wall: (wx, wy),
        angle,
    })
}

impl Model {
    /// Loaded types of light fittings, as (type id, "family type").
    pub fn light_types(&self) -> Result<Vec<(i64, String)>, Error> {
        let mut st = self.db.prepare_cached(
            "SELECT t.id, f.name || ' ' || t.name FROM comp_type t JOIN comp_family f ON f.id=t.family \
             WHERE instr(f.def, 'IfcLightFixture') > 0 ORDER BY f.name, t.name, t.id",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The switches among `comps`: what a lighting circuit takes besides its luminaires.
    pub fn switches_among(&self, comps: &[i64]) -> Result<Vec<i64>, Error> {
        let mut st = self.db.prepare_cached(
            "SELECT 1 FROM comp c JOIN comp_type t ON t.id=c.ctype JOIN comp_family f ON f.id=t.family \
             WHERE c.id=?1 AND instr(f.def, 'IfcSwitchingDevice') > 0",
        )?;
        let mut out = vec![];
        for &c in comps {
            if st.exists([c])? {
                out.push(c);
            }
        }
        Ok(out)
    }

    /// The luminaires already standing in `room`.
    pub fn lights_in(&self, room: i64) -> Result<Vec<i64>, Error> {
        let Some(q) = self.room_quantities(room)? else {
            return Ok(vec![]);
        };
        let mut st = self.db.prepare_cached(
            "SELECT c.id, c.x, c.y FROM comp c JOIN comp_type t ON t.id=c.ctype JOIN comp_family f ON f.id=t.family \
             WHERE c.level=(SELECT level FROM room WHERE id=?1) AND instr(f.def, 'IfcLightFixture') > 0 ORDER BY c.id",
        )?;
        let rows = st.query_map([room], |r| Ok((r.get::<_, i64>(0)?, (r.get(1)?, r.get(2)?))))?;
        let mut out = vec![];
        for row in rows {
            let (id, at) = row?;
            if inside(&q.rings, at) {
                out.push(id);
            }
        }
        Ok(out)
    }

    /// Places a luminaire of `ctype` at each point, `height` above the room's level. With a
    /// board they go on one lighting circuit together with `switches`. The luminaires in
    /// `remove` are taken out first, with the circuits left empty by it. One undo step.
    pub fn place_lights(
        &mut self,
        room: i64,
        ctype: i64,
        layout: &LightLayout,
        height: f64,
        board: Option<i64>,
        switches: &[i64],
        remove: &[i64],
    ) -> Result<Vec<i64>, Error> {
        if layout.points.is_empty() || !height.is_finite() {
            return Err(Error::Invalid("mep.err.light_layout".into()));
        }
        let level: i64 = self.db.query_row("SELECT level FROM room WHERE id=?1", [room], |r| r.get(0))?;
        let specs: Vec<CompSpec> = layout
            .points
            .iter()
            .map(|p| {
                let mut s = CompSpec::at(level, ctype, p.0, p.1);
                s.at.2 = height;
                s.rotation = layout.angle;
                s
            })
            .collect();
        self.compound("elec_light_layout", |m| {
            let fed: Vec<i64> = m
                .circuits(None)?
                .into_iter()
                .filter(|c| c.spec.devices.iter().any(|d| remove.contains(&d.comp)))
                .map(|c| c.id)
                .collect();
            for &old in remove {
                m.delete_component(old)?;
            }
            let lights = m.add_components(&specs)?;
            if let Some(board) = board {
                let mut on = lights.clone();
                on.extend_from_slice(switches);
                m.add_circuit_for(board, &on)?;
            }
            for c in m.circuits(None)? {
                if fed.contains(&c.id) && c.spec.devices.is_empty() {
                    m.delete_circuit(c.id)?;
                }
            }
            Ok(lights)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::autoroute_tests::{office, place};
    use super::super::CircuitKind;
    use super::*;
    use crate::RoomSpec;

    fn room(w: f64, h: f64) -> Vec<Vec<(f64, f64)>> {
        vec![vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]]
    }

    fn near(a: &[(f64, f64)], b: &[(f64, f64)]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(p, q)| (p.0 - q.0).hypot(p.1 - q.1) < 1e-9)
    }

    // 6 x 4 m, 2 rows of 3: pitch 2 m, half of it to the walls
    #[test]
    fn rows_are_centred_with_half_a_spacing_to_the_walls() {
        let l = light_layout(&room(6.0, 4.0), LightRule::Count { rows: 2, per_row: 3 }, None).unwrap();
        assert!(near(&l.points, &[(1.0, 1.0), (3.0, 1.0), (5.0, 1.0), (1.0, 3.0), (3.0, 3.0), (5.0, 3.0)]), "{:?}", l.points);
        assert_eq!((l.spacing, l.wall, l.dropped), ((2.0, 2.0), (1.0, 1.0), 0));
        // no farther than 2.5 m: ceil(6/2.5) = 3 along, ceil(4/2.5) = 2 rows
        let by = light_layout(&room(6.0, 4.0), LightRule::Spacing { max: 2.5 }, None).unwrap();
        assert_eq!(by, l);
        // a typed 0.5 m to the walls: 5 m and 3 m left between the outer ones
        let w = light_layout(&room(6.0, 4.0), LightRule::Count { rows: 2, per_row: 3 }, Some(0.5)).unwrap();
        assert_eq!((w.spacing, w.wall, w.points[0], w.points[5]), ((2.5, 3.0), (0.5, 0.5), (0.5, 0.5), (5.5, 3.5)));
        assert!(light_layout(&room(6.0, 4.0), LightRule::Count { rows: 2, per_row: 3 }, Some(2.0)).is_none());
        assert!(light_layout(&room(6.0, 4.0), LightRule::Spacing { max: 0.0 }, None).is_none());
    }

    #[test]
    fn a_turned_room_keeps_its_rows_and_a_notch_drops_positions() {
        let (s, c) = 0.5f64.sin_cos();
        let turned = vec![room(6.0, 4.0)[0].iter().map(|p| (p.0 * c - p.1 * s, p.0 * s + p.1 * c)).collect::<Vec<_>>()];
        let l = light_layout(&turned, LightRule::Count { rows: 1, per_row: 3 }, None).unwrap();
        assert!((l.angle - 0.5).abs() < 1e-9, "{}", l.angle);
        assert!(near(&l.points, &[(c - 2.0 * s, s + 2.0 * c), (3.0 * c - 2.0 * s, 3.0 * s + 2.0 * c), (5.0 * c - 2.0 * s, 5.0 * s + 2.0 * c)]));
        let ell = vec![vec![(0.0, 0.0), (6.0, 0.0), (6.0, 2.0), (2.0, 2.0), (2.0, 4.0), (0.0, 4.0)]];
        let l = light_layout(&ell, LightRule::Count { rows: 2, per_row: 3 }, None).unwrap();
        assert_eq!((l.points.len(), l.dropped), (4, 2));
    }

    // an L of 6 x 4 with the notch above y = 2, and a column in a plain room
    #[test]
    fn the_wall_distance_holds_against_the_true_outline() {
        let ell = vec![vec![(0.0, 0.0), (6.0, 0.0), (6.0, 2.0), (2.0, 2.0), (2.0, 4.0), (0.0, 4.0)]];
        let l = light_layout(&ell, LightRule::Count { rows: 2, per_row: 3 }, Some(0.5)).unwrap();
        // the upper row has 1 m clear between the walls at x = 0 and x = 2: one of its three
        assert!(near(&l.points, &[(0.5, 0.5), (3.0, 0.5), (5.5, 0.5), (1.0, 3.5)]), "{:?}", l.points);
        assert_eq!(l.dropped, 2);
        let mut holed = room(6.0, 4.0);
        holed.push(vec![(2.75, 0.75), (3.25, 0.75), (3.25, 1.25), (2.75, 1.25)]);
        let h = light_layout(&holed, LightRule::Count { rows: 2, per_row: 3 }, Some(0.5)).unwrap();
        let clear = |p: &(f64, f64)| (p.0 - p.0.clamp(2.75, 3.25)).hypot(p.1 - p.1.clamp(0.75, 1.25));
        assert!(h.points.iter().all(|p| clear(p) >= 0.5 - 1e-5), "{:?}", h.points);
    }

    #[test]
    fn a_layout_is_placed_on_one_lighting_circuit_in_one_step() {
        let (mut m, lv, panel, _) = office();
        let spec = RoomSpec { level: lv, name: "Office".into(), number: "1".into(), point: (10.0, 5.0), height: 3.0 };
        let id = m.add_room(&spec).unwrap();
        let first = place(&mut m, "Ceiling Light", "Round 600", lv, (1.0, 1.0, 2.9), 0.0);
        let ctype = m.component(first).unwrap().ctype;
        assert!(m.light_types().unwrap().iter().any(|t| t.0 == ctype));
        let rings = m.room_quantities(id).unwrap().unwrap().rings;
        let layout = light_layout(&rings, LightRule::Count { rows: 2, per_row: 4 }, None).unwrap();
        assert_eq!((layout.points.len(), layout.dropped), (8, 0));
        let lights = m.place_lights(id, ctype, &layout, 3.0, Some(panel), &[], &[]).unwrap();
        let c = m.circuits(Some(panel)).unwrap();
        assert_eq!((c.len(), c[0].spec.kind, c[0].spec.devices.len()), (1, CircuitKind::Lighting, 8));
        m.undo().unwrap();
        assert!(m.circuits(Some(panel)).unwrap().is_empty());
        assert!(lights.iter().all(|&l| m.component(l).is_err()), "one undo takes the luminaires too");
        // replacing takes the standing ones and their emptied circuit out in the same step
        m.place_lights(id, ctype, &layout, 3.0, Some(panel), &[], &[]).unwrap();
        let mut standing = m.lights_in(id).unwrap();
        assert!(standing.contains(&first) && standing.len() == 9, "{standing:?}");
        standing.retain(|&l| l != first);
        let two = light_layout(&rings, LightRule::Count { rows: 1, per_row: 2 }, None).unwrap();
        m.place_lights(id, ctype, &two, 3.0, Some(panel), &[], &standing).unwrap();
        assert_eq!(m.lights_in(id).unwrap().len(), 3);
        let c = m.circuits(Some(panel)).unwrap();
        assert_eq!((c.len(), c[0].spec.devices.len()), (1, 2));
        m.undo().unwrap();
        assert_eq!(m.lights_in(id).unwrap().len(), 9);
        m.assert_integrity();
    }
}
