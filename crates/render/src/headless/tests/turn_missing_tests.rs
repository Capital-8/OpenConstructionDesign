// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Nothing visible goes missing while turning under view rules; `Views` is of the tests in `headless.rs`.

use super::*;
use crate::chunks::box_mesh;
use crate::scene::{tag_rgb, Aabb};
use crate::test_env::gpu_skipped;
use crate::chunks::{Inst, Instanced};
use glam::{Mat4, Vec3};

/// Small groups of two categories each, turning: one category hidden or half transparent, the group
/// small enough for a box or over the draw limit. What shows has its own pixels, what is hidden has none.
#[test]
fn a_turn_under_view_rules_keeps_every_visible_element() {
    let at = |k: u32| Vec3::new((k / 2) as f32 * 48.0 + 2.0 + (k % 2) as f32 * 4.0, 2.0, 0.0);
    let meshes = (0..8u32)
        .map(|k| box_mesh(&Aabb { min: at(k), max: at(k) + Vec3::splat(2.0) }, k + 1, tag_rgb([220, 30, 30], false)))
        .collect();
    let scene = Scene::new(meshes).with_cats((0..8).map(|k| 1 + (k % 2) as u8).collect());
    let size = (640u32, 400u32);
    let cam = |yaw: f32| OrbitCamera { target: Vec3::new(77.0, 3.0, 1.0), yaw, pitch: 0.5, distance: 220.0, scene_radius: 90.0, ..Default::default() };
    for second in [0.0f32, 0.5] {
        // as a box of its own size, and refused by the draw limit
        for over_limit in [false, true] {
            let mut v = match Views::new(&scene, 1, size) {
                Ok(v) => v,
                Err(e) => return gpu_skipped(&e),
            };
            v.r.redraw_at_rest = true;
            v.clear = wgpu::Color::WHITE;
            let mut cats = [1.0; 16];
            cats[2] = second;
            v.cats = Some(cats);
            v.r.chunks.cfg.big_tris = 0;
            v.r.chunks.cfg.sync_tris = u64::MAX;
            if over_limit {
                (v.r.chunks.cfg.impostor_px, v.r.chunks.cfg.draws_moving) = (0.0, 1);
            }
            v.r.set_scene(&v.device, &scene);
            v.r.chunks.build_all(&v.device);
            v.frame(&[cam(-1.55)]);
            let picture = v.frame(&[cam(-1.57)]).remove(0);
            let stats = v.r.chunks.frame_stats();
            assert!(stats.moving, "{stats:?}");
            for k in 0..8u32 {
                let p = cam(-1.57).project(at(k) + Vec3::splat(1.0), size.0 as f32 / size.1 as f32);
                let (x, y) = (((p.x + 1.0) * 0.5 * size.0 as f32) as usize, ((1.0 - p.y) * 0.5 * size.1 as f32) as usize);
                let red = (y - 2..=y + 2).any(|y| {
                    (x - 2..=x + 2).any(|x| {
                        let q = &picture[(y * size.0 as usize + x) * 4..][..3];
                        u16::from(q[0]) > u16::from(q[1]) + 30
                    })
                });
                let shown = k % 2 == 0 || second > 0.0;
                assert_eq!(red, shown, "coverage {second}, over the limit {over_limit}: element {}, {stats:?}", k + 1);
            }
        }
    }
}

/// Large groups, many more than the draw limit, of single bodies and of copies: turning, each is there.
#[test]
fn a_turn_over_the_limit_keeps_every_large_group() {
    let red = tag_rgb([220, 30, 30], false);
    let cube = |min: Vec3, side: f32, element: u32| box_mesh(&Aabb { min, max: min + Vec3::splat(side) }, element, red);
    let single = |k: u32| Vec3::new((k / 2) as f32 * 48.0 + 2.0 + (k % 2) as f32 * 8.0, 2.0, 0.0);
    let meshes = (0..6u32).map(|k| cube(single(k), 6.0, k + 1)).collect();
    let copy = |g: u32, e: u32| Vec3::new(g as f32 * 48.0 + 2.0 + (e % 10) as f32 * 1.2, 2.0, 20.0 + (e / 10) as f32 * 1.2);
    let groups = (0..3u32)
        .map(|g| {
            let inst = (0..100u32).map(|e| Inst { m: Mat4::from_translation(copy(g, e)), element: 100 + g * 100 + e }).collect();
            Instanced::new(u64::from(g) + 1, std::sync::Arc::new(cube(Vec3::ZERO, 0.8, 0)), inst)
        })
        .collect();
    let scene = Scene::new(meshes).with_instanced(groups);
    let size = (640u32, 400u32);
    let cam = |yaw: f32| OrbitCamera { target: Vec3::new(56.0, 3.0, 13.0), yaw, pitch: 0.1, distance: 95.0, scene_radius: 70.0, ..Default::default() };
    let mut v = match Views::new(&scene, 1, size) {
        Ok(v) => v,
        Err(e) => return gpu_skipped(&e),
    };
    v.r.redraw_at_rest = true;
    v.clear = wgpu::Color::WHITE;
    v.r.chunks.cfg.big_tris = 0;
    v.r.chunks.cfg.sync_tris = u64::MAX;
    // no group counts as small enough for a box
    v.r.chunks.cfg.impostor_max_px = 0.0;
    (v.r.chunks.cfg.impostor_px, v.r.chunks.cfg.draws_moving, v.r.chunks.cfg.max_box_copies) = (0.0, 1, 0);
    v.r.set_scene(&v.device, &scene);
    v.r.chunks.build_all(&v.device);
    let mut picture = vec![];
    // the meshes of the copies are loaded by the first moving frames
    for k in 0..200 {
        v.frame(&[cam(-1.55)]);
        picture = v.frame(&[cam(-1.57)]).remove(0);
        if k > 4 && v.r.chunks.frame_stats().pending == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let stats = v.r.chunks.frame_stats();
    assert!(stats.moving, "{stats:?}");
    let centres = (0..6).map(|k| single(k) + Vec3::splat(3.0)).chain((0..3).flat_map(|g| (0..100).map(move |e| copy(g, e) + Vec3::splat(0.4))));
    for (n, at) in centres.enumerate() {
        let p = cam(-1.57).project(at, size.0 as f32 / size.1 as f32);
        let (x, y) = (((p.x + 1.0) * 0.5 * size.0 as f32) as usize, ((1.0 - p.y) * 0.5 * size.1 as f32) as usize);
        let seen = (y - 2..=y + 2).any(|y| (x - 2..=x + 2).any(|x| {
            let q = &picture[(y * size.0 as usize + x) * 4..][..3];
            u16::from(q[0]) > u16::from(q[1]) + 30
        }));
        assert!(seen, "body {n} is missing, {stats:?}");
    }
}
