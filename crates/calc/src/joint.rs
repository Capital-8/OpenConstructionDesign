// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! From the frame calculation to the joints: the forces every member brings to its connection,
//! and the preliminary bolt and weld check over all combinations. Nothing is stored.

use ddc_fem::{CaseResult, Options, Watch};
use ddc_geom::steel::load::{check_loaded, covered, Action, BoltUse, MemberUse, Strengths, WeldUse};
use ddc_geom::steel::{Conn, ConnKind};
use ddc_geom::{v3, V3};
use ddc_model::{member_key, Model};

use crate::{build_input, solve_input_watched, CalcError, Resolver, RunOutcome, P3};

/// The forces on one joint under one combination (or one load case).
#[derive(Clone, Debug, PartialEq)]
pub struct JointSet {
    pub name: String,
    pub actions: Vec<Action>,
}

/// All a joint check needs; the strengths can change without another frame calculation.
#[derive(Clone, Debug)]
pub struct JointForces {
    pub conn: Conn,
    /// Joined members, as `Action::member` counts them.
    pub members: Vec<(String, i64)>,
    pub sets: Vec<JointSet>,
    /// True for combinations of a limit state, false for bare load cases without factors.
    pub factored: bool,
    /// The frame run itself: `ok` or `suspect`.
    pub status: &'static str,
}

#[derive(Debug)]
pub enum JointError {
    /// No connection to calculate: it cannot be built, or the program does not check its kind.
    Kind,
    NoLoads,
    /// The frame does not reach the joint: a member is left out of the calculation.
    NoForces,
    Calc(CalcError),
}

impl From<CalcError> for JointError {
    fn from(e: CalcError) -> Self {
        JointError::Calc(e)
    }
}

impl From<ddc_model::Error> for JointError {
    fn from(e: ddc_model::Error) -> Self {
        JointError::Calc(e.into())
    }
}

impl std::fmt::Display for JointError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JointError::Kind => write!(f, "this kind of joint is not checked"),
            JointError::NoLoads => write!(f, "no load cases"),
            JointError::NoForces => write!(f, "the members of the joint are not in the frame"),
            JointError::Calc(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for JointError {}

fn v(p: P3) -> V3 {
    v3(p[0], p[1], p[2])
}

/// Solver members of one model member and which of its ends is at the joint.
struct At {
    member: usize,
    seg: usize,
    end: usize,
}

/// How far from the node of a joint the frame may end its member (the cut at the face of a deep
/// support), m.
const REACH: f64 = 0.5;

/// The end at the joint of a member `len` long, its ends `s` and `e` from the node; a member that
/// runs past the joint has none.
fn near_end(s: f64, e: f64, len: f64) -> Option<usize> {
    (s.min(e) <= REACH.min(len / 4.0)).then_some(usize::from(e < s))
}

/// Where the joined members end at the node. The first member of every kind but a foot plate is
/// the support the others are fixed to: it brings nothing of its own.
fn ends(o: &RunOutcome, conn: &Conn, members: &[(String, i64)]) -> Option<Vec<At>> {
    let first = usize::from(members.len() > 1);
    let mut out = vec![];
    for (i, (kind, id)) in members.iter().enumerate().skip(first) {
        let key = format!("{}#", member_key(kind, *id));
        let mine = || o.input.seg_keys.iter().enumerate().filter(|k| k.1.starts_with(&key)).map(|k| k.0);
        let (a, b) = (mine().next()?, mine().next_back()?);
        let far = |p: P3| (v(p) - conn.node).len();
        let (s, e) = (far(o.input.segs[a].start), far(o.input.segs[b].end));
        let end = near_end(s, e, mine().map(|k| o.input.segs[k].len).sum())?;
        out.push(At { member: i, seg: [a, b][end], end });
    }
    Some(out)
}

/// End forces act on the member: the joint gets the opposite. At the end `end` of a solver member:
/// the point, the direction into the member, force and moment.
fn end_force(o: &RunOutcome, r: &CaseResult, seg: usize, end: usize) -> [V3; 4] {
    let (s, q) = (&o.input.segs[seg], &r.end_forces[seg][end]);
    let world = |k: usize| v(s.x) * -q[k] + v(s.y) * -q[k + 1] + v(s.z) * -q[k + 2];
    let (p, out) = if end == 0 { (s.start, v(s.x)) } else { (s.end, -v(s.x)) };
    [v(p), out, world(0), world(3)]
}

/// All that the foot of a column carries, at the point `at`: what the support gives back, or on a
/// frame below the plate the forces of everything that rises from it.
fn whole_foot(o: &RunOutcome, r: &CaseResult, a: &At, at: V3) -> Option<(V3, V3)> {
    let fr = &o.input.frame;
    let node = |seg: usize, end: usize| if end == 0 { fr.members[seg].i } else { fr.members[seg].j };
    let foot = node(a.seg, a.end);
    let held = |s: &ddc_fem::Support| s.node == foot && s.dof[..3].iter().any(|d| *d != ddc_fem::Restraint::Free);
    if fr.supports.iter().any(held) {
        let (_, q) = r.reactions.iter().find(|x| x.0 == foot)?;
        let (f, m) = (v3(-q[0], -q[1], -q[2]), v3(-q[3], -q[4], -q[5]));
        return Some((f, m + (v(fr.nodes[foot]) - at).cross(f)));
    }
    let ends = (0..fr.members.len()).flat_map(|k| [(k, 0), (k, 1)]).filter(|(k, e)| node(*k, *e) == foot);
    let up = ends.map(|(k, e)| end_force(o, r, k, e)).filter(|x| x[1].z > 0.1);
    Some(up.fold((V3::default(), V3::default()), |(f, m), [p, _, g, n]| (f + g, m + n + (p - at).cross(g))))
}

fn actions(o: &RunOutcome, conn: &Conn, at: &[At], r: &CaseResult) -> Vec<Action> {
    at.iter()
        .map(|a| {
            let [p, out, f, m] = end_force(o, r, a.seg, a.end);
            let whole = (conn.kind == ConnKind::FootPlate).then(|| whole_foot(o, r, a, p)).flatten();
            Action { member: a.member, at: p, out, f, m, whole }
        })
        .collect()
}

/// Builds the connection, solves the frame of the current model and reads the forces on the joint.
pub fn joint_forces(model: &Model, conn: i64, resolver: Option<Resolver>) -> Result<JointForces, JointError> {
    joint_forces_watched(model, conn, resolver, &mut |_, _, _| true)
}

/// [`joint_forces`] with the progress of the solve; when `watch` returns false it ends with an error.
pub fn joint_forces_watched(
    model: &Model,
    conn: i64,
    resolver: Option<Resolver>,
    watch: Watch,
) -> Result<JointForces, JointError> {
    let rep = model.steel_conn_report(conn)?;
    let c = rep.conn.filter(|c| covered(c.kind).0).ok_or(JointError::Kind)?;
    let inp = build_input(model, resolver)?;
    if inp.case_ids.is_empty() {
        return Err(JointError::NoLoads);
    }
    let o = solve_input_watched(inp, &Options::default(), watch)?;
    let at = ends(&o, &c, &rep.spec.members).filter(|a| !a.is_empty()).ok_or(JointError::NoForces)?;
    let limit: Vec<i64> = model
        .load_combos()?
        .into_iter()
        .filter(|x| matches!(x.state.as_str(), "uls" | "accidental" | "seismic"))
        .map(|x| x.id)
        .collect();
    let mut used: Vec<&CaseResult> =
        o.input.combo_ids.iter().zip(&o.solution.combos).filter(|(id, _)| limit.contains(id)).map(|x| x.1).collect();
    let factored = !used.is_empty();
    if !factored {
        used = o.solution.cases.iter().collect();
    }
    let sets = used.iter().map(|r| JointSet { name: r.name.clone(), actions: actions(&o, &c, &at, r) }).collect();
    Ok(JointForces { conn: c, members: rep.spec.members, sets, factored, status: o.status })
}

/// The worst of a thing over all sets, with the set that gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Worst<T> {
    pub set: String,
    pub of: T,
}

/// Bearing has its worst set of its own: the most sheared bolt need not be the most used one.
#[derive(Clone, Debug, PartialEq)]
pub struct WorstBolt {
    pub set: String,
    pub of: BoltUse,
    pub bearing: Option<Worst<f64>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemberResult {
    pub member: usize,
    /// One per direction of bolts.
    pub bolts: Vec<WorstBolt>,
    pub weld: Option<Worst<WeldUse>>,
    /// Under some set a moment stays that the arrangement cannot carry.
    pub unmet: bool,
    /// Highest moment the frame puts on the joint itself, N m.
    pub moment: f64,
}

impl MemberResult {
    /// Highest ratio of all; none while no strength is given.
    pub fn ratio(&self) -> Option<f64> {
        let b = self.bolts.iter().flat_map(|b| [b.of.ratio, b.bearing.as_ref().map(|w| w.of)]);
        b.chain([self.weld.as_ref().and_then(|w| w.of.ratio)]).flatten().reduce(f64::max)
    }
}

/// The answer for the whole joint. There is no "fine": some ways to fail are never calculated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Something that is checked does not hold.
    Fails,
    NotFullyChecked,
}

/// Strengths the result needs and nobody gave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Missing {
    pub shear: bool,
    pub tension: bool,
    pub bearing: bool,
    pub weld: bool,
}

pub fn verdict(all: &[MemberResult]) -> Verdict {
    match all.iter().any(|r| r.unmet || r.ratio().is_some_and(|x| x > 1.0)) {
        true => Verdict::Fails,
        false => Verdict::NotFullyChecked,
    }
}

pub fn missing(all: &[MemberResult], s: &Strengths) -> Missing {
    let none = |x: Option<f64>| x.is_none_or(|v| v <= 0.0);
    let bolts = all.iter().any(|r| !r.bolts.is_empty());
    Missing {
        shear: bolts && none(s.shear),
        tension: bolts && none(s.tension),
        bearing: bolts && none(s.bearing),
        weld: all.iter().any(|r| r.weld.is_some()) && none(s.weld),
    }
}

impl JointForces {
    pub fn check(&self, s: &Strengths) -> Vec<MemberResult> {
        let mut out: Vec<MemberResult> = vec![];
        for set in &self.sets {
            for u in check_loaded(&self.conn, &set.actions, s) {
                let m = set.actions.iter().find(|a| a.member == u.member).map_or(0.0, |a| a.m.len());
                match out.iter_mut().find(|r| r.member == u.member) {
                    Some(r) => merge(r, u, &set.name, m),
                    None => out.push(first(u, &set.name, m)),
                }
            }
        }
        out
    }
}

fn first(u: MemberUse, set: &str, moment: f64) -> MemberResult {
    let set = || set.to_string();
    MemberResult {
        member: u.member,
        bolts: u
            .bolts
            .into_iter()
            .map(|of| WorstBolt { set: set(), bearing: of.bearing.map(|of| Worst { set: set(), of }), of })
            .collect(),
        weld: u.weld.map(|of| Worst { set: set(), of }),
        unmet: u.unmet,
        moment,
    }
}

fn merge(r: &mut MemberResult, u: MemberUse, set: &str, moment: f64) {
    r.unmet |= u.unmet;
    r.moment = r.moment.max(moment);
    // the bolts of a joint do not depend on the forces: the groups come in the same order
    for (w, of) in r.bolts.iter_mut().zip(u.bolts) {
        if of.bearing > w.bearing.as_ref().map(|b| b.of) {
            w.bearing = of.bearing.map(|of| Worst { set: set.to_string(), of });
        }
        let used = |b: &BoltUse| b.ratio.unwrap_or(0.0);
        let more = used(&of)
            .total_cmp(&used(&w.of))
            .then((of.shear + of.tension).total_cmp(&(w.of.shear + w.of.tension)));
        if more.is_gt() {
            (w.set, w.of) = (set.to_string(), of);
        }
    }
    if let (Some(w), Some(of)) = (&mut r.weld, u.weld) {
        if of.stress > w.of.stress {
            *w = Worst { set: set.to_string(), of };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_that_runs_past_the_joint_has_no_end_there() {
        assert_eq!((near_end(0.1, 5.9, 6.0), near_end(5.9, 0.1, 6.0)), (Some(0), Some(1)));
        assert_eq!(near_end(3.0, 3.0, 6.0), None);
        assert_eq!(near_end(0.4, 0.5, 0.9), None, "a short member through the joint");
    }

    #[test]
    fn each_ratio_keeps_the_set_that_gives_its_worst() {
        let bolt = |ratio: f64, bearing: f64| BoltUse {
            count: 4,
            size: "M20".into(),
            anchor: false,
            shear: 1.0,
            tension: 1.0,
            ratio: Some(ratio),
            bearing: Some(bearing),
        };
        let one = |b: BoltUse| MemberUse { member: 0, bolts: vec![b], weld: None, unmet: false };
        for (a, b) in [((0.9, 0.5), (0.6, 1.2)), ((0.6, 1.2), (0.9, 0.5))] {
            let mut r = first(one(bolt(a.0, a.1)), "A", 0.0);
            merge(&mut r, one(bolt(b.0, b.1)), "B", 0.0);
            let w = &r.bolts[0];
            assert_eq!((w.of.ratio, w.bearing.as_ref().map(|x| x.of)), (Some(0.9), Some(1.2)));
            assert_ne!(w.set, w.bearing.as_ref().unwrap().set);
            assert_eq!(verdict(&[r]), Verdict::Fails);
        }
    }
}
