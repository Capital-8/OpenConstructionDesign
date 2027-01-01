// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;

#[test]
fn the_settings_are_kept_undone_and_refused_when_impossible() {
    let mut m = Model::open(":memory:").unwrap();
    assert_eq!(m.fab_rules().unwrap(), Rules::default());
    let set = Rules {
        stock: 12.0,
        kerf: 0.003,
        vehicle: Some([7.0, 2.4, 2.4]),
        door: Some([0.9, 2.1]),
        density: vec![("steel".into(), 7850.0)],
        rules: vec![Rule {
            material: Some("steel".into()),
            dn: Some(50),
            joint: Joint::Flange,
            gap: 0.002,
            takeoff: vec![(End::Tee, 0.06)],
            kg_per_m: Some(4.5),
            ..Rule::default()
        }],
        ..Rules::default()
    };
    m.set_fab_rules(&set).unwrap();
    assert_eq!(m.fab_rules().unwrap(), set);
    m.set_fab_rules(&Rules::default()).unwrap();
    m.undo().unwrap();
    assert_eq!(m.fab_rules().unwrap(), set);
    m.undo().unwrap();
    assert_eq!(m.fab_rules().unwrap(), Rules::default());
    assert!(m.set_fab_rules(&Rules { stock: 0.0, ..Rules::default() }).is_err());
    assert!(m.set_fab_rules(&Rules { kerf: f64::NAN, ..Rules::default() }).is_err());
    assert!(m.set_fab_rules(&Rules { vehicle: Some([7.0, -2.4, 2.4]), ..Rules::default() }).is_err());
    assert!(m.set_fab_rules(&Rules { door: Some([f64::NAN, 2.0]), ..Rules::default() }).is_err());
    assert!(m.set_fab_rules(&Rules { density: vec![("steel".into(), -1.0)], ..Rules::default() }).is_err());
}
