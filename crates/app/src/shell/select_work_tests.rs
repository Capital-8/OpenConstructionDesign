// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A 3D frame with a large selection asks the scene for the selection's box in one pass each time,
//! however many separate runs of elements the selection is.

use super::EditorApp;
use crate::editor::Editor;
use ddc_model::{LayerSpec, WallSpec};
use ddc_render::scene::BOUNDS_PASSES;

/// Passes over the scene in one resting 3D frame with every other of `n` walls selected, and the
/// selection's box beside the union of the boxes of its ranges.
fn frame(n: usize) -> u64 {
    let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
    a.chrome.start.open = false;
    let level = a.ed.level;
    let wall_type = a.ed.model.add_wall_type("w", &[LayerSpec { material: "concrete".into(), thickness: 0.2 }]).unwrap();
    let walls: Vec<WallSpec> = (0..n)
        .map(|i| {
            let y = i as f64 * 2.0;
            WallSpec { a: (0.0, y), b: (4.0, y), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None }
        })
        .collect();
    let ids = a.ed.model.add_walls(&walls).unwrap();
    a.ed.reload().unwrap();
    a.ed.selection = ids.iter().step_by(2).map(|&w| crate::editor::Sel::Wall(w)).collect();
    a.view3d = true;
    let ctx = egui::Context::default();
    ddc_ui::theme::install_fonts(&ctx);
    let mut run = |a: &mut EditorApp| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 900.0))),
            time: Some(ctx.input(|i| i.time) + 0.1),
            ..Default::default()
        };
        let _ = ctx.run(input, |c| a.ui(c, None));
    };
    for _ in 0..14 {
        run(&mut a);
    }
    let ranges = a.ed.highlight_all();
    assert_eq!(ranges.len(), n / 2, "separate runs of elements");
    let each = ranges.iter().filter_map(|&r| a.scene.bounds_of(r)).reduce(|x, y| ddc_render::Aabb {
        min: x.min.min(y.min),
        max: x.max.max(y.max),
    });
    assert!(each.is_some());
    assert_eq!(a.scene.bounds_of_set(&ranges), each);
    BOUNDS_PASSES.with(|c| c.set(0));
    run(&mut a);
    BOUNDS_PASSES.with(|c| c.get())
}

#[test]
fn a_frame_passes_over_the_scene_as_often_for_a_large_selection() {
    let (small, large) = (frame(8), frame(80));
    assert!(small > 0, "the selection's box is asked every frame");
    assert_eq!(small, large, "passes for 4 and for 40 selected walls");
}

/// Outline segments a resting 3D frame draws with `selected` of 40 walls selected.
fn outline_lines(selected: usize, budget: usize, style: ddc_render::VisualStyle) -> usize {
    outline_lines_waiting(selected, budget, style, 0)
}

/// [`outline_lines`] with the geometry of the first `waiting` selected walls not drawn yet.
fn outline_lines_waiting(selected: usize, budget: usize, style: ddc_render::VisualStyle, waiting: usize) -> usize {
    let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
    a.chrome.start.open = false;
    let level = a.ed.level;
    let wall_type = a.ed.model.add_wall_type("w", &[LayerSpec { material: "concrete".into(), thickness: 0.2 }]).unwrap();
    let walls: Vec<WallSpec> = (0..40)
        .map(|i| {
            let y = i as f64 * 2.0;
            WallSpec { a: (0.0, y), b: (4.0, y), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None }
        })
        .collect();
    let ids = a.ed.model.add_walls(&walls).unwrap();
    a.ed.reload().unwrap();
    a.view3d = true;
    a.view.nav.style = style;
    a.view.e3.outline_budget = Some(budget);
    let ctx = egui::Context::default();
    ddc_ui::theme::install_fonts(&ctx);
    let run = |a: &mut EditorApp| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 900.0))),
            time: Some(ctx.input(|i| i.time) + 0.1),
            ..Default::default()
        };
        ctx.run(input, |c| a.ui(c, None)).shapes
    };
    let wide_lines = |shapes: Vec<egui::epaint::ClippedShape>| {
        let lines = shapes.iter().filter(|c| matches!(&c.shape, egui::Shape::LineSegment { stroke, .. } if stroke.width == crate::overlay::OUTLINE_PX));
        lines.count()
    };
    for _ in 0..3 {
        run(&mut a);
    }
    // lines as wide as an outline that the window draws with nothing selected (the active view
    // tab's underline) are not outlines
    let chrome = wide_lines(run(&mut a));
    a.ed.selection = ids[..selected].iter().map(|&w| crate::editor::Sel::Wall(w)).collect();
    for _ in 0..14 {
        run(&mut a);
    }
    let first: Vec<_> = a.ed.selection.iter().take(waiting).filter_map(|&s| a.ed.element_range(s)).collect();
    assert_eq!(first.len(), waiting);
    a.view.unlit = ddc_render::selset::merge_ranges(first).into();
    let shapes = run(&mut a);
    // for the log of a failed run: where the lines of each colour lie
    let mut seen: Vec<(egui::Color32, usize, egui::Rect)> = vec![];
    for s in &shapes {
        if let egui::Shape::LineSegment { points, stroke } = &s.shape {
            if stroke.width == crate::overlay::OUTLINE_PX {
                let r = egui::Rect::from_two_pos(points[0], points[1]);
                match seen.iter_mut().find(|x| x.0 == stroke.color) {
                    Some(x) => (x.1, x.2) = (x.1 + 1, x.2.union(r)),
                    None => seen.push((stroke.color, 1, r)),
                }
            }
        }
    }
    eprintln!("{selected} selected, {waiting} waiting, {chrome} without selection: {seen:?}");
    wide_lines(shapes) - chrome
}

#[test]
fn a_selection_over_the_budget_outlines_only_the_active_element() {
    use ddc_render::VisualStyle::{ShadedEdges, Wireframe, XRay};
    let one = outline_lines(1, usize::MAX, ShadedEdges);
    assert!(one > 0, "a selected wall is outlined");
    assert_eq!(outline_lines(10, usize::MAX, ShadedEdges), 10 * one, "within the budget");
    for selected in [10, 40] {
        assert_eq!(outline_lines(selected, 3 * one, ShadedEdges), one, "{selected} over the budget");
    }
    for style in [Wireframe, XRay] {
        assert_eq!(outline_lines(10, 3 * one, style), 10 * one, "no faces to light: {style:?}");
    }
}

#[test]
fn a_selected_element_the_renderer_cannot_light_keeps_a_mark() {
    use ddc_render::VisualStyle::ShadedEdges;
    let one = outline_lines(1, usize::MAX, ShadedEdges);
    // budget of three walls: the active one, and up to three more of those waiting
    let budget = 3 * one;
    assert_eq!(outline_lines_waiting(10, budget, ShadedEdges, 2), 3 * one, "two waiting walls");
    assert_eq!(outline_lines_waiting(10, budget, ShadedEdges, 6), 4 * one + 12, "three of six, one box for the rest");
}

#[test]
fn only_drawn_highlighted_elements_count_as_lit() {
    use crate::edit3d::pick::Src;
    use crate::edit3d::sel_outline::is_lit;
    let mut mesh_scene = ddc_render::Scene::default();
    mesh_scene.meshes.push(std::sync::Arc::new(ddc_render::SceneMesh { element: 7, ..Default::default() }));
    let wall = Src::Scene(vec![0]);
    assert!(is_lit(&wall, &mesh_scene, &[(7, 8)], &[]));
    assert!(!is_lit(&wall, &mesh_scene, &[(8, 9)], &[]), "not highlighted");
    assert!(!is_lit(&wall, &mesh_scene, &[(7, 8)], &[(7, 8)]), "not drawn yet");
    assert!(!is_lit(&Src::Own { pos: vec![], tris: vec![] }, &mesh_scene, &[(0, 99)], &[]), "no scene element");
}
