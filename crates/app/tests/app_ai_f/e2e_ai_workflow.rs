// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A plan of the assistant applied, changed by hand, saved, closed, opened and revised.

use crate::e2e_ai_common::*;
use crate::e2e_common::{assert_clean, assert_same, count, dump_data, temp_file};
use ddc_ai::fake::ScriptedProvider;
use ddc_ai::Mode;
use ddc_app::editor::Editor;
use ddc_model::Model;
use serde_json::json;

fn value(m: &Model, sql: &str, id: i64) -> String {
    m.sql()
        .query_row(sql, [id], |r| Ok(format!("{:?}", r.get::<_, rusqlite::types::Value>(0)?)))
        .unwrap()
}

#[test]
fn a_revision_after_reopening_keeps_the_hand_edits() {
    let mut ed = Editor::new_in_memory().unwrap();
    ed.reload().unwrap();
    let spec = json!({"spec": {"typology": "office", "floors": 2}});
    let provider = ScriptedProvider::new(script(vec![tool("generate_project", spec)]));
    let mut s = start(&mut ed, cfg(provider));
    turn(&mut s, &mut ed, "make it", Mode::Propose);
    apply_and_check(&mut s, &mut ed);
    assert_clean(&ed.model, "applied");

    let room: i64 = ed
        .model
        .sql()
        .query_row("SELECT id FROM room ORDER BY id LIMIT 1", [], |r| r.get(0))
        .unwrap();
    let room_spec = ed
        .model
        .sql()
        .query_row("SELECT level, number, px, py, height FROM room WHERE id=?1", [room], |r| {
            Ok(ddc_model::RoomSpec {
                level: r.get(0)?,
                name: "Server room".to_string(),
                number: r.get(1)?,
                point: (r.get(2)?, r.get(3)?),
                height: r.get(4)?,
            })
        })
        .unwrap();
    ed.model.apply_edits(&[ddc_model::Edit::Room { id: room, spec: room_spec }]).unwrap();
    let (door, along, sill, height): (i64, f64, f64, f64) = ed
        .model
        .sql()
        .query_row(
            "SELECT id, along, sill, height FROM opening WHERE kind='door' ORDER BY id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    let wider = ddc_model::OpeningSpec { along, width: 0.95, sill, height, kind: "door".into() };
    ed.model.update_opening(door, &wider).unwrap();
    ed.reload().unwrap();
    assert_clean(&ed.model, "changed by hand");

    let path = temp_file("wf_ai.ddc");
    let _ = std::fs::remove_file(&path);
    ed.model.save_project_to(&path, &mut |_, _| Ok(())).unwrap();
    let want = dump_data(&ed.model);
    drop(s);
    drop(ed);
    let mut ed = Editor::new_in_memory().unwrap();
    ed.model = Model::open(path.to_str().unwrap()).unwrap();
    ed.level = ed.model.level_list().unwrap()[0].0;
    ed.reload().unwrap();
    assert_same(&dump_data(&ed.model), &want, "saved and opened again");

    let walls = count(&ed.model, "wall");
    let changes = json!({"changes": {"floors": 3}});
    let provider = ScriptedProvider::new(script(vec![tool("revise_project", changes)]));
    let mut s = start(&mut ed, cfg(provider.clone()));
    turn(&mut s, &mut ed, "one storey more", Mode::Propose);
    let results = tool_results(&provider);
    let (last, err) = results.last().expect("a tool result");
    assert!(!err, "{last}");
    apply_and_check(&mut s, &mut ed);
    assert_clean(&ed.model, "revised");
    assert!(count(&ed.model, "wall") > walls, "no third storey");
    assert_eq!(value(&ed.model, "SELECT name FROM room WHERE id=?1", room), "Text(\"Server room\")");
    assert_eq!(value(&ed.model, "SELECT width FROM opening WHERE id=?1", door), "Real(0.95)");
}
