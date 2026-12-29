// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! In every window of the contract: a number field with a refused text holds the window's action
//! back. The press on the primary button leaves the window open and goes back to the field.

use super::turned::{Window, WINDOWS_1, WINDOWS_2, WINDOWS_3, WINDOWS_4, WINDOWS_5, WINDOWS_6};
use super::*;
use ddc_ui::widgets::field::held_in;
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use std::sync::{Arc, Mutex, PoisonError};

/// Most fields tried in one window: a table repeats the same field in every row.
const MOST: usize = 12;

/// Windows whose primary button takes no number: it works at once.
const AT_ONCE: [&str; 3] = ["annot.legend", "mep.browser", "mgr.pointcloud"];

#[derive(Default)]
struct Driven {
    seen: std::collections::HashSet<egui::Id>,
    /// Number fields that kept a refused text, and primary buttons pressed over them.
    fields: usize,
    presses: usize,
    faults: Vec<String>,
}

thread_local! {
    static DRIVEN: std::cell::RefCell<Option<Arc<Mutex<Driven>>>> = const { std::cell::RefCell::new(None) };
}

fn accent_fills(s: &egui::Shape, accent: egui::Color32, out: &mut Vec<egui::Rect>) {
    match s {
        egui::Shape::Rect(r) if r.fill == accent => out.push(r.rect),
        egui::Shape::Vec(v) => v.iter().for_each(|s| accent_fills(s, accent, out)),
        _ => {}
    }
}

/// Types letters into each field of the window just probed and presses its primary button.
pub(super) fn drive(ctx: &egui::Context, th: &mut Theme, id: egui::Id, screen: (f32, f32), first: &Probe, frame: &mut dyn FnMut(&egui::Context)) {
    let Some(into) = DRIVEN.with(|d| d.borrow().clone()) else { return };
    let mut into = into.lock().unwrap_or_else(PoisonError::into_inner);
    if first.inner.is_none() || !into.seen.insert(id) {
        return;
    }
    let open = (first.controls.iter().enumerate())
        .filter(|(i, c)| c.role == accesskit::Role::TextInput && !c.clipped_out && !first.covered[*i])
        .filter_map(|(i, c)| first.ctl_layer[i].filter(|l| l.id == id).map(|l| (c.id, c.rect, c.label.clone(), l)));
    let fields: Vec<_> = open.take(MOST).collect();
    let mut go = |events: Vec<Event>| pass_on(ctx, th, id, screen, events, frame);
    let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let key = |key, pressed, modifiers| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
    for (field, rect, label, layer) in fields {
        let at = Pos2::new(rect.left() + rect.width() * 0.4, rect.center().y);
        go(vec![Event::PointerMoved(at)]);
        go(vec![press(at, true)]);
        go(vec![press(at, false)]);
        go(vec![key(Key::A, true, Modifiers::COMMAND), key(Key::A, false, Modifiers::COMMAND)]);
        go(vec![Event::Text("abc".into())]);
        go(vec![key(Key::Tab, true, Modifiers::NONE), key(Key::Tab, false, Modifiers::NONE)]);
        let now = go(vec![]);
        let held = |ctx: &egui::Context| held_in(ctx, layer).iter().any(|h| h.value() == field);
        if !held(ctx) {
            continue; // a name or a search takes letters
        }
        into.fields += 1;
        let accent = ddc_ui::theme::sem_of(ctx).accent;
        let mut fills = vec![];
        now.shapes.iter().for_each(|s| accent_fills(s, accent, &mut fills));
        let button = now.controls.iter().enumerate().find(|(i, c)| {
            c.role == accesskit::Role::Button
                && !now.covered[*i]
                && now.ctl_layer[*i] == Some(layer)
                && fills.iter().any(|f| (f.min - c.rect.min).length() < 1.5 && (f.max - c.rect.max).length() < 1.5)
        });
        let at_once = AT_ONCE.iter().any(|k| egui::Id::new(("ddc.dialog", *k)) == id);
        if let Some((_, b)) = button.filter(|_| !at_once) {
            into.presses += 1;
            let (name, at) = (b.label.clone(), b.rect.center());
            go(vec![Event::PointerMoved(at)]);
            go(vec![press(at, true)]);
            go(vec![press(at, false)]);
            go(vec![]);
            let shown = ctx.memory(|m| m.areas().is_visible(&layer));
            let focus = ctx.memory(|m| m.focused()).is_some_and(|f| f.value() == field);
            if !shown || !held(ctx) || !focus {
                into.faults.push(format!("{name:?} over a refused {label:?}: open {shown}, kept {}, focus {focus}", held(ctx)));
            }
            if !shown {
                return;
            }
            // Enter in the field, and with the focus nowhere, is an action of the window too
            for leave in [false, true] {
                if leave {
                    if let Some(f) = ctx.memory(|m| m.focused()) {
                        ctx.memory_mut(|m| m.surrender_focus(f));
                    }
                    go(vec![]);
                }
                go(vec![key(Key::Enter, true, Modifiers::NONE), key(Key::Enter, false, Modifiers::NONE)]);
                go(vec![]);
                if !ctx.memory(|m| m.areas().is_visible(&layer)) || !held(ctx) {
                    into.faults.push(format!("Enter ran over a refused {label:?}, left {leave}"));
                    return;
                }
            }
        }
        // Esc takes the field back; the click goes to where the action has scrolled it
        // half a second: longer than the scroll to the field runs
        for _ in 0..30 {
            go(vec![]);
        }
        let now = go(vec![]);
        let at = now.controls.iter().find(|c| c.id == field).map_or(at, |c| Pos2::new(c.rect.left() + c.rect.width() * 0.4, c.rect.center().y));
        go(vec![Event::PointerMoved(at)]);
        go(vec![press(at, true)]);
        go(vec![press(at, false)]);
        let focus = ctx.memory(|m| m.focused()).is_some_and(|f| f.value() == field);
        go(vec![key(Key::Escape, true, Modifiers::NONE), key(Key::Escape, false, Modifiers::NONE)]);
        go(vec![]);
        if held(ctx) {
            into.faults.push(format!("Esc left the refused text in {label:?}, focus {focus}"));
        }
        if !ctx.memory(|m| m.areas().is_visible(&layer)) {
            return;
        }
    }
}

fn check(lists: &[&[Window]]) {
    let (mut bad, mut fields, mut presses) = (vec![], 0, 0);
    for (name, open) in lists.iter().flat_map(|l| l.iter()) {
        let open = *open;
        let seen = Arc::new(Mutex::new(Driven::default()));
        let into = seen.clone();
        let work = move || {
            crate::file_pick::script_picks(vec![]);
            DRIVEN.with(|d| *d.borrow_mut() = Some(into));
            crate::with_test_locale(Lang::Ar, open);
        };
        // the window's own checks run elsewhere: typing into it may well end them here
        let ended = std::thread::scope(|s| {
            crate::jobs::spawn_scoped_sized(s, "held-window", 16 << 20, work).expect("a thread").join().is_ok()
        });
        let seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
        eprintln!("HELD {name}: {} number fields, {} presses, own checks to the end {ended}", seen.fields, seen.presses);
        fields += seen.fields;
        presses += seen.presses;
        bad.extend(seen.faults.iter().map(|f| format!("{name}: {f}")));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(fields > 0 && presses > 0, "nothing was tried: {fields} fields, {presses} presses");
}

#[test]
fn a_refused_number_holds_the_action_of_every_window() {
    check(&[WINDOWS_1, WINDOWS_2, WINDOWS_3, WINDOWS_4, WINDOWS_5, WINDOWS_6]);
}
