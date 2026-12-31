// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The drawing buttons in the 3D view: the aids of the plan, exact places, hints before the click.

use super::*;
use ddc_geom::v2;

/// Shift turns the orthogonal lock over at once, without a move of the mouse.
#[test]
fn shift_frees_the_lock_of_a_ribbon_wall_in_3d() {
    let mut r = Rig::new("arch.wall");
    (r.a.ed.tool.ortho, r.a.ed.tool.grid_on) = (true, false);
    r.click(0.0, 0.0);
    r.hover(3.2, 1.4, 0.0);
    let p = r.a.ed.wall_snapped();
    assert!((p - v2(3.2, 0.0)).len() < 1e-2, "locked on the axis: {p:?}");
    r.mods.shift = true;
    r.settle();
    let p = r.a.ed.wall_snapped();
    assert!((p - v2(3.2, 1.4)).len() < 1e-2, "Shift: the point is the pointer's: {p:?}");
}

/// Alt turns every snap off.
#[test]
fn alt_turns_the_snaps_off_in_3d() {
    let mut r = Rig::new("arch.wall");
    r.a.ed.tool.grid_on = true;
    r.hover(1.05, 1.0, 0.0);
    let p = r.a.ed.wall_snapped();
    assert!((p - v2(1.0, 1.0)).len() < 1e-6, "on the grid: {p:?}");
    r.mods.alt = true;
    r.settle();
    let p = r.a.ed.wall_snapped();
    assert!((p - v2(1.05, 1.0)).len() < 1e-2, "Alt: the point is the pointer's: {p:?}");
}

/// A plan zoomed far out leaves a wide snap radius and a coarse grid; they are not those of 3D.
#[test]
fn the_zoom_of_the_plan_does_not_move_a_point_drawn_in_3d() {
    let mut r = Rig::new("arch.wall");
    (r.a.ed.tool.radius, r.a.ed.tool.grid) = (20.0, 10.0);
    r.click(2.0, 1.0);
    r.click(5.0, 1.0);
    r.key(Key::Escape);
    let w = r.rows(WALLS);
    assert_eq!(w.len(), 1, "{:?}", r.a.ed.status);
    r.on_level(&w[0], &[2.0, 1.0, 5.0, 1.0]);
}

/// The floor button in its "by walls" mode takes the wall whose face is clicked in 3D.
#[test]
fn a_ribbon_floor_takes_the_wall_face_clicked_in_3d() {
    let mut r = Rig::new("arch.wall");
    r.click(0.0, 0.0);
    r.click(4.0, 0.0);
    r.key(Key::Escape);
    r.key(Key::Escape);
    let up = r.a.ed.walls[0].height * 0.5;
    assert!(r.a.run("arch.floor"));
    r.settle();
    {
        let a = r.a.ed.model_tool_mut().expect("the floor tool");
        (a.opts.walls, a.opts.pick) = (true, false);
    }
    r.click_up(1.3, 0.0, up);
    let picked = r.a.ed.model_tool().map(|a| a.picked.clone());
    assert_eq!(picked, Some(vec![r.a.ed.walls[0].id]), "{:?}", r.a.ed.status);
}

/// A click with a mistyped length on a raised plane says so and keeps the text.
#[test]
fn a_click_on_a_raised_plane_does_not_drop_a_mistyped_length() {
    let mut r = Rig::new("");
    r.raise(0.5);
    assert!(r.a.run("e3d.wall"));
    r.settle();
    r.click_up(0.0, 0.0, 0.5);
    r.frame(vec![Event::Text("3..5".into())]);
    r.click_up(4.0, 0.0, 0.5);
    assert!(r.rows(WALLS).is_empty(), "no wall to the cursor instead");
    assert_eq!(r.a.view.e3.typing.as_deref(), Some("3..5"));
}

/// A wall, floor or column over an upright work plane is refused at the cursor, before the click.
#[test]
fn an_upright_work_plane_is_refused_before_the_click() {
    let mut r = Rig::new("");
    let why = tr(r.a.view.e3.ru, "e3d.err.horizontal");
    let elev = r.a.ed.scene_elevation();
    let e = &mut r.a.view.e3;
    (e.plane, e.plane_user, e.plane_elev) = (WorkPlane::vertical(1, (0.0, 0.0), (1.0, 0.0)).unwrap(), true, elev);
    r.settle();
    let said = |r: &Rig| r.texts.iter().any(|t| t.contains(&why));
    for (command, refused) in [("e3d.wall", true), ("e3d.floor", true), ("e3d.column", true), ("e3d.beam", false)] {
        assert!(r.a.run(command), "{command}");
        r.settle();
        r.hover(1.0, 0.0, 1.0);
        assert_eq!(said(&r), refused, "{command}: {:?}", r.texts);
        r.leave();
    }
}

/// A wall on a raised plane is shown with its thickness and height before the click.
#[test]
fn a_wall_over_a_raised_plane_is_previewed_as_a_body() {
    let mut r = Rig::new("");
    r.raise(0.5);
    assert!(r.a.run("e3d.wall"));
    r.settle();
    let ghost = crate::overlay::pal(r.a.view.dark).ghost_fill();
    r.click_up(0.0, 0.0, 0.5);
    r.hover(3.0, 0.0, 0.5);
    assert!(r.fills.contains(&ghost), "the body of the wall: {:?}", r.fills);
    let c = r.a.view.e3.create.as_ref().expect("the wall tool");
    let Some(crate::interact::Prim::Band { axis, height, width, .. }) = create::wall_body(&r.a.ed, c, Vec3::new(3.0, 0.0, 0.5)) else {
        panic!("no body")
    };
    assert!((axis[0].z - r.a.ed.elevation - 0.5).abs() < 1e-6, "{axis:?}");
    assert!((height - r.a.ed.height).abs() < 1e-9 && width > 0.0);
}
