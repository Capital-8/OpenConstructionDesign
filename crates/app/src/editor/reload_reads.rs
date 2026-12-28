// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A reload reads the level in a number of statements that does not grow with its walls and
//! rooms, and what it draws is what the model says of every wall and room asked one by one.

use super::{plain_pieces, wall_footprint, Editor};
use ddc_geom::sketch::ElevationProfile;
use ddc_geom::wall_edit::{EndPrefs, JoinKind};
use ddc_geom::{v2, Tol};
use ddc_model::{sql_count, LayerSpec, RoomSpec, SlabSpec, WallSide, WallSpec};

/// `n` x `n` rooms with joined walls; three of the walls do not stand flat or have an end choice.
fn office(n: usize) -> Editor {
    let mut ed = Editor::new_in_memory().unwrap();
    let level = ed.level;
    let l = |m: &str, t: f64| LayerSpec { material: m.into(), thickness: t };
    let wt = ed.model.add_wall_type("Three", &[l("a", 0.02), l("b", 0.15), l("a", 0.02)]).unwrap();
    let st = ed.model.add_slab_type("Slab", &[l("b", 0.2)]).unwrap();
    let at = |i: usize, j: usize| (i as f64 * 4.0, j as f64 * 3.0);
    let wall = |a, b| WallSpec { a, b, level, base_offset: 0.0, height: 3.0, wall_type: wt, offset0: None };
    let mut specs = vec![];
    for j in 0..=n {
        for i in 0..n {
            specs.push(wall(at(i, j), at(i + 1, j)));
            specs.push(wall(at(j, i), at(j, i + 1)));
        }
    }
    let ids = ed.model.add_walls(&specs).unwrap();
    let rooms: Vec<RoomSpec> = (0..n * n)
        .map(|k| RoomSpec {
            level,
            name: format!("Room {k}"),
            number: format!("{}", k + 1),
            point: (at(k % n, k / n).0 + 2.0, at(k % n, k / n).1 + 1.5),
            height: 2.7,
        })
        .collect();
    ed.model.add_rooms(&rooms).unwrap();
    let slab = SlabSpec { level, slab_type: st, offset: 0.3, outer: vec![(-1.0, -1.0), (9.0, -1.0), (9.0, 9.0), (-1.0, 9.0)], holes: vec![] };
    let slab = ed.model.add_slab(&slab).unwrap();
    ed.model.attach_wall_to_slab(ids[0], WallSide::Base, slab).unwrap();
    let raised = ElevationProfile { outer: vec![(0.0, 0.0), (2.0, 0.5), (4.0, 0.0), (4.0, 3.0), (0.0, 3.0)], holes: vec![] };
    ed.model.set_wall_profile(ids[2], Some(&raised)).unwrap();
    ed.model.set_wall_join(ids[4], 1, EndPrefs { kind: JoinKind::Butt, allowed: true }).unwrap();
    ed.reload().unwrap();
    ed
}

fn statements(ed: &mut Editor) -> i64 {
    ed.model.count_sql().unwrap();
    ed.reload().unwrap();
    sql_count::take();
    ed.reload().unwrap();
    sql_count::take().statements
}

#[test]
fn a_reload_asks_the_same_of_a_small_and_a_large_level() {
    let (small, large) = (statements(&mut office(4)), statements(&mut office(9)));
    assert!(small > 0);
    assert_eq!(small, large, "statements of a reload with 40 and with 180 walls");
}

#[test]
fn a_reload_draws_what_every_wall_and_room_says_alone() {
    let ed = office(5);
    let m = &ed.model;
    assert!(ed.walls.len() == 60 && ed.rooms.len() == 25, "{} walls, {} rooms", ed.walls.len(), ed.rooms.len());
    let mut shaped = 0;
    for w in &ed.walls {
        let alone = m.wall_base_profile(w.id).unwrap();
        shaped += usize::from(alone.is_some());
        assert_eq!(w.base, alone, "base of wall {}", w.id);
    }
    assert_eq!(shaped, 2, "one wall on a slab, one with a profile");
    for r in &ed.rooms {
        let q = m.room_quantities(r.id).unwrap().unwrap();
        let rings: Vec<Vec<_>> = q.rings.iter().map(|r| r.iter().map(|&(x, y)| v2(x, y)).collect()).collect();
        assert_eq!(r.rings, rings, "room {}", r.id);
    }
    let strips = ed.strips(&ed.walls);
    let prefs = ed.join_prefs();
    assert_eq!(prefs.iter().filter(|p| p.iter().any(Option::is_some)).count(), 1);
    for (w, p) in ed.walls.iter().zip(&prefs) {
        assert_eq!(m.join_prefs(&[w.id]).unwrap(), vec![*p], "wall {}", w.id);
    }
    let t = ddc_geom::join_tolerant::join_tolerant(&strips, &prefs, Tol::default()).unwrap();
    assert!(ed.plan_joined && t.joined.pieces[0] != plain_pieces(&strips[0]));
    for (i, s) in strips.iter().enumerate() {
        assert_eq!(ed.plan[i], wall_footprint(s, Some(&t.joined), i), "outline of wall {i}");
    }
}
