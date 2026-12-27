// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! From the frame calculation to the joints: the forces every member brings to its connection,
//! and the preliminary bolt and weld check over all combinations. Nothing is stored.

use ddc_fem::{CaseResult, Options, Watch};
use ddc_geom::steel::load::{check_loaded, covered, Action, BoltUse, MemberUse, Strengths, WeldUse};
use ddc_geom::steel::Conn;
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
        out.push(if s <= e { At { member: i, seg: a, end: 0 } } else { At { member: i, seg: b, end: 1 } });
    }
    Some(out)
}

/// End forces act on the member: the joint gets the opposite.
fn actions(o: &RunOutcome, at: &[At], r: &CaseResult) -> Vec<Action> {
    at.iter()
        .map(|a| {
            let (s, q) = (&o.input.segs[a.seg], &r.end_forces[a.seg][a.end]);
            let world = |k: usize| v(s.x) * -q[k] + v(s.y) * -q[k + 1] + v(s.z) * -q[k + 2];
            let (p, out) = if a.end == 0 { (s.start, v(s.x)) } else { (s.end, -v(s.x)) };
            Action { member: a.member, at: v(p), out, f: world(0), m: world(3) }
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
    let sets = used.iter().map(|r| JointSet { name: r.name.clone(), actions: actions(&o, &at, r) }).collect();
    Ok(JointForces { conn: c, members: rep.spec.members, sets, factored, status: o.status })
}

/// The worst of a thing over all sets, with the set that gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Worst<T> {
    pub set: String,
    pub of: T,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemberResult {
    pub member: usize,
    /// One per direction of bolts.
    pub bolts: Vec<Worst<BoltUse>>,
    pub weld: Option<Worst<WeldUse>>,
    /// Under some set a moment stays that the arrangement cannot carry.
    pub unmet: bool,
    /// Highest moment the frame puts on the joint itself, N m.
    pub moment: f64,
}

fn bolt_rank(b: &BoltUse) -> f64 {
    b.ratio.unwrap_or(0.0).max(b.bearing.unwrap_or(0.0))
}

impl MemberResult {
    /// Highest ratio of all; none while no strength is given.
    pub fn ratio(&self) -> Option<f64> {
        let b = self.bolts.iter().flat_map(|b| [b.of.ratio, b.of.bearing]);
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
        bolts: u.bolts.into_iter().map(|of| Worst { set: set(), of }).collect(),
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
        let more = bolt_rank(&of)
            .total_cmp(&bolt_rank(&w.of))
            .then((of.shear + of.tension).total_cmp(&(w.of.shear + w.of.tension)));
        if more.is_gt() {
            *w = Worst { set: set.to_string(), of };
        }
    }
    if let (Some(w), Some(of)) = (&mut r.weld, u.weld) {
        if of.stress > w.of.stress {
            *w = Worst { set: set.to_string(), of };
        }
    }
}
