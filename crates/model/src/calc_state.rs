// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The state of everything the frame calculation reads, as one short code. A run stores the code
//! of the model it was solved for; another code now means that the result is outdated. Names,
//! colours, sources and views are not read by the solver and are not in it.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

use ddc_geom::V3;

use crate::{AnPanel, Analytical, CalcRun, Error, Model, ReviewState, RunNote, RunValues};

/// Where a run keeps the code in its stats.
pub const INPUT_STATE: &str = "input_state";

/// Raised when the same model gives other results than before: runs of the earlier method are
/// then outdated although the model has not changed.
const METHOD: u32 = 1;

/// Text keys of element kinds the calculation has no place for, with their English names.
pub(crate) const LEFT_OUT_KINDS: [(&str, &str); 8] = [
    ("elem.roof.many", "Roofs"),
    ("calc.left.slabs", "Sloped slabs"),
    ("calc.left.members", "Curved columns and beams"),
    ("elem.truss.many", "Trusses"),
    ("elem.beam_system.many", "Beam systems"),
    ("type_dialog.warn.cat.gridshell", "Grid shells"),
    ("elem.stair.many", "Stairs"),
    ("elem.ramp.many", "Ramps"),
];

const EC8: [&str; 7] =
    ["seismic.pga", "seismic.soil", "seismic.s", "seismic.tb", "seismic.tc", "seismic.td", "seismic.beta"];
const ASCE7: [&str; 3] = ["seismic.sds", "seismic.sd1", "seismic.tl"];

/// Ten digits: what an edit changes, not the noise of a value computed again. `+ 0.0` drops -0.
fn num(o: &mut String, x: f64) {
    let _ = write!(o, "{:.9e} ", x + 0.0);
}

/// A place or direction in space to a tenth of a micrometre.
fn at(o: &mut String, p: V3) {
    for x in [p.x, p.y, p.z] {
        let _ = write!(o, "{} ", (x * 1e7).round() as i64);
    }
}

/// The one text key about the age of a run, from its material values and its whole input.
pub(crate) fn age(values: RunValues, input: RunValues) -> Option<&'static str> {
    values.warning().or(match input {
        RunValues::Same => None,
        RunValues::Other => Some("calc.run_outdated"),
        RunValues::Unknown => Some("calc.run_unknown"),
    })
}

fn is_floor(p: &AnPanel) -> bool {
    p.kind == "slab" && !matches!(p.role, "excluded" | "line_support")
}

/// Load-bearing walls at each node.
fn walls_at(an: &Analytical) -> HashMap<usize, Vec<i64>> {
    let mut at: HashMap<usize, Vec<i64>> = HashMap::new();
    for w in an.panels.iter().filter(|w| w.role == "line_support") {
        w.nodes.iter().for_each(|n| at.entry(*n).or_default().push(w.id));
    }
    at
}

impl Model {
    /// The code of the calculation input as it is now; none while a load stands on a filter whose
    /// hits are not known for this state of the model.
    pub fn calc_input_state(&self) -> Result<Option<String>, Error> {
        // the filter hits are no part of the file, so a kept answer belongs to them too
        let hits = crate::review::result_hash(&[format!("{:?}", self.load_filters.borrow())]);
        let hits = u64::from_str_radix(&hits, 16).unwrap_or(0) as i64;
        self.read_cached("calc_input_state", hits, i64::from(self.load_filters_current()), || self.read_input_state())
    }

    fn read_input_state(&self) -> Result<Option<String>, Error> {
        let an = self.analytical()?;
        let mut parts = vec![format!("method {METHOD}")];
        let mut mats: HashMap<&str, String> = HashMap::new();
        let mut used = BTreeSet::new();
        for m in an.members.iter().filter(|m| m.role != "excluded") {
            if !mats.contains_key(m.material.as_str()) {
                let mut o = String::new();
                for x in self.frame_material(&m.material)?.into_iter().flatten() {
                    num(&mut o, x);
                }
                mats.insert(&m.material, o);
            }
            let mut o = format!("{} {:?} {}| ", m.key, m.releases, mats[m.material.as_str()]);
            for &n in &m.nodes {
                used.insert(n);
                at(&mut o, an.nodes[n]);
            }
            for v in [m.ecc[0], m.ecc[1], m.axes.0, m.axes.1] {
                at(&mut o, v);
            }
            if let Some(s) = m.section.map(|s| &an.sections[s].props) {
                for x in [s.area, s.iy, s.iz, s.j, s.avy, s.avz] {
                    num(&mut o, x);
                }
            }
            parts.push(o);
        }
        for s in an.supports.iter().filter(|s| used.contains(&s.node)) {
            let mut o = format!("support {:?} ", s.fixed);
            at(&mut o, an.nodes[s.node]);
            for x in s.springs {
                num(&mut o, x);
            }
            parts.push(o);
        }
        let walls = walls_at(&an);
        let on_wall = |a: usize, b: usize| match (walls.get(&a), walls.get(&b)) {
            (Some(a), Some(b)) => a.iter().any(|w| b.contains(w)),
            _ => false,
        };
        for p in an.panels.iter().filter(|p| is_floor(p)) {
            let w = self.slab_weight(p.id)?;
            let mut o = format!("{} {} ", p.key, w.no_density.len());
            num(&mut o, w.kg_m2);
            for (k, &n) in p.nodes.iter().enumerate() {
                at(&mut o, an.nodes[n]);
                let _ = write!(o, "{} ", on_wall(n, p.nodes[(k + 1) % p.nodes.len()]));
            }
            for n in p.inner.iter().filter(|n| used.contains(n)) {
                o.push_str("in ");
                at(&mut o, an.nodes[*n]);
            }
            for h in &p.holes {
                o.push_str("hole ");
                h.iter().for_each(|q| at(&mut o, *q));
            }
            if let Some((way, deg)) = p.span {
                let _ = write!(o, "span {way} ");
                num(&mut o, deg);
            }
            parts.push(o);
        }
        if !self.loads_state(&an, &mut parts)? {
            return Ok(None);
        }
        parts.push(self.spectrum_state()?);
        parts.sort();
        Ok(Some(crate::review::result_hash(&parts)))
    }

    /// Load cases, loads and combinations; false when the hits of a filter are not known.
    fn loads_state(&self, an: &Analytical, parts: &mut Vec<String>) -> Result<bool, Error> {
        let mut cases = self.load_cases()?;
        cases.sort_by_key(|c| c.id);
        parts.extend(cases.iter().map(|c| format!("case {} {} {}", c.id, c.category, c.self_weight)));
        let mut loads = self.loads(None)?;
        loads.sort_by_key(|l| l.id);
        for l in &loads {
            let on = match l.target.strip_prefix("filter:") {
                None => l.target.clone(),
                Some(q) => match self.known_filter_hits(q) {
                    Some(keys) => keys.join(" "),
                    None => return Ok(false),
                },
            };
            let mut o = format!("load {} {} {} {} {} {on} ", l.lcase, l.kind, l.frame, l.dir, l.value);
            // a wall that a load stands on is read by its place
            let keys = on.split(|c: char| " \",[]".contains(c)).filter(|k| k.starts_with("p:wall:"));
            for p in keys.filter_map(|k| an.panel_of(k)) {
                an.panels[p].nodes.iter().for_each(|n| at(&mut o, an.nodes[*n]));
            }
            parts.push(o);
        }
        let mut combos = self.load_combos()?;
        combos.sort_by_key(|c| c.id);
        for c in &combos {
            let mut o = format!("combo {} ", c.id);
            for (case, f) in &c.terms {
                let _ = write!(o, "{case} ");
                num(&mut o, *f);
            }
            parts.push(o);
        }
        Ok(true)
    }

    /// The design spectrum: empty as long as a value it needs is missing, as no run uses it then.
    fn spectrum_state(&self) -> Result<String, Error> {
        let value = |k: &str| -> Result<Option<String>, Error> {
            Ok(self.country_field(k)?.plain().map(|v| match v.value.as_num() {
                Some(x) => format!("{:.9e}", x + 0.0),
                None => v.value.as_word().unwrap_or_default().to_string(),
            }))
        };
        let Some(kind) = value("seismic.spectrum")? else { return Ok(String::new()) };
        let keys: &[&str] = if kind == "asce7" { &ASCE7 } else { &EC8 };
        let mut o = kind;
        for k in keys {
            let Some(v) = value(k)? else { return Ok(String::new()) };
            let _ = write!(o, " {v}");
        }
        Ok(o)
    }

    /// [`CalcRun::notes`], and for a modal run the kinds of elements of the model it leaves out.
    pub fn calc_run_notes(&self, r: &CalcRun) -> Result<Vec<RunNote>, Error> {
        let mut out = r.notes();
        if r.stats["modal"]["mass"].is_object() {
            let names: Vec<String> = self.calc_left_out()?.into_iter().map(String::from).collect();
            if !names.is_empty() {
                out.push(RunNote { key: "calc.modal.left_out", t: None, names });
            }
        }
        Ok(out)
    }

    /// Text keys of the element kinds that are in the model and not in the calculation.
    pub fn calc_left_out(&self) -> Result<Vec<&'static str>, Error> {
        let an = self.analytical()?;
        let rows = |t: &str| -> Result<bool, Error> {
            Ok(crate::rebar::has_table(&self.db, t)?
                && self.db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {t})"), [], |r| r.get(0))?)
        };
        let mut out = vec![];
        for (key, _) in LEFT_OUT_KINDS {
            let there = match key {
                "calc.left.slabs" => an.issues.iter().any(|i| i.code == "sloped"),
                "calc.left.members" => an.issues.iter().any(|i| i.code == "curved" && i.kind != "wall"),
                "elem.roof.many" => rows("roof")?,
                "elem.truss.many" => rows("truss")?,
                "elem.beam_system.many" => rows("beam_system")?,
                "elem.stair.many" => rows("stair")?,
                "elem.ramp.many" => rows("ramp")?,
                _ => rows("gridshell")?,
            };
            if there {
                out.push(key);
            }
        }
        Ok(out)
    }

    /// Whether the run was calculated for the model as it is now. A run stored without its state
    /// cannot tell.
    pub fn calc_run_input(&self, r: &CalcRun) -> Result<RunValues, Error> {
        let Some(then) = r.stats[INPUT_STATE].as_str() else {
            return Ok(RunValues::Unknown);
        };
        Ok(match self.calc_input_state()? {
            None => RunValues::Unknown,
            Some(now) if now == then => RunValues::Same,
            Some(_) => RunValues::Other,
        })
    }

    /// Text key saying that the run is outdated or cannot be judged; a changed material is named.
    pub(crate) fn calc_run_age(&self, r: &CalcRun) -> Result<Option<&'static str>, Error> {
        Ok(age(self.calc_run_values(r)?, self.calc_run_input(r)?))
    }

    /// The engineer's check of the run: a mark set on an earlier state of the model is no longer
    /// "checked", and is again once the model is back in that state.
    pub fn calc_run_review(&self, r: &CalcRun) -> Result<ReviewState, Error> {
        let old = self.calc_run_values(r)? == RunValues::Other || self.calc_run_input(r)? == RunValues::Other;
        Ok(match self.review_state(&crate::scope_run(r.id), &r.input_hash)? {
            ReviewState::Checked { by, date } if old => ReviewState::Changed { by, date },
            s => s,
        })
    }
}
