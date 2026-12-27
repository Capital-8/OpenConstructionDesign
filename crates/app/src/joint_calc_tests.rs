// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use ddc_geom::member::Shape;
use ddc_model::{BeamJoin, BeamSpec, ColumnSpec, FootingSpec, FootingStep, Load, LoadCase, SteelConnSpec};

use super::*;

/// A beam on a column on its footing with a pinned joint; 10 kN at the free end, 2 m out.
fn frame() -> (Editor, i64, i64) {
    let mut ed = Editor::new_in_memory().unwrap();
    let m = &mut ed.model;
    let level = m.level_list().unwrap()[0].0;
    let ct = m.add_member_type("C", &Shape::I { h: 0.2, b: 0.2, tw: 0.009, tf: 0.015 }, "Steel").unwrap();
    let bt = m.add_member_type("B", &Shape::I { h: 0.3, b: 0.15, tw: 0.0071, tf: 0.0107 }, "Steel").unwrap();
    let col = m
        .add_column(&ColumnSpec {
            level,
            top_level: None,
            member_type: ct,
            structural: true,
            at: (0.0, 0.0),
            base_offset: 0.0,
            top_offset: 3.0,
            rotation: 0.0,
            top_at: None,
        })
        .unwrap();
    let pad = FootingSpec {
        level,
        column: Some(col),
        at: (0.0, 0.0),
        rotation: 0.0,
        round: false,
        steps: vec![FootingStep { w: 1.0, l: 1.0, h: 0.4 }],
        top_offset: 0.0,
        material: "Concrete".into(),
    };
    m.add_footing(&pad).unwrap();
    let beam = m
        .add_beam(&BeamSpec {
            top_level: None,
            level,
            member_type: bt,
            a: (0.0, 0.0, 2.5),
            b: (0.0, 2.0, 2.5),
            bulge: 0.0,
            yjust: Default::default(),
            zjust: Default::default(),
            rotation: 0.0,
            start_ext: 0.0,
            end_ext: 0.0,
            join_start: BeamJoin::None,
            join_end: BeamJoin::None,
        })
        .unwrap();
    let members = vec![("column".to_string(), col), ("beam".to_string(), beam)];
    let conn = m.add_steel_conn(&SteelConnSpec { level, kind: ConnKind::Pinned, members, params: Default::default() }).unwrap();
    (ed, conn, beam)
}

fn load(ed: &mut Editor, beam: i64) {
    let case = LoadCase {
        id: 0,
        name: "Q1".into(),
        category: "permanent".into(),
        self_weight: false,
        note: String::new(),
        locked: false,
        src: "manual".into(),
    };
    let lcase = ed.model.add_load_case(&case).unwrap();
    let l = Load {
        id: 0,
        lcase,
        kind: "point".into(),
        target: format!("n:m:beam:{beam}:end"),
        frame: "global".into(),
        dir: "-z".into(),
        value: serde_json::json!({"f": 10e3}),
        grp: None,
        locked: false,
        src: "manual".into(),
        why: None,
    };
    ed.model.add_load(&l).unwrap();
}

fn draw(ctx: &egui::Context, ed: &mut Editor) -> Vec<String> {
    let mut out = vec![];
    for _ in 0..2 {
        let o = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(320.0);
                props(ui, ed);
            });
        });
        out = o
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
    }
    out
}

#[test]
fn a_part_and_a_member_lead_to_the_joint() {
    let (mut ed, conn, beam) = frame();
    let ctx = ddc_ui::theme::headless_ctx();
    let title = tr("joint.title", &[]);
    ed.selection = vec![];
    assert!(!draw(&ctx, &mut ed).contains(&title));
    let part = ed.model.steel_conn_parts(conn).unwrap()[0];
    ed.selection = vec![Sel::Ext(crate::scene_ids::EXT_SOLID, part)];
    assert_eq!(joints(&ed), vec![(conn, ConnKind::Pinned)]);
    let shown = draw(&ctx, &mut ed);
    assert!(shown.contains(&title) && shown.contains(&tr("joint.run", &[])), "{shown:?}");
    ed.selection = vec![Sel::Body(crate::editor::bodies::BodyKind::Beam, beam)];
    assert_eq!(joints(&ed), vec![(conn, ConnKind::Pinned)]);
}

#[test]
fn the_check_uses_the_strengths_of_the_person_and_says_what_it_is() {
    let (mut ed, conn, beam) = frame();
    let none = calculate(&mut ed, conn);
    assert_eq!(none.got.err(), Some(tr("joint.err.no_loads", &[])));
    load(&mut ed, beam);
    let got = calculate(&mut ed, conn).got.unwrap_or_else(|e| panic!("{e}"));
    let u = Units::Metric;
    let bare: Vec<String> = lines(&got, strengths(stored(&ed)), u).into_iter().map(|l| l.0).collect();
    assert!(bare.iter().any(|l| l.contains("Q1")), "{bare:?}");
    assert!(!bare.iter().any(|l| l.contains('%')), "no strength is built in: {bare:?}");
    assert!(bare.contains(&tr("joint.note.cases", &[])), "{bare:?}");
    // the frame keeps this end rigid: 10 kN on 2 m
    let pin = tr("joint.note.pin", &[("m", "")]);
    let head: String = pin.chars().take(12).collect();
    assert!(bare.iter().any(|l| l.starts_with(&head)), "{bare:?}");
    assert!(store(&mut ed, [1e6, 1e6, 0.0, 1e9]));
    assert_eq!(stored(&ed), [1e6, 1e6, 0.0, 1e9]);
    let l = lines(&got, strengths(stored(&ed)), u);
    assert!(l.iter().any(|l| l.1 && l.0.contains('%')), "bolts of 1 MPa fail: {l:?}");
    ed.undo();
    assert_eq!(stored(&ed), [0.0; 4]);
}

#[test]
fn a_changed_model_asks_for_a_new_calculation() {
    let (mut ed, conn, beam) = frame();
    load(&mut ed, beam);
    let ctx = ddc_ui::theme::headless_ctx();
    ed.selection = vec![Sel::Body(crate::editor::bodies::BodyKind::Beam, beam)];
    let last = calculate(&mut ed, conn);
    ctx.data_mut(|d| d.insert_temp(at("last"), last));
    let stale = tr("joint.stale", &[]);
    assert!(!draw(&ctx, &mut ed).contains(&stale));
    load_more(&mut ed);
    assert!(draw(&ctx, &mut ed).contains(&stale));
}

fn load_more(ed: &mut Editor) {
    let mut l = ed.model.loads(None).unwrap()[0].clone();
    l.value = serde_json::json!({"f": 20e3});
    let id = l.id;
    ed.model.set_load(id, &l).unwrap();
}

#[test]
fn a_share_is_rounded_up() {
    assert_eq!(percent(1.002), "101 %");
    assert_eq!(percent(0.5), "50 %");
}
