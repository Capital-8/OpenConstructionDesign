// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Pipe and duct runs cut for the workshop: pieces with their true cut length, the bars they are
//! nested on, and the balance against the centre line of the model. Every allowance is a setting
//! of the user; nothing here carries a standard's figure.

use std::collections::HashMap;

use ddc_geom::math::{v3, V3};
use ddc_geom::mep::{Domain, FittingKind, Piece, Shape};

use super::fab_spool::{self, Spool};
use super::{dedup_pts, read_run, MepNetwork};
use crate::{Error, Model};

const EPS: f64 = 1e-6;

/// How the ends of a piece are prepared: by the joint of its material and size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Joint {
    #[default]
    Weld,
    Flange,
    Thread,
    Press,
    Socket,
}

/// What a piece ends at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Nothing is connected: no gap, no preparation.
    Open,
    /// A connection of a component.
    Port,
    Elbow,
    Tee,
    Cross,
    Transition,
    Cap,
    /// Another run carries straight on.
    Run,
    /// A joint made because the bar or the section ends.
    Cut,
}

/// The allowances of one material and size; `None` stands for every one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rule {
    pub material: Option<String>,
    pub dn: Option<u32>,
    pub joint: Joint,
    /// Root gap or gasket at a joint, m.
    pub gap: f64,
    /// How far the pipe goes into the fitting or coupling, m.
    pub insertion: f64,
    /// Centre to face of a fitting, where it is not what the model draws, m.
    pub takeoff: Vec<(End, f64)>,
    pub kg_per_m: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// Length of a stock bar, m.
    pub stock: f64,
    /// Lost at the ends of a bar, m.
    pub trim: f64,
    /// Lost by one saw cut, m.
    pub kerf: f64,
    /// A rest of at least this length is kept, m.
    pub remnant: f64,
    /// No piece of a split run is shorter, m.
    pub min_piece: f64,
    /// Length of a duct section, m.
    pub section: f64,
    /// kg/m3 by material, for the weight where no rule states kg/m.
    pub density: Vec<(String, f64)>,
    /// What a spool has to fit on, three sides in any order, m.
    pub vehicle: Option<[f64; 3]>,
    /// What it has to get through, width and height, m.
    pub door: Option<[f64; 2]>,
    pub rules: Vec<Rule>,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { stock: 6.0, trim: 0.0, kerf: 0.0, remnant: 0.5, min_piece: 0.1, section: 1.5, density: vec![], vehicle: None, door: None, rules: vec![] }
    }
}

impl Rules {
    /// The most particular rule that fits; material counts before size.
    pub fn rule(&self, material: Option<&str>, dn: Option<u32>) -> Rule {
        self.rules
            .iter()
            .filter(|r| r.material.is_none() || r.material.as_deref() == material)
            .filter(|r| r.dn.is_none() || r.dn == dn)
            .max_by_key(|r| (r.material.is_some(), r.dn.is_some()))
            .cloned()
            .unwrap_or_default()
    }
}

/// One side of a straight: the station of the fitting's centre (or of the end itself) along the
/// run, what is there, and how far the drawn fitting reaches from that centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Side {
    pub at: f64,
    pub end: End,
    pub takeoff: f64,
    /// A joint of two runs: the other one counts its weld.
    pub other: bool,
    /// Only the drawn length holds here: an elbow that is not 90 degrees, or a corner that also
    /// changes size. The rules' take-offs are for 90 degrees and one size.
    pub drawn: bool,
}

/// A run as the model draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub run: i64,
    pub duct: bool,
    pub material: Option<String>,
    pub dn: Option<u32>,
    pub size: String,
    /// Length of the centre line, m.
    pub axis: f64,
    /// Outer diameter and wall of a round section, m.
    pub round: Option<(f64, f64)>,
    /// Largest size across the section, m.
    pub across: f64,
    /// The centre line, m.
    pub pts: Vec<V3>,
    pub straights: Vec<(Side, Side)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CutPiece {
    pub run: i64,
    /// Stations of the piece's faces along the run, m.
    pub s0: f64,
    pub s1: f64,
    /// The length to saw, m.
    pub cut: f64,
    pub ends: (End, End),
    /// Stations of what stands at the two faces.
    pub at: (f64, f64),
    pub joint: Joint,
    pub material: Option<String>,
    pub size: String,
    pub duct: bool,
    pub kg: Option<f64>,
}

/// The welds of one joint, at a station of the run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weld {
    pub run: i64,
    pub s: f64,
    pub count: u32,
    /// Made on site, not in the workshop.
    pub site: bool,
}

/// `axis = cut + takeoff + gap - insertion + fittings`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Balance {
    pub axis: f64,
    pub cut: f64,
    pub takeoff: f64,
    pub gap: f64,
    pub insertion: f64,
    /// Centre line with no straight on it: inside fittings and between two of them.
    pub fittings: f64,
}

impl Balance {
    pub fn remainder(&self) -> f64 {
        self.axis - (self.cut + self.takeoff + self.gap - self.insertion + self.fittings)
    }
}

/// One stock bar and the pieces sawn from it (indices into the piece list).
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub material: Option<String>,
    pub size: String,
    pub pieces: Vec<usize>,
    /// Cut lengths with their saw cuts, m.
    pub used: f64,
    /// Rest worth keeping, m.
    pub remnant: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CutList {
    pub pieces: Vec<CutPiece>,
    /// Per run, in the order of the input.
    pub balance: Vec<(i64, Balance)>,
    pub bars: Vec<Bar>,
    /// Straights that leave no length to cut: (run, station).
    pub no_room: Vec<(i64, f64)>,
    /// Of pipes, by the joint of the rule.
    pub welds: Vec<Weld>,
    pub spools: Vec<Spool>,
}

impl CutList {
    /// Stock bought less what ends up in pieces, m.
    pub fn waste(&self, rules: &Rules) -> f64 {
        let sawn: f64 = self.bars.iter().flat_map(|b| &b.pieces).map(|&i| self.pieces[i].cut).sum();
        self.bars.len() as f64 * rules.stock - sawn
    }
}

/// Cuts the straights of `lines` and nests the pipe pieces on bars.
pub fn cut_list(lines: &[Line], rules: &Rules) -> CutList {
    let mut out = CutList::default();
    for l in lines {
        let rule = rules.rule(l.material.as_deref(), l.dn);
        let kg_m = rule.kg_per_m.or_else(|| {
            let (d, wall) = l.round.filter(|r| r.1 > 0.0)?;
            let rho = rules.density.iter().find(|x| Some(x.0.as_str()) == l.material.as_deref())?.1;
            let inner = (d - 2.0 * wall).max(0.0);
            Some(std::f64::consts::FRAC_PI_4 * (d * d - inner * inner) * rho)
        });
        let max = if l.duct { rules.section } else { rules.stock - rules.trim };
        let mut b = Balance { axis: l.axis, fittings: l.axis, ..Balance::default() };
        for &(a, z) in &l.straights {
            let reach = |s: Side| rule.takeoff.iter().find(|t| t.0 == s.end && !s.drawn).map_or(s.takeoff, |t| t.1);
            let (ta, tz) = (reach(a), reach(z));
            let (from, to) = (a.at + ta, z.at - tz);
            // two runs that carry on share one joint between them
            let share = |e: End| match e {
                End::Open => 0.0,
                End::Run => 0.5,
                _ => 1.0,
            };
            let deep = |e: End| if e == End::Open { 0.0 } else { rule.insertion };
            let (ga, gz) = (rule.gap * share(a.end), rule.gap * share(z.end));
            let (ia, iz) = (deep(a.end), deep(z.end));
            let need = to - from - ga - gz + ia + iz;
            let each = rule.gap - 2.0 * rule.insertion;
            // couplings that take half a piece from each side never add up to the length
            if need <= EPS || max <= EPS || (need > max && max + each <= EPS) {
                out.no_room.push((l.run, from));
                continue;
            }
            // `each`: one joint inside the straight takes a gap and gives two insertions
            let mut n = 1usize;
            while need - (n - 1) as f64 * each > n as f64 * max + EPS && n < 100_000 {
                n += 1;
            }
            let total = need - (n - 1) as f64 * each;
            let mut cuts = vec![max.min(total); n];
            cuts[n - 1] = total - max * (n - 1) as f64;
            // never nothing or less: the gap of the last joint can eat a millimetre's remainder
            let least = rules.min_piece.max(0.001);
            if n > 1 && cuts[n - 1] < least {
                cuts[n - 2] -= least - cuts[n - 1];
                cuts[n - 1] = least;
            }
            let mut s = from + ga - ia;
            for (k, &cut) in cuts.iter().enumerate() {
                let first = if k == 0 { a.end } else { End::Cut };
                let last = if k + 1 == n { z.end } else { End::Cut };
                out.pieces.push(CutPiece {
                    run: l.run,
                    s0: s,
                    s1: s + cut,
                    cut,
                    ends: (first, last),
                    at: (if k == 0 { a.at } else { s }, if k + 1 == n { z.at } else { s + cut }),
                    joint: rule.joint,
                    material: l.material.clone(),
                    size: l.size.clone(),
                    duct: l.duct,
                    kg: kg_m.map(|k| k * cut),
                });
                s += cut + each;
                b.cut += cut;
            }
            if !l.duct {
                welds_of(&mut out.welds, l.run, &rule, (a, z), &out.pieces[out.pieces.len() - n..]);
            }
            b.takeoff += ta + tz;
            b.gap += ga + gz + (n - 1) as f64 * rule.gap;
            b.insertion += ia + iz + (n - 1) as f64 * 2.0 * rule.insertion;
            b.fittings -= z.at - a.at;
        }
        out.balance.push((l.run, b));
    }
    out.bars = nest(&out.pieces, rules);
    fab_spool::group(lines, &mut out, rules);
    out
}

/// A butt joint is one weld; a flange or a socket is welded to each pipe end; thread and press none.
fn welds_of(out: &mut Vec<Weld>, run: i64, rule: &Rule, sides: (Side, Side), pieces: &[CutPiece]) {
    let per_end = match rule.joint {
        Joint::Weld => false,
        Joint::Flange | Joint::Socket => true,
        Joint::Thread | Joint::Press => return,
    };
    let weld = |s: f64, count: u32| Weld { run, s, count, site: false };
    let mut at_end = |side: Side, s: f64| {
        let shared = side.end == End::Run && !per_end;
        // two straights of one run that meet without a fitting share the joint too
        let had = shared && out.iter().any(|w| w.run == run && (w.s - s).abs() <= rule.gap + 1e-3);
        if side.end != End::Open && !had && !(shared && side.other) {
            out.push(weld(s, 1));
        }
    };
    let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else { return };
    at_end(sides.0, first.s0);
    at_end(sides.1, last.s1);
    for w in pieces.windows(2) {
        out.push(weld((w[0].s1 + w[1].s0) / 2.0, if per_end { 2 } else { 1 }));
    }
}

/// First fit, longest first, per material and size.
fn nest(pieces: &[CutPiece], rules: &Rules) -> Vec<Bar> {
    let mut order: Vec<usize> = (0..pieces.len()).filter(|&i| !pieces[i].duct).collect();
    order.sort_by(|&a, &b| pieces[b].cut.total_cmp(&pieces[a].cut).then(a.cmp(&b)));
    // the last piece of a bar needs no saw cut after it
    let room = rules.stock - rules.trim + rules.kerf;
    let mut bars: Vec<Bar> = vec![];
    let mut of: HashMap<(Option<String>, String), Vec<usize>> = HashMap::new();
    for i in order {
        let p = &pieces[i];
        let take = p.cut + rules.kerf;
        let list = of.entry((p.material.clone(), p.size.clone())).or_default();
        let k = match list.iter().copied().find(|&k| bars[k].used + take <= room + EPS) {
            Some(k) => k,
            None => {
                bars.push(Bar { material: p.material.clone(), size: p.size.clone(), pieces: vec![], used: 0.0, remnant: None });
                list.push(bars.len() - 1);
                bars.len() - 1
            }
        };
        bars[k].pieces.push(i);
        bars[k].used += take;
    }
    for b in &mut bars {
        let rest = rules.stock - rules.trim - b.used;
        b.remnant = (rest >= rules.remnant - EPS).then_some(rest);
    }
    bars
}

/// Station of the point of `line` nearest to `p`, and its distance from the line.
fn station(line: &[V3], p: V3) -> (f64, f64) {
    let (mut best, mut s) = ((0.0, f64::MAX), 0.0);
    for w in line.windows(2) {
        let d = w[1] - w[0];
        let len = d.len();
        if len > EPS {
            let t = ((p - w[0]).dot(d) / (len * len)).clamp(0.0, 1.0);
            let off = (w[0] + d * t - p).len();
            if off < best.1 {
                best = (s + t * len, off);
            }
        }
        s += len;
    }
    best
}

fn end_of(k: &FittingKind) -> End {
    match k {
        FittingKind::Elbow => End::Elbow,
        FittingKind::Tee => End::Tee,
        FittingKind::Cross => End::Cross,
        FittingKind::Transition => End::Transition,
        FittingKind::Cap => End::Cap,
    }
}

impl Model {
    /// The pipe and duct runs as [`cut_list`] takes them.
    pub fn fab_lines(&self, system: Option<i64>) -> Result<Vec<Line>, Error> {
        let net: MepNetwork = self.mep_network(system)?;
        let mut out = vec![];
        // turns of the drawn elbows at their corners
        let elbows: Vec<(V3, f64)> = net
            .pieces
            .iter()
            .filter_map(|x| match x.1 {
                Piece::Elbow { corner, angle, .. } => Some((corner, angle)),
                _ => None,
            })
            .collect();
        for run in self.mep_runs(system)? {
            let spec = read_run(&self.db, run)?;
            if !matches!(spec.section.domain, Domain::Pipe | Domain::Duct) {
                continue;
            }
            let pts = dedup_pts(spec.pts());
            let axis: f64 = pts.windows(2).map(|w| (w[1] - w[0]).len()).sum();
            // where something can stand: nodes of the network, then corners of the run itself
            let mut marks: Vec<(f64, Option<End>, bool)> = vec![];
            for n in net.nodes.iter().filter(|n| n.arms.iter().any(|a| a.0 == run)) {
                let (s, _) = station(&pts, v3(n.at.0, n.at.1, n.at.2));
                let end = match (&n.port, &n.fitting) {
                    (Some(_), _) => End::Port,
                    (None, Some(k)) => end_of(k),
                    (None, None) if n.arms.len() > 1 => End::Run,
                    (None, None) => End::Open,
                };
                let other = end == End::Run && n.arms.iter().map(|a| a.0).min() != Some(run);
                marks.push((s, Some(end), other));
            }
            let mut s = 0.0;
            for w in pts.windows(2) {
                if s > EPS {
                    marks.push((s, None, false));
                }
                s += (w[1] - w[0]).len();
            }
            let mut spans: Vec<(f64, f64)> = net
                .pieces
                .iter()
                .filter(|x| x.0 == run && matches!(x.1, Piece::Straight { .. }))
                .map(|x| {
                    let (a, b) = x.1.ends();
                    let (a, b) = (station(&pts, a).0, station(&pts, b).0);
                    (a.min(b), a.max(b))
                })
                .filter(|x| x.1 - x.0 > EPS)
                .collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let straights = spans
                .iter()
                .enumerate()
                .map(|(i, &(a, b))| {
                    let low = if i == 0 { 0.0 } else { spans[i - 1].1 };
                    let high = spans.get(i + 1).map_or(axis, |x| x.0);
                    let side = |face: f64, from: f64, to: f64| {
                        // the mark nearest the face; a node says more than a corner
                        let mark = marks
                            .iter()
                            .filter(|m| m.0 >= from - 1e-3 && m.0 <= to + 1e-3)
                            .min_by(|x, y| (x.0 - face).abs().total_cmp(&(y.0 - face).abs()).then(x.1.is_none().cmp(&y.1.is_none())));
                        let (at, mut end, other) = mark.map_or((face, End::Run, false), |m| (m.0, m.1.unwrap_or(End::Elbow), m.2));
                        let corner = fab_spool::point(&pts, at);
                        let turn = elbows.iter().find(|e| (e.0 - corner).len() < 1e-3).map(|e| e.1);
                        let square = turn.map_or(true, |t| (t - std::f64::consts::FRAC_PI_2).abs() < 0.02);
                        // a node names its last fitting: at a corner that changes size, the transition
                        let resized = turn.is_some() && end == End::Transition;
                        if resized {
                            end = End::Elbow;
                        }
                        // a corner that takes no length is no fitting
                        let end = if end == End::Elbow && (face - at).abs() < EPS { End::Run } else { end };
                        Side { at, end, takeoff: (face - at).abs(), other, drawn: resized || !square }
                    };
                    (side(a, low, a), side(b, b, high))
                })
                .collect();
            let round = match spec.section.shape {
                Shape::Round { d } => Some((d, spec.section.wall)),
                _ => None,
            };
            let across = match spec.section.shape {
                Shape::Round { d } => d,
                Shape::Rect { w, h } | Shape::Oval { w, h } => w.max(h),
            };
            out.push(Line {
                run,
                duct: spec.section.domain == Domain::Duct,
                material: spec.material.map(|m| m.name().to_string()),
                dn: spec.dn,
                size: spec.size_label(),
                axis,
                round,
                across,
                pts,
                straights,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "fab_tests.rs"]
mod tests;
