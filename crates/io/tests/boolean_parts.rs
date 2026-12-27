// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The parts of a linked boolean are in no exchange file: the result stands for them.

use ddc_geom::csg::BoolOp;
use ddc_io::elements_parquet::{collect, GeoMap};
use ddc_io::ifc::patch::{base_rebase, has_changes, patch_file};
use ddc_io::ifc::{export_ifc_with_warnings, import_ifc_file};
use ddc_io::meshx::MeshSet;
use ddc_model::{BoolRequest, Form, MassSpec, Model};
use std::path::Path;

fn form(m: &mut Model, name: &str, lo: (f64, f64, f64), hi: (f64, f64, f64)) -> i64 {
    let level = m.sql().query_row("SELECT id FROM level", [], |r| r.get(0)).unwrap();
    m.add_mass(&MassSpec { level, name: name.into(), void: false, inplace: false, form: Form::Cuboid { lo, hi } }).unwrap()
}

fn block(m: &mut Model) -> i64 {
    m.add_level("L0", 0.0).unwrap();
    form(m, "Block", (0., 0., 0.), (4., 4., 3.))
}

fn drill(m: &mut Model, a: i64) -> i64 {
    let b = form(m, "Post", (1., 1., -1.), (2., 2., 4.));
    m.apply_boolean(&BoolRequest { op: BoolOp::Subtract, a, b, name: Some("Drilled".into()) }).unwrap()
}

/// Volume and box of every form that counts.
fn forms(m: &Model) -> Vec<(f64, [f64; 6])> {
    let near = |v: f64| (v * 1e4).round() / 1e4;
    let one = |x: ddc_model::MassMeasure| {
        let (lo, hi) = m.mass(x.mass).unwrap().form.eval().unwrap().bbox().unwrap();
        (near(x.volume), [lo.x, lo.y, lo.z, hi.x, hi.y, hi.z].map(near))
    };
    m.mass_measures().unwrap().into_iter().map(one).collect()
}

const DRILLED: (f64, [f64; 6]) = (45.0, [0.0, 0.0, 0.0, 4.0, 4.0, 3.0]);

fn read(path: &Path) -> Model {
    let mut m = Model::open(":memory:").unwrap();
    import_ifc_file(&mut m, path).unwrap();
    m
}

#[test]
fn every_export_carries_the_result_alone() {
    let mut m = Model::open(":memory:").unwrap();
    let a = block(&mut m);
    let r = drill(&mut m, a);
    let (text, said) = export_ifc_with_warnings(&m).unwrap();
    assert_eq!(text.matches("'DDC_MassForm'").count(), 1);
    assert!(said.iter().all(|w| !w.contains("mass")), "a part is no element left out: {said:?}");
    let keys: Vec<String> = MeshSet::from_model(&m).unwrap().0.parts.into_iter().map(|p| p.key).collect();
    assert_eq!(keys, [format!("mass:{r}")]);
    let rows = collect(&mut m, &GeoMap::new()).unwrap().rows;
    let names: Vec<&str> = rows.iter().filter(|x| x.element_type == "Mass").map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["Drilled"]);

    let dir = std::env::temp_dir().join(format!("ddc-bool-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.ifc");
    std::fs::write(&file, text).unwrap();
    assert_eq!(forms(&read(&file)), [DRILLED]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The write over the source, as the program does it.
fn save(m: &Model, src: &Path) {
    let key = m.sources().unwrap().remove(0).source;
    let out = src.with_file_name("out.ifc");
    let p = patch_file(m, &key, src, &out, None).unwrap();
    assert!(p.will_not.is_empty(), "{:?}", p.will_not);
    let rebase = base_rebase(m, &key, &p).unwrap();
    std::fs::copy(&out, src).unwrap();
    let hash = ddc_model::source::file::hash_file(src, &|| false).unwrap();
    assert!(m.note_source_written(&key, &hash).unwrap());
    m.apply_source_rebase(&key, &rebase).unwrap();
    assert_eq!(has_changes(m, &key, src), Ok(false), "a second save has nothing to write");
}

/// A form read from a file and then drilled here: the file gets the drilled body in its place,
/// once, and both bodies again when the link is released.
#[test]
fn a_write_into_the_source_replaces_the_parts() {
    let dir = std::env::temp_dir().join(format!("ddc-bool-write-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("a.ifc");
    let mut m = Model::open(":memory:").unwrap();
    block(&mut m);
    std::fs::write(&src, export_ifc_with_warnings(&m).unwrap().0).unwrap();

    let mut m = read(&src);
    let key = m.sources().unwrap().remove(0).source;
    assert_eq!(has_changes(&m, &key, &src), Ok(false), "as read");
    let a = m.sql().query_row("SELECT id FROM mass", [], |r| r.get(0)).unwrap();
    let r = drill(&mut m, a);
    save(&m, &src);
    assert_eq!(forms(&read(&src)), [DRILLED]);

    m.release_boolean(r).unwrap();
    assert_eq!(has_changes(&m, &key, &src), Ok(true), "the parts are elements again");
    save(&m, &src);
    let mut back = forms(&read(&src));
    back.sort_by(|x, y| x.0.total_cmp(&y.0));
    assert_eq!(back.iter().map(|x| x.0).collect::<Vec<_>>(), [5.0, 45.0, 48.0]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A new form goes into the file; one drawn later under its freed id takes its place there.
#[test]
fn a_new_form_under_a_freed_id_replaces_the_written_one() {
    let dir = std::env::temp_dir().join(format!("ddc-form-freed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("a.ifc");
    let mut m = Model::open(":memory:").unwrap();
    block(&mut m);
    std::fs::write(&src, export_ifc_with_warnings(&m).unwrap().0).unwrap();

    let mut m = read(&src);
    let volumes = || {
        let mut v: Vec<f64> = forms(&read(&src)).iter().map(|x| x.0).collect();
        v.sort_by(f64::total_cmp);
        v
    };
    let first = form(&mut m, "New", (6., 0., 0.), (8., 2., 3.));
    save(&m, &src);
    let written = volumes();
    m.delete_mass(first).unwrap();
    let second = form(&mut m, "Newer", (6., 0., 0.), (8., 1., 1.));
    save(&m, &src);
    let replaced = volumes();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(second, first, "the id is free again");
    assert_eq!((written, replaced), (vec![12.0, 48.0], vec![2.0, 48.0]));
}

/// The GlobalIds of the proxies of a file.
fn proxies(src: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(src).unwrap();
    let guid = |l: &str| l.split('\'').nth(1).unwrap_or_default().to_string();
    text.lines().filter(|l| l.contains("IFCBUILDINGELEMENTPROXY(")).map(guid).collect()
}

/// An edited form of the file, and a result whose part moves, are written into the file itself.
#[test]
fn an_edited_form_of_the_file_is_written_in_place() {
    let dir = std::env::temp_dir().join(format!("ddc-form-edit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("a.ifc");
    let mut m = Model::open(":memory:").unwrap();
    block(&mut m);
    std::fs::write(&src, export_ifc_with_warnings(&m).unwrap().0).unwrap();

    let mut m = read(&src);
    let a = m.sql().query_row("SELECT id FROM mass", [], |r| r.get(0)).unwrap();
    let was = proxies(&src);
    m.move_mass(a, (1., 0., 0.)).unwrap();
    save(&m, &src);
    assert_eq!(forms(&read(&src)), [(48.0, [1.0, 0.0, 0.0, 5.0, 4.0, 3.0])]);
    assert_eq!(proxies(&src), was, "the same product");

    let result = drill(&mut m, a);
    save(&m, &src);
    let drilled = proxies(&src);
    let part = m.boolean_link(result).unwrap().unwrap().b;
    // half of the post leaves the block
    m.move_mass(part, (-0.5, 0., 0.)).unwrap();
    assert_eq!(has_changes(&m, &m.sources().unwrap()[0].source, &src), Ok(true));
    save(&m, &src);
    assert_eq!(forms(&read(&src)), forms(&m));
    assert_eq!(proxies(&src), drilled, "the same product");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A save of a property alone leaves the body, so a cut the file lacks is still named.
#[test]
fn a_saved_property_hides_no_missing_cut() {
    let dir = std::env::temp_dir().join(format!("ddc-form-cut-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("a.ifc");
    let mut m = Model::open(":memory:").unwrap();
    block(&mut m);
    std::fs::write(&src, export_ifc_with_warnings(&m).unwrap().0).unwrap();

    let mut m = read(&src);
    let key = m.sources().unwrap().remove(0).source;
    let a = m.sql().query_row("SELECT id FROM mass", [], |r| r.get(0)).unwrap();
    let level = m.sql().query_row("SELECT id FROM level", [], |r| r.get(0)).unwrap();
    let form = Form::Cuboid { lo: (3., 1., 1.), hi: (5., 2., 2.) };
    let hole = m.add_mass(&MassSpec { level, name: "Hole".into(), void: true, inplace: false, form }).unwrap();
    m.join_geometry(("mass", hole), ("mass", a)).unwrap();
    m.move_mass(a, (0.5, 0., 0.)).unwrap();
    save(&m, &src);
    assert_eq!(m.cuts_behind(&key).unwrap(), Vec::<i64>::new(), "the file holds the cut");

    m.move_mass(hole, (0., 1., 0.)).unwrap();
    assert_eq!(m.cuts_behind(&key).unwrap(), [a]);
    let note = rusqlite::types::Value::Text("checked".into());
    m.set_prop("mass", a, "Note", Some((note, ""))).unwrap();
    save(&m, &src);
    assert_eq!(m.cuts_behind(&key).unwrap(), [a], "the body in the file is the old one");
    let _ = std::fs::remove_dir_all(&dir);
}

/// IFC2X3 has no tessellated body: the save refuses the source, and the copy takes the form.
#[test]
fn an_edited_form_of_an_ifc2x3_file_goes_to_a_copy() {
    use ddc_io::ifc::patch::{PatchError, DOUBT_EDIT};
    use ddc_io::ifc::{export_ifc_with, IfcOptions, IfcSchema};
    let dir = std::env::temp_dir().join(format!("ddc-form-2x3-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, out) = (dir.join("a.ifc"), dir.join("out.ifc"));
    let mut m = Model::open(":memory:").unwrap();
    block(&mut m);
    let options = IfcOptions { schema: IfcSchema::Ifc2x3, ..Default::default() };
    std::fs::write(&src, export_ifc_with(&m, &options).unwrap().0).unwrap();

    let mut m = read(&src);
    let key = m.sources().unwrap().remove(0).source;
    let a = m.sql().query_row("SELECT id FROM mass", [], |r| r.get(0)).unwrap();
    m.move_mass(a, (1., 0., 0.)).unwrap();
    match patch_file(&m, &key, &src, &out, None) {
        Err(PatchError::Doubt { key, detail }) => {
            assert_eq!(key, DOUBT_EDIT, "{detail}");
            assert!(detail.contains("cannot hold the new body"), "{detail}");
        }
        Ok(p) => panic!("written without the form: {:?}", p.will_not),
        Err(e) => panic!("{e:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The file still holds the solid: a save must not call it written.
#[test]
fn a_form_turned_into_a_void_is_not_left_solid_in_the_file_unsaid() {
    use ddc_io::ifc::patch::{PatchError, DOUBT_EDIT};
    let dir = std::env::temp_dir().join(format!("ddc-form-void-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, out) = (dir.join("a.ifc"), dir.join("out.ifc"));
    let mut m = Model::open(":memory:").unwrap();
    block(&mut m);
    std::fs::write(&src, export_ifc_with_warnings(&m).unwrap().0).unwrap();

    let m = read(&src);
    let key = m.sources().unwrap().remove(0).source;
    m.sql().execute("UPDATE mass SET void=1", []).unwrap();
    assert_eq!(has_changes(&m, &key, &src), Ok(true));
    match patch_file(&m, &key, &src, &out, None) {
        Err(PatchError::Doubt { key, detail }) => assert_eq!(key, DOUBT_EDIT, "{detail}"),
        Ok(p) => panic!("the solid stays in the file: {:?}", p.will_not),
        Err(e) => panic!("{e:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}
