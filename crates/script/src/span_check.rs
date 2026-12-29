// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Preliminary structural check and member sizing of long-span lattices (bridges, roofs,
//! space frames). The caller builds a [`Lat`] (nodes, members by group, supports, loads of
//! three cases: permanent, imposed, wind), [`design`] solves it with `ddc-fem`, steps every
//! group of members up or down a section ladder until each member is under the utilisation
//! rule, then stiffens the named groups until deflection and (for footbridges) the first
//! vertical frequency pass. Every number that steers this is a `span.*` rules of `rules.json` entry with a
//! range and a reason; a script may override a value inside its range. Results are a
//! preliminary design aid, not a design to any code.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use web_time::Instant;

use ddc_fem::{solve, Combo, Frame, Load, LoadCase, Material, Member, Options, Restraint, Section, Support};

use ddc_geom::section_props::rect_torsion;

use crate::values::V3;

const E: f64 = 210e9;
const G: f64 = 81e9;
const DENSITY: f64 = 7850.0;
const GRAV: f64 = 9.81;
/// Torsion stress above this share of the shear yield stress is named beside the verdict.
pub(crate) const TORSION_NOTED: f64 = 0.1;
/// Longest the sizing may run, in model seconds (see `WORK_PER_S`); it then keeps the sections reached.
pub(crate) const BUDGET: f64 = 30.0;
/// Analysis one script run may spend in all its checks together, in model seconds.
pub(crate) const RUN_CAP: f64 = 30.0;
/// Solver work (`ddc_fem::Solution::work`, operations of every solver phase) of one model
/// second. The sizing is cut by the work it has done, not by the clock, so a script gives the same
/// sections on a busy and on an idle machine. Chosen by rule: the median over the long-span
/// recipes of their median work per solver second on an idle machine (3 runs each: 5.1e7 for a
/// 224-member truss, 5.7e7 for the 2672-member hangar frame, 6.9e7 for the 976-member stadium
/// roof), so no recipe gets more than about 12 % more real time than the old 30 s clock gave.
pub(crate) const WORK_PER_S: f64 = 5.7e7;
/// Rounds of stiffening spent on the frequency alone.
const FREQ_STEPS: usize = 4;

/// One steering value: id, default, allowed range, unit, and the reason it exists.
pub(crate) struct Rule {
    pub id: String,
    pub value: f64,
    pub lo: f64,
    pub hi: f64,
    pub unit: String,
    pub why: String,
}

/// The `span.*` entries of the generator's rule file: that file is where every rule, its
/// range, unit and reason (English here, English and Russian in the UI text) is kept.
pub(crate) fn rules() -> &'static [Rule] {
    static R: std::sync::OnceLock<Vec<Rule>> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let v: serde_json::Value = serde_json::from_str(include_str!("../../gen/data/rules.json")).expect("rules.json");
        let num = |d: &serde_json::Value, k: &str| d[k].as_f64().unwrap_or_else(|| panic!("rules.json: {d} has no {k}"));
        v["rules"]
            .as_array()
            .expect("rules.json: rules")
            .iter()
            .filter_map(|d| {
                let id = d["id"].as_str()?.strip_prefix("span.")?;
                Some(Rule {
                    id: id.to_string(),
                    value: num(d, "default"),
                    lo: num(d, "min"),
                    hi: num(d, "max"),
                    unit: d["unit"].as_str().unwrap_or("").to_string(),
                    why: d["why"].as_str().unwrap_or("").to_string(),
                })
            })
            .collect()
    })
}

/// Rule values with the script's overrides applied.
pub(crate) struct Rules(HashMap<String, f64>);

impl Rules {
    pub fn new() -> Rules {
        Rules(rules().iter().map(|r| (r.id.clone(), r.value)).collect())
    }

    /// Sets `id` to `v` when `id` is a rule and `v` is inside its range.
    pub fn set(&mut self, id: &str, v: f64) -> Result<(), String> {
        let Some(r) = rules().iter().find(|r| r.id == id) else {
            let all: Vec<&str> = rules().iter().map(|r| r.id.as_str()).collect();
            return Err(format!("`{id}` is not a rule (rules: {})", all.join(", ")));
        };
        if !(v.is_finite() && v >= r.lo && v <= r.hi) {
            return Err(format!("rule `{id}` = {v} is outside its range {} to {} {}", r.lo, r.hi, r.unit));
        }
        self.0.insert(r.id.clone(), v);
        Ok(())
    }

    pub fn get(&self, id: &str) -> f64 {
        self.0.get(id).copied().unwrap_or_else(|| rules().iter().find(|r| r.id == id).map_or(0.0, |r| r.value))
    }
}

pub(crate) fn why_of(id: &str) -> &'static str {
    rules().iter().find(|r| r.id == id).map_or("", |r| r.why.as_str())
}

// ---- sections ----

/// A section of a ladder: its text for `prof_text`, constants in metres.
#[derive(Clone, Debug)]
pub(crate) struct Sec {
    pub text: String,
    pub a: f64,
    pub iy: f64,
    pub iz: f64,
    pub j: f64,
    /// Torsion modulus: moment over the largest shear stress, m3 (on the safe side for solids).
    pub wt: f64,
    pub wy: f64,
    pub wz: f64,
    /// Overall depth of the section, m.
    pub h: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ladder {
    Chs,
    Round,
    Beam,
}

fn chs(d_mm: f64, t_mm: f64) -> Sec {
    let (d, t) = (d_mm / 1e3, t_mm / 1e3);
    let di = d - 2.0 * t;
    let a = PI / 4.0 * (d * d - di * di);
    let i = PI / 64.0 * (d.powi(4) - di.powi(4));
    Sec { text: format!("CHS {d_mm}x{t_mm}"), a, iy: i, iz: i, j: 2.0 * i, wt: 4.0 * i / d, wy: i / (d / 2.0), wz: i / (d / 2.0), h: d }
}

fn round(d_mm: f64) -> Sec {
    let d = d_mm / 1e3;
    let i = PI / 64.0 * d.powi(4);
    Sec { text: format!("round {d_mm}"), a: PI / 4.0 * d * d, iy: i, iz: i, j: 2.0 * i, wt: 4.0 * i / d, wy: i / (d / 2.0), wz: i / (d / 2.0), h: d }
}

/// Welded I section `h` x `b` with the web and flange of the `I hxb` profile text.
fn beam(h_mm: f64, b_mm: f64) -> Sec {
    let (h, b) = (h_mm / 1e3, b_mm / 1e3);
    let tw = (h_mm / 40.0).max(6.0) / 1e3;
    let tf = (h_mm / 25.0).max(8.0) / 1e3;
    let hw = h - 2.0 * tf;
    Sec {
        text: format!("I {h_mm}x{b_mm}"),
        a: 2.0 * b * tf + hw * tw,
        iy: (b * h.powi(3) - (b - tw) * hw.powi(3)) / 12.0,
        iz: (2.0 * tf * b.powi(3) + hw * tw.powi(3)) / 12.0,
        j: (2.0 * b * tf.powi(3) + hw * tw.powi(3)) / 3.0,
        wt: (2.0 * b * tf.powi(3) + hw * tw.powi(3)) / 3.0 / tf.max(tw),
        wy: (b * h.powi(3) - (b - tw) * hw.powi(3)) / 12.0 / (h / 2.0),
        wz: (2.0 * tf * b.powi(3) + hw * tw.powi(3)) / 12.0 / (b / 2.0),
        h,
    }
}

/// Sections of a ladder, smallest first.
pub(crate) fn ladder(l: Ladder) -> Vec<Sec> {
    match l {
        Ladder::Chs => [
            (60.3, 3.0), (76.1, 3.0), (88.9, 4.0), (114.3, 4.0), (139.7, 5.0), (168.3, 6.0), (193.7, 6.0),
            (219.1, 8.0), (244.5, 8.0), (273.0, 10.0), (323.9, 10.0), (355.6, 12.0), (406.4, 12.0),
            (457.0, 14.0), (508.0, 16.0), (559.0, 18.0), (610.0, 20.0), (711.0, 22.0), (813.0, 25.0),
            (914.0, 28.0), (1016.0, 32.0), (1219.0, 36.0),
        ]
        .iter()
        .map(|&(d, t)| chs(d, t))
        .collect(),
        Ladder::Round => [
            20.0, 24.0, 30.0, 36.0, 42.0, 50.0, 60.0, 70.0, 80.0, 90.0, 100.0, 120.0, 140.0, 160.0, 180.0, 200.0, 250.0,
        ]
        .iter()
        .map(|&d| round(d))
        .collect(),
        Ladder::Beam => [
            300.0, 400.0, 500.0, 600.0, 700.0, 800.0, 1000.0, 1200.0, 1500.0, 1800.0, 2200.0, 2600.0, 3000.0,
        ]
        .iter()
        .map(|&h| beam(h, (h / 2.0).clamp(200.0, 600.0)))
        .collect(),
    }
}

/// Torsion constant of a rectangular tube: the shear flow round the wall (Bredt) plus the wall's own
/// twist, never more than the solid outline. Exact for thin walls, up to 6 % too soft for thick ones.
fn tube_torsion(w: f64, h: f64, t: f64) -> f64 {
    let (bm, hm) = (w - t, h - t);
    let u = 2.0 * (bm + hm);
    (4.0 * (bm * hm).powi(2) * t / u + u * t.powi(3) / 3.0).min(rect_torsion(w, h))
}

/// Torsion modulus of a rectangular tube at the middle of the outer long side: the shear flow and
/// the twist of the wall add up there. Exact for thin walls, on the safe side for thick ones.
fn tube_torsion_modulus(w: f64, h: f64, t: f64) -> f64 {
    2.0 * (w - t) * (h - t) * t / (1.0 + 2.0 * t / w.min(h))
}

/// Properties of the profile a script gave. Closed-form shapes only; the others (angles,
/// channels, tees, free outlines) return None and the group is reported as not checked.
pub(crate) fn sec_of_profile(p: &ddc_ops::Profile) -> Option<Sec> {
    use ddc_ops::Profile as P;
    let sec = |a: f64, iy: f64, iz: f64, (j, wt): (f64, f64), h: f64, b: f64| Sec {
        text: "given".into(),
        a,
        iy,
        iz,
        j,
        wt,
        wy: iy / (h / 2.0),
        wz: iz / (b / 2.0),
        h,
    };
    match p {
        P::Rect { w, h } => {
            let (w, h) = (w.to_m(), h.to_m());
            let (iy, iz) = (w * h.powi(3) / 12.0, h * w.powi(3) / 12.0);
            Some(sec(w * h, iy, iz, (rect_torsion(w, h), rect_torsion(w, h) / w.min(h)), h, w))
        }
        P::Circle { r } => {
            let d = 2.0 * r.to_m();
            let i = PI / 64.0 * d.powi(4);
            Some(sec(PI / 4.0 * d * d, i, i, (2.0 * i, 4.0 * i / d), d, d))
        }
        P::Ring { r_out, r_in } => {
            let (d, di) = (2.0 * r_out.to_m(), 2.0 * r_in.to_m());
            let i = PI / 64.0 * (d.powi(4) - di.powi(4));
            Some(sec(PI / 4.0 * (d * d - di * di), i, i, (2.0 * i, 4.0 * i / d), d, d))
        }
        P::Tube { w, h, t } => {
            let (w, h, t) = (w.to_m(), h.to_m(), t.to_m());
            let (wi, hi) = (w - 2.0 * t, h - 2.0 * t);
            let iy = (w * h.powi(3) - wi * hi.powi(3)) / 12.0;
            let iz = (h * w.powi(3) - hi * wi.powi(3)) / 12.0;
            Some(sec(w * h - wi * hi, iy, iz, (tube_torsion(w, h, t), tube_torsion_modulus(w, h, t)), h, w))
        }
        P::I { h, b, tw, tf } | P::H { h, b, tw, tf } => {
            let (h, b, tw, tf) = (h.to_m(), b.to_m(), tw.to_m(), tf.to_m());
            let hw = h - 2.0 * tf;
            Some(sec(
                2.0 * b * tf + hw * tw,
                (b * h.powi(3) - (b - tw) * hw.powi(3)) / 12.0,
                (2.0 * tf * b.powi(3) + hw * tw.powi(3)) / 12.0,
                ((2.0 * b * tf.powi(3) + hw * tw.powi(3)) / 3.0, (2.0 * b * tf.powi(3) + hw * tw.powi(3)) / 3.0 / tf.max(tw)),
                h,
                b,
            ))
        }
        _ => None,
    }
}

/// A bolted gusset joint at the end of a rod: bolts of one size in a line, and the plate.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Joint {
    pub bolts: usize,
    pub bolt: String,
    /// Bolt diameter and spacing along the rod, m.
    pub d: f64,
    pub pitch: f64,
    pub class: String,
    /// Plate thickness, width and length along the rod, m.
    pub t: f64,
    pub w: f64,
    pub l: f64,
}

impl Joint {
    /// Width of the plate less one bolt hole, m.
    pub fn net(&self) -> f64 {
        self.w - self.pitch / 3.0
    }

    pub fn text(&self) -> String {
        format!(
            "{} x {} {} on PL {:.0}x{:.0}x{:.0}",
            self.bolts,
            self.bolt,
            self.class,
            self.t * 1e3,
            self.w * 1e3,
            self.l * 1e3
        )
    }
}

/// The joint that carries axial force `n` (N) through a gusset plate. Bolts: the smallest of
/// the catalogue that needs at most six in a line, each taking 0.6 f_ub A_s / 1.25 in shear
/// (single shear, thread in the plane). Plate: thinnest of the catalogue whose net section
/// takes `n` at the yield strength (never under 10 mm, so a bolt bar through it is a member), widened until it is at most 25 mm thick.
pub(crate) fn joint(n: f64, r: &Rules) -> Joint {
    let cat = ddc_geom::steel::catalog::catalog();
    let class = cat.class("8.8").map_or(("8.8", 800e6), |c| ("8.8", c.fub));
    let fb = |b: &ddc_geom::steel::catalog::BoltSize| 0.6 * class.1 * b.area / 1.25;
    let need = |b: &ddc_geom::steel::catalog::BoltSize| ((n / fb(b)).ceil() as usize).max(2);
    let b = cat.bolts.iter().find(|b| need(b) <= 6).unwrap_or(&cat.bolts[cat.bolts.len() - 1]);
    let k = need(b);
    let fy = r.get("fy") * 1e6;
    let mut w = 4.0 * b.hole;
    let mut t = cat.plate_t((n / (fy * (w - b.hole))).max(0.010));
    while t > 0.025 && w < 0.6 {
        w += 0.02;
        t = cat.plate_t((n / (fy * (w - b.hole))).max(0.010));
    }
    Joint { bolts: k, bolt: b.name(), d: b.d, pitch: 3.0 * b.hole, class: class.0.into(), t, w, l: (k - 1) as f64 * 3.0 * b.hole + 4.0 * b.hole }
}

/// Ratio of load effect to resistance of one member. `ef` are the end forces in local axes
/// (nodes on the member); the axial force is tension-positive.
fn utilisation(s: &Sec, len: f64, ef: &[[f64; 6]; 2], tension_only: bool, r: &Rules) -> f64 {
    let fy = r.get("fy") * 1e6;
    // axial force of the more stressed end, tension positive (end j: +x pulls the member)
    let (n0, n1) = (-ef[0][0], ef[1][0]);
    let n = if n0.abs() > n1.abs() { n0 } else { n1 };
    let my = ef[0][4].abs().max(ef[1][4].abs());
    let mz = ef[0][5].abs().max(ef[1][5].abs());
    let mom = my / (s.wy * fy) + mz / (s.wz * fy);
    if n >= 0.0 {
        return n / (s.a * fy) + mom;
    }
    if tension_only {
        return mom;
    }
    let rg = (s.iy.min(s.iz) / s.a).sqrt();
    let lam = r.get("eff_len") * len / rg / (PI * (E / fy).sqrt());
    let phi = 0.5 * (1.0 + r.get("buckling_alpha") * (lam - 0.2) + lam * lam);
    let chi = (1.0 / (phi + (phi * phi - lam * lam).max(0.0).sqrt())).min(1.0);
    -n / (chi * s.a * fy) + mom
}

/// Ratio of a section under compression `n` (N) together with a transverse force `h` (N) at the
/// top of a cantilever of height `len`.
pub(crate) fn column_ratio(s: &Sec, n: f64, h: f64, len: f64, r: &Rules) -> f64 {
    let ef = [[n, 0.0, 0.0, 0.0, h * len, 0.0], [-n, 0.0, 0.0, 0.0, 0.0, 0.0]];
    // pinned base cantilever: eff_len doubles
    let mut rr = Rules(r.0.clone());
    let _ = rr.set("eff_len", (2.0 * r.get("eff_len")).min(2.0));
    utilisation(s, len, &ef, false, &rr)
}

/// The smallest section of `l` that carries it and its ratio; the largest one, over the rule,
/// when none does.
pub(crate) fn size_column(l: Ladder, n: f64, h: f64, len: f64, r: &Rules) -> (usize, f64) {
    let lad = ladder(l);
    let ratio = |i: usize| column_ratio(&lad[i], n, h, len, r);
    let i = (0..lad.len()).find(|&i| ratio(i) <= r.get("util_max")).unwrap_or(lad.len() - 1);
    (i, ratio(i))
}

// ---- the lattice ----

type Key = (i64, i64, i64);

fn key(p: V3) -> Key {
    ((p.x * 1e4).round() as i64, (p.y * 1e4).round() as i64, (p.z * 1e4).round() as i64)
}

/// A group of members sharing one section, picked from a ladder.
#[derive(Clone, Debug)]
pub(crate) struct Group {
    pub name: &'static str,
    pub ladder: Ladder,
    pub idx: usize,
    /// The script gave the section; sizing leaves it (its properties are not known here).
    pub fixed: bool,
    /// Cables and rods: slack under compression, no buckling check.
    pub tension: bool,
    /// Properties of the section the script gave, when its text could be read.
    pub custom: Option<Sec>,
}

impl Group {
    pub fn new(name: &'static str, ladder: Ladder, tension: bool) -> Group {
        let n = self::ladder(ladder).len();
        let start = match ladder {
            Ladder::Chs => 0.45,
            Ladder::Round => 0.3,
            Ladder::Beam => 0.35,
        };
        Group { name, ladder, idx: ((n - 1) as f64 * start).round() as usize, fixed: false, tension, custom: None }
    }
}

struct LMem {
    a: usize,
    b: usize,
    g: usize,
    pin: bool,
}

/// Nodes, members, supports and loads of one analysis.
#[derive(Default)]
pub(crate) struct Lat {
    pub nodes: Vec<V3>,
    ix: HashMap<Key, usize>,
    mems: Vec<LMem>,
    seen: HashSet<(usize, usize)>,
    sup: Vec<(usize, [bool; 6])>,
    /// Nodal loads, N, global axes: permanent, imposed, wind.
    loads: [Vec<(usize, [f64; 3])>; 3],
    /// The imposed loads once more, by span of a continuous beam; empty: a single span.
    spans: Vec<Vec<(usize, [f64; 3])>>,
    pub side: Option<SideFrames>,
}

/// The frames that alone hold a top chord sideways where no bracing joins the two chords: at
/// each bay line a cross beam with a post up at either end.
pub(crate) struct SideFrames {
    /// Section groups.
    pub chord: usize,
    pub post: usize,
    pub cross: usize,
    /// Height of the posts, length of the cross beam, distance of the frames, m.
    pub height: f64,
    pub width: f64,
    pub bay: f64,
    pub bays: usize,
}

impl SideFrames {
    /// Sideways force at the top of both posts, inwards, that moves each by one metre: the post
    /// bends as a cantilever, h^3 / 3 E I, and turns with the end of the cross beam, h b / 2 E I.
    fn stiffness(&self, post: &Sec, cross: &Sec) -> f64 {
        let (h, b) = (self.height, self.width);
        1.0 / (h.powi(3) / (3.0 * E * post.iy.min(post.iz)) + h * h * b / (2.0 * E * cross.iy))
    }

    /// Length of a pinned bar that buckles under the same force as the chord where it is pressed
    /// most. `push` is the compression of the chord in every bay, N.
    pub fn free_length(&self, groups: &[Group], lads: &[Vec<Sec>], push: &[f64]) -> f64 {
        let sec = |g: usize| &lads[g][groups[g].idx];
        let ei = E * sec(self.chord).iy.min(sec(self.chord).iz);
        let most = push.iter().fold(0.0f64, |a, x| a.max(*x));
        if most <= 0.0 {
            return self.bay;
        }
        let factor = held_bar(ei, self.stiffness(sec(self.post), sec(self.cross)), self.bay, push);
        (PI * (ei / (factor * most)).sqrt()).max(self.bay)
    }
}

/// Lower band of a symmetric matrix: the row, then the distance to the left of the diagonal.
type Band = Vec<[f64; 4]>;

/// Factor on the forces `push` at which a bar buckles that springs `k` hold at every distance `a`,
/// its ends included: the least root of (K - f G) x = 0, two beam elements a bay.
#[allow(clippy::needless_range_loop)]
fn held_bar(ei: f64, k: f64, a: f64, push: &[f64]) -> f64 {
    const PARTS: usize = 2;
    let h = a / PARTS as f64;
    let n = 2 * (push.len() * PARTS + 1);
    let (mut stiff, mut geo): (Band, Band) = (vec![[0.0; 4]; n], vec![[0.0; 4]; n]);
    let bend = [[12.0, 0.0, 0.0, 0.0], [6.0 * h, 4.0 * h * h, 0.0, 0.0], [-12.0, -6.0 * h, 12.0, 0.0], [6.0 * h, 2.0 * h * h, -6.0 * h, 4.0 * h * h]];
    let pull = [[36.0, 0.0, 0.0, 0.0], [3.0 * h, 4.0 * h * h, 0.0, 0.0], [-36.0, -3.0 * h, 36.0, 0.0], [3.0 * h, -h * h, -3.0 * h, 4.0 * h * h]];
    for e in 0..push.len() * PARTS {
        let f = push[e / PARTS].max(0.0) / (30.0 * h);
        for i in 0..4 {
            for j in 0..=i {
                stiff[2 * e + i][i - j] += ei / h.powi(3) * bend[i][j];
                geo[2 * e + i][i - j] += f * pull[i][j];
            }
        }
    }
    for b in 0..=push.len() {
        stiff[2 * PARTS * b][0] += k;
    }
    let times = |m: &Band, x: &[f64]| {
        let mut y = vec![0.0; n];
        for i in 0..n {
            y[i] += m[i][0] * x[i];
            for d in 1..=i.min(3) {
                y[i] += m[i][d] * x[i - d];
                y[i - d] += m[i][d] * x[i];
            }
        }
        y
    };
    // K = L D L^T, D on the diagonal of `low`
    let mut low = stiff.clone();
    for i in 0..n {
        for j in i.saturating_sub(3)..=i {
            let known: f64 = (i.saturating_sub(3)..j).map(|m| low[i][i - m] * low[m][0] * low[j][j - m]).sum();
            let left = stiff[i][i - j] - known;
            low[i][i - j] = if j < i { left / low[j][0] } else { left };
        }
    }
    // a start without symmetry, so that no shape is missed
    let mut x: Vec<f64> = (0..n).map(|i| if i % 2 == 0 { (1.0 + 0.85 * i as f64).sin() } else { 0.0 }).collect();
    for _ in 0..300 {
        x = times(&geo, &x);
        for i in 0..n {
            x[i] -= (1..=i.min(3)).map(|d| low[i][d] * x[i - d]).sum::<f64>();
        }
        for i in (0..n).rev() {
            x[i] = x[i] / low[i][0] - (1..=3.min(n - 1 - i)).map(|d| low[i + d][d] * x[i + d]).sum::<f64>();
        }
        let most = x.iter().fold(0.0f64, |p, q| p.max(q.abs()));
        x.iter_mut().for_each(|q| *q /= most);
    }
    let dot = |y: Vec<f64>| x.iter().zip(&y).map(|(p, q)| p * q).sum::<f64>();
    dot(times(&stiff, &x)) / dot(times(&geo, &x))
}

impl Lat {
    pub fn node(&mut self, p: V3) -> usize {
        let k = key(p);
        if let Some(&i) = self.ix.get(&k) {
            return i;
        }
        self.nodes.push(p);
        self.ix.insert(k, self.nodes.len() - 1);
        self.nodes.len() - 1
    }

    pub fn find(&self, p: V3) -> Option<usize> {
        self.ix.get(&key(p)).copied()
    }

    /// A member of group `g`; pinned members carry axial force only.
    pub fn member(&mut self, a: V3, b: V3, g: usize, pin: bool) {
        let (i, j) = (self.node(a), self.node(b));
        if i == j || !self.seen.insert((i.min(j), i.max(j))) {
            return;
        }
        self.mems.push(LMem { a: i, b: j, g, pin });
    }

    /// Restrains the translations flagged in `t` (x, y, z) and, with `rot`, the rotations.
    pub fn support(&mut self, p: V3, t: [bool; 3], rot: bool) {
        let n = self.node(p);
        self.sup.push((n, [t[0], t[1], t[2], rot, rot, rot]));
    }

    /// Adds force `f` (N) at `p` to load case `case` (0 permanent, 1 imposed, 2 wind).
    pub fn load(&mut self, case: usize, p: V3, f: [f64; 3]) {
        let n = self.node(p);
        self.loads[case].push((n, f));
    }

    /// The share of an imposed load that lies on span `k` of a continuous beam. The whole load
    /// is given with `load` too.
    pub fn span_load(&mut self, k: usize, p: V3, f: [f64; 3]) {
        let n = self.node(p);
        if self.spans.len() <= k {
            self.spans.resize(k + 1, vec![]);
        }
        self.spans[k].push((n, f));
    }

    pub fn members(&self) -> usize {
        self.mems.len()
    }

    /// Nodes that one member ends in and nothing holds: an analysis model with any is not a
    /// structure.
    pub fn free_ends(&self) -> usize {
        let mut deg = vec![0usize; self.nodes.len()];
        for m in &self.mems {
            deg[m.a] += 1;
            deg[m.b] += 1;
        }
        let held: HashSet<usize> = self.sup.iter().map(|s| s.0).collect();
        (0..self.nodes.len()).filter(|n| deg[*n] == 1 && !held.contains(n)).count()
    }

    /// Mass at every node, kg: the members, half to either end, and the permanent load.
    fn masses(&self, groups: &[Group], lads: &[Vec<Sec>]) -> Vec<f64> {
        let mut out = vec![0.0; self.nodes.len()];
        for m in &self.mems {
            let half = lads[m.g][groups[m.g].idx].a * DENSITY * self.nodes[m.a].sub(self.nodes[m.b]).len() / 2.0;
            out[m.a] += half;
            out[m.b] += half;
        }
        for (n, f) in &self.loads[0] {
            out[*n] -= f[2] / GRAV;
        }
        out
    }

    /// Members of group `g`.
    pub fn count_of(&self, g: usize) -> usize {
        self.mems.iter().filter(|m| m.g == g).count()
    }
}

/// What the deflection and frequency criteria look at.
pub(crate) struct Crit {
    pub nodes: Vec<V3>,
    /// Limit of the deflection, m.
    pub limit: f64,
    /// Deflection under permanent plus imposed load instead of imposed alone.
    pub total: bool,
    /// Groups stiffened when a criterion fails.
    pub stiff: Vec<usize>,
    /// Lowest first vertical frequency, Hz; 0 = not required.
    pub f_min: f64,
    /// Limit of each of `nodes` when they lie in spans of different length; empty: `limit` for all.
    pub own: Vec<f64>,
    /// Beams (start, middle, end) whose own sag is told.
    pub sag: Vec<[V3; 3]>,
}

#[derive(Debug, Default)]
pub(crate) struct Design {
    /// Members and free ends of the analysis model, members per group.
    pub members: usize,
    pub free_ends: usize,
    /// Largest axial force of each group, N: what its joints are sized for.
    pub force: Vec<f64>,
    pub per_group: Vec<usize>,
    /// Groups whose given section could not be checked; the check does not pass while any remain.
    pub unchecked: Vec<String>,
    /// Strength and deflection pass.
    pub ok: bool,
    /// The first vertical frequency meets the requirement (true when none is set).
    pub vib_ok: bool,
    /// The analysis could not run; the groups keep their start sections.
    pub failed: Option<String>,
    pub util: Vec<f64>,
    pub util_max: f64,
    /// Largest torsion shear stress over the shear yield stress; not part of `util`.
    pub torsion: f64,
    pub defl: f64,
    pub limit: f64,
    /// Node of the governing deflection, as a place in `Crit::nodes`.
    pub at: Option<usize>,
    /// Combinations (`case_text`) of the largest member ratio and of the deflection.
    pub by: [usize; 2],
    /// Combination of the least vertical reaction, in the order of `react`.
    pub low_by: Vec<usize>,
    /// Free length of the chord that `Lat::side` holds, m.
    pub free: Option<f64>,
    pub f1: f64,
    pub mass: f64,
    pub solves: usize,
    /// Wall time spent solving, s: reported and credited against the CPU limit, never a decision.
    pub secs: f64,
    /// Solver work done, in `WORK_PER_S` units: the sizing budget counts this.
    pub work: f64,
    /// Largest factored support reaction per support node: (node index,
    /// [Fx, Fy, Fz, least Fz] N), each part from its own worst combination; below 0 it pulls.
    pub react: Vec<(usize, [f64; 4])>,
    pub notes: Vec<String>,
    /// The largest sag of the beams of `Crit::sag` in relation to its length: (sag, length), m.
    pub sag: Option<(f64, f64)>,
}

/// Combinations made for every beam, and for each set of loaded spans on top of them.
const COMBOS: usize = 5;
const PER_SET: usize = 4;

/// Sets of spans of a continuous beam (0-based) that are loaded while the others are not: every
/// second span gives the largest sagging, two neighbours and every second one beyond them the
/// largest hogging and reaction at the support between, the other spans the least reaction there.
/// The load on all spans is not among them.
fn loaded_sets(n: usize) -> Vec<Vec<usize>> {
    if n < 2 {
        return vec![];
    }
    let mut out: Vec<Vec<usize>> = vec![(0..n).step_by(2).collect(), (1..n).step_by(2).collect()];
    for k in 0..n - 1 {
        let set: Vec<usize> = (0..n).filter(|i| if *i <= k { (k - i) % 2 == 0 } else { (i - k - 1) % 2 == 0 }).collect();
        if set.len() < n {
            let rest = (0..n).filter(|i| !set.contains(i)).collect();
            out.extend([set, rest]);
        }
    }
    out
}

/// Combination `c` in words, for a beam of `n` spans.
pub(crate) fn case_text(c: usize, n: usize) -> String {
    let Some(k) = c.checked_sub(COMBOS) else {
        return match c {
            2 => "wind with live load on all spans".into(),
            3 => "wind without live load".into(),
            _ => "live load on all spans".into(),
        };
    };
    let sets = loaded_sets(n);
    let names: Vec<String> = sets[k / PER_SET].iter().map(|i| (i + 1).to_string()).collect();
    let wind = if k % PER_SET == 3 { "wind with " } else { "" };
    match names.split_last() {
        Some((last, [])) => format!("{wind}live load on span {last} only"),
        Some((last, rest)) => format!("{wind}live load on spans {} and {last} only", rest.join(", ")),
        None => String::new(),
    }
}

fn frame(lat: &Lat, groups: &[Group], lads: &[Vec<Sec>], r: &Rules) -> Frame {
    let mut cases = vec![LoadCase::default(), LoadCase::default(), LoadCase::default()];
    cases[0].name = "permanent".into();
    cases[1].name = "imposed".into();
    cases[2].name = "wind".into();
    cases[0].loads.push(Load::SelfWeight { dir: [0.0, 0.0, -1.0], g: GRAV });
    for (c, ls) in lat.loads.iter().enumerate() {
        for (n, f) in ls {
            cases[c].loads.push(Load::Node { node: *n, f: [f[0], f[1], f[2], 0.0, 0.0, 0.0] });
        }
    }
    let (gd, gl, gw, psi) = (r.get("gamma_dead"), r.get("gamma_live"), r.get("gamma_wind"), r.get("psi"));
    let combo = |name: &str, f: &[(usize, f64)]| Combo { name: name.into(), factors: f.to_vec() };
    let mut combos = vec![
        combo("imposed", &[(1, 1.0)]),
        combo("uls1", &[(0, gd), (1, gl)]),
        combo("uls2", &[(0, gd), (2, gw), (1, gl * psi)]),
        combo("uls3", &[(0, 1.0), (2, gw)]),
        combo("total", &[(0, 1.0), (1, 1.0)]),
    ];
    let sets = loaded_sets(lat.spans.len());
    if !sets.is_empty() {
        for (k, ls) in lat.spans.iter().enumerate() {
            let loads = ls.iter().map(|(n, f)| Load::Node { node: *n, f: [f[0], f[1], f[2], 0.0, 0.0, 0.0] }).collect();
            cases.push(LoadCase { name: format!("imposed on span {}", k + 1), loads });
        }
    }
    for (i, set) in sets.iter().enumerate() {
        // permanent load helps against uplift: once with its full factor, once with 1
        for (name, rest, live) in [
            ("imposed", vec![], 1.0),
            ("uls1", vec![(0, gd)], gl),
            ("uls1 least", vec![(0, 1.0)], gl),
            ("uls2", vec![(0, gd), (2, gw)], gl * psi),
        ] {
            let mut f: Vec<(usize, f64)> = rest;
            f.extend(set.iter().map(|k| (3 + k, live)));
            combos.push(combo(&format!("{name} set {}", i + 1), &f));
        }
    }
    Frame {
        nodes: lat.nodes.iter().map(|p| [p.x, p.y, p.z]).collect(),
        materials: vec![Material { e: E, g: G, density: DENSITY }],
        sections: groups
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let s = &lads[i][g.idx];
                Section::new(s.a, s.iy, s.iz, s.j)
            })
            .collect(),
        members: lat
            .mems
            .iter()
            .map(|m| {
                let mm = Member::new(m.a, m.b, 0, m.g);
                if m.pin {
                    mm.pin_end(0).pin_end(1)
                } else {
                    mm
                }
            })
            .collect(),
        supports: lat
            .sup
            .iter()
            .map(|(n, f)| {
                Support::new(*n, std::array::from_fn(|i| if f[i] { Restraint::Fixed } else { Restraint::Free }))
            })
            .collect(),
        cases,
        combos,
        envelopes: vec![],
    }
}

struct Result_ {
    util: Vec<f64>,
    torsion: f64,
    /// Largest axial force of each group under the strength combinations, N.
    nmax: Vec<f64>,
    /// Largest deflection, m, on the scale of `Crit::limit`.
    defl: f64,
    /// The limit where it occurs, m.
    limit: f64,
    /// Where it occurs, as a place in `Crit::nodes`.
    at: Option<usize>,
    /// Combinations of the largest member ratio and of the deflection.
    by: [usize; 2],
    f1: f64,
    react: Vec<(usize, [f64; 4])>,
    /// Combination of the least vertical reaction, in the order of `react`.
    low_by: Vec<usize>,
    sag: Option<(f64, f64)>,
    /// Free length of a chord held by side frames alone, m.
    free: Option<f64>,
}

#[cfg(test)]
thread_local! {
    /// Test only: seconds every solve is made to take, standing in for a loaded machine.
    static SLOW_SOLVE: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn analyse(lat: &Lat, groups: &[Group], lads: &[Vec<Sec>], crit: &Crit, r: &Rules, work: &mut f64) -> Result<Result_, String> {
    let fr = frame(lat, groups, lads, r);
    let sol = solve(&fr, &Options { stations: 2, ..Options::default() }).map_err(|e| e.to_string())?;
    #[cfg(test)]
    SLOW_SOLVE.with(|d| std::thread::sleep(std::time::Duration::from_secs_f64(d.get())));
    *work += sol.work;
    let mut util = vec![0.0f64; groups.len()];
    let mut nmax = vec![0.0f64; groups.len()];
    let mut torsion = 0.0f64;
    let shear = r.get("fy") * 1e6 / 3f64.sqrt();
    let sets = loaded_sets(lat.spans.len()).len();
    let of_set = |i: usize| COMBOS + i * PER_SET;
    let strength: Vec<usize> = (1..=3).chain((0..sets).flat_map(|i| of_set(i) + 1..of_set(i) + PER_SET)).collect();
    // `utilisation` takes the length times `eff_len`
    let free = lat.side.as_ref().map(|s| {
        // the largest compression in every bay, of both chords and all combinations
        let mut push = vec![0.0f64; s.bays];
        for &c in &strength {
            for (k, m) in lat.mems.iter().enumerate().filter(|x| x.1.g == s.chord) {
                let ef = &sol.combos[c].end_forces[k];
                let bay = (lat.nodes[m.a].x.min(lat.nodes[m.b].x) / s.bay).round() as usize;
                push[bay.min(s.bays - 1)] = push[bay.min(s.bays - 1)].max(ef[0][0]).max(-ef[1][0]);
            }
        }
        (s.chord, s.free_length(groups, lads, &push) / r.get("eff_len"))
    });
    let (mut most, mut by) = (0.0f64, [1, 0]);
    for &c in &strength {
        let res = &sol.combos[c];
        for (k, m) in lat.mems.iter().enumerate() {
            let own = lat.nodes[m.a].sub(lat.nodes[m.b]).len();
            let len = free.filter(|f| f.0 == m.g).map_or(own, |f| own.max(f.1));
            let s = &lads[m.g][groups[m.g].idx];
            let u = utilisation(s, len, &res.end_forces[k], groups[m.g].tension, r);
            util[m.g] = util[m.g].max(u);
            if u > most * (1.0 + 1e-6) {
                (most, by[0]) = (u, c);
            }
            let ef = &res.end_forces[k];
            torsion = torsion.max(ef[0][3].abs().max(ef[1][3].abs()) / (s.wt * shear));
            nmax[m.g] = nmax[m.g].max(ef[0][0].abs().max(ef[1][0].abs()));
        }
    }
    let sags: Vec<usize> = if crit.total { vec![4] } else { std::iter::once(0).chain((0..sets).map(of_set)).collect() };
    let (mut defl, mut limit, mut at) = (0.0f64, crit.limit, None);
    let mut dead = 0.0f64;
    for (i, p) in crit.nodes.iter().enumerate() {
        if let Some(n) = lat.find(*p) {
            let own = crit.own.get(i).copied().unwrap_or(crit.limit);
            for &c in &sags {
                let x = sol.combos[c].disp[n][2].abs() * crit.limit / own;
                // of two spans that mirror each other the first is told on every machine
                if x > defl * (1.0 + 1e-6) {
                    (at, by[1]) = (Some(i), c);
                }
                if x > defl {
                    (defl, limit) = (x, own);
                }
            }
            dead = dead.max(-sol.cases[0].disp[n][2]);
        }
    }
    let f1 = if lat.spans.len() > 1 {
        let shapes: Vec<&[[f64; 6]]> = (0..lat.spans.len()).map(|k| &sol.cases[3 + k].disp[..]).collect();
        lowest(&lat.spans, &shapes, &lat.masses(groups, lads))
    } else if dead > 1e-9 {
        0.18 * (GRAV / dead).sqrt()
    } else {
        f64::INFINITY
    };
    let mut react: Vec<(usize, [f64; 4])> = vec![];
    let mut low_by: Vec<usize> = vec![];
    for &c in &strength {
        for (n, f) in &sol.combos[c].reactions {
            let v = [f[0], f[1], f[2], f[2]];
            match react.iter_mut().enumerate().find(|(_, x)| x.0 == *n) {
                Some((k, x)) => {
                    if v[2].abs() > x.1[2].abs() {
                        x.1[2] = v[2];
                    }
                    if v[0].hypot(v[1]) > x.1[0].hypot(x.1[1]) {
                        (x.1[0], x.1[1]) = (v[0], v[1]);
                    }
                    if v[2] < x.1[3] {
                        (x.1[3], low_by[k]) = (v[2], c);
                    }
                }
                None => {
                    react.push((*n, v));
                    low_by.push(c);
                }
            }
        }
    }
    let mut sag: Option<(f64, f64)> = None;
    for [a, m, b] in &crit.sag {
        let (Some(i), Some(k), Some(j)) = (lat.find(*a), lat.find(*m), lat.find(*b)) else { continue };
        let z = |n: usize| sol.combos[0].disp[n][2];
        let (s, l) = (((z(i) + z(j)) / 2.0 - z(k)).abs(), a.sub(*b).len());
        if sag.is_none_or(|x| s / l > x.0 / x.1) {
            sag = Some((s, l));
        }
    }
    let free = free.map(|f| f.1 * r.get("eff_len"));
    Ok(Result_ { util, torsion, nmax, defl, limit, at, by, f1, react, low_by, sag, free })
}

/// Lowest frequency (Hz) of a continuous beam among the shapes made up of its sags under a load
/// on each span alone (Ritz): the least w^2 of A x = w^2 B x, by inverse iteration.
fn lowest(loads: &[Vec<(usize, [f64; 3])>], shapes: &[&[[f64; 6]]], mass: &[f64]) -> f64 {
    let n = shapes.len();
    let work = |i: usize, j: usize| loads[i].iter().map(|(k, f)| (0..3).map(|d| f[d] * shapes[j][*k][d]).sum::<f64>()).sum::<f64>();
    let moved = |i: usize, j: usize| {
        let at = |(k, m): (usize, &f64)| m * (0..3).map(|d| shapes[i][k][d] * shapes[j][k][d]).sum::<f64>();
        mass.iter().enumerate().map(at).sum::<f64>()
    };
    let table = |f: &dyn Fn(usize, usize) -> f64| (0..n).map(|i| (0..n).map(|j| f(i, j)).collect::<Vec<f64>>()).collect::<Vec<_>>();
    let (a, b) = (table(&work), table(&moved));
    let times = |m: &[Vec<f64>], x: &[f64]| m.iter().map(|r| r.iter().zip(x).map(|(p, q)| p * q).sum()).collect::<Vec<f64>>();
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(p, q)| p * q).sum::<f64>();
    // neighbouring spans swing against each other
    let mut x: Vec<f64> = (0..n).map(|k| if k % 2 == 0 { 1.0 } else { -1.0 }).collect();
    for _ in 0..200 {
        let Some(y) = solved(&a, times(&b, &x)) else { return f64::INFINITY };
        let most = y.iter().fold(0.0f64, |p, q| p.max(q.abs()));
        if most <= 0.0 {
            return f64::INFINITY;
        }
        x = y.iter().map(|q| q / most).collect();
    }
    (dot(&x, &times(&a, &x)) / dot(&x, &times(&b, &x))).sqrt() / (2.0 * PI)
}

/// x of A x = b for a small symmetric positive A.
#[allow(clippy::needless_range_loop)]
fn solved(a: &[Vec<f64>], mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    let mut a = a.to_vec();
    for i in 0..n {
        let row = a[i].clone();
        if row[i].is_nan() || row[i] <= 0.0 {
            return None;
        }
        for j in i + 1..n {
            let f = a[j][i] / row[i];
            for (p, q) in a[j].iter_mut().zip(&row).skip(i) {
                *p -= f * q;
            }
            b[j] -= f * b[i];
        }
    }
    for i in (0..n).rev() {
        let known: f64 = (i + 1..n).map(|j| a[i][j] * b[j]).sum();
        b[i] = (b[i] - known) / a[i][i];
    }
    Some(b)
}

fn used(lat: &Lat, g: usize) -> bool {
    lat.mems.iter().any(|m| m.g == g)
}

/// Total member length of group `g`, m.
fn len_of(lat: &Lat, g: usize) -> f64 {
    lat.mems.iter().filter(|m| m.g == g).map(|m| lat.nodes[m.a].sub(lat.nodes[m.b]).len()).sum()
}

const CUT_NOTE: &str = "sizing stopped at its work budget; the sections reached are kept";

/// True once the work budget is spent; the first time, the person is told in the notes.
fn over(d: &mut Design, budget: f64) -> bool {
    if d.work <= budget * WORK_PER_S {
        return false;
    }
    if !d.notes.iter().any(|n| n == CUT_NOTE) {
        d.notes.push(CUT_NOTE.into());
    }
    true
}

/// Sizes the groups of `lat` (their `idx` is set) and checks the criteria.
pub(crate) fn design(lat: &Lat, groups: &mut [Group], crit: &Crit, r: &Rules, budget: f64) -> Design {
    let lads: Vec<Vec<Sec>> = groups
        .iter()
        .map(|g| match &g.custom {
            Some(c) if g.fixed => vec![c.clone()],
            _ => ladder(g.ladder),
        })
        .collect();
    for (g, gr) in groups.iter_mut().enumerate() {
        if lads[g].len() == 1 {
            gr.idx = 0;
        }
    }
    let umax = r.get("util_max");
    let mut d = Design { limit: crit.limit, ..Design::default() };
    d.members = lat.members();
    d.free_ends = lat.free_ends();
    d.per_group = (0..groups.len()).map(|g| lat.count_of(g)).collect();
    for (gi, g) in groups.iter().enumerate() {
        if g.fixed && g.custom.is_none() && used(lat, gi) {
            d.unchecked.push(g.name.to_string());
            d.notes.push(format!(
                "{}: the given section has no closed-form properties here (angle, channel, tee or free outline), so it was not checked; the check stands for the other groups only",
                g.name
            ));
        }
    }
    let mut last: Option<Result_> = None;
    let t0 = Instant::now();
    macro_rules! run {
        () => {
            match analyse(lat, groups, &lads, crit, r, &mut d.work) {
                Ok(x) => {
                    d.solves += 1;
                    d.secs = t0.elapsed().as_secs_f64();
                    x
                }
                Err(e) => {
                    d.failed = Some(e);
                    return d;
                }
            }
        };
    }
    // 1. scale each group's section to its utilisation (up and down), a few rounds
    for round in 0..8 {
        if over(&mut d, budget) {
            break;
        }
        let x = run!();
        let mut changed = false;
        for (g, gr) in groups.iter_mut().enumerate() {
            if gr.fixed || !used(lat, g) {
                continue;
            }
            let u = x.util[g];
            let s = &lads[g][gr.idx];
            let want = if u > umax {
                s.a * u / umax * 1.02
            } else if u < 0.5 && round < 5 {
                s.a * u / 0.8
            } else {
                continue;
            };
            let n = lads[g].iter().position(|c| c.a >= want).unwrap_or(lads[g].len() - 1);
            let n = if u > umax { n.max(gr.idx + 1).min(lads[g].len() - 1) } else { n.min(gr.idx) };
            if n != gr.idx {
                gr.idx = n;
                changed = true;
            }
        }
        last = Some(x);
        if !changed {
            break;
        }
    }
    // 2. strength and stiffness to a fixed point; sections only grow from here. The
    // frequency drives at most FREQ_STEPS extra rounds: past them the footbridge is flagged
    // for a dynamic check rather than stiffened without end.
    let mut fsteps = 0;
    // one group a stiffening round, so more rounds than when every stiff group stepped
    for _ in 0..80 {
        if over(&mut d, budget) {
            break;
        }
        let x = run!();
        let mut grew = false;
        for (g, gr) in groups.iter_mut().enumerate() {
            if !gr.fixed && used(lat, g) && x.util[g] > umax && gr.idx + 1 < lads[g].len() {
                gr.idx += 1;
                grew = true;
            }
        }
        if grew {
            last = Some(x);
            continue;
        }
        let defl_ok = x.defl <= crit.limit;
        let freq_ok = crit.f_min <= 0.0 || x.f1 >= crit.f_min;
        // FREQ_STEPS rungs of every stiff group, now taken one group at a time
        if defl_ok && (freq_ok || fsteps >= FREQ_STEPS * crit.stiff.len().max(1)) {
            last = Some(x);
            break;
        }
        if defl_ok {
            fsteps += 1;
        }
        // stiffen the group whose next rung closes most of the shortfall per tonne added: a
        // truss may gain more from its web than from its chords
        let short = |y: &Result_| if y.defl > crit.limit { y.defl / crit.limit } else { crit.f_min / y.f1.max(1e-9) };
        let s0 = short(&x);
        let mut best: Option<(usize, f64)> = None;
        for g in 0..groups.len() {
            if groups[g].fixed || !used(lat, g) || groups[g].idx + 1 >= lads[g].len() || over(&mut d, budget) {
                continue;
            }
            let dm = (lads[g][groups[g].idx + 1].a - lads[g][groups[g].idx].a) * len_of(lat, g) * DENSITY;
            groups[g].idx += 1;
            let tried = analyse(lat, groups, &lads, crit, r, &mut d.work);
            groups[g].idx -= 1;
            d.solves += 1;
            d.secs = t0.elapsed().as_secs_f64();
            if let Ok(y) = tried {
                let gain = (s0 - short(&y)) / dm.max(1e-6);
                if gain > 0.0 && best.is_none_or(|b| gain > b.1) {
                    best = Some((g, gain));
                }
            }
        }
        let mut moved = false;
        if let Some((g, _)) = best {
            groups[g].idx += 1;
            moved = true;
        } else {
            for &g in &crit.stiff {
                if g < groups.len() && !groups[g].fixed && used(lat, g) && groups[g].idx + 1 < lads[g].len() {
                    groups[g].idx += 1;
                    moved = true;
                }
            }
        }
        last = Some(x);
        if !moved {
            break;
        }
    }
    // 3. back off: a group goes one rung lighter wherever strength, stiffness and the vibration
    // state reached above still hold, so the stiffening rounds cannot leave a design heavier
    // than a stricter one that never needed them. A rung taken early for stiffness can be
    // spare once later rungs land elsewhere: back off to a fixed point, not a few rounds.
    if let Some(mut cur) = last.take() {
        let f_ref = if crit.f_min > 0.0 && cur.f1 >= crit.f_min { crit.f_min } else { cur.f1 };
        for _ in 0..lads.iter().map(Vec::len).max().unwrap_or(0) {
            let mut trimmed = false;
            for g in 0..groups.len() {
                if over(&mut d, budget) {
                    break;
                }
                if groups[g].fixed || !used(lat, g) || groups[g].idx == 0 {
                    continue;
                }
                groups[g].idx -= 1;
                let kept = match analyse(lat, groups, &lads, crit, r, &mut d.work) {
                    Ok(x) => {
                        d.solves += 1;
                        let ok = x.util.iter().all(|u| *u <= umax + 1e-9) && x.defl <= crit.limit && x.f1 >= f_ref - 1e-9;
                        ok.then_some(x)
                    }
                    Err(_) => None,
                };
                d.secs = t0.elapsed().as_secs_f64();
                match kept {
                    Some(x) => {
                        cur = x;
                        trimmed = true;
                    }
                    None => groups[g].idx += 1,
                }
            }
            if !trimmed {
                break;
            }
        }
        last = Some(cur);
    }
    let x = last.unwrap_or_else(|| Result_ { util: vec![0.0; groups.len()], torsion: 0.0, nmax: vec![0.0; groups.len()], defl: 0.0, limit: crit.limit, at: None, by: [1, 0], f1: 0.0, react: vec![], low_by: vec![], sag: None, free: None });
    d.util_max = x.util.iter().cloned().fold(0.0, f64::max);
    d.ok = d.util_max <= umax + 1e-9 && x.defl <= crit.limit && d.unchecked.is_empty();
    d.vib_ok = crit.f_min <= 0.0 || x.f1 >= crit.f_min;
    if d.util_max > umax + 1e-9 {
        d.notes.push(format!("strength: largest ratio {:.2} stays over the {umax} rule at the largest section", d.util_max));
    }
    if x.defl > crit.limit {
        d.notes.push("stiffness: the deflection limit is not met at the largest sections; add depth or a support".into());
    }
    if !d.vib_ok {
        d.notes.push(format!(
            "vibration: first vertical frequency {:.1} Hz is under {:.1} Hz; add depth, or check the dynamic response and add damping",
            x.f1, crit.f_min
        ));
    }
    d.torsion = x.torsion;
    if d.torsion > TORSION_NOTED {
        d.notes.push(format!(
            "torsion: members twist, the shear stress from it reaches about {:.0} % of the shear yield stress; it is not part of the ratio, check it separately",
            d.torsion * 100.0
        ));
    }
    d.defl = x.defl * x.limit / crit.limit;
    d.limit = x.limit;
    d.at = x.at;
    d.by = x.by;
    d.low_by = x.low_by;
    d.free = x.free;
    d.f1 = x.f1;
    d.react = x.react;
    d.sag = x.sag;
    d.util = x.util;
    d.force = x.nmax;
    d.mass = lat
        .mems
        .iter()
        .map(|m| lads[m.g][groups[m.g].idx].a * lat.nodes[m.a].sub(lat.nodes[m.b]).len() * DENSITY)
        .sum();
    d
}

/// Text of the section of group `g` for `prof_text`.
pub(crate) fn text_of(g: &Group) -> String {
    ladder(g.ladder)[g.idx].text.clone()
}

/// Depth of the section of group `g`, m.
pub(crate) fn depth_of(g: &Group) -> f64 {
    ladder(g.ladder)[g.idx].h
}

// at the file root: inside `tests` the path would go through a folder that does not exist
#[cfg(test)]
#[path = "../tests/data/scenes.rs"]
mod scenes;

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(a: f64, b: f64) -> f64 {
        (a - b).abs() / b.abs()
    }

    /// A cantilever under a tip load deflects P L^3 / 3 E I, and the check reads it back.
    #[test]
    fn cantilever_tip_deflection_matches_closed_form() {
        let (l, p) = (6.0, 20e3);
        let mut lat = Lat::default();
        lat.member(V3::new(0.0, 0.0, 0.0), V3::new(l, 0.0, 0.0), 0, false);
        lat.support(V3::new(0.0, 0.0, 0.0), [true, true, true], true);
        lat.load(1, V3::new(l, 0.0, 0.0), [0.0, 0.0, -p]);
        let mut gs = vec![Group::new("beam", Ladder::Beam, false)];
        gs[0].fixed = true;
        let s = ladder(Ladder::Beam)[gs[0].idx].clone();
        let crit = Crit { nodes: vec![V3::new(l, 0.0, 0.0)], limit: 1.0, total: false, stiff: vec![], f_min: 0.0, own: vec![], sag: vec![] };
        let d = design(&lat, &mut gs, &crit, &Rules::new(), BUDGET);
        assert!(d.failed.is_none(), "{:?}", d.failed);
        assert!(rel(d.defl, p * l.powi(3) / (3.0 * E * s.iy)) < 1e-6, "{} vs {}", d.defl, p * l.powi(3) / (3.0 * E * s.iy));
    }

    fn continuous(n: usize, l: f64, q: f64, split: bool) -> Lat {
        beam_over(&vec![l; n], q, split)
    }

    /// Spans of the lengths `ls` in 80 parts each under `q` as imposed load, given span by span.
    /// An arm at the start keeps the beam from turning about its own axis.
    fn beam_over(ls: &[f64], q: f64, split: bool) -> Lat {
        const PARTS: usize = 80;
        let n = ls.len();
        let start = |k: usize| ls[..k].iter().sum::<f64>();
        let at = |i: usize| {
            let k = (i / PARTS).min(n - 1);
            V3::new(start(k) + ls[k] * (i - k * PARTS) as f64 / PARTS as f64, 0.0, 0.0)
        };
        let mut lat = Lat::default();
        for i in 0..n * PARTS {
            lat.member(at(i), at(i + 1), 0, false);
        }
        let arm = V3::new(0.0, 1.0, 0.0);
        lat.member(at(0), arm, 0, false);
        lat.support(arm, [false, false, true], false);
        for k in 0..=n {
            lat.support(at(k * PARTS), [k == 0, true, true], false);
        }
        for i in 0..n * PARTS {
            let h = ls[i / PARTS] / PARTS as f64;
            for p in [at(i), at(i + 1)] {
                lat.load(1, p, [0.0, 0.0, -q * h / 2.0]);
                if split {
                    lat.span_load(i / PARTS, p, [0.0, 0.0, -q * h / 2.0]);
                }
            }
        }
        lat
    }

    /// Two and three equal spans under a uniform load q, any spans loaded.
    /// Three-moment equation over an inner support, support moments M as hogging:
    /// M(left) + 4 M + M(right) = (q(left) + q(right)) l^2 / 4.
    /// Two spans: M = (q1 + q2) l^2 / 16, so both loaded 1/8, one loaded 1/16.
    ///   One loaded: end reaction 1/2 - 1/16 = 7/16, sagging (7/16)^2 / 2 = 49/512, far end -1/16.
    ///   Both loaded: shear 1/2 + 1/8 = 5/8, inner reaction 5/4.
    /// Three spans: outer two loaded M = 1/20 at both supports: end reaction 9/20, sagging 81/800.
    ///   Middle one loaded: M = 1/20, so the ends are pulled up by 1/20.
    ///   First two loaded: 4 M1 + M2 = 1/2, M1 + 4 M2 = 1/4, so M1 = 7/60, M2 = 1/30: shear
    ///   1/2 + 7/60 = 37/60, inner reaction 37/60 + 1/2 + 7/60 - 1/30 = 6/5.
    /// Deflection of an end span with M at its inner support, x from the end as part of l:
    /// (x - 2 x^3 + x^4) / 24 - M (x - x^3) / 6, times q l^4 / EI.
    #[test]
    fn every_set_of_loaded_spans_is_in_the_envelope() {
        let (l, q) = (10.0, 1000.0);
        for (n, sagging, hogging, shear, inner, end, up, m, case) in [
            (2, 49.0 / 512.0, 1.0 / 8.0, 5.0 / 8.0, 5.0 / 4.0, 7.0 / 16.0, 1.0 / 16.0, 1.0 / 16.0, "live load on span 1 only"),
            (3, 81.0 / 800.0, 7.0 / 60.0, 37.0 / 60.0, 6.0 / 5.0, 9.0 / 20.0, 1.0 / 20.0, 1.0 / 20.0, "live load on spans 1 and 3 only"),
        ] {
            let lat = continuous(n, l, q, true);
            let mut gs = vec![Group::new("beam", Ladder::Beam, false)];
            gs[0].fixed = true;
            let lads = vec![ladder(Ladder::Beam)];
            let sol = solve(&frame(&lat, &gs, &lads, &Rules::new()), &Options { stations: 2, ..Options::default() }).unwrap();
            let sets = loaded_sets(n);
            let all: Vec<usize> = (0..n).collect();
            // largest sagging, hogging, shear, inner and end reaction, uplift
            let mut got = [0.0f64; 6];
            for (c, set) in std::iter::once((0, &all)).chain(sets.iter().enumerate().map(|(i, s)| (COMBOS + i * PER_SET, s))) {
                let r: Vec<f64> = (0..=n)
                    .map(|k| {
                        let node = lat.find(V3::new(l * k as f64, 0.0, 0.0)).unwrap();
                        sol.combos[c].reactions.iter().find(|x| x.0 == node).unwrap().1[2] / (q * l)
                    })
                    .collect();
                assert!(rel(r.iter().sum(), set.len() as f64) < 1e-9, "{n} spans, {set:?}: {r:?}");
                got[4] = got[4].max(r[0]).max(r[n]);
                got[5] = got[5].max(-r[0]).max(-r[n]);
                got[3] = r[1..n].iter().fold(got[3], |a, x| a.max(*x));
                for i in 0..=80 * n {
                    // x in spans; the moment and the shear left and right of it, by statics
                    let x = i as f64 / 80.0;
                    let load = |a: f64| set.iter().map(|k| (a - *k as f64).clamp(0.0, 1.0)).sum::<f64>();
                    let arm = |k: &usize| {
                        let on = (x - *k as f64).clamp(0.0, 1.0);
                        on * (x - *k as f64 - on / 2.0)
                    };
                    let moment = r.iter().enumerate().map(|(k, f)| f * (x - k as f64).max(0.0)).sum::<f64>() - set.iter().map(arm).sum::<f64>();
                    got[0] = got[0].max(moment);
                    got[1] = got[1].max(-moment);
                    for near in [x - 1e-9, x + 1e-9] {
                        let v = r.iter().enumerate().filter(|(k, _)| (*k as f64) < near).map(|x| x.1).sum::<f64>() - load(near);
                        if near > 0.0 && near < n as f64 {
                            got[2] = got[2].max(v.abs());
                        }
                    }
                }
            }
            let want = [sagging, hogging, shear, inner, end, up];
            for (g, w) in got.iter().zip(want) {
                assert!(rel(*g, w) < 2e-3, "{n} spans: {got:?} against {want:?}");
            }

            let at: Vec<V3> = (1..80 * n).map(|i| V3::new(l / 80.0 * i as f64, 0.0, 0.0)).collect();
            let crit = Crit { nodes: at, limit: 1.0, total: false, stiff: vec![], f_min: 0.0, own: vec![], sag: vec![] };
            let d = design(&lat, &mut gs, &crit, &Rules::new(), BUDGET);
            assert!(d.failed.is_none(), "{:?}", d.failed);
            let sag = |x: f64| (x - 2.0 * x.powi(3) + x.powi(4)) / 24.0 - m * (x - x.powi(3)) / 6.0;
            let most = (0..=80).map(|i| sag(i as f64 / 80.0)).fold(0.0, f64::max);
            let ei = E * ladder(Ladder::Beam)[gs[0].idx].iy;
            assert!(rel(d.defl, most * q * l.powi(4) / ei) < 2e-3, "{n} spans: {} against {}", d.defl, most * q * l.powi(4) / ei);
            assert_eq!(case_text(d.by[1], n), case);
            // the ends are pulled up most where the span beside them is empty
            let first = d.react.iter().position(|x| Some(x.0) == lat.find(V3::new(0.0, 0.0, 0.0))).unwrap();
            assert!(!case_text(d.low_by[first], n).contains("span 1") && !case_text(d.low_by[first], n).contains("spans 1"));
        }
    }

    /// Equal spans swing against each other: the moment over the support between them is nil, so
    /// each moves as one simple span, f = pi / 2 sqrt(E I / m l^4). All layouts are held against
    /// the modes of the solver; shapes made up of sags come out about 0.1 % too high.
    #[test]
    fn the_frequency_of_a_continuous_beam_is_that_of_its_lowest_mode() {
        let sec = ladder(Ladder::Beam)[0].clone();
        for ls in [
            vec![10.0, 10.0],
            vec![10.0; 3],
            vec![10.0, 15.0],
            vec![10.0, 10.0, 15.0],
            vec![10.0, 20.0, 10.0, 20.0],
            vec![10.0, 20.0, 10.0, 20.0, 10.0, 20.0, 10.0, 20.0, 20.0],
        ] {
            let mut lat = beam_over(&ls, 1000.0, true);
            // only the modes in the plane of the loads are wanted
            let held: Vec<usize> = lat.sup.iter().map(|s| s.0).collect();
            for n in (0..lat.nodes.len()).filter(|n| !held.contains(n)) {
                lat.support(lat.nodes[n], [false, true, false], false);
            }
            let mut gs = vec![Group::new("beam", Ladder::Beam, false)];
            gs[0].fixed = true;
            let fr = frame(&lat, &gs, &[ladder(Ladder::Beam)], &Rules::new());
            let mo = ddc_fem::ModalOptions { modes: 3, mass: ddc_fem::MassModel::Lumped, ..Default::default() };
            let res = ddc_fem::modal(&fr, &Options::default(), &mo).unwrap();
            let upright = |m: &&ddc_fem::Mode| m.shape.iter().zip(&m.mass_shape).map(|(s, p)| s[2] * p[2]).sum::<f64>() > 0.5;
            let mode = res.modes.iter().find(upright).expect("a mode that moves up and down").freq;
            let crit = Crit { nodes: vec![V3::new(5.0, 0.0, 0.0)], limit: 1.0, total: false, stiff: vec![], f_min: 0.0, own: vec![], sag: vec![] };
            let d = design(&lat, &mut gs, &crit, &Rules::new(), BUDGET);
            assert!(rel(d.f1, mode) < 2e-3, "{ls:?}: {} against {mode}", d.f1);
            if ls.iter().all(|l| *l == ls[0]) {
                let hand = PI / 2.0 * (E * sec.iy / (sec.a * DENSITY * ls[0].powi(4))).sqrt();
                assert!(rel(d.f1, hand) < 2e-3, "{ls:?}: {} by hand {hand}", d.f1);
            }
        }
    }

    /// The sets find the largest and the least reaction of every support among all choices of
    /// loaded spans: the sum of what each span alone adds to it, or takes from it.
    #[test]
    fn no_choice_of_loaded_spans_is_worse_for_a_support() {
        for ls in [vec![10.0; 2], vec![10.0; 3], vec![10.0; 5], vec![10.0, 10.0, 10.0, 20.0]] {
            let lat = beam_over(&ls, 1000.0, true);
            let gs = vec![Group::new("beam", Ladder::Beam, false)];
            let sol = solve(&frame(&lat, &gs, &[ladder(Ladder::Beam)], &Rules::new()), &Options::default()).unwrap();
            let sets = loaded_sets(ls.len());
            for k in 0..=ls.len() {
                let node = lat.find(V3::new(ls[..k].iter().sum(), 0.0, 0.0)).unwrap();
                let up = |r: &[(usize, [f64; 6])]| r.iter().find(|x| x.0 == node).unwrap().1[2];
                let alone: Vec<f64> = (0..ls.len()).map(|i| up(&sol.cases[3 + i].reactions)).collect();
                let most: f64 = alone.iter().map(|x| x.max(0.0)).sum();
                let least: f64 = alone.iter().map(|x| x.min(0.0)).sum();
                let told: Vec<f64> = std::iter::once(0).chain((0..sets.len()).map(|i| COMBOS + i * PER_SET)).map(|c| up(&sol.combos[c].reactions)).collect();
                let (hi, lo) = told.iter().fold((0.0f64, 0.0f64), |a, x| (a.0.max(*x), a.1.min(*x)));
                assert!((hi - most).abs() < 1e-3 * most && (lo - least).abs() < 1e-3 * most, "{ls:?}, support {k}: {hi} {lo} against {most} {least}");
            }
        }
    }

    /// Side frames: the stiffness against a frame of two posts and a cross beam pushed inwards.
    /// A stiff chord of 4 bays under an even force N only turns: k a^2 (4 + 1 + 0 + 1 + 4) against
    /// N 4 a gives N = 2.5 k a. On stiff frames every bay is a pinned bar: N = pi^2 E I / a^2.
    #[test]
    fn a_chord_between_side_frames_buckles_over_its_free_length() {
        let side = SideFrames { chord: 0, post: 1, cross: 2, height: 2.5, width: 4.0, bay: 5.0, bays: 4 };
        let mut gs = vec![Group::new("chord", Ladder::Chs, false), Group::new("web", Ladder::Chs, false), Group::new("cross", Ladder::Beam, false)];
        gs[0].idx = 6;
        gs[1].idx = 2;
        let lads = vec![ladder(Ladder::Chs), ladder(Ladder::Chs), ladder(Ladder::Beam)];
        let (chord, post, cross) = (&lads[0][6], &lads[1][2], &lads[2][0]);

        let mut lat = Lat::default();
        let (foot, top) = (|y: f64| V3::new(0.0, y, 0.0), |y: f64| V3::new(0.0, y, 2.5));
        lat.member(foot(0.0), foot(4.0), 2, false);
        for (y, push) in [(0.0, 1000.0), (4.0, -1000.0)] {
            lat.member(foot(y), top(y), 1, false);
            lat.support(foot(y), [true, y == 0.0, true], false);
            lat.support(top(y), [true, false, false], false);
            lat.load(1, top(y), [0.0, push, 0.0]);
        }
        let sol = solve(&frame(&lat, &gs, &lads, &Rules::new()), &Options::default()).unwrap();
        let moved = |y: f64| sol.combos[0].disp[lat.find(top(y)).unwrap()][1];
        let k = 2000.0 / (moved(0.0) - moved(4.0));
        assert!(rel(side.stiffness(post, cross), k) < 1e-3, "{} against {k}", side.stiffness(post, cross));

        let even = [1.0; 4];
        assert!(rel(held_bar(1e12, 1e5, 5.0, &even), 2.5 * 1e5 * 5.0) < 1e-3);
        assert!(rel(held_bar(1e6, 1e12, 5.0, &even), PI * PI * 1e6 / 25.0) < 1e-2);
        // the frames let the chord go over more than one bay, and more so towards its ends
        let ei = E * chord.iy;
        let free = side.free_length(&gs, &lads, &[4e5; 4]);
        assert!(rel(PI * (ei / held_bar(ei, k, 5.0, &even)).sqrt(), free) < 1e-3 && free > 5.0, "{free}");
        assert!(side.free_length(&gs, &lads, &[4e5, 1e5, 1e5, 4e5]) > side.free_length(&gs, &lads, &[1e5, 4e5, 4e5, 1e5]));
    }

    /// One span has nothing to alternate: the same cases and combinations as ever.
    #[test]
    fn a_single_span_gets_no_further_load_case() {
        assert!(loaded_sets(0).is_empty() && loaded_sets(1).is_empty());
        assert_eq!(loaded_sets(2), [vec![0], vec![1]]);
        assert_eq!(loaded_sets(4), [vec![0, 2], vec![1, 3], vec![0, 1, 3], vec![2], vec![1, 2], vec![0, 3], vec![0, 2, 3], vec![1]]);
        let gs = vec![Group::new("beam", Ladder::Beam, false)];
        let lads = vec![ladder(Ladder::Beam)];
        let fr = |split: bool| frame(&continuous(1, 10.0, 1000.0, split), &gs, &lads, &Rules::new());
        assert_eq!((fr(true).cases.len(), fr(true).combos.len()), (3, COMBOS));
        assert_eq!(fr(true), fr(false));
    }

    /// J of rectangles and tubes against a finite-difference solution of the torsion problem
    /// (stress function, 1 and 2 mm grids extrapolated). The tube may be under it, never over.
    #[test]
    fn torsion_constant_of_a_given_profile_matches_the_torsion_problem() {
        use ddc_ops::{Len, Profile as P};
        let j = |p: P| sec_of_profile(&p).unwrap().j;
        let rect = |w, h| j(P::Rect { w: Len::m(w), h: Len::m(h) });
        let tube = |w, h, t| j(P::Tube { w: Len::m(w), h: Len::m(h), t: Len::m(t) });
        assert!(rel(rect(0.2, 0.2), 2.24923e-4) < 1e-3, "{}", rect(0.2, 0.2));
        assert!(rel(rect(0.2, 0.4), 7.31781e-4) < 1e-3, "{}", rect(0.2, 0.4));
        assert_eq!(rect(0.2, 0.4), rect(0.4, 0.2));
        // a very flat plate: b t^3 / 3 (1 - 0.630 t / b)
        let flat = 0.4 * 0.004f64.powi(3) / 3.0 * (1.0 - 0.630 * 0.01);
        assert!(rel(rect(0.4, 0.004), flat) < 1e-3, "{} vs {flat}", rect(0.4, 0.004));
        for (w, h, t, want) in [
            (0.2, 0.2, 0.008, 5.77096e-5),
            (0.2, 0.4, 0.01, 1.92389e-4),
            (0.2, 0.2, 0.04, 1.88969e-4),
            (0.1, 0.2, 0.02, 3.48535e-5),
            (0.2, 0.4, 0.06, 6.69739e-4),
            (0.2, 0.2, 0.09, 2.24889e-4),
        ] {
            let got = tube(w, h, t);
            assert!(got < want * 1.001 && got > want * 0.93, "{w} x {h} x {t}: {got} vs {want}");
        }
    }

    /// An arm of `a` fixed at one end with a cross arm of `b` at the other, `p` down at the free tip.
    fn bent_arm(a: f64, b: f64, p: f64) -> Design {
        use ddc_ops::{Len, Profile as P};
        let (o, c, tip) = (V3::new(0.0, 0.0, 0.0), V3::new(a, 0.0, 0.0), V3::new(a, b, 0.0));
        let mut lat = Lat::default();
        lat.member(o, c, 0, false);
        lat.member(c, tip, 0, false);
        lat.support(o, [true, true, true], true);
        lat.load(1, tip, [0.0, 0.0, -p]);
        let mut gs = vec![Group::new("beam", Ladder::Beam, false)];
        gs[0].fixed = true;
        gs[0].custom = sec_of_profile(&P::Tube { w: Len::m(0.2), h: Len::m(0.2), t: Len::m(0.008) });
        let crit = Crit { nodes: vec![tip], limit: 1.0, total: false, stiff: vec![], f_min: 0.0, own: vec![], sag: vec![] };
        let d = design(&lat, &mut gs, &crit, &Rules::new(), BUDGET);
        assert!(d.failed.is_none(), "{:?}", d.failed);
        d
    }

    /// The tip goes down by P a^3 / 3EI + P b^3 / 3EI + P b^2 a / GJ; the last term is the twist.
    #[test]
    fn a_twisted_tube_deflects_as_far_as_the_closed_form() {
        let (a, b, p) = (3.0, 2.0, 10e3);
        let d = bent_arm(a, b, p);
        // I = (0.2^4 - 0.184^4) / 12, J from the torsion problem
        let (i, j) = (3.781427e-5, 5.77096e-5);
        let want = p * (a.powi(3) + b.powi(3)) / (3.0 * E * i) + p * b * b * a / (G * j);
        assert!(rel(d.defl, want) < 0.02, "{} vs {want}", d.defl);
    }

    /// The check has no torsion in its ratio, so a member that twists must be named.
    #[test]
    fn torsion_stress_is_measured_and_named_as_not_checked() {
        let (a, b, p) = (3.0, 2.0, 10e3);
        let d = bent_arm(a, b, p);
        // T = P b + g b^2 / 2 (factored) over 2 A_m t, times 1 + 2 t / w, against fy / sqrt 3
        let r = Rules::new();
        let g = (0.2f64.powi(2) - 0.184f64.powi(2)) * DENSITY * GRAV;
        let tau = (p * b * r.get("gamma_live") + g * b * b / 2.0 * r.get("gamma_dead")) * 1.08 / (2.0 * 0.192f64.powi(2) * 0.008);
        assert!(rel(d.torsion, tau / (r.get("fy") * 1e6 / 3f64.sqrt())) < 1e-6, "{}", d.torsion);
        assert!(d.notes.iter().any(|n| n.starts_with("torsion:")), "{:?}", d.notes);
    }

    /// The torsion modulus of a tube against the largest shear stress of the same finite-difference
    /// solutions (outer face, 1 mm grid): never more than 0.1 % over it.
    #[test]
    fn torsion_modulus_of_a_tube_does_not_overstate_the_resistance() {
        use ddc_ops::{Len, Profile as P};
        for (w, h, t, want, low) in [
            (0.2, 0.2, 0.008, 5.46018e-4, 0.99),
            (0.2, 0.2, 0.04, 1.48805e-3, 0.95),
            (0.1, 0.2, 0.02, 4.42808e-4, 0.90),
            (0.2, 0.4, 0.06, 3.98938e-3, 0.85),
            (0.2, 0.2, 0.08, 1.66161e-3, 0.75),
        ] {
            let got = sec_of_profile(&P::Tube { w: Len::m(w), h: Len::m(h), t: Len::m(t) }).unwrap().wt;
            assert!(got < want * 1.001 && got > want * low, "{w} x {h} x {t}: {got} vs {want}");
        }
    }

    /// A hanger in tension carries factored load over its area; the ratio is the same
    /// closed-form number, so the sign of the axial force is right.
    #[test]
    fn hanger_ratio_is_the_factored_tension_over_resistance() {
        let (l, f) = (5.0, 40e3);
        let (top, bot) = (V3::new(0.0, 0.0, l), V3::new(0.0, 0.0, 0.0));
        let mut lat = Lat::default();
        lat.member(top, bot, 0, true);
        lat.support(top, [true, true, true], true);
        // a bar has no lateral stiffness: the loaded end is held sideways, free to move down
        lat.support(bot, [true, true, false], true);
        lat.load(1, bot, [0.0, 0.0, -f]);
        let mut gs = vec![Group::new("hanger", Ladder::Round, true)];
        gs[0].fixed = true;
        let s = ladder(Ladder::Round)[gs[0].idx].clone();
        let r = Rules::new();
        let crit = Crit { nodes: vec![bot], limit: 1.0, total: false, stiff: vec![], f_min: 0.0, own: vec![], sag: vec![] };
        let d = design(&lat, &mut gs, &crit, &r, BUDGET);
        assert!(d.failed.is_none(), "{:?}", d.failed);
        let w = s.a * l * DENSITY * GRAV;
        let want = (r.get("gamma_dead") * w + r.get("gamma_live") * f) / (s.a * r.get("fy") * 1e6);
        assert!(rel(d.util[0], want) < 1e-3, "{} vs {want}", d.util[0]);
    }

    /// Sizing grows a strut until it passes, and a stricter rule gives a heavier section.
    #[test]
    fn strut_grows_until_it_passes_and_a_stricter_rule_costs_steel() {
        let build = |util: f64| {
            let mut lat = Lat::default();
            let (a, b) = (V3::new(0.0, 0.0, 0.0), V3::new(0.0, 0.0, 8.0));
            lat.member(a, b, 0, true);
            lat.support(a, [true, true, true], true);
            lat.support(b, [true, true, false], true);
            lat.load(1, b, [0.0, 0.0, -900e3]);
            let mut r = Rules::new();
            r.set("util_max", util).unwrap();
            let mut gs = vec![Group::new("strut", Ladder::Chs, false)];
            let crit = Crit { nodes: vec![b], limit: 1.0, total: false, stiff: vec![], f_min: 0.0, own: vec![], sag: vec![] };
            let d = design(&lat, &mut gs, &crit, &r, BUDGET);
            (d, gs[0].idx)
        };
        let (d1, i1) = build(0.95);
        let (d2, i2) = build(0.5);
        assert!(d1.failed.is_none() && d1.ok && d1.util_max <= 0.95 + 1e-9, "{d1:?}");
        assert!(d2.ok && d2.util_max <= 0.5 + 1e-9, "{d2:?}");
        assert!(i2 > i1 && d2.mass > d1.mass, "{i1} {i2} {} {}", d1.mass, d2.mass);
    }

    /// The sizing gives the same sections whatever the machine is doing: its budget counts solver
    /// work, not the clock. The same grid frame is sized with a budget of half the work of the
    /// full run, at full speed and with every solve made slow; the sections, the solves and the
    /// notes must agree (a clock-driven cut stops much earlier on the slow machine).
    #[test]
    fn a_cut_sizing_does_not_depend_on_how_busy_the_machine_is() {
        let n = 9usize;
        let at = |i: usize, j: usize| V3::new(i as f64 * 4.0, j as f64 * 4.0, 0.0);
        let mut lat = Lat::default();
        for i in 0..n {
            for j in 0..n {
                if i + 1 < n {
                    lat.member(at(i, j), at(i + 1, j), 0, false);
                }
                if j + 1 < n {
                    lat.member(at(i, j), at(i, j + 1), 1, false);
                }
            }
        }
        for (i, j) in [(0, 0), (n - 1, 0), (0, n - 1), (n - 1, n - 1)] {
            lat.support(at(i, j), [true, true, true], true);
        }
        let mid = at(n / 2, n / 2);
        lat.load(1, mid, [0.0, 0.0, -400e3]);
        let crit = Crit { nodes: vec![mid], limit: 0.02, total: false, stiff: vec![0, 1], f_min: 0.0, own: vec![], sag: vec![] };
        let size = |budget: f64| {
            let mut gs = vec![Group::new("x", Ladder::Beam, false), Group::new("y", Ladder::Beam, false)];
            let d = design(&lat, &mut gs, &crit, &Rules::new(), budget);
            (d.solves, d.work.to_bits(), gs.iter().map(|g| g.idx).collect::<Vec<_>>(), d.notes.clone())
        };
        let full = design(&lat, &mut vec![Group::new("x", Ladder::Beam, false), Group::new("y", Ladder::Beam, false)], &crit, &Rules::new(), 1e6);
        assert!(full.solves >= 6, "{} solves: the frame must need several", full.solves);
        let budget = full.work * 0.5 / WORK_PER_S;
        let idle = size(budget);
        assert!(idle.0 < full.solves && idle.0 >= 2, "the budget must cut the run: {} of {}", idle.0, full.solves);
        SLOW_SOLVE.with(|d| d.set(budget.clamp(0.001, 0.2)));
        let slow = size(budget);
        SLOW_SOLVE.with(|d| d.set(0.0));
        assert_eq!(slow, idle);
    }

    /// The recipes that come near the sizing budget give the same op hash whatever the machine is
    /// doing: every solve is made slow (a busy machine), the clock would cut them earlier.
    #[test]
    fn long_span_recipes_do_not_change_when_every_solve_is_slow() {
        use crate::{GeoScript, RunOpts, Sandbox};
        let o = RunOpts::new(ddc_ops::Ref::name(ddc_ops::Cat::Level, "Level 1"), serde_json::json!({}));
        for (name, delay) in [("stadium_roof", 2.0), ("hangar_space_frame", 3.0)] {
            let src = scenes::scene(name).unwrap();
            let fast = Sandbox.run(src, &o).unwrap();
            SLOW_SOLVE.with(|d| d.set(delay));
            let slow = Sandbox.run(src, &o);
            SLOW_SOLVE.with(|d| d.set(0.0));
            let slow = slow.unwrap();
            assert_eq!(fast.hash, slow.hash, "{name}");
        }
    }

    /// A sizing that stopped at its work budget says so, wherever the search was when it stopped.
    #[test]
    fn a_cut_sizing_always_tells_the_person() {
        let n = 7usize;
        let at = |i: usize, j: usize| V3::new(i as f64 * 4.0, j as f64 * 4.0, 0.0);
        let mut lat = Lat::default();
        for i in 0..n {
            for j in 0..n {
                if i + 1 < n {
                    lat.member(at(i, j), at(i + 1, j), 0, false);
                }
                if j + 1 < n {
                    lat.member(at(i, j), at(i, j + 1), 1, false);
                }
            }
        }
        for (i, j) in [(0, 0), (n - 1, 0), (0, n - 1), (n - 1, n - 1)] {
            lat.support(at(i, j), [true, true, true], true);
        }
        let mid = at(n / 2, n / 2);
        lat.load(1, mid, [0.0, 0.0, -400e3]);
        let crit = Crit { nodes: vec![mid], limit: 0.02, total: false, stiff: vec![0, 1], f_min: 0.0, own: vec![], sag: vec![] };
        let size = |budget: f64| {
            let mut gs = vec![Group::new("x", Ladder::Beam, false), Group::new("y", Ladder::Beam, false)];
            let d = design(&lat, &mut gs, &crit, &Rules::new(), budget);
            (d, gs.iter().map(|g| g.idx).collect::<Vec<_>>())
        };
        let (full, full_idx) = size(1e6);
        let mut cuts = 0;
        for k in 1..40 {
            let (d, idx) = size(full.work * f64::from(k) / 40.0 / WORK_PER_S);
            if d.solves < full.solves || idx != full_idx {
                cuts += 1;
                assert!(d.notes.iter().any(|n| n.contains("work budget")), "{k}/40: {} of {} solves, no note: {:?}", d.solves, full.solves, d.notes);
            }
        }
        assert!(cuts >= 10, "the budgets must cut the run often: {cuts}");
    }

    #[test]
    fn rules_refuse_unknown_names_and_values_out_of_range() {
        let mut r = Rules::new();
        assert!(r.set("nonsense", 1.0).unwrap_err().contains("not a rule"));
        assert!(r.set("util_max", 2.0).unwrap_err().contains("outside its range"));
        assert!(r.set("fy", 460.0).is_ok() && r.get("fy") == 460.0);
        for rule in rules() {
            assert!(rule.value >= rule.lo && rule.value <= rule.hi, "{}", rule.id);
            assert!(rule.why.len() > 20, "{} needs a reason", rule.id);
        }
        assert_eq!(rules().len(), 21);
        // each rule has a title and a description in both languages of the UI
        for (lang, text) in [
            ("en", include_str!("../../ui/data/i18n/en/gen_rules.json")),
            ("ru", include_str!("../../ui/data/i18n/ru/gen_rules.json")),
        ] {
            let t: serde_json::Value = serde_json::from_str(text).unwrap();
            for rule in rules() {
                for part in ["title", "desc"] {
                    let k = format!("gen.rule.span.{}.{part}", rule.id);
                    assert!(t[&k].as_str().is_some_and(|x| !x.is_empty()), "{lang}: {k}");
                }
            }
        }
    }
}
