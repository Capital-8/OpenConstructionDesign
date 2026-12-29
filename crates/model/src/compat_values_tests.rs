// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `house_2.1.4_values`, written by the published 2.1.4: a door placed as a component and one drawn
//! in the wall, each with its own leaf thickness and material, a shelf with a mark on the upper
//! level, a family over a roof without a host. Mirror, swing, sill and offsets are not the default,
//! so a value that is reset shows. Every value is there after opening, a recompute, saving and edits.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::types::Value as Sql;

use super::*;
use crate::components::CompHost;
use crate::{OpeningSpec, TagHost, TypeScope as Scope};

const LEAF: i64 = 1;
const PLAIN: i64 = 2;
const SHELF: i64 = 3;
const VENT: i64 = 4;
const FILL: i64 = 5;
const DRAWN: i64 = 1;

/// Tables that hold what a person set; the columns are those of the file 2.1.4 wrote.
const TABLES: [&str; 24] = [
    "level", "wall", "wall_type", "wall_type_layer", "wall_layer_flag", "opening", "opening_comp", "opening_shape", "elem_type",
    "elem_phase", "comp", "comp_type", "comp_family", "prop", "pparam", "pparam_cat", "pparam_val", "roof", "roof_vertex",
    "slab_type", "slab_type_layer", "material", "phase", "anno_text_style",
];

type Cells = BTreeMap<String, Sql>;

/// Column names of a table with their place in the primary key (0: not in it).
fn columns(db: &Connection, table: &str) -> Vec<(String, i64)> {
    let mut st = db.prepare(&format!("SELECT name, pk FROM pragma_table_info('{table}') ORDER BY cid")).unwrap();
    let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    r.map(Result::unwrap).collect()
}

/// Every value of [`TABLES`] by `table key.column`, over the columns `like` has.
fn authored(db: &Connection, like: &Connection) -> Cells {
    let mut out = Cells::new();
    for t in TABLES {
        let cols = columns(like, t);
        assert!(!cols.is_empty(), "{t} is not in the file");
        let list = cols.iter().map(|c| format!("\"{}\"", c.0)).collect::<Vec<_>>().join(",");
        let mut st = db.prepare(&format!("SELECT {list} FROM \"{t}\"")).unwrap();
        let rows = st.query_map([], |r| (0..cols.len()).map(|i| r.get::<_, Sql>(i)).collect::<Result<Vec<_>, _>>()).unwrap();
        for row in rows.map(Result::unwrap) {
            let text = |v: &Sql| match v {
                Sql::Integer(i) => i.to_string(),
                Sql::Text(s) => s.clone(),
                v => format!("{v:?}"),
            };
            let key = cols.iter().zip(&row).filter(|(c, _)| c.1 > 0).map(|(_, v)| text(v)).collect::<Vec<_>>().join("/");
            for (c, v) in cols.iter().zip(row) {
                let was = out.insert(format!("{t} {key}.{}", c.0), v);
                assert!(was.is_none(), "{t} {key} twice");
            }
        }
    }
    out
}

/// Names of the values that are not the same in both, lost and new ones included.
fn changed(a: &Cells, b: &Cells) -> BTreeSet<String> {
    let names = a.keys().chain(b.keys());
    names.filter(|k| a.get(*k) != b.get(*k)).cloned().collect()
}

fn unchanged(a: &Cells, b: &Cells, when: &str) {
    let off: Vec<String> = changed(a, b).iter().map(|k| format!("{k}: {:?}, then {:?}", a.get(k), b.get(k))).collect();
    assert!(off.is_empty(), "{when}: {off:#?}");
}

/// Volume, surface, place and box of the components, area and volume of the wall and the roof.
fn figures(db: &Connection) -> Vec<(String, Vec<f64>)> {
    let mut out = vec![];
    for (q, n) in [
        ("SELECT 'comp ' || comp, volume, surface, wx, wy, wz, wrot, wmirror, x0, y0, z0, x1, y1, z1 FROM comp_qty ORDER BY comp", 13usize),
        ("SELECT 'wall ' || wall || ' ' || pos, plan_area, volume FROM wall_qty ORDER BY wall, pos", 2),
        ("SELECT 'roof ' || roof || ' ' || pos, area, volume FROM roof_qty ORDER BY roof, pos", 2),
    ] {
        let mut st = db.prepare(q).unwrap();
        let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, (1..=n).map(|i| r.get(i)).collect::<Result<Vec<f64>, _>>()?));
        out.extend(st.query_map([], row).unwrap().map(Result::unwrap));
    }
    out
}

fn same_figures(want: &[(String, Vec<f64>)], got: &[(String, Vec<f64>)], when: &str) {
    let names = |f: &[(String, Vec<f64>)]| f.iter().map(|x| x.0.clone()).collect::<Vec<_>>();
    assert_eq!(names(want), names(got), "{when}");
    let off: Vec<String> = want
        .iter()
        .zip(got)
        .filter(|(a, b)| a.1.iter().zip(&b.1).any(|(x, y)| (x - y).abs() > 1e-6))
        .map(|(a, b)| format!("{}: {:?}, then {:?}", a.0, a.1, b.1))
        .collect();
    assert!(off.is_empty(), "{when}: {off:#?}");
}

/// The value the properties of an element show.
fn shown(m: &Model, table: &str, id: i64, name: &str) -> String {
    let rows = m.elem_params(table, id).unwrap();
    let r = rows.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("{table} {id} shows no {name}"));
    assert!(r.editable, "{table} {id}: {name} can no longer be edited");
    r.value.clone().unwrap_or_default()
}

fn close(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < 1e-9, "{what}: {a}, not {b}");
}

fn as_2_1_4_showed_it(m: &Model, when: &str) {
    for (table, id, name, want) in [
        ("comp", LEAF, "LeafT", 0.06),
        ("comp", PLAIN, "LeafT", 0.04),
        ("opening", DRAWN, "LeafT", 0.055),
        ("comp", VENT, "Rise", 0.7),
    ] {
        close(shown(m, table, id, name).parse().unwrap(), want, &format!("{when}: {table} {id} {name}"));
    }
    for (table, id, name, want) in [
        ("comp", LEAF, "LeafMat", "Steel"),
        ("comp", PLAIN, "LeafMat", "Wood"),
        ("opening", DRAWN, "LeafMat", "Steel"),
        ("comp", SHELF, "mark", "P7"),
    ] {
        assert_eq!(shown(m, table, id, name), want, "{when}: {table} {id} {name}");
    }
    assert_eq!(m.mark(TagHost::Opening(DRAWN)).unwrap(), "D9", "{when}");
    let swing = m.opening_swing(DRAWN).unwrap();
    assert!(swing.side && swing.hinge, "{when}: swing");
    assert!(m.component(LEAF).unwrap().mirror && m.component(SHELF).unwrap().mirror, "{when}: mirror");
    assert_eq!(m.component(LEAF).unwrap().host, CompHost::Wall(1), "{when}");
    assert_eq!(m.component(VENT).unwrap().host, CompHost::None, "{when}: the family over the roof got a host");
}

fn reopened(m: Model, to: &Path) -> Model {
    m.snapshot_to(to).unwrap();
    drop(m);
    Model::open(to.to_str().unwrap()).unwrap()
}

#[test]
fn own_values_of_a_2_1_4_project_survive_opening_a_recompute_and_saving() {
    let d = dir("values");
    let old = golden(&d, "2.1.4_values");
    let before = d.join("before.ddc");
    std::fs::copy(&old, &before).unwrap();
    let file = raw(&before);
    let (set, qty) = (authored(&file, &file), figures(&file));
    assert_eq!(qty.len(), 5 + 1 + 1, "the file is the one 2.1.4 wrote");

    let mut m = Model::open(old.to_str().unwrap()).unwrap();
    unchanged(&set, &authored(&m.db, &file), "opened");
    same_figures(&qty, &figures(&m.db), "opened");
    as_2_1_4_showed_it(&m, "opened");

    m.recalculate().unwrap();
    unchanged(&set, &authored(&m.db, &file), "recomputed");
    same_figures(&qty, &figures(&m.db), "recomputed");

    let m = reopened(m, &d.join("saved.ddc"));
    unchanged(&set, &authored(&m.db, &file), "saved");
    same_figures(&qty, &figures(&m.db), "saved");
    as_2_1_4_showed_it(&m, "saved");
}

#[test]
fn an_edit_of_a_2_1_4_element_changes_what_was_edited_and_nothing_else() {
    let d = dir("values-edit");
    let old = golden(&d, "2.1.4_values");
    let before = d.join("before.ddc");
    std::fs::copy(&old, &before).unwrap();
    let file = raw(&before);
    let mut m = Model::open(old.to_str().unwrap()).unwrap();
    let volume = |m: &Model, id: i64| m.component_quantities(id).unwrap().volume;

    let mut at = authored(&m.db, &file);
    let mut wrong: Vec<String> = vec![];
    let mut only = |m: &Model, what: &str, want: &[&str]| {
        let now = authored(&m.db, &file);
        let want: BTreeSet<String> = want.iter().map(|s| s.to_string()).collect();
        for k in changed(&at, &now).symmetric_difference(&want) {
            wrong.push(format!("{what}: {k}: {:?}, then {:?}", at.get(k), now.get(k)));
        }
        at = now;
    };

    let mut s = m.component(LEAF).unwrap();
    s.at.0 = 2.2;
    m.update_component(LEAF, &s).unwrap();
    only(&m, "door component moved", &["comp 1.x"]);
    close(volume(&m, LEAF), 0.9 * 2.1 * 0.06, "moved door");
    m.elem_set("comp", LEAF, "LeafT", "0.07", &Scope::Auto).unwrap();
    only(&m, "its leaf thicker", &["comp 1.vals"]);
    close(volume(&m, LEAF), 0.9 * 2.1 * 0.07, "thicker leaf");
    close(volume(&m, PLAIN), 0.9 * 2.1 * 0.04, "the other door of the type");
    assert_eq!(shown(&m, "comp", LEAF, "LeafMat"), "Steel");

    let o = OpeningSpec { along: 3.8, width: 0.9, sill: 0.05, height: 2.1, kind: "door".into() };
    m.update_opening(DRAWN, &o).unwrap();
    only(&m, "drawn door moved", &["opening 1.along", "comp 5.x"]);
    assert_eq!(m.opening_component(DRAWN).unwrap(), Some(FILL));
    m.elem_set("opening", DRAWN, "LeafT", "0.065", &Scope::Auto).unwrap();
    only(&m, "leaf of the drawn door thicker", &["comp 5.vals"]);
    close(volume(&m, FILL), 0.9 * 2.1 * 0.065, "thicker leaf of the drawn door");
    m.set_mark(TagHost::Opening(DRAWN), "D10").unwrap();
    only(&m, "number of the drawn door", &["prop opening/1/mark.value"]);

    let mut s = m.component(SHELF).unwrap();
    s.at.1 = 2.5;
    m.update_component(SHELF, &s).unwrap();
    only(&m, "shelf moved", &["comp 3.y"]);
    m.elem_set("comp", SHELF, "mark", "P8", &Scope::Auto).unwrap();
    only(&m, "mark of the shelf", &["pparam_val 1/comp/3.value"]);

    let was = m.component_quantities(VENT).unwrap();
    let mut s = m.component(VENT).unwrap();
    s.at.2 = 4.6;
    m.update_component(VENT, &s).unwrap();
    only(&m, "vent raised", &["comp 4.z"]);
    let now = m.component_quantities(VENT).unwrap();
    close(now.volume, was.volume, "raised vent");
    close(now.placement.origin.2, 4.6, "raised vent");

    // the top of the wall follows the roof by itself
    m.set_wall_axis(1, (0.0, 0.0), (8.2, 0.0)).unwrap();
    only(&m, "wall longer", &["wall 1.bx", "wall 1.top_profile"]);
    let mut r = m.roof(1).unwrap();
    r.offset = 3.1;
    m.update_roof(1, &r).unwrap();
    only(&m, "roof raised", &["roof 1.offset", "wall 1.top_profile"]);

    // the families as 2.1.4 stored them are still accepted
    for id in 1..=3i64 {
        let def: String = m.db.query_row("SELECT def FROM comp_family WHERE id=?1", [id], |r| r.get(0)).unwrap();
        m.reload_family(id, &def).unwrap();
    }
    only(&m, "families loaded again", &[]);
    assert!(wrong.is_empty(), "{wrong:#?}");

    let (set, qty) = (authored(&m.db, &file), figures(&m.db));
    let m = reopened(m, &d.join("edited.ddc"));
    unchanged(&set, &authored(&m.db, &file), "edits saved");
    same_figures(&qty, &figures(&m.db), "edits saved");
}
