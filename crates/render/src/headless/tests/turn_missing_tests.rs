// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Nothing visible goes missing while turning under view rules; `Views` is of the tests in `headless.rs`.

use super::*;
use crate::chunks::box_mesh;
use crate::scene::{tag_rgb, Aabb};
use crate::test_env::gpu_skipped;
use glam::Vec3;

/// Small groups of two categories each, turning: one category hidden or half transparent, the group
/// small enough for a box or over the draw limit. Every element that shows has its own pixels.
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
            for k in (0..8u32).filter(|k| k % 2 == 0 || second > 0.0) {
                let p = cam(-1.57).project(at(k) + Vec3::splat(1.0), size.0 as f32 / size.1 as f32);
                let (x, y) = (((p.x + 1.0) * 0.5 * size.0 as f32) as usize, ((1.0 - p.y) * 0.5 * size.1 as f32) as usize);
                let red = (y - 2..=y + 2).any(|y| {
                    (x - 2..=x + 2).any(|x| {
                        let q = &picture[(y * size.0 as usize + x) * 4..][..3];
                        u16::from(q[0]) > u16::from(q[1]) + 30
                    })
                });
                assert!(red, "coverage {second}, over the limit {over_limit}: element {} is missing, {stats:?}", k + 1);
            }
        }
    }
}
