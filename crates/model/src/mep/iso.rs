// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! An isometric of some runs, computed from the model: 30 degree axes, not to scale where a
//! piece would be too short to read, labels placed so that none covers another, and the parts
//! list on the same sheet. Nothing is stored. Coordinates are sheet millimetres, y upwards.

use std::collections::BTreeMap;

use ddc_geom::component::PortSide;
use ddc_geom::math::{v3, V3};
use ddc_geom::mep::{FittingKind, Piece, Shape};

use super::{RunSpec, PORT_TOL};
use crate::{feet_inches, level_in_feet, Error, Model};

/// A piece numbered elsewhere: stations in metres along the run axis from its start.
#[derive(Clone, Debug, PartialEq)]
pub struct IsoPiece {
    pub number: String,
    pub run: i64,
    pub s0: f64,
    pub s1: f64,
    /// Cut length, m.
    pub cut: f64,
    /// Spool it belongs to; empty for none.
    pub spool: String,
}

/// Sheet sizes, landscape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IsoPaper {
    A4,
    #[default]
    A3,
    A2,
}

impl IsoPaper {
    /// Width and height, mm.
    pub fn size(self) -> (f64, f64) {
        match self {
            IsoPaper::A4 => (297.0, 210.0),
            IsoPaper::A3 => (420.0, 297.0),
            IsoPaper::A2 => (594.0, 420.0),
        }
    }

    /// The drawing that fits on a project sheet of `paper`: the size below it.
    pub fn on_sheet(paper: &str) -> IsoPaper {
        match paper {
            "A0" | "A1" => IsoPaper::A2,
            "A2" => IsoPaper::A3,
            _ => IsoPaper::A4,
        }
    }

    /// The project sheet a drawing of this size is put on: paper name, width and height, mm.
    pub(crate) fn carrier(self) -> (&'static str, f64, f64) {
        match self {
            IsoPaper::A4 => ("A3", 420.0, 297.0),
            IsoPaper::A3 => ("A2", 594.0, 420.0),
            IsoPaper::A2 => ("A1", 841.0, 594.0),
        }
    }

    /// Drawing area left of the parts list: x0, y0, x1, y1.
    fn area(self) -> [f64; 4] {
        let (w, h) = self.size();
        [10.0, 16.0, w - LIST, h - 10.0]
    }
}

/// `count` welds at station `s` of a run.
#[derive(Clone, Debug, PartialEq)]
pub struct IsoWeld {
    pub run: i64,
    pub s: f64,
    pub count: u32,
    pub site: bool,
}

/// What the drawing writes, in the language of the project; `{n}` and `{total}` are filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct IsoWords {
    /// Feet and inches, where the project has not chosen its units.
    pub imperial: bool,
    /// `note`, `length` and `cut` without a unit, for feet and inches.
    pub note_plain: String,
    pub length_plain: String,
    pub cut_plain: String,
    pub north: String,
    pub note: String,
    pub nts: String,
    pub sheet: String,
    pub see: String,
    pub slope: String,
    pub level: String,
    pub part: String,
    pub size: String,
    pub qty: String,
    pub length: String,
    pub piece: String,
    pub cut: String,
    pub straight: String,
    pub elbow: String,
    pub tee: String,
    pub cross: String,
    pub transition: String,
    pub cap: String,
    pub insulation: String,
    pub equipment: String,
}

impl Default for IsoWords {
    fn default() -> Self {
        let t = String::from;
        IsoWords {
            north: t("N"),
            imperial: false,
            note_plain: "CL: centre line. Cut lengths are in the list.".into(),
            length_plain: "Length".into(),
            cut_plain: "Cut".into(),
            note: t("CL: centre line, mm. Cut lengths are in the list."),
            nts: t("~ not to scale   * direction not true"),
            sheet: t("sheet {n} of {total}"),
            see: t("see sheet {n}"),
            slope: t("slope"),
            level: t("EL"),
            part: t("Part"),
            size: t("Size"),
            qty: t("Qty"),
            length: t("Length, m"),
            piece: t("Piece"),
            cut: t("Cut, mm"),
            straight: t("Straight"),
            elbow: t("Elbow"),
            tee: t("Tee"),
            cross: t("Cross"),
            transition: t("Transition"),
            cap: t("Cap"),
            insulation: t("Insulation"),
            equipment: t("Equipment"),
        }
    }
}

impl IsoWords {
    /// The words from a catalog: `text` answers a key.
    pub fn from_text(text: &dyn Fn(&str) -> String) -> IsoWords {
        IsoWords {
            imperial: false,
            note_plain: text("mep.iso.note_plain"),
            length_plain: text("mep.iso.length_plain"),
            cut_plain: text("mep.iso.cut_plain"),
            north: text("sheets.std.iso.north"),
            note: text("mep.iso.note"),
            nts: text("mep.iso.nts"),
            sheet: text("mep.iso.sheet"),
            see: text("mep.iso.see"),
            slope: text("mep.iso.slope"),
            level: text("mep.iso.level"),
            part: text("asm.col.part"),
            size: text("mep.col.size"),
            qty: text("sheets.std.gost.qty"),
            length: text("mep.col.length"),
            piece: text("mep.iso.piece"),
            cut: text("mep.iso.cut"),
            straight: text("mep.iso.straight"),
            elbow: text("elem.mep_fitting.kind.elbow"),
            tee: text("elem.mep_fitting.kind.tee"),
            cross: text("elem.mep_fitting.kind.cross"),
            transition: text("elem.mep_fitting.kind.transition"),
            cap: text("elem.mep_fitting.kind.cap"),
            insulation: text("mep.insulation"),
            equipment: text("tool.equipment"),
        }
    }

    /// The word for the `kind` of a parts row.
    pub fn kind<'a>(&'a self, kind: &'a str) -> &'a str {
        match kind {
            "pipe" => &self.straight,
            "elbow" => &self.elbow,
            "tee" => &self.tee,
            "cross" => &self.cross,
            "transition" => &self.transition,
            "cap" => &self.cap,
            "insulation" => &self.insulation,
            "equipment" => &self.equipment,
            "piece" => &self.piece,
            other => other,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IsoReq {
    pub runs: Vec<i64>,
    /// Empty: every straight piece is numbered here, P1 on, with its length between fittings.
    pub pieces: Vec<IsoPiece>,
    pub welds: Vec<IsoWeld>,
    pub paper: IsoPaper,
    pub words: IsoWords,
    /// Draw only where `pieces` lie; the stretches (run, s0, s1) given here belong to others.
    pub only: Option<Vec<(i64, f64, f64)>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IsoStyle {
    Pipe,
    Symbol,
    Thin,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IsoLine {
    pub a: (f64, f64),
    pub b: (f64, f64),
    pub style: IsoStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IsoTextKind {
    /// `CL` and the centre-line length, mm; then ~ for a leg drawn not to scale, * for one drawn off its direction.
    Dim,
    Piece,
    Size,
    Level,
    Tag,
    Note,
    Table,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IsoText {
    /// Lower left corner.
    pub at: (f64, f64),
    pub text: String,
    /// Letter height, mm.
    pub h: f64,
    pub kind: IsoTextKind,
}

impl IsoText {
    /// [x0, y0, x1, y1]; the width is an estimate that errs on the wide side.
    pub fn bounds(&self) -> [f64; 4] {
        let w = text_width(&self.text, self.h);
        [self.at.0, self.at.1, self.at.0 + w, self.at.1 + self.h]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IsoSheet {
    /// Width and height, mm.
    pub size: (f64, f64),
    pub lines: Vec<IsoLine>,
    pub texts: Vec<IsoText>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IsoRow {
    /// pipe | elbow | tee | cross | transition | cap | insulation | equipment | piece
    pub kind: &'static str,
    /// Number of a piece; empty for the other rows.
    pub number: String,
    pub spool: String,
    pub size: String,
    pub count: usize,
    /// Centre-line length, m, or the cut length of a piece; 0 for counted things.
    pub length: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IsoDrawing {
    /// Lengths and sizes are written in feet and inches.
    pub imperial: bool,
    pub sheets: Vec<IsoSheet>,
    pub parts: Vec<IsoRow>,
    /// Given pieces and welds that lie on no drawn stretch.
    pub unplaced: Vec<String>,
}

/// Width kept for the parts list.
const LIST: f64 = 128.0;
/// Drawing area one leg with its labels takes, mm².
const LEG_ROOM: f64 = 4000.0;
/// Smallest fit of a sheet that keeps the shortest leg readable.
const LEAST_FIT: f64 = 0.65;
const ROW: f64 = 4.0;
/// Pieces of one leg labelled one by one; more are written as a range.
const LABELLED: usize = 6;
const SOURCE: u8 = 1;
const SINK: u8 = 2;
/// Drawn length of a metre, and the limits that keep a leg readable, before the sheet is fitted.
const PER_M: f64 = 20.0;
const SHORTEST: f64 = 16.0;
const LONGEST: f64 = 70.0;
const TEXT: f64 = 2.5;
const GAP: f64 = 1.6;

type P = (f64, f64);

/// A leg between two nodes: a stretch of a run, or a device that joins two of them.
struct Leg {
    u: usize,
    v: usize,
    pipe: Option<Stretch>,
    /// Whether the medium is followed through: not through a device whose connectors say their way.
    through: bool,
}

#[derive(Clone, Copy)]
struct Stretch {
    run: i64,
    s0: f64,
    s1: f64,
}

struct Device {
    comp: i64,
    name: String,
    node: usize,
}

fn text_width(s: &str, h: f64) -> f64 {
    // East Asian letters are as wide as they are high
    s.chars().map(|c| if c >= '\u{2e80}' { 1.05 } else { 0.65 }).sum::<f64>() * h + 0.4
}

/// `s` shortened to `room` mm.
fn clip(mut s: String, h: f64, room: f64) -> String {
    if text_width(&s, h) > room {
        while !s.is_empty() && text_width(&s, h) > room - h {
            s.pop();
        }
        s.push('\u{2026}');
    }
    s
}

/// A bare number is boxed on the drawing, so that it does not read as a length.
fn tagged(number: &str) -> String {
    if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
        format!("[{number}]")
    } else {
        number.into()
    }
}

/// The cut length of the stretch `a`..`b` from the straights of its network; None when the
/// fittings take it up whole.
fn leg_cut(straights: &[(i64, V3, V3)], run: i64, a: V3, b: V3) -> Option<f64> {
    let len = (b - a).len();
    let d = (b - a).normalized();
    let inside = |m: V3| {
        let t = (m - a).dot(d);
        t > 0.0 && t < len && (a + d * t - m).len() < PORT_TOL
    };
    let cut: f64 = straights
        .iter()
        .filter(|x| x.0 == run && inside((x.1 + x.2) * 0.5))
        .map(|x| (x.2 - x.1).len())
        .sum();
    (cut > PORT_TOL).then(|| cut.min(len))
}

/// A part of the network that would lie over an earlier one is moved right of them all.
fn settle(pos: &mut [Option<P>], part: &[usize], placed: &mut Vec<[f64; 4]>) {
    if part.is_empty() {
        return;
    }
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for p in part.iter().filter_map(|&k| pos[k]) {
        b = [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)];
    }
    let near = |q: &[f64; 4]| b[0] < q[2] + 12.0 && q[0] < b[2] + 12.0 && b[1] < q[3] + 12.0 && q[1] < b[3] + 12.0;
    if placed.iter().any(near) {
        let dx = placed.iter().map(|q| q[2]).fold(f64::MIN, f64::max) + 30.0 - b[0];
        for &k in part {
            if let Some(p) = &mut pos[k] {
                p.0 += dx;
            }
        }
        b = [b[0] + dx, b[1], b[2] + dx, b[3]];
    }
    placed.push(b);
}

fn add(a: P, b: P, k: f64) -> P {
    (a.0 + b.0 * k, a.1 + b.1 * k)
}

fn sub(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}

fn unit(a: P) -> P {
    let l = a.0.hypot(a.1);
    if l > 1e-9 {
        (a.0 / l, a.1 / l)
    } else {
        (1.0, 0.0)
    }
}

/// Screen position of a direction or point, true north turned to +y of the plan.
fn project(p: V3, north_deg: f64) -> P {
    let (s, c) = (-north_deg.to_radians()).sin_cos();
    let (x, y) = (p.x * c - p.y * s, p.x * s + p.y * c);
    let k = 30f64.to_radians();
    ((x - y) * k.cos(), (x + y) * k.sin() + p.z)
}

/// How near the viewer a point is.
fn nearness(p: V3, north_deg: f64) -> f64 {
    let (s, c) = (-north_deg.to_radians()).sin_cos();
    p.z - (p.x * c - p.y * s) - (p.x * s + p.y * c)
}

fn size_text(s: &RunSpec) -> String {
    match (s.dn, s.section.shape) {
        (Some(dn), _) => format!("DN{dn}"),
        (None, Shape::Round { d }) => format!("\u{d8}{:.0}", d * 1000.0),
        (None, shape) => {
            let (w, h) = shape.wh();
            format!("{:.0}x{:.0}", w * 1000.0, h * 1000.0)
        }
    }
}

/// A millimetre figure in inches, to the eighth.
fn inches(mm: f64) -> String {
    let e = (mm / 25.4 * 8.0).round() as i64;
    let (whole, fr) = (e / 8, e % 8);
    let frac = match fr {
        0 => return format!("{whole}\""),
        2 | 6 => format!("{}/4", fr / 2),
        4 => "1/2".to_string(),
        f => format!("{f}/8"),
    };
    match whole {
        0 => format!("{frac}\""),
        w => format!("{w} {frac}\""),
    }
}

/// A size label with its millimetre figures in inches; a DN designation stays as it is.
fn in_inches(label: &str) -> String {
    let mut out = String::new();
    let mut rest = label;
    while let Some(i) = rest.find(|c: char| c.is_ascii_digit()) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(tail.len());
        let figure = &tail[..end];
        match figure.parse::<f64>() {
            Ok(mm) if !out.ends_with("DN") => out.push_str(&inches(mm)),
            _ => out.push_str(figure),
        }
        rest = &tail[end..];
    }
    out + rest
}

struct Graph {
    nodes: Vec<V3>,
    legs: Vec<Leg>,
    specs: BTreeMap<i64, RunSpec>,
    devices: Vec<Device>,
    /// Nodes a medium leaves from ([`SOURCE`]) or arrives at ([`SINK`]).
    ports: BTreeMap<usize, u8>,
}

impl Graph {
    /// Keeps what carries one of `mine`, cut where a stretch of `others` begins.
    fn keep(&mut self, mine: &[IsoPiece], others: &[(i64, f64, f64)]) {
        let legs = std::mem::take(&mut self.legs);
        let mut used = vec![];
        let mut devices = vec![];
        for mut l in legs {
            let Some(st) = l.pipe else {
                devices.push(l);
                continue;
            };
            let over = |a: f64, b: f64| b.min(st.s1) - a.max(st.s0) > PORT_TOL;
            let on: Vec<&IsoPiece> = mine.iter().filter(|x| x.run == st.run && over(x.s0, x.s1)).collect();
            if on.is_empty() {
                continue;
            }
            let from = on.iter().map(|x| x.s0).fold(f64::MAX, f64::min);
            let to = on.iter().map(|x| x.s1).fold(f64::MIN, f64::max);
            let foreign: Vec<_> = others.iter().filter(|x| x.0 == st.run && over(x.1, x.2)).collect();
            let lo = if foreign.iter().any(|x| x.1 < from) { from.max(st.s0) } else { st.s0 };
            let hi = if foreign.iter().any(|x| x.2 > to) { to.min(st.s1) } else { st.s1 };
            let (a, b) = (self.nodes[l.u], self.nodes[l.v]);
            let at = |s: f64| a + (b - a) * ((s - st.s0) / (st.s1 - st.s0));
            if lo > st.s0 + PORT_TOL {
                l.u = self.node(at(lo));
            }
            if hi < st.s1 - PORT_TOL {
                l.v = self.node(at(hi));
            }
            l.pipe = Some(Stretch { run: st.run, s0: lo, s1: hi });
            used.extend([l.u, l.v]);
            self.legs.push(l);
        }
        self.legs.extend(devices.into_iter().filter(|l| used.contains(&l.u) || used.contains(&l.v)));
        for l in &self.legs {
            used.extend([l.u, l.v]);
        }
        self.devices.retain(|d| used.contains(&d.node));
    }

    fn node(&mut self, p: V3) -> usize {
        if let Some(k) = self.nodes.iter().position(|q| (*q - p).len() < PORT_TOL) {
            return k;
        }
        self.nodes.push(p);
        self.nodes.len() - 1
    }

    fn degree(&self, k: usize) -> usize {
        self.legs.iter().filter(|l| l.u == k || l.v == k).count()
    }

    /// Legs in the order they are walked, from a source outlet or else a free end.
    fn order(&self) -> Vec<usize> {
        let mut out = vec![];
        let mut seen = vec![false; self.legs.len()];
        let mut starts: Vec<usize> = (0..self.nodes.len()).collect();
        let source = |k: &usize| self.ports.get(k).is_some_and(|w| w & SOURCE != 0);
        starts.sort_by_key(|k| (!source(k), self.degree(*k) != 1, *k));
        for start in starts {
            let mut stack = vec![start];
            while let Some(at) = stack.pop() {
                let next = self.legs.iter().enumerate().find(|(i, l)| !seen[*i] && (l.u == at || l.v == at));
                if let Some((i, l)) = next {
                    seen[i] = true;
                    out.push(i);
                    stack.push(at);
                    stack.push(if l.u == at { l.v } else { l.u });
                }
            }
        }
        out
    }

    /// The connectors of one component that stand on nodes of the drawing.
    fn device(&mut self, comp: i64, name: String, found: &[(usize, Option<PortSide>)]) {
        let Some(&(first, _)) = found.first() else { return };
        let sided = found.iter().any(|f| f.1.is_some());
        for &(node, side) in found {
            let bit = match side {
                Some(PortSide::Outlet) => SOURCE,
                Some(PortSide::Inlet) => SINK,
                None => continue,
            };
            *self.ports.entry(node).or_default() |= bit;
        }
        let mut joined = vec![first];
        for &(node, _) in found {
            if !joined.contains(&node) {
                joined.push(node);
                // a device in the line: drawn between its joints, without a length
                self.legs.push(Leg { u: first, v: node, pipe: None, through: !sided });
            }
        }
        self.devices.push(Device { comp, name, node: first });
    }

    /// For each leg +1 when the medium runs from u to v, -1 the other way, 0 when the connectors
    /// on its two sides do not settle it (none, both ways, or a loop).
    fn flow(&self) -> Vec<i8> {
        let mut near: Vec<Vec<(usize, usize)>> = vec![vec![]; self.nodes.len()];
        for (i, l) in self.legs.iter().enumerate().filter(|(_, l)| l.through) {
            near[l.u].push((i, l.v));
            near[l.v].push((i, l.u));
        }
        let reach = |from: usize, without: usize| {
            let mut seen = vec![false; self.nodes.len()];
            seen[from] = true;
            let (mut todo, mut bits) = (vec![from], 0u8);
            while let Some(at) = todo.pop() {
                bits |= self.ports.get(&at).copied().unwrap_or(0);
                for &(i, other) in &near[at] {
                    if i != without && !seen[other] {
                        seen[other] = true;
                        todo.push(other);
                    }
                }
            }
            (bits, seen)
        };
        self.legs
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let (u, seen) = reach(l.u, i);
                if !l.through || seen[l.v] {
                    return 0;
                }
                let (v, _) = reach(l.v, i);
                let only = |a: u8, b: u8, bit: u8| a & bit != 0 && b & bit == 0;
                let on = only(u, v, SOURCE) || only(v, u, SINK);
                let back = only(v, u, SOURCE) || only(u, v, SINK);
                i8::from(on && !back) - i8::from(back && !on)
            })
            .collect()
    }
}

/// Places labels so that no two cover each other.
struct Labels {
    area: [f64; 4],
    taken: Vec<[f64; 4]>,
    lines: Vec<(P, P)>,
}

fn overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] + 0.3 && b[0] < a[2] + 0.3 && a[1] < b[3] + 0.3 && b[1] < a[3] + 0.3
}

fn crosses(r: [f64; 4], a: P, b: P) -> bool {
    let (d, mut t0, mut t1) = (sub(b, a), 0.0f64, 1.0f64);
    for (p, q) in [(-d.0, a.0 - r[0]), (d.0, r[2] - a.0), (-d.1, a.1 - r[1]), (d.1, r[3] - a.1)] {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return false;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    t0 <= t1
}

impl Labels {
    fn free(&self, r: [f64; 4], over_lines: bool) -> bool {
        r[0] >= self.area[0]
            && r[1] >= self.area[1]
            && r[2] <= self.area[2]
            && r[3] <= self.area[3]
            && !self.taken.iter().any(|t| overlap(r, *t))
            && (over_lines || !self.lines.iter().any(|l| crosses(r, l.0, l.1)))
    }

    /// Where a box of the label stands, as near `anchor` as there is room, `n` side first.
    fn spot(&self, anchor: P, n: P, w: f64, h: f64) -> P {
        let turns = [0.0f64, 180.0, 45.0, 135.0, 225.0, 315.0, 90.0, 270.0];
        for over_lines in [false, true] {
            for r in [1.2, 3.5, 6.5, 10.0, 15.0, 22.0, 30.0, 40.0] {
                for turn in turns {
                    let (s, c) = turn.to_radians().sin_cos();
                    let d = (n.0 * c - n.1 * s, n.0 * s + n.1 * c);
                    let mid = add(anchor, d, r + (w * d.0.abs() + h * d.1.abs()) / 2.0);
                    let at = (mid.0 - w / 2.0, mid.1 - h / 2.0);
                    if self.free([at.0, at.1, at.0 + w, at.1 + h], over_lines) {
                        return at;
                    }
                }
            }
        }
        // anywhere on the sheet, then below it
        let area = self.area;
        let mut y = area[3] - h;
        loop {
            let mut x = area[0];
            loop {
                let r = [x, y, x + w, y + h];
                if y >= area[1] && self.free(r, true) || y < area[1] && !self.taken.iter().any(|t| overlap(r, *t)) {
                    return (x, y);
                }
                x += 3.0;
                if x + w > area[2] {
                    break;
                }
            }
            y -= h + 0.8;
        }
    }

    fn put(&mut self, sheet: &mut IsoSheet, anchor: P, n: P, text: String, kind: IsoTextKind) {
        let (w, h) = (text_width(&text, TEXT), TEXT);
        let at = self.spot(anchor, n, w, h);
        let near = (anchor.0.clamp(at.0, at.0 + w), anchor.1.clamp(at.1, at.1 + h));
        if (near.0 - anchor.0).hypot(near.1 - anchor.1) > 8.0 {
            sheet.lines.push(IsoLine { a: anchor, b: near, style: IsoStyle::Thin });
        }
        self.taken.push([at.0, at.1, at.0 + w, at.1 + h]);
        sheet.texts.push(IsoText { at, text, h, kind });
    }
}

/// `a`..`b` with a gap around each parameter of `breaks`.
fn broken(sheet: &mut IsoSheet, a: P, b: P, mut breaks: Vec<f64>) {
    let d = sub(b, a);
    let half = GAP / d.0.hypot(d.1).max(1e-9);
    breaks.sort_by(f64::total_cmp);
    let mut from = 0.0;
    for t in breaks {
        if t - half > from {
            sheet.lines.push(IsoLine { a: add(a, d, from), b: add(a, d, t - half), style: IsoStyle::Pipe });
        }
        from = from.max(t + half);
    }
    if from < 1.0 {
        sheet.lines.push(IsoLine { a: add(a, d, from), b: add(a, d, 1.0), style: IsoStyle::Pipe });
    }
}

/// Parameters on both segments where they cross inside.
fn cross_at(a: P, b: P, c: P, d: P) -> Option<(f64, f64)> {
    let (r, s, q) = (sub(b, a), sub(d, c), sub(c, a));
    let den = r.0 * s.1 - r.1 * s.0;
    if den.abs() < 1e-9 {
        return None;
    }
    let t = (q.0 * s.1 - q.1 * s.0) / den;
    let u = (q.0 * r.1 - q.1 * r.0) / den;
    let inside = |x: f64| x > 0.02 && x < 0.98;
    (inside(t) && inside(u)).then_some((t, u))
}

fn stroke(sheet: &mut IsoSheet, pts: &[P]) {
    for w in pts.windows(2) {
        sheet.lines.push(IsoLine { a: w[0], b: w[1], style: IsoStyle::Symbol });
    }
}

impl Model {
    fn iso_graph(&self, runs: &[i64]) -> Result<Graph, Error> {
        let mut g = Graph {
            nodes: vec![],
            legs: vec![],
            specs: BTreeMap::new(),
            devices: vec![],
            ports: BTreeMap::new(),
        };
        for &id in runs {
            g.specs.insert(id, self.mep_run(id)?);
        }
        let ports = self.component_ports(None)?;
        // where another run or a connector ends inside a leg, the leg is cut there
        let mut joints: Vec<V3> = ports.iter().map(|p| v3(p.at.0, p.at.1, p.at.2)).collect();
        for s in g.specs.values() {
            let pts = s.pts();
            joints.extend(pts.first().into_iter().chain(pts.last()).copied());
        }
        let specs: Vec<(i64, Vec<V3>)> = g.specs.iter().map(|(k, s)| (*k, s.pts())).collect();
        for (run, pts) in specs {
            let mut s = 0.0;
            for w in pts.windows(2) {
                let (a, d) = (w[0], w[1] - w[0]);
                let l = d.len();
                if l < PORT_TOL {
                    continue;
                }
                let mut cuts: Vec<f64> = joints
                    .iter()
                    .filter_map(|p| {
                        let t = (*p - a).dot(d) / (l * l);
                        let off = (a + d * t - *p).len();
                        (off < PORT_TOL && t * l > PORT_TOL && (1.0 - t) * l > PORT_TOL).then_some(t)
                    })
                    .collect();
                cuts.sort_by(f64::total_cmp);
                cuts.dedup_by(|x, y| (*x - *y).abs() * l < PORT_TOL);
                let mut from = 0.0;
                for t in cuts.into_iter().chain([1.0]) {
                    let (u, v) = (g.node(a + d * from), g.node(a + d * t));
                    let pipe = Some(Stretch { run, s0: s + from * l, s1: s + t * l });
                    g.legs.push(Leg { u, v, pipe, through: true });
                    from = t;
                }
                s += l;
            }
        }
        let mut at_comp: BTreeMap<i64, Vec<(usize, Option<PortSide>)>> = BTreeMap::new();
        for p in &ports {
            let q = v3(p.at.0, p.at.1, p.at.2);
            if let Some(k) = g.nodes.iter().position(|n| (*n - q).len() < PORT_TOL) {
                at_comp.entry(p.comp).or_default().push((k, p.side));
            }
        }
        for (comp, found) in at_comp {
            let name: String = self.db.query_row(
                "SELECT f.name FROM comp c JOIN comp_type t ON t.id=c.ctype JOIN comp_family f ON f.id=t.family \
                 WHERE c.id=?1",
                [comp],
                |r| r.get(0),
            )?;
            g.device(comp, name, &found);
        }
        Ok(g)
    }

    /// The pieces and welds of the workshop lists on `runs`, numbered as those lists number them.
    pub fn mep_iso_fab(&self, runs: &[i64]) -> Result<(Vec<IsoPiece>, Vec<IsoWeld>), Error> {
        let (list, plan) = self.fab_preview(&self.fab_rules()?)?;
        let mut pieces: Vec<IsoPiece> = plan
            .iter()
            .filter(|p| runs.contains(&p.row.run))
            .filter_map(|p| {
                let cut = list.pieces.get(p.piece?)?.cut;
                let r = &p.row;
                let spool = r.spool.map_or_else(String::new, |n| format!("S{n}"));
                Some(IsoPiece { number: r.number.to_string(), run: r.run, s0: r.s0, s1: r.s1, cut, spool })
            })
            .collect();
        pieces.sort_by(|a, b| a.run.cmp(&b.run).then(a.s0.total_cmp(&b.s0)));
        let welds = list
            .welds
            .iter()
            .filter(|w| runs.contains(&w.run))
            .map(|w| IsoWeld { run: w.run, s: w.s, count: w.count, site: w.site })
            .collect();
        Ok((pieces, welds))
    }

    /// The isometric of a whole system, pieces numbered as the workshop lists number them.
    pub fn mep_iso_of_system(&self, system: i64, paper: IsoPaper, words: IsoWords) -> Result<IsoDrawing, Error> {
        let runs = self.mep_runs(Some(system))?;
        let (pieces, welds) = self.mep_iso_fab(&runs)?;
        self.mep_iso(&IsoReq { runs, pieces, welds, paper, words, only: None })
    }

    /// One drawing per spool of the workshop lists, named as the lists name it.
    pub fn mep_iso_spools(&self, paper: IsoPaper, words: IsoWords) -> Result<Vec<(String, IsoDrawing)>, Error> {
        let runs = self.mep_runs(None)?;
        let (pieces, welds) = self.mep_iso_fab(&runs)?;
        // a weld at an open joint lies up to the gap beyond the end of its piece
        let reach = self.fab_rules()?.rules.iter().map(|r| r.gap).fold(0.0, f64::max) + 0.001;
        let mut names: Vec<&String> = pieces.iter().map(|p| &p.spool).filter(|s| !s.is_empty()).collect();
        names.sort_by(|a, b| (a.len(), a).cmp(&(b.len(), b)));
        names.dedup();
        let mut out = vec![];
        for name in names {
            let (mine, others): (Vec<&IsoPiece>, Vec<&IsoPiece>) = pieces.iter().partition(|p| &p.spool == name);
            let mine: Vec<IsoPiece> = mine.into_iter().cloned().collect();
            let mut on: Vec<i64> = mine.iter().map(|p| p.run).collect();
            on.dedup();
            let joined = |w: &&IsoWeld| {
                mine.iter().any(|p| p.run == w.run && w.s >= p.s0 - reach && w.s <= p.s1 + reach)
            };
            let req = IsoReq {
                runs: on,
                welds: welds.iter().filter(joined).cloned().collect(),
                only: Some(others.iter().map(|p| (p.run, p.s0, p.s1)).collect()),
                pieces: mine,
                paper,
                words: words.clone(),
            };
            out.push((name.clone(), self.mep_iso(&req)?));
        }
        Ok(out)
    }

    /// The isometric of the runs of `req`, on as many sheets as it takes, each with the parts
    /// list of the whole.
    pub fn mep_iso(&self, req: &IsoReq) -> Result<IsoDrawing, Error> {
        let mut g = self.iso_graph(&req.runs)?;
        if let Some(others) = &req.only {
            g.keep(&req.pieces, others);
        }
        if g.legs.is_empty() {
            return Ok(IsoDrawing::default());
        }
        let north = self.true_north_deg();
        let imperial = self.display_units()?.map_or(req.words.imperial, |u| u == "imperial");
        let sized = |label: String| if imperial { in_inches(&label) } else { label };
        // a network that cannot be built is still drawn, without fitting symbols and cut lengths
        let mut fittings = vec![];
        let mut straights: Vec<(i64, V3, V3)> = vec![];
        let mut built = vec![];
        let mut systems: Vec<i64> = g.specs.values().map(|s| s.system).collect();
        systems.sort_unstable();
        systems.dedup();
        for sys in systems {
            let net = match self.mep_network(Some(sys)) {
                Ok(net) => net,
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(_) => continue,
            };
            built.push(sys);
            fittings.extend(net.fittings.iter().filter(|f| f.runs.iter().any(|r| g.specs.contains_key(r))).cloned());
            for (run, piece, _) in &net.pieces {
                if let Piece::Straight { a, b, .. } = piece {
                    straights.push((*run, *a, *b));
                }
            }
        }
        if req.only.is_some() {
            let at_leg = |f: V3| g.legs.iter().any(|l| (g.nodes[l.u] - f).len() < 0.05 || (g.nodes[l.v] - f).len() < 0.05);
            fittings.retain(|f| at_leg(v3(f.at.0, f.at.1, f.at.2)));
        }
        let order = g.order();
        let way = g.flow();

        // positions: each leg keeps its direction, its length is held readable
        let drawn = |l: f64| (l * PER_M).clamp(SHORTEST, LONGEST);
        let mut pos: Vec<Option<P>> = vec![None; g.nodes.len()];
        let (mut part, mut placed) = (vec![], vec![]);
        for &i in &order {
            let l = &g.legs[i];
            if pos[l.u].is_none() && pos[l.v].is_none() {
                settle(&mut pos, &part, &mut placed);
                let p = project(g.nodes[l.u], north);
                pos[l.u] = Some((p.0 * PER_M, p.1 * PER_M));
                part = vec![l.u];
            }
            let (from, to) = match (pos[l.u], pos[l.v]) {
                (Some(_), None) => (l.u, l.v),
                (None, Some(_)) => (l.v, l.u),
                _ => continue,
            };
            let d = g.nodes[to] - g.nodes[from];
            let len = d.len();
            let along = project(d * (1.0 / len.max(1e-9)), north);
            pos[to] = pos[from].map(|p| add(p, along, drawn(len)));
            part.push(to);
        }
        settle(&mut pos, &part, &mut placed);
        let pos: Vec<P> = pos.into_iter().map(|p| p.unwrap_or((0.0, 0.0))).collect();

        // pieces numbered here: every stretch of pipe in walking order
        let mut own = BTreeMap::new();
        if req.pieces.is_empty() {
            for &i in &order {
                if let Some(s) = g.legs[i].pipe {
                    let (a, b) = (g.nodes[g.legs[i].u], g.nodes[g.legs[i].v]);
                    // the centre line stands in only where the network could not be built
                    let cut = if built.contains(&g.specs[&s.run].system) {
                        leg_cut(&straights, s.run, a, b)
                    } else {
                        Some((b - a).len())
                    };
                    if let Some(cut) = cut {
                        let n = own.len() + 1;
                        own.insert(i, (format!("P{n}"), cut));
                    }
                }
            }
        }

        // parts of the whole
        let mut rows: BTreeMap<(usize, &'static str, String), (usize, f64)> = BTreeMap::new();
        let mut count = |rank: usize, kind: &'static str, size: String, length: f64| {
            let e = rows.entry((rank, kind, size)).or_default();
            e.0 += 1;
            e.1 += length;
        };
        for &i in &order {
            let Some(s) = g.legs[i].pipe else { continue };
            let spec = &g.specs[&s.run];
            count(0, "pipe", sized(size_text(spec)), s.s1 - s.s0);
            if spec.section.insulation > 0.0 {
                let t = sized(format!("{} {:.0}", size_text(spec), spec.section.insulation * 1000.0));
                count(3, "insulation", t, s.s1 - s.s0);
            }
        }
        for f in &fittings {
            count(1, f.kind.name(), sized(f.size.clone()), 0.0);
        }
        let mut seen = vec![];
        for d in &g.devices {
            if !seen.contains(&d.comp) {
                seen.push(d.comp);
                count(2, "equipment", d.name.clone(), 0.0);
            }
        }
        let mut parts: Vec<IsoRow> = rows
            .into_iter()
            .map(|((_, kind, size), (count, length))| IsoRow {
                kind,
                number: String::new(),
                spool: String::new(),
                size,
                count,
                length,
            })
            .collect();
        let totals = parts.len();
        // the cut pieces of each leg: numbered here, or given from outside
        let piece = |number: &str, run: i64, cut: f64| IsoRow {
            kind: "piece",
            number: number.into(),
            spool: String::new(),
            size: sized(size_text(&g.specs[&run])),
            count: 1,
            length: cut,
        };
        let cut_of = |i: usize| -> Vec<(f64, IsoRow)> {
            let Some(st) = g.legs[i].pipe else { return vec![] };
            if req.pieces.is_empty() {
                return own.get(&i).map(|(number, cut)| (0.35, piece(number, st.run, *cut))).into_iter().collect();
            }
            let mine = req.pieces.iter().filter(|x| x.run == st.run);
            mine.filter_map(|x| {
                let m = (x.s0 + x.s1) / 2.0;
                let row = || IsoRow { spool: x.spool.clone(), ..piece(&x.number, x.run, x.cut) };
                (m >= st.s0 && m < st.s1).then(|| ((m - st.s0) / (st.s1 - st.s0), row()))
            })
            .collect()
        };
        for &i in &order {
            parts.extend(cut_of(i).into_iter().map(|x| x.1));
        }

        // a sheet takes legs while they stay readable, their labels find room and their pieces fit the list
        let area = req.paper.area();
        let room = (area[2] - area[0] - 60.0, area[3] - area[1] - 60.0);
        let most = (((area[2] - area[0]) * (area[3] - area[1]) / LEG_ROOM) as usize).max(4);
        let rows_left = (((area[3] - area[1]) / ROW) as usize).saturating_sub(totals + 3).max(4);
        let fit = |legs: &[usize]| {
            let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
            for p in legs.iter().flat_map(|&i| [pos[g.legs[i].u], pos[g.legs[i].v]]) {
                lo = (lo.0.min(p.0), lo.1.min(p.1));
                hi = (hi.0.max(p.0), hi.1.max(p.1));
            }
            let k = (room.0 / (hi.0 - lo.0).max(1.0)).min(room.1 / (hi.1 - lo.1).max(1.0));
            (k, ((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0))
        };
        let mut chunks: Vec<Vec<usize>> = vec![];
        let (mut chunk, mut listed) = (Vec::new(), 0);
        for &i in &order {
            let n = cut_of(i).len();
            chunk.push(i);
            if chunk.len() > 1 && (chunk.len() > most || listed + n > rows_left || fit(&chunk).0 < LEAST_FIT) {
                chunk.pop();
                chunks.push(std::mem::replace(&mut chunk, vec![i]));
                listed = 0;
            }
            listed += n;
        }
        chunks.push(chunk);

        // the list of each sheet; what does not fit beside a drawing follows on sheets of its own
        let words = &req.words;
        let (note, length_head, cut_head) = match imperial {
            true => (&words.note_plain, &words.length_plain, &words.cut_plain),
            false => (&words.note, &words.length, &words.cut),
        };
        let cap = (((area[3] - area[1]) / ROW) as usize).max(2);
        let mut spill = vec![];
        let mut lists = vec![];
        for (n, legs) in chunks.iter().enumerate() {
            let mut list = vec![[words.part.clone(), words.size.clone(), words.qty.clone(), length_head.clone()]];
            for r in &parts[..totals] {
                let length = match r.length > 0.0 {
                    true if imperial => feet_inches(r.length),
                    true => format!("{:.2}", r.length),
                    false => String::new(),
                };
                list.push([words.kind(r.kind).into(), r.size.clone(), r.count.to_string(), length]);
            }
            list.push([words.piece.clone(), words.size.clone(), cut_head.clone(), String::new()]);
            for (_, r) in legs.iter().flat_map(|&i| cut_of(i)) {
                let cut = if imperial { feet_inches(r.length) } else { format!("{:.0}", r.length * 1000.0) };
                list.push([r.number, r.size, cut, r.spool]);
            }
            if list.len() > cap {
                let rest = list.split_off(cap);
                // the totals go over once, from the first sheet
                let again = if n == 0 { 0 } else { (totals + 2).saturating_sub(cap) };
                spill.extend(rest.into_iter().skip(again));
            }
            lists.push(list);
        }
        let total = chunks.len() + spill.len().div_ceil(cap);
        let sheet_words = |n: usize| words.sheet.replace("{n}", &(n + 1).to_string()).replace("{total}", &total.to_string());
        let sheet_of = |leg: usize| chunks.iter().position(|c| c.contains(&leg)).unwrap_or(0);
        let mut sheets = vec![];
        for (n, legs) in chunks.iter().enumerate() {
            let mut sheet = IsoSheet { size: req.paper.size(), ..IsoSheet::default() };
            // fit the legs of this sheet into the drawing area
            let (k, mid) = fit(legs);
            let k = k.min(2.5);
            let centre = ((area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0);
            let at = |node: usize| add(centre, sub(pos[node], mid), k);

            let mut labels = Labels { area, taken: vec![], lines: vec![] };
            // north arrow and the note, before any label
            let up = unit(project(v3(0.0, 1.0, 0.0), 0.0));
            let foot = (area[0] + 18.0, area[3] - 18.0);
            let tip = add(foot, up, 12.0);
            let side = (-up.1, up.0);
            stroke(&mut sheet, &[foot, tip, add(add(tip, up, -3.0), side, 1.5)]);
            stroke(&mut sheet, &[tip, add(add(tip, up, -3.0), side, -1.5)]);
            labels.taken.push([area[0], area[3] - 24.0, area[0] + 30.0, area[3]]);
            sheet.texts.push(IsoText { at: add(tip, up, 2.0), text: words.north.clone(), h: TEXT, kind: IsoTextKind::Note });
            let second = format!("{}   {}", words.nts, sheet_words(n));
            for (y, text) in [(area[1] - 5.5, note.clone()), (area[1] - 10.0, second)] {
                labels.taken.push([area[0], y, area[0] + text_width(&text, TEXT), y + TEXT]);
                sheet.texts.push(IsoText { at: (area[0], y), text, h: TEXT, kind: IsoTextKind::Note });
            }

            // pipes, broken where a nearer one passes
            for &i in legs.iter() {
                let l = &g.legs[i];
                let (a, b) = (at(l.u), at(l.v));
                let mut breaks = vec![];
                for &j in legs.iter() {
                    let o = &g.legs[j];
                    if j == i || [o.u, o.v].iter().any(|x| *x == l.u || *x == l.v) {
                        continue;
                    }
                    if let Some((t, u)) = cross_at(a, b, at(o.u), at(o.v)) {
                        let mine = g.nodes[l.u] + (g.nodes[l.v] - g.nodes[l.u]) * t;
                        let theirs = g.nodes[o.u] + (g.nodes[o.v] - g.nodes[o.u]) * u;
                        let (p, q) = (nearness(mine, north), nearness(theirs, north));
                        if p < q || (p == q && i < j) {
                            breaks.push(t);
                        }
                    }
                }
                labels.lines.push((a, b));
                if l.pipe.is_some() {
                    broken(&mut sheet, a, b, breaks);
                } else {
                    // a device in the line: two facing triangles
                    let d = unit(sub(b, a));
                    let s = (-d.1, d.0);
                    let m = add(a, sub(b, a), 0.5);
                    let (p, q) = (add(m, d, -3.0), add(m, d, 3.0));
                    stroke(&mut sheet, &[a, p]);
                    stroke(&mut sheet, &[add(p, s, 2.0), add(p, s, -2.0), add(q, s, 2.0), add(q, s, -2.0), add(p, s, 2.0)]);
                    stroke(&mut sheet, &[q, b]);
                }
            }

            // symbols at the nodes
            let mut nodes: Vec<usize> = legs.iter().flat_map(|&i| [g.legs[i].u, g.legs[i].v]).collect();
            nodes.sort_unstable();
            nodes.dedup();
            for &k in &nodes {
                let p = at(k);
                let fit = fittings.iter().find(|f| (v3(f.at.0, f.at.1, f.at.2) - g.nodes[k]).len() < 0.05);
                let along = legs
                    .iter()
                    .map(|&i| &g.legs[i])
                    .find(|l| l.u == k || l.v == k)
                    .map_or((1.0, 0.0), |l| unit(sub(at(if l.u == k { l.v } else { l.u }), p)));
                let s = (-along.1, along.0);
                match fit.map(|f| &f.kind) {
                    Some(FittingKind::Tee | FittingKind::Cross) => {
                        stroke(&mut sheet, &[add(p, (1.0, 0.0), 0.9), add(p, (0.0, 1.0), 0.9), add(p, (1.0, 0.0), -0.9)]);
                        stroke(&mut sheet, &[add(p, (1.0, 0.0), -0.9), add(p, (0.0, 1.0), -0.9), add(p, (1.0, 0.0), 0.9)]);
                    }
                    Some(FittingKind::Transition) => {
                        let far = add(p, along, 4.0);
                        stroke(&mut sheet, &[add(p, s, 2.0), add(far, s, 1.0), add(far, s, -1.0), add(p, s, -2.0), add(p, s, 2.0)]);
                    }
                    Some(FittingKind::Cap) => stroke(&mut sheet, &[add(p, s, 2.0), add(p, s, -2.0)]),
                    Some(FittingKind::Elbow) | None => {}
                }
                for d in g.devices.iter().filter(|d| d.node == k) {
                    if !g.legs.iter().any(|l| l.pipe.is_none() && l.u == k) {
                        let c = [(-2.5, -2.5), (2.5, -2.5), (2.5, 2.5), (-2.5, 2.5), (-2.5, -2.5)];
                        stroke(&mut sheet, &c.map(|q| add(p, q, 1.0)));
                    }
                    labels.put(&mut sheet, p, (-along.0, -along.1), d.name.clone(), IsoTextKind::Tag);
                }
                // the leg goes on over there
                let mut there: Vec<usize> = (0..g.legs.len())
                    .filter(|&i| g.legs[i].u == k || g.legs[i].v == k)
                    .map(sheet_of)
                    .filter(|&m| m != n)
                    .collect();
                there.sort_unstable();
                there.dedup();
                for m in there {
                    let text = words.see.replace("{n}", &(m + 1).to_string());
                    labels.put(&mut sheet, p, (-along.0, -along.1), text, IsoTextKind::Note);
                }
            }

            // what is written along the legs
            let mut last_size = String::new();
            for &i in legs.iter() {
                let l = &g.legs[i];
                let Some(st) = l.pipe else { continue };
                let (a, b) = (at(l.u), at(l.v));
                let d = unit(sub(b, a));
                let side = (-d.1, d.0);
                let on = |t: f64| add(a, sub(b, a), t);
                let (p, q) = (g.nodes[l.u], g.nodes[l.v]);
                let len = (q - p).len();
                let spec = &g.specs[&st.run];
                let scaled = (drawn(len) - len * PER_M).abs() < 1e-6;
                let (true_way, drawn_way) = (project(q - p, north), sub(b, a));
                let (x, y) = (unit(true_way), unit(drawn_way));
                let turned = true_way.0.hypot(true_way.1) > 1e-6 && x.0 * y.0 + x.1 * y.1 < 0.999;
                let mark = match (scaled, turned) {
                    (_, true) => "~*",
                    (false, _) => "~",
                    _ => "",
                };
                labels.put(&mut sheet, on(0.5), side, match imperial {
                    true => format!("CL {}{mark}", feet_inches(len)),
                    false => format!("CL {:.0}{mark}", len * 1000.0),
                }, IsoTextKind::Dim);
                let cuts = cut_of(i);
                if cuts.len() > LABELLED {
                    let (first, last) = (&cuts[0].1.number, &cuts[cuts.len() - 1].1.number);
                    let text = format!("{}..{}", tagged(first), tagged(last));
                    labels.put(&mut sheet, on(0.35), (-side.0, -side.1), text, IsoTextKind::Piece);
                } else {
                    for (t, row) in cuts {
                        labels.put(&mut sheet, on(t), (-side.0, -side.1), tagged(&row.number), IsoTextKind::Piece);
                    }
                }
                for w in req.welds.iter().filter(|w| w.run == st.run) {
                    // a weld on a joint belongs to the stretch that starts there, or ends the run
                    let end = spec.pts().windows(2).map(|s| (s[1] - s[0]).len()).sum::<f64>();
                    let here = w.s >= st.s0 - PORT_TOL && (w.s < st.s1 - PORT_TOL || st.s1 > end - PORT_TOL);
                    if !here {
                        continue;
                    }
                    let c = on(((w.s - st.s0) / (st.s1 - st.s0)).clamp(0.0, 1.0));
                    stroke(&mut sheet, &[add(c, side, 1.8), add(c, side, -1.8)]);
                    if w.site {
                        stroke(&mut sheet, &[add(add(c, side, 1.4), d, 1.4), add(add(c, side, -1.4), d, -1.4)]);
                    }
                    if w.count > 1 {
                        labels.put(&mut sheet, c, side, format!("x{}", w.count), IsoTextKind::Tag);
                    }
                }
                let size = sized(size_text(spec));
                if size != last_size {
                    labels.put(&mut sheet, on(0.7), side, size.clone(), IsoTextKind::Size);
                    last_size = size;
                }
                let run_plan = (q.x - p.x).hypot(q.y - p.y);
                let slope = if run_plan > 1e-6 { (q.z - p.z).abs() / run_plan } else { 0.0 };
                if slope > 0.0005 && slope < 0.2 {
                    let text = format!("{} {:.1}%", words.slope, slope * 100.0);
                    labels.put(&mut sheet, on(0.65), (-side.0, -side.1), text, IsoTextKind::Level);
                }
                if way[i] != 0 {
                    let d = (d.0 * f64::from(way[i]), d.1 * f64::from(way[i]));
                    let s = (-d.1, d.0);
                    let tip = on(0.5 + 0.18 * f64::from(way[i]));
                    stroke(&mut sheet, &[add(add(tip, d, -2.5), s, 1.2), tip, add(add(tip, d, -2.5), s, -1.2)]);
                }
            }
            // levels at free ends and at both ends of a riser
            for &k in &nodes {
                let riser = g.legs.iter().any(|l| {
                    let o = if l.u == k { l.v } else if l.v == k { l.u } else { return false };
                    let d = g.nodes[o] - g.nodes[k];
                    d.z.abs() > 0.2 && d.x.hypot(d.y) < PORT_TOL
                });
                if g.degree(k) == 1 || riser {
                    let text = match imperial {
                        true => format!("{} {}", words.level, level_in_feet(g.nodes[k].z)),
                        false => format!("{} {:+.3}", words.level, g.nodes[k].z),
                    };
                    labels.put(&mut sheet, at(k), (1.0, 0.0), text, IsoTextKind::Level);
                }
            }

            write_list(&mut sheet, req.paper, &lists[n]);
            sheets.push(sheet);
        }
        for (k, list) in spill.chunks(cap).enumerate() {
            let mut sheet = IsoSheet { size: req.paper.size(), ..IsoSheet::default() };
            write_list(&mut sheet, req.paper, list);
            let text = sheet_words(chunks.len() + k);
            sheet.texts.push(IsoText { at: (area[0], area[1] - 10.0), text, h: TEXT, kind: IsoTextKind::Note });
            sheets.push(sheet);
        }

        let listed: Vec<String> = order.iter().flat_map(|&i| cut_of(i)).map(|x| x.1.number).collect();
        let mut unplaced: Vec<String> =
            req.pieces.iter().filter(|x| !listed.contains(&x.number)).map(|x| x.number.clone()).collect();
        let drawn_at = |w: &&IsoWeld| {
            let mut stretches = g.legs.iter().filter_map(|l| l.pipe);
            stretches.any(|s| s.run == w.run && w.s >= s.s0 - PORT_TOL && w.s <= s.s1 + PORT_TOL)
        };
        unplaced.extend(req.welds.iter().filter(|w| !drawn_at(w)).map(|w| match imperial {
            true => format!("{} x{}", feet_inches(w.s), w.count),
            false => format!("{:.2} m x{}", w.s, w.count),
        }));
        Ok(IsoDrawing { imperial, sheets, parts, unplaced })
    }
}

/// The parts list, right of the drawing area.
fn write_list(sheet: &mut IsoSheet, paper: IsoPaper, list: &[[String; 4]]) {
    let area = paper.area();
    let cols = [area[2] + 4.0, area[2] + 30.0, area[2] + 88.0, area[2] + 104.0];
    let right = paper.size().0 - 5.0;
    let ends = [cols[1], cols[2], cols[3], right];
    let mut y = area[3] - ROW;
    for cells in list {
        for ((x, end), text) in cols.iter().zip(ends).zip(cells) {
            if !text.is_empty() {
                let text = clip(text.clone(), 2.0, end - x - 1.0);
                sheet.texts.push(IsoText { at: (*x, y), text, h: 2.0, kind: IsoTextKind::Table });
            }
        }
        sheet.lines.push(IsoLine { a: (cols[0], y - 1.0), b: (right, y - 1.0), style: IsoStyle::Thin });
        y -= ROW;
    }
}

impl IsoSheet {
    /// The sheet as SVG, millimetres.
    pub fn to_svg(&self) -> String {
        let (w, h) = self.size;
        let mut out = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">\
             <rect width=\"{w}\" height=\"{h}\" fill=\"white\"/>"
        );
        for l in &self.lines {
            let t = match l.style {
                IsoStyle::Pipe => 0.7,
                IsoStyle::Symbol => 0.35,
                IsoStyle::Thin => 0.13,
            };
            out += &format!(
                "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"black\" stroke-width=\"{t}\"/>",
                l.a.0,
                h - l.a.1,
                l.b.0,
                h - l.b.1
            );
        }
        for t in &self.texts {
            let safe = t.text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            out += &format!(
                "<text x=\"{:.2}\" y=\"{:.2}\" font-family=\"monospace\" font-size=\"{:.2}\">{safe}</text>",
                t.at.0,
                h - t.at.1,
                t.h
            );
        }
        out + "</svg>"
    }
}

#[cfg(test)]
#[path = "iso_tests.rs"]
mod tests;
