// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `house_2.1.4_values`, written by the published 2.1.4: a door with its own leaf thickness placed
//! as a component and one drawn in the wall, a shelf with a mark, a family over a roof without a
//! host. Every value is there after opening, a recompute, saving and an edit.

use super::*;
use crate::components::CompHost;
use crate::{OpeningSpec, TagHost, TypeScope as Scope};

const LEAF: i64 = 1;
const PLAIN: i64 = 2;
const SHELF: i64 = 3;
const VENT: i64 = 4;
const FILL: i64 = 5;
const DRAWN: i64 = 1;

/// What a person set: type, place, host and own values of every component, the drawn door, marks.
fn authored(db: &Connection) -> Vec<String> {
    let mut out = vec![];
    for q in [
        "SELECT 'comp', c.id, f.name, t.name, c.level, c.x, c.y, c.z, c.rotation, c.mirror, c.host_wall, c.host_slab, c.host_ceiling, c.vals, c.tilt \
         FROM comp c JOIN comp_type t ON t.id=c.ctype JOIN comp_family f ON f.id=t.family ORDER BY c.id",
        "SELECT 'family', name, def FROM comp_family ORDER BY id",
        "SELECT 'type', id, family, name, vals FROM comp_type ORDER BY id",
        "SELECT 'opening', id, wall, along, width, sill, height, kind, swing_side, swing_hinge FROM opening ORDER BY id",
        "SELECT 'fill', opening, comp FROM opening_comp ORDER BY opening",
        "SELECT 'prop', kind, ref, key, value, unit FROM prop ORDER BY kind, ref, key",
        "SELECT 'param', p.name, p.ptype, p.per_type, p.guid, v.kind, v.ref, v.value FROM pparam p JOIN pparam_val v ON v.param=p.id ORDER BY p.id, v.kind, v.ref",
    ] {
        let mut st = db.prepare(q).unwrap();
        let n = st.column_count();
        let row = |r: &rusqlite::Row<'_>| (0..n).map(|i| r.get::<_, rusqlite::types::Value>(i)).collect::<Result<Vec<_>, _>>();
        out.extend(st.query_map([], row).unwrap().map(|r| format!("{:?}", r.unwrap())));
    }
    out
}

/// Volume, surface and box of the components, area and volume of the wall and the roof.
fn figures(db: &Connection) -> Vec<(String, Vec<f64>)> {
    let mut out = vec![];
    for (q, n) in [
        ("SELECT 'comp ' || comp, volume, surface, wx, wy, wz, wrot, x0, y0, z0, x1, y1, z1 FROM comp_qty ORDER BY comp", 12usize),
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

fn number(m: &Model, table: &str, id: i64, name: &str) -> f64 {
    shown(m, table, id, name).parse().unwrap()
}

fn close(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < 1e-9, "{what}: {a}, not {b}");
}

fn as_2_1_4_showed_it(m: &Model, when: &str) {
    close(number(m, "comp", LEAF, "LeafT"), 0.06, when);
    close(number(m, "comp", PLAIN, "LeafT"), 0.04, when);
    close(number(m, "opening", DRAWN, "LeafT"), 0.055, when);
    close(number(m, "comp", VENT, "Rise"), 0.7, when);
    assert_eq!(shown(m, "comp", SHELF, "mark"), "P7", "{when}");
    assert_eq!(m.mark(TagHost::Opening(DRAWN)).unwrap(), "D9", "{when}");
    assert_eq!(m.component(VENT).unwrap().host, CompHost::None, "{when}: the family over the roof got a host");
    assert_eq!(m.component(LEAF).unwrap().host, CompHost::Wall(1), "{when}");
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
    let (set, qty) = (authored(&raw(&before)), figures(&raw(&before)));
    assert_eq!((set.len(), qty.len()), (5 + 3 + 3 + 1 + 1 + 1 + 1, 5 + 1 + 1), "the file is the one 2.1.4 wrote");

    let mut m = Model::open(old.to_str().unwrap()).unwrap();
    assert_eq!(authored(&m.db), set);
    same_figures(&qty, &figures(&m.db), "opened");
    as_2_1_4_showed_it(&m, "opened");

    m.recalculate().unwrap();
    assert_eq!(authored(&m.db), set, "a recompute changed what a person set");
    same_figures(&qty, &figures(&m.db), "recomputed");

    let m = reopened(m, &d.join("saved.ddc"));
    assert_eq!(authored(&m.db), set);
    same_figures(&qty, &figures(&m.db), "saved");
    as_2_1_4_showed_it(&m, "saved");
}

#[test]
fn elements_of_a_2_1_4_project_are_edited_without_losing_their_other_values() {
    let d = dir("values-edit");
    let mut m = Model::open(golden(&d, "2.1.4_values").to_str().unwrap()).unwrap();
    let volume = |m: &Model, id: i64| m.component_quantities(id).unwrap().volume;
    let wall = |m: &Model| figures(&m.db).into_iter().find(|f| f.0 == "wall 1 0").unwrap().1[1];
    let wall_before = wall(&m);

    // moved first: the own leaf goes with the door
    let mut s = m.component(LEAF).unwrap();
    s.at.0 = 2.2;
    m.update_component(LEAF, &s).unwrap();
    close(number(&m, "comp", LEAF, "LeafT"), 0.06, "moved door");
    close(volume(&m, LEAF), 0.9 * 2.1 * 0.06, "moved door");
    m.elem_set("comp", LEAF, "LeafT", "0.07", &Scope::Auto).unwrap();
    close(volume(&m, LEAF), 0.9 * 2.1 * 0.07, "thicker leaf");
    close(volume(&m, PLAIN), 0.9 * 2.1 * 0.04, "the other door of the type");

    let o = OpeningSpec { along: 3.8, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    m.update_opening(DRAWN, &o).unwrap();
    assert_eq!(m.opening_component(DRAWN).unwrap(), Some(FILL));
    close(number(&m, "opening", DRAWN, "LeafT"), 0.055, "moved drawn door");
    assert_eq!(m.mark(TagHost::Opening(DRAWN)).unwrap(), "D9");
    m.elem_set("opening", DRAWN, "LeafT", "0.065", &Scope::Auto).unwrap();
    close(volume(&m, FILL), 0.9 * 2.1 * 0.065, "thicker leaf of the drawn door");
    m.set_mark(TagHost::Opening(DRAWN), "D10").unwrap();
    assert!((wall(&m) - wall_before).abs() < 1e-6, "same holes, other wall: {} then {}", wall_before, wall(&m));

    let mut s = m.component(SHELF).unwrap();
    s.at.1 = 2.5;
    m.update_component(SHELF, &s).unwrap();
    assert_eq!(shown(&m, "comp", SHELF, "mark"), "P7");
    m.elem_set("comp", SHELF, "mark", "P8", &Scope::Auto).unwrap();

    let was = m.component_quantities(VENT).unwrap();
    let mut s = m.component(VENT).unwrap();
    s.at.2 += 0.2;
    m.update_component(VENT, &s).unwrap();
    let now = m.component_quantities(VENT).unwrap();
    close(now.volume, was.volume, "raised vent");
    close(now.placement.origin.2, was.placement.origin.2 + 0.2, "raised vent");
    assert_eq!((now.placement.rotation, now.placement.tilt), (was.placement.rotation, None));

    // the families as 2.1.4 stored them are still accepted
    let defs: Vec<String> = (1..=3).map(|id| m.db.query_row("SELECT def FROM comp_family WHERE id=?1", [id], |r| r.get(0)).unwrap()).collect();
    for (def, id) in defs.iter().zip(1i64..) {
        m.reload_family(id, def).unwrap();
    }

    let m = reopened(m, &d.join("edited.ddc"));
    close(number(&m, "comp", LEAF, "LeafT"), 0.07, "saved");
    close(number(&m, "opening", DRAWN, "LeafT"), 0.065, "saved");
    close(number(&m, "comp", VENT, "Rise"), 0.7, "saved");
    assert_eq!(shown(&m, "comp", SHELF, "mark"), "P8");
    assert_eq!(m.mark(TagHost::Opening(DRAWN)).unwrap(), "D10");
    assert_eq!(m.component(VENT).unwrap().host, CompHost::None);
}
