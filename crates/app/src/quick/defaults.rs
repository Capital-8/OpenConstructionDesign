// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Smart defaults: the last type and sizes per category (kept between launches) are filled in when
//! a tool starts; a tool started in a section switches the view to the current level's plan (in 3D
//! it stays: `edit3d::plan_route` routes it there).
use crate::editor::Editor;
use crate::shell::EditorApp;
use crate::tools::{Active, Kind};
use crate::wall_tool::Mode;
use ddc_ui::uxstate::UxState;

/// Category of the active tool: `wall`, `pick`, `door`, `window`, `tool.<kind>`.
pub fn tool_key(ed: &Editor) -> Option<String> {
    if let Some(t) = ed.model_tool() {
        return Some(format!("tool.{}", t.title()));
    }
    if ed.opening_mode {
        return Some(match ed.otool.ty.kind {
            crate::opening_tool::Kind::Door => "door".into(),
            crate::opening_tool::Kind::Window => "window".into(),
            crate::opening_tool::Kind::Void => "void".into(),
        });
    }
    // any armed tool reads as the wall's mode: a text or a leader has no defaults, and it is
    // `follow` that knows the views it is drawn in
    if crate::annot_text::armed() {
        return None;
    }
    match ed.wall_mode() {
        Mode::Polyline | Mode::Rect => Some("wall".into()),
        // picks lines of the plan's drawing: it has no defaults, but a sheet or section hides it
        Mode::PickLine => Some("pick".into()),
        _ => None,
    }
}

/// Once per frame: on tool start apply defaults (a section gives way to plan); while active,
/// remember values.
pub fn track(app: &mut EditorApp) {
    let k = tool_key(&app.ed);
    if k != app.quick.tool_was && k.is_some() {
        // the tool draws in the plan or in 3D: nothing else may stay over them
        crate::sheet_view::deactivate();
        crate::drafting_view::deactivate();
        app.section = None;
        restore(&mut app.ed, &app.quick.ux);
    }
    app.quick.tool_was = k;
    remember(app);
    // a run tool of the 3D view holds its options itself
    if app.view3d {
        if let Some(t) = app.view.e3.run_options() {
            app.quick.dirty |= keep(t, &mut app.quick.ux);
        }
    }
}

/// The tool `cmd` takes its clicks and keys in the plan, and another view covers it.
fn behind_a_view(app: &EditorApp, cmd: &str) -> bool {
    if crate::ai::ui::modes::current().is_some() || crate::view_cmds::plan_shown() {
        return false;
    }
    if crate::sheet_view::active().is_some() {
        return true;
    }
    if crate::drafting_view::active().is_some() {
        // they measure the building, a drafting view has none
        let of_model = matches!(cmd, "ann.dim_chain" | "ann.spot_elev" | "ann.spot_coord");
        return of_model || !["ann.", "mod.", "edit."].iter().any(|p| cmd.starts_with(p));
    }
    if app.view3d {
        return app.plan.b.active();
    }
    // texts, leaders, detail lines, regions and spots are drawn on the section or saved plan itself
    // (a dimension chain only on a plan)
    let drawn_here = crate::annot_text::armed_command() == Some(cmd)
        && (cmd != "ann.dim_chain" || app.sview.plan_level.is_some());
    app.section.is_some() && cmd != "arch.level" && !cmd.starts_with("ann.measure_") && !drawn_here
}

/// Once per frame: a tool that starts behind a view brings the plan forward; a view opened over a
/// running tool stays, and Esc ends the tool there.
pub fn follow(app: &mut EditorApp, ctx: &egui::Context) {
    let cmd = app.active_command();
    let covered = cmd.is_some_and(|c| behind_a_view(app, c));
    if covered && cmd != app.quick.cmd_was {
        app.show_plan();
    } else if covered
        && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        && crate::ui_kit::canvas_owns_keys(ctx)
        && !ctx.wants_keyboard_input()
    {
        app.plan.b.clear_tools(&mut app.ed);
        crate::roof_edge_tools::reset();
        crate::interact::Interaction::refresh(&mut app.ed);
    }
    app.quick.cmd_was = app.active_command();
}

/// Apply the defaults now (palette arguments are applied on top).
pub fn restore_now(app: &mut EditorApp) {
    let k = tool_key(&app.ed);
    if k.is_some() && k != app.quick.tool_was {
        restore(&mut app.ed, &app.quick.ux);
    }
    app.quick.tool_was = k;
}

pub fn restore(ed: &mut Editor, ux: &UxState) {
    let Some(k) = tool_key(ed) else { return };
    let len = |f: &str| ux.get_f64(&k, f).filter(|v| v.is_finite() && *v >= 0.0);
    match k.as_str() {
        "wall" => {
            if let Some(i) = ux
                .get(&k, "type")
                .and_then(|n| ed.types.iter().position(|t| t.name == n))
            {
                ed.current_type = i;
            }
            if let Some(h) = len("height").filter(|h| *h > 0.0) {
                ed.height = h;
            }
        }
        "door" | "window" | "void" => {
            let ty = &mut ed.otool.ty;
            for (f, v) in [
                ("width", &mut ty.width),
                ("height", &mut ty.height),
                ("sill", &mut ty.sill),
            ] {
                if let Some(x) = len(f) {
                    *v = x;
                }
            }
        }
        _ => {
            if let Some(t) = ed.model_tool_mut() {
                fill(t, ux);
            }
        }
    }
}

/// The remembered options of the tool `t` itself.
pub fn fill(t: &mut Active, ux: &UxState) {
    let k = format!("tool.{}", t.title());
    if let Some(i) = ux
        .get(&k, "type")
        .and_then(|n| t.types.iter().position(|x| x == n))
    {
        t.opts.ty = i;
    }
    let o = &mut t.opts;
    for (f, v) in ext_fields(o) {
        // an offset or an elevation may lie below its level
        let signed = matches!(f, "top_off" | "z" | "rot_deg" | "slope");
        if let Some(x) = ux.get_f64(&k, f).filter(|x| x.is_finite() && (signed || *x >= 0.0)) {
            *v = x;
        }
    }
    for (f, v) in flags(o) {
        if let Some(x) = ux.get(&k, f) {
            *v = x == "true";
        }
    }
    for (f, v, most) in choices(o) {
        if let Some(x) = ux.get_f64(&k, f).filter(|x| *x >= 0.0 && *x <= most as f64) {
            *v = x as u8;
        }
    }
    if let Some(dn) = ux.get_f64(&k, "dn").filter(|d| *d >= 1.0) {
        o.dn = dn as u32;
    }
    // a size the material does not come in would refuse every run
    if t.kind == Kind::Pipe {
        o.dn = ddc_model::nearest_dn(crate::tools::mep::material(o), o.dn).unwrap_or(o.dn);
    }
}

fn flags(o: &mut crate::tools::Opts) -> [(&'static str, &mut bool); 5] {
    [
        ("chain", &mut o.chain),
        ("duct_round", &mut o.duct_round),
        ("pitched", &mut o.pitched),
        ("auto_rail", &mut o.auto_rail),
        ("to_top", &mut o.to_top),
    ]
}

/// Choices by number with the highest one.
fn choices(o: &mut crate::tools::Opts) -> [(&'static str, &mut u8, u8); 4] {
    let mats = ddc_model::PipeMaterial::ALL.len() as u8 - 1;
    [
        ("just", &mut o.just, 2),
        ("stair_shape", &mut o.stair_shape, 2),
        ("web", &mut o.web, 9),
        ("pipe_mat", &mut o.pipe_mat, mats),
    ]
}

fn ext_fields(o: &mut crate::tools::Opts) -> [(&'static str, &mut f64); 14] {
    [
        ("top_off", &mut o.top_off),
        ("z", &mut o.z),
        ("height", &mut o.height),
        ("width", &mut o.width),
        ("depth", &mut o.depth),
        ("slope_deg", &mut o.slope_deg),
        ("overhang", &mut o.overhang),
        ("rot_deg", &mut o.rot_deg),
        ("slope", &mut o.slope),
        ("insulation", &mut o.insulation),
        ("gap", &mut o.gap),
        ("landing", &mut o.landing),
        ("max_run", &mut o.max_run),
        ("thick", &mut o.thick),
    ]
}

/// Remember the active tool's values (changes mark the state as needing a save).
pub fn remember(app: &mut EditorApp) {
    let ed = &mut app.ed;
    let Some(k) = tool_key(ed) else { return };
    let ux = &mut app.quick.ux;
    let mut ch = false;
    match k.as_str() {
        "wall" => {
            if let Some(t) = ed.types.get(ed.current_type) {
                ch |= ux.set(&k, "type", &t.name);
            }
            ch |= ux.set(&k, "height", ed.height);
        }
        "door" | "window" | "void" => {
            let t = ed.otool.ty;
            ch |= ux.set(&k, "width", t.width);
            ch |= ux.set(&k, "height", t.height);
            ch |= ux.set(&k, "sill", t.sill);
        }
        _ => {
            if let Some(t) = ed.model_tool_mut() {
                ch |= keep(t, ux);
            }
        }
    }
    if ch {
        app.quick.dirty = true;
    }
}

/// Remembers the options of the tool `t`; whether any of them changed.
fn keep(t: &mut Active, ux: &mut UxState) -> bool {
    let k = format!("tool.{}", t.title());
    let mut ch = false;
    if let Some(n) = t.types.get(t.opts.ty) {
        ch |= ux.set(&k, "type", n);
    }
    ch |= ux.set(&k, "dn", t.opts.dn);
    for (f, v) in ext_fields(&mut t.opts) {
        ch |= ux.set(&k, f, *v);
    }
    for (f, v) in flags(&mut t.opts) {
        ch |= ux.set(&k, f, *v);
    }
    for (f, v, _) in choices(&mut t.opts) {
        ch |= ux.set(&k, f, *v);
    }
    ch
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Walls, grids and beams by a drawing line leave a section for the plan as every tool does.
    #[test]
    fn picking_lines_goes_to_the_plan() {
        for id in ["arch.wall_pick", "arch.grid_pick", "struct.beam_pick"] {
            let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
            a.section = Some(1);
            assert!(a.run(id));
            track(&mut a);
            assert_eq!(a.section, None, "{id}");
            assert_eq!(a.active_command(), Some(id));
        }
    }

    /// Leaves the running tool and starts `id` as frames of the app do.
    fn again(a: &mut EditorApp, id: &str) {
        a.ed.set_mode(Mode::Select);
        track(a);
        assert!(a.run(id));
        track(a);
    }

    #[test]
    fn a_pipe_comes_back_with_its_material_and_a_size_it_has() {
        let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
        a.quick.ux = UxState::default();
        again(&mut a, "mep.pipe");
        let pvc = ddc_model::PipeMaterial::ALL.iter().position(|m| *m == ddc_model::PipeMaterial::Pvc).unwrap() as u8;
        let o = &mut a.ed.model_tool_mut().unwrap().opts;
        (o.pipe_mat, o.dn) = (pvc, 75);
        track(&mut a);
        again(&mut a, "mep.pipe");
        let o = &a.ed.model_tool().unwrap().opts;
        assert_eq!((o.pipe_mat, o.dn), (pvc, 75));
        // a state kept without the material: the nearest size, not one that refuses every run
        a.quick.ux.set("tool.pipe", "pipe_mat", 0);
        again(&mut a, "mep.pipe");
        let o = &a.ed.model_tool().unwrap().opts;
        assert!(crate::tools::mep::material(o).by_dn(o.dn).is_some(), "DN{}", o.dn);
    }

    #[test]
    fn the_button_of_the_running_tool_keeps_its_options() {
        let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
        a.quick.ux = UxState::default();
        again(&mut a, "mep.duct");
        a.ed.model_tool_mut().unwrap().opts.width = 0.7;
        track(&mut a);
        assert!(a.run("mep.duct"));
        track(&mut a);
        assert_eq!(a.ed.model_tool().unwrap().opts.width, 0.7);
        assert_eq!(a.quick.ux.get_f64("tool.duct", "width"), Some(0.7));
    }

    #[test]
    fn last_used_values_come_back_and_tool_goes_to_plan() {
        let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
        a.run("arch.door");
        track(&mut a);
        assert_eq!(tool_key(&a.ed).as_deref(), Some("door"));
        a.ed.otool.ty.width = 1.25;
        track(&mut a);
        assert_eq!(a.quick.ux.get_f64("door", "width"), Some(1.25));
        a.ed.set_mode(Mode::Select);
        a.ed.opening_mode = false;
        track(&mut a);
        assert_eq!(a.quick.tool_was, None);
        // new session: the same defaults; a tool started in 3D stays there
        let ux = a.quick.ux.clone();
        let mut b = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
        b.quick.ux = ux;
        b.view3d = true;
        b.run("arch.door");
        track(&mut b);
        assert!((b.ed.otool.ty.width - 1.25).abs() < 1e-9);
        assert!(b.view3d);
        // walls: height
        b.ed.set_mode(Mode::Select);
        b.ed.opening_mode = false;
        track(&mut b);
        b.quick.ux.set("wall", "height", 3.3);
        b.run("arch.wall");
        track(&mut b);
        assert!((b.ed.height - 3.3).abs() < 1e-9);
    }
}
