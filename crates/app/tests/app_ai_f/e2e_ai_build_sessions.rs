// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Buildings made step by step by a scripted model: every step is previewed, applied as one undo
//! step and taken back once, `check_layout` names what does not fit yet, the next step corrects it
//! and the finished building has nothing left. Every step is a session of its own, so each also
//! goes on from the saved model alone.

use crate::e2e_ai_common;

use ddc_app::editor::Editor;
use e2e_ai_common::*;
use serde_json::{json, Value as J};

/// The replies of the calls, none refused, applied as one step.
fn step(ed: &mut Editor, calls: Vec<(&str, J)>) -> Vec<J> {
    let (mut s, provider) = run(ed, calls.into_iter().map(|c| tool(c.0, c.1)).collect());
    let replies: Vec<J> = tool_results(&provider)
        .into_iter()
        .map(|(text, err)| {
            assert!(!err, "{text}");
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"))
        })
        .collect();
    apply_and_check(&mut s, ed);
    replies
}

/// What `check_layout` says of the whole model.
fn check(ed: &mut Editor) -> J {
    let (_s, provider) = run(ed, vec![tool("check_layout", json!({}))]);
    let (text, err) = tool_results(&provider)[0].clone();
    assert!(!err, "{text}");
    serde_json::from_str(&text).unwrap()
}

fn rules(v: &J, list: &str) -> Vec<String> {
    let mut all: Vec<String> =
        v[list].as_array().into_iter().flatten().map(|f| f["rule"].as_str().unwrap().to_string()).collect();
    all.sort();
    all.dedup();
    all
}

/// The first reference of the only finding of `rule` in `building`.
fn named(v: &J, rule: &str) -> String {
    let hits: Vec<&J> = v["building"].as_array().into_iter().flatten().filter(|f| f["rule"] == rule).collect();
    assert_eq!(hits.len(), 1, "{rule}: {v}");
    hits[0]["refs"][0].as_str().unwrap().to_string()
}

/// Nothing of the building is out of place or missing, and no layout error is left.
fn finished(ed: &mut Editor) {
    let v = check(ed);
    assert!(v.get("building").is_none(), "{v}");
    let errors: Vec<&J> = v["findings"].as_array().into_iter().flatten().filter(|f| f["severity"] == "error").collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(!rules(&v, "findings").contains(&"level_no_stair".to_string()), "{v}");
}

fn count(ed: &Editor, table: &str) -> i64 {
    ed.model.sql().query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

fn refs(ed: &Editor, cat: &str, sql: &str) -> Vec<String> {
    let mut st = ed.model.sql().prepare(sql).unwrap();
    let ids: Vec<i64> = st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    ids.iter().map(|i| format!("{cat}:{i}")).collect()
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> J {
    json!([[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

fn delete(list: Vec<String>) -> (&'static str, J) {
    ("delete_elements", json!({"title": "Remove", "target": {"refs": list}}))
}

fn create(cat: &str, items: J) -> (&'static str, J) {
    ("create_elements", json!({"title": cat, "cat": cat, "items": items}))
}

#[test]
fn a_two_storey_house_with_a_garage_gets_its_roofs_after_the_check() {
    let mut ed = Editor::new_in_memory().unwrap();
    let scene = json!({
        "title": "House with garage",
        "levels": [{"name": "Ground", "elevation": 0, "height": 3, "stair": [1.5, 0.3, 1.5, 3.7]}, {"name": "First", "elevation": 3, "height": 3}],
        "rooms": [
            {"level": "Ground", "name": "Hall", "use": "corridor", "polygon": rect(0.0, 0.0, 3.0, 6.0),
             "doors": [{"edge": 0, "offset": 1.5, "width": 1.0}, {"edge": 1, "offset": 5.0}, {"edge": 2, "offset": 1.5}]},
            {"level": "Ground", "name": "Living", "use": "living", "polygon": rect(3.0, 0.0, 10.0, 6.0),
             "doors": [{"edge": 2, "offset": 3}], "windows": [{"edge": 0, "offset": 3.5, "width": 2.0}]},
            {"level": "Ground", "name": "Kitchen", "use": "kitchen", "polygon": rect(0.0, 6.0, 4.0, 12.0), "windows": [{"edge": 2, "offset": 2}]},
            {"level": "Ground", "name": "Dining", "use": "living", "polygon": rect(4.0, 6.0, 10.0, 12.0), "windows": [{"edge": 2, "offset": 3}]},
            {"level": "Ground", "name": "Garage", "use": "parking", "polygon": rect(10.0, 0.0, 16.0, 6.0),
             "doors": [{"edge": 0, "offset": 3, "width": 2.5, "height": 2.2}, {"edge": 3, "offset": 4}]},
            {"level": "First", "name": "Landing", "use": "corridor", "polygon": rect(0.0, 0.0, 3.0, 6.0),
             "doors": [{"edge": 1, "offset": 5.0}, {"edge": 2, "offset": 1.5}]},
            {"level": "First", "name": "Bedroom 1", "use": "bedroom", "polygon": rect(3.0, 0.0, 10.0, 6.0),
             "doors": [{"edge": 2, "offset": 3}], "windows": [{"edge": 0, "offset": 3.5}]},
            {"level": "First", "name": "Bath", "use": "bath", "polygon": rect(0.0, 6.0, 4.0, 12.0),
             "windows": [{"edge": 3, "offset": 2, "width": 0.6, "height": 0.6, "sill": 1.5}]},
            {"level": "First", "name": "Bedroom 2", "use": "bedroom", "polygon": rect(4.0, 6.0, 10.0, 12.0), "windows": [{"edge": 2, "offset": 3}]}
        ],
        "slabs": [
            {"level": "Ground", "polygon": [[0, 0], [16, 0], [16, 6], [10, 6], [10, 12], [0, 12]]},
            {"level": "First", "polygon": rect(0.0, 0.0, 10.0, 12.0)}
        ]
    });
    step(&mut ed, vec![("author_scene", scene)]);
    let v = check(&mut ed);
    assert_eq!(rules(&v, "building"), ["walls_uncovered"], "{v}");
    let text = v["building"].to_string();
    assert!(text.contains("on Ground have no roof") && text.contains("on First have no roof"), "the garage and the house: {text}");
    step(
        &mut ed,
        vec![create(
            "roof",
            json!([
                {"level": "First", "ring": rect(0.0, 0.0, 10.0, 12.0), "slope": 35, "overhang": 0.4},
                {"level": "Ground", "ring": rect(10.0, 0.0, 16.0, 6.0)}
            ]),
        )],
    );
    finished(&mut ed);
    assert_eq!((count(&ed, "room"), count(&ed, "roof"), count(&ed, "stair")), (9, 2, 1));
}

#[test]
fn an_office_floor_of_six_rooms_and_a_corridor_loses_the_door_into_the_air() {
    let mut ed = Editor::new_in_memory().unwrap();
    let below = json!({
        "title": "Hall",
        "levels": [{"name": "Ground", "elevation": 0, "height": 3.6, "stair": [1.0, 6.5, 6.0, 6.5]}, {"name": "Office", "elevation": 3.6, "height": 3.6}],
        "rooms": [{"level": "Ground", "name": "Hall", "polygon": rect(0.0, 0.0, 18.0, 13.0), "doors": [{"edge": 0, "offset": 9}]}],
        "slabs": [{"level": "Ground", "polygon": rect(0.0, 0.0, 18.0, 13.0)}]
    });
    step(&mut ed, vec![("author_scene", below)]);
    let mut rooms = vec![json!({"level": "Office", "name": "Corridor", "use": "corridor", "polygon": rect(0.0, 5.0, 18.0, 8.0),
        "doors": [{"edge": 1, "offset": 1.5}]})];
    for i in 0..3 {
        let x = 6.0 * f64::from(i);
        rooms.push(json!({"level": "Office", "name": format!("Room {}", i + 1), "use": "office", "polygon": rect(x, 0.0, x + 6.0, 5.0),
            "doors": [{"edge": 2, "offset": 3}], "windows": [{"edge": 0, "offset": 3}]}));
        rooms.push(json!({"level": "Office", "name": format!("Room {}", i + 4), "use": "office", "polygon": rect(x, 8.0, x + 6.0, 13.0),
            "doors": [{"edge": 0, "offset": 3}], "windows": [{"edge": 2, "offset": 3}]}));
    }
    let floor = json!({
        "title": "Office floor",
        "levels": [{"name": "Office"}],
        "rooms": rooms,
        "slabs": [{"level": "Office", "polygon": rect(0.0, 0.0, 18.0, 13.0)}],
        "roofs": [{"level": "Office", "kind": "flat", "polygon": rect(0.0, 0.0, 18.0, 13.0)}]
    });
    step(&mut ed, vec![("author_scene", floor)]);
    let v = check(&mut ed);
    assert_eq!(rules(&v, "building"), ["door_to_air"], "{v}");
    let door = named(&v, "door_to_air");
    step(&mut ed, vec![delete(vec![door])]);
    finished(&mut ed);
    // the hall and the seven rooms of the floor, a door for each and the entrance
    assert_eq!((count(&ed, "room"), count(&ed, "opening")), (8, 1 + 6 + 6));
}

/// One storey of two rooms, 10 x 5 m, with an entrance and a flat roof.
fn one_storey(window_east: bool) -> Editor {
    let mut ed = Editor::new_in_memory().unwrap();
    let windows = if window_east { json!([{"edge": 1, "offset": 2.5}]) } else { json!([]) };
    let scene = json!({
        "title": "One storey",
        "levels": [{"name": "Ground", "elevation": 0, "height": 3}],
        "rooms": [
            {"level": "Ground", "name": "Living", "polygon": rect(0.0, 0.0, 7.0, 5.0), "doors": [{"edge": 0, "offset": 6.0}, {"edge": 1, "offset": 4.0}]},
            {"level": "Ground", "name": "Store", "polygon": rect(7.0, 0.0, 10.0, 5.0), "windows": windows}
        ],
        "slabs": [{"level": "Ground", "polygon": rect(0.0, 0.0, 10.0, 5.0)}],
        "roofs": [{"level": "Ground", "kind": "flat", "polygon": rect(0.0, 0.0, 10.0, 5.0)}]
    });
    step(&mut ed, vec![("author_scene", scene)]);
    finished(&mut ed);
    ed
}

#[test]
fn a_repeated_storey_names_the_entrance_and_the_roof_it_left_wrong() {
    let mut ed = one_storey(false);
    let walls = refs(&ed, "wall", "SELECT id FROM wall ORDER BY id");
    let roof = refs(&ed, "roof", "SELECT id FROM roof");
    let repeat = json!({"title": "Second storey", "target": {"refs": walls}, "count": 1, "step": 3.0, "name": "Storey {n}"});
    let said = step(&mut ed, vec![("repeat_storey", repeat)])[0]["lacks"].to_string();
    assert!(said.contains("opens into the air"), "{said}");
    assert!(said.contains(&roof[0]) && said.contains("inside the copied walls"), "{said}");
    let v = check(&mut ed);
    let door = named(&v, "door_to_air");
    step(&mut ed, vec![delete(vec![door, roof[0].clone()])]);
    step(
        &mut ed,
        vec![
            create("floor", json!([{"level": "Storey 2", "outer": rect(0.0, 0.0, 10.0, 5.0)}])),
            create("stair", json!([{"level": "Ground", "top_level": "Storey 2", "origin": [0.5, 2.5], "angle": 0.0}])),
            create("roof", json!([{"level": "Storey 2", "ring": rect(0.0, 0.0, 10.0, 5.0)}])),
        ],
    );
    finished(&mut ed);
    assert_eq!((count(&ed, "level"), count(&ed, "roof"), count(&ed, "stair")), (2, 1, 1));
}

#[test]
fn an_annex_turns_the_window_it_covers_into_a_door() {
    let mut ed = one_storey(true);
    step(
        &mut ed,
        vec![
            create(
                "wall",
                json!([
                    {"level": "Ground", "a": [10, 0], "b": [14, 0]},
                    {"level": "Ground", "a": [14, 0], "b": [14, 5]},
                    {"level": "Ground", "a": [14, 5], "b": [10, 5]}
                ]),
            ),
            create("floor", json!([{"level": "Ground", "outer": rect(10.0, 0.0, 14.0, 5.0)}])),
            create("room", json!([{"level": "Ground", "name": "Annex", "point": [12, 2.5]}])),
            create("roof", json!([{"level": "Ground", "ring": rect(10.0, 0.0, 14.0, 5.0)}])),
        ],
    );
    let v = check(&mut ed);
    assert_eq!(rules(&v, "building"), ["window_inside"], "{v}");
    assert!(rules(&v, "findings").contains(&"room_unreachable".to_string()), "{v}");
    let window = named(&v, "window_inside");
    let wall = refs(&ed, "wall", "SELECT wall FROM opening WHERE kind='window'").remove(0);
    step(&mut ed, vec![delete(vec![window]), create("door", json!([{"wall": wall, "along": 1.0}]))]);
    finished(&mut ed);
    assert_eq!(count(&ed, "room"), 3);
}

#[test]
fn a_build_broken_off_goes_on_in_a_new_session_from_what_the_check_names() {
    let mut ed = Editor::new_in_memory().unwrap();
    let shell = json!({
        "title": "Rooms only",
        "levels": [{"name": "Ground", "elevation": 0, "height": 3}, {"name": "First", "elevation": 3, "height": 3}],
        "rooms": [
            {"level": "Ground", "name": "Workshop", "polygon": rect(0.0, 0.0, 9.0, 6.0), "doors": [{"edge": 0, "offset": 8.0}]},
            {"level": "First", "name": "Studio", "polygon": rect(0.0, 0.0, 9.0, 6.0), "windows": [{"edge": 0, "offset": 4.0}]}
        ]
    });
    step(&mut ed, vec![("author_scene", shell)]);
    // the new session knows nothing of the talk before: the model alone tells what is open
    let v = check(&mut ed);
    assert_eq!(rules(&v, "building"), ["rooms_no_floor", "walls_uncovered"], "{v}");
    assert!(rules(&v, "findings").contains(&"level_no_stair".to_string()), "{v}");
    step(
        &mut ed,
        vec![
            create("floor", json!([{"level": "Ground", "outer": rect(0.0, 0.0, 9.0, 6.0)}, {"level": "First", "outer": rect(0.0, 0.0, 9.0, 6.0)}])),
            create("stair", json!([{"level": "Ground", "top_level": "First", "origin": [1.0, 3.0], "angle": 0.0}])),
            create("roof", json!([{"level": "First", "ring": rect(0.0, 0.0, 9.0, 6.0)}])),
        ],
    );
    finished(&mut ed);
    assert_eq!((count(&ed, "slab"), count(&ed, "roof"), count(&ed, "stair")), (2, 1, 1));
}
