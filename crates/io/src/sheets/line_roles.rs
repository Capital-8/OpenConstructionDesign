// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The one table of what a line of a drawing is and how heavy it is drawn: the contour of what
//! carries, the edge of a layer, of a thin layer, of the ground. No line takes more than a share
//! of the layer it bounds, and lines of a cut end at the break line that ends it.

use std::collections::HashMap;

use ddc_model::cut_join::{CutEdge, CutLine};
use ddc_model::ViewPrim;

use super::detail_hatch::{self, DETAIL_MAX};
use super::{data, num, paper_mm, set, Mark, PenSet, Weights};

type Pt = [f64; 2];
/// Paper rectangle [x, y, w, h].
type Rect = [f64; 4];

/// A layer up to this thick is a finish or a sheet, m.
const FILM: f64 = 0.03;
/// A layer thinner than this on paper, mm, is not told apart by lines of its own.
const SHOWN: f64 = 0.6;
/// The most of a layer's thickness on paper a line on its edge may take.
const SHARE: f64 = 0.35;
/// Lightness of a thin layer in a detail.
const FILM_GRAY: u8 = 205;
/// Step of the close hatch of a cut part that carries, paper mm, where the hatch of its material
/// is too wide to tell it from what is seen, and the smallest scale at which that one does.
const CORE_STEP: f64 = 0.7;
const HATCH_SHOWN: f64 = 50.0;
/// Marks of the ground: their step along its face and their length, paper mm.
const EARTH_STEP: f64 = 9.0;
const EARTH_LEN: f64 = 2.6;

/// The weights of details at 1:`denom`, unless the project draws with a pen set of its own.
pub(super) fn for_scale(mut w: Weights, pens: Option<&PenSet>, denom: f64) -> Weights {
    let own = pens.is_some_and(|p| super::draw_std::DrawStd::of_pens(Some(p)).is_none());
    if denom <= DETAIL_MAX && !own {
        let d = &data()["detail_lines"];
        for (to, k) in [(&mut w.cut, "cut"), (&mut w.outline, "outline"), (&mut w.thin, "thin"), (&mut w.hatch, "hatch"), (&mut w.dim, "dim")] {
            *to = num(d, k);
        }
    }
    w
}

/// How heavy a line of a cut is at 1:`scale`; None: its layer is too thin there to be parted.
pub(super) fn cut_pen(l: &CutLine, wt: &Weights, scale: f64) -> Option<f64> {
    let detail = scale <= DETAIL_MAX;
    let film = l.thin <= FILM + 1e-6;
    if l.kind == CutEdge::Layer && paper_mm(l.thin, scale) < SHOWN {
        return None;
    }
    let role = match l.kind {
        CutEdge::Joint if detail && l.core => wt.cut,
        CutEdge::Ground | CutEdge::Joint => wt.outline,
        CutEdge::Outer if !detail || l.core => wt.cut,
        CutEdge::Layer if !detail => wt.thin,
        CutEdge::Layer if l.core => wt.cut,
        CutEdge::Outer | CutEdge::Layer if film => wt.thin,
        CutEdge::Outer | CutEdge::Layer => wt.outline,
    };
    // the contour of a building in a small scale is that of the whole wall, its finish included
    let room = if detail || l.kind != CutEdge::Outer { l.thin } else { l.body };
    let most = SHARE * paper_mm(room, scale) + 1e-9;
    let ladder = [wt.cut, wt.outline, wt.thin, wt.hatch];
    Some(ladder.into_iter().find(|w| *w <= role + 1e-9 && *w <= most).unwrap_or(wt.hatch.min(role)))
}

/// How heavy a line of a cut wall is: as `cut_pen`, but outside details its contour keeps the full
/// weight however thin the wall is, so a partition never looks like something only seen.
pub(super) fn wall_pen(l: &CutLine, wt: &Weights, scale: f64) -> Option<f64> {
    if l.kind == CutEdge::Outer && scale > DETAIL_MAX {
        return Some(wt.cut);
    }
    cut_pen(l, wt, scale)
}

/// Joins the open cut lines of `marks` from `first` on that meet end to end in one weight, so the
/// corner of two parts is drawn as a corner and not as two blunt ends with a notch.
pub(super) fn stitch(marks: &mut Vec<(Option<usize>, Mark)>, first: usize) {
    let key = |p: Pt| ((p[0] * 1e3).round() as i64, (p[1] * 1e3).round() as i64);
    // an end is a line and whether it is the last point of it
    type End = (usize, bool);
    let mut ends: HashMap<_, Vec<End>> = HashMap::new();
    for (i, (_, m)) in marks.iter().enumerate().skip(first) {
        let Mark::Line { pts, closed: false, weight, rgb, layer } = m else { continue };
        if *layer != super::CUT || pts.len() < 2 || key(pts[0]) == key(pts[pts.len() - 1]) {
            continue;
        }
        for (p, last) in [(pts[0], false), (pts[pts.len() - 1], true)] {
            ends.entry((key(p), weight.to_bits(), *rgb)).or_default().push((i, last));
        }
    }
    let mut next: HashMap<End, End> = HashMap::new();
    for v in ends.values() {
        if let [a, b] = v[..] {
            next.insert(a, b);
            next.insert(b, a);
        }
    }
    let mut gone = vec![false; marks.len()];
    for i in first..marks.len() {
        if gone[i] || !next.contains_key(&(i, false)) && !next.contains_key(&(i, true)) {
            continue;
        }
        let mut head = (i, false);
        while let Some(&(j, e)) = next.get(&head) {
            head = (j, !e);
            if j == i {
                break;
            }
        }
        let (mut at, mut run, mut path, mut round) = ((head.0, !head.1), vec![], Vec::<Pt>::new(), false);
        loop {
            let Mark::Line { pts, .. } = &marks[at.0].1 else { break };
            let skip = usize::from(!path.is_empty());
            if at.1 {
                path.extend(pts.iter().skip(skip));
            } else {
                path.extend(pts.iter().rev().skip(skip));
            }
            run.push(at.0);
            let Some(&(j, e)) = next.get(&at) else { break };
            if j == head.0 {
                round = true;
                break;
            }
            at = (j, !e);
        }
        if round {
            path.pop();
        }
        let keep = run.iter().copied().max().unwrap_or(i);
        run.iter().for_each(|&k| gone[k] = true);
        if let Mark::Line { pts, closed, .. } = &mut marks[keep].1 {
            (*pts, *closed) = (path, round);
        }
        // lines before `i` are done, one after it that was joined is not taken up again
        for &k in &run {
            next.remove(&(k, false));
            next.remove(&(k, true));
        }
        gone[keep] = false;
    }
    let mut k = 0;
    marks.retain(|_| {
        k += 1;
        !gone[k - 1]
    });
}

/// The tone of a thin layer in a detail: it is filled, a hatch has no room in it.
pub(super) fn film_gray(rings: &[Vec<Pt>], scale: f64) -> Option<u8> {
    let (_, _, su, sv) = detail_hatch::band(rings.first()?)?;
    let t = sv[1] - sv[0];
    (scale <= DETAIL_MAX && t <= paper_mm(FILM, scale) + 1e-6 && su[1] - su[0] > 2.0 * t).then_some(FILM_GRAY)
}

/// The step of the close hatch of a carrying part drawn with `pattern` at 1:`scale`: between the larger scales, that
/// show its material, and the small ones, that fill every cut solid. Dots show nothing in a thin band until detail scale.
pub(super) fn core_step(scale: f64, pattern: Option<&str>) -> Option<f64> {
    let shown = if pattern == Some("dots") { DETAIL_MAX } else { HATCH_SHOWN };
    (scale > shown && scale < set::POCHE_FROM).then_some(CORE_STEP)
}

/// Puts the tones of cut parts before the lines of `marks` from `first` on, so the tone of one
/// part never covers half the line it shares with the next.
pub(super) fn tones_first(marks: &mut [(Option<usize>, Mark)], first: usize) {
    let tone = |m: &Mark| matches!(m, Mark::Fill { gray: FILM_GRAY, rgb: None, layer, .. } if *layer == super::CUT);
    marks[first..].sort_by_key(|m| !tone(&m.1));
}

/// What the break lines of a view leave of it, on paper: a cut ends on the line that breaks it.
pub(super) fn window(prims: &[ViewPrim], tf: &dyn Fn((f64, f64)) -> Pt, mid: Pt) -> Option<Rect> {
    const FAR: f64 = 1e5;
    let mut w = [-FAR, -FAR, FAR, FAR];
    let mut any = false;
    for p in prims {
        let ViewPrim::Edge { table: "break", a, b, .. } = p else { continue };
        let (a, b) = (tf(*a), tf(*b));
        for k in 0..2 {
            // a straight stretch, not the notch
            if (a[k] - b[k]).abs() < 1e-6 && (a[1 - k] - b[1 - k]).abs() > 1e-6 {
                any = true;
                if a[k] < mid[k] {
                    w[k] = w[k].max(a[k]);
                } else {
                    w[k + 2] = w[k + 2].min(a[k]);
                }
            }
        }
    }
    any.then_some([w[0], w[1], w[2] - w[0], w[3] - w[1]])
}

/// Cuts the marks from `first` on to `w`.
pub(super) fn trim(marks: &mut Vec<(Option<usize>, Mark)>, first: usize, vp: usize, w: Rect) {
    let tail = marks.split_off(first);
    set::clip_marks(tail, marks, vp, w);
}

/// Strokes under the face of the ground from `a` to `b` on paper: threes at even steps.
pub(super) fn earth(a: Pt, b: Pt) -> Vec<[Pt; 2]> {
    let l = (b[0] - a[0]).hypot(b[1] - a[1]);
    if l < EARTH_STEP {
        return vec![];
    }
    let (a, b) = if a[0] <= b[0] { (a, b) } else { (b, a) };
    let u = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
    let n = ((l - 4.0) / EARTH_STEP).floor().max(0.0) as usize;
    let mut out = vec![];
    for i in 0..n {
        for k in 0..3 {
            let s = EARTH_LEN + 1.0 + i as f64 * EARTH_STEP + k as f64 * 1.2;
            let p = [a[0] + u[0] * s, a[1] + u[1] * s];
            let c = EARTH_LEN * std::f64::consts::FRAC_1_SQRT_2;
            out.push([p, [p[0] - c * (u[0] - u[1]), p[1] - c * (u[1] + u[0])]]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_dotted_core_is_hatched_alike_at_1_50_and_1_100() {
        use super::{core_step, CORE_STEP};
        for scale in [25.0, 50.0, 100.0] {
            assert_eq!(core_step(scale, Some("dots")), Some(CORE_STEP), "1:{scale}");
        }
        assert_eq!(core_step(20.0, Some("dots")), None);
        assert_eq!(core_step(200.0, Some("dots")), None);
        // a part whose own pattern is lines, or that draws none, keeps it so at 1:50
        for pattern in [Some("diagonal"), None] {
            assert_eq!(core_step(50.0, pattern), None);
            assert_eq!(core_step(100.0, pattern), Some(CORE_STEP));
        }
    }

    use super::*;

    fn line(kind: CutEdge, thin: f64, body: f64, core: bool) -> CutLine {
        CutLine { pts: vec![], closed: false, kind, thin, body, core }
    }

    #[test]
    fn a_layer_never_drowns_in_its_lines() {
        for standard in super::super::standards() {
            for scale in [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0] {
                let wt = super::super::weights(&standard, scale).unwrap();
                for t in [0.0002, 0.002, 0.0125, 0.015, 0.02, 0.06, 0.16, 0.3] {
                    // a layer between two others, one of them the carrying one
                    let sides = [line(CutEdge::Layer, t, 0.3, true), line(CutEdge::Layer, t, 0.3, false)];
                    let w: Vec<f64> = sides.iter().filter_map(|l| cut_pen(l, &wt, scale)).collect();
                    let paper = paper_mm(t, scale);
                    let left = paper - w.iter().sum::<f64>() / 2.0;
                    assert!(w.is_empty() || left >= 0.25, "{standard} 1:{scale}, {t} m: {left} mm of {paper} left between {w:?}");
                }
            }
        }
    }

    #[test]
    fn a_detail_has_a_weight_for_each_role() {
        let wt = super::super::weights("iso", 10.0).unwrap();
        let pen = |kind, thin, core| cut_pen(&line(kind, thin, 0.175, core), &wt, 10.0).unwrap();
        let carries = pen(CutEdge::Outer, 0.175, true);
        let layer = pen(CutEdge::Layer, 0.06, false);
        let film = pen(CutEdge::Outer, 0.015, false);
        assert!(carries >= 1.9 * layer && layer > film && film > wt.hatch, "{carries} {layer} {film} {}", wt.hatch);
        // small scales draw one contour, whatever finish the wall wears
        let wt = super::super::weights("iso", 100.0).unwrap();
        assert_eq!(cut_pen(&line(CutEdge::Outer, 0.015, 0.175, false), &wt, 100.0), Some(wt.cut));
        assert_eq!(cut_pen(&line(CutEdge::Layer, 0.015, 0.175, true), &wt, 100.0), None);
    }

    #[test]
    fn cut_lines_that_meet_are_one_line() {
        let cut = |pts: &[Pt], weight: f64| (Some(0), Mark::Line { pts: pts.to_vec(), closed: false, weight, rgb: None, layer: super::super::CUT });
        // an L of two walls, a lighter line that ends on it, and a square in four pieces
        let mut m = vec![
            cut(&[[0.0, 0.0], [10.0, 0.0]], 0.5),
            cut(&[[10.0, 0.0], [20.0, 0.0]], 0.25),
            cut(&[[10.0, 9.0], [10.0, 0.0]], 0.5),
            cut(&[[30.0, 0.0], [34.0, 0.0], [34.0, 4.0]], 0.5),
            cut(&[[30.0, 4.0], [34.0, 4.0]], 0.5),
            cut(&[[30.0, 4.0], [30.0, 0.0]], 0.5),
        ];
        stitch(&mut m, 0);
        let got: Vec<(usize, bool)> = m.iter().filter_map(|(_, x)| if let Mark::Line { pts, closed, .. } = x { Some((pts.len(), *closed)) } else { None }).collect();
        assert_eq!(got, [(2, false), (3, false), (4, true)], "{m:?}");
    }

    #[test]
    fn a_cut_wall_is_heavier_than_what_is_seen_however_thin() {
        for standard in ["iso", "gost"] {
            for scale in [50.0, 100.0, 200.0] {
                let wt = super::super::weights(standard, scale).unwrap();
                assert!(wt.cut >= 1.4 * wt.outline - 1e-9, "{standard} 1:{scale}: {} {}", wt.cut, wt.outline);
                for t in [0.05, 0.1, 0.2, 0.4] {
                    assert_eq!(wall_pen(&line(CutEdge::Outer, t, t, true), &wt, scale), Some(wt.cut), "{standard} 1:{scale}, {t} m");
                }
            }
        }
    }

    #[test]
    fn a_pen_set_of_the_project_keeps_its_weights() {
        let own = PenSet::from_profile("Own", "iso").unwrap();
        let w = super::super::pen_weights(Some(&own), "iso", 10.0).unwrap();
        assert_eq!(w.cut, own.weights(10.0).unwrap().cut);
        assert!(super::super::weights("iso", 10.0).unwrap().cut < w.cut);
    }

    #[test]
    fn a_cut_ends_on_its_break_line() {
        let edge = |a, b| ViewPrim::Edge { table: "break", element: 0, class: ddc_model::LineClass::Beyond, a, b };
        let prims = [edge((0.0, 9.0), (4.0, 9.0)), edge((4.0, 9.0), (4.5, 11.0)), edge((5.0, 9.0), (10.0, 9.0))];
        let w = window(&prims, &|p| [p.0, p.1], [5.0, 5.0]).unwrap();
        let mut marks = vec![(Some(0), Mark::Line { pts: vec![[3.0, 0.0], [3.0, 12.0]], closed: false, weight: 0.5, rgb: None, layer: super::super::CUT })];
        trim(&mut marks, 0, 0, w);
        let Mark::Line { pts, .. } = &marks[0].1 else { panic!() };
        assert!((pts[1][1] - 9.0).abs() < 1e-6 && pts[0][1] == 0.0, "{pts:?}");
        assert!(window(&[], &|p| [p.0, p.1], [0.0, 0.0]).is_none());
    }
}
