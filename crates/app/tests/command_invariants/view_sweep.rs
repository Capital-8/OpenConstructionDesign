// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Every command of the views, files, settings, help and assistant, pressed on a plan, in 3D, on
//! a sheet and on a drafting view in a small window. Per press, on a fresh app and thread:
//! - the picture changes: a view, a window, a message or a lit control; never nothing;
//! - a window it opens lies whole on the screen and goes away by Esc.
//! The lists of exceptions carry a reason each; an entry that is not needed fails.
use super::*;

/// Id prefixes of the commands pressed here.
const PRESSED: [&str; 9] = ["view.", "file.", "app.", "help.", "ai.", "ann.", "data.", "set.", "ui."];
const SMALL: egui::Vec2 = egui::vec2(800.0, 520.0);

/// (id, view or `*`, why the picture stays as it was).
const STILL: &[(&str, &str, &str)] = &[];
/// (id, why its window stays after Esc).
const KEEPS_WINDOW: &[(&str, &str)] = &[];

#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    Plan,
    D3,
    Sheet,
    Drafting,
}

fn app_on(on: On) -> EditorApp {
    let mut a = app_for(Scenario::Project);
    match on {
        On::Plan => {}
        On::D3 => a.view3d = true,
        On::Sheet => ddc_app::sheet_view::open(ec::ids(&a.ed.model, "sheet")[0]),
        On::Drafting => {
            let id = a.ed.model.add_drafting("Detail", 20.0).unwrap();
            a.ed.reload().unwrap();
            ddc_app::drafting_view::open(id);
        }
    }
    a
}

struct Stage {
    a: EditorApp,
    ctx: egui::Context,
    t: f64,
}

struct Shot {
    shapes: Vec<egui::epaint::ClippedShape>,
    windows: BTreeSet<String>,
    layers: Vec<(egui::LayerId, egui::Rect)>,
}

impl Stage {
    fn new(on: On) -> Self {
        Stage { a: app_on(on), ctx: new_ctx(), t: 0.0 }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Shot {
        self.t += 0.5;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SMALL)),
            time: Some(self.t),
            events,
            ..Default::default()
        };
        let a = &mut self.a;
        let out = self.ctx.run(input, |c| a.ui(c, None));
        let mut windows = BTreeSet::new();
        if let Some(u) = out.platform_output.accesskit_update {
            let root = u.tree.as_ref().map(|tr| tr.root);
            for (id, node) in u.nodes {
                if node.role() == accesskit::Role::Window && Some(id) != root {
                    windows.insert(node.label().unwrap_or("").to_string());
                }
            }
        }
        if self.ctx.memory(|m| m.top_modal_layer()).is_some() {
            windows.insert("<modal>".into());
        }
        let layers = self.ctx.memory(|m| {
            let ids = m.areas().visible_layer_ids();
            ids.into_iter().filter_map(|l| m.area_rect(l.id).map(|r| (l, r))).collect()
        });
        Shot { shapes: out.shapes, windows, layers }
    }

    /// Frames until two in a row draw the same picture.
    fn rest(&mut self) -> Option<Shot> {
        let mut last = self.frame(vec![]);
        for _ in 0..20 {
            let next = self.frame(vec![]);
            if next.shapes == last.shapes {
                return Some(next);
            }
            last = next;
        }
        None
    }

    fn esc(&mut self) {
        for pressed in [true, false] {
            self.frame(vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    }
}

fn press(id: &str, on: On) -> Vec<String> {
    let tag = format!("{on:?}[{id}]");
    let mut s = Stage::new(on);
    let Some(was) = s.rest() else {
        return vec![format!("{tag}: the view never comes to rest")];
    };
    s.a.run(id);
    let shots: Vec<Shot> = (0..4).map(|_| s.frame(vec![])).collect();
    let mut bad = vec![];

    let still = shots.iter().all(|x| x.shapes == was.shapes);
    let listed = STILL.iter().any(|(k, v, _)| *k == id && (*v == "*" || *v == format!("{on:?}")));
    if still && !listed {
        bad.push(format!("{tag}: nothing on the screen changed"));
    } else if listed && !still {
        bad.push(format!("{tag}: the screen changed, remove it from STILL"));
    }

    let now = shots.last().unwrap();
    let opened: Vec<&String> = now.windows.difference(&was.windows).collect();
    if opened.is_empty() {
        return bad;
    }
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, SMALL).expand(1.0);
    for (l, r) in &now.layers {
        let new = !was.layers.iter().any(|(k, _)| k == l);
        if new && l.order != egui::Order::Tooltip && !screen.contains_rect(*r) {
            bad.push(format!("{tag}: {opened:?} lies at {r:?}, off the screen"));
        }
    }
    let opened: Vec<String> = opened.into_iter().cloned().collect();
    // a list or a field in the window may take the first press
    for _ in 0..3 {
        s.esc();
    }
    let left = s.frame(vec![]).windows;
    let stays: Vec<&String> = opened.iter().filter(|w| left.contains(*w)).collect();
    let keeps = KEEPS_WINDOW.iter().any(|(k, _)| *k == id);
    if !stays.is_empty() && !keeps {
        bad.push(format!("{tag}: {stays:?} stays after Esc"));
    } else if stays.is_empty() && keeps {
        bad.push(format!("{tag}: Esc closes it, remove it from KEEPS_WINDOW"));
    }
    bad
}

fn press_all(on: On) {
    isolate();
    let ids: Vec<String> =
        swept().into_iter().filter(|id| PRESSED.iter().any(|p| id.starts_with(p))).collect();
    let mut bad = vec![];
    for chunk in ids.chunks(PAR) {
        let runs: Vec<_> = chunk
            .iter()
            .map(|id| {
                let id2 = id.clone();
                (id.clone(), on_thread(format!("press:{on:?}:{id}"), move || press(&id2, on)))
            })
            .collect();
        for (id, h) in runs {
            match h.join() {
                Ok(v) => bad.extend(v),
                Err(p) => bad.push(format!("{on:?}[{id}]: panicked: {}", panic_text(&*p))),
            }
        }
    }
    eprintln!("commands pressed on {on:?}: {}", ids.len());
    assert!(bad.is_empty(), "{} faults:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn view_commands_answer_on_a_plan() {
    press_all(On::Plan);
}

#[test]
fn view_commands_answer_in_3d() {
    press_all(On::D3);
}

#[test]
fn view_commands_answer_on_a_sheet() {
    press_all(On::Sheet);
}

#[test]
fn view_commands_answer_on_a_drafting_view() {
    press_all(On::Drafting);
}

/// The sweep sees a command that does nothing: a handler that is empty fails on every view.
#[test]
fn an_empty_handler_is_caught() {
    isolate();
    for on in [On::Plan, On::D3, On::Sheet, On::Drafting] {
        let same = on_thread(format!("press.self.{on:?}"), move || {
            let mut s = Stage::new(on);
            s.a.register_command("view.zoom_fit", |_| {});
            let was = s.rest().expect("the view comes to rest");
            s.a.run("view.zoom_fit");
            (0..4).all(|_| s.frame(vec![]).shapes == was.shapes)
        });
        assert!(same.join().unwrap(), "{on:?}: the picture moves by itself");
    }
}
