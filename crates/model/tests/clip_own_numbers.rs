// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Door and room numbers belong to the element: paste and a group edit never repeat or overwrite them.

use ddc_model::{LayerSpec, Model, OpeningSpec, PasteOpts, PlaceLevel, RoomSpec, Target, WallSpec};

struct Flat {
    m: Model,
    level: i64,
    wall: i64,
    door: i64,
    room: i64,
}

fn flat() -> Flat {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 0.0).unwrap();
    let layer = LayerSpec {
        material: "Concrete".into(),
        thickness: 0.2,
    };
    let wall_type = m.add_wall_type("W", &[layer]).unwrap();
    let wall = m
        .add_wall(&WallSpec {
            a: (0.0, 0.0),
            b: (6.0, 0.0),
            level,
            base_offset: 0.0,
            height: 3.0,
            wall_type,
            offset0: None,
        })
        .unwrap();
    let door = m
        .add_opening(
            wall,
            &OpeningSpec {
                along: 1.0,
                width: 0.9,
                sill: 0.0,
                height: 2.1,
                kind: "door".into(),
            },
        )
        .unwrap();
    mark(&m, door, "D1");
    let room = m
        .add_room(&RoomSpec {
            level,
            name: "Office".into(),
            number: "101".into(),
            point: (3.0, 3.0),
            height: 2.7,
        })
        .unwrap();
    Flat {
        m,
        level,
        wall,
        door,
        room,
    }
}

fn mark(m: &Model, door: i64, value: &str) {
    m.sql()
        .execute(
            "INSERT OR REPLACE INTO prop(kind,ref,key,value,unit) VALUES ('opening',?1,'mark',?2,'')",
            rusqlite::params![door, value],
        )
        .unwrap();
}

fn column(m: &Model, sql: &str) -> Vec<String> {
    let mut st = m.sql().prepare(sql).unwrap();
    let rows = st.query_map([], |r| r.get::<_, String>(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

fn marks(m: &Model) -> Vec<String> {
    column(
        m,
        "SELECT value FROM prop WHERE kind='opening' AND key='mark' ORDER BY ref",
    )
}

fn numbers(m: &Model) -> Vec<String> {
    column(m, "SELECT number FROM room ORDER BY id")
}

fn aside() -> PasteOpts {
    PasteOpts {
        dx: 0.0,
        dy: 10.0,
        level: PlaceLevel::Same,
    }
}

#[test]
fn a_pasted_door_and_room_do_not_repeat_the_numbers() {
    let mut f = flat();
    let clip =
        f.m.clip_copy(&[("wall", f.wall), ("room", f.room)])
            .unwrap();
    f.m.clip_paste(&clip, &aside()).unwrap();
    assert_eq!(marks(&f.m), ["D1"]);
    assert_eq!(numbers(&f.m), ["101", "102"]);
    f.m.undo().unwrap();
    assert_eq!(
        (marks(&f.m), numbers(&f.m)),
        (vec!["D1".to_string()], vec!["101".to_string()])
    );
}

#[test]
fn cut_and_paste_keeps_the_numbers_and_so_does_another_floor_for_the_room() {
    let mut f = flat();
    let up = f.m.add_level("L2", 3.0).unwrap();
    let clip = f.m.clip_copy(&[("room", f.room)]).unwrap();
    f.m.clip_paste_levels(&clip, &[up]).unwrap();
    assert_eq!(numbers(&f.m), ["101", "101"]);
    let cut = f.m.clip_cut(&[("wall", f.wall)]).unwrap();
    f.m.clip_paste(&cut, &aside()).unwrap();
    assert_eq!(marks(&f.m), ["D1"]);
}

#[test]
fn a_group_edit_leaves_the_numbers_of_the_other_instances() {
    let mut f = flat();
    let (group, first) =
        f.m.group_create("Flat", &[("wall", f.wall), ("room", f.room)])
            .unwrap();
    f.m.group_place(group, f.level, 3.0, 12.0).unwrap();
    assert_eq!(marks(&f.m), ["D1"]);
    let other: i64 =
        f.m.sql()
            .query_row("SELECT max(id) FROM opening WHERE id<>?1", [f.door], |r| {
                r.get(0)
            })
            .unwrap();
    mark(&f.m, other, "D7");
    f.m.sql()
        .execute("UPDATE room SET number='207' WHERE id<>?1", [f.room])
        .unwrap();
    f.m.group_finish_edit(first, &[], &[]).unwrap();
    assert_eq!(marks(&f.m), ["D1", "D7"]);
    assert_eq!(numbers(&f.m), ["101", "207"]);
}

#[test]
fn a_copy_of_a_variant_wall_stays_in_the_variant() {
    let mut f = flat();
    let (set, _) = f.m.add_option_set("Facade", "A").unwrap();
    let b = f.m.add_option(set, "B").unwrap();
    f.m.add_to_option(b, &[("wall".into(), f.wall)]).unwrap();
    let members = |m: &Model| -> i64 {
        m.sql()
            .query_row(
                "SELECT count(*) FROM option_member WHERE kind='wall' AND option_id=?1",
                [b],
                |r| r.get(0),
            )
            .unwrap()
    };
    f.m.copy_elements(&[Target::Wall(f.wall)], &[(0.0, 5.0)])
        .unwrap();
    assert_eq!(members(&f.m), 2);
    let clip = f.m.clip_copy(&[("wall", f.wall)]).unwrap();
    f.m.clip_paste(&clip, &aside()).unwrap();
    assert_eq!(members(&f.m), 3);
    f.m.undo().unwrap();
    assert_eq!(members(&f.m), 2);
}
