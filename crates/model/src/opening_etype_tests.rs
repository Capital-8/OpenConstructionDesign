// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Door and window types on the opening row: kept on reopen, changed with the fill, undone in
//! one step, absent from files made before the column.

use super::*;
use crate::walls::{LayerSpec, OpeningSpec, Swing, WallSpec};
use ddc_geom::component::gen::{window, WindowKind};

fn model() -> (Model, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let lv = m.add_level("L1", 0.0).unwrap();
    let wt = m.add_wall_type("W200", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
    let w = m
        .add_wall(&WallSpec { a: (0.0, 0.0), b: (8.0, 0.0), level: lv, base_offset: 0.0, height: 3.0, wall_type: wt, offset0: None })
        .unwrap();
    (m, w)
}

fn spec(kind: &str, along: f64) -> OpeningSpec {
    OpeningSpec { along, width: 0.8, sill: 0.0, height: 2.0, kind: kind.into() }
}

fn lib(kind: &str, name: &str, prefix: &str) -> DoorWindowTypeSpec {
    DoorWindowTypeSpec { kind: kind.into(), name: name.into(), material: Some("wood".into()), prefix: Some(prefix.into()) }
}

fn dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("ddc-opening-etype-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn opening_etype_created_by_type_keeps_it_on_reopen() {
    let (mut m, w) = model();
    let d1 = m.add_opening_with(w, &spec("door", 1.0), Swing::default()).unwrap();
    let d2 = m.add_opening_with(w, &spec("door", 3.0), Swing::default()).unwrap();
    m.type_openings(&[(d1, lib("door", "interior", "D")), (d2, lib("door", "interior", "D"))]).unwrap();
    let t = m.door_window_type(d1).unwrap().unwrap();
    assert_eq!((t.kind.as_str(), t.name.as_str(), t.material.as_deref(), t.prefix.as_str()), ("door", "interior", Some("wood"), "D"));
    assert_eq!(m.door_window_type(d2).unwrap().unwrap().id, t.id, "one type row shared");
    assert_eq!(m.mark(crate::TagHost::Opening(d1)).unwrap(), "D1");
    assert_eq!(m.mark(crate::TagHost::Opening(d2)).unwrap(), "D2");
    let width: f64 = m.sql().query_row("SELECT width FROM opening WHERE id=?1", [d1], |r| r.get(0)).unwrap();
    assert_eq!(width, 0.8, "sizes stay as given");
    let d = dir("reopen");
    let p = d.join("a.ddc");
    m.snapshot_to(&p).unwrap();
    drop(m);
    let back = Model::open(p.to_str().unwrap()).unwrap();
    assert_eq!(back.door_window_type(d1).unwrap().unwrap(), t);
    assert_eq!(back.opening_mark_prefix(d2).unwrap(), "D");
    assert_eq!(back.mark(crate::TagHost::Opening(d2)).unwrap(), "D2");
}

#[test]
fn opening_etype_undo_is_one_step() {
    let (mut m, w) = model();
    let o = m.add_opening_with(w, &spec("window", 1.0), Swing::default()).unwrap();
    m.type_openings(&[(o, lib("window", "panoramic", "W"))]).unwrap();
    assert_eq!(m.mark(crate::TagHost::Opening(o)).unwrap(), "W1");
    m.undo().unwrap();
    assert!(m.door_window_type(o).unwrap().is_none());
    assert_eq!(m.mark(crate::TagHost::Opening(o)).unwrap(), "");
    let n: i64 = m.sql().query_row("SELECT count(*) FROM elem_type WHERE kind='window'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "the new type row goes with the undo");
    assert_eq!(m.opening_mark_prefix(o).unwrap(), "W");
    assert!(m.type_openings(&[(o, lib("door", "interior", "D"))]).is_err(), "a door type on a window");
}

#[test]
fn opening_etype_change_type_writes_both_places() {
    let (mut m, w) = model();
    let f = m.load_family(&window(WindowKind::Casement)).unwrap();
    let t1 = m.comp_type_id(f, "1200 x 1400").unwrap().unwrap();
    let t2 = m.comp_type_id(f, "1800 x 1500").unwrap().unwrap();
    let (o, _) = m.add_opening_component(w, t1, 3.0, Swing::default()).unwrap();
    let agree = |m: &Model, ct: i64| {
        let comp: String = m.sql().query_row("SELECT name FROM comp_type WHERE id=?1", [ct], |r| r.get(0)).unwrap();
        assert_eq!(m.opening_type(o).unwrap(), Some(ct), "fill type");
        assert_eq!(m.door_window_type(o).unwrap().unwrap().name, comp, "row type agrees with the fill");
    };
    agree(&m, t1);
    m.set_opening_component_type(o, t2).unwrap();
    agree(&m, t2);
    m.undo().unwrap();
    agree(&m, t1);
}

#[test]
fn opening_etype_golden_file_opens_untyped() {
    let d = dir("golden");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/golden/house_1.7.0.ddc.z");
    let bytes = miniz_oxide::inflate::decompress_to_vec_zlib(&std::fs::read(src).unwrap()).unwrap();
    let p = d.join("house.ddc");
    std::fs::write(&p, bytes).unwrap();
    let mut m = Model::open(p.to_str().unwrap()).unwrap();
    let rows: Vec<(i64, Option<i64>)> = {
        let mut st = m.sql().prepare("SELECT id, etype FROM opening ORDER BY id").unwrap();
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
        v
    };
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r.1.is_none()), "old openings stay untyped: {rows:?}");
    let o = rows[0].0;
    let kind: String = m.sql().query_row("SELECT kind FROM opening WHERE id=?1", [o], |r| r.get(0)).unwrap();
    if kind == "door" || kind == "window" {
        m.type_openings(&[(o, lib(&kind, "later", ""))]).unwrap();
        assert_eq!(m.door_window_type(o).unwrap().unwrap().name, "later");
    }
}
