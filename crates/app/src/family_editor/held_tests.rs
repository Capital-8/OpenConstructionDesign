// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Loads that wait for the checks of their families: each goes on or stops by itself, and the
//! project's Save is answered only by its own end.

use std::time::Duration;

use ddc_ui::Lang;

use super::*;
use crate::family_load::tests::{finish, slow};
use crate::family_load::{cancel, step, SHOWN_AFTER};

fn start() -> (Editor, Catalog) {
    with(|s| *s = Default::default());
    (Editor::new_in_memory().unwrap(), Catalog::new(Lang::En))
}

/// An edited tab of a family the project does not have; its serial.
fn tab(name: &str) -> u64 {
    let text = format!("family {name}\ncategory generic\nparam W length type 1m\n\
        extrude Body rect(0m, 0m, W, 500mm) z(0m, 1m)\ntype \"A\" W=1m\n");
    let mut s = Session::new(FamDoc::new(text), None);
    s.doc.dirty = true;
    let sn = s.serial;
    with(|st| st.docs.push(s));
    sn
}

/// The Load button of the tab.
fn press_load(ed: &mut Editor, cat: &Catalog, sn: u64) {
    let mut st = with(std::mem::take);
    go(ed, cat, &mut st, overwrite::OwAsk::plain(overwrite::Then::Load(sn), 0));
    with(|s| *s = st);
}

fn in_project(ed: &Editor, name: &str) -> bool {
    ed.model.family_id(name).unwrap().is_some()
}

fn waiting() -> usize {
    with(|s| s.held.len())
}

/// Frames until only `n` loads wait.
fn frames_until(ed: &mut Editor, cat: &Catalog, n: usize) {
    let from = web_time::Instant::now();
    while waiting() > n {
        assert!(from.elapsed() < Duration::from_secs(300), "a load hangs");
        step(ed);
        go_held(ed, cat);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn long_enough_to_cancel() {
    std::thread::sleep(Duration::from_secs_f64(SHOWN_AFTER + 0.02));
}

#[test]
fn two_loads_wait_side_by_side_and_both_are_written() {
    let (mut ed, cat) = start();
    let (a, b) = (tab("HeldTwoA"), tab("HeldTwoB"));
    let steps = ed.undo_len();
    let go_a = slow();
    press_load(&mut ed, &cat, a);
    let go_b = slow();
    press_load(&mut ed, &cat, b);
    press_load(&mut ed, &cat, b);
    assert_eq!(waiting(), 2, "the same load is not asked for twice");
    assert_eq!(ed.undo_len(), steps, "nothing is written while they wait");
    go_b.send(()).unwrap();
    frames_until(&mut ed, &cat, 1);
    assert!(in_project(&ed, "HeldTwoB") && !in_project(&ed, "HeldTwoA"), "the second does not wait for the first");
    go_a.send(()).unwrap();
    frames_until(&mut ed, &cat, 0);
    assert!(in_project(&ed, "HeldTwoA"));
    assert_eq!(ed.undo_len(), steps + 2, "one undo step for each");
}

#[test]
fn a_load_during_the_project_save_does_not_drop_the_save() {
    let (mut ed, cat) = start();
    let (_, b) = (tab("HeldSaveA"), tab("HeldSaveB"));
    let steps = ed.undo_len();
    let go_save = slow();
    assert!(!save_drafts(&mut ed, &cat));
    let go_b = slow();
    press_load(&mut ed, &cat, b);
    assert_eq!(waiting(), 2);
    assert!(waits_for_checks() && project_answer().is_none(), "the save still waits");
    go_save.send(()).unwrap();
    frames_until(&mut ed, &cat, 1);
    assert_eq!(project_answer(), Some(Resume::Go));
    assert!(in_project(&ed, "HeldSaveA") && in_project(&ed, "HeldSaveB"));
    // the save wrote the second family too: its own load has nothing left to write
    go_b.send(()).unwrap();
    frames_until(&mut ed, &cat, 0);
    assert_eq!(ed.undo_len(), steps + 1);
}

#[test]
fn a_cancel_of_the_first_load_leaves_the_second() {
    let (mut ed, cat) = start();
    let (a, b) = (tab("HeldStopA"), tab("HeldStopB"));
    let _go_a = slow();
    press_load(&mut ed, &cat, a);
    let go_b = slow();
    press_load(&mut ed, &cat, b);
    long_enough_to_cancel();
    cancel();
    frames_until(&mut ed, &cat, 1);
    go_b.send(()).unwrap();
    frames_until(&mut ed, &cat, 0);
    assert!(in_project(&ed, "HeldStopB") && !in_project(&ed, "HeldStopA"));
    let edits: Vec<bool> = with(|s| s.docs.iter().map(|d| d.doc.dirty).collect());
    assert_eq!(edits, [true, false], "the stopped one keeps its edits");
}

#[test]
fn a_cancel_of_a_load_leaves_the_project_save() {
    let (mut ed, cat) = start();
    let a = tab("HeldKeepA");
    let _go_a = slow();
    press_load(&mut ed, &cat, a);
    tab("HeldKeepB");
    let go_save = slow();
    assert!(!save_drafts(&mut ed, &cat));
    long_enough_to_cancel();
    cancel();
    frames_until(&mut ed, &cat, 1);
    assert!(project_answer().is_none(), "the save still waits");
    go_save.send(()).unwrap();
    frames_until(&mut ed, &cat, 0);
    assert_eq!(project_answer(), Some(Resume::Go));
    assert!(in_project(&ed, "HeldKeepA") && in_project(&ed, "HeldKeepB"));
}

#[test]
fn a_cancelled_project_save_goes_back_with_every_edit() {
    let (mut ed, cat) = start();
    tab("HeldBack");
    let _go = slow();
    assert!(!save_drafts(&mut ed, &cat));
    long_enough_to_cancel();
    cancel();
    frames_until(&mut ed, &cat, 0);
    assert_eq!(project_answer(), Some(Resume::Back));
    assert!(!in_project(&ed, "HeldBack") && with(|s| s.docs[0].doc.dirty));
    finish(&mut ed);
}
