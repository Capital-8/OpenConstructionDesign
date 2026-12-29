// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Small moving copies against a draw per copy; `Views` is of the tests in `headless.rs`.

use super::*;
use crate::chunks::{box_mesh, Inst, Instanced};
use crate::scene::{tag_rgb, Aabb};
use crate::test_env::gpu_skipped;
use glam::{Mat4, Vec3};

/// Twelve groups of 100 boxes in three colours, stacked in layers or side by side on the ground;
/// `apart`: every box a group of its own.
fn copies(flat: bool, apart: bool) -> Scene {
    let colours = [[200, 60, 60], [60, 160, 60], [60, 60, 200]];
    let mut groups = vec![];
    for k in 0..12u32 {
        let b = Aabb { min: Vec3::new(-0.3, -0.2, 0.0), max: Vec3::new(0.3, 0.2, 1.2) };
        let body = std::sync::Arc::new(box_mesh(&b, 0, tag_rgb(colours[k as usize % 3], false)));
        let inst: Vec<Inst> = (0..100u32)
            .map(|e| {
                let at = if flat {
                    let n = k * 100 + e;
                    Vec3::new((n % 40) as f32 * 1.5, (n / 40) as f32 * 1.5, 0.0)
                } else {
                    Vec3::new((e % 10) as f32 * 1.5, (e / 10) as f32 * 1.5, k as f32 * 1.5)
                };
                Inst { m: Mat4::from_translation(at) * Mat4::from_rotation_z(e as f32 * 0.4), element: k * 100 + e + 1 }
            })
            .collect();
        if apart {
            // an own source: a lone copy would otherwise be merged into the mesh chunks
            groups.extend(inst.into_iter().map(|i| Instanced::new(u64::from(i.element), body.clone(), vec![i]).with_own()));
        } else {
            groups.push(Instanced::new(u64::from(k) + 1, body, inst));
        }
    }
    Scene::new(vec![]).with_instanced(groups)
}

/// Turning pictures, one per pass: pass 0 selects nothing, passes 1 to 11 the elements with one
/// bit of their number set, pass 12 all of them. `depth` off: no depth pass, so no contour.
fn turning(flat: bool, apart: bool, passes: u32, depth: bool) -> Result<Vec<Vec<u8>>, String> {
    // side by side from above, every box in view and apart from its neighbours
    let (target, pitch, yaws) = if flat {
        (Vec3::new(29.25, 21.75, 0.0), 1.5, [1.37, 1.57])
    } else {
        (Vec3::new(7.0, 7.0, 9.0), 0.3, [0.3, 0.5])
    };
    let cam = |yaw: f32| OrbitCamera { target, yaw, pitch, distance: 80.0, scene_radius: 40.0, ..Default::default() };
    let scene = copies(flat, apart);
    let mut v = Views::new(&scene, 1, (640, 400))?;
    v.r.redraw_at_rest = true;
    v.clear = wgpu::Color::WHITE;
    v.r.chunks.cfg.big_tris = 0;
    v.r.chunks.cfg.sync_tris = u64::MAX;
    (v.r.chunks.cfg.impostor_px, v.r.chunks.cfg.impostor_max_px) = (0.0, 0.0);
    // no copy is too small to draw: a lone one would be skipped where its group is not
    (v.r.chunks.cfg.cull_px, v.r.chunks.cfg.inst_skip_px) = (0.0, 0.0);
    // a draw per copy is past the default limit of the depth pass: none, or every draw
    v.r.chunks.cfg.prepass_draws_moving = if depth { u64::MAX } else { 0 };
    // a turning frame keeps the shadow map of an earlier one, whatever was loaded by then
    v.r.chunks.cfg.shadow_tris = 0;
    v.r.chunks.sync(&v.device, &scene);
    Ok((0..passes)
        .map(|pass| {
            let mut selected: Vec<(u32, u32)> = (1..=1200u32)
                .filter(|e| pass == 12 || (pass > 0 && (e >> (pass - 1)) & 1 == 1))
                .map(|e| (e, e + 1))
                .collect();
            if pass > 0 {
                // no element: the set is searched only when it holds two ranges or more
                selected.push((5000, 5001));
            }
            v.r.set_selection(selected.into());
            let mut picture = vec![];
            for k in 0..200 {
                v.frame(&[cam(yaws[0])]);
                picture = v.frame(&[cam(yaws[1])]).remove(0);
                if k > 4 && v.r.chunks.frame_stats().pending == 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let s = v.r.chunks.frame_stats();
            assert!(s.moving && s.pending == 0, "{s:?}");
            // side by side a group spans several cells and takes a draw in each
            let draws = if apart { 1200 } else if flat { 48 } else { 12 };
            assert_eq!((s.triangles, s.draws), (14_400, draws), "{s:?}");
            picture
        })
        .collect())
}

/// Turning, the grouped copies show the picture of a draw per copy, pixel for pixel, and every
/// pixel belongs to the same element (selected bit by bit of the element numbers). Selections are
/// compared without the depth pass: a group with a selected copy takes the exact level and the
/// depth pass, so the contour shows on all its copies, a draw per copy only on the selected one
/// (as in 2.1.4).
#[test]
fn moving_copies_show_the_picture_and_elements_of_separate_draws() {
    for (flat, passes, depth) in [(false, 1u32, true), (false, 13, false), (true, 13, false)] {
        let (own, grouped) = match (turning(flat, true, passes, depth), turning(flat, false, passes, depth)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => return gpu_skipped(&e),
        };
        let drawn = own[0].chunks(4).filter(|p| p[0] < 250 || p[1] < 250 || p[2] < 250).count();
        assert!(drawn > 2000, "flat {flat}: {drawn} px of the bodies");
        for (pass, (a, b)) in own.iter().zip(&grouped).enumerate() {
            assert!(pass == 0 || *a != own[0], "flat {flat}, pass {pass}: the selection shows");
            let far = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
            let first = a.chunks(4).zip(b.chunks(4)).enumerate().find(|(_, (p, q))| p != q);
            assert_eq!(far, 0, "flat {flat}, depth {depth}, pass {pass}: {far} px differ, first (pixel, colours) {first:?}");
        }
    }
}
