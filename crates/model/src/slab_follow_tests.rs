// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A floor follows the walls its edges were drawn along; walls standing on it follow its height.

use crate::{AlignEdge, ColumnSpec, Edit, LayerSpec, LinkFace, Model, OpeningSpec, SlabSpec, Target, WallSide, WallSpec};

const RECT: [(f64, f64); 4] = [(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)];

struct Room {
    m: Model,
    lv: i64,
    wt: i64,
    st: i64,
    walls: Vec<i64>,
}

fn room() -> Room {
    let mut m = Model::open(":memory:").unwrap();
    let lv = m.add_level("L1", 0.0).unwrap();
    let layer = |t| LayerSpec { material: "c".into(), thickness: t };
    let wt = m.add_wall_type("w", &[layer(0.2)]).unwrap();
    let st = m.add_slab_type("f", &[layer(0.2)]).unwrap();
    let mut r = Room { m, lv, wt, st, walls: vec![] };
    r.walls = (0..4).map(|k| r.wall(RECT[k], RECT[(k + 1) % 4])).collect();
    r
}

impl Room {
    fn wall(&mut self, a: (f64, f64), b: (f64, f64)) -> i64 {
        let s = WallSpec { a, b, level: self.lv, base_offset: 0.0, height: 3.0, wall_type: self.wt, offset0: None };
        self.m.add_wall(&s).unwrap()
    }
    fn slab(&mut self, outer: &[(f64, f64)]) -> i64 {
        let s = SlabSpec { level: self.lv, slab_type: self.st, offset: 0.0, outer: outer.to_vec(), holes: vec![] };
        self.m.add_drawn_slab(&s).unwrap()
    }
    fn offset(&mut self, slab: i64, offset: f64) {
        let e = Edit::Slab { id: slab, level: self.lv, slab_type: self.st, offset };
        self.m.apply_edits(&[e]).unwrap();
    }
    /// (base offset, height) of a wall.
    fn z(&self, wall: i64) -> (f64, f64) {
        let q = "SELECT base_offset, height FROM wall WHERE id=?1";
        self.m.sql().query_row(q, [wall], |r| Ok((round(r.get(0)?), round(r.get(1)?)))).unwrap()
    }
    fn sill(&self, opening: i64) -> f64 {
        let q = "SELECT sill FROM opening WHERE id=?1";
        self.m.sql().query_row(q, [opening], |r| Ok(round(r.get(0)?))).unwrap()
    }
    fn open(&mut self, wall: i64, kind: &str, sill: f64, height: f64) -> i64 {
        let o = OpeningSpec { along: 1.0, width: 0.9, sill, height, kind: kind.into() };
        self.m.add_opening(wall, &o).unwrap()
    }
    fn links(&self, slab: i64) -> usize {
        self.m.boundary_links(crate::SketchHost::Slab(slab)).unwrap().len()
    }
}

fn round(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

#[test]
fn a_floor_drawn_along_walls_follows_them() {
    let mut r = room();
    let slab = r.slab(&RECT);
    assert_eq!(r.links(slab), 4);
    let before = r.m.slab_rings(slab).unwrap();
    r.m.set_wall_axis(r.walls[1], (7.0, 0.0), (7.0, 4.0)).unwrap();
    let after = r.m.slab_rings(slab).unwrap();
    assert!(after[0].iter().filter(|p| (p.0 - 7.0).abs() < 1e-9).count() == 2, "{after:?}");
    r.m.undo().unwrap();
    assert_eq!(r.m.slab_rings(slab).unwrap(), before);
}

/// A plan's floor keeps the outline it was given: its walls may change after it is made.
#[test]
fn a_floor_added_by_a_plan_is_not_linked() {
    let mut r = room();
    let s = SlabSpec { level: r.lv, slab_type: r.st, offset: 0.0, outer: RECT.to_vec(), holes: vec![] };
    let slab = r.m.add_slabs(&[s]).unwrap()[0];
    assert_eq!(r.links(slab), 0);
    assert!(r.m.sketch_of(crate::SketchHost::Slab(slab)).unwrap().is_none());
    let before = r.m.slab_rings(slab).unwrap();
    r.m.set_wall_axis(r.walls[1], (7.0, 0.0), (7.0, 4.0)).unwrap();
    assert_eq!(r.m.slab_rings(slab).unwrap(), before);
}

#[test]
fn a_linked_floor_deleted_in_a_batch_leaves_no_sketch() {
    let mut r = room();
    let slab = r.slab(&RECT);
    r.m.apply_edits(&[Edit::Delete { table: "slab", id: slab }]).unwrap();
    assert!(r.m.check_integrity().unwrap().is_empty());
    r.m.undo().unwrap();
    assert_eq!(r.links(slab), 4);
    assert!(r.m.sketch_of(crate::SketchHost::Slab(slab)).unwrap().is_some());
}

#[test]
fn an_edge_off_the_wall_or_between_two_walls_is_not_linked() {
    let mut r = room();
    let inset = r.slab(&[(0.5, 0.5), (5.5, 0.5), (5.5, 3.5), (0.5, 3.5)]);
    assert_eq!(r.links(inset), 0);
    r.wall((0.0, 0.0), (6.0, 0.0));
    let twice = r.slab(&RECT);
    assert_eq!(r.links(twice), 3, "the doubled wall is ambiguous");
}

#[test]
fn walls_on_a_floor_follow_its_height() {
    let mut r = room();
    let slab = r.slab(&RECT);
    let door = r.open(r.walls[0], "door", 0.0, 2.1);
    let window = r.open(r.walls[2], "window", 0.9, 1.2);
    r.offset(slab, -0.5);
    for &w in &r.walls {
        assert_eq!(r.z(w), (-0.5, 3.5));
    }
    assert_eq!((r.sill(door), r.sill(window)), (0.0, 1.4));
    r.m.undo().unwrap();
    assert_eq!((r.z(r.walls[0]), r.sill(window)), ((0.0, 3.0), 0.9));
    // a redo repeats the edit
    r.offset(slab, -0.5);
    assert_eq!((r.z(r.walls[0]), r.sill(window)), ((-0.5, 3.5), 1.4));
}

#[test]
fn a_wall_whose_opening_would_not_fit_stays() {
    let mut r = room();
    let slab = r.slab(&RECT);
    r.open(r.walls[0], "door", 0.0, 2.8);
    r.open(r.walls[2], "window", 0.3, 1.2);
    r.offset(slab, 0.5);
    assert_eq!(r.z(r.walls[0]), (0.0, 3.0), "the door would be taller than the wall");
    assert_eq!(r.z(r.walls[2]), (0.0, 3.0), "the sill would be below the floor");
    assert_eq!(r.z(r.walls[1]), (0.5, 2.5));
}

#[test]
fn attached_and_partly_standing_walls_are_left_to_themselves() {
    let mut r = room();
    let slab = r.slab(&RECT);
    let out = r.wall((3.0, 2.0), (9.0, 2.0));
    r.m.attach_wall_to_slab(r.walls[0], WallSide::Base, slab).unwrap();
    r.offset(slab, -0.5);
    assert_eq!(r.z(r.walls[0]), (0.0, 3.0));
    assert_eq!(r.z(out), (0.0, 3.0));
    assert_eq!(r.z(r.walls[1]), (-0.5, 3.5));
}

#[test]
fn an_older_floor_is_linked_on_request_in_one_step() {
    let mut r = room();
    let slab = r.slab(&RECT);
    r.m.unlink_boundary_edges(crate::SketchHost::Slab(slab), &[]).unwrap();
    assert_eq!(r.m.slab_edges_on_walls(slab).unwrap().len(), 4);
    assert_eq!(r.m.link_slab_to_walls(slab).unwrap(), 4);
    assert_eq!(r.links(slab), 4);
    assert!(r.m.link_slab_to_walls(slab).is_err(), "nothing left to link");
    r.m.undo().unwrap();
    assert_eq!(r.links(slab), 0);
}

#[test]
fn a_deleted_wall_leaves_the_edge_and_takes_its_link() {
    let mut r = room();
    let slab = r.slab(&RECT);
    let before = r.m.slab_rings(slab).unwrap();
    r.m.delete_wall(r.walls[1]).unwrap();
    assert_eq!((r.links(slab), r.m.slab_rings(slab).unwrap()), (3, before));
    assert!(r.m.boundary_warnings(r.lv).unwrap().is_empty());
    r.m.undo().unwrap();
    assert_eq!(r.links(slab), 4);
}

#[test]
fn an_outline_that_would_cross_itself_is_refused_and_named() {
    let mut r = room();
    let slab = r.slab(&RECT);
    let before = r.m.slab_rings(slab).unwrap();
    r.m.take_floor_follow();
    r.m.set_wall_axis(r.walls[1], (-1.0, 0.0), (-1.0, 4.0)).unwrap();
    assert_eq!(r.m.slab_rings(slab).unwrap(), before);
    assert!(r.m.take_floor_follow().blocked.contains(&(slab, r.walls[1])));
}

#[test]
fn an_outline_moved_off_its_walls_lets_go_of_them() {
    let mut r = room();
    let slab = r.slab(&RECT);
    let far: Vec<(f64, f64)> = RECT.iter().map(|p| (p.0 + 20.0, p.1)).collect();
    r.m.set_slab_boundary(slab, &far, &[]).unwrap();
    assert_eq!(r.links(slab), 0);
    r.m.set_wall_axis(r.walls[1], (7.0, 0.0), (7.0, 4.0)).unwrap();
    assert_eq!(r.m.slab_rings(slab).unwrap()[0].len(), 4);
    assert!(r.m.slab_rings(slab).unwrap()[0].iter().all(|p| p.0 >= 20.0));
    r.m.undo().unwrap();
    r.m.undo().unwrap();
    assert_eq!(r.links(slab), 4);
}

/// The room turned by `angle`, its walls off their axes: right faces 0.05 and left faces
/// 0.25 inwards of them.
fn offset_room(angle: f64) -> (Room, impl Fn(f64, f64) -> (f64, f64)) {
    let (s, c) = angle.sin_cos();
    let at = move |x: f64, y: f64| (x * c - y * s, x * s + y * c);
    let mut r = room();
    for w in std::mem::take(&mut r.walls) {
        r.m.delete_wall(w).unwrap();
    }
    for k in 0..4 {
        let (a, b) = (RECT[k], RECT[(k + 1) % 4]);
        let spec = WallSpec {
            a: at(a.0, a.1),
            b: at(b.0, b.1),
            level: r.lv,
            base_offset: 0.0,
            height: 3.0,
            wall_type: r.wt,
            offset0: Some(0.05),
        };
        r.walls.push(r.m.add_wall(&spec).unwrap());
    }
    (r, at)
}

#[test]
fn a_floor_on_the_faces_of_offset_walls_follows_the_same_face() {
    for angle in [0.0, 0.5] {
        for (face, d) in [(LinkFace::Left, 0.25), (LinkFace::Right, 0.05)] {
            let (mut r, at) = offset_room(angle);
            let local = [(d, d), (6.0 - d, d), (6.0 - d, 4.0 - d), (d, 4.0 - d)];
            let slab = r.slab(&local.map(|p| at(p.0, p.1)));
            let links = r.m.boundary_links(crate::SketchHost::Slab(slab)).unwrap();
            assert_eq!(links.len(), 4, "{face:?} at {angle}");
            assert!(links.iter().all(|l| l.link.face == face && l.link.offset.abs() < 1e-6));
            let by = at(0.0, -1.0);
            r.m.move_elements(&[Target::Wall(r.walls[0])], by).unwrap();
            let ring = r.m.slab_rings(slab).unwrap().remove(0);
            for want in [at(d, d - 1.0), at(6.0 - d, d - 1.0)] {
                let found = ring.iter().any(|p| (p.0 - want.0).hypot(p.1 - want.1) < 1e-6);
                assert!(found, "{face:?} at {angle}: {want:?} not in {ring:?}");
            }
        }
    }
}

#[test]
fn align_by_face_takes_the_face_where_the_offset_wall_has_it() {
    for (face, d) in [(0, 0.25), (1, 0.05)] {
        let (mut r, _) = offset_room(0.0);
        let e = AlignEdge::WallFace { wall: r.walls[0], face };
        r.m.align(e, (0.0, 1.0), (1.0, 1.0)).unwrap();
        let q = "SELECT ay FROM wall WHERE id=?1";
        let y = r.m.sql().query_row(q, [r.walls[0]], |row| row.get(0)).unwrap();
        assert_eq!(round(y), round(1.0 - d), "face {face}");
    }
}

#[test]
fn columns_on_a_floor_follow_its_height_and_keep_their_top() {
    let mut r = room();
    let slab = r.slab(&RECT);
    let (name, shape, material) = crate::standard_member_type();
    let kind = r.m.add_member_type(name, &shape, material).unwrap();
    let upper = r.m.add_level("L2", 3.0).unwrap();
    let mut column = |at, base_offset, top_level, top_offset| {
        let s = ColumnSpec {
            level: r.lv,
            top_level,
            member_type: kind,
            structural: true,
            at,
            base_offset,
            top_offset,
            rotation: 0.0,
            top_at: None,
        };
        r.m.add_column(&s).unwrap()
    };
    let own = column((2.0, 2.0), 0.0, None, 3.0);
    let to_level = column((4.0, 2.0), 0.0, Some(upper), 0.0);
    let outside = column((8.0, 2.0), 0.0, None, 3.0);
    let raised = column((3.0, 1.0), 0.5, None, 3.0);
    let stub = column((1.0, 1.0), 0.0, None, 0.05);
    let base = |r: &Room, id| round(r.m.column(id).unwrap().base_offset);
    let stated = Edit::Slab { id: slab, level: r.lv, slab_type: r.st, offset: 0.1 };
    r.m.apply_edits_as_stated(&[stated]).unwrap();
    assert_eq!((base(&r, own), base(&r, to_level)), (0.0, 0.0), "a workbook states every column");
    r.m.undo().unwrap();
    r.m.take_floor_follow();
    r.offset(slab, 0.1);
    assert_eq!((base(&r, own), base(&r, to_level)), (0.1, 0.1));
    assert_eq!((base(&r, outside), base(&r, raised), base(&r, stub)), (0.0, 0.5, 0.0));
    let tops = [own, to_level].map(|id| r.m.column(id).unwrap().top_offset);
    assert_eq!(tops, [3.0, 0.0]);
    let note = r.m.take_floor_follow();
    assert_eq!((note.columns, note.columns_kept), (vec![own, to_level], vec![stub]));
    let q = "SELECT length FROM member_qty WHERE kind='column' AND ref=?1";
    let length = r.m.sql().query_row(q, [own], |row| row.get(0)).unwrap();
    assert_eq!(round(length), 2.9);
    r.m.undo().unwrap();
    assert_eq!((base(&r, own), base(&r, to_level)), (0.0, 0.0));
}

/// A linked floor hangs on its level: it goes up with it and keeps offset, outline and links.
#[test]
fn a_linked_floor_is_unchanged_when_its_level_moves() {
    let mut r = room();
    let up = r.m.add_level("L2", 3.0).unwrap();
    let slab = r.slab(&RECT);
    let row = |r: &Room| -> (i64, f64) {
        r.m.sql().query_row("SELECT level, offset FROM slab WHERE id=?1", [slab], |q| Ok((q.get(0)?, q.get(1)?))).unwrap()
    };
    let rings = r.m.slab_rings(slab).unwrap();
    r.m.update_levels(&[(r.lv, "L1".into(), 0.4), (up, "L2".into(), 3.9)]).unwrap();
    assert_eq!((row(&r), r.links(slab)), ((r.lv, 0.0), 4));
    assert_eq!(r.m.slab_rings(slab).unwrap(), rings);
    for &w in &r.walls {
        assert_eq!(r.z(w).0, 0.0, "the walls stand on the floor as before");
    }
    // the links still work
    r.offset(slab, -0.5);
    assert_eq!(r.z(r.walls[0]).0, -0.5);
}
