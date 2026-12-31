// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A selection or drawing command that ran and changed nothing says why and what to do. The one
//! place is `EditorApp::run_as`, so every route (ribbon, palette, shortcut, command line) gets it.
use super::EditorApp;
use crate::status::Severity;

/// What a command can change that a person would see: the model, the status line, the toasts,
/// the selection, the running tool, the view and the windows the command may open.
#[derive(PartialEq)]
pub(super) struct Probe {
    pushes: u64,
    seq: u64,
    status: Option<String>,
    toasts: usize,
    selection: u64,
    /// The Reinforcement host pick and form: a pick waiting for hosts is an effect.
    rebar: (bool, bool),
    step: Option<(String, String)>,
    command: Option<&'static str>,
    armed: (bool, bool),
    view: (bool, bool, String),
    /// What hide, isolate and reveal change: it is in no other field.
    hidden: crate::isolate::VisKey,
    /// The same of the 3D view alone: its saved view and categories.
    hidden_3d: (u64, bool),
    windows: [bool; 7],
    dirty: bool,
}

fn selection_hash(sel: &[crate::editor::Sel]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    sel.hash(&mut h);
    h.finish()
}

pub(super) fn probe(a: &EditorApp) -> Probe {
    Probe {
        pushes: a.ed.pushes,
        seq: a.ed.status_seq,
        status: a.ed.status.clone(),
        toasts: a.sh.toasts.history.len(),
        selection: selection_hash(&a.ed.selection),
        rebar: crate::rebar_ui::activity(),
        step: a.step_hint(),
        command: a.active_command(),
        armed: (a.ed.tool_armed(), a.ed.opening_mode),
        view: (a.view3d, a.section.is_some(), a.layout.to_string()),
        hidden: a.plan.b.vis.key(),
        hidden_3d: (a.view.nav.hidden_rev, a.view.nav.temp.is_some()),
        windows: [
            crate::ui_kit::modal_up(),
            a.settings_open,
            a.import_open,
            a.autosave_open,
            a.warnings_open,
            a.sh.palette.open,
            a.level_edit.is_some(),
        ],
        dirty: a.ed.is_dirty(),
    }
}

/// Why `id` has nothing to do now, in the interface language: the command is then not run.
pub(super) fn idle(a: &EditorApp, id: &str) -> Option<String> {
    let key = match id {
        "file.import_again" if crate::open::nothing_changed(a) => "off_why.empty",
        "file.open_kept" | "file.show_kept" if crate::project_ui::nothing_kept(a, id) => "off_why.empty",
        "file.ifc_replace_original" if crate::save::no_ifc_original(a) => "off_why.empty",
        "app.messages" if a.sh.toasts.history.is_empty() => "off_why.empty",
        "view.gfx_auto" => {
            use ddc_render::graphics::PerfLevel::Auto;
            let set = a.prefs.gfx_level == Auto.key() && a.view.gfx.level == Auto;
            set.then_some("off_why.done")?
        }
        "view.reveal_3d" => {
            let (n, v) = (&a.view.nav, &a.plan.b.vis);
            let shown = n.temp.is_none() && n.view_hidden.is_empty() && !v.temp_on();
            let kept = || a.ed.model.view_hidden(ddc_model::ViewKey::ThreeD).is_ok_and(|h| !h.is_empty());
            if !(shown && v.parts.is_empty() && v.links.is_empty()) || !n.rule_hidden().is_empty() || kept() {
                return None;
            }
            return Some(a.sh.cat.tf("cmd_noeffect.hidden", &[("name", a.label(id).as_str())]));
        }
        _ if id == super::status_bar::perf_cmd(a.view.gfx.level) && a.prefs.gfx_level == a.view.gfx.level.key() => "off_why.done",
        _ if id == super::status_bar::style_cmd(a.view.nav.style) && style_in_sight(a) => "off_why.done",
        _ => crate::ai::ui::idle_why(a, id)?,
    };
    Some(why(a, id, key))
}

/// The active view is the main 3D view and draws in the style picked for it.
fn style_in_sight(a: &EditorApp) -> bool {
    use crate::view_panes::Src;
    let covered = a.section.is_some() || crate::sheet_view::active().is_some() || crate::drafting_view::active().is_some();
    let (p, style) = (&a.panes, a.view.nav.style);
    let pane = !p.on || (p.active_src() == Src::D3(p.main) && p.main_pane().is_some_and(|i| p.panes[i].style == style));
    a.view3d && !covered && a.view.nav.focus.is_none() && pane
}

fn why(a: &EditorApp, id: &str, key: &str) -> String {
    format!("{}: {}", a.label(id), a.sh.cat.t(key))
}

impl EditorApp {
    /// Says what command `id` came to when the screen itself does not show it.
    pub(crate) fn say_outcome(&mut self, id: &str, key: &str) {
        let msg = why(self, id, key);
        self.ed.say(Severity::Info, msg);
    }

    /// Commands that act on a selection or start a drawing or modify tool; toggles, dialogs, file
    /// and view commands are not watched (their effect is not in the probe).
    pub(super) fn watched(&self, id: &str) -> bool {
        if ["view.", "file.", "app.", "ai.", "mgr.", "ui."].iter().any(|p| id.starts_with(p)) {
            return false;
        }
        let id = self.sh.reg.resolve(id);
        self.sh.reg.get(id).is_some_and(|c| c.repeatable || !c.context.is_empty())
    }

    /// Key and arguments of the reason `id` did nothing now.
    fn no_effect_reason(&self, id: &str) -> (&'static str, Vec<(&'static str, String)>) {
        let name = ("name", self.label(id));
        // it works on what is hidden, not on the selection
        if matches!(self.sh.reg.resolve(id), "mod.reveal" | "mod.apply_hide") {
            return ("cmd_noeffect.hidden", vec![name]);
        }
        let ctx = self.sh.reg.get(self.sh.reg.resolve(id)).map(|c| c.context.clone()).unwrap_or_default();
        if !ctx.is_empty() {
            match self.selection_category() {
                None => return ("cmd_noeffect.select", vec![name]),
                Some((cat, what)) => {
                    let fits = ctx.iter().any(|k| k == "*" || *k == cat)
                        && !ctx.iter().any(|k| k.strip_prefix('!') == Some(cat.as_str()));
                    if !fits {
                        return ("cmd_noeffect.type", vec![name, ("what", what)]);
                    }
                }
            }
        }
        let pinned = |s: &crate::editor::Sel| {
            crate::clip_tools::sel_item(*s).is_some_and(|(k, id)| self.ed.model.is_pinned(&k, id).unwrap_or(false))
        };
        if !ctx.is_empty() && self.ed.selection.iter().any(pinned) {
            return ("cmd_noeffect.pinned", vec![name]);
        }
        if self.ed.levels().is_empty() {
            return ("cmd_noeffect.level", vec![name]);
        }
        ("cmd_noeffect.none", vec![name])
    }

    /// A drawing tool whose result the active view would not show says so as it starts.
    pub(super) fn warn_unseen(&mut self, id: &str, was_active: bool) {
        let id = self.sh.reg.resolve(id).to_string();
        let cat = match id.as_str() {
            "arch.wall" | "str.wall" => "wall",
            "arch.door" => "door",
            "arch.window" => "window",
            "arch.floor" => "slab",
            "arch.roof" => "roof",
            "arch.ceiling" => "ceiling",
            "arch.column" => "col",
            "arch.stair" => "stair",
            "arch.railing" => "railing",
            "arch.room" => "room",
            _ => return,
        };
        if was_active || self.active_command() != Some(id.as_str()) {
            return;
        }
        let view = crate::view_gfx_ui::active_view(self);
        let off = crate::view_gfx_ui::layer(&self.ed, view).paint.hidden_cats.iter().any(|c| c == cat);
        let isolated = !self.view3d && self.section.is_none() && matches!(self.plan.b.vis.temp, crate::isolate::Temp::Isolate(_));
        let key = match (off, isolated) {
            (true, _) => "cmd_noeffect.cat_hidden",
            (false, true) => "cmd_noeffect.isolated",
            _ => return,
        };
        let msg = self.sh.cat.tf(key, &[("name", self.label(&id).as_str())]);
        self.ed.say(Severity::Refusal, msg);
    }

    /// After `id` ran: when it succeeded and nothing a person could see changed, say why.
    pub(super) fn explain_no_effect(&mut self, id: &str, before: Option<&Probe>, was_active: bool) {
        if was_active || before.is_none_or(|b| *b != probe(self)) {
            return;
        }
        let (key, args) = self.no_effect_reason(id);
        let args: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let msg = self.sh.cat.tf(key, &args);
        self.ed.say(Severity::Refusal, msg);
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::Sel;
    use crate::status::Severity;
    use ddc_ui::i18n::Lang;

    fn app() -> crate::shell::EditorApp {
        crate::file_pick::script_picks(vec![]);
        crate::layout_contract::app_in(Lang::En)
    }

    fn room(a: &mut crate::shell::EditorApp) -> i64 {
        crate::modify_tools::tests::walls(&mut a.ed, &[((0.0, 0.0), (4.0, 0.0))]);
        a.ed.walls[0].id
    }

    /// A selection command with nothing selected that does nothing says so and what to do.
    #[test]
    fn nothing_selected_is_said() {
        let mut a = app();
        let seq = a.ed.status_seq;
        assert!(a.run_as("mod.join", |_| true));
        assert!(a.ed.status_seq > seq, "the silent command left no toast");
        let s = a.ed.status.clone().unwrap_or_default();
        assert!(!s.contains("cmd_noeffect"), "raw key: {s}");
        assert!(s.to_lowercase().contains("select"), "no hint what to do: {s}");
        assert_eq!(a.ed.status_severity(), Some(Severity::Refusal));
    }

    /// A command for another element type names the selection and does not run silently.
    #[test]
    fn wrong_element_type_is_said() {
        let mut a = app();
        let w = room(&mut a);
        a.ed.selection = vec![Sel::Wall(w)];
        let seq = a.ed.status_seq;
        assert!(a.run_as("edit.flip_hand", |_| true));
        assert!(a.ed.status_seq > seq, "the silent command left no toast");
        let s = a.ed.status.clone().unwrap_or_default();
        assert!(!s.contains("cmd_noeffect"), "raw key: {s}");
        assert!(s.contains(&a.sh.cat.t("selcat.wall")), "does not name the selected type: {s}");
    }

    /// A command that did something stays quiet, and so does one that is already running.
    #[test]
    fn a_command_with_an_effect_adds_no_reason() {
        let mut a = app();
        let w = room(&mut a);
        a.ed.selection = vec![Sel::Wall(w)];
        let seq = a.ed.status_seq;
        assert!(a.run("mod.move"));
        assert_eq!(a.ed.status_seq, seq, "{:?}", a.ed.status);
        assert!(a.run("mod.move"), "a second press is no reason either");
        assert_eq!(a.ed.status_seq, seq, "{:?}", a.ed.status);
    }

    /// «Level» on a plan opens its window: no «changed nothing» beside it.
    #[test]
    fn a_window_that_opens_is_an_effect() {
        let mut a = app();
        let seq = a.ed.status_seq;
        assert!(a.run("arch.level"));
        assert!(a.level_edit.is_some(), "no level window");
        assert_eq!(a.ed.status_seq, seq, "{:?}", a.ed.status);
    }

    /// A command with nothing to work on names itself and the reason, and does not run.
    #[test]
    fn a_command_with_nothing_to_do_says_why() {
        for (id, key) in [
            ("ai.apply", "ai.err.empty"),
            ("ai.show_draft", "off_why.empty"),
            ("ai.reject", "off_why.empty"),
            ("ai.cancel", "off_why.empty"),
            ("ai.receipt_undo", "off_why.no_undo"),
            ("ai.mcp_confirm", "off_why.done"),
            ("file.import_again", "off_why.empty"),
            ("file.show_kept", "off_why.empty"),
            ("file.ifc_replace_original", "off_why.empty"),
            ("view.gfx_auto", "off_why.done"),
        ] {
            let mut a = app();
            assert!(a.run(id), "{id}");
            let want = format!("{}: {}", a.label(id), a.sh.cat.t(key));
            assert_eq!(a.ed.status.as_deref(), Some(want.as_str()), "{id}");
        }
        let mut a = app();
        a.view.gfx.apply_level(ddc_render::graphics::PerfLevel::Speed);
        assert!(super::idle(&a, "view.gfx_auto").is_none(), "another level is in force");
        a.prefs.gfx_level = "speed".into();
        assert!(super::idle(&a, "view.gfx_speed").is_some(), "the level in force");
        assert!(super::idle(&a, "view.gfx_quality").is_none());
        a.view.nav.set_view_hidden([Sel::Wall(1)].into_iter().collect());
        assert!(super::idle(&a, "view.reveal_3d").is_none(), "an element is hidden");
    }

    /// The style in force and the fills of a view that nothing cuts have nothing to change.
    #[test]
    fn a_3d_command_with_nothing_to_change_says_why() {
        let mut a = app();
        a.view3d = true;
        let id = crate::shell::status_bar::style_cmd(a.view.nav.style);
        assert!(a.run(id));
        let want = format!("{}: {}", a.label(id), a.sh.cat.t("off_why.done"));
        assert_eq!(a.ed.status.as_deref(), Some(want.as_str()));
        assert!(super::idle(&a, "view.style_xray").is_none(), "another style is in force");
        a.view3d = false;
        assert!(super::idle(&a, id).is_none(), "the plan is in sight: the press opens the 3D view");

        let caps = a.view.nav.caps;
        assert!(a.run("view.section_caps"));
        assert_eq!(a.ed.status, Some(a.sh.cat.t("v3d.msg.no_plane")));
        assert!(a.view3d && a.view.nav.caps == caps);
        let (min, max) = (ddc_render::glam::Vec3::ZERO, ddc_render::glam::Vec3::ONE);
        a.view.section_box = Some(ddc_render::Aabb { min, max });
        assert!(a.run("view.section_caps"));
        assert_ne!(a.view.nav.caps, caps);
    }

    /// What "Apply to view" hid has a way back.
    #[test]
    fn reveal_brings_back_what_apply_to_view_hid() {
        let mut a = app();
        let w = room(&mut a);
        a.ed.selection = vec![Sel::Wall(w)];
        assert!(a.run("mod.hide"));
        assert!(a.run("mod.apply_hide"));
        let view = crate::view_gfx_ui::active_view(&a);
        assert!(crate::view_gfx_ui::layer(&a.ed, view).hide.contains(&Sel::Wall(w)));
        let seq = a.ed.status_seq;
        assert!(a.run("mod.reveal"));
        assert!(!crate::view_gfx_ui::layer(&a.ed, view).hide.contains(&Sel::Wall(w)), "the wall stays hidden for good");
        assert_eq!(a.ed.status_seq, seq, "{:?}", a.ed.status);
    }

    /// Reveal after hide and isolate changes the view: no refusal. With nothing hidden it says
    /// that, and never asks for a selection.
    #[test]
    fn reveal_speaks_of_hidden_elements_not_of_the_selection() {
        let mut a = app();
        let w = room(&mut a);
        for hide in ["mod.hide", "mod.isolate"] {
            a.ed.selection = vec![Sel::Wall(w)];
            let seq = a.ed.status_seq;
            assert!(a.run(hide));
            assert!(a.plan.b.vis.temp_on(), "{hide} hides nothing");
            a.ed.selection.clear();
            assert!(a.run("mod.reveal"));
            assert!(!a.plan.b.vis.temp_on());
            assert_eq!(a.ed.status_seq, seq, "{hide}, then reveal: {:?}", a.ed.status);
        }
        assert!(a.run("mod.reveal"));
        for id in ["mod.reveal", "mod.apply_hide"] {
            assert!(a.run(id));
            let want = a.sh.cat.tf("cmd_noeffect.hidden", &[("name", a.label(id).as_str())]);
            assert_eq!(a.ed.status.as_deref(), Some(want.as_str()), "{id}");
        }
    }

    #[test]
    fn a_pinned_selection_is_named_as_the_reason() {
        let mut a = app();
        let w = room(&mut a);
        a.ed.model.pin(&[("wall", w)]).unwrap();
        a.ed.selection = vec![Sel::Wall(w)];
        assert_eq!(a.no_effect_reason("mod.join").0, "cmd_noeffect.pinned");
    }

    #[test]
    fn a_tool_for_a_hidden_category_warns() {
        let mut a = app();
        let v = crate::view_gfx_ui::active_view(&a);
        a.ed.model.set_view_category_visible(v, "wall", false).unwrap();
        a.ed.reload().unwrap();
        assert!(a.run("arch.wall"));
        let want = a.sh.cat.tf("cmd_noeffect.cat_hidden", &[("name", a.label("arch.wall").as_str())]);
        assert_eq!(a.ed.status.as_deref(), Some(want.as_str()));
    }

    /// Every watched command, with and without a selection, either did something or said why.
    #[test]
    fn no_command_is_silent() {
        let reg = ddc_ui::commands::Registry::builtin();
        let mut silent = vec![];
        let mut runs = 0;
        for c in reg.all() {
            let id = c.id.as_str();
            if c.alias.is_some() || !["arch.", "str.", "mod.", "mep.", "ann."].iter().any(|p| id.starts_with(p)) {
                continue;
            }
            for sel in [false, true] {
                let mut a = app();
                if sel {
                    let w = room(&mut a);
                    a.ed.selection = vec![Sel::Wall(w)];
                }
                if !a.watched(id) {
                    continue;
                }
                let before = super::probe(&a);
                let was = a.active_command() == Some(reg.resolve(id));
                if !a.run(id) || was {
                    continue;
                }
                runs += 1;
                if before == super::probe(&a) {
                    silent.push(format!("{id} (selection={sel})"));
                }
                if let Some(s) = &a.ed.status {
                    assert!(!s.contains("cmd_noeffect."), "{id}: raw key {s}");
                }
            }
        }
        crate::file_pick::clear_script();
        assert!(runs >= 20, "only {runs} watched commands ran");
        assert!(silent.is_empty(), "{} silent commands:\n{}", silent.len(), silent.join("\n"));
    }
}
