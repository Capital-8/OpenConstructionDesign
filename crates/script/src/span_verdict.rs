// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The verdict of a long-span block, built from a list of its parts: every part a block emits is
//! in an entry that passes, fails, is not shown or is not checked. A part in no entry is listed.
use std::collections::BTreeSet;

use crate::span_check::{self as sc, Design, Group, Rules, Sec};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum State {
    Passes,
    Fails,
    /// Required, and the calculation cannot confirm it: the total is not true.
    NotShown,
    /// Outside of what this block calculates; said beside the verdict.
    NotChecked,
}

impl State {
    pub fn key(self) -> &'static str {
        match self {
            State::Passes => "passes",
            State::Fails => "fails",
            State::NotShown => "not_shown",
            State::NotChecked => "not_checked",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub name: String,
    /// Roles of the emitted parts this entry answers for.
    pub roles: &'static [&'static str],
    pub state: State,
    pub why: String,
}

impl Part {
    pub fn new(name: impl Into<String>, roles: &'static [&'static str], state: State, why: impl Into<String>) -> Part {
        Part { name: name.into(), roles, state, why: why.into() }
    }

    pub fn open(name: impl Into<String>, roles: &'static [&'static str]) -> Part {
        Part::new(name, roles, State::NotChecked, "")
    }

    /// Passes when the ratio of effect to resistance is within `most`.
    pub fn ratio(name: impl Into<String>, roles: &'static [&'static str], ratio: f64, most: f64, why: impl Into<String>) -> Part {
        Part::new(name, roles, if ratio <= most + 1e-9 { State::Passes } else { State::Fails }, why)
    }
}

/// Strength and deflection of one analysed frame.
pub(crate) fn frame(name: &str, roles: &'static [&'static str], d: &Design, r: &Rules) -> Part {
    if let Some(e) = &d.failed {
        return Part::new(name, roles, State::NotShown, format!("check skipped ({e})"));
    }
    let um = r.get("util_max");
    let why = format!("ratio {:.2} of {um}, deflection {:.0} of {:.0} mm", d.util_max, d.defl * 1e3, d.limit * 1e3);
    if d.ok {
        return Part::new(name, roles, State::Passes, why);
    }
    if !d.unchecked.is_empty() && d.util_max <= um + 1e-9 && d.defl <= d.limit {
        return Part::new(name, roles, State::NotShown, format!("the given section of {} could not be read", d.unchecked.join(", ")));
    }
    Part::new(name, roles, State::Fails, why)
}

/// The plates and bolts of the rod joints against the largest force of their group.
pub(crate) fn joints(groups: &[Group], d: &Design, r: &Rules) -> Option<Part> {
    let fy = r.get("fy") * 1e6;
    let used = groups.iter().enumerate().filter(|(g, x)| x.tension && d.per_group.get(*g).is_some_and(|n| *n > 0));
    let worst = used.map(|(g, x)| {
        let j = sc::joint(d.force[g], r);
        (d.force[g] / (fy * j.t * j.net()), x.name)
    });
    let (ratio, name) = worst.max_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(Part::ratio(format!("joints of the {name}s"), &["plate", "bolt"], ratio, 1.0, format!("net section of the plate, ratio {ratio:.2}")))
}

/// A pier for its own reaction: section text and ratio. `given` is the section of the script;
/// None for the ratio when its properties are not known.
pub(crate) fn pier(given: Option<&Option<Sec>>, n: f64, h: f64, len: f64, r: &Rules) -> (String, Option<f64>) {
    match given {
        Some(sec) => ("given by the script".into(), sec.as_ref().map(|s| sc::column_ratio(s, n, h, len, r))),
        None => {
            let (i, ratio) = sc::size_column(sc::Ladder::Chs, n, h, len, r);
            (sc::ladder(sc::Ladder::Chs)[i].text.clone(), Some(ratio))
        }
    }
}

/// Largest pressure under a square footing of side `b` (m) from `n` (N) and `m` (N m), Pa; the
/// soil takes no tension.
fn pressure(n: f64, m: f64, b: f64) -> f64 {
    let e = m / n.max(1e-9);
    if e <= b / 6.0 {
        n / (b * b) * (1.0 + 6.0 * e / b)
    } else if e < b / 2.0 {
        2.0 * n / (3.0 * b * (b / 2.0 - e))
    } else {
        f64::INFINITY
    }
}

/// The same for the factored reaction `n` and for the least one `low`, each with the factored
/// moment `m`. A pier that is lifted is told apart: only `n` counts then.
pub(crate) fn soil_pressure(n: f64, low: f64, m: f64, b: f64) -> f64 {
    let (n, m) = (n.abs() / 1.4, m / 1.4);
    // the block of 0.8 m presses too and holds against tipping; the soil limit is without it
    let own = 24e3 * 0.8;
    let q = |n: f64| pressure(n + own * b * b, m, b) - own;
    if low > 1e3 { q(n).max(q(low.min(n))) } else { q(n) }
}

/// A support pulled up by more than 1 kN (`low` < 0, N): held by the weight `hold` (N), if any.
pub(crate) fn lifted(at: &str, low: f64, hold: f64) -> Vec<Part> {
    if low >= -1e3 {
        return vec![];
    }
    let pull = -low / 1e3;
    if hold <= 0.0 {
        let why = format!("lifted by {pull:.0} kN and not anchored: move or add supports");
        return vec![Part::new(format!("support {at}"), &["bearing"], State::Fails, why)];
    }
    let why = format!("pulled up by {pull:.0} kN, the weight of the abutment holds {:.0} kN", hold / 1e3);
    vec![
        Part::ratio(format!("hold-down {at}"), &[], -low / hold, 1.0, why),
        Part::open(format!("anchors of the bearing {at} against {pull:.0} kN upwards"), &[]),
    ]
}

/// Joints of a ramp (`zs`: deck heights, falling) that stand on something: both ends and a pier
/// at every joint, none where the deck is under `low`. Next to a long last run the spans shrink
/// step by step, so that no pier is lifted.
pub(crate) fn held_joints(zs: &[f64], low: f64) -> Vec<usize> {
    let nb = zs.len() - 1;
    let next = |run: usize| if run <= 2 { 1 } else { (2 * run + 2) / 3 };
    let mut out = vec![nb];
    if let Some(mut at) = (1..nb).rev().find(|t| zs[*t] >= low - 1e-9) {
        let mut run = nb - at;
        if at >= next(run) {
            out.push(at);
            loop {
                let n = next(run);
                if at < n + next(n) {
                    break;
                }
                (at, run) = (at - n, n);
                out.push(at);
            }
        }
    }
    out.push(0);
    out.reverse();
    out
}

/// Side of a square footing on soil of `soil` Pa: 1.6 to 9 m.
pub(crate) fn footing(n: f64, low: f64, m: f64, soil: f64) -> f64 {
    let mut b = (n.abs() / 1.4 / soil).sqrt().clamp(1.6, 9.0);
    while b < 9.0 && soil_pressure(n, low, m, b) > soil * (1.0 + 1e-9) {
        b = (b + 0.05).min(9.0);
    }
    b
}

/// The sag of the crane beams against the limit the script gave as span / `n`.
pub(crate) fn crane(sag: Option<(f64, f64)>, n: f64) -> Part {
    let Some((s, l)) = sag else { return Part::open("deflection of the crane beams", &[]) };
    let is = format!("{:.1} mm under the imposed load without its own weight, span / {:.0}", s * 1e3, l / s.max(1e-9));
    if n <= 0.0 {
        return Part::open(format!("deflection of the crane beams ({is}; no limit given, set crane_defl)"), &[]);
    }
    Part::ratio("deflection of the crane beams", &[], s * n / l, 1.0, format!("{is}, permitted span / {n:.0}"))
}

pub(crate) struct Verdict {
    pub text: String,
    /// Everything required is shown to hold.
    pub ok: bool,
    /// The same without the vibration of a footbridge.
    pub strength_ok: bool,
    /// Emitted roles in no entry.
    pub unlisted: Vec<String>,
    pub not_checked: Vec<String>,
}

/// `vibration`: first frequency and the least one asked, Hz, when it is under it.
pub(crate) fn verdict(parts: &[Part], roles: &BTreeSet<String>, vibration: Option<(f64, f64)>) -> Verdict {
    let of = |s: State| -> Vec<&Part> { parts.iter().filter(|p| p.state == s).collect() };
    let unlisted: Vec<String> = roles.iter().filter(|r| !parts.iter().any(|p| p.roles.contains(&r.as_str()))).cloned().collect();
    let (fails, open) = (of(State::Fails), of(State::NotShown));
    let named = |v: &[&Part]| v.iter().map(|p| format!("{} ({})", p.name, p.why)).collect::<Vec<_>>().join("; ");
    let strength_ok = fails.is_empty() && open.is_empty();
    let text = match vibration {
        _ if !fails.is_empty() => format!("does not pass: {}", named(&fails)),
        _ if !open.is_empty() => format!("NOT shown to pass: {}", named(&open)),
        Some((f1, least)) => format!("strength passes, vibration NOT shown: {f1:.1} Hz, below {least:.1} Hz"),
        None => "passes".into(),
    };
    let mut not_checked: Vec<String> = of(State::NotChecked).iter().map(|p| p.name.clone()).collect();
    not_checked.extend(unlisted.iter().map(|r| r.replace('_', " ")));
    Verdict { text, ok: strength_ok && vibration.is_none(), strength_ok, unlisted, not_checked }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles(r: &[&str]) -> BTreeSet<String> {
        r.iter().map(|x| x.to_string()).collect()
    }

    /// 280 kN and 28 kN m factored are 200 kN and 20 kN m: e = 0.1 m, on 2 m x 2 m
    /// 50 kPa x (1 + 0.3) = 65 kPa. The block weighs 76.8 kN: with 160 kN m
    /// e = 160 / 276.8 = 0.578 m > b / 6: 2 x 276.8 / (3 x 2 x 0.422) - 19.2 = 199.5 kPa.
    #[test]
    fn the_moment_at_the_foot_raises_the_soil_pressure() {
        assert!((soil_pressure(280e3, 280e3, 28e3, 2.0) - 65e3).abs() < 1.0);
        assert!((soil_pressure(280e3, 280e3, 224e3, 2.0) - 199_459.4).abs() < 1.0);
        // the least reaction, 50 kN with 20 kN m: 12.5 + 15 = 27.5 kPa stays below
        assert!((soil_pressure(280e3, 50e3, 28e3, 2.0) - 65e3).abs() < 1.0);
        assert!(soil_pressure(280e3, 15e3, 168e3, 2.0).is_infinite(), "91.8 kN with 120 kN m: e = 1.3 m tips over");
        // no moment: sqrt(1120 / 1.4 / 200) = 2 m
        assert!((footing(1120e3, 800e3, 0.0, 200e3) - 2.0).abs() < 1e-9);
        assert!(footing(1120e3, 800e3, 224e3, 200e3) > 2.2);
    }

    /// Two spans 1 : 2 leave the short end 0.5 - (1 + 8) / (8 x 3) = 0.125 of a span load; 1 : 4
    /// would lift it (0.5 - 65 / 40 < 0).
    #[test]
    fn ramp_piers_go_down_far_enough_and_the_spans_shrink_step_by_step() {
        let zs = |n: usize, h: f64| (0..=n).map(|t| h * (1.0 - t as f64 / n as f64)).collect::<Vec<_>>();
        assert_eq!(held_joints(&zs(12, 6.0), 1.0), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12]);
        assert_eq!(held_joints(&zs(2, 1.9), 1.0), [0, 2], "too low for a pier");
        assert_eq!(held_joints(&zs(20, 2.0), 1.0), [0, 10, 20]);
        // the lowest pier stands 7 joints from the end: 7, 5, 4, 3, 2, then 1
        let long = held_joints(&zs(40, 40.0 / 7.0), 1.0);
        assert_eq!(long[18..], [18, 19, 21, 24, 28, 33, 40]);
        assert_eq!(held_joints(&zs(4, 6.0), 9.0), [0, 4]);
    }

    #[test]
    fn a_pull_is_held_by_the_abutment_or_fails() {
        assert!(lifted("a", 50e3, 0.0).is_empty());
        assert_eq!(lifted("a", -50e3, 0.0)[0].state, State::Fails);
        let held = lifted("a", -50e3, 100e3);
        assert_eq!((held[0].state, held[1].state), (State::Passes, State::NotChecked));
        assert!(held[0].roles.is_empty(), "the abutment itself stays in the list of what is not checked");
        assert_eq!(lifted("a", -150e3, 100e3)[0].state, State::Fails);
    }

    /// 10 mm on 6 m is span / 600.
    #[test]
    fn the_crane_beam_is_held_to_the_limit_given_and_to_no_other() {
        let sag = Some((0.010, 6.0));
        let none = crane(sag, 0.0);
        assert!(none.state == State::NotChecked && none.name.contains("10.0 mm") && none.name.contains("span / 600"), "{none:?}");
        assert_eq!((crane(sag, 500.0).state, crane(sag, 700.0).state), (State::Passes, State::Fails));
    }

    #[test]
    fn one_failing_part_fails_the_whole_and_is_named() {
        let p = [
            Part::ratio("frame", &["girder"], 0.5, 0.95, "ratio 0.50"),
            Part::ratio("pier at 20 m", &["pier"], 1.4, 0.95, "ratio 1.40"),
        ];
        let v = verdict(&p, &roles(&["girder", "pier"]), None);
        assert!(!v.ok && !v.strength_ok);
        assert_eq!(v.text, "does not pass: pier at 20 m (ratio 1.40)");
    }

    #[test]
    fn a_vibration_not_shown_is_neither_a_pass_nor_a_failure() {
        let p = [Part::ratio("frame", &["girder"], 0.5, 0.95, "ratio 0.50")];
        let v = verdict(&p, &roles(&["girder"]), Some((1.24, 3.0)));
        assert!(!v.ok && v.strength_ok);
        assert_eq!(v.text, "strength passes, vibration NOT shown: 1.2 Hz, below 3.0 Hz");
    }

    #[test]
    fn a_part_without_an_entry_is_said_to_be_not_checked() {
        let p = [Part::ratio("frame", &["girder"], 0.5, 0.95, ""), Part::open("deck slab", &["deck"])];
        let v = verdict(&p, &roles(&["deck", "gate_leaf", "girder"]), None);
        assert!(v.ok);
        assert_eq!(v.unlisted, ["gate_leaf"]);
        assert_eq!(v.not_checked, ["deck slab", "gate leaf"]);
    }
}
