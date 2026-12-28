// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::phases::ViewKey;
use crate::views::tests::room_6x4;
use crate::{PVal, ParamSet, ParamSpec, ParamType, SectionSpec, Target, TextStyle, ViewKind, ViewPrim};

fn ids(m: &Model, sql: &str) -> Vec<i64> {
    let mut st = m.sql().prepare(sql).unwrap();
    st.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
}

fn openings(m: &Model) -> (i64, i64) {
    (ids(m, "SELECT id FROM opening WHERE kind='door'")[0], ids(m, "SELECT id FROM opening WHERE kind='window'")[0])
}

fn part(src: TagSrc, prefix: &str, suffix: &str) -> TagPart {
    TagPart { prefix: prefix.into(), suffix: suffix.into(), ..TagPart::new(src) }
}

/// Mark, then width x height, then the fire rating of a parameter.
fn door_type(p: i64) -> TagType {
    TagType {
        rows: vec![
            vec![part(TagSrc::Mark, "No. ", "")],
            vec![TagPart { symbol: false, ..part(TagSrc::Width, "", " x") }, TagPart::new(TagSrc::Height)],
            vec![part(TagSrc::Param(p, "Fire".into()), "[", "]")],
        ],
        ..TagType::starter(TagCat::Door, "Door full")
    }
}

fn fire(m: &mut Model) -> i64 {
    m.add_param(&ParamSpec {
        name: "Fire".into(),
        ptype: ParamType::Text,
        per_type: false,
        unit: String::new(),
        group: String::new(),
        guid: None,
        categories: vec!["door".into()],
    })
    .unwrap()
}

fn lines(m: &Model, lv: i64, id: i64) -> Option<Vec<String>> {
    m.tags(lv).unwrap().into_iter().find(|t| t.id == id).unwrap().text.typed_lines(&TagFmt::default())
}

fn steps(m: &Model) -> i64 {
    ids(m, "SELECT count(*) FROM op")[0]
}

#[test]
fn a_type_gives_lines_and_its_edit_shows_in_every_tag() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let (door, window) = openings(&m);
    let t = m.tag_element(lv, TagHost::Opening(door), false).unwrap();
    let w = m.tag_element(lv, TagHost::Opening(window), false).unwrap();
    assert_eq!(lines(&m, lv, t), None, "a tag without a type keeps the built-in text");
    m.set_mark(TagHost::Opening(door), "D1").unwrap();
    let p = fire(&mut m);
    let before = steps(&m);
    let ty = m.add_tag_type(&door_type(p), &[t, w]).unwrap();
    assert_eq!(steps(&m), before + 1, "the type and its first tags are one step");
    // no value yet: the line of the parameter is left out with its brackets
    assert_eq!(lines(&m, lv, t).unwrap(), ["No. D1", "900 x 2100 mm"]);
    assert_eq!(lines(&m, lv, w), None, "a door type does not go on a window tag");
    m.set_param_values(&[ParamSet { param: p, kind: "opening".into(), id: door, value: Some(PVal::Text("EI30".into())) }]).unwrap();
    assert_eq!(lines(&m, lv, t).unwrap()[2], "[EI30]");
    assert_eq!(m.tag_type_usage(ty).unwrap(), 1);

    let mut e = m.tag_types().unwrap().remove(0);
    assert_eq!(e.rows, door_type(p).rows, "stored and read alike");
    e.rows.truncate(1);
    e.rows[0][0].prefix = "Door ".into();
    let before = steps(&m);
    m.edit_tag_type(&e).unwrap();
    m.edit_tag_type(&e).unwrap();
    assert_eq!(steps(&m), before + 1, "the same edit again is no step");
    assert_eq!(lines(&m, lv, t).unwrap(), ["Door D1"]);
    m.undo().unwrap();
    assert_eq!(lines(&m, lv, t).unwrap().len(), 3);
    // the model keeps no redo stack: the step is made again
    m.edit_tag_type(&e).unwrap();
    assert_eq!(lines(&m, lv, t).unwrap(), ["Door D1"]);

    m.delete_tag_type(ty).unwrap();
    assert_eq!(lines(&m, lv, t), None);
    m.undo().unwrap();
    assert_eq!(lines(&m, lv, t).unwrap(), ["Door D1"]);
    m.set_tag_type(&[t], None).unwrap();
    assert_eq!(lines(&m, lv, t), None);
    m.assert_integrity();
}

#[test]
fn the_default_type_is_taken_by_new_tags_and_is_the_only_one() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let (door, _) = openings(&m);
    let first = TagType { default: true, ..TagType::starter(TagCat::Door, "A") };
    m.add_tag_type(&first, &[]).unwrap();
    let b = m.add_tag_type(&TagType { name: "B".into(), ..first.clone() }, &[]).unwrap();
    let dflt: Vec<i64> = m.tag_types().unwrap().into_iter().filter(|t| t.default).map(|t| t.id).collect();
    assert_eq!(dflt, [b]);
    assert!(m.add_tag_type(&first, &[]).is_err(), "a name is used once");
    let t = m.tag_element(lv, TagHost::Opening(door), false).unwrap();
    assert_eq!(m.tag_type_usage(b).unwrap(), 1);
    assert_eq!(lines(&m, lv, t).unwrap(), ["?"], "nothing to show is a question mark");
    assert!(m.add_tag_type(&TagType { rows: vec![vec![]], ..TagType::starter(TagCat::Door, "C") }, &[]).is_err());
}

#[test]
fn units_decimals_and_text_height() {
    let f = TagFmt { decimal: ",".into(), ..TagFmt::default() };
    let imperial = TagFmt::of_area_unit("ft\u{b2}", ".");
    let one = |val: TagVal, unit: TagUnit, decimals: Option<u8>, f: &TagFmt| {
        let part = TagPart { unit, decimals, ..TagPart::new(TagSrc::Width) };
        TagText { area: Some(12.0), rows: Some(vec![vec![TagCell { val, part }]]), ..Default::default() }.typed_lines(f).unwrap().remove(0)
    };
    assert_eq!(one(TagVal::Metres(1.2345), TagUnit::Project, None, &f), "1235 mm");
    assert_eq!(one(TagVal::Metres(1.2345), TagUnit::Cm, None, &f), "123,5 cm");
    assert_eq!(one(TagVal::Metres(1.2345), TagUnit::M, Some(3), &f), "1,235 m");
    assert_eq!(one(TagVal::Area, TagUnit::Project, None, &f), "12,00 m\u{b2}");
    assert_eq!(one(TagVal::Area, TagUnit::Mm, Some(0), &f), "12 m\u{b2}");
    assert_eq!(one(TagVal::Area, TagUnit::Project, None, &imperial), "129.17 ft\u{b2}");
    assert_eq!(one(TagVal::Metres(0.3048), TagUnit::Project, None, &imperial), crate::feet_inches(0.3048));
    assert_eq!(one(TagVal::Number(-0.0001), TagUnit::Project, Some(2), &f), "0,00");

    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let (door, _) = openings(&m);
    let t = m.tag_element(lv, TagHost::Opening(door), false).unwrap();
    let s = m.add_text_style(&TextStyle { id: 0, name: "Tag 5".into(), height_mm: 5.0, bold: false, underline: false, frame: false }).unwrap();
    let ty = TagType { text_style: Some(s), ..TagType::starter(TagCat::Door, "Big") };
    m.add_tag_type(&ty, &[t]).unwrap();
    let text = m.tags(lv).unwrap().remove(0).text;
    assert_eq!(text.height_mm, Some(5.0));
    let small = TagText { height_mm: None, ..text.clone() };
    assert!((tag_size(TagCat::Door, &text).1 - 2.0 * tag_size(TagCat::Door, &small).1).abs() < 1e-9);
}

fn elevation(m: &mut Model) -> i64 {
    m.add_view_def(&SectionSpec {
        kind: ViewKind::Elevation,
        name: "South".into(),
        a: (-1.0, -1.0),
        b: (7.0, -1.0),
        depth: 10.0,
        far_clip: false,
        steps: vec![],
    })
    .unwrap()
}

fn drawn(m: &Model, view: i64) -> Vec<Tag> {
    let v = m.draw_view_def(view, &[]).unwrap();
    v.prims.into_iter().filter_map(|p| if let ViewPrim::Tag { tag } = p { Some(tag) } else { None }).collect()
}

#[test]
fn section_tags_follow_their_element_and_stay_out_of_the_plan() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let (door, _) = openings(&m);
    let sec = elevation(&mut m);
    let before = steps(&m);
    let made = m.tag_all_in(ViewKey::Section(sec), &[TagCat::Door], false).unwrap();
    assert_eq!((made.len(), steps(&m)), (1, before + 1));
    assert!(m.tag_all_in(ViewKey::Section(sec), &[TagCat::Door], false).unwrap().is_empty());
    let a = drawn(&m, sec).remove(0);
    assert_eq!(a.spec.host, TagHost::Opening(door));
    assert!(m.tags(lv).unwrap().is_empty());
    assert_eq!(m.untagged(lv, &[TagCat::Door]).unwrap().len(), 1, "a section tag does not count on the plan");

    // moved, bent and following
    m.drag_tags(&[(a.id, (1.0, 1.5))]).unwrap();
    m.set_tag_elbow(a.id, Some((0.5, 1.5))).unwrap();
    m.move_elements(&[Target::Opening(door)], (1.0, 0.0)).unwrap();
    let b = drawn(&m, sec).remove(0);
    assert!((b.anchor.0 - a.anchor.0 - 1.0).abs() < 1e-6, "{:?} {:?}", a.anchor, b.anchor);
    assert!((b.head.0 - b.anchor.0 - 1.0).abs() < 1e-9 && b.spec.leader);
    let e = b.elbow.unwrap();
    assert!((e.0 - b.anchor.0 - 0.5).abs() < 1e-9 && (e.1 - b.anchor.1 - 1.5).abs() < 1e-9);

    // saved and opened
    let again = Model::from_bytes(&m.to_bytes().unwrap()).unwrap();
    assert_eq!(drawn(&again, sec), vec![b.clone()]);
    // back to its own place, in the section
    m.reset_tags(&[b.id]).unwrap();
    assert!(!drawn(&m, sec)[0].hand && drawn(&m, sec)[0].elbow.is_none());

    // it goes with its element and with its view, and comes back with each
    m.delete_opening(door).unwrap();
    assert!(drawn(&m, sec).is_empty());
    m.undo().unwrap();
    assert_eq!(drawn(&m, sec).len(), 1);
    m.delete_view_def(sec).unwrap();
    assert_eq!(ids(&m, "SELECT count(*) FROM dim WHERE kind='tag'"), [0]);
    m.undo().unwrap();
    assert_eq!(drawn(&m, sec).len(), 1);
    m.assert_integrity();
}

#[test]
fn tag_all_of_a_view_leaves_out_what_the_view_hides() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let sec = elevation(&mut m);
    for v in [ViewKey::Plan(lv), ViewKey::Section(sec)] {
        assert_eq!(m.untagged_in(v, &[TagCat::Door]).unwrap().len(), 1);
        m.set_view_category_visible(v, "door", false).unwrap();
        assert!(m.untagged_in(v, &[TagCat::Door]).unwrap().is_empty());
        assert!(m.tag_all_in(v, &[TagCat::Door], false).unwrap().is_empty());
        m.undo().unwrap();
        assert_eq!(m.tag_all_in(v, &[TagCat::Door], true).unwrap().len(), 1);
    }
    assert!(m.tags(lv).unwrap()[0].spec.leader);
}

#[test]
fn a_file_without_types_opens_with_its_tags_unchanged() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let (door, _) = openings(&m);
    m.tag_element(lv, TagHost::Opening(door), false).unwrap();
    let was = m.tags(lv).unwrap();
    m.sql()
        .execute_batch("ALTER TABLE dim DROP COLUMN annot_type; ALTER TABLE dim DROP COLUMN annot_view; DROP TABLE tag_type;")
        .unwrap();
    let mut old = Model::from_bytes(&m.to_bytes().unwrap()).unwrap();
    assert_eq!(old.tags(lv).unwrap(), was);
    assert!(old.tag_types().unwrap().is_empty());
    let ty = old.add_tag_type(&TagType::starter(TagCat::Door, "A"), &[was[0].id]).unwrap();
    let back = Model::from_bytes(&old.to_bytes().unwrap()).unwrap();
    assert_eq!(back.tags(lv).unwrap()[0].text.kind, Some(ty));
}
