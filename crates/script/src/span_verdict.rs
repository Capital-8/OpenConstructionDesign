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
