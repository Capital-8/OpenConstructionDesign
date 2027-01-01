// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The family at its limits: every type as it is, with each free parameter at its smallest and
//! its largest value and with all of them there at once.

use super::flex::{breaks, nearest_working, Failure};
use super::{Family, Kind, Param, Value};

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// The type with its own values.
    AsIs,
    One { param: String, at: Value },
    /// Every length, angle and number at its smallest (`true`) or largest value.
    All { least: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trial {
    /// `None`: the family has no types, its defaults are tried.
    pub ty: Option<String>,
    pub what: What,
    /// Over the values of the type.
    pub values: Vec<(String, Value)>,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub trial: Trial,
    pub failure: Option<Failure>,
    /// For one number: the value nearest to the tried one that works.
    pub works: Option<f64>,
}

/// Types tried at every limit, and trials in all; further types are tried as they are.
const TYPES: usize = 12;
const TRIALS: usize = 400;

/// Smallest and largest value of a number: the declared limits, else the range the types use,
/// else from half to twice the default. `None`: nothing to go by.
fn bounds(f: &Family, p: &Param) -> Option<(f64, f64)> {
    let l = f.limits.iter().find(|l| l.param == p.name);
    let own = |v: &Value| match v {
        Value::Num(x) => Some(*x),
        Value::Text(_) => None,
    };
    let used = f.types.iter().filter_map(|t| t.values.iter().find(|v| v.0 == p.name).and_then(|v| own(&v.1)));
    let used: Vec<f64> = used.chain(own(&p.default)).collect();
    let (lo, hi) = used.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(*x), b.max(*x)));
    if !lo.is_finite() {
        return None;
    }
    // an angle of 90 degrees says nothing about 45 and 180
    let guess = lo == hi && p.kind != Kind::Angle;
    let (lo, hi) = if guess { (lo.min(hi * 0.5).min(hi * 2.0), hi.max(lo * 2.0).max(lo * 0.5)) } else { (lo, hi) };
    let (lo, hi) = if p.kind == Kind::Int { (lo.ceil(), hi.floor()) } else { (lo, hi) };
    let (min, max) = (l.and_then(|l| l.min), l.and_then(|l| l.max));
    let (lo, hi) = (min.unwrap_or(lo), max.unwrap_or(hi));
    (lo < hi).then_some((lo, hi))
}

/// What is tried, and how many types are tried only as they are.
pub fn plan(f: &Family) -> (Vec<Trial>, usize) {
    let free: Vec<&Param> = f.params.iter().filter(|p| p.formula.is_none() && !f.ext.has_text_formula(&p.name)).collect();
    let nums: Vec<(&Param, f64, f64)> = free
        .iter()
        .filter(|p| !p.kind.is_text() && p.kind != Kind::Bool)
        .filter_map(|p| bounds(f, p).map(|(a, b)| (*p, a, b)))
        .collect();
    let types: Vec<Option<&str>> = match f.types.is_empty() {
        true => vec![None],
        false => f.types.iter().map(|t| Some(t.name.as_str())).collect(),
    };
    let mut out: Vec<Trial> = vec![];
    let mut left = 0;
    for (k, ty) in types.iter().enumerate() {
        let mut add = |what: What, values: Vec<(String, Value)>| out.push(Trial { ty: ty.map(str::to_string), what, values });
        add(What::AsIs, vec![]);
        let vals = ty.and_then(|t| f.type_values(t)).unwrap_or_default();
        let now = |p: &Param| vals.iter().find(|v| v.0 == p.name).map_or(&p.default, |v| &v.1).clone();
        let mut tried: Vec<(String, Value)> = vec![];
        for (p, lo, hi) in &nums {
            tried.extend([*lo, *hi].map(|x| (p.name.clone(), Value::Num(x))).into_iter().filter(|v| v.1 != now(p)));
        }
        for p in &free {
            match (p.kind, now(p)) {
                (Kind::Bool, Value::Num(x)) => tried.push((p.name.clone(), Value::Num(if x > 0.5 { 0.0 } else { 1.0 }))),
                (Kind::FamilyType, was) => {
                    let other = super::facts::alternatives(f, p).into_iter().map(Value::Text).filter(|v| *v != was);
                    tried.extend(other.map(|v| (p.name.clone(), v)));
                }
                _ => {}
            }
        }
        if k >= TYPES || out.len() + tried.len() + 2 > TRIALS {
            left += usize::from(!tried.is_empty());
            continue;
        }
        let mut add = |what: What, values: Vec<(String, Value)>| out.push(Trial { ty: ty.map(str::to_string), what, values });
        for v in tried {
            add(What::One { param: v.0.clone(), at: v.1.clone() }, vec![v]);
        }
        if nums.len() > 1 {
            for least in [true, false] {
                let all = nums.iter().map(|(p, lo, hi)| (p.name.clone(), Value::Num(if least { *lo } else { *hi })));
                add(What::All { least }, all.collect());
            }
        }
    }
    (out, left)
}

/// Tries them in order; `on` hears how many are done. Ends early when cancelled: the rows that
/// were tried to their end are given.
pub fn run(f: &Family, trials: &[Trial], on: impl Fn(usize)) -> Vec<Row> {
    let mut out: Vec<Row> = vec![];
    for (k, t) in trials.iter().enumerate() {
        let base = t.ty.as_deref().and_then(|n| f.type_values(n)).unwrap_or_default();
        let failure = breaks(f, base, &t.values);
        let works = match (&t.what, &failure) {
            (What::One { param, at: Value::Num(bad) }, Some(_)) => {
                let default = f.param(param).map(|p| &p.default);
                match base.iter().find(|v| v.0 == *param).map(|v| &v.1).or(default) {
                    Some(Value::Num(good)) => nearest_working(f, base, param, *good, *bad),
                    _ => None,
                }
            }
            _ => None,
        };
        if crate::cancel::requested() {
            break;
        }
        out.push(Row { trial: t.clone(), failure, works });
        on(k + 1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "family Table\nparam Width length type 1m\nparam Leg length type 50mm\nparam Shelf bool type 1\n\
        ref L x = Leg\nref R x = Width - Leg\nextrude Top rect(0, 0, Width, 1m) z(0.7m, 0.75m)\n\
        extrude Rail rect(L, 0, R, 50mm) z(0.6m, 0.7m)\nlimit Width 60mm 2m\ntype A Width=1m\ntype B Width=600mm, Leg=80mm\n";

    #[test]
    fn a_family_is_tried_at_its_smallest_and_largest_values() {
        let f = Family::parse(TABLE).unwrap();
        let (plan, left) = plan(&f);
        assert_eq!(left, 0);
        let a: Vec<&Trial> = plan.iter().filter(|t| t.ty.as_deref() == Some("A")).collect();
        let at = |p: &str| -> Vec<Value> { a.iter().flat_map(|t| &t.values).filter(|v| v.0 == p).map(|v| v.1.clone()).collect() };
        // alone at both ends, then with the others
        assert_eq!(at("Width"), [0.06, 2.0, 0.06, 2.0].map(Value::Num));
        assert_eq!(at("Leg"), [0.08, 0.05, 0.08].map(Value::Num), "the type's own value is not tried twice");
        assert_eq!(at("Shelf"), [Value::Num(0.0)]);
        assert_eq!(a[0].what, What::AsIs);

        let done = std::cell::Cell::new(0);
        let rows = run(&f, &plan, |n| done.set(n));
        assert_eq!((rows.len(), done.get()), (plan.len(), plan.len()));
        let narrow = rows.iter().find(|r| r.trial.ty.as_deref() == Some("A") && r.trial.values == [("Width".to_string(), Value::Num(0.06))]).unwrap();
        assert!(narrow.failure.is_some(), "the rail has no length between its legs");
        let works = narrow.works.unwrap();
        assert!((0.1..=0.102).contains(&works), "{works}");
        assert!(rows.iter().filter(|r| r.trial.what == What::AsIs).all(|r| r.failure.is_none()));
    }

    #[test]
    fn a_number_without_limits_or_types_is_tried_at_half_and_double() {
        let f = Family::parse("family B\nparam W length type 1m\nparam N int type 3\nextrude B rect(0, 0, W, 1m) z(0, 1m)\n").unwrap();
        let (w, n) = (f.param("W").unwrap(), f.param("N").unwrap());
        assert_eq!((bounds(&f, w), bounds(&f, n)), (Some((0.5, 2.0)), Some((2.0, 6.0))));
    }
}
