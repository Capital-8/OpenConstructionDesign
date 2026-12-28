// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Run-only: import and save-into-source of one 100k-wall project by two builds, to compare
//! the result, time and peak memory. Each step is a process of its own (tools/mem_compare.sh).

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use ddc_gen::project::{build_project, parse_spec};
use ddc_io::bridge::{self, RunOptions};
use ddc_io::ifc::patch::{base_rebase, check_patched, current_hash, patch_file};
use ddc_io::ifc::{import_ifc_file, import_ifc_path_as, plan_file, StepFile};
use ddc_io::job::Progress;
use ddc_model::source::SqlValue;
use ddc_model::{LayerSpec, Model, OpeningSpec, RoomSpec, Swing, Target, WallSpec};

fn n() -> usize {
    std::env::var("CMP_N").map_or(100_000, |v| v.parse().unwrap())
}
const SAMPLE: &str = env!("CARGO_BIN_EXE_ddc-bridge-sample");
const SHARED_MATERIAL_REL: u32 = 56;
const SHARED_CONTAINMENT_REL: u32 = 57;
const FIRST: u32 = 1000;
const BLOCK: u32 = 20;
const WALL_AT: u32 = 9;
const MARK_AT: u32 = 10;
const COMMENTS_AT: u32 = 11;
const PSET_AT: u32 = 12;
const REL_AT: u32 = 13;

fn base(i: usize) -> u32 {
    FIRST + BLOCK * i as u32
}

fn guid(k: usize) -> String {
    format!("{:022}", 10_000_000 + k)
}

fn wall_guid(i: usize) -> String {
    guid(3 * i)
}

/// What the edits do, by wall index: the same rules at every size.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fate {
    Mark,
    Comments,
    Moved,
    Deleted,
    Untouched,
}

fn fate(i: usize) -> Fate {
    match (i % 20, i % 40, i % 100) {
        (0, _, _) => Fate::Mark,
        (10, _, _) => Fate::Comments,
        (_, 5, _) => Fate::Moved,
        (_, _, 7) => Fate::Deleted,
        _ => Fate::Untouched,
    }
}

/// IFC4 in millimetres: `n` walls along +Y, each with its own geometry, a property set `Own`
/// with `Mark` and `Comments`, and its own relation; the layer usage and the containment are
/// shared by all of them.
fn big_ifc(n: usize) -> String {
    let mut t = String::with_capacity(n * 1700 + 4096);
    t.push_str(
        "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('ViewDefinition [CoordinationView]'),'2;1');
FILE_NAME('big.ifc','2020-01-01T00:00:00',(''),(''),'','','');
FILE_SCHEMA(('IFC4'));
ENDSEC;
DATA;
#1=IFCSIUNIT(*,.LENGTHUNIT.,.MILLI.,.METRE.);
#2=IFCUNITASSIGNMENT((#1));
#3=IFCPROJECT('0000000000000000000001',#4,'P',$,$,$,$,(#7),#2);
#4=IFCOWNERHISTORY(#5,#6,$,.ADDED.,$,$,$,0);
#5=IFCPERSONANDORGANIZATION(#8,#9,$);
#6=IFCAPPLICATION(#9,'1','a','a');
#8=IFCPERSON($,$,'a',$,$,$,$,$);
#9=IFCORGANIZATION($,'o',$,$,$);
#10=IFCCARTESIANPOINT((0.,0.,0.));
#11=IFCAXIS2PLACEMENT3D(#10,$,$);
#7=IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-5,#11,$);
#17=IFCGEOMETRICREPRESENTATIONSUBCONTEXT('Body','Model',*,*,*,*,#7,$,.MODEL_VIEW.,$);
#18=IFCGEOMETRICREPRESENTATIONSUBCONTEXT('Axis','Model',*,*,*,*,#7,$,.MODEL_VIEW.,$);
#12=IFCLOCALPLACEMENT($,#11);
#13=IFCCARTESIANPOINT((0.,0.,3000.));
#14=IFCAXIS2PLACEMENT3D(#13,$,$);
#15=IFCLOCALPLACEMENT(#12,#14);
#16=IFCBUILDINGSTOREY('0000000000000000000002',#4,'L1',$,$,#15,$,$,.ELEMENT.,3000.);
#21=IFCDIRECTION((0.,0.,1.));
#22=IFCDIRECTION((0.,1.,0.));
#30=IFCCARTESIANPOINT((0.,0.));
#31=IFCCARTESIANPOINT((4000.,0.));
#34=IFCCARTESIANPOINT((2000.,0.));
#35=IFCAXIS2PLACEMENT2D(#34,$);
#37=IFCAXIS2PLACEMENT3D(#10,$,$);
#50=IFCMATERIAL('Brick');
#52=IFCMATERIALLAYER(#50,250.,$);
#54=IFCMATERIALLAYERSET((#52),'Ext 250');
#55=IFCMATERIALLAYERSETUSAGE(#54,.AXIS2.,.POSITIVE.,-125.);
",
    );
    let mut walls = String::with_capacity(n * 8);
    for i in 0..n {
        let b = base(i);
        let (x, y) = (6000 * (i % 200), 6000 * (i / 200));
        let (g, gs, gr) = (guid(3 * i), guid(3 * i + 1), guid(3 * i + 2));
        let _ = write!(
            t,
            "#{p}=IFCCARTESIANPOINT(({x}.,{y}.,0.));
#{a}=IFCAXIS2PLACEMENT3D(#{p},#21,#22);
#{lp}=IFCLOCALPLACEMENT(#15,#{a});
#{pl}=IFCPOLYLINE((#30,#31));
#{ar}=IFCSHAPEREPRESENTATION(#18,'Axis','Curve2D',(#{pl}));
#{pr}=IFCRECTANGLEPROFILEDEF(.AREA.,$,#35,4000.,250.);
#{so}=IFCEXTRUDEDAREASOLID(#{pr},#37,#21,2800.);
#{br}=IFCSHAPEREPRESENTATION(#17,'Body','SweptSolid',(#{so}));
#{pd}=IFCPRODUCTDEFINITIONSHAPE($,$,(#{ar},#{br}));
#{w}=IFCWALLSTANDARDCASE('{g}',#4,'W{i}',$,$,#{lp},#{pd},$,$);
#{mk}=IFCPROPERTYSINGLEVALUE('Mark',$,IFCLABEL('M{i}'),$);
#{cm}=IFCPROPERTYSINGLEVALUE('Comments',$,IFCLABEL('C{i}'),$);
#{ps}=IFCPROPERTYSET('{gs}',#4,'Own',$,(#{mk},#{cm}));
#{rl}=IFCRELDEFINESBYPROPERTIES('{gr}',#4,$,$,(#{w}),#{ps});
",
            p = b,
            a = b + 1,
            lp = b + 2,
            pl = b + 3,
            ar = b + 4,
            pr = b + 5,
            so = b + 6,
            br = b + 7,
            pd = b + 8,
            w = b + WALL_AT,
            mk = b + MARK_AT,
            cm = b + COMMENTS_AT,
            ps = b + PSET_AT,
            rl = b + REL_AT,
        );
        if i > 0 {
            walls.push(',');
        }
        let _ = write!(walls, "#{}", b + WALL_AT);
    }
    let _ = write!(
        t,
        "#{SHARED_MATERIAL_REL}=IFCRELASSOCIATESMATERIAL('0000000000000000000004',#4,$,$,({walls}),#55);
#{SHARED_CONTAINMENT_REL}=IFCRELCONTAINEDINSPATIALSTRUCTURE('0000000000000000000005',#4,$,$,({walls}),#16);
ENDSEC;
END-ISO-10303-21;
"
    );
    t
}

/// Marks, comments, moves, deletes and new walls on the imported model.
/// `mode` "prop" changes one value of one wall, "move" moves one wall.
fn edit(m: &mut Model, mode: &str) {
    let n = n();
    let key = m.sources().unwrap().remove(0).source;
    let (mut moves, mut deletes) = (vec![], 0);
    for i in 0..n {
        let f = fate(i);
        let wanted = match mode {
            "prop" => i == 0,
            "move" => i == 5,
            _ => (i / 200) % 10 == 0,
        };
        if f == Fate::Untouched || !wanted {
            continue;
        }
        let (kind, id) = m.element_by_guid(&key, &wall_guid(i)).unwrap().unwrap();
        match f {
            Fate::Mark => m
                .set_source_prop(
                    &kind,
                    id,
                    "Own.Mark",
                    SqlValue::Text(format!("Марка {i}")),
                    "",
                )
                .unwrap(),
            Fate::Comments => m
                .set_source_prop(
                    &kind,
                    id,
                    "Own.Comments",
                    SqlValue::Text(format!("墙 {i}")),
                    "",
                )
                .unwrap(),
            Fate::Moved => moves.push(Target::Wall(id)),
            Fate::Deleted => {
                m.delete_wall(id).unwrap();
                deletes += 1;
            }
            Fate::Untouched => {}
        }
    }
    if !moves.is_empty() {
        m.move_elements(&moves, (1.0, 0.5)).unwrap();
    }
    if mode != "many" {
        return;
    }
    assert!(deletes > 0);
    let level: i64 = m
        .sql()
        .query_row("SELECT id FROM level", [], |r| r.get(0))
        .unwrap();
    let layer = LayerSpec {
        material: "concrete".into(),
        thickness: 0.2,
    };
    let t = m.add_wall_type("added", &[layer]).unwrap();
    for k in 0..n / 200 {
        let (ax, ay) = (-20.0, 6.0 * k as f64);
        m.add_wall(&WallSpec {
            a: (ax, ay),
            b: (ax + 4.0, ay),
            level,
            base_offset: 0.0,
            height: 2.5,
            wall_type: t,
            offset0: None,
        })
        .unwrap();
    }
}

fn fresh(path: &std::path::Path) -> Model {
    let _ = std::fs::remove_file(path);
    Model::open(path.to_str().unwrap()).unwrap()
}

/// `CMP_STEP` over the files of `CMP_DIR`; a model or file it leaves is named by `CMP_OUT`.
#[test]
#[ignore = "run by tools/mem_compare.sh"]
fn cmp_step() {
    let var = |n: &str| std::env::var(n).expect(n);
    let dir = PathBuf::from(var("CMP_DIR"));
    let (step, out) = (var("CMP_STEP"), PathBuf::from(var("CMP_OUT")));
    let src = dir.join("src.ifc");
    let mut t = Instant::now();
    match step.as_str() {
        "gen" => std::fs::write(&src, big_ifc(n())).unwrap(),
        "parse" => {
            let b = std::fs::read(&src).unwrap();
            drop(StepFile::parse_tolerant(&b).unwrap());
        }
        "plan" => drop(plan_file(&src, &Progress::new()).unwrap()),
        "import" | "zip" | "phase" => {
            let mut m = fresh(&out);
            t = Instant::now();
            match step.as_str() {
                "import" => drop(import_ifc_file(&mut m, &src).unwrap()),
                "zip" => drop(import_ifc_file(&mut m, &dir.join("src.ifczip")).unwrap()),
                _ => drop(import_ifc_path_as(&mut m, &src, "Existing").unwrap()),
            }
        }
        "bridge" => {
            let mut m = fresh(&out);
            let input = dir.join("src.ifc");
            let o = RunOptions {
                extra_args: vec!["--walls".into(), n().to_string()],
                ..Default::default()
            };
            t = Instant::now();
            let frames = bridge::collect(SAMPLE.as_ref(), &input, &o, &mut |_| {}).unwrap();
            bridge::import_frames(&mut m, &input, frames).unwrap();
        }
        "build" => build(&mut fresh(&out), &var("CMP_PROJECT")),
        // the rooms of every level, every bit of every number
        "rooms" => {
            let m = Model::open(dir.join("edited.run.ddc").to_str().unwrap()).unwrap();
            let levels: Vec<i64> = m.level_list().unwrap().iter().map(|l| l.0).collect();
            t = Instant::now();
            let all = m.wall_regions_many(&levels).unwrap();
            println!("CMP arranged secs={:.3}", t.elapsed().as_secs_f64());
            let (mut text, mut rooms, mut holes, mut area) = (String::new(), 0, 0, 0.0);
            for (level, regions) in levels.iter().zip(&all) {
                for r in regions {
                    rooms += 1;
                    holes += r.holes.len();
                    area += r.area;
                    let (o, h) = (&r.outer, &r.holes);
                    writeln!(text, "{level} {:?} {:?} {o:?} {h:?}", r.area, r.perimeter).unwrap();
                }
            }
            println!("CMP rooms={rooms} holes={holes} area={area:.2}");
            std::fs::write(&out, text).unwrap();
        }
        "connected" => connected(&mut fresh(&out), &var("CMP_PROJECT"), n()),
        // the same edits on the same file, then every bit of the wall and room figures
        "ops" => {
            let mut m = Model::open(dir.join("edited.run.ddc").to_str().unwrap()).unwrap();
            // figures of another version are renewed first, out of the timings
            m.add_level("Attic", 900.0).unwrap();
            t = Instant::now();
            ops(&mut m);
            std::fs::write(&out, figures(&m)).unwrap();
        }
        "reads" => {
            let m = Model::open(dir.join("edited.run.ddc").to_str().unwrap()).unwrap();
            let mut text = lap("room-issues", || format!("{:?}\n", m.room_issues().unwrap()));
            text += &lap("wall-warnings", || format!("{:?}\n", m.wall_warnings().unwrap()));
            let count = lap("check-integrity", || m.check_integrity().unwrap().len());
            writeln!(text, "{count}").unwrap();
            text += &lap("schedule-csv", || ddc_io::table_csv::csv_full(&m).unwrap());
            let book = out.with_extension("xlsx");
            let _ = std::fs::remove_file(&book);
            lap("schedule-xlsx", || ddc_io::xlsx::export_xlsx(&m, &book).unwrap());
            std::fs::write(&out, text).unwrap();
        }
        "nudge" => {
            let mut m = Model::open(out.to_str().unwrap()).unwrap();
            let w = middle_wall(&m, 0);
            m.move_elements(&[Target::Wall(w)], (0.3, 0.0)).unwrap();
        }
        "edit" => {
            let mode = var("CMP_EDIT");
            edit(&mut Model::open(out.to_str().unwrap()).unwrap(), &mode)
        }
        // "save" is what the app does over the source file: hash, patch, read back, move the base
        "patch" | "save" => {
            let m = Model::open(dir.join("edited.run.ddc").to_str().unwrap()).unwrap();
            let key = m.sources().unwrap().remove(0).source;
            t = Instant::now();
            if step == "save" {
                assert!(current_hash(&m, &key, &src, None).is_some());
            }
            let p = patch_file(&m, &key, &src, &out, None).unwrap();
            println!("CMP patched secs={:.3}", t.elapsed().as_secs_f64());
            check_patched(
                &out,
                p.expect.as_ref().expect("the patch changes the file"),
                None,
            )
            .unwrap();
            if step == "save" {
                base_rebase(&m, &key, &p).unwrap();
            }
        }
        "perf-export" | "perf-patch" => {
            let m = Model::open(dir.join("edited.run.ddc").to_str().unwrap()).unwrap();
            // a project drawn here has no source file, and only the patch needs one
            let key = m.sources().unwrap().into_iter().next().map(|s| s.source);
            t = Instant::now();
            let ((), phases) = ddc_model::perf::scoped(|| {
                if step == "perf-export" {
                    ddc_io::ifc::export_ifc_file(&m, &out, "cmp.ifc", None).unwrap();
                } else {
                    patch_file(&m, key.as_ref().unwrap(), &src, &out, None).unwrap();
                }
            });
            for p in phases.iter().filter(|p| p.ms > 100.0) {
                println!("CMP perf {} ms={:.0} calls={}", p.name, p.ms, p.calls);
            }
        }
        other => panic!("{other}"),
    }
    println!("CMP step={step} secs={:.3}", t.elapsed().as_secs_f64());
}

/// A generated building with a courtyard, or `islands`: a grid of connected walls with a closed
/// ring standing in every second cell and another ring inside every fourth.
fn build(m: &mut Model, project: &str) {
    type Axis = ((f64, f64), (f64, f64), f64);
    let storeys: Vec<Vec<Axis>> = if project == "islands" {
        let (k, c) = (40, |i: usize| 8.0 * i as f64);
        let mut w: Vec<Axis> = vec![];
        for i in 0..k {
            for j in 0..=k {
                w.push(((c(i), c(j)), (c(i + 1), c(j)), 0.0));
                w.push(((c(j), c(i)), (c(j), c(i + 1)), 0.0));
            }
        }
        let mut ring = |x: f64, y: f64, r: f64| {
            let p = [
                (x - r, y - r),
                (x + r, y - r),
                (x + r, y + r),
                (x - r, y + r),
            ];
            w.extend((0..4).map(|i| (p[i], p[(i + 1) % 4], 0.0)));
        };
        for i in 0..k {
            for j in 0..k {
                if (i + j) % 2 == 0 {
                    ring(c(i) + 4.0, c(j) + 4.0, 2.5);
                }
                if i % 2 == 0 && j % 2 == 0 {
                    ring(c(i) + 4.0, c(j) + 4.0, 1.0);
                }
            }
        }
        vec![w]
    } else {
        let brief = serde_json::json!({"typology": project, "floors": if project == "school_campus" { 5 } else { 6 },
            "design": {"massing": "courtyard"}});
        let p = build_project(&parse_spec(&brief).unwrap()).unwrap();
        p.storeys
            .iter()
            .map(|s| s.layout.walls.iter().map(|w| (w.a, w.b, w.bulge)).collect())
            .collect()
    };
    let layer = LayerSpec {
        material: "Brick".into(),
        thickness: 0.2,
    };
    let wall_type = m.add_wall_type("W", &[layer]).unwrap();
    for (i, walls) in storeys.iter().enumerate() {
        let level = m.add_level(&format!("Storey {i}"), 3.2 * i as f64).unwrap();
        let specs: Vec<WallSpec> = walls
            .iter()
            .map(|&(a, b, _)| WallSpec {
                a,
                b,
                level,
                base_offset: 0.0,
                height: 3.0,
                wall_type,
                offset0: None,
            })
            .collect();
        let bulges: Vec<f64> = walls.iter().map(|w| w.2).collect();
        m.add_arc_walls(&specs, &bulges).unwrap();
    }
}

/// Runs `f` and prints its time and the phases above 20 ms inside it.
fn lap<R>(name: &str, f: impl FnOnce() -> R) -> R {
    let t = Instant::now();
    let (r, phases) = ddc_model::perf::scoped(f);
    println!("CMP op {name} secs={:.3}", t.elapsed().as_secs_f64());
    for p in phases.iter().filter(|p| p.ms > 20.0) {
        println!("CMP   {name} {} ms={:.0} calls={}", p.name, p.ms, p.calls);
    }
    r
}

/// The `skip`-th wall along Y nearest to the middle of the lowest storey.
fn middle_wall(m: &Model, skip: i64) -> i64 {
    m.sql()
        .query_row(
            "SELECT id FROM wall, (SELECT avg(ax) AS x, avg(ay) AS y FROM wall) \
             WHERE level=(SELECT id FROM level ORDER BY elevation, id LIMIT 1) AND abs(ax-bx)<1e-6 \
             ORDER BY round(abs(ax-x)+abs(ay-y), 3), id LIMIT 1 OFFSET ?1",
            [skip],
            |r| r.get(0),
        )
        .unwrap()
}

/// The edits a user waits for, one at a time.
fn ops(m: &mut Model) {
    for (name, skip) in [("move-wall", 0), ("move-wall-again", 40)] {
        let w = middle_wall(m, skip);
        lap(name, || m.move_elements(&[Target::Wall(w)], (0.3, 0.0)).unwrap());
    }
    lap("undo-move", || m.undo().unwrap());
    let (id, o) = m
        .sql()
        .query_row(
            "SELECT id, along, width, sill, height, kind FROM opening ORDER BY id LIMIT 1 \
             OFFSET (SELECT count(*)/2 FROM opening)",
            [],
            |r| {
                let o = OpeningSpec { along: r.get(1)?, width: r.get(2)?, sill: r.get(3)?, height: r.get(4)?, kind: r.get(5)? };
                Ok((r.get::<_, i64>(0)?, o))
            },
        )
        .unwrap();
    lap("move-door", || m.update_opening(id, &OpeningSpec { along: o.along + 0.2, ..o }).unwrap());
    let (id, r) = m
        .sql()
        .query_row(
            "SELECT id, level, number, px, py, height FROM room ORDER BY id LIMIT 1 OFFSET (SELECT count(*)/2 FROM room)",
            [],
            |r| {
                let s = RoomSpec {
                    level: r.get(1)?,
                    name: "Archive".into(),
                    number: r.get(2)?,
                    point: (r.get(3)?, r.get(4)?),
                    height: r.get(5)?,
                };
                Ok((r.get::<_, i64>(0)?, s))
            },
        )
        .unwrap();
    // only the rooms are computed anew here
    lap("rename-room", || m.update_room(id, &r).unwrap());
}

/// Rows of the computed figures; a number prints with every digit it has.
fn figures(m: &Model) -> String {
    let mut text = String::new();
    for (table, order) in [("wall_qty", "wall, pos"), ("room_qty", "room")] {
        let mut st = m.sql().prepare(&format!("SELECT * FROM {table} ORDER BY {order}")).unwrap();
        let cols = st.column_count();
        let mut rows = st.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            for c in 0..cols {
                write!(text, "{:?} ", r.get::<_, SqlValue>(c).unwrap()).unwrap();
            }
            writeln!(text, "{table}").unwrap();
        }
    }
    text
}

/// About `n` walls joined into a grid of 4 x 5 m rooms with a door in each wall along X.
/// `grid`: a wall ends at every corner. `cross`: every fourth row is made of walls four rooms
/// long, and the walls along Y run through them.
fn connected(m: &mut Model, project: &str, n: usize) {
    let floors: usize = std::env::var("CMP_FLOORS").map_or(1, |v| v.parse().unwrap());
    let k = ((n / floors) as f64 / 2.0).sqrt().round() as usize / 4 * 4;
    let at = |i: usize, j: usize| (4.0 * i as f64, 5.0 * j as f64);
    let layer = |material: &str, thickness| LayerSpec { material: material.into(), thickness };
    let wall_type = m
        .add_wall_type("W", &[layer("Plaster", 0.015), layer("Brick", 0.17), layer("Plaster", 0.015)])
        .unwrap();
    let door = |along: f64| OpeningSpec { along, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    let mut total = 0;
    for f in 0..floors {
        let level = m.add_level(&format!("Storey {f}"), 3.2 * f as f64).unwrap();
        let wall = |a, b| WallSpec { a, b, level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
        let long = |j: usize| project == "cross" && j % 4 == 2;
        let (mut walls, mut doors) = (vec![], vec![]);
        for j in 0..=k {
            let step = if long(j) { 4 } else { 1 };
            for i in (0..k).step_by(step) {
                if j > 0 && j < k {
                    doors.extend((0..step).map(|d| (walls.len(), door(4.0 * d as f64 + 1.5))));
                }
                walls.push(wall(at(i, j), at(i + step, j)));
            }
        }
        for i in 0..=k {
            let mut j = 0;
            while j < k {
                // a long wall is crossed where it runs on, not at its ends
                let step = if long(j + 1) && i % 4 != 0 { 2 } else { 1 };
                walls.push(wall(at(i, j), at(i, j + step)));
                j += step;
            }
        }
        total += walls.len();
        let ids = lap("add-walls", || m.add_walls(&walls).unwrap());
        let doors: Vec<_> = doors.into_iter().map(|(w, o)| (ids[w], o, Swing::default())).collect();
        lap("add-doors", || m.add_openings_with(&doors).unwrap());
        let rooms: Vec<RoomSpec> = (0..k * k)
            .map(|c| RoomSpec {
                level,
                name: "Room".into(),
                number: format!("{f}.{c}"),
                point: (4.0 * (c % k) as f64 + 2.0, 5.0 * (c / k) as f64 + 2.5),
                height: 3.0,
            })
            .collect();
        lap("add-rooms", || m.add_rooms(&rooms).unwrap());
    }
    println!("CMP walls={total} rooms={}", floors * k * k);
}
