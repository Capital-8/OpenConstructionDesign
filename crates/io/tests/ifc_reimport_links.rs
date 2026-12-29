// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Reading the same file again keeps what was changed here: the component that fills an opening,
//! and the system and flow of a connected port.

use ddc_geom::component::gen::{window, WindowKind};
use ddc_io::ifc::{commit_plan_with, export_ifc, import_ifc, plan_bytes};
use ddc_model::source::Policy;
use ddc_model::{
    CompHost, CompSpec, LayerSpec, Model, PipeMaterial, RunSpec, Swing, SystemKind, WallSpec,
};

fn one<T: rusqlite::types::FromSql>(m: &Model, sql: &str) -> T {
    m.sql().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn read(m: &mut Model, text: &str) {
    import_ifc(m, text.as_bytes()).unwrap();
}

#[test]
fn another_component_put_into_an_opening_stays_there() {
    let mut p = Model::open(":memory:").unwrap();
    let level = p.add_level("L1", 0.0).unwrap();
    let wall_type = p.add_wall_type("W", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
    let wall = p
        .add_wall(&WallSpec { a: (0.0, 0.0), b: (8.0, 0.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None })
        .unwrap();
    let family = p.load_family(&window(WindowKind::Fixed)).unwrap();
    let ctype = p.comp_types(family).unwrap()[0].0;
    p.add_opening_component(wall, ctype, 2.0, Swing::default()).unwrap();
    let file = export_ifc(&p).unwrap();

    let mut m = Model::open(":memory:").unwrap();
    read(&mut m, &file);
    let opening: i64 = one(&m, "SELECT opening FROM opening_comp");
    let theirs: i64 = one(&m, "SELECT comp FROM opening_comp");
    let (level, wall, ctype): (i64, i64, i64) =
        (one(&m, "SELECT level FROM comp"), one(&m, "SELECT host_wall FROM comp"), one(&m, "SELECT ctype FROM comp"));
    let mut spec = CompSpec::at(level, ctype, 2.0, 0.0);
    spec.host = CompHost::Wall(wall);
    let mine = m.add_component(&spec).unwrap();
    m.sql().execute("UPDATE opening_comp SET comp=?2 WHERE opening=?1", [opening, mine]).unwrap();

    let link = "SELECT group_concat(opening || ':' || comp) FROM opening_comp";
    read(&mut m, &file);
    assert_eq!(one::<String>(&m, link), format!("{opening}:{mine}"), "read again");
    // the same with the component of the file deleted here
    m.sql().execute("DELETE FROM comp WHERE id=?1", [theirs]).unwrap();
    read(&mut m, &file);
    assert_eq!(one::<String>(&m, link), format!("{opening}:{mine}"), "read again after the delete");
}

#[test]
fn a_deleted_fill_with_no_base_comes_back_in_its_opening() {
    let mut p = Model::open(":memory:").unwrap();
    let level = p.add_level("L1", 0.0).unwrap();
    let wall_type = p.add_wall_type("W", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
    let wall = p
        .add_wall(&WallSpec { a: (0.0, 0.0), b: (8.0, 0.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None })
        .unwrap();
    let family = p.load_family(&window(WindowKind::Fixed)).unwrap();
    let ctype = p.comp_types(family).unwrap()[0].0;
    p.add_opening_component(wall, ctype, 2.0, Swing::default()).unwrap();
    let file = export_ifc(&p).unwrap();

    let mut m = Model::open(":memory:").unwrap();
    read(&mut m, &file);
    m.sql().execute_batch("DELETE FROM opening_comp; DELETE FROM comp; DELETE FROM src_base WHERE kind='comp';").unwrap();
    read(&mut m, &file);
    let linked: i64 = one(&m, "SELECT COUNT(*) FROM opening_comp l JOIN comp c ON c.id=l.comp");
    assert_eq!(linked, 1);
}

#[test]
fn a_port_moved_or_disconnected_here_stays_so() {
    let mut p = Model::open(":memory:").unwrap();
    let level = p.add_level("L1", 0.0).unwrap();
    let family = p.load_library_family("Sink").unwrap();
    let ctype = p.comp_types(family).unwrap()[0].0;
    let sink = p.add_component(&CompSpec::at(level, ctype, 2.0, 1.0)).unwrap();
    let san = p.add_mep_system("SAN", SystemKind::Sanitary).unwrap();
    let main = RunSpec::pipe(san, level, PipeMaterial::Pvc, 100, vec![(0.0, 0.0, 0.1), (6.0, 0.0, 0.1)]).unwrap();
    p.add_mep_run(&main).unwrap();
    p.mep_connect(sink, "Waste", san).unwrap();
    p.mep_set_port_flow(sink, "Waste", Some(0.5)).unwrap();
    let file = export_ifc(&p).unwrap();

    let mut m = Model::open(":memory:").unwrap();
    read(&mut m, &file);
    let port = |m: &Model| -> (Option<String>, Option<f64>) {
        m.sql()
            .query_row(
                "SELECT s.name, p.flow FROM mep_port p LEFT JOIN mep_system s ON s.id=p.system WHERE p.connector='Waste'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    assert_eq!(port(&m), (Some("SAN".into()), Some(0.5)), "the file states the port");

    let other = m.add_mep_system("SAN-2", SystemKind::Sanitary).unwrap();
    m.sql().execute("UPDATE mep_port SET system=?1, flow=0.8", [other]).unwrap();
    read(&mut m, &file);
    assert_eq!(port(&m), (Some("SAN-2".into()), Some(0.8)), "moved here");

    // a new flow in the file is taken, the system moved here stays
    p.mep_set_port_flow(sink, "Waste", Some(1.2)).unwrap();
    read(&mut m, &export_ifc(&p).unwrap());
    assert_eq!(port(&m), (Some("SAN-2".into()), Some(1.2)), "the flow of the file");

    m.sql().execute("UPDATE mep_port SET system=NULL", []).unwrap();
    read(&mut m, &export_ifc(&p).unwrap());
    assert_eq!(port(&m), (None, Some(1.2)), "disconnected here");
}

#[test]
fn an_updated_file_says_what_it_added_and_removed() {
    let mut p = Model::open(":memory:").unwrap();
    let level = p.add_level("L1", 0.0).unwrap();
    let wall_type = p.add_wall_type("W", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
    let wall = |p: &mut Model, y: f64| {
        p.add_wall(&WallSpec { a: (0.0, y), b: (8.0, y), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None })
            .unwrap()
    };
    // not the last row: a new one would take its id and, written here by SQL alone, its GlobalId
    let gone = wall(&mut p, 0.0);
    wall(&mut p, 4.0);
    wall(&mut p, 8.0);
    let first = export_ifc(&p).unwrap();
    p.sql().execute("DELETE FROM wall WHERE id=?1", [gone]).unwrap();
    wall(&mut p, 12.0);
    wall(&mut p, 16.0);
    let second = export_ifc(&p).unwrap();

    let mut m = Model::open(":memory:").unwrap();
    let r = import_ifc(&mut m, first.as_bytes()).unwrap();
    assert!(!r.changes().iter().any(|l| l.contains("in the file were added")), "{:?}", r.changes());
    let plan = plan_bytes(second.as_bytes()).unwrap();
    let r = commit_plan_with(&mut m, &plan, Policy { delete_removed: true, allow_mass_change: false }).unwrap();
    assert_eq!(one::<i64>(&m, "SELECT COUNT(*) FROM wall"), 4);
    let said = r.changes();
    for line in ["2 elements new in the file were added", "1 elements the file no longer has were removed"] {
        assert!(said.iter().any(|l| l == line), "{line}: {said:?}");
    }
}

#[test]
fn the_projects_own_export_read_back_into_it_is_said() {
    let mut p = Model::open(":memory:").unwrap();
    let level = p.add_level("L1", 0.0).unwrap();
    let wall_type = p.add_wall_type("W", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
    for y in [0.0, 4.0] {
        p.add_wall(&WallSpec { a: (0.0, y), b: (8.0, y), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None })
            .unwrap();
    }
    let file = export_ifc(&p).unwrap();
    let mut other = Model::open(":memory:").unwrap();
    let r = import_ifc(&mut other, file.as_bytes()).unwrap();
    assert!(!r.warnings.iter().any(|w| w.contains("now in it twice")), "{:?}", r.warnings);

    let r = import_ifc(&mut p, file.as_bytes()).unwrap();
    assert_eq!(one::<i64>(&p, "SELECT COUNT(*) FROM wall"), 4);
    assert!(r.warnings.iter().any(|w| w.starts_with("2 elements of this file were exported from this project")), "{:?}", r.warnings);
}
