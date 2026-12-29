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

#[test]
fn leaving_an_edited_draft_asks_and_loses_nothing_unasked() {
    let mut ed = Editor::new_in_memory().unwrap();
    let (_, t) = room_with_tag(&mut ed);
    let mut d = dlg(&ed, t);
    d.start(&[], false);
    assert!(!d.dirty(), "a new type nobody edited");
    d.save(&mut ed).unwrap();
    let types = |ed: &Editor| ed.model.tag_types().unwrap();
    let edit = |d: &mut Dlg, to: &str| d.draft.as_mut().unwrap().name = to.into();
    let id = types(&ed)[0].id;
    let first = types(&ed)[0].name.clone();

    // every way out waits for the answer, and Keep leaves the draft as it was
    for next in [Next::Close, Next::Cat(TagCat::Room), Next::Type(None), Next::New(false), Next::New(true), Next::Open(Box::new(dlg(&ed, t)))] {
        edit(&mut d, "Edited");
        assert!(d.leave(next, &types(&ed)) && d.ask.is_some());
        assert_eq!(d.answer(&mut ed, Choice::Keep), Ok(true));
        assert!(d.ask.is_none() && d.draft.as_ref().unwrap().name == "Edited");
    }
    assert_eq!(types(&ed)[0].name, first, "nothing was written");

    // Discard: the step is taken, the model stays
    d.leave(Next::Type(None), &types(&ed));
    assert_eq!(d.answer(&mut ed, Choice::Discard), Ok(true));
    assert!(d.draft.is_none());
    assert_eq!(types(&ed)[0].name, first);

    // Save: one undo step, then the step is taken
    assert!(d.leave(Next::Type(Some(id)), &types(&ed)) && d.ask.is_none(), "no edits, no question");
    edit(&mut d, "Edited");
    d.leave(Next::Close, &types(&ed));
    let steps = ed.undo_len();
    assert_eq!(d.answer(&mut ed, Choice::Save), Ok(false), "saved and closed");
    assert_eq!((ed.undo_len(), types(&ed)[0].name.as_str()), (steps + 1, "Edited"));

    // an undo from outside does not take the edits in the window
    edit(&mut d, "Mine");
    ed.undo();
    d.sync(&types(&ed));
    assert_eq!(d.draft.as_ref().unwrap().name, "Mine");
    assert!(d.dirty());
}

#[test]
fn the_question_before_a_delete_belongs_to_the_shown_type() {
    let mut ed = Editor::new_in_memory().unwrap();
    open_asking(&mut ed).unwrap();
    let mut d = ST.with(|s| s.borrow_mut().take()).expect("open");
    let types = ed.model.tag_types().unwrap();
    assert!(d.ask_delete && types.len() == 1, "asking deletes nothing");
    d.leave(Next::Type(None), &types);
    assert!(!d.ask_delete);
    d.leave(Next::Type(Some(types[0].id)), &types);
    d.ask_delete = true;
    d.leave(Next::New(true), &types);
    assert!(!d.ask_delete);
}

#[test]
fn the_window_opened_again_keeps_an_edited_draft_and_shows_the_question() {
    let mut ed = Editor::new_in_memory().unwrap();
    let (_, t) = room_with_tag(&mut ed);
    let mut d = dlg(&ed, t);
    d.start(&[], false);
    d.draft.as_mut().unwrap().name = "Mine".into();
    ST.with(|s| *s.borrow_mut() = Some(d));
    open(&ed, &[]);
    let mut rig = Rig::new();
    for _ in 0..3 {
        rig.frame(vec![], |ui| show(ui.ctx(), &mut ed));
    }
    ST.with(|s| {
        let s = s.borrow();
        let d = s.as_ref().expect("open");
        assert!(matches!(d.ask, Some(Next::Open(_))) && d.draft.as_ref().unwrap().name == "Mine");
    });
    close();
}

#[test]
fn an_unsaved_type_is_asked_about_and_saved_or_dropped() {
    let mut ed = Editor::new_in_memory().unwrap();
    let (_, t) = room_with_tag(&mut ed);
    let hold = |ed: &Editor| {
        let mut d = dlg(ed, t);
        d.start(&[], false);
        ST.with(|s| *s.borrow_mut() = Some(d));
    };
    hold(&ed);
    assert_eq!(draft_name(), None, "nothing typed yet on a new type that is as started");
    ST.with(|s| s.borrow_mut().as_mut().unwrap().draft.as_mut().unwrap().name = "Mine".into());
    assert_eq!(draft_name().as_deref(), Some("Mine"));
    discard_drafts();
    assert_eq!(draft_name(), None);
    hold(&ed);
    ST.with(|s| s.borrow_mut().as_mut().unwrap().draft.as_mut().unwrap().name = "Mine".into());
    assert!(save_drafts(&mut ed));
    assert_eq!(draft_name(), None);
    assert!(ed.model.tag_types().unwrap().iter().any(|t| t.name == "Mine"));
    close();
}
