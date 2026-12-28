// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Whole user journeys through the editor's commands. After every step: nothing orphaned,
//! stored quantities equal a full recompute, openings inside their wall, no error message.

use crate::e2e_common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ddc_app::editor::{Editor, OpFn, Sel};
use ddc_app::opening_tool::OpeningType;
use ddc_app::sheet_view::{drawing_set_now, schedule_table};
use ddc_app::status::Severity;
use ddc_app::wall_tool::Event;
use ddc_geom::v2;
use ddc_io::ifc::{export_ifc, import_ifc_path, validate_ifc};
use ddc_io::sheets::{export_sheets_pdf, Ctx, LengthUnits, Table};
use ddc_model::{
    DimKind, DimRef, DimSpec, Error, LayerSpec, Model, RoofKind, RoofSpec, RoomSpec, SlabSpec,
    StairSpec, Target, WallSpec,
};
use ddc_ui::{Catalog, Lang};
use e2e_common::{assert_clean, assert_same, count, dump_data, temp_file, TableRows};

const RING: [(f64, f64); 4] = [(0.0, 0.0), (10.0, 0.0), (10.0, 6.0), (0.0, 6.0)];

fn scratch(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let p = temp_file(&format!("wf_{}_{name}", N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_file(&p);
    p
}

fn op(ed: &mut Editor, f: impl Fn(&mut Model) -> Result<(), Error> + Send + Sync + 'static) {
    ed.run_op(OpFn(Arc::new(f))).unwrap();
}

fn ids(m: &Model, sql: &str) -> Vec<i64> {
    let mut st = m.sql().prepare(sql).unwrap();
    st.query_map([], |r| r.get(0)).unwrap().map(|x| x.unwrap()).collect()
}

fn number(m: &Model, sql: &str) -> f64 {
    m.sql().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Rows of every stored quantity table, figures to six decimals.
fn quantities(m: &Model) -> Vec<TableRows> {
    use rusqlite::types::Value;
    let tables = e2e_common::tables(m);
    let mut out = vec![];
    for t in tables.into_iter().filter(|t| t.ends_with("_qty")) {
        let mut st = m.sql().prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let n = st.column_count();
        let mut rows = st.query([]).unwrap();
        let mut v = vec![];
        while let Some(r) = rows.next().unwrap() {
            let cell = |i: usize| match r.get::<_, Value>(i).unwrap() {
                Value::Real(x) => format!("{:.6}", x + 0.0),
                x => format!("{x:?}"),
            };
            v.push((0..n).map(cell).collect::<Vec<_>>().join("|"));
        }
        v.sort();
        out.push((t, v));
    }
    out
}

fn truths(ed: &mut Editor, ctx: &str) {
    if let Some((Severity::Error | Severity::Refusal, text)) = &ed.status_sev {
        panic!("{ctx}: message {text}");
    }
    assert_clean(&ed.model, ctx);

    for wall in ids(&ed.model, "SELECT id FROM wall") {
        let len = ed.model.wall_length(wall).unwrap();
        let outside = number(
            &ed.model,
            &format!(
                "SELECT CAST(count(*) AS REAL) FROM opening o JOIN wall w ON w.id=o.wall \
                 WHERE w.id={wall} AND (o.along < -1e-6 OR o.along + o.width > {len} + 1e-6 \
                 OR o.sill < -1e-6 OR o.sill + o.height > w.height + 1e-6)"
            ),
        );
        assert_eq!(outside, 0.0, "{ctx}: opening outside wall {wall}");
    }

    let copy = scratch("recalc.ddc");
    ed.model.snapshot_to(&copy).unwrap();
    let mut full = Model::open(copy.to_str().unwrap()).unwrap();
    full.recalculate().unwrap();
    assert_same(&quantities(&ed.model), &quantities(&full), &format!("{ctx}: quantities"));
}

/// Places a door or window with the opening tool; its id.
fn place(ed: &mut Editor, ty: OpeningType, at: (f64, f64)) -> i64 {
    let before = count(&ed.model, "opening");
    ed.start_opening(ty);
    ed.handle(Event::Click(v2(at.0, at.1)));
    assert_eq!(count(&ed.model, "opening"), before + 1, "no opening at {at:?}: {:?}", ed.status);
    number(&ed.model, "SELECT CAST(max(id) AS REAL) FROM opening") as i64
}

struct House {
    levels: Vec<i64>,
    partitions: Vec<i64>,
    doors: Vec<(i64, i64)>,
    windows: Vec<(i64, i64)>,
}

/// Three storeys: walls, doors, windows, floors, two stairs, a roof, rooms, dimensions.
fn house(ed: &mut Editor) -> House {
    let mut levels = vec![ed.level];
    for (name, z) in [("Second", 3.0), ("Third", 6.0)] {
        levels.push(ed.add_level(name, z).expect("level"));
        truths(ed, "add level");
    }
    op(ed, |m| {
        let layer = |material: &str, thickness| LayerSpec { material: material.into(), thickness };
        m.add_wall_type("Partition", &[layer("gypsum", 0.1)])?;
        m.add_slab_type("Floor", &[layer("concrete", 0.2)])?;
        Ok(())
    });
    let outer = ed.types[0].id;
    let inner = number(&ed.model, "SELECT CAST(id AS REAL) FROM wall_type WHERE name='Partition'") as i64;
    let floor = number(&ed.model, "SELECT CAST(id AS REAL) FROM slab_type WHERE name='Floor'") as i64;
    let mut h = House { levels: levels.clone(), partitions: vec![], doors: vec![], windows: vec![] };

    for (k, &level) in levels.iter().enumerate() {
        ed.set_level(level);
        op(ed, move |m| {
            let wall = |a, b, wall_type| WallSpec {
                a,
                b,
                level,
                base_offset: 0.0,
                height: 3.0,
                wall_type,
                offset0: None,
            };
            let mut all: Vec<WallSpec> =
                (0..4).map(|i| wall(RING[i], RING[(i + 1) % 4], outer)).collect();
            all.push(wall((7.0, 0.0), (7.0, 6.0), inner));
            m.add_walls(&all)?;
            Ok(())
        });
        truths(ed, "walls");
        h.partitions.push(number(&ed.model, "SELECT CAST(max(id) AS REAL) FROM wall") as i64);
        h.doors.push((level, place(ed, OpeningType::door(), (2.0, 0.0))));
        h.doors.push((level, place(ed, OpeningType::door(), (7.0, 3.0))));
        h.windows.push((level, place(ed, OpeningType::window(), (3.0, 6.0))));
        h.windows.push((level, place(ed, OpeningType::window(), (10.0, 3.0))));
        truths(ed, "openings");
        op(ed, move |m| {
            m.add_slab(&SlabSpec {
                level,
                slab_type: floor,
                offset: 0.0,
                outer: RING.to_vec(),
                holes: vec![],
            })?;
            Ok(())
        });
        truths(ed, "floor");
        op(ed, move |m| {
            for (i, (name, point)) in [("Living", (3.0, 2.0)), ("Study", (8.5, 3.0))].iter().enumerate() {
                m.add_room(&RoomSpec {
                    level,
                    name: (*name).into(),
                    number: format!("{}0{}", k + 1, i + 1),
                    point: *point,
                    height: 3.0,
                })?;
            }
            Ok(())
        });
        truths(ed, "rooms");
        let front = number(
            &ed.model,
            &format!("SELECT CAST(min(id) AS REAL) FROM wall WHERE level={level}"),
        ) as i64;
        op(ed, move |m| {
            m.add_dim(&DimSpec {
                level,
                kind: DimKind::Linear,
                refs: vec![
                    DimRef::AxisEnd { wall: front, end: 0 },
                    DimRef::AxisEnd { wall: front, end: 1 },
                ],
                dir: (0.0, 0.0),
                side: -1.0,
                offset: 1.0,
                tier: -1,
                auto: false,
            })?;
            Ok(())
        });
        truths(ed, "dimension");
    }
    for pair in levels.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        op(ed, move |m| {
            m.add_stair(&StairSpec::straight(a, b, (1.0, 4.6), 0.0))?;
            Ok(())
        });
        truths(ed, "stair");
    }
    let top = levels[2];
    op(ed, move |m| {
        m.add_roof(&RoofSpec {
            level: top,
            slab_type: floor,
            offset: 3.0,
            overhang: 0.4,
            fascia: 0.2,
            kind: RoofKind::Footprint {
                ring: RING.to_vec(),
                slopes: vec![Some(30.0), None, Some(30.0), None],
                mansard: None,
            },
        })?;
        Ok(())
    });
    truths(ed, "roof");
    h
}

fn new_editor() -> Editor {
    let mut ed = Editor::new_in_memory().unwrap();
    ed.reload().unwrap();
    ed
}

/// Save, close and open the project in a new editor.
fn reopen(ed: Editor, name: &str) -> Editor {
    let path = scratch(name);
    ed.model.save_project_to(&path, &mut |_, _| Ok(())).unwrap();
    let want = dump_data(&ed.model);
    let level = ed.level;
    drop(ed);
    let mut back = new_editor();
    back.model = Model::open(path.to_str().unwrap()).unwrap();
    back.level = level;
    back.reload().unwrap();
    assert_same(&dump_data(&back.model), &want, name);
    back
}

fn ifc_classes(text: &str) -> Vec<(&'static str, usize)> {
    [
        "IFCBUILDINGSTOREY",
        "IFCWALL",
        "IFCDOOR",
        "IFCWINDOW",
        "IFCSLAB",
        "IFCSTAIR",
        "IFCROOF",
        "IFCSPACE",
    ]
    .into_iter()
    .map(|class| {
        let (a, b) = (format!("={class}("), format!("={class}STANDARDCASE("));
        (class, text.lines().filter(|l| l.contains(&a) || l.contains(&b)).count())
    })
    .collect()
}

const WALL_VOLUME: &str = "SELECT coalesce(sum(volume), 0.0) FROM wall_qty";

#[test]
fn a_three_storey_house_goes_to_sheets_pdf_ifc_and_back_from_disk() {
    let mut ed = new_editor();
    house(&mut ed);

    let sheets = drawing_set_now(&mut ed, Lang::En).expect("drawing set");
    assert!(!sheets.is_empty());
    truths(&mut ed, "drawing set");
    for (key, sql) in [
        ("doors", "SELECT count(*) FROM opening WHERE kind='door'"),
        ("windows", "SELECT count(*) FROM opening WHERE kind='window'"),
        ("rooms", "SELECT count(*) FROM room"),
        ("walls~all", "SELECT count(*) FROM wall"),
        ("slabs~all", "SELECT count(*) FROM slab"),
    ] {
        let table = schedule_table(&ed, key).unwrap_or_else(|| panic!("no schedule {key}"));
        let want: i64 = ed.model.sql().query_row(sql, [], |r| r.get(0)).unwrap();
        assert_eq!(table.rows.len() as i64, want, "schedule {key}");
    }

    let cat = Catalog::new(Lang::En);
    let text = |k: &str| cat.tf(k, &[]);
    let sched = |k: &str| -> Option<Table> { schedule_table(&ed, k) };
    let ctx = Ctx {
        units: LengthUnits::Metric,
        schedules: &sched,
        index: None,
        paper: None,
        text: &text,
        refs: None,
    };
    let pdf = export_sheets_pdf(&ed.model, &sheets, &ctx).unwrap();
    let pdf = ddc_io::pdf::import::PdfFile::parse(&pdf).unwrap();
    assert_eq!(pdf.page_count(), sheets.len(), "a page a sheet");
    for (i, &id) in sheets.iter().enumerate() {
        let number = ed.model.sheet(id).unwrap().number;
        let page = pdf.page(i).unwrap();
        assert!(page.texts.iter().any(|t| t.string.contains(&number)), "page {i}: no {number}");
    }

    let out = export_ifc(&ed.model).unwrap();
    let report = validate_ifc(out.as_bytes());
    assert!(report.is_clean(), "{}", report.brief(20));
    let ifc = scratch("house.ifc");
    std::fs::write(&ifc, &out).unwrap();
    let mut back = new_editor();
    back.model = Model::open(":memory:").unwrap();
    op(&mut back, move |m| {
        import_ifc_path(m, &ifc).map_err(|e| Error::Invalid(e.to_string()))?;
        Ok(())
    });
    assert_clean(&back.model, "IFC import");
    let again = export_ifc(&back.model).unwrap();
    assert_eq!(ifc_classes(&again), ifc_classes(&out), "IFC out, in and out again");
    let (a, b) = (number(&ed.model, WALL_VOLUME), number(&back.model, WALL_VOLUME));
    assert!((a - b).abs() <= 0.02 * a, "wall volume {a} became {b}");

    let mut ed = reopen(ed, "house.ddc");
    truths(&mut ed, "reopened");
    assert_eq!(export_ifc(&ed.model).unwrap().lines().count(), out.lines().count(), "IFC after reopen");
}

/// One user step, checked and remembered.
fn step(ed: &mut Editor, states: &mut Vec<Vec<TableRows>>, name: &str, f: impl FnOnce(&mut Editor)) {
    f(ed);
    truths(ed, name);
    states.push(dump_data(&ed.model));
}

#[test]
fn change_after_change_then_undo_to_the_start_and_redo_to_the_end() {
    let mut ed = new_editor();
    let h = house(&mut ed);
    let mut states = vec![dump_data(&ed.model)];
    let s = &mut states;

    for (k, &wall) in h.partitions.iter().enumerate() {
        step(&mut ed, s, "move wall", |ed| {
            ed.set_level(h.levels[k]);
            op(ed, move |m| m.move_elements(&[Target::Wall(wall)], (0.5, 0.0)));
        });
    }
    let outer = ed.types[0].id;
    let partition = h.partitions[0];
    step(&mut ed, s, "change wall type", |ed| {
        op(ed, move |m| m.set_wall_type(partition, outer));
    });
    for &(level, id) in h.windows.iter().chain(&h.doors) {
        for hand in [true, false] {
            step(&mut ed, s, "flip", |ed| {
                ed.set_level(level);
                ed.selection = vec![Sel::Opening(id)];
                assert_eq!(ddc_app::grips_opening::flip_selected(ed, hand), 1, "{:?}", ed.status);
            });
        }
    }
    let (level, window) = h.windows[0];
    step(&mut ed, s, "delete window", |ed| {
        ed.set_level(level);
        ed.selection = vec![Sel::Opening(window)];
        ed.delete_selection();
    });
    assert_eq!(count(&ed.model, "opening"), 11);

    let mut mezz = 0;
    step(&mut ed, s, "add a level", |ed| mezz = ed.add_level("Mezzanine", 4.5).expect("level"));
    let inner = number(&ed.model, "SELECT CAST(id AS REAL) FROM wall_type WHERE name='Partition'") as i64;
    step(&mut ed, s, "wall on it", |ed| {
        op(ed, move |m| {
            m.add_wall(&WallSpec {
                a: (2.0, 1.0),
                b: (5.0, 1.0),
                level: mezz,
                base_offset: 0.0,
                height: 1.1,
                wall_type: inner,
                offset0: None,
            })?;
            Ok(())
        });
    });

    // an occupied level is not deleted outright: the program asks, and nothing changes
    let full = dump_data(&ed.model);
    assert!(!ed.delete_level(mezz));
    assert_same(&dump_data(&ed.model), &full, "refused level delete");
    ddc_app::level_ask::clear();
    ed.status_sev = None;

    let second = h.levels[1];
    step(&mut ed, s, "move contents and delete the level", |ed| {
        assert!(ddc_app::level_ask::move_and_delete(false, ed, mezz, second), "{:?}", ed.status);
    });

    let n = states.len() - 1;
    for i in (0..n).rev() {
        ed.undo();
        assert_same(&dump_data(&ed.model), &states[i], &format!("undo to state {i} of {n}"));
        truths(&mut ed, "undo");
    }
    for (i, want) in states.iter().enumerate().skip(1) {
        ed.redo();
        assert_same(&dump_data(&ed.model), want, &format!("redo to state {i} of {n}"));
        truths(&mut ed, "redo");
    }
    // the undo stack is the session's; what must survive closing is the model
    reopen(ed, "changed.ddc");
}
