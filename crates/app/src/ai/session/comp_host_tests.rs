// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A family piece the AI places without naming a host takes the host, place and turn the
//! Component tool gives it at the same plan point.
use super::*;
use crate::tools::component::{spec_for, HostHint};
use ddc_model::{CompHost, LayerSpec};
use serde_json::json;

const PENDANT: &str =
    "family Pendant\ncategory furniture\nhost ceiling\nparam H length type 200mm\n\
extrude Body rect(0, 0, 100mm, 100mm) z(0, H)\ntype \"Hanging\" H=200mm\n";
const PLUG: &str = "family Plug\ncategory furniture\nhost face\nparam H length type 80mm\n\
extrude Body rect(0, 0, 80mm, 40mm) z(0, H)\ntype \"Outlet\" H=80mm\n";

fn editor() -> Editor {
    let mut ed = Editor::new_in_memory().unwrap();
    let lv = ed.level;
    let m = &mut ed.model;
    m.load_family(PENDANT).unwrap();
    m.load_family(PLUG).unwrap();
    let layer = [LayerSpec {
        material: "Concrete".into(),
        thickness: 0.2,
    }];
    let st = m.add_slab_type("Deck", &layer).unwrap();
    let sq = vec![(0.0, 0.0), (8.0, 0.0), (8.0, 6.0), (0.0, 6.0)];
    m.add_slab(&ddc_model::SlabSpec {
        level: lv,
        slab_type: st,
        offset: 0.0,
        outer: sq.clone(),
        holes: vec![],
    })
    .unwrap();
    m.add_ceiling(&ddc_model::CeilingSpec {
        level: lv,
        slab_type: st,
        height: 2.7,
        outer: sq,
        holes: vec![],
    })
    .unwrap();
    ed.reload().unwrap();
    let mut r = PureRun::of_editor(&ed, "comp_host_wall");
    let o = r.call(
        "create_elements",
        &json!({"title": "t", "cat": "wall", "items": [{"a": [0, 0], "b": [8, 0]}]}),
    );
    assert!(!o.is_error, "{}", o.text);
    r.apply(
        &mut ed,
        &ValueSrc::new(ddc_model::SrcKind::Ai, 1_700_000_000),
    )
    .unwrap();
    ed
}

/// Host, plan place and turn of the newest component.
fn last(ed: &Editor) -> (CompHost, f64, f64, f64) {
    let sql = "SELECT x, y, rotation, host_wall, host_slab, host_ceiling FROM comp ORDER BY id DESC LIMIT 1";
    ed.model
        .sql()
        .query_row(sql, [], |r| {
            let host = match (
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, Option<i64>>(5)?,
            ) {
                (Some(w), _, _) => CompHost::Wall(w),
                (_, Some(s), _) => CompHost::Floor(s),
                (_, _, Some(c)) => CompHost::Ceiling(c),
                _ => CompHost::None,
            };
            Ok((host, r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap()
}

#[test]
fn a_piece_placed_without_a_host_takes_the_component_tools_host() {
    let mut ed = editor();
    // ceiling family under the ceiling; face family by a wall, then in the open over the slab
    for (fam, ty, q) in [
        ("Pendant", "Hanging", (3.0, 3.0)),
        ("Plug", "Outlet", (2.0, 0.2)),
        ("Plug", "Outlet", (4.0, 3.0)),
    ] {
        let ui = spec_for(
            &ed,
            ed.level,
            0.0,
            ddc_geom::v2(q.0, q.1),
            fam,
            HostHint::Auto,
        )
        .unwrap();
        assert!(
            !matches!(ui.host, CompHost::None),
            "{fam} at {q:?}: the tool finds a host"
        );
        let mut r = PureRun::of_editor(&ed, "comp_host_place");
        let o = r.call(
            "create_elements",
            &json!({"title": "t", "cat": "comp", "items": [{"type": ty, "at": [q.0, q.1, 0.3]}]}),
        );
        assert!(!o.is_error, "{fam}: {}", o.text);
        r.apply(
            &mut ed,
            &ValueSrc::new(ddc_model::SrcKind::Ai, 1_700_000_000),
        )
        .unwrap();
        let (host, x, y, rot) = last(&ed);
        assert_eq!(host, ui.host, "{fam} at {q:?}");
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        assert!(
            near(x, ui.at.0) && near(y, ui.at.1) && near(rot, ui.rotation),
            "{fam} at {q:?}: {x} {y} {rot} vs {:?}",
            ui
        );
    }
}

const HATCH: &str = "family Hatch\ncategory generic\nhost floor\nparam H length type 300mm\n\
extrude Body rect(0, 0, 900mm, 700mm) z(0, H)\ntype \"Std\" H=300mm\n";
const STACK: &str = "family Stack\ncategory generic\nhost none plumb\nparam H length type 900mm\n\
extrude Body rect(0, 0, 400mm, 400mm) z(0, H)\ntype \"Tall\" H=900mm\n";

/// A roof on the level itself, rising along +x at 30 degrees, and no floor.
fn roofed() -> (Editor, i64) {
    let mut ed = Editor::new_in_memory().unwrap();
    let level = ed.level;
    let m = &mut ed.model;
    m.load_family(HATCH).unwrap();
    m.load_family(STACK).unwrap();
    let boards = [LayerSpec { material: "Wood".into(), thickness: 0.2 }];
    let slab_type = m.add_slab_type("Boards", &boards).unwrap();
    let kind = ddc_model::RoofKind::Footprint {
        ring: vec![(0.0, 0.0), (8.0, 0.0), (8.0, 6.0), (0.0, 6.0)],
        slopes: vec![None, None, None, Some(30.0)],
        mansard: None,
    };
    let roof = m
        .add_roof(&ddc_model::RoofSpec { level, slab_type, offset: 0.0, overhang: 0.0, fascia: 0.0, kind })
        .unwrap();
    ed.reload().unwrap();
    (ed, roof)
}

/// Placed by an agent call: the new component.
fn by_agent(ed: &mut Editor, tool: &str, args: serde_json::Value) -> i64 {
    let mut r = PureRun::of_editor(ed, "comp_roof_place");
    let o = r.call(tool, &args);
    assert!(!o.is_error, "{tool}: {}", o.text);
    r.apply(ed, &ValueSrc::new(ddc_model::SrcKind::Ai, 1_700_000_000)).unwrap();
    *ed.model.components(None).unwrap().last().unwrap()
}

#[test]
fn the_agent_and_the_mouse_put_a_family_on_a_roof_alike() {
    let (mut ed, roof) = roofed();
    for (fam, ty, upright) in [("Hatch", "Std", false), ("Stack", "Tall", true)] {
        // the mouse: a click on the face of the roof in 3D
        let q = ddc_geom::v2(4.0, 3.0);
        let ui = spec_for(&ed, ed.level, 0.0, q, fam, HostHint::Roof(roof)).unwrap();
        assert_eq!(ui.host, CompHost::roof(roof));
        let item = json!({"type": ty, "host": format!("roof:{roof}"), "at": [4, 3]});
        let a = by_agent(&mut ed, "create_elements", json!({"title": "t", "cat": "comp", "items": [item]}));
        let s = ed.model.component(a).unwrap();
        assert_eq!((s.host, s.at), (ui.host, ui.at), "{fam}");
        assert!((s.rotation - ui.rotation).abs() < 1e-9, "{fam}: {} {}", s.rotation, ui.rotation);
        let m = ed.model.component_quantities(a).unwrap().placement.matrix();
        let want = if upright { [0.0, 0.0, 1.0] } else { [-0.5, 0.0, 0.75f64.sqrt()] };
        assert!([m[2], m[6], m[10]].iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{fam}: {m:?}");
        // the other tool of the agent places the same
        let item = json!({"family": fam, "type": ty, "host": format!("roof:{roof}"), "at": [4, 3], "overlap": true});
        let b = by_agent(&mut ed, "place_fixtures", json!({"title": "t", "items": [item]}));
        assert_eq!(ed.model.component_quantities(b).unwrap().placement.matrix(), m, "{fam}");
    }
    // the word of the item wins over the family
    let item = json!({"type": "Std", "host": format!("roof:{roof}"), "at": [2, 3], "plumb": true});
    let c = by_agent(&mut ed, "create_elements", json!({"title": "t", "cat": "comp", "items": [item]}));
    assert_eq!(ed.model.component(c).unwrap().host, CompHost::Roof { id: roof, plumb: Some(true) });
    assert_eq!(ed.model.component_quantities(c).unwrap().placement.tilt, None);
}

#[test]
fn a_floor_family_on_a_level_with_only_a_roof_stands_on_the_roof() {
    let (mut ed, roof) = roofed();
    let q = ddc_geom::v2(4.0, 3.0);
    assert_eq!(spec_for(&ed, ed.level, 0.0, q, "Hatch", HostHint::Auto).unwrap().host, CompHost::roof(roof));
    // a free family stays where it is put
    assert_eq!(spec_for(&ed, ed.level, 0.0, q, "Stack", HostHint::Auto).unwrap().host, CompHost::None);
    let c = by_agent(&mut ed, "create_elements", json!({"title": "t", "cat": "comp", "items": [{"type": "Std", "at": [4, 3]}]}));
    assert_eq!(ed.model.component(c).unwrap().host, CompHost::roof(roof));
}

#[test]
fn the_agent_changes_the_host_of_a_placed_element() {
    let mut ed = editor();
    let one = |ed: &Editor, sql: &str| ed.model.sql().query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    let (wall, slab) = (one(&ed, "SELECT id FROM wall"), one(&ed, "SELECT id FROM slab"));
    let item = json!({"type": "Outlet", "host": format!("wall:{wall}"), "at": [2, 0.2, 0.3]});
    let c = by_agent(&mut ed, "create_elements", json!({"title": "t", "cat": "comp", "items": [item]}));
    let set = |ed: &mut Editor, value: String| {
        let mut r = PureRun::of_editor(ed, "comp_host_set");
        let o = r.call("elem_set", &json!({"title": "t", "ref": format!("comp:{c}"), "name": "host", "value": value}));
        if !o.is_error {
            r.apply(ed, &ValueSrc::new(ddc_model::SrcKind::Ai, 1_700_000_000)).unwrap();
        }
        o
    };
    let before = ed.model.content_hash().unwrap();
    let o = set(&mut ed, format!("floor {slab} at 3 2"));
    assert!(!o.is_error, "{}", o.text);
    let s = ed.model.component(c).unwrap();
    assert_eq!((s.host, s.at), (CompHost::Floor(slab), (3.0, 2.0, 0.0)));
    let row = crate::elem::api::own_value(&ed.model, "comp", c, "host").and_then(|r| r.value).unwrap();
    assert_eq!(row, format!("floor {slab}"));
    ed.undo();
    assert_eq!(ed.model.content_hash().unwrap(), before, "one undo");
    // words that name no host, and a host that is not there
    for bad in ["shelf 3".to_string(), "floor 9999".into(), format!("floor {slab} at 3")] {
        assert!(set(&mut ed, bad.clone()).is_error, "{bad}");
    }
    assert_eq!(ed.model.content_hash().unwrap(), before);
}
