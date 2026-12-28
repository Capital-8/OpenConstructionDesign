// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Probe, never joins: pictures of a selection outlined as before and left to the renderer.

use super::EditorApp;
use crate::editor::{Editor, Sel};
use ddc_model::{LayerSpec, WallSpec};
use ddc_render::VisualStyle as S;

#[test]
#[ignore = "needs a graphics adapter; writes pictures to DDC_SHOTS"]
fn select_many_shots() {
    let (pick, desc) = crate::gfx::choose(&crate::gfx::candidates(None, false), &mut |_| {}).expect("graphics adapter");
    let rs = crate::shot::render_state(pick).unwrap();
    let dir = std::path::PathBuf::from(std::env::var("DDC_SHOTS").expect("DDC_SHOTS"));
    std::fs::create_dir_all(&dir).unwrap();
    for theme in ["light", "dark"] {
        for (name, style) in [("shaded_edges", S::ShadedEdges), ("shaded", S::Shaded), ("realistic", S::Realistic), ("consistent", S::Consistent), ("hidden_line", S::HiddenLine), ("xray", S::XRay), ("wireframe", S::Wireframe)] {
            for (which, budget) in [("before", usize::MAX), ("over", 20)] {
                let mut ed = Editor::new_in_memory().unwrap();
                let level = ed.level;
                let wall_type = ed.model.add_wall_type("w", &[LayerSpec { material: "concrete".into(), thickness: 0.3 }]).unwrap();
                let walls: Vec<WallSpec> = (0..24)
                    .map(|i| {
                        let (x, y) = ((i % 6) as f64 * 5.0, (i / 6) as f64 * 4.0);
                        WallSpec { a: (x, y), b: (x + 4.0, y), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None }
                    })
                    .collect();
                let ids = ed.model.add_walls(&walls).unwrap();
                ed.reload().unwrap();
                ed.set_mode(crate::wall_tool::Mode::Select);
                let mut app = EditorApp::new(ed, Some(&rs), desc.clone());
                app.prefs.theme = theme.into();
                app.prefs.start_screen = false;
                app.prefs.onboarded = true;
                app.chrome.start.open = false;
                app.view3d = true;
                app.view.nav.style = style;
                app.view.e3.outline_budget = Some(budget);
                let ctx = egui::Context::default();
                let size = (1280, 800);
                let mut n = 0;
                let px = crate::shot::frame(&rs, &ctx, size, 1.0, 30, None, |c, _| {
                    n += 1;
                    if n == 6 {
                        app.ed.selection = ids.iter().step_by(2).map(|&w| Sel::Wall(w)).collect();
                    }
                    app.ui(c, Some(&rs))
                });
                let f = dir.join(format!("{name}_{theme}_{which}.png"));
                crate::shot::save_png(&f, size, &px).unwrap();
            }
        }
    }
}
