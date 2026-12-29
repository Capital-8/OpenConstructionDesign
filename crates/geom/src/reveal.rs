// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The hole of a door or window through a layered wall: smaller in front of the frame where the
//! outer leaf overlaps it, lined by the layers that return into it. Body and quantities of the
//! wall both read these cells.

use crate::wall_edit::{Structure, Wrap};

const EPS: f64 = 1e-9;

/// `[u0, z0, u1, z1]` from the lower left corner of the nominal opening.
pub type Rect = [f64; 4];

fn area(r: &Rect) -> f64 {
    (r[2] - r[0]) * (r[3] - r[1])
}

/// How much the wall overlaps the frame, m; `start` is the jamb nearer the wall start (left seen
/// from outside).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Laps {
    pub start: f64,
    pub end: f64,
    pub top: f64,
    pub bottom: f64,
}

impl Laps {
    pub fn is_zero(&self) -> bool {
        [self.start, self.end, self.top, self.bottom].iter().all(|v| *v <= EPS)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RevealHole {
    pub width: f64,
    pub height: f64,
    /// The opening stands on the wall bottom: no overlap and no return below.
    pub on_floor: bool,
    pub laps: Laps,
    /// Outer and inner face of the frame, from the outer face of the wall.
    pub frame: (f64, f64),
}

/// A stretch of one layer across the wall in which the hole keeps its shape.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub layer: usize,
    /// From the outer face of the wall.
    pub d0: f64,
    pub d1: f64,
    /// What stays open.
    pub hole: Rect,
    /// Returning layers around it, from the hole outwards: (layer, outer, inner outline).
    pub rings: Vec<(usize, Rect, Rect)>,
}

impl Cell {
    /// What this layer loses: the hole with its returns.
    pub fn taken(&self) -> Rect {
        self.rings.last().map_or(self.hole, |r| r.1)
    }
}

/// The layers of `s` around the opening, from outside inwards.
pub fn cells(s: &Structure, h: &RevealHole) -> Vec<Cell> {
    let n = s.thickness.len();
    let (f0, f1) = h.frame;
    let l = h.laps;
    let nominal = [0.0, 0.0, h.width, h.height];
    let small = [l.start, if h.on_floor { 0.0 } else { l.bottom }, h.width - l.end, h.height - l.top];
    let outer = matches!(s.at_inserts, Wrap::Exterior | Wrap::Both);
    let inner = matches!(s.at_inserts, Wrap::Interior | Wrap::Both);
    let wraps = |i: usize| s.wraps.get(i) == Some(&true) && s.thickness[i] > EPS;
    let (mut out, mut at) = (vec![], 0.0);
    for (j, t) in s.thickness.iter().enumerate() {
        let (e0, e1) = (at, at + t);
        at = e1;
        let mut cuts = vec![e0];
        cuts.extend([f0, f1].into_iter().filter(|f| *f > e0 + EPS && *f < e1 - EPS));
        cuts.push(e1);
        for w in cuts.windows(2).filter(|w| w[1] - w[0] > EPS) {
            let mid = (w[0] + w[1]) / 2.0;
            // the layer nearest the face of the wall lies nearest the hole
            let back: Vec<usize> = if mid < f0 {
                (0..j.min(s.core.0)).filter(|i| outer && wraps(*i)).collect()
            } else if mid > f1 {
                (s.core.1.max(j + 1)..n).rev().filter(|i| inner && wraps(*i)).collect()
            } else {
                vec![]
            };
            let hole = if mid < f0 { small } else { nominal };
            let (mut rings, mut r) = (vec![], hole);
            for i in back {
                let t = s.thickness[i];
                let big = [r[0] - t, if h.on_floor { r[1] } else { r[1] - t }, r[2] + t, r[3] + t];
                rings.push((i, big, r));
                r = big;
            }
            out.push(Cell { layer: j, d0: w[0], d1: w[1], hole, rings });
        }
    }
    out
}

/// Outline of everything the cells touch.
pub fn reach(cells: &[Cell]) -> Rect {
    cells.iter().map(Cell::taken).fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |m, r| {
        [m[0].min(r[0]), m[1].min(r[1]), m[2].max(r[2]), m[3].max(r[3])]
    })
}

/// Volume each of the `n` layers gains over a wall whose hole is the nominal rectangle.
pub fn delta(cells: &[Cell], n: usize, width: f64, height: f64) -> Vec<f64> {
    let mut v = vec![0.0; n];
    for c in cells {
        let d = c.d1 - c.d0;
        v[c.layer] += (width * height - area(&c.taken())) * d;
        for (i, big, small) in &c.rings {
            v[*i] += (area(big) - area(small)) * d;
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Render 20, insulation 100, brick 200, plaster 10 mm; core is the brick.
    fn wall(at: Wrap) -> Structure {
        let mut s = Structure::new(vec![0.02, 0.1, 0.2, 0.01], (2, 3), 3.0);
        s.wraps = vec![true, false, false, true];
        s.at_inserts = at;
        s
    }

    fn hole(frame: (f64, f64), laps: Laps) -> RevealHole {
        RevealHole { width: 1.0, height: 1.0, on_floor: false, laps, frame }
    }

    fn near(a: &[f64], b: &[f64]) {
        assert!(a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12), "{a:?} vs {b:?}");
    }

    #[test]
    fn without_laps_and_returns_nothing_changes() {
        let c = cells(&wall(Wrap::None), &hole((0.12, 0.2), Laps::default()));
        near(&delta(&c, 4, 1.0, 1.0), &[0.0; 4]);
        near(&reach(&c), &[0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn the_leaf_in_front_of_the_frame_overlaps_it() {
        // hole 0.93 x 0.94 = 0.8742 in the outer 0.12 m, 1 x 1 behind: 0.1258 m2 more wall
        let l = Laps { start: 0.03, end: 0.04, top: 0.05, bottom: 0.01 };
        let c = cells(&wall(Wrap::None), &hole((0.12, 0.2), l));
        near(&delta(&c, 4, 1.0, 1.0), &[0.1258 * 0.02, 0.1258 * 0.1, 0.0, 0.0]);
        // a frame 0.05 m into the brick: the brick overlaps it over those 0.05 m
        let c = cells(&wall(Wrap::None), &hole((0.17, 0.25), l));
        near(&delta(&c, 4, 1.0, 1.0), &[0.1258 * 0.02, 0.1258 * 0.1, 0.1258 * 0.05, 0.0]);
        // on the floor nothing overlaps below: 0.93 x 0.95 = 0.8835
        let mut h = hole((0.12, 0.2), l);
        h.on_floor = true;
        near(&delta(&cells(&wall(Wrap::None), &h), 4, 1.0, 1.0), &[0.1165 * 0.02, 0.1165 * 0.1, 0.0, 0.0]);
    }

    #[test]
    fn returns_reach_the_frame_and_displace_what_they_line() {
        // render ring 1.04^2 - 1 = 0.0816 m2 over insulation 0.1 and brick 0.05; plaster ring
        // 1.02^2 - 1 = 0.0404 m2 over the brick behind the frame, 0.32 - 0.25 = 0.07 m
        let c = cells(&wall(Wrap::Both), &hole((0.17, 0.25), Laps::default()));
        let (r, p) = (0.0816, 0.0404);
        near(&delta(&c, 4, 1.0, 1.0), &[r * 0.15, -r * 0.1, -r * 0.05 - p * 0.07, p * 0.07]);
        near(&reach(&c), &[-0.02, -0.02, 1.02, 1.02]);
        // the wall keeps its volume: a return only changes what fills the place
        assert!(delta(&c, 4, 1.0, 1.0).iter().sum::<f64>().abs() < 1e-12);
    }

    #[test]
    fn a_return_lines_the_smaller_hole() {
        // hole 0.9 x 1 between the laps, render around it 0.94 x 1.04 - 0.9 = 0.0776 m2
        let l = Laps { start: 0.05, end: 0.05, ..Laps::default() };
        let c = cells(&wall(Wrap::Exterior), &hole((0.12, 0.2), l));
        near(&delta(&c, 4, 1.0, 1.0), &[0.1 * 0.02 + 0.0776 * 0.1, (1.0 - 0.9776) * 0.1, 0.0, 0.0]);
    }
}
