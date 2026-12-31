// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! 3D commands pressed from another view. The scene is composed only while 3D is on screen, so a
//! command that needs it opens 3D first and runs on the first frame that shows the model framed.
use super::EditorApp;

/// Commands that read the scene or move the camera.
const NEED_SCENE: [&str; 6] = [
    "view.section_box",
    "view.section_box_fit",
    "view.section_plane",
    "view.zoom_sel_3d",
    "view.level_3d",
    "view.home_3d",
];

#[derive(Default)]
pub(crate) struct Late {
    /// The command that waits for the scene.
    id: Option<&'static str>,
    /// It can run on the next frame; else parts of the model still come and ask for frames themselves.
    soon: bool,
    running: bool,
    /// What was selected at the press.
    sel: Vec<crate::editor::Sel>,
    /// The last command was pressed with 3D out of sight.
    pub away: bool,
    /// 3D is drawn beside the plan or in the preview.
    pub beside: bool,
}

impl Late {
    pub fn drop_waiting(&mut self) {
        self.id = None;
    }

    #[cfg(test)]
    pub fn waiting(&self) -> bool {
        self.id.is_some()
    }

    /// The 3D view is drawn: `true` while one more frame is needed. A person who moves the camera
    /// or clicks meanwhile has gone on, and the camera is not taken away from them.
    pub fn waits(&mut self, ui: &egui::Ui, resp: &egui::Response) -> bool {
        let wheel = resp.hovered() && ui.input(crate::nav_cursor::wheel_moved);
        if resp.dragged() || resp.clicked() || wheel {
            self.id = None;
        }
        self.id.is_some() && self.soon && resp.rect.width() > 1.0
    }
}

impl EditorApp {
    /// A 3D view is drawn, alone, beside the plan or in a pane.
    fn d3_in_sight(&self) -> bool {
        if crate::sheet_view::active().is_some() || crate::drafting_view::active().is_some() {
            return false;
        }
        if self.panes.on {
            self.panes.shows_3d()
        } else {
            self.view3d || self.view.nav.late.beside
        }
    }

    fn nothing_selected(&self) -> bool {
        let e3 = &self.view.e3;
        let there = e3.has_selection_of(&self.ed) && !e3.sel.is_empty();
        self.ed.selection.is_empty() && self.ed.highlight_all().is_empty() && !there
    }

    /// Before any command: notes where it was pressed. `true`: `id` waits for the 3D scene.
    pub(super) fn put_off_3d(&mut self, id: &str) -> bool {
        if std::mem::take(&mut self.view.nav.late.running) {
            return false;
        }
        let away = !self.d3_in_sight();
        (self.view.nav.late.id, self.view.nav.late.away) = (None, away);
        let Some(id) = NEED_SCENE.iter().copied().find(|x| *x == id).filter(|_| away) else {
            return false;
        };
        let current = match self.host_base {
            Some(_) => self.scene_rev == self.ed.revision,
            None => self.scene.bounds.is_some(),
        } && self.view.e3.follows(&self.ed, &self.scene);
        if (current && !self.view.needs_fit()) || (id == "view.zoom_sel_3d" && self.nothing_selected()) {
            return false;
        }
        self.show_3d();
        self.section = None;
        self.view.nav.late.sel = self.ed.selection.clone();
        (self.view.nav.late.id, self.view.nav.late.soon) = (Some(id), true);
        true
    }

    /// The scene of this frame is composed: the command that waited for it runs once the model
    /// was framed, so that the first fit does not take its camera back.
    pub(super) fn run_late_3d(&mut self) {
        let Some(id) = self.view.nav.late.id else {
            return;
        };
        if self.view.nav.late.sel != self.ed.selection {
            // another selection: the person has gone on
            return self.view.nav.late.drop_waiting();
        }
        let loading = self.loading_3d();
        let built = self.host_base.is_some()
            && self.scene_rev == self.ed.revision
            && self.view.e3.follows(&self.ed, &self.scene);
        let framed = self.scene.bounds.is_none() || !self.view.needs_fit();
        let found = !loading
            || match self.nothing_selected() {
                true => self.scene.bounds.is_some(),
                false => crate::view_cmds::selection_box(self).is_some(),
            };
        let late = &mut self.view.nav.late;
        late.soon = !loading;
        if built && framed && found {
            (late.id, late.running, late.away) = (None, true, true);
            self.run(id);
            self.view.nav.late.running = false;
        }
    }
}
