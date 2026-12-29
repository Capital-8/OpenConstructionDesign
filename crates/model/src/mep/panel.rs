// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What the properties of one run need: the parts it is joined to, edits that keep every joint
//! closed or say why not, and a size for a given flow chosen among the sizes the project has.

use std::collections::{HashMap, HashSet, VecDeque};

use ddc_geom::mep::{duct_sizing, fittings, Domain, PipeMaterial, Shape, SystemKind};
use rusqlite::types::Value;

use super::manual::{accepts, link_port, port_row};
use super::{edit, invalid, p3, size_label, FittingKind, MepNetwork, RunSpec};
use crate::ops::Inv;
use crate::{Error, Model};

/// Shortest vertical leg an end height may leave, m.
const MIN_RISE: f64 = 0.01;
/// Absolute roughness of drawn copper and plastic pipe, m.
const ROUGH_SMOOTH: f64 = 1.5e-6;

/// Where on the run a joint is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum JointAt {
    Start,
    Branch,
    End,
}

/// A joint of one run with what meets it there.
#[derive(Clone, Debug, PartialEq)]
pub struct RunJoint {
    pub at: JointAt,
    pub point: (f64, f64, f64),
    /// The other runs, by id.
    pub runs: Vec<i64>,
    /// Component and its connector.
    pub port: Option<(i64, String)>,
    pub fitting: Option<FittingKind>,
    pub capped: bool,
}

impl RunJoint {
    /// Nothing is joined here and no cap closes it.
    pub fn open(&self) -> bool {
        self.runs.is_empty() && self.port.is_none() && !self.capped
    }
}

/// What a size must keep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RunLimit {
    /// At most this speed, m/s.
    Speed(f64),
    /// At most this pressure loss of a straight, Pa/m.
    Loss(f64),
}

/// One size with the flow through it.
#[derive(Clone, Debug, PartialEq)]
pub struct SizeTry {
    pub shape: Shape,
    pub wall: f64,
    pub dn: Option<u32>,
    pub label: String,
    /// Free area, m2, and hydraulic diameter, m.
    pub area: f64,
    pub dh: f64,
    /// m/s
    pub speed: f64,
    pub re: f64,
    pub lambda: f64,
    /// Pa/m
    pub loss: f64,
    pub keeps: bool,
}

/// The sizes the project has for a run, small to large, each with its calculation.
#[derive(Clone, Debug, PartialEq)]
pub struct SizePlan {
    pub now: SizeTry,
    pub tries: Vec<SizeTry>,
    /// The smallest that keeps the limit.
    pub pick: Option<usize>,
    /// Density, kg/m3, kinematic viscosity, m2/s, and roughness, m, the numbers come from.
    pub rho: f64,
    pub nu: f64,
    pub rough: f64,
}

/// The last point put at world height `z`: the start stays, the level legs share the fall and
/// steep legs keep theirs. A run of vertical legs only gets a longer or shorter last leg.
pub fn with_end_z(s: &RunSpec, z: f64) -> Result<RunSpec, Error> {
    let p = s.pts();
    let n = p.len();
    if !z.is_finite() || n < 2 {
        return invalid("mep.err.fall_limit");
    }
    let (mut plan, mut steep) = (0.0, 0.0);
    for w in p.windows(2) {
        let (run, dz) = ((w[1].x - w[0].x).hypot(w[1].y - w[0].y), w[1].z - w[0].z);
        if run < 1e-9 || dz.abs() > run {
            steep += dz;
        } else {
            plan += run;
        }
    }
    let mut r = edit::baked(s);
    if plan < 1e-9 {
        let (old, new) = (p[n - 1].z - p[n - 2].z, z - p[n - 2].z);
        if old * new <= 0.0 || new.abs() < MIN_RISE {
            return invalid("mep.err.riser_end");
        }
        r.points = p.into_iter().map(p3).collect();
        r.points[n - 1].2 = z;
        return Ok(r);
    }
    let pct = (p[0].z + steep - z) / plan * 100.0;
    if pct.abs() > 100.0 {
        return invalid("mep.err.fall_limit");
    }
    r.points = ddc_geom::mep::apply_slope(&p, pct).into_iter().map(p3).collect();
    Ok(r)
}

/// `s` in the size `t`.
pub fn with_size(s: &RunSpec, t: &SizeTry) -> RunSpec {
    let mut r = edit::baked(s);
    r.section.shape = t.shape;
    r.section.wall = t.wall;
    r.dn = t.dn;
    r
}

/// Density, viscosity and roughness for a filled duct or pipe; None: the formula does not fit.
fn fluid(kind: SystemKind, s: &RunSpec) -> Option<(f64, f64, f64)> {
    let water = |t: f64| {
        let rough = match s.material {
            None | Some(PipeMaterial::Steel) => fittings::ROUGH_STEEL,
            Some(_) => ROUGH_SMOOTH,
        };
        Some((fittings::water_rho(t), fittings::water_nu(t), rough))
    };
    match kind {
        SystemKind::SupplyAir | SystemKind::ReturnAir | SystemKind::ExhaustAir => {
            Some((duct_sizing::RHO, duct_sizing::NU, duct_sizing::ROUGH))
        }
        _ => water(water_temp(kind)?),
    }
}

/// Usual water temperature of a system, C.
fn water_temp(kind: SystemKind) -> Option<f64> {
    match kind {
        SystemKind::ColdWater | SystemKind::ChilledWater => Some(10.0),
        SystemKind::HotWater | SystemKind::Heating => Some(60.0),
        _ => None,
    }
}

/// The calculation for `s` at `flow` (air m3/h, water l/s).
fn try_size(s: &RunSpec, kind: SystemKind, flow: f64, limit: RunLimit) -> Option<SizeTry> {
    let inner = s.section.inner();
    let (rho, nu, rough) = fluid(kind, s)?;
    if !inner.valid() {
        return None;
    }
    let area = inner.area();
    let dh = 4.0 * area / inner.perimeter();
    let (speed, loss) = match water_temp(kind) {
        Some(t) => fittings::pipe_friction(flow * 3.6, dh, t, rough),
        None => (duct_sizing::velocity(flow, area), duct_sizing::friction(flow, dh, area)),
    };
    Some(SizeTry {
        shape: s.section.shape,
        wall: s.section.wall,
        dn: s.dn,
        label: size_label(&s.section, s.dn),
        area,
        dh,
        speed,
        re: speed * dh / nu,
        lambda: loss * dh / (rho * speed * speed / 2.0),
        loss,
        keeps: match limit {
            RunLimit::Speed(v) => speed <= v + 1e-9,
            RunLimit::Loss(r) => loss <= r + 1e-9,
        },
    })
}

/// Runs joined to `run` in its network, itself included, and the connectors they reach. A device
/// joins the runs on its connectors.
fn joined_to(net: &MepNetwork, run: i64) -> (Vec<i64>, Vec<(i64, String)>) {
    let (mut of_run, mut of_comp): (HashMap<i64, Vec<usize>>, HashMap<i64, Vec<usize>>) = Default::default();
    for (i, n) in net.nodes.iter().enumerate() {
        for (r, _) in &n.arms {
            of_run.entry(*r).or_default().push(i);
        }
        if let Some((c, _)) = &n.port {
            of_comp.entry(*c).or_default().push(i);
        }
    }
    let mut runs = vec![run];
    let mut ports = vec![];
    let (mut seen_run, mut seen_comp, mut seen) = (HashSet::from([run]), HashSet::new(), HashSet::new());
    let mut todo: VecDeque<usize> = of_run.get(&run).into_iter().flatten().copied().collect();
    while let Some(i) = todo.pop_front() {
        if !seen.insert(i) {
            continue;
        }
        let n = &net.nodes[i];
        for (r, _) in &n.arms {
            if seen_run.insert(*r) {
                runs.push(*r);
                todo.extend(of_run.get(r).into_iter().flatten());
            }
        }
        if let Some((c, name)) = &n.port {
            ports.push((*c, name.clone()));
            if seen_comp.insert(*c) {
                todo.extend(of_comp.get(c).into_iter().flatten());
            }
        }
    }
    runs.sort_unstable();
    (runs, ports)
}

impl Model {
    /// The joints of a run from its start to its end, open and capped ends included.
    pub fn mep_run_joints(&self, id: i64) -> Result<Vec<RunJoint>, Error> {
        let s = self.mep_run(id)?;
        let net = self.mep_network(Some(s.system))?;
        let mut out = vec![];
        for n in &net.nodes {
            let Some(arm) = n.arms.iter().find(|a| a.0 == id) else { continue };
            let at = match arm.1 {
                0 => JointAt::Start,
                1 => JointAt::End,
                _ => JointAt::Branch,
            };
            let mut runs: Vec<i64> = n.arms.iter().map(|a| a.0).filter(|r| *r != id).collect();
            runs.sort_unstable();
            runs.dedup();
            let capped = match at {
                JointAt::Start => s.caps.0,
                JointAt::End => s.caps.1,
                JointAt::Branch => false,
            };
            out.push(RunJoint { at, point: n.at, runs, port: n.port.clone(), fitting: n.fitting.clone(), capped });
        }
        let from = s.points.first().copied().unwrap_or_default();
        let far = |p: (f64, f64, f64)| (p.0 - from.0).hypot(p.1 - from.1).hypot(p.2 - from.2);
        out.sort_by(|a, b| a.at.cmp(&b.at).then(far(a.point).total_cmp(&far(b.point))));
        Ok(out)
    }

    /// Parts and open ends of a system; None: its network does not build.
    fn joint_state(&self, system: i64) -> Option<(usize, usize)> {
        self.mep_network(Some(system)).ok().map(|n| (n.parts(), n.open_ends.len()))
    }

    fn still_joined(&self, system: i64, was: Option<(usize, usize)>) -> Result<(), Error> {
        let Some((parts, open)) = was else { return Ok(()) };
        match self.joint_state(system) {
            None => invalid("mep.err.no_room"),
            Some((p, o)) if p > parts || o > open => invalid("mep.err.would_open"),
            Some(_) => Ok(()),
        }
    }

    /// Edits a run as its properties do: joined runs follow, and an edit that would open a joint
    /// or leave no room for a fitting is refused. One undo step.
    pub fn mep_set_run(&mut self, id: i64, s: &RunSpec) -> Result<(), Error> {
        let cur = self.mep_run(id)?;
        let was = self.joint_state(cur.system);
        let r = self.mep_group("mep_run_edit", |m| {
            m.mep_edit_run(id, s)?;
            m.still_joined(cur.system, was)
        });
        if r.is_err() {
            // notes of an edit that was taken back
            super::take_follow_problems();
        }
        r
    }

    /// Gives a run and all it is joined to another system, so no joint opens. Returns how many
    /// runs changed; one undo step.
    pub fn mep_set_run_system(&mut self, id: i64, system: i64) -> Result<usize, Error> {
        let cur = self.mep_run(id)?;
        if cur.system == system {
            return Ok(0);
        }
        let kind = self
            .mep_systems()?
            .into_iter()
            .find(|s| s.id == system)
            .map(|s| s.kind)
            .ok_or_else(|| Error::Invalid(format!("no such system {system}")))?;
        let ports = self.component_ports(None)?;
        let (runs, links) = match self.mep_network_with(Some(cur.system), &ports) {
            Ok(net) => joined_to(&net, id),
            Err(_) => (vec![id], vec![]),
        };
        let refuses = |l: &(i64, String)| ports.iter().any(|p| p.comp == l.0 && p.name == l.1 && !accepts(p, kind));
        if links.iter().any(refuses) {
            return invalid("mep.err.system_connector");
        }
        let was_ok = self.net_builds(system);
        self.mep_group("mep_run_edit", |m| {
            for r in &runs {
                let s = RunSpec { system, ..m.mep_run(*r)? };
                m.update_mep_run(*r, &s)?;
            }
            if !links.is_empty() {
                m.op("mep_port_link", |db| {
                    let mut inv = Inv::default();
                    for (comp, name) in &links {
                        if let Some(row) = port_row(db, *comp, name)?.filter(|r| r.system == Some(cur.system)) {
                            inv = link_port(db, *comp, name, system, row.stub)?.then(inv);
                        }
                    }
                    // the cables of a panel run where its trays went
                    let panels: HashSet<i64> = links.iter().map(|l| l.0).collect();
                    for panel in panels {
                        let own = [Value::Integer(panel), Value::Integer(cur.system)];
                        inv = inv.restore_where(db, "elec_circuit", "panel=?1 AND system=?2", &own)?;
                        db.execute(
                            "UPDATE elec_circuit SET system=?3 WHERE panel=?1 AND system=?2",
                            [panel, cur.system, system],
                        )?;
                    }
                    Ok(((), id, inv))
                })?;
            }
            m.mep_valid(system, was_ok).map_err(|_| Error::Invalid("mep.err.no_room".into()))
        })?;
        Ok(runs.len())
    }

    /// Sizes the project has for this kind of run (same shape, same pipe material) at `flow` (air
    /// m3/h, water l/s), and the smallest that keeps `limit`. Nothing is written.
    pub fn mep_size_plan(&self, id: i64, flow: f64, limit: RunLimit) -> Result<SizePlan, Error> {
        let (RunLimit::Speed(most) | RunLimit::Loss(most)) = limit;
        if ![flow, most].iter().all(|v| v.is_finite() && *v > 0.0) {
            return invalid("mep.err.size_input");
        }
        let s = self.mep_run(id)?;
        let kind = self.mep_systems()?.into_iter().find(|x| x.id == s.system).map(|x| x.kind);
        let fits = kind.filter(|_| matches!(s.section.domain, Domain::Duct | Domain::Pipe));
        let Some((kind, (rho, nu, rough))) = fits.and_then(|k| Some((k, fluid(k, &s)?))) else {
            return invalid("mep.err.size_kind");
        };
        let Some(now) = try_size(&s, kind, flow, limit) else { return invalid("mep.err.size_kind") };
        let mut tries: Vec<SizeTry> = vec![];
        for other in self.mep_runs(None)? {
            let Ok(o) = self.mep_run(other) else { continue };
            let same = o.section.domain == s.section.domain
                && std::mem::discriminant(&o.section.shape) == std::mem::discriminant(&s.section.shape)
                && o.material == s.material;
            if !same || tries.iter().any(|t| (t.shape, t.wall, t.dn) == (o.section.shape, o.section.wall, o.dn)) {
                continue;
            }
            let mut x = s.clone();
            x.section.shape = o.section.shape;
            x.section.wall = o.section.wall;
            x.dn = o.dn;
            tries.extend(try_size(&x, kind, flow, limit));
        }
        tries.sort_by(|a, b| a.area.total_cmp(&b.area));
        let pick = tries.iter().position(|t| t.keeps);
        Ok(SizePlan { now, tries, pick, rho, nu, rough })
    }
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
