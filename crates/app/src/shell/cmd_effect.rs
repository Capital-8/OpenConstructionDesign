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

/// Commands that some states leave without anything to act on ([`EditorApp::idle_reason`]).
const IDLE: &[&str] = &[
    "ai.apply",
    "ai.reject",
    "ai.cancel",
    "ai.next_change",
    "ai.show_draft",
    "ai.receipt_undo",
    "elem.panel_select_wall",
    "file.import_again",
    "file.open_kept",
    "file.show_kept",
    "mgr.link_reload",
    "ui.panel.fold.table",
    "ui.panel.props_show",
    "ui.style.own",
    "view.reveal_3d",
];

impl EditorApp {
    /// Why `id` has nothing to act on now, as "name: reason". Buttons and menus are grey with it,
    /// the palette and a shortcut show it.
    fn idle_reason(&self, id: &str) -> Option<String> {
        let id = self.sh.reg.resolve(id);
        let none = |off: bool, key: &'static str| off.then_some(key);
        let p = &self.project_ui;
        let key = match id {
            "elem.panel_select_wall" => none(!crate::elem::panel_rule::wall_known(), "cmd_buttons.select_all.none"),
            "file.import_again" => none(self.open.changed.is_none(), "xlsx_idle.idle_title"),
            "file.open_kept" => none(p.built.is_none() && p.kept_build.is_none(), "xlsx_idle.idle_title"),
            "file.show_kept" => none(p.kept_version.is_none(), "cmd_buttons.file.none"),
            "mgr.link_reload" => none(self.links.list.is_empty(), "links.empty"),
            "ui.panel.fold.table" => none(!super::dock_ui::shows_table(&self.workspace()), "ux_layout.no_table"),
            "ui.panel.props_show" => none(self.props_expanded(), "off_why.done"),
            "ui.style.own" => none(!self.has_own_setup(), "cmd_buttons.look.same"),
            "view.reveal_3d" => none(!crate::view3d::any_hidden(self), "off_why.done"),
            // these two and the consent read the disk or the project: asked at the press only
            "app.show_log" => none(!super::report_win::has_log(self), "cmd_buttons.file.none"),
            "file.ifc_replace_original" => none(!crate::save::has_original(&self.ed.model), "src.status.none"),
            _ => crate::ai::ui::idle_reason(self, id),
        }?;
        Some(format!("{}: {}", self.label(id), self.sh.cat.t(key)))
    }

    /// The grey buttons of this frame.
    pub(super) fn sync_idle(&mut self) {
        let off = IDLE.iter().filter_map(|id| Some((id.to_string(), self.idle_reason(id)?)));
        self.sh.ribbon.idle = off.collect();
    }

    /// Says why `id` cannot do anything now; false when it can.
    pub(super) fn say_idle(&mut self, id: &str) -> bool {
        let Some(why) = self.idle_reason(id) else {
            return false;
        };
        self.ed.say(Severity::Refusal, why);
        true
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

    /// With nothing to act on, the button is grey and a press from the palette says the same.
    #[test]
    fn nothing_to_act_on_is_said_the_same_way_everywhere() {
        let mut a = app();
        a.sync_idle();
        for id in super::IDLE.iter().filter(|id| **id != "ui.panel.props_show" && **id != "ui.panel.fold.table") {
            let why = a.sh.ribbon.blocked_reason(&a.sh.reg, id).unwrap_or_else(|| panic!("{id} is not grey")).to_string();
            assert!(why.starts_with(&format!("{}: ", a.label(id))) && !why.contains("cmd_buttons."), "{id}: {why}");
            let seq = a.ed.status_seq;
            assert!(a.run(id));
            assert!(a.ed.status_seq > seq, "{id} left no message");
            assert_eq!(a.ed.status.as_deref(), Some(why.as_str()), "{id}");
        }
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
