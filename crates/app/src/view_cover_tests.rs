// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A command that shows a view shows it over an open sheet or drafting view too.
use crate::editor::Editor;
use crate::shell::EditorApp;

/// What covers the view area: `true` a sheet, `false` a drafting view.
fn covered(sheet: bool, view3d: bool) -> EditorApp {
    crate::shot_press::set_screenshot_mode(true);
    let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
    a.prefs.path = None;
    a.view3d = view3d;
    crate::sheet_view::deactivate();
    crate::drafting_view::deactivate();
    if sheet {
        crate::sheet_view::open(1);
    } else {
        crate::drafting_view::open(1);
    }
    a
}

fn free() -> bool {
    crate::sheet_view::active().is_none() && crate::drafting_view::active().is_none()
}

#[test]
fn commands_of_the_3d_view_bring_it_on_screen() {
    let ids = [
        "view.style",
        "view.style_shaded",
        "view.style_shaded_plain",
        "view.style_realistic",
        "view.style_consistent",
        "view.style_hidden",
        "view.style_wireframe",
        "view.style_xray",
        "view.projection",
        "view.walk",
        "view.orbit_center",
        "view.orbit_auto",
        "view.home_3d",
        "view.section_box",
        "view.section_face",
        "view.save_3d",
        "view.vg_3d",
        "view.services_3d",
        "view.section_caps",
        "view.perf_stats",
    ];
    let mut bad = vec![];
    for id in ids {
        for (sheet, was3d) in [(true, false), (true, true), (false, true)] {
            let mut a = covered(sheet, was3d);
            assert!(a.run(id), "{id}");
            if !(free() && a.view3d) {
                bad.push(format!("{id}: sheet {sheet}, 3D before {was3d}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn the_section_tool_starts_on_a_plan_in_sight() {
    for id in ["view.section", "arch.section"] {
        for sheet in [true, false] {
            let mut a = covered(sheet, false);
            assert!(a.run(id));
            assert!(free() && !a.view3d, "{id}, sheet {sheet}");
            assert!(a.ed.section_tool().is_some(), "{id}");
        }
    }
}

#[test]
fn the_frame_counters_are_shown_when_the_press_comes_from_another_view() {
    let mut a = covered(true, true);
    a.view.nav.perf.shown = true;
    assert!(a.run("view.perf_stats"));
    assert!(a.view.nav.perf.shown && a.view3d && free());
    assert!(a.run("view.perf_stats"));
    assert!(!a.view.nav.perf.shown);
}

/// With view panes on, the active pane decides what is shown: a command that names a view makes
/// its pane the active one.
#[test]
fn a_command_that_names_a_view_activates_its_pane() {
    use crate::view_panes::Src;
    let mut a = covered(true, false);
    let s = crate::editor::sec::spec_from(
        "S",
        ddc_geom::v2(0.0, 0.0),
        ddc_geom::v2(6.0, 0.0),
        Some(ddc_geom::v2(3.0, 2.0)),
    );
    let id = a.ed.add_view(&s.unwrap()).unwrap();
    assert!(a.run("view.panes"));
    for _ in 0..2 {
        assert!(a.run("view.3d"));
        assert!(matches!(a.panes.active_src(), Src::D3(_)));
        assert!(a.run("view.plan"));
        assert_eq!(a.panes.active_src(), Src::Plan(a.ed.level));
    }
    assert!(a.run("view.style_xray"));
    assert!(matches!(a.panes.active_src(), Src::D3(_)));
    let pane = a.panes.main_pane().unwrap();
    assert_eq!(a.panes.panes[pane].style, ddc_render::VisualStyle::XRay);
    a.open_view(id);
    assert_eq!(a.panes.active_src(), Src::View(id));
    a.ed.status = None;
    assert!(a.run("view.plan"));
    assert_eq!(a.panes.active_src(), Src::Plan(a.ed.level));
    assert_eq!(a.ed.status, None, "the plan was not the open view");
}

#[test]
fn of_two_panes_with_one_plan_the_active_one_stays() {
    use crate::view_panes::Src;
    let mut a = covered(true, false);
    assert!(a.run("view.panes"));
    let plan = Src::Plan(a.ed.level);
    (a.panes.panes[0].src, a.panes.panes[1].src) = (plan, plan);
    a.panes.active = 1;
    assert!(a.run("view.plan"));
    assert_eq!(a.panes.active, 1);
}
