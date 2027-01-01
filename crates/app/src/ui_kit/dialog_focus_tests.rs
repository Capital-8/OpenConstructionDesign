// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Where the keyboard stands when a dialog opens.

use super::*;
use ddc_ui::theme::{Density, Mode, Theme};
use ddc_ui::widgets::field::TextField;
use egui::{Event, Key, Modifiers};
use crate::shell::EditorApp;

type Draw = fn(&mut EditorApp, &egui::Context);

/// Two frames of a dialog drawn by `draw`; what has the focus and what `draw` named.
fn opened(draw: impl Fn(&mut egui::Ui, &Theme) -> egui::Id) -> (Option<egui::Id>, egui::Id) {
    let ctx = egui::Context::default();
    let mut th = Theme::new(Mode::Light, Density::Compact);
    let mut named = egui::Id::NULL;
    for _ in 0..3 {
        let _ = ctx.run(Default::default(), |c| {
            th.apply(c);
            keys_frame_begin(c, false);
            let mut open = true;
            Dialog::new("t.focus", "T", DialogSize::Form).open(&mut open).show(c, |ui| named = draw(ui, &th));
        });
    }
    (ctx.memory(|m| m.focused()), named)
}

#[test]
fn the_first_field_of_a_dialog_has_the_focus() {
    let (on, first) = opened(|ui, th| {
        let (mut a, mut b) = (String::new(), String::new());
        let first = TextField::new(&mut a).id_salt("a").show(ui, th).response.id;
        TextField::new(&mut b).id_salt("b").show(ui, th);
        cancel_button(ui, "Cancel");
        first
    });
    assert_eq!(on, Some(first));
}

#[test]
fn a_dialog_that_only_confirms_a_removal_starts_on_the_safe_button() {
    let (on, safe) = opened(|ui, _| {
        confirm_danger_button(ui, "Delete", true);
        cancel_button(ui, "Cancel").id
    });
    assert_eq!(on, Some(safe));
}

#[test]
fn a_dialog_with_neither_takes_no_focus() {
    let (on, _) = opened(|ui, _| cancel_button(ui, "Close").id);
    assert_eq!(on, None);
}

struct Form {
    ctx: egui::Context,
    th: Theme,
    open: bool,
    ran: bool,
    text: String,
}

impl Form {
    fn new() -> Self {
        let th = Theme::new(Mode::Light, Density::Compact);
        let mut f = Form { ctx: egui::Context::default(), th, open: true, ran: false, text: String::new() };
        for _ in 0..3 {
            f.frame(vec![]);
        }
        f
    }

    fn frame(&mut self, events: Vec<Event>) {
        let Form { ctx, th, open, ran, text } = self;
        let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |c| {
            th.apply(c);
            keys_frame_begin(c, false);
            if *open {
                Dialog::new("t.form", "T", DialogSize::Form).open(open).show(c, |ui| {
                    TextField::new(text).id_salt("name").show(ui, th);
                    *ran |= primary_action(ui, "Create", None);
                    cancel_button(ui, "Cancel");
                });
            }
        });
    }

    fn press(&mut self, key: Key) {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.frame(vec![event(true)]);
        self.frame(vec![event(false)]);
        self.frame(vec![]);
    }
}

#[test]
fn enter_and_esc_work_from_the_field_a_form_opens_on() {
    let mut f = Form::new();
    f.press(Key::Enter);
    assert!(f.ran, "Enter is the main button");
    let mut f = Form::new();
    f.press(Key::Escape);
    assert!(!f.open, "one Esc closes an untouched form");
}

#[test]
fn esc_asks_before_typed_text_is_lost() {
    let mut f = Form::new();
    f.frame(vec![Event::Text("x".into())]);
    f.frame(vec![]);
    f.press(Key::Escape); // leaves the field
    f.press(Key::Escape); // asks
    assert!(f.open && f.text == "x");
    f.press(Key::Escape); // back to the form
    assert!(f.open);
}

#[test]
fn tab_walks_the_button_row_as_it_is_read() {
    let ctx = egui::Context::default();
    let mut th = Theme::new(Mode::Light, Density::Compact);
    let mut ids = [egui::Id::NULL; 4];
    let mut text = String::new();
    let mut frame = |events: Vec<Event>, ids: &mut [egui::Id; 4]| {
        let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |c| {
            th.apply(c);
            keys_frame_begin(c, false);
            Dialog::new("t.row", "T", DialogSize::Form).show(c, |ui| {
                ids[0] = TextField::new(&mut text).id_salt("a").show(ui, &th).response.id;
                dialog_footer(ui, |ui| {
                    // drawn from the far end: read as Other, Cancel, Create
                    primary_action(ui, "Create", None);
                    let drawn = ui.ctx().data(|d| d.get_temp::<Vec<egui::Id>>(row_id()));
                    ids[3] = drawn.and_then(|v| v.first().copied()).unwrap_or(ids[3]);
                    ids[2] = cancel_button(ui, "Cancel").id;
                    ids[1] = secondary_button(ui, "Other").id;
                });
            });
        });
    };
    for _ in 0..3 {
        frame(vec![], &mut ids);
    }
    let mut walk = |shift: bool, ids: &mut [egui::Id; 4]| {
        let modifiers = Modifiers { shift, ..Default::default() };
        let event = |pressed| Event::Key { key: Key::Tab, physical_key: None, pressed, repeat: false, modifiers };
        frame(vec![event(true)], ids);
        frame(vec![event(false)], ids);
        frame(vec![], ids);
        ctx.memory(|m| m.focused())
    };
    let forward: Vec<_> = (0..4).map(|_| walk(false, &mut ids)).collect();
    assert_eq!(forward, [Some(ids[1]), Some(ids[2]), Some(ids[3]), Some(ids[0])]);
    walk(false, &mut ids);
    walk(false, &mut ids);
    assert_eq!(walk(true, &mut ids), Some(ids[1]), "Shift+Tab goes back along the row");
}

#[test]
fn a_window_that_holds_a_draft_asks_without_a_main_button() {
    let ctx = egui::Context::default();
    let mut th = Theme::new(Mode::Light, Density::Compact);
    let mut open = true;
    let mut frame = |events: Vec<Event>, open: &mut bool| {
        let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |c| {
            th.apply(c);
            keys_frame_begin(c, false);
            if *open {
                Dialog::new("t.draft", "T", DialogSize::Form).open(open).holds_text(true).show(c, |ui| {
                    cancel_button(ui, "Close");
                });
            }
        });
    };
    for _ in 0..3 {
        frame(vec![], &mut open);
    }
    let modifiers = Modifiers::NONE;
    frame(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers }], &mut open);
    frame(vec![], &mut open);
    assert!(open);
}

/// Windows of the layout coverage list that a command opens, with the key of each.
const WINDOWS: [(&str, &str); 11] = [
    ("file.deliver", "deliver"),
    ("mep.browser", "mep.browser"),
    ("mgr.materials", "view.materials"),
    ("mgr.object_styles", "view.styles"),
    ("ai.mcp_settings", "mcp.settings"),
    ("data.clash", "clash"),
    ("data.coordination", "coordination"),
    ("site.properties", "topo_site"),
    ("site.survey_point", "survey_point"),
    ("str.rebar_schedule", "rebar.schedule"),
    ("view.print_sheets", "sheet_print"),
];

/// Windows that keep their own rule, each with the reason.
const EXCEPTIONS: [(&str, &str); 0] = [];

/// One open window: its first field has the focus, Tab goes on downwards, one Esc closes it.
fn worked(name: &str, id: Id, a: &mut EditorApp, own_frame: bool, draw: Draw, bad: &mut Vec<String>) {
    let ctx = egui::Context::default();
    let mut th = Theme::new(Mode::Light, Density::Compact);
    let mut frame = |events: Vec<Event>| {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let raw = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let _ = ctx.run(raw, |c| {
            if own_frame {
                th.apply(c);
                keys_frame_begin(c, false);
            }
            draw(a, c);
        });
    };
    let press = |key| {
        let modifiers = Modifiers::NONE;
        vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]
    };
    for _ in 0..4 {
        frame(vec![]);
    }
    let layer = LayerId::new(Order::Middle, id);
    let up = || ctx.memory(|m| m.areas().visible_last_frame(&layer));
    if !up() {
        bad.push(format!("{name}: no window"));
        return;
    }
    let focused = || ctx.memory(|m| m.focused()).and_then(|f| ctx.read_response(f));
    if let Some(field) = ctx.data(|d| d.get_temp::<Id>(auto_id(id))) {
        if ctx.memory(|m| m.focused()) != Some(field) {
            bad.push(format!("{name}: the first field has no focus"));
        }
        let first = focused().map(|r| r.rect);
        frame(press(Key::Tab));
        frame(vec![]);
        match (first, focused()) {
            (Some(a), Some(b)) if b.layer_id == layer && b.rect.center().y < a.top() => {
                bad.push(format!("{name}: Tab goes upwards"))
            }
            (_, None) => bad.push(format!("{name}: Tab loses the focus")),
            _ => {}
        }
    }
    frame(press(Key::Escape));
    frame(vec![]);
    frame(vec![]);
    if up() {
        bad.push(format!("{name}: Esc does not close"));
    }
}

/// Focus on the first field, Tab downwards from it, one Esc closes. Enter is not pressed here:
/// in some of these windows it prints or writes a file.
#[test]
fn every_listed_window_is_worked_from_the_keyboard() {
    let mut bad = vec![];
    for (cmd, key) in WINDOWS {
        if EXCEPTIONS.iter().any(|(k, _)| *k == key) {
            continue;
        }
        let mut a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        if key == "sheet_print" {
            a.ed.model.add_sheet(&ddc_model::SheetDef::new("1", "Plan")).unwrap();
        }
        a.run(cmd);
        let id = egui::Id::new(("ddc.dialog", key));
        worked(cmd, id, &mut a, false, |a, c| a.ui(c, None), &mut bad);
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Enter presses the main button of a window, and no window has both that and a text of
/// several lines, where Enter starts a new line.
#[test]
fn no_window_with_a_multi_line_field_takes_enter() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut open, mut bad) = (vec![src], vec![]);
    while let Some(dir) = open.pop() {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                open.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let name = path.to_string_lossy().replace('\\', "/");
            if !name.ends_with("dialog_focus_tests.rs")
                && text.contains("TextEdit::multiline")
                && text.contains("primary_action")
            {
                bad.push(name);
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// A window drawn by its own function: name, key, how it opens, how it is drawn. A key that
/// starts with `=` is the window's own id.
type Own = (&'static str, &'static str, fn(&mut EditorApp), Draw);

const OWN: [Own; 22] = [
    ("family editor", "family_editor", |a| crate::family_editor::open_for_layout(a), |a, c| crate::family_editor::windows(c, a)),
    (
        "wall type editor",
        "wall_type_editor",
        |a| {
            let sql = "SELECT id FROM wall_type LIMIT 1";
            let id: i64 = a.ed.model.sql().query_row(sql, [], |r| r.get(0)).unwrap();
            crate::shell::panels::wall_type_editor::open(&a.ed.model, id, a.ed.tool.units);
        },
        |a, c| crate::shell::panels::wall_type_editor::show(c, &a.sh.theme, &a.sh.cat, false, &mut a.ed),
    ),
    ("circuits", "mep.circuits", |a| crate::circuit_edit::open_for_layout(a), |a, c| crate::circuit_edit::window(a, c)),
    ("country values", "country.values", |a| crate::country_values::open_for_layout(a, "de", 0), |a, c| crate::country_values::window(a, c)),
    ("hvac values", "hvac.values", |a| crate::hvac_values::open_for_layout(a, "de"), |a, c| crate::hvac_values::window(a, c)),
    ("drawing quality", "r3.drawq", |_| crate::range_ui::open_tab_for_layout(0), |a, c| crate::range_ui::frame(a, c)),
    ("view templates", "=f5.templates.win", |a| crate::view_gfx_ui::open_templates_for_layout(&a.ed, false), |a, c| crate::view_gfx_ui::frame(a, c)),
    ("visibility", "view.vv", |_| crate::view_gfx_ui::open_vv_for_layout(false), |a, c| crate::view_gfx_ui::frame(a, c)),
    ("go to view", "view_cmds.goto", |_| crate::view_cmds::open_goto_for_layout(""), |a, c| crate::view_cmds::frame(a, c)),
    ("query", "view_cmds.query", |_| crate::query_win::open_for_layout(""), |a, c| crate::query_win::frame(a, c)),
    ("scripts", "view_cmds.scripts", |_| crate::scripts_win::open_for_layout(None, None), |a, c| crate::scripts_win::frame(a, c)),
    ("find", "find_replace.find", |_| crate::find_replace::open_for_layout(false, "", ""), |a, c| crate::find_replace::frame(a, c)),
    ("project information", "=ddc.f7.info", |a| crate::data_ui::open_for_layout(a, "info"), |a, c| crate::data_ui::frame(a, c)),
    ("work plane", "workplane", |a| crate::edit3d::wp_win::open_for_layout(a), |a, c| crate::edit3d::wp_win::frame(a, c)),
    ("explain", "explain", |_| crate::explain_ui::open_for_layout(), |a, c| crate::explain_ui::frame(a, c)),
    ("generator rules", "gen_rules", |_| crate::gen_rules_ui::open_for_layout(None, 0), |a, c| crate::gen_rules_ui::frame(a, c)),
    ("where is", "where_is", |_| crate::where_is::open_for_layout(""), |a, c| crate::where_is::frame(a, c)),
    ("share picture", "share_picture", |a| crate::star::share::open_empty(a), |a, c| crate::star::share::frame(a, c)),
    (
        "sheet numbers",
        "sheet_numbers",
        |a| {
            let sheet = a.ed.model.add_sheet(&ddc_model::SheetDef::new("7", "1")).unwrap();
            let w = crate::sheet_view::NumbersWin::new(&a.ed, vec![sheet]);
            crate::sheet_view::with(|s| s.numbers = Some(w));
        },
        |a, c| crate::sheet_view::windows(c, a),
    ),
    (
        "pen sets",
        "pen_sets",
        |a| {
            let d = crate::sheet_view::DsetDialog::with_pen_editor(&a.ed.model, false);
            crate::sheet_view::with(|s| s.dset = Some(d));
        },
        |a, c| crate::sheet_view::windows(c, a),
    ),
    (
        "dwg layers",
        "dwg_layers",
        |a| {
            let w = crate::sheet_view::LayersWin::new(&a.ed, false);
            crate::sheet_view::with(|s| s.layers = Some(w));
        },
        |a, c| crate::sheet_view::windows(c, a),
    ),
    (
        "tag types",
        "tag_types",
        |a| crate::modify_tools::tag_types_ui::open(&a.ed, &[]),
        |a, c| crate::modify_tools::tag_types_ui::show(c, &mut a.ed),
    ),
];

#[test]
fn every_window_with_its_own_function_is_worked_from_the_keyboard() {
    let mut bad = vec![];
    for (name, key, open, draw) in OWN {
        let mut a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        open(&mut a);
        let id = match key.strip_prefix('=') {
            Some(own) => egui::Id::new(own),
            None => egui::Id::new(("ddc.dialog", key)),
        };
        worked(name, id, &mut a, true, draw, &mut bad);
        // the sheet windows live on the thread: the next one starts without them
        crate::sheet_view::with(|s| (s.numbers, s.dset, s.layers) = (None, None, None));
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
