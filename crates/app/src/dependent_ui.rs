// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Dependent views of a plan on screen: the plan canvas with the crop region of the open
//! dependent view; everything else on it is the plan's own.

use std::cell::Cell;
use std::sync::Arc;

use ddc_model::{DependentView, ViewKey};

use crate::editor::{Editor, OpFn};

thread_local! {
    /// The open dependent view: its level and id.
    static ACTIVE: Cell<Option<(i64, i64)>> = const { Cell::new(None) };
}

/// Opens dependent view `id` on the plan canvas; `false` when it is gone.
pub fn open(ed: &mut Editor, id: i64) -> bool {
    let Ok(d) = ed.model.dependent_view(id) else { return false };
    if ed.level != d.level {
        ed.set_level(d.level);
    }
    ACTIVE.with(|a| a.set(Some((d.level, id))));
    true
}

/// The plan itself is shown again.
pub fn close() {
    ACTIVE.with(|a| a.set(None));
}

/// The same dependent view is open again when this goes: for a level set for a moment only, or
/// on a copy of the editor.
pub(crate) struct Keep(Option<(i64, i64)>);

impl Keep {
    pub(crate) fn new() -> Keep {
        Keep(ACTIVE.with(Cell::get))
    }
}

impl Drop for Keep {
    fn drop(&mut self) {
        ACTIVE.with(|a| a.set(self.0));
    }
}

/// The open dependent view while the plan is the view on screen.
pub(crate) fn shown(app: &crate::shell::EditorApp) -> Option<i64> {
    matches!(crate::view_cmds::view_tabs(app).1, crate::view_cmds::ViewTab::Plan).then(|| active_id(&app.ed)).flatten()
}

/// The dependent view the plan canvas shows; a move to another level closes it.
pub fn active(ed: &Editor) -> Option<DependentView> {
    let (level, id) = ACTIVE.with(Cell::get)?;
    let d = (level == ed.level)
        .then(|| ed.model.read_cached("dependent_view", id, 0, || Ok(ed.model.dependent_view(id).ok())).ok().flatten())
        .flatten();
    if level != ed.level {
        close();
    }
    d
}

pub fn active_id(ed: &Editor) -> Option<i64> {
    active(ed).map(|d| d.id)
}

fn of(ed: &Editor, v: ViewKey) -> Option<DependentView> {
    active(ed).filter(|d| v == ViewKey::Plan(d.level))
}

/// The crop region shown for view `v`: of the open dependent view, else of the view itself.
pub fn crop(ed: &Editor, v: ViewKey) -> Option<[f64; 4]> {
    match of(ed, v) {
        Some(d) => Some(d.crop),
        None => ed.model.view_crop(v).unwrap_or(None),
    }
}

/// View `v` is on screen through a dependent view.
pub fn shows(ed: &Editor, v: ViewKey) -> bool {
    of(ed, v).is_some()
}

/// Sets that region, one undo step.
pub fn set_crop(ed: &mut Editor, v: ViewKey, c: Option<[f64; 4]>) -> bool {
    match (of(ed, v), c) {
        (Some(d), Some(c)) => crate::view_gfx_ui::run(ed, move |m| m.edit_dependent_view(d.id, &d.name, c)),
        // a dependent view is its region: it cannot be switched off
        (Some(_), None) => false,
        (None, c) => crate::view_gfx_ui::run(ed, move |m| m.set_view_crop(v, c)),
    }
}

/// A new dependent view of the plan of `level`, over the plan's crop region or the whole plan;
/// it opens. `None` when refused.
pub fn create(ed: &mut Editor, level: i64) -> Option<i64> {
    let plan = ed.levels().into_iter().find(|l| l.0 == level)?.1;
    let taken: Vec<String> = ed.model.dependent_views(Some(level)).ok()?.into_iter().map(|d| d.name).collect();
    let part = crate::tr("ux_browser.dep_part", &[]);
    let name = (1..).map(|n| format!("{plan} · {part} {n}")).find(|n| !taken.contains(n))?;
    let own = ed.model.view_crop(ViewKey::Plan(level)).ok().flatten();
    let crop = own.unwrap_or_else(|| crate::view_gfx_ui::vv_win::whole_view(ed, ViewKey::Plan(level)));
    let n = name.clone();
    let f = move |m: &mut ddc_model::Model| m.add_dependent_view(level, &n, crop).map(|_| ());
    if ed.run_op(OpFn(Arc::new(f))).is_err() {
        return None;
    }
    let id = ed.model.dependent_views(Some(level)).ok()?.into_iter().find(|d| d.name == name)?.id;
    open(ed, id).then_some(id)
}

pub fn rename(ed: &mut Editor, id: i64, name: String) -> bool {
    let Ok(d) = ed.model.dependent_view(id) else { return false };
    crate::view_gfx_ui::run(ed, move |m| m.edit_dependent_view(id, &name, d.crop))
}

pub fn delete(ed: &mut Editor, id: i64) -> bool {
    crate::view_gfx_ui::run(ed, move |m| m.delete_dependent_view(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dependent_view_has_its_own_region_and_the_plan_keeps_its_own() {
        let mut ed = Editor::new_in_memory().unwrap();
        close();
        let v = ViewKey::Plan(ed.level);
        let level = ed.level;
        ed.model.set_view_crop(v, Some([0.0, 0.0, 10.0, 8.0])).unwrap();
        let a = create(&mut ed, level).unwrap();
        let b = create(&mut ed, level).unwrap();
        assert_ne!(ed.model.dependent_view(a).unwrap().name, ed.model.dependent_view(b).unwrap().name);
        assert_eq!(active_id(&ed), Some(b), "the new one opens");
        assert_eq!(crop(&ed, v), Some([0.0, 0.0, 10.0, 8.0]), "it starts at the plan's region");

        assert!(set_crop(&mut ed, v, Some([5.0, 0.0, 10.0, 8.0])));
        assert_eq!(crop(&ed, v), Some([5.0, 0.0, 10.0, 8.0]));
        assert!(!set_crop(&mut ed, v, None), "it always has a region");
        close();
        assert_eq!(crop(&ed, v), Some([0.0, 0.0, 10.0, 8.0]), "the plan is as it was");
        assert!(open(&mut ed, a));
        assert_eq!(crop(&ed, v), Some([0.0, 0.0, 10.0, 8.0]), "and so is the other part");
        assert!(delete(&mut ed, a));
        assert_eq!(active_id(&ed), None);
        assert!(!open(&mut ed, a));
    }

    #[test]
    fn another_level_shows_its_own_plan() {
        let mut ed = Editor::new_in_memory().unwrap();
        let (first, up) = (ed.level, ed.model.add_level("Up", 3.0).unwrap());
        create(&mut ed, first).unwrap();
        ed.set_level(up);
        assert_eq!(active_id(&ed), None);
        ed.set_level(first);
        assert_eq!(active_id(&ed), None, "back on the level it is the plan");
    }

    #[test]
    fn a_level_set_for_a_moment_leaves_the_dependent_view_open() {
        let mut ed = Editor::new_in_memory().unwrap();
        let (first, up) = (ed.level, ed.model.add_level("Up", 3.0).unwrap());
        let id = create(&mut ed, first).unwrap();
        {
            let _open = Keep::new();
            ed.set_level(up);
            ed.set_level(first);
        }
        assert_eq!(active_id(&ed), Some(id));
    }
}
