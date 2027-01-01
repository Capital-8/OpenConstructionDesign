// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Test mode ("flex"): trial parameter values -> evaluation, sketch, body; a failure
//! names its cause (formula, constraint conflict, dimension or angle changed sign, geometry).
//! Trial values override type and instance values (like nested-component bindings).

use super::build::Cut;
use super::ext::Cons;
use super::rig::RigReport;
use super::{Built, Family, FamilyError, Kind, Lod, Resolved, Value};
use crate::sketch_solve::Verdict;

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// Formula, value or constraint conflict.
    Resolve(FamilyError),
    /// A parametric dimension or angle changed sign relative to the type value (or collapsed
    /// to zero): planes/lines swapped places. A zero type value (a legitimate zero
    /// offset) is not checked.
    Flipped {
        dim: String,
        value: f64,
    },
    Geometry(FamilyError),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Failure::Resolve(e) | Failure::Geometry(e) => write!(f, "{e}"),
            Failure::Flipped { dim, value } => {
                write!(
                    f,
                    "{dim}: {value} changes sign against the type value, planes flip"
                )
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Outcome {
    pub values: Vec<(String, Value)>,
    pub failure: Option<Failure>,
    pub verdict: Option<Verdict>,
    /// Planes not defined by the sketch (a warning, not a failure).
    pub free: Vec<String>,
    pub resolved: Option<Resolved>,
    pub built: Option<Built>,
}

impl Outcome {
    pub fn ok(&self) -> bool {
        self.failure.is_none()
    }
    pub fn volume(&self) -> Option<f64> {
        self.built.as_ref().map(|b| b.volume)
    }
}

fn merged(base: &[(String, Value)], over: &[(String, Value)]) -> Vec<(String, Value)> {
    let mut v: Vec<(String, Value)> = base
        .iter()
        .filter(|(k, _)| !over.iter().any(|o| o.0 == *k))
        .cloned()
        .collect();
    v.extend(over.iter().cloned());
    v
}

/// Parametric dimensions and angles: (index in `Ext::cons`, label, value; angle in (−π, π]).
fn driven(f: &Family, r: &Resolved) -> Vec<(usize, String, f64)> {
    f.ext
        .cons
        .iter()
        .enumerate()
        .filter_map(|(k, c)| {
            let v = r.num(c.param()?)?;
            Some(match c {
                Cons::Angle { .. } => (k, c.label(), ddc_solver::wrap_angle(v)),
                _ => (k, c.label(), v),
            })
        })
        .collect()
}

/// The sign changed relative to the type value, or the value collapsed to zero.
fn flipped(base: f64, v: f64) -> bool {
    base != 0.0 && (v == 0.0 || v.signum() != base.signum())
}

/// A single trial: type values `base` overridden by `trial`.
pub fn try_values(f: &Family, base: &[(String, Value)], trial: &[(String, Value)]) -> Outcome {
    let reference = f.resolve(base, &[]).ok().map(|r| driven(f, &r));
    try_against(f, base, trial, reference.as_deref(), Cut::Measure)
}

/// `try_values` for checks that ask only whether it builds (`Family::build_check`).
pub(super) fn try_check(f: &Family, base: &[(String, Value)], trial: &[(String, Value)]) -> Outcome {
    let reference = f.resolve(base, &[]).ok().map(|r| driven(f, &r));
    try_against(f, base, trial, reference.as_deref(), Cut::Check)
}

fn try_against(
    f: &Family,
    base: &[(String, Value)],
    trial: &[(String, Value)],
    reference: Option<&[(usize, String, f64)]>,
    cut: Cut,
) -> Outcome {
    let values = merged(base, trial);
    let mut out = Outcome {
        values: trial.to_vec(),
        failure: None,
        verdict: None,
        free: vec![],
        resolved: None,
        built: None,
    };
    let r = match f.resolve(&values, &[]) {
        Ok(r) => r,
        Err(e) => {
            out.failure = Some(Failure::Resolve(e));
            return out;
        }
    };
    if !f.ext.is_empty_rig() {
        if let Ok(RigReport { verdict, free, .. }) = f.rig_report(&r) {
            out.verdict = Some(verdict);
            out.free = free;
        }
    }
    // without type values (the type itself does not build) — positive direction by default
    for (k, dim, v) in driven(f, &r) {
        let b = reference
            .and_then(|rf| rf.iter().find(|x| x.0 == k))
            .map_or(1.0, |x| x.2);
        if flipped(b, v) {
            out.failure = Some(Failure::Flipped { dim, value: v });
            out.resolved = Some(r);
            return out;
        }
    }
    match f.build_in(&r, Lod::Medium, None, cut) {
        Ok(b) => out.built = Some(b),
        Err(e) => out.failure = Some(Failure::Geometry(e)),
    }
    out.resolved = Some(r);
    out
}

/// A series of trials.
pub fn flex(f: &Family, base: &[(String, Value)], trials: &[Vec<(String, Value)>]) -> Vec<Outcome> {
    let reference = f.resolve(base, &[]).ok().map(|r| driven(f, &r));
    trials
        .iter()
        .enumerate()
        .map(|(k, t)| {
            crate::cancel::stage("tests", k, trials.len());
            try_against(f, base, t, reference.as_deref(), Cut::Measure)
        })
        .collect()
}

/// Sweep of a numeric parameter from `from` to `to` in `steps` steps (endpoints included).
pub fn sweep(
    f: &Family,
    base: &[(String, Value)],
    param: &str,
    from: f64,
    to: f64,
    steps: usize,
) -> Vec<(f64, Outcome)> {
    let n = steps.clamp(1, 1000);
    let reference = f.resolve(base, &[]).ok().map(|r| driven(f, &r));
    (0..=n)
        .map(|k| {
            let v = from + (to - from) * k as f64 / n as f64;
            let t = [(param.to_string(), Value::Num(v))];
            (v, try_against(f, base, &t, reference.as_deref(), Cut::Measure))
        })
        .collect()
}

/// The first value in the series at which the family fails.
pub fn first_failure(s: &[(f64, Outcome)]) -> Option<(f64, &Failure)> {
    s.iter()
        .find_map(|(v, o)| o.failure.as_ref().map(|f| (*v, f)))
}

/// Why the family does not stand with `trial`: it fails, or a body turns inside out against the
/// values `base`.
pub fn breaks(f: &Family, base: &[(String, Value)], trial: &[(String, Value)]) -> Option<Failure> {
    let o = try_check(f, base, trial);
    o.failure.or_else(|| {
        let was = f.resolve(base, &[]).ok()?;
        let (solid, from, to) = f.turned_inside_out(&was, o.resolved.as_ref()?)?;
        let msg = format!("turned inside out: {} becomes {}", super::doc::mm(from / 1000.0), super::doc::mm(to / 1000.0));
        Some(Failure::Geometry(FamilyError::Geometry { solid, msg }))
    })
}

/// The value of `param` nearest to `bad` with which the family still builds, looked for from
/// `good` by halves: whole millimetres, degrees and numbers. `None`: `good` fails too, or the
/// search was cancelled.
pub fn nearest_working(f: &Family, base: &[(String, Value)], param: &str, good: f64, bad: f64) -> Option<f64> {
    let step = match f.param(param)?.kind {
        Kind::Length => 1e-3,
        Kind::Angle => std::f64::consts::PI / 180.0,
        Kind::Int | Kind::Bool => 1.0,
        _ => (bad - good).abs() / 256.0,
    };
    let builds = |x: f64| breaks(f, base, &[(param.to_string(), Value::Num(x))]).is_none();
    if !good.is_finite() || !bad.is_finite() || step <= 0.0 || !builds(good) {
        return None;
    }
    let (mut lo, mut hi) = ((good / step).round() as i64, (bad / step).round() as i64);
    let from = lo;
    while (hi - lo).abs() > 1 {
        if crate::cancel::requested() {
            return None;
        }
        let mid = lo + (hi - lo) / 2;
        if builds(mid as f64 * step) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (!crate::cancel::requested()).then_some(if lo == from { good } else { lo as f64 * step })
}

/// The one value whose change broke the family, and the nearest to it that works.
#[derive(Clone, Debug, PartialEq)]
pub struct Broke {
    pub param: String,
    pub kind: Kind,
    pub bad: f64,
    pub works: f64,
}

/// Compares the family before and after an edit, both with type `ty` (else the first). `None`
/// when more than one value changed, or the values are not what broke it.
pub fn what_broke(was: &Family, now: &Family, ty: Option<&str>) -> Option<Broke> {
    let shown = |f: &Family| -> Vec<(String, Value)> {
        let first = || f.types.first().map(|t| t.values.clone());
        ty.and_then(|t| f.type_values(t)).map(<[_]>::to_vec).or_else(first).unwrap_or_default()
    };
    let num = |f: &Family, vals: &[(String, Value)], name: &str| -> Option<f64> {
        let p = f.param(name).filter(|p| p.formula.is_none())?;
        match vals.iter().find(|v| v.0 == name).map_or(&p.default, |v| &v.1) {
            Value::Num(x) => Some(*x),
            Value::Text(_) => None,
        }
    };
    let (a, b) = (shown(was), shown(now));
    let mut changed = now.params.iter().filter_map(|p| {
        let (x, y) = (num(was, &a, &p.name)?, num(now, &b, &p.name)?);
        (x != y).then_some((p, x, y))
    });
    let (p, good, bad) = changed.next()?;
    if changed.next().is_some() || breaks(was, &a, &[(p.name.clone(), Value::Num(bad))]).is_none() {
        return None;
    }
    let works = nearest_working(was, &a, &p.name, good, bad)?;
    Some(Broke { param: p.name.clone(), kind: p.kind, bad, works })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "family Table\nparam Width length type 1m\nparam Leg length type 50mm\n\
        ref L x = Leg\nref R x = Width - Leg\nextrude Rail rect(L, 0, R, 50mm) z(0, 50mm)\ntype A Width=1m\n";

    #[test]
    fn the_change_that_breaks_a_family_names_the_nearest_value_that_works() {
        let was = Family::parse(TABLE).unwrap();
        let edit = |from: &str, to: &str| Family::parse(&TABLE.replace(from, to)).unwrap();
        let b = what_broke(&was, &edit("A Width=1m", "A Width=80mm"), Some("A")).unwrap();
        assert_eq!((b.param.as_str(), b.bad), ("Width", 0.08));
        assert!((0.1..=0.102).contains(&b.works), "{}", b.works);
        // a default under the type's own value
        let b = what_broke(&was, &edit("Leg length type 50mm", "Leg length type 700mm"), None).unwrap();
        assert!(b.param == "Leg" && (0.498..=0.5).contains(&b.works), "{b:?}");
        assert_eq!(what_broke(&was, &edit("A Width=1m", "A Width=2m"), None), None, "a value that works");
        let two = edit("A Width=1m", "A Width=80mm, Leg=60mm");
        assert_eq!(what_broke(&was, &two, None), None, "two values changed");
    }

    #[test]
    fn a_limit_is_the_last_value_that_works() {
        let f = Family::parse(&format!("{TABLE}limit Width 300mm 2m\n")).unwrap();
        let base = f.type_values("A").unwrap();
        assert!((nearest_working(&f, base, "Width", 1.0, 5.0).unwrap() - 2.0).abs() < 1e-9);
        assert!((nearest_working(&f, base, "Width", 1.0, 0.1).unwrap() - 0.3).abs() < 1e-9);
        assert_eq!(nearest_working(&f, base, "Width", 9.0, 5.0), None, "nothing to start from");
    }
}
