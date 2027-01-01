// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A column's height set from the keyboard.

use super::grip_keys::Act;
use super::grips::Role3;
use super::*;

#[test]
fn a_3d_handle_is_walked_stepped_and_typed() {
    let mut ed = Editor::new_in_memory().unwrap();
    let mt = ed.model.add_catalog_member_type("R 400x400").unwrap();
    let c = ed
        .model
        .add_column(&ddc_model::ColumnSpec {
            level: ed.level,
            top_level: None,
            member_type: mt,
            structural: true,
            at: (0.0, 0.0),
            base_offset: 0.0,
            top_offset: 3.0,
            rotation: 0.0,
            top_at: None,
        })
        .unwrap();
    ed.reload().unwrap();
    let mut e = Edit3d { sel: vec![Target::new(Cat::Column, c)], ..Default::default() };
    let gs = grips::grips_of(&ed.model, ed.scene_origin(), e.sel[0]);
    let top = gs.iter().position(|g| g.role == Role3::Top).unwrap();
    while e.kb_of(&ed).is_none_or(|(i, _)| i <= top) {
        assert!(e.kb_walk_has(&ed, false));
        e.kb_walk(&ed, false);
    }
    assert_eq!(e.kb_of(&ed).map(|x| x.0), Some(top + 1));

    e.kb_act(&mut ed, Act::Step(0, 1, false));
    e.kb_act(&mut ed, Act::Step(0, 1, false));
    assert!((ed.model.column(c).unwrap().top_offset - 3.0).abs() < 1e-9, "nothing is written before Enter");
    e.kb_act(&mut ed, Act::Enter);
    assert!((ed.model.column(c).unwrap().top_offset - 3.2).abs() < 1e-5);

    e.kb_act(&mut ed, Act::Enter);
    for ch in "3500mm".chars() {
        e.kb_act(&mut ed, Act::Char(ch));
    }
    e.kb_act(&mut ed, Act::Enter);
    assert!((ed.model.column(c).unwrap().top_offset - 3.5).abs() < 1e-5);

    e.kb_act(&mut ed, Act::Step(0, -1, true));
    e.kb_act(&mut ed, Act::Esc);
    e.kb_act(&mut ed, Act::Esc);
    assert!(!e.kb_lit());
    assert!((ed.model.column(c).unwrap().top_offset - 3.5).abs() < 1e-5);
}
