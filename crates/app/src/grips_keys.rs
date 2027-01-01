// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The plan handles without a mouse: Tab walks them, the arrows move one by the drawing step,
//! a typed value, Enter and Esc work as in a drag.

use super::*;
use crate::editor::Editor;
use crate::wall_tool::{Event, Key};

/// The handles a drag can move, in drawing order.
fn walkable(ed: &Editor) -> Vec<Grip> {
    visible(ed).into_iter().filter(|g| !is_click(&g.role)).collect()
}

fn lit(ed: &Editor, vis: &[Grip]) -> Option<usize> {
    let h = ed.grip.hl.as_ref()?;
    ed.grip.hl_ctx.as_ref().filter(|(s, l)| *s == ed.selection && *l == ed.level)?;
    vis.iter().position(|g| (g.kind, g.id, &g.role) == (h.0, h.1, &h.2))
}

/// Number of the highlighted handle (from 1) and how many there are.
pub fn lit_of(ed: &Editor) -> Option<(usize, usize)> {
    ed.grip.hl.as_ref()?;
    let vis = walkable(ed);
    lit(ed, &vis).map(|i| (i + 1, vis.len()))
}

fn next_handle(ed: &Editor, back: bool) -> Option<Grip> {
    let vis = walkable(ed);
    let i = match lit(ed, &vis) {
        Some(i) if back => i.checked_sub(1),
        Some(i) => Some(i + 1),
        None if back => vis.len().checked_sub(1),
        None => Some(0),
    };
    i.and_then(|i| vis.get(i).cloned())
}

/// Tab has a handle to go to. Past the last one it is left to the panels, so no key is trapped.
pub fn walk_has(ed: &Editor, back: bool) -> bool {
    !ed.selection.is_empty()
        && ed.grip.active.is_none()
        && ed.grip.typing.is_none()
        && !ed.tool_armed()
        && !ed.drawing()
        && next_handle(ed, back).is_some()
}

/// One Tab (`back`: with Shift) along the handles.
pub fn walk(ed: &mut Editor, back: bool) {
    match next_handle(ed, back) {
        Some(g) => {
            ed.grip.hl = Some((g.kind, g.id, g.role.clone()));
            ed.grip.hl_ctx = Some((ed.selection.clone(), ed.level));
        }
        None => walk_leave(ed),
    }
}

pub fn walk_leave(ed: &mut Editor) {
    ed.grip.hl = None;
    ed.grip.hl_ctx = None;
}

/// A handle is highlighted or held: the arrows are its own, not the selection's.
pub fn takes_arrows(ed: &Editor) -> bool {
    !ed.tool_armed()
        && ed.grip.typing.is_none()
        && (ed.grip.active.is_some() || lit(ed, &walkable(ed)).is_some())
}

/// Moves the handle by one drawing step (`shift`: ten); picks the highlighted one up first.
pub fn arrow(ed: &mut Editor, dx: i32, dy: i32, shift: bool) {
    if ed.grip.active.is_none() {
        crate::interact::sessions::grip::grab(ed, |ed| handle(ed, Event::Key(Key::Enter)));
    }
    let step = ed.tool.grid.max(1e-6) * if shift { 10.0 } else { 1.0 };
    let Some(a) = &mut ed.grip.active else {
        return;
    };
    a.now = a.now + v2(f64::from(dx) * step, f64::from(dy) * step);
    // the step is the answer: neither a snap nor a direction aid pulls it elsewhere
    ed.grip.snaps.clear();
    ed.grip.cursor = None;
    drag_to(ed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{bodies::BodyKind, Sel};
    use ddc_model::ColumnSpec;

    fn column() -> (Editor, i64) {
        let mut ed = Editor::new_in_memory().unwrap();
        let mt = ed.model.add_catalog_member_type("R 400x400").unwrap();
        let c = ed
            .model
            .add_column(&ColumnSpec {
                level: ed.level,
                top_level: None,
                member_type: mt,
                structural: true,
                at: (0.0, 0.0),
                base_offset: 0.0,
                top_offset: 3.0,
                rotation: 0.0,
                top_at: None,
            })
            .unwrap();
        ed.reload().unwrap();
        ed.selection = vec![Sel::Body(BodyKind::Column, c)];
        (ed, c)
    }

    #[test]
    fn tab_walks_the_handles_once_and_then_leaves() {
        let (mut ed, _) = column();
        let n = walkable(&ed).len();
        assert!(n > 0);
        for i in 1..=n {
            assert!(walk_has(&ed, false));
            walk(&mut ed, false);
            assert_eq!(lit_of(&ed), Some((i, n)));
        }
        assert!(!walk_has(&ed, false), "the last handle keeps Tab");
        walk(&mut ed, false);
        assert_eq!(lit_of(&ed), None);
        walk(&mut ed, true);
        assert_eq!(lit_of(&ed), Some((n, n)));
        ed.selection.clear();
        assert!(!walk_has(&ed, false));
    }

    #[test]
    fn arrows_move_the_picked_handle_and_enter_keeps_it() {
        let (mut ed, c) = column();
        ed.tool.grid = 0.1;
        let move_at = walkable(&ed).iter().position(|g| g.role == Role::Move).unwrap();
        for _ in 0..=move_at {
            walk(&mut ed, false);
        }
        assert!(takes_arrows(&ed));
        arrow(&mut ed, 1, 0, false);
        arrow(&mut ed, 0, 1, true);
        assert_eq!(ed.model.column(c).unwrap().at, (0.0, 0.0), "nothing is written before Enter");
        ed.handle(Event::Key(Key::Enter));
        let at = ed.model.column(c).unwrap().at;
        assert!((at.0 - 0.1).abs() < 1e-9 && (at.1 - 1.0).abs() < 1e-9, "{at:?}");

        arrow(&mut ed, 1, 0, false);
        ed.handle(Event::Key(Key::Escape));
        assert!(ed.grip.active.is_none());
        assert_eq!(ed.model.column(c).unwrap().at, at);
    }
}
