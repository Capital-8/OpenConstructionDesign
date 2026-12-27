// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A door the changed file makes a window keeps no door type given here.

use ddc_io::ifc::{export_ifc, import_ifc};
use ddc_model::{DoorWindowTypeSpec, LayerSpec, Model, OpeningSpec, WallSpec};

#[test]
fn a_door_made_a_window_by_the_file_keeps_no_door_type() {
    let mut p = Model::open(":memory:").unwrap();
    let level = p.add_level("L1", 0.0).unwrap();
    let wall_type = p.add_wall_type("W", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
    let wall = p
        .add_wall(&WallSpec { a: (0.0, 0.0), b: (8.0, 0.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None })
        .unwrap();
    p.add_opening(wall, &OpeningSpec { along: 1.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() }).unwrap();
    let door = export_ifc(&p).unwrap();
    p.sql().execute("UPDATE opening SET kind='window', etype=NULL", []).unwrap();
    let window = export_ifc(&p).unwrap();

    let mut m = Model::open(":memory:").unwrap();
    import_ifc(&mut m, door.as_bytes()).unwrap();
    let id: i64 = m.sql().query_row("SELECT id FROM opening", [], |r| r.get(0)).unwrap();
    let spec = DoorWindowTypeSpec { kind: "door".into(), name: "Mine".into(), material: None, prefix: None };
    let (mine, _) = ddc_model::put_door_window_type(m.sql(), &spec).unwrap();
    ddc_model::put_door_window_type_of(m.sql(), id, Some(mine)).unwrap();

    let row = |m: &Model| -> (String, Option<String>, Option<String>) {
        m.sql()
            .query_row("SELECT o.kind, t.kind, t.name FROM opening o LEFT JOIN elem_type t ON t.id=o.etype WHERE o.id=?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap()
    };
    import_ifc(&mut m, window.as_bytes()).unwrap();
    let (kind, of, _) = row(&m);
    assert_eq!(kind, "window");
    assert_ne!(of.as_deref(), Some("door"));
    m.undo().unwrap();
    assert_eq!(row(&m), ("door".into(), Some("door".into()), Some("Mine".into())), "one undo takes the re-read back");
}
