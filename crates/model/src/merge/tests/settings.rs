// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Schedules and IFC classes of a category in a merge.

use serde_json::{json, Value as J};

use super::*;
use crate::{SchedulePlace, SheetDef};

fn save(m: &mut Model, list: &[J]) {
    m.set_schedule_defs(&json!({"v": 1, "schedules": list}).to_string()).unwrap();
}

fn list(m: &Model) -> Vec<J> {
    let text = m.schedule_defs().unwrap().unwrap_or_else(|| r#"{"schedules":[]}"#.into());
    serde_json::from_str::<J>(&text).unwrap()["schedules"].as_array().unwrap().clone()
}

fn def(id: i64, name: &str) -> J {
    json!({"id": id, "name": name, "cats": ["walls"], "columns": [{"col": "len"}], "filters": [], "sort": null, "group": [], "totals": false})
}

fn param(m: &mut Model, name: &str) -> i64 {
    m.add_param(&crate::ParamSpec {
        name: name.into(),
        ptype: crate::ParamType::Number,
        per_type: false,
        unit: String::new(),
        group: String::new(),
        guid: None,
        categories: vec!["wall".into()],
    })
    .unwrap()
}

fn merge(m: &mut Model, d: &Dir) -> (MergePlan, MergeReport) {
    let p = prepare(m, d);
    let plan = m.merge_preview(&p).unwrap();
    let rep = m.merge_apply(&p, &plan, &[]).unwrap();
    (plan, rep)
}

#[test]
fn a_new_schedule_arrives_with_its_parameters_levels_and_place_on_a_sheet() {
    let d = Dir::new();
    let (mut mine, mut theirs, _) = start(&d);
    let (a, b) = (param(&mut mine, "Mine"), param(&mut theirs, "Theirs"));
    let (la, lb) = (mine.add_level("Mine", 3.0).unwrap(), theirs.add_level("Theirs", 6.0).unwrap());
    assert_eq!((a, la), (b, lb), "both sides gave the same numbers");
    save(&mut mine, &[def(1, "Walls")]);
    let mut t = def(1, "Walls");
    t["columns"] = json!([{"col": format!("p:{b}")}, {"name": "Twice", "formula": format!("p:{b} * 2")}]);
    t["filters"] = json!([[format!("p:{b}"), format!("p:{b}")]]);
    t["levels"] = json!([lb]);
    save(&mut theirs, &[t]);
    let sheet = theirs.add_sheet(&SheetDef::new("A-1", "S")).unwrap();
    theirs.add_schedule_place(&SchedulePlace { sheet, schedule: format!("sched:1~{lb}"), pos: (10.0, 10.0) }).unwrap();
    drop(theirs);
    let before = mine.schedule_defs().unwrap();
    let (plan, rep) = merge(&mut mine, &d);
    assert_eq!((plan.settings, plan.settings_left), (1, 0));
    assert_eq!((rep.settings, rep.settings_left), (1, 0));
    let id = |sql: &str| mine.db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    let p = id("SELECT id FROM pparam WHERE name='Theirs'");
    let l = id("SELECT id FROM level WHERE name='Theirs'");
    assert!(p != b && l != lb);
    let got = list(&mine);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0], def(1, "Walls"), "mine is as it was");
    assert_eq!((&got[1]["id"], &got[1]["name"]), (&json!(2), &json!("Walls 2")));
    assert_eq!(got[1]["columns"], json!([{"col": format!("p:{p}")}, {"name": "Twice", "formula": format!("p:{p} * 2")}]));
    assert_eq!(got[1]["filters"], json!([[format!("p:{p}"), format!("p:{b}")]]), "the typed text stays");
    assert_eq!(got[1]["levels"], json!([l]));
    let key: String = mine.db.query_row("SELECT schedule FROM sheet_schedule", [], |r| r.get(0)).unwrap();
    assert_eq!(key, format!("sched:2~{l}"));

    let q = prepare(&mine, &d);
    let again = mine.merge_preview(&q).unwrap();
    assert!(again.nothing, "a second merge brings nothing: {again:?}");
    mine.undo().unwrap();
    assert_eq!(mine.schedule_defs().unwrap(), before);
}

#[test]
fn a_schedule_changed_on_both_sides_keeps_the_fields_of_this_side_and_is_counted() {
    let d = Dir::new();
    let (mut mine, mut theirs, _) = start_with(&d, |m, _| save(m, &[def(1, "A"), def(2, "B"), def(3, "C")]));
    let with = |mut j: J, k: &str, v: J| {
        j[k] = v;
        j
    };
    // A: different fields; B: the same field; C: only the colleague
    let (a, b) = (with(def(1, "A"), "totals", json!(true)), with(def(2, "B"), "group", json!(["type"])));
    save(&mut mine, &[a, b.clone(), def(3, "C")]);
    let (ta, tb) = (def(1, "A new"), with(def(2, "B"), "group", json!(["level"])));
    let c = with(def(3, "C"), "sort", json!({"col": "len", "asc": true}));
    save(&mut theirs, &[ta, tb, c.clone()]);
    drop(theirs);
    let (plan, rep) = merge(&mut mine, &d);
    assert_eq!((plan.settings, plan.settings_left, plan.nothing), (2, 1, false));
    assert_eq!((rep.settings, rep.settings_left), (2, 1));
    assert_eq!(list(&mine), [with(def(1, "A new"), "totals", json!(true)), b, c]);
}

#[test]
fn a_deleted_schedule_goes_unless_it_changed_or_a_sheet_here_shows_it() {
    let d = Dir::new();
    let all = [def(1, "A"), def(2, "B"), def(3, "C"), def(4, "D")];
    let (mut mine, mut theirs, _) = start_with(&d, |m, _| save(m, &all));
    let mut b = def(2, "B");
    b["totals"] = json!(true);
    // D is deleted here and untouched there
    save(&mut mine, &[def(1, "A"), b.clone(), def(3, "C")]);
    let sheet = mine.add_sheet(&SheetDef::new("A-1", "S")).unwrap();
    mine.add_schedule_place(&SchedulePlace { sheet, schedule: "sched:3~all".into(), pos: (10.0, 10.0) }).unwrap();
    save(&mut theirs, &[def(4, "D")]);
    drop(theirs);
    let (_, rep) = merge(&mut mine, &d);
    assert_eq!((rep.settings, rep.settings_left), (1, 2));
    assert_eq!(list(&mine), [b, def(3, "C")]);
}

#[test]
fn a_class_of_a_category_arrives_and_this_side_keeps_its_own() {
    let d = Dir::new();
    let (mut mine, mut theirs, _) = start(&d);
    let cats: Vec<&str> = crate::class_categories().take(3).collect();
    mine.set_category_ifc_class(cats[1], Some("IfcLamp")).unwrap();
    mine.set_category_ifc_class(cats[2], Some("IfcLamp")).unwrap();
    theirs.set_category_ifc_class(cats[0], Some("IfcValve")).unwrap();
    theirs.set_category_ifc_class(cats[1], Some("IfcValve")).unwrap();
    drop(theirs);
    let (plan, rep) = merge(&mut mine, &d);
    assert_eq!((plan.settings, plan.settings_left), (1, 1));
    assert_eq!((rep.settings, rep.settings_left), (1, 1));
    let t = mine.ifc_class_table().unwrap();
    assert_eq!((t[cats[0]].as_str(), t[cats[1]].as_str(), t[cats[2]].as_str()), ("IfcValve", "IfcLamp", "IfcLamp"));
    mine.undo().unwrap();
    assert_eq!(mine.ifc_class_table().unwrap().len(), 2);
}

#[test]
fn a_placed_key_keeps_its_total_line_and_its_part() {
    let mut map = |t: &str, id: i64| Ok(if t == "level" { id + 10 } else { id + 100 });
    for (key, want) in [
        ("sched:5~1+3", "sched:105~11+13"),
        ("walls~2@1", "walls~12@1"),
        ("walls~all", "walls~all"),
        ("sched:n:My ~ list", "sched:n:My ~ list"),
        ("rooms", "rooms"),
    ] {
        assert_eq!(super::super::settings::placed_key(key, &mut map).unwrap(), want);
    }
}

#[test]
fn a_param_arriving_does_not_take_the_number_of_one_deleted_here() {
    let d = Dir::new();
    let (mut mine, mut theirs, _) = start(&d);
    let gone = param(&mut mine, "Gone");
    mine.delete_param(gone).unwrap();
    assert_eq!(param(&mut theirs, "New"), gone, "both sides gave the same number");
    drop(theirs);
    merge(&mut mine, &d);
    let got = mine.params().unwrap();
    assert_eq!(got[0].spec.name, "New");
    assert!(got[0].id > gone);
}

#[test]
fn colours_of_a_merged_schedule_are_noted_for_a_save_by_an_older_release() {
    let d = Dir::new();
    let (mut mine, mut theirs, _) = start(&d);
    let mut t = def(1, "Walls");
    t["format"] = json!([{"col": "len", "when": ">3", "color": "red"}]);
    save(&mut theirs, &[t.clone()]);
    drop(theirs);
    merge(&mut mine, &d);
    // 2.1.3 writes the row back without the field
    let bare = json!({"v": 1, "schedules": [def(1, "Walls")]}).to_string();
    mine.sql().execute("UPDATE meta SET value=?2 WHERE key=?1", rusqlite::params![crate::SCHEDULE_DEFS_KEY, bare]).unwrap();
    assert_eq!(list(&mine)[0]["format"], t["format"]);
}

#[test]
fn the_number_of_a_param_deleted_by_the_other_side_is_not_given_again() {
    let d = Dir::new();
    let mut gone = 0;
    let (mut mine, mut theirs, _) = start_with(&d, |m, _| gone = param(m, "Gone"));
    theirs.delete_param(gone).unwrap();
    drop(theirs);
    merge(&mut mine, &d);
    assert!(mine.params().unwrap().is_empty(), "the deletion arrived");
    assert!(param(&mut mine, "New") > gone);
}
