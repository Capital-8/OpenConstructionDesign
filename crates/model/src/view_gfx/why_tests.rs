// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors

use super::*;
use crate::views::tests::room_6x4;
use crate::{FilterUse, GfxOverride};

fn room() -> (Model, ViewKey, Vec<i64>) {
    let (m, level) = room_6x4(&[("Brick", 0.2)]);
    let walls = {
        let mut st = m.db.prepare("SELECT id FROM wall ORDER BY id").unwrap();
        let v = st.query_map([], |r| r.get(0)).unwrap().collect::<Result<Vec<i64>, _>>().unwrap();
        v
    };
    (m, ViewKey::Plan(level), walls)
}

#[test]
fn a_hidden_wall_names_every_cause_and_each_is_lifted_in_one_step() {
    let (mut m, plan, walls) = room();
    let w = walls[0];
    assert!(m.why_hidden(plan, "wall", w).unwrap().is_empty());
    let spec = ViewFilterSpec { name: "Walls".into(), categories: vec!["wall".into()], any: false, rules: vec![] };
    let f = m.add_view_filter(&spec).unwrap();
    m.edit_view_gfx(plan, |g| g.filters.push(FilterUse { filter: f, enabled: true, visible: false, over: GfxOverride::default() }))
        .unwrap();
    m.set_view_category_visible(plan, "wall", false).unwrap();
    m.hide_in_view(plan, &[("wall".to_string(), w)]).unwrap();
    let causes = [HideCause::ByHand, HideCause::Category("wall"), HideCause::Filter(f, "Walls".into())];
    assert_eq!(m.why_hidden(plan, "wall", w).unwrap(), causes);
    assert_eq!(m.view_hides(plan).unwrap(), causes.clone().into_iter().zip([1, 4, 4]).collect::<Vec<_>>());
    for c in &causes {
        m.view_show(plan, c).unwrap();
    }
    assert!(m.why_hidden(plan, "wall", w).unwrap().is_empty());
    assert!(!m.view_paint(plan).unwrap().hidden("wall", w));
    m.undo().unwrap();
    assert_eq!(m.why_hidden(plan, "wall", w).unwrap(), [HideCause::Filter(f, "Walls".into())]);
}

#[test]
fn a_filter_picked_from_a_wall_matches_the_walls_of_its_type() {
    let (mut m, plan, walls) = room();
    let mut spec = m.filter_from_element("wall", walls[0]).unwrap().unwrap();
    assert_eq!(spec.categories, ["wall"]);
    assert_eq!(spec.rules.len(), 1);
    assert_eq!(m.filter_match_count(&spec).unwrap(), 4);
    spec.name = "Like it".into();
    let f = m.add_view_filter(&spec).unwrap();
    let over = GfxOverride { line: Some(0xFF0000), ..GfxOverride::default() };
    m.edit_view_gfx(plan, |g| g.filters.push(FilterUse { filter: f, enabled: true, visible: true, over })).unwrap();
    assert_eq!(m.why_looks(plan, "wall", walls[1]).unwrap(), [LookCause::Filter(f, "Like it".into())]);
}

#[test]
fn a_template_lists_only_what_it_would_change() {
    let (mut m, plan, _) = room();
    let t = m.template_from_view("As is", plan, &TemplateField::ALL).unwrap();
    assert!(m.template_changes(t, plan).unwrap().is_empty());
    m.set_view_category_visible(plan, "wall", false).unwrap();
    assert_eq!(m.template_changes(t, plan).unwrap(), [TemplateField::Categories]);
}

#[test]
fn showing_one_element_leaves_the_others_hidden_by_hand() {
    let (mut m, plan, walls) = room();
    m.hide_in_view(plan, &[("wall".to_string(), walls[0]), ("wall".to_string(), walls[1])]).unwrap();
    m.view_show_element(plan, "wall", walls[0], &HideCause::ByHand).unwrap();
    assert_eq!(m.view_hidden(plan).unwrap(), [("wall".to_string(), walls[1])]);
}

#[test]
fn a_door_in_a_wall_of_a_later_phase_is_shown_in_that_phase() {
    let (mut m, plan, walls) = room();
    let door = crate::OpeningSpec { along: 2.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    let d = m.add_opening(walls[0], &door).unwrap();
    let phases = m.phases().unwrap();
    let (first, last) = (phases[0].id, phases[phases.len() - 1].id);
    m.set_element_phases(&[("opening", d)], Some(first), None).unwrap();
    m.set_element_phases(&[("wall", walls[0])], Some(last), None).unwrap();
    m.set_view_phase(plan, ViewPhase { phase: first, filter: PhaseFilter::Off }).unwrap();
    let causes = m.why_hidden(plan, "opening", d).unwrap();
    assert_eq!(causes[0], HideCause::OtherPhase(Some(last)));
    m.view_show_element(plan, "opening", d, &causes[0]).unwrap();
    assert!(m.why_hidden(plan, "opening", d).unwrap().is_empty());
}
