// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Run-only: import and save-into-source of one 100k-wall project by two builds, to compare
//! the result, time and peak memory. Each step is a process of its own (tools/mem_compare.sh).

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use ddc_io::bridge::{self, RunOptions};
use ddc_io::ifc::patch::{base_rebase, check_patched, current_hash, patch_file};
use ddc_io::ifc::{import_ifc_file, import_ifc_path_as, plan_file, StepFile};
use ddc_io::job::Progress;
use ddc_model::source::SqlValue;
use ddc_model::{LayerSpec, Model, Target, WallSpec};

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
            let key = m.sources().unwrap().remove(0).source;
            t = Instant::now();
            let ((), phases) = ddc_model::perf::scoped(|| {
                if step == "perf-export" {
                    ddc_io::ifc::export_ifc_file(&m, &out, "cmp.ifc", None).unwrap();
                } else {
                    patch_file(&m, &key, &src, &out, None).unwrap();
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
