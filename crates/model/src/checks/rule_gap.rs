// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The gap rules people set between two elements ([`crate::gap_rule`]).

use super::util::{Sink, Within};
use super::{CheckRule, CheckScope, Finding, Fix, Measure, Severity};
use crate::{Error, GapKind, GapRule, Model};

pub(super) struct GapRules;

impl CheckRule for GapRules {
    fn id(&self) -> &'static str {
        "gap_rule"
    }
    fn run(&self, m: &Model, scope: &CheckScope, out: &mut Vec<Finding>) -> Result<(), Error> {
        let w = Within::new(scope);
        let asked = |r: &GapRule| [&r.a, &r.b].iter().any(|k| w.has(&k.0, k.1) && w.in_level(m, &k.0, k.1));
        let rules: Vec<GapRule> = m.gap_rules()?.into_iter().filter(asked).collect();
        let mut s = Sink::new(out, self.id());
        for (r, gap) in rules.iter().zip(m.gaps_now(&rules)) {
            let both = vec![r.a.clone(), r.b.clone()];
            // a rule nobody could judge is not a kept rule
            let Some(c) = gap else {
                s.add(Severity::Info, both, None, "ai.check.gap_unmeasured", vec![], Fix::None, Measure::flag());
                continue;
            };
            if r.kind.holds(c.dist, r.value) {
                continue;
            }
            let at = (c.a + c.b) * 0.5;
            s.add(
                Severity::Warning,
                both,
                Some([at.x, at.y, at.z]),
                match r.kind {
                    GapKind::Min => "ai.check.gap_min",
                    GapKind::Max => "ai.check.gap_max",
                    GapKind::Exact => "ai.check.gap_exact",
                },
                vec![("gap", format!("{:.3}", c.dist)), ("value", format!("{:.3}", r.value))],
                Fix::None,
                Measure::new(c.dist, r.value, "m"),
            );
        }
        s.done();
        Ok(())
    }
}
