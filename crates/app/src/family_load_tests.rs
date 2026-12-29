// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::tools::component::{place, HostHint, Pick};
use std::sync::mpsc::Sender;

fn def(name: &str) -> String {
    format!(
        "family {name}\ncategory generic\nparam W length type 1m\ntype \"A\" W=1m\ntype \"B\" W=2m\n\
         extrude Body rect(0m, 0m, W, 500mm) z(0m, 1m)\n"
    )
}

fn pick(name: &str) -> Pick {
    Pick { family: name.into(), ty: "B".into(), def: Some(def(name).into()) }
}

fn click(ed: &mut Editor, name: &str, x: f64) {
    place(ed, &pick(name), ddc_geom::v2(x, 0.0), HostHint::Auto).unwrap();
}

/// The next checks wait for a message, and the click does not wait for them.
pub(crate) fn slow() -> Sender<()> {
    let (tx, rx) = channel();
    HOLD.with(|h| *h.borrow_mut() = Some(rx));
    WAIT.with(|w| w.set(Some(Duration::ZERO)));
    tx
}

pub(crate) fn finish(ed: &mut Editor) {
    let from = web_time::Instant::now();
    while step(ed) {
        assert!(from.elapsed() < Duration::from_secs(300), "the checks hang");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn families(ed: &Editor) -> usize {
    ed.model.families().unwrap().iter().filter(|f| f.1.starts_with("Load")).count()
}

fn placed(ed: &Editor) -> Vec<f64> {
    let mut st = ed.model.sql().prepare("SELECT x FROM comp ORDER BY id").unwrap();
    let r = st.query_map([], |r| r.get(0)).unwrap();
    r.map(Result::unwrap).collect()
}

#[test]
fn a_small_family_is_placed_by_the_click_itself() {
    let mut ed = Editor::new_in_memory().unwrap();
    click(&mut ed, "LoadSmall", 1.0);
    assert_eq!((families(&ed), placed(&ed)), (1, vec![1.0]));
    assert!(!pending("LoadSmall") && view().is_none());
}

#[test]
fn a_heavy_family_is_written_after_its_checks_as_one_undo_step_for_each_click() {
    let mut ed = Editor::new_in_memory().unwrap();
    let go = slow();
    click(&mut ed, "LoadHeavy", 1.0);
    click(&mut ed, "LoadHeavy", 2.0);
    assert!(step(&mut ed) && pending("LoadHeavy"));
    assert_eq!((families(&ed), ed.can_undo()), (0, false), "nothing is written while it is checked");
    go.send(()).unwrap();
    finish(&mut ed);
    assert_eq!((families(&ed), placed(&ed)), (1, vec![1.0, 2.0]), "in the order of the clicks");
    ed.undo();
    assert_eq!((families(&ed), placed(&ed)), (1, vec![1.0]));
    ed.undo();
    assert_eq!((families(&ed), placed(&ed)), (0, vec![]), "the family goes with its first instance");
    assert!(!ed.can_undo());
}

#[test]
fn a_task_shows_only_after_a_while_and_its_cancel_leaves_the_project_as_it_was() {
    let mut ed = Editor::new_in_memory().unwrap();
    let go = slow();
    click(&mut ed, "LoadStop", 1.0);
    assert!(view().is_none(), "a quick task never flickers");
    std::thread::sleep(Duration::from_millis(520));
    let v = view().expect("a long one is shown");
    assert_eq!(v.file.as_deref(), Some("LoadStop"));
    assert!(v.cancellable && v.elapsed >= SHOWN_AFTER);
    cancel();
    assert!(!step(&mut ed), "it lets go at once");
    let _ = go.send(());
    assert_eq!((families(&ed), ed.can_undo()), (0, false));
    assert!(ed.status.as_deref().is_some_and(|s| s.contains("LoadStop")), "{:?}", ed.status);
    // the same click afterwards works
    WAIT.with(|w| w.set(None));
    click(&mut ed, "LoadStop", 1.0);
    assert_eq!(placed(&ed), [1.0]);
}

#[test]
fn a_family_asked_for_in_one_project_is_not_written_into_the_next() {
    let mut ed = Editor::new_in_memory().unwrap();
    let go = slow();
    click(&mut ed, "LoadReset", 1.0);
    on_model_reset(&mut ed);
    let _ = go.send(());
    assert!(!step(&mut ed));
    assert_eq!(families(&ed), 0);
}

/// A level taken from the project while the family is checked: what became of its id decides.
fn level_meanwhile(name: &str, change: impl FnOnce(&mut Editor, i64)) -> (bool, Editor) {
    let mut ed = Editor::new_in_memory().unwrap();
    let id = ed.model.add_level("Watched", 30.0).unwrap();
    let go = slow();
    let wrote = std::rc::Rc::new(std::cell::Cell::new(false));
    let w = wrote.clone();
    let checks = new_family(&ed.model, name, &def(name));
    assert!(later_on(&ed.model, &[("level", id)], name, checks, move |_| w.set(true)));
    change(&mut ed, id);
    go.send(()).unwrap();
    finish(&mut ed);
    (wrote.get(), ed)
}

#[test]
fn an_id_given_to_another_element_meanwhile_is_not_written_to() {
    let (wrote, ed) = level_meanwhile("LoadReuse", |ed, id| {
        ed.model.undo().unwrap();
        assert_eq!(ed.model.add_level("Other", 40.0).unwrap(), id, "the id is given again");
    });
    assert!(!wrote);
    let why = crate::tr("warn.gone", &[]);
    assert!(ed.status.as_deref().is_some_and(|s| s.contains(&why) && s.contains("LoadReuse")), "{:?}", ed.status);
    let (wrote, _) = level_meanwhile("LoadGone", |ed, _| ed.model.undo().unwrap());
    assert!(!wrote, "the element is gone");
    let (wrote, _) = level_meanwhile("LoadEdited", |ed, id| {
        ed.model.sql().execute("UPDATE level SET name='Renamed' WHERE id=?1", [id]).unwrap();
    });
    assert!(wrote, "an edited element is the same one");
}

#[test]
fn a_family_put_down_again_is_no_longer_checked() {
    let ed = Editor::new_in_memory().unwrap();
    let _go = slow();
    warm(&ed, "LoadHand", &def("LoadHand"));
    assert!(pending("LoadHand"));
    warm(&ed, "LoadNext", &def("LoadNext"));
    assert!(!pending("LoadHand") && pending("LoadNext"));
}
