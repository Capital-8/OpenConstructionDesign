// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! How the cut rings of a plan meet: an edge two of them share is inside the wall, not its outline.

use std::collections::HashMap;

use ddc_model::ViewPrim;

type P = (f64, f64);
type Key = (i64, i64);

fn key(p: P) -> Key {
    ((p.0 * 1e5).round() as i64, (p.1 * 1e5).round() as i64)
}

fn pair(a: P, b: P) -> (Key, Key) {
    let (a, b) = (key(a), key(b));
    (a.min(b), a.max(b))
}

/// What one ring draws of its outline.
#[derive(Default)]
pub(super) struct Lines {
    /// Open runs of outline. Each reaches `stub` m past its ends onto the outline that goes on
    /// there, so the corner is joined as one line.
    pub outer: Vec<Vec<P>>,
    /// Edges that part two layers or two materials.
    pub parts: Vec<[P; 2]>,
}

/// The rings with a vertex put wherever a vertex of any ring lies inside one of their edges, so
/// that where a wall abuts another both have the same edge across the mouth.
fn split<'a>(rings: impl Iterator<Item = &'a [P]> + Clone) -> Vec<Vec<P>> {
    const ON: f64 = 1e-5;
    let mut all: Vec<P> = rings.clone().flatten().copied().collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    rings
        .map(|r| {
            let mut out = vec![];
            for (k, &a) in r.iter().enumerate() {
                let b = r[(k + 1) % r.len()];
                out.push(a);
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let len = dx.hypot(dy);
                if len <= ON {
                    continue;
                }
                let from = all.partition_point(|v| v.0 < a.0.min(b.0) - ON);
                let mut on: Vec<(f64, P)> = all[from..]
                    .iter()
                    .take_while(|v| v.0 <= a.0.max(b.0) + ON)
                    .filter_map(|&v| {
                        let t = ((v.0 - a.0) * dx + (v.1 - a.1) * dy) / len;
                        let off = ((v.0 - a.0) * dy - (v.1 - a.1) * dx) / len;
                        (off.abs() < ON && t > ON && t < len - ON).then_some((t, v))
                    })
                    .collect();
                on.sort_by(|x, y| x.0.total_cmp(&y.0));
                on.dedup_by(|x, y| key(x.1) == key(y.1));
                out.extend(on.into_iter().map(|v| v.1));
            }
            out
        })
        .collect()
}

/// The rings that share an edge; a ring that shares none is not listed and keeps its whole outline.
pub(super) fn of(prims: &[ViewPrim], stub: f64) -> HashMap<usize, Lines> {
    let rings: Vec<_> = prims
        .iter()
        .enumerate()
        .filter_map(|(i, p)| match p {
            ViewPrim::Cut { wall, layer, material, ring } => Some((i, (*wall, *layer), material.as_str(), ring)),
            _ => None,
        })
        .collect();
    let whole = split(rings.iter().map(|r| r.3.as_slice()));
    let edges = |r: &'_ [P]| (0..r.len()).map(move |k| (k, r[k], r[(k + 1) % r.len()])).collect::<Vec<_>>();
    let mut owners: HashMap<(Key, Key), Vec<usize>> = HashMap::new();
    for (n, r) in whole.iter().enumerate() {
        for (_, a, b) in edges(r) {
            owners.entry(pair(a, b)).or_default().push(n);
        }
    }
    // the outline edges at every vertex: ring and the other end
    let mut at: HashMap<Key, Vec<(usize, P)>> = HashMap::new();
    for (n, r) in whole.iter().enumerate() {
        for (_, a, b) in edges(r) {
            if owners[&pair(a, b)].len() == 1 {
                at.entry(key(a)).or_default().push((n, b));
                at.entry(key(b)).or_default().push((n, a));
            }
        }
    }
    let mut out = HashMap::new();
    for (n, r) in rings.iter().enumerate() {
        let es = edges(&whole[n]);
        let outer: Vec<bool> = es.iter().map(|&(_, a, b)| owners[&pair(a, b)].len() == 1).collect();
        if outer.iter().all(|o| *o) {
            continue;
        }
        let mut lines = Lines::default();
        for &(_, a, b) in &es {
            let o = &owners[&pair(a, b)];
            // drawn once, by the first of the two
            if o.len() > 1 && o[0] == n && o[1..].iter().any(|&m| (rings[m].1, rings[m].2) != (r.1, r.2) && (rings[m].1 .0 == r.1 .0 || rings[m].2 != r.2)) {
                lines.parts.push([a, b]);
            }
        }
        let len = es.len();
        for start in (0..len).filter(|&k| outer[k] && !outer[(k + len - 1) % len]) {
            let mut run = vec![whole[n][start]];
            let mut k = start;
            while outer[k] {
                k = (k + 1) % len;
                run.push(whole[n][k]);
            }
            // only where one other ring carries the outline on
            let on = |v: P| -> Option<P> {
                let mut it = at.get(&key(v))?.iter().filter(|e| e.0 != n);
                let (first, more) = (it.next()?, it.next());
                let (dx, dy) = (first.1 .0 - v.0, first.1 .1 - v.1);
                let d = dx.hypot(dy);
                (more.is_none() && d > 0.0).then(|| (v.0 + dx / d * stub.min(d), v.1 + dy / d * stub.min(d)))
            };
            let (head, tail) = (on(run[0]), on(run[run.len() - 1]));
            run.splice(0..0, head);
            run.extend(tail);
            lines.outer.push(run);
        }
        out.insert(n, lines);
    }
    out.into_iter().map(|(n, l)| (rings[n].0, l)).collect()
}

#[cfg(test)]
mod tests {
    use ddc_model::{LayerSpec, Model, SheetDef, ViewRef, ViewportDef, WallSpec};

    use crate::sheets::set::{compose_sheet, Ctx};
    use crate::sheets::{LengthUnits, Mark, CUT};

    /// The cut lines of a 1:50 plan of two walls in a corner: (points, closed, weight).
    fn cut_lines(layers: &[(&str, f64)]) -> Vec<(Vec<[f64; 2]>, bool, f64)> {
        lines_of(layers, [((0.0, 0.0), (4.0, 0.0)), ((4.0, 0.0), (4.0, 3.0))])
    }

    fn lines_of(layers: &[(&str, f64)], walls: [(super::P, super::P); 2]) -> Vec<(Vec<[f64; 2]>, bool, f64)> {
        let mut m = Model::open(":memory:").unwrap();
        let level = m.add_level("Ground", 0.0).unwrap();
        let layers: Vec<_> = layers.iter().map(|&(material, thickness)| LayerSpec { material: material.into(), thickness }).collect();
        let wall_type = m.add_wall_type("W", &layers).unwrap();
        let wall = |a, b| WallSpec { a, b, level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
        m.add_walls(&walls.map(|(a, b)| wall(a, b))).unwrap();
        let id = m.add_sheet(&SheetDef::new("A-1", "Plan")).unwrap();
        let view = ViewRef::Plan { level, cut: 1.2 };
        m.add_viewport(&ViewportDef { sheet: id, view, scale: 50.0, center: (200.0, 150.0), crop: None, title: "P".into() }).unwrap();
        let ctx = Ctx { units: LengthUnits::Metric, schedules: &|_| None, index: None, paper: None, text: &|k| k.to_string(), refs: None };
        let c = compose_sheet(&m, id, &ctx).unwrap();
        c.drawing
            .marks
            .into_iter()
            .filter_map(|mark| match mark.1 {
                Mark::Line { pts, closed, weight, layer, .. } if layer == CUT && mark.0.is_some() => Some((pts, closed, weight)),
                _ => None,
            })
            .collect()
    }

    fn segments(l: &(Vec<[f64; 2]>, bool, f64)) -> impl Iterator<Item = [f64; 2]> + '_ {
        let n = l.0.len() - usize::from(!l.1);
        (0..n).map(move |i| {
            let (a, b) = (l.0[i], l.0[(i + 1) % l.0.len()]);
            [(b[0] - a[0]).abs(), (b[1] - a[1]).abs()]
        })
    }

    #[test]
    fn a_corner_of_two_walls_has_no_seam_and_is_drawn_sharp() {
        let lines = cut_lines(&[("brick", 0.2)]);
        assert!(!lines.is_empty());
        assert!(lines.iter().flat_map(segments).all(|d| d[0] < 1e-3 || d[1] < 1e-3), "a slanted seam: {lines:?}");
        // the outer corner is inside a line, not where two lines end
        let all = || lines.iter().flat_map(|l| &l.0);
        let x = all().map(|p| p[0]).fold(f64::MIN, f64::max);
        let y = all().map(|p| p[1]).fold(f64::MAX, f64::min);
        let is = |p: &[f64; 2]| (p[0] - x).abs() < 1e-3 && (p[1] - y).abs() < 1e-3;
        assert!(lines.iter().any(|l| l.0[1..l.0.len() - 1].iter().any(is)), "no join at ({x}, {y}): {lines:?}");
    }

    #[test]
    fn a_wall_abutting_another_leaves_no_line_across_its_mouth() {
        let lines = lines_of(&[("brick", 0.2)], [((0.0, 0.0), (4.0, 0.0)), ((2.0, 0.0), (2.0, 3.0))]);
        let xs = || lines.iter().flat_map(|l| &l.0).map(|p| p[0]);
        let mid = (xs().fold(f64::MAX, f64::min) + xs().fold(f64::MIN, f64::max)) / 2.0;
        let mut across = vec![];
        for l in &lines {
            let n = l.0.len() - usize::from(!l.1);
            for i in 0..n {
                let (a, b) = (l.0[i], l.0[(i + 1) % l.0.len()]);
                if (a[1] - b[1]).abs() < 1e-3 && a[0].min(b[0]) < mid - 0.1 && a[0].max(b[0]) > mid + 0.1 {
                    across.push(a[1]);
                }
            }
        }
        // the far face of the through wall and the free end of the abutting one
        assert_eq!(across.len(), 2, "{across:?} of {lines:?}");
    }

    #[test]
    fn layers_are_parted_by_a_thin_line() {
        let lines = cut_lines(&[("brick", 0.2), ("insulation", 0.1)]);
        let heavy = lines.iter().map(|l| l.2).fold(0.0, f64::max);
        assert!(lines.iter().any(|l| l.2 < heavy), "{lines:?}");
    }
}
