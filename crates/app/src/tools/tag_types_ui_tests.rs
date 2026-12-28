// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::modify_tools::ann_edit::tests::{now, room_with_tag, Rig};
use crate::modify_tools::tags::tag_lines;

fn dlg(ed: &Editor, tag: i64) -> Dlg {
    Dlg::new(ed, &[now(ed, tag)])
}

#[test]
fn a_new_type_goes_to_the_selected_tag_and_its_edit_and_delete_are_one_undo_step_each() {
    let mut ed = Editor::new_in_memory().unwrap();
    let (_, t) = room_with_tag(&mut ed);
    let plain = tag_lines(&now(&ed, t));
    let mut d = dlg(&ed, t);
    assert!(d.draft.is_none(), "a tag without a type shows the built-in text");
    d.start(&[], false);
    let part = TagPart { prefix: "B=".into(), symbol: false, unit: TagUnit::Mm, ..TagPart::new(TagSrc::Width) };
    d.draft.as_mut().unwrap().rows.push(vec![part]);
    let steps = ed.undo_len();
    d.save(&mut ed).unwrap();
    assert_eq!(ed.undo_len(), steps + 1);
    assert_eq!(tag_lines(&now(&ed, t)), vec!["B=900".to_string()], "the empty mark leaves its line out");
    // the edit of the type shows in the tag
    d.draft.as_mut().unwrap().rows[1][0].prefix = "W ".into();
    d.save(&mut ed).unwrap();
    assert_eq!(ed.undo_len(), steps + 2);
    assert_eq!(tag_lines(&now(&ed, t)), vec!["W 900".to_string()]);
    ed.undo();
    d.sync(&ed.model.tag_types().unwrap());
    assert_eq!(d.draft.as_ref().unwrap().rows[1][0].prefix, "B=", "the window follows an undo");
    d.delete(&mut ed).unwrap();
    assert_eq!(tag_lines(&now(&ed, t)), plain);
    ed.undo();
    assert_eq!(tag_lines(&now(&ed, t)), vec!["B=900".to_string()]);
}

#[test]
fn a_draft_without_a_name_with_a_taken_one_or_without_parameters_is_not_saved() {
    let mut ed = Editor::new_in_memory().unwrap();
    let (_, t) = room_with_tag(&mut ed);
    let mut d = dlg(&ed, t);
    d.start(&[], false);
    d.save(&mut ed).unwrap();
    let types = ed.model.tag_types().unwrap();
    assert_eq!(d.blocked(&types), None);
    d.start(&types, true);
    assert_eq!(d.blocked(&types), None, "a copy gets a free name");
    d.draft.as_mut().unwrap().name = types[0].name.clone();
    assert_eq!(d.blocked(&types), Some("view_gfx.name_taken"));
    d.draft.as_mut().unwrap().name = " ".into();
    assert_eq!(d.blocked(&types), Some("fe.name.empty"));
    d.draft.as_mut().unwrap().name = "x".into();
    d.draft.as_mut().unwrap().rows.clear();
    assert_eq!(d.blocked(&types), Some("tagt.empty"));
}

#[test]
fn the_window_draws_every_category_and_closes_for_another_model() {
    let mut ed = Editor::new_in_memory().unwrap();
    let (_, t) = room_with_tag(&mut ed);
    let mut rig = Rig::new();
    for cat in TagCat::ALL {
        let mut d = dlg(&ed, t);
        d.cat = cat;
        d.start(&[], false);
        d.draft.as_mut().unwrap().rows.push(TagSrc::of(cat).iter().map(|s| TagPart::new(s.clone())).collect());
        ST.with(|s| *s.borrow_mut() = Some(d));
        for _ in 0..3 {
            rig.frame(vec![], |ui| show(ui.ctx(), &mut ed));
        }
        assert!(ST.with(|s| s.borrow().is_some()), "{cat:?}: the window stays open");
    }
    let mut other = Editor::new_in_memory().unwrap();
    rig.frame(vec![], |ui| show(ui.ctx(), &mut other));
    assert!(ST.with(|s| s.borrow().is_none()));
}
