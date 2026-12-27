// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The type of a door or window over a second reading of its file.

use ddc_io::ifc::{export_ifc, import_ifc};
use ddc_model::source::Pick;
use ddc_model::{DoorWindowTypeSpec, LayerSpec, Model, OpeningSpec, WallSpec};

fn give(m: &mut Model, kind: &str, name: &str) {
    let ty = DoorWindowTypeSpec { kind: kind.into(), name: name.into(), material: None, prefix: None };
    let id = opening(m, kind);
    m.type_openings(&[(id, ty)]).unwrap();
}

fn opening(m: &Model, kind: &str) -> i64 {
    m.sql().query_row("SELECT id FROM opening WHERE kind=?1", [kind], |r| r.get(0)).unwrap()
}

/// A wall with a door of type `D` and a window of type `W`.
fn source() -> Model {
    let mut p = Model::open(":memory:").unwrap();
    let level = p.add_level("L1", 0.0).unwrap();
    let wall_type = p.add_wall_type("W", &[LayerSpec { material: "Concrete".into(), thickness: 0.2 }]).unwrap();
    let spec = WallSpec { a: (0.0, 0.0), b: (8.0, 0.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
    let wall = p.add_wall(&spec).unwrap();
    p.add_opening(wall, &OpeningSpec { along: 1.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() }).unwrap();
    p.add_opening(wall, &OpeningSpec { along: 4.0, width: 1.2, sill: 0.9, height: 1.2, kind: "window".into() }).unwrap();
    give(&mut p, "door", "D");
    give(&mut p, "window", "W");
    p
}

fn file(p: &Model) -> String {
    export_ifc(p).unwrap()
}

fn read(m: &mut Model, text: &str) -> Vec<String> {
    import_ifc(m, text.as_bytes()).unwrap().warnings
}

/// Type names of the door and the window.
fn types(m: &Model) -> [String; 2] {
    ["door", "window"].map(|k| m.door_window_type(opening(m, k)).unwrap().map_or(String::new(), |t| t.name))
}

fn conflicts(m: &Model) -> Vec<(String, String)> {
    m.conflicts(None).unwrap().into_iter().map(|c| (c.kind, c.field)).collect()
}

fn one(m: &Model, q: &str) -> i64 {
    m.sql().query_row(q, [], |r| r.get(0)).unwrap()
}

/// Base rows the imports changed.
fn changed(m: &Model) -> i64 {
    one(m, "SELECT count(*) FROM src_base_prev")
}

/// Fields of the base rows the imports changed, each with the type of its value now.
fn changed_fields(m: &Model) -> Vec<(String, String)> {
    const Q: &str = "
        WITH d AS (SELECT p.vals was, b.vals now, p.hashes IS NOT b.hashes OR p.shape IS NOT b.shape hashed
                   FROM src_base_prev p JOIN src_base b ON b.id=p.id)
        SELECT k.key, k.type FROM d, json_each(d.now) k
            WHERE NOT EXISTS (SELECT 1 FROM json_each(d.was) q WHERE q.key=k.key AND q.value IS k.value)
        UNION ALL SELECT k.key, 'gone' FROM d, json_each(d.was) k
            WHERE NOT EXISTS (SELECT 1 FROM json_each(d.now) q WHERE q.key=k.key)
        UNION ALL SELECT 'hashes', 'changed' FROM d WHERE hashed";
    let mut st = m.sql().prepare(Q).unwrap();
    let all = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap();
    all
}

fn etypes(m: &Model) -> Vec<(i64, Option<i64>)> {
    let mut st = m.sql().prepare("SELECT id, etype FROM opening ORDER BY id").unwrap();
    let all = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap();
    all
}

/// The project after one import of `text`, with types of its own when `own`.
fn project(text: &str, own: bool) -> Model {
    let mut m = Model::open(":memory:").unwrap();
    read(&mut m, text);
    assert_eq!(types(&m), ["D", "W"]);
    if own {
        give(&mut m, "door", "Mine");
        give(&mut m, "window", "Mine too");
    }
    m
}

#[test]
fn a_type_changed_here_stays_when_the_same_file_is_read_again() {
    let text = file(&source());
    let mut m = project(&text, true);
    // a type given here brings a mark; the first reading notes once that the file has none
    let mark = ("p:mark".to_string(), "null".to_string());
    for _ in 0..3 {
        assert_eq!(read(&mut m, &text), Vec::<String>::new());
        assert_eq!(types(&m), ["Mine", "Mine too"]);
        assert_eq!((conflicts(&m), changed(&m)), (vec![], 2));
        assert_eq!(changed_fields(&m), [mark.clone(), mark.clone()]);
    }
}

#[test]
fn a_type_changed_here_stays_when_the_file_changes_elsewhere() {
    let p = source();
    let mut m = project(&file(&p), true);
    p.sql().execute_batch("UPDATE wall SET height=2.8; UPDATE opening SET height=height-0.1").unwrap();
    let before = etypes(&m);
    read(&mut m, &file(&p));
    assert_eq!(one(&m, "SELECT count(*) FROM wall WHERE abs(height-2.8)<1e-9"), 1);
    assert_eq!(one(&m, "SELECT count(*) FROM opening WHERE abs(height-2.0)<1e-9 OR abs(height-1.1)<1e-9"), 2);
    assert_eq!(types(&m), ["Mine", "Mine too"]);
    assert_eq!(conflicts(&m), vec![]);
    m.undo().unwrap();
    assert_eq!(etypes(&m), before);
}

#[test]
fn a_type_changed_here_and_in_the_file_is_a_conflict() {
    let mut p = source();
    let mut m = project(&file(&p), true);
    let before = etypes(&m);
    give(&mut p, "door", "D2");
    let second = file(&p);
    read(&mut m, &second);
    assert_eq!(types(&m), ["Mine", "Mine too"]);
    assert_eq!(conflicts(&m), [("opening".to_string(), "etype".to_string())]);
    m.undo().unwrap();
    assert_eq!((etypes(&m), conflicts(&m)), (before, vec![]));

    read(&mut m, &second);
    let id = m.conflicts(None).unwrap()[0].id;
    m.resolve_conflicts(&[(id, Pick::Theirs)]).unwrap();
    assert_eq!(types(&m), ["D2", "Mine too"]);
    read(&mut m, &second);
    assert_eq!((types(&m), conflicts(&m)), (["D2".to_string(), "Mine too".to_string()], vec![]));
}

#[test]
fn a_type_changed_only_in_the_file_comes_in() {
    let mut p = source();
    let mut m = project(&file(&p), false);
    let before = etypes(&m);
    give(&mut p, "door", "D2");
    let second = file(&p);
    read(&mut m, &second);
    assert_eq!((types(&m), conflicts(&m)), (["D2".to_string(), "W".to_string()], vec![]));
    let once = changed(&m);
    read(&mut m, &second);
    assert_eq!(changed(&m), once, "the file read again changes nothing");
    m.undo().unwrap();
    m.undo().unwrap();
    assert_eq!(etypes(&m), before);
}

#[test]
fn a_pinned_door_keeps_its_type() {
    let mut p = source();
    let mut m = project(&file(&p), true);
    let door = opening(&m, "door");
    m.pin(&[("opening", door)]).unwrap();
    let before = etypes(&m);
    give(&mut p, "door", "D2");
    give(&mut p, "window", "W2");
    read(&mut m, &file(&p));
    assert_eq!(types(&m), ["Mine", "Mine too"]);
    assert_eq!(conflicts(&m), [("opening".to_string(), "etype".to_string())], "only the window");
    m.undo().unwrap();
    assert_eq!(etypes(&m), before);
}

/// What an import before the note of the file's type left: no type, or one the row had earlier.
#[test]
fn a_project_imported_before_keeps_its_types() {
    let mut p = source();
    let text = file(&p);
    give(&mut p, "door", "D2");
    let second = file(&p);
    for old in ["null", "(SELECT id FROM elem_type WHERE name='Older')"] {
        for own in [true, false] {
            let mut m = project(&text, own);
            m.sql()
                .execute_batch(&format!(
                    "INSERT INTO elem_type(kind, name) VALUES ('door', 'Older');
                     UPDATE src_base SET vals=json_set(json_remove(vals, '$.\"~etype\"'), '$.etype', {old}) WHERE kind='opening'"
                ))
                .unwrap();
            let was = types(&m);
            let said = read(&mut m, &text);
            assert_eq!((types(&m), conflicts(&m)), (was.clone(), vec![]), "{old} {own}");
            assert_eq!(said.iter().filter(|w| w.contains("stay as they are here")).count(), own as usize, "{said:?}");
            let once = changed(&m);
            assert_eq!(read(&mut m, &text), Vec::<String>::new(), "told once");
            assert_eq!((types(&m), changed(&m)), (was, once));
            // from now on a change in the file is seen
            read(&mut m, &second);
            assert_eq!((types(&m)[0] == "D2", conflicts(&m).len()), (!own, own as usize), "{old} {own}");
        }
    }
}

#[test]
fn a_typed_door_deleted_here_stays_deleted_without_a_conflict() {
    let text = file(&source());
    let mut m = project(&text, true);
    let door = opening(&m, "door");
    m.delete_opening(door).unwrap();
    for _ in 0..2 {
        read(&mut m, &text);
        assert_eq!((one(&m, "SELECT count(*) FROM opening"), conflicts(&m)), (1, vec![]));
    }
}

#[test]
fn a_typed_door_just_imported_is_no_local_change() {
    let mut m = project(&file(&source()), false);
    let key = m.sources().unwrap().remove(0).source;
    let edits = |m: &Model| -> Vec<(String, String)> {
        let all = m.local_changes(&key, true).unwrap();
        all.into_iter().flat_map(|c| c.fields.into_iter().map(move |f| (c.kind.clone(), f.field))).collect()
    };
    assert_eq!(edits(&m), vec![]);
    give(&mut m, "door", "Mine");
    // a type given here brings a mark
    assert_eq!(edits(&m), ["etype", "p:mark"].map(|f| ("opening".to_string(), f.to_string())));
}

/// Doors of types `D` and `E` in the file: one given the other's type is saved into the source.
#[test]
fn a_type_of_the_file_given_to_a_door_is_written_into_the_source() {
    use ddc_io::ifc::patch::{base_rebase, has_changes, patch_file};
    let dir = std::env::temp_dir().join(format!("ddc-etype-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (src, out) = (dir.join("a.ifc"), dir.join("out.ifc"));
    let spec = |name: &str| DoorWindowTypeSpec { kind: "door".into(), name: name.into(), material: None, prefix: None };
    let typed = |m: &Model, name: &str| -> Vec<i64> {
        let q = "SELECT o.id FROM opening o JOIN elem_type t ON t.id=o.etype WHERE t.name=?1 ORDER BY o.id";
        let mut st = m.sql().prepare(q).unwrap();
        let all = st.query_map([name], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        all
    };

    let mut p = source();
    let wall = one(&p, "SELECT id FROM wall");
    let second = OpeningSpec { along: 6.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    let second = p.add_opening(wall, &second).unwrap();
    p.type_openings(&[(second, spec("E"))]).unwrap();
    std::fs::write(&src, file(&p)).unwrap();
    let mut m = Model::open(dir.join("w.ddc").to_str().unwrap()).unwrap();
    ddc_io::ifc::import_ifc_file(&mut m, &src).unwrap();
    let key = m.sources().unwrap().remove(0).source;

    // to the other type and back: the second save starts from what the first one noted
    for (from, to) in [("D", "E"), ("E", "D")] {
        let door = typed(&m, from)[0];
        m.type_openings(&[(door, spec(to))]).unwrap();
        let done = patch_file(&m, &key, &src, &out, None).unwrap();
        assert!(done.will_not.is_empty(), "{to}: {:?}", done.will_not);
        let rebase = base_rebase(&m, &key, &done).unwrap();
        std::fs::copy(&out, &src).unwrap();
        let hash = ddc_model::source::file::hash_file(&src, &|| false).unwrap();
        assert!(m.note_source_written(&key, &hash).unwrap());
        m.apply_source_rebase(&key, &rebase).unwrap();
        assert_eq!(has_changes(&m, &key, &src), Ok(false), "{to}");
        let q = format!("SELECT count(*) FROM src_base WHERE json_extract(vals, '$.\"~etype\"')='door:{to}'");
        assert_eq!(one(&m, &q) as usize, typed(&m, to).len(), "{to}: the note of the file's type");

        let mut back = Model::open(":memory:").unwrap();
        ddc_io::ifc::import_ifc_file(&mut back, &src).unwrap();
        for name in ["D", "E"] {
            assert_eq!(typed(&back, name).len(), typed(&m, name).len(), "{to}: {name}");
        }
        let text = std::fs::read_to_string(&src).unwrap();
        read(&mut m, &text);
        assert_eq!(conflicts(&m), vec![], "{to}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
