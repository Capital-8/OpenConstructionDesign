// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::views::tests::room_6x4;
use crate::{OpeningSpec, RoomSpec, TagSpec, Target, WallSpec};

fn only(free: &[Kind]) -> Access {
    Kind::ALL.iter().fold(Access::default(), |a, k| a.with(*k, free.contains(k)))
}

fn without(kinds: &[Kind]) -> Access {
    kinds.iter().fold(Access::default(), |a, k| a.with(*k, false))
}

fn ids(m: &Model, sql: &str) -> Vec<i64> {
    let mut st = m.sql().prepare(sql).unwrap();
    let v = st.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    v
}

fn wall_like(m: &Model, level: i64, a: (f64, f64), b: (f64, f64)) -> WallSpec {
    WallSpec { a, b, level, base_offset: 0.0, height: 3.0, wall_type: ids(m, "SELECT id FROM wall_type")[0], offset0: None }
}

fn door(along: f64) -> OpeningSpec {
    OpeningSpec { along, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() }
}

/// Why `write` is refused under `a`; `None`: it passes.
fn why<T>(a: &Access, m: &mut Model, write: impl FnOnce(&mut Model) -> Result<T, Error>) -> Option<String> {
    let was = a.before(m).unwrap();
    write(m).unwrap();
    let out = was.refusal(m).unwrap();
    was.end(m);
    out
}

/// A new table belongs to a kind or is named as free, so no element is left out by oversight.
#[test]
fn every_table_of_the_model_is_decided() {
    let m = Model::open(":memory:").unwrap();
    let list = |sql: &str| -> Vec<String> {
        let mut st = m.sql().prepare(sql).unwrap();
        let v = st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        v
    };
    let tables = list("SELECT name FROM main.sqlite_master WHERE type='table' ORDER BY name");
    assert!(tables.len() > 100, "{}", tables.len());
    let held = |t: &str| {
        FIXED.iter().any(|f| f.0 == t)
            || VARIED.contains(&t)
            || PARTS.iter().any(|p| p.0 == t)
            || KEYED.iter().any(|k| k.0 == t)
    };
    let free = |t: &str| FREE.contains(&t) || t.ends_with("_qty") || FREE_PREFIX.iter().any(|p| t.starts_with(p));
    let open: Vec<_> = tables.iter().filter(|t| held(t) == free(t)).collect();
    assert!(open.is_empty(), "in no list, or in two: {open:?}");
    let named = PARTS.iter().map(|p| (p.0, p.1)).chain(KEYED.iter().flat_map(|k| [(k.0, k.1), (k.0, k.2)]));
    for (t, c) in named.filter(|(t, _)| tables.iter().any(|x| x == t)) {
        let cols = list(&format!("SELECT name FROM pragma_table_info('{t}')"));
        assert!(cols.iter().any(|x| x == c), "{t}.{c}: {cols:?}");
    }
    for (_, _, of) in PARTS {
        assert!(FIXED.iter().any(|f| f.0 == *of) || VARIED.contains(of), "{of}");
    }
    // every kind can be read
    let all = Kind::ALL.iter().fold(Access::default(), |a, k| a.with(*k, false));
    assert_eq!(all.before(&m).unwrap().refusal(&m).unwrap(), None);
}

#[test]
fn a_component_is_of_the_kind_its_category_says() {
    assert_eq!(of_family("door", "?"), Kind::Openings);
    assert_eq!(of_family("window", "?"), Kind::Openings);
    assert_eq!(of_family("no such category", "?"), Kind::Components);
    assert_eq!(of_word("IfcBeam"), Kind::Structure);
    assert_eq!(of_word("IfcDoor"), Kind::Openings);
    assert_eq!(of_word("IfcWallStandardCase"), Kind::Walls);
    assert_eq!(of_word("IfcSlab"), Kind::Floors);
    assert_eq!(of_word(""), Kind::Forms);
}

/// With everything but walls forbidden, walls among openings, tags and rooms are free: what the
/// model writes along with them is no change of the other kinds.
#[test]
fn walls_alone_are_edited_among_openings_tags_and_rooms() {
    let (mut m, l) = room_6x4(&[("Brick", 0.2)]);
    let w = ids(&m, "SELECT id FROM wall ORDER BY id");
    let d = ids(&m, "SELECT id FROM opening WHERE kind='door'")[0];
    let room = RoomSpec { level: l, name: "Room".into(), number: "1".into(), point: (3.0, 2.0), height: 3.0 };
    let r = m.add_room(&room).unwrap();
    let hosts = [TagHost::Wall(w[0]), TagHost::Wall(w[1]), TagHost::Opening(d), TagHost::Room(r)];
    let tags: Vec<TagSpec> = hosts.map(|host| TagSpec { level: l, host, offset: (0.3, -0.8), leader: false }).into();
    m.add_tags(&tags).unwrap();
    let a = only(&[Kind::Walls]);

    let s = wall_like(&m, l, (10.0, 0.0), (16.0, 0.0));
    let mut free = 0;
    assert_eq!(why(&a, &mut m, |m| m.add_wall(&s).map(|id| free = id)), None, "drawn");
    m.add_opening(free, &door(4.0)).unwrap();
    m.add_tags(&[TagSpec { level: l, host: TagHost::Wall(free), offset: (0.3, 0.5), leader: false }]).unwrap();
    assert_eq!(why(&a, &mut m, |m| m.move_elements(&[Target::Wall(w[0])], (0.0, -0.5))), None, "moved");
    // the start goes: the door keeps its place on the plan and gets another distance
    assert_eq!(why(&a, &mut m, |m| m.reshape_wall(free, (9.0, 0.0), (16.0, 0.0))), None, "made longer");
    assert_eq!(why(&a, &mut m, |m| m.join_geometry(("wall", w[1]), ("wall", w[2]))), None, "joined");
    let mut right = 0;
    assert_eq!(why(&a, &mut m, |m| m.split_wall(free, 3.0).map(|id| right = id)), None, "split");
    let on: i64 = m.sql().query_row("SELECT wall FROM opening ORDER BY id DESC LIMIT 1", [], |r| r.get(0)).unwrap();
    assert_eq!(on, right, "the door went to the new part");
    // a wall that carries a tag and nothing else
    assert_eq!(why(&a, &mut m, |m| m.delete_wall(free)), None, "deleted");

    let on_door = why(&a, &mut m, |m| m.move_elements(&[Target::Opening(d)], (0.5, 0.0))).expect("a door is refused");
    assert!(on_door.starts_with("not_allowed: ") && on_door.contains(&format!("opening:{d} [doors_windows]")), "{on_door}");
    assert!(why(&a, &mut m, |m| m.add_opening(w[1], &door(1.0))).is_some_and(|w| w.contains("new opening")));
    let with_door = why(&a, &mut m, |m| m.delete_wall(right)).expect("a door goes with its wall");
    assert!(with_door.contains("[doors_windows]"), "{with_door}");
}

/// The comparison asks for the rows the write touched, however large the project is.
#[test]
fn the_cost_of_a_check_does_not_grow_with_the_project() {
    let cost = |walls: usize| {
        let (mut m, l) = room_6x4(&[("Brick", 0.2)]);
        for i in 0..walls {
            let y = 20.0 + i as f64;
            let w = m.add_wall(&wall_like(&m, l, (0.0, y), (5.0, y))).unwrap();
            m.add_opening(w, &door(1.0)).unwrap();
            m.sql().execute("INSERT INTO prop(kind,ref,key,value,unit) VALUES('wall',?1,'New','1','')", [w]).unwrap();
        }
        let id = ids(&m, "SELECT min(id) FROM wall")[0];
        let was = without(&[Kind::Openings, Kind::Structure]).before(&m).unwrap();
        m.sql().execute("UPDATE wall SET height=4.0 WHERE id=?1", [id]).unwrap();
        m.sql().execute("UPDATE wall SET height=5.0 WHERE id=?1", [id]).unwrap();
        ASKED.with(|c| c.set(0));
        assert_eq!(was.refusal(&m).unwrap(), None);
        let rows = ids(&m, "SELECT count(DISTINCT tbl||rid) FROM ddc_watch")[0];
        was.end(&m);
        assert_eq!(ids(&m, "SELECT count(*) FROM ddc_watch"), [0], "nothing is kept");
        (ASKED.with(|c| c.get()), rows)
    };
    assert_eq!(cost(0), (1, 1));
    assert_eq!(cost(60), (1, 1));
}

/// A row written over by INSERT OR REPLACE, one added and one deleted count like an update.
#[test]
fn every_way_a_row_changes_is_seen() {
    let (m, _) = room_6x4(&[("Brick", 0.2)]);
    let w = ids(&m, "SELECT id FROM wall ORDER BY id")[0];
    let put = |v: &str| format!("INSERT OR REPLACE INTO prop(kind,ref,key,value,unit) VALUES('wall',{w},'Fire','{v}','')");
    m.sql().execute(&put("1"), []).unwrap();
    let a = without(&[Kind::Walls]);
    let refused = |sql: &str| {
        let was = a.before(&m).unwrap();
        m.sql().execute_batch(sql).unwrap();
        let out = was.refusal(&m).unwrap();
        was.end(&m);
        out
    };
    assert_eq!(refused(&put("1")), None, "the same row again");
    assert!(refused(&put("2")).is_some_and(|x| x.contains(&format!("wall:{w} [walls]"))));
    let twice = format!("UPDATE wall SET height=height+1 WHERE id={w}; UPDATE wall SET height=height-1 WHERE id={w}");
    assert_eq!(refused(&twice), None, "there and back");
    assert!(refused("DELETE FROM prop WHERE key='Fire'").is_some());
    // a column added on the way: only a row that uses it has changed
    assert_eq!(refused("ALTER TABLE wall ADD COLUMN zz_later INTEGER"), None);
    let used = format!("ALTER TABLE wall ADD COLUMN zz_used INTEGER; UPDATE wall SET zz_used=1 WHERE id={w}");
    assert!(refused(&used).is_some());
}

/// A check that cannot be made is an error, and the write goes back with it.
#[test]
fn a_check_that_cannot_be_made_lets_nothing_pass() {
    let (mut m, l) = room_6x4(&[("Brick", 0.2)]);
    let a = without(&[Kind::Rooms]);
    let s = wall_like(&m, l, (0.0, 20.0), (5.0, 20.0));
    let was = a.before(&m).unwrap();
    m.sql().execute_batch("UPDATE ddc_watch_state SET gen=gen+1").unwrap();
    assert!(was.refusal(&m).is_err());
    was.end(&m);
    let n = ids(&m, "SELECT count(*) FROM wall");
    let out = m.atomic("test", |m| {
        a.held(m, |m| {
            m.add_wall(&s)?;
            m.sql().execute_batch("DELETE FROM ddc_watch_on")?;
            Ok(())
        })
    });
    assert!(out.is_err());
    assert_eq!(ids(&m, "SELECT count(*) FROM wall"), n);
}
