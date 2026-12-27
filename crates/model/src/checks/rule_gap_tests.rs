// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use ddc_geom::gsolid::{Form, Frame, Section};
use ddc_geom::v2;

use super::*;
use crate::{GapKind, LayerSpec, SolidSpec, WallSpec};

/// A cube of side `s` with its low corner at `(x, y, y)`.
fn cube(level: i64, x: f64, y: f64, s: f64) -> SolidSpec {
    SolidSpec {
        level,
        name: "box".into(),
        void: false,
        material: "steel".into(),
        ifc: None,
        frame: Frame::default(),
        form: Form::Extrusion {
            profile: Section::polygon(vec![v2(x, y), v2(x + s, y), v2(x + s, y + s), v2(x, y + s)]),
            start: y,
            end: y + s,
        },
    }
}

fn found(m: &Model, scope: &CheckScope) -> Vec<Finding> {
    run_all(m, Some(&["gap_rule"]), scope, 100).unwrap()
}

/// Two cubes 0.5 m apart along x.
fn pair() -> (Model, i64, ElKey, ElKey) {
    let mut m = Model::open(":memory:").unwrap();
    let l = m.add_level("L1", 0.0).unwrap();
    let a = m.add_solid(&cube(l, 0.0, 0.0, 1.0)).unwrap();
    let b = m.add_solid(&cube(l, 1.5, 0.0, 1.0)).unwrap();
    (m, l, ("solid".to_string(), a), ("solid".to_string(), b))
}

#[test]
fn a_gap_is_judged_after_either_part_moves() {
    let (mut m, l, a, b) = pair();
    m.set_gap_rule(&b, &a, GapKind::Min, 0.4).unwrap();
    assert!(found(&m, &CheckScope::All).is_empty(), "0.5 m is more than 0.4 m");
    m.update_solid(b.1, &cube(l, 1.3, 0.0, 1.0)).unwrap();
    let got = found(&m, &CheckScope::All);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0].msg_key, got[0].elements.as_slice()), ("ai.check.gap_min", &[a.clone(), b.clone()][..]));
    let ms = got[0].measure.unwrap();
    assert!((ms.value - 0.3).abs() < 1e-6 && ms.limit == 0.4, "{ms:?}");
    let at = got[0].at.unwrap();
    assert!((at[0] - 1.15).abs() < 1e-6, "between the two faces: {at:?}");
    assert_eq!(found(&m, &CheckScope::Elements(vec![a])).len(), 1, "asked for one of the two");
    assert!(found(&m, &CheckScope::Elements(vec![("solid".into(), 999)])).is_empty());
}

#[test]
fn exact_and_largest_gaps_are_judged_both_ways() {
    let (mut m, _, a, b) = pair();
    for (kind, value, key) in [
        (GapKind::Exact, 0.5, None),
        (GapKind::Exact, 0.45, Some("ai.check.gap_exact")),
        (GapKind::Exact, 0.55, Some("ai.check.gap_exact")),
        (GapKind::Max, 0.5, None),
        (GapKind::Max, 0.6, None),
        (GapKind::Max, 0.4, Some("ai.check.gap_max")),
    ] {
        m.set_gap_rule(&a, &b, kind, value).unwrap();
        assert_eq!(found(&m, &CheckScope::All).first().map(|f| f.msg_key), key, "{kind:?} {value}");
    }
    assert_eq!(m.gap_rules().unwrap().len(), 1, "a pair has one rule");
}

#[test]
fn a_part_inside_the_other_has_no_gap() {
    let (mut m, l, a, b) = pair();
    m.update_solid(b.1, &cube(l, 0.4, 0.4, 0.2)).unwrap();
    m.set_gap_rule(&a, &b, GapKind::Min, 0.01).unwrap();
    let got = found(&m, &CheckScope::All);
    assert_eq!(got.len(), 1, "its faces are 0.4 m from the outer ones, yet it lies inside: {got:?}");
    assert_eq!(got[0].measure.unwrap().value, 0.0);
}

#[test]
fn a_rule_goes_with_its_element_and_comes_back_with_undo() {
    let (mut m, _, a, b) = pair();
    let id = m.set_gap_rule(&a, &b, GapKind::Min, 0.4).unwrap();
    m.set_gap_rule(&a, &b, GapKind::Exact, 0.2).unwrap();
    m.undo().unwrap();
    let r = m.gap_rule_between(&b, &a).unwrap().unwrap();
    assert_eq!((r.id, r.kind, r.value), (id, GapKind::Min, 0.4));
    m.delete_solid(b.1).unwrap();
    assert!(m.gap_rules().unwrap().is_empty(), "no rule of an element that is gone");
    m.undo().unwrap();
    assert_eq!(m.gap_rules().unwrap(), vec![r.clone()]);
    m.delete_gap_rule(r.id).unwrap();
    assert!(m.gap_rules().unwrap().is_empty());
    m.undo().unwrap();
    assert_eq!(m.gap_rules().unwrap(), vec![r]);
    m.undo().unwrap();
    assert!(m.gap_rules().unwrap().is_empty(), "the rule itself undone");
}

#[test]
fn a_wall_is_measured_from_its_face() {
    let (mut m, l, a, _) = pair();
    let t = m.add_wall_type("w", &[LayerSpec { material: "brick".into(), thickness: 0.2 }]).unwrap();
    let w = WallSpec { a: (-5.0, -1.0), b: (5.0, -1.0), level: l, base_offset: 0.0, height: 2.5, wall_type: t, offset0: None };
    let w = ("wall".to_string(), m.add_wall(&w).unwrap());
    m.set_gap_rule(&a, &w, GapKind::Min, 0.95).unwrap();
    let got = found(&m, &CheckScope::All);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!((got[0].measure.unwrap().value - 0.9).abs() < 1e-6, "axis at 1 m, face at 0.9 m: {got:?}");
}

#[test]
fn a_rule_that_says_nothing_is_refused() {
    let (mut m, l, a, b) = pair();
    for v in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e6] {
        assert!(m.set_gap_rule(&a, &b, GapKind::Min, v).is_err(), "{v}");
    }
    assert!(m.set_gap_rule(&a, &a, GapKind::Min, 0.1).is_err());
    assert!(m.set_gap_rule(&a, &("solid".into(), 999), GapKind::Min, 0.1).is_err());
    assert!(m.set_gap_rule(&a, &("level".into(), l), GapKind::Min, 0.1).is_err());
    assert!(m.gap_rules().unwrap().is_empty());
}
