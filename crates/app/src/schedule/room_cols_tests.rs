// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors

use super::KEYS;
use crate::editor::Editor;
use crate::schedule::multi::{ColSpec, MultiDef};
use crate::schedule::{build_scope, test_room, views, Cat, Scope, Val};
use ddc_ui::i18n::Lang;

/// A closed 6 x 4 m room "101 Hall" with one door in its first wall.
fn hall() -> (Editor, i64, i64) {
    let mut e = Editor::new_in_memory().unwrap();
    test_room(&mut e);
    let room = ddc_model::RoomSpec { level: e.level, name: "Hall".into(), number: "101".into(), point: (3.0, 2.0), height: 3.0 };
    let room = e.model.add_room(&room).unwrap();
    let door = ddc_model::OpeningSpec { along: 2.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    let door = e.model.add_opening(e.walls[0].id, &door).unwrap();
    e.reload().unwrap();
    (e, room, door)
}

fn cells(e: &Editor, cat: Cat) -> Vec<[String; 2]> {
    let tb = build_scope(e, cat, Lang::En, &Scope::Building);
    let at = KEYS.map(|k| tb.cols.iter().position(|c| c.key == k).expect("room column"));
    let text = |v: &Val| match v {
        Val::T(s) => s.clone(),
        Val::N(x) => x.to_string(),
    };
    tb.rows.iter().map(|r| at.map(|j| text(&r.vals[j]))).collect()
}

#[test]
fn a_door_names_the_room_it_opens_into_and_follows_the_flipped_leaf() {
    let (mut e, _, door) = hall();
    let first = cells(&e, Cat::Doors);
    let mut swing = e.model.opening_swing(door).unwrap();
    swing.side = !swing.side;
    e.model.set_opening_swing(door, swing).unwrap();
    e.reload().unwrap();
    let flipped = cells(&e, Cat::Doors);
    let (hall, none) = ("101 Hall".to_string(), String::new());
    let (into, out) = ([none.clone(), hall.clone()], [hall, none]);
    assert!(first == vec![into.clone()] && flipped == vec![out.clone()] || first == vec![out] && flipped == vec![into], "{first:?} {flipped:?}");
}

#[test]
fn a_room_of_an_option_not_chosen_is_named_by_no_door() {
    let (mut e, room, _) = hall();
    let (set, _) = e.model.add_option_set("Plan", "A").unwrap();
    let b = e.model.add_option(set, "B").unwrap();
    e.model.add_to_option(b, &[("room".into(), room)]).unwrap();
    e.reload().unwrap();
    assert_eq!(cells(&e, Cat::Doors), vec![[String::new(), String::new()]]);
}

#[test]
fn a_schedule_view_filters_doors_by_room() {
    let (mut e, _, inside) = hall();
    let spec = ddc_model::OpeningSpec { along: 4.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    let other = e.model.add_opening(e.walls[0].id, &spec).unwrap();
    let mut swing = e.model.opening_swing(inside).unwrap();
    swing.side = !swing.side;
    e.model.set_opening_swing(other, swing).unwrap();
    e.reload().unwrap();
    let def = MultiDef {
        name: "Doors of the hall".into(),
        cats: vec![Cat::Doors],
        columns: vec![ColSpec::Param("id".into()), ColSpec::Param("to_room".into())],
        filters: vec![("to_room".into(), "101".into())],
        ..Default::default()
    };
    let t = views::laid_table(&e, &def, None, Lang::En);
    assert_eq!(t.rows.len(), 1, "one of the two doors opens into the hall: {:?}", t.rows);
    assert_eq!(t.rows[0][1], "101 Hall");
}
