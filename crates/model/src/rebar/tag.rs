// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What one tag says about a whole reinforcement set, and the point its leader goes to.

use super::*;

pub(crate) struct SetTag {
    pub level: i64,
    /// The middle of the middle bar of the set, in plan.
    pub at: V2,
    pub along: V2,
    pub mark: String,
    pub count: usize,
    pub d: f64,
    /// Bar spacing, m.
    pub spacing: Option<f64>,
    /// Written instead of one number where the set has two: "100/200" mm.
    pub spacings: Option<String>,
}

/// None for a set that is gone or gives no bar.
pub(crate) fn set_tag(db: &Connection, id: i64) -> Result<Option<SetTag>, Error> {
    if !has_table(db, "rebar_set")? {
        return Ok(None);
    }
    let mut sets = all_sets(db)?;
    let Some(spec) = sets.iter().find(|s| s.0 == id).map(|s| s.1.clone()) else {
        return Ok(None);
    };
    sets.retain(|(_, s)| s.host_kind == spec.host_kind && s.host == spec.host);
    let (built, _) = assemble(db, &sets, None)?;
    let own: Vec<&RebarBar> = built.bars.iter().filter(|b| b.set == id).collect();
    let Some(mid) = own.get(own.len() / 2) else {
        return Ok(None);
    };
    let pts = mid.bar.points(mid.d);
    let sum = pts.iter().fold(v2(0.0, 0.0), |a, p| a + v2(p.x, p.y));
    let at = sum * (1.0 / pts.len().max(1) as f64);
    let u = v2(mid.bar.u.x, mid.bar.u.y);
    // a bar standing upright has no direction in plan
    let along = if u.len() > 1e-6 {
        u * (1.0 / u.len())
    } else {
        v2(1.0, 0.0)
    };
    let two = |a: f64, b: f64| format!("{}/{}", mm(a), mm(b));
    let (spacing, spacings) = match spec.layout {
        RebarLayout::Stirrup { rule, .. } => match rule {
            PathLayout::MaxSpacing(s) | PathLayout::Spacing(s) => (Some(s), None),
            PathLayout::Zones { end_s, mid_s, .. } => (Some(mid_s), Some(two(end_s, mid_s))),
            PathLayout::Fixed(_) => (None, None),
        },
        RebarLayout::Area {
            spacing,
            minor_spacing,
            ..
        } => (
            Some(spacing),
            ((spacing - minor_spacing).abs() > 1e-9).then(|| two(spacing, minor_spacing)),
        ),
        RebarLayout::Long { .. } | RebarLayout::Free { .. } => (None, None),
    };
    Ok(Some(SetTag {
        level: mid.level,
        at,
        along,
        mark: mid.mark.clone(),
        count: own.len(),
        d: mid.d,
        spacing,
        spacings,
    }))
}

/// The sets that give bars on `level`.
pub(crate) fn sets_on(db: &Connection, level: i64) -> Result<Vec<i64>, Error> {
    let mut out: Vec<i64> = build(db)?
        .sigs
        .iter()
        .filter(|(_, (l, _))| *l == level)
        .map(|(set, _)| *set)
        .collect();
    out.sort_unstable();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BeamJoin, BeamSpec, Just, TagFmt, TagHost};

    #[test]
    fn one_tag_says_number_diameter_mark_and_spacing_of_its_set() {
        let mut m = Model::open(":memory:").unwrap();
        let level = m.add_level("L0", 0.0).unwrap();
        let section = Shape::Rect { b: 0.3, h: 0.5 };
        let t = m.add_member_type("RC 300x500", &section, "Concrete").unwrap();
        let beam = m
            .add_beam(&BeamSpec {
                top_level: None,
                level,
                member_type: t,
                a: (0.0, 0.0, 3.0),
                b: (6.0, 0.0, 3.0),
                bulge: 0.0,
                yjust: Just::Center,
                zjust: Just::Center,
                rotation: 0.0,
                start_ext: 0.0,
                end_ext: 0.0,
                join_start: BeamJoin::Auto,
                join_end: BeamJoin::Auto,
            })
            .unwrap();
        let rtype = m.rebar_types().unwrap().into_iter().find(|t| mm(t.d) == 8).unwrap().id;
        let set = m
            .add_rebar_sets(&[RebarSetSpec {
                host_kind: "beam".into(),
                host: beam,
                rtype,
                layout: RebarLayout::Stirrup {
                    rule: PathLayout::MaxSpacing(0.2),
                    hook: Hook::H135,
                },
                mark: None,
            }])
            .unwrap()[0];
        m.tag_element(level, TagHost::Rebar(set), true).unwrap();
        let tags = m.tags(level).unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(
            tags[0].text.typed_lines(&TagFmt::default()).unwrap(),
            ["31 \u{d8}8 (1) @200"]
        );
        // the leader ends on the 16th of the 31 stirrups, across the middle of the beam
        assert!((tags[0].anchor.0 - (0.034 + 15.0 * 5.932 / 30.0)).abs() < 1e-6);
        m.delete_rebar(&[set]).unwrap();
        assert!(m.tags(level).unwrap().is_empty());
        m.undo().unwrap();
        assert_eq!(m.tags(level).unwrap().len(), 1);
    }
}
