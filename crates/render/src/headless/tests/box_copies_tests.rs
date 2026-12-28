// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Small moving copies in shared draws, in pictures; `Views` is of the tests in `headless.rs`.

use super::*;
use crate::chunks::{box_mesh, Inst, Instanced};
use crate::scene::{tag_rgb, Aabb};
use crate::test_env::gpu_skipped;
use glam::{Mat4, Vec3};

/// Two views of one submission, both moving: with shared draws and with a draw per group the
/// pictures are the same, but for a few edge pixels where the last bit of a corner differs.
#[test]
fn shared_draws_of_moving_copies_show_the_same_picture() {
    let colours = [[200, 60, 60], [60, 160, 60], [60, 60, 200]];
    let groups = (0..12u32)
        .map(|k| {
            let b = Aabb { min: Vec3::new(-0.3, -0.2, 0.0), max: Vec3::new(0.3, 0.2, 1.2) };
            let body = box_mesh(&b, 0, tag_rgb(colours[k as usize % 3], false));
            let inst = (0..100u32)
                .map(|e| {
                    let at = Vec3::new((e % 10) as f32 * 1.5, (e / 10) as f32 * 1.5, k as f32 * 1.5);
                    Inst { m: Mat4::from_translation(at) * Mat4::from_rotation_z(e as f32 * 0.4), element: k * 100 + e + 1 }
                })
                .collect();
            Instanced::new(u64::from(k) + 1, std::sync::Arc::new(body), inst)
        })
        .collect();
    let scene = Scene::new(vec![]).with_instanced(groups);
    let Ok(mut v) = Views::new(&scene, 2, (640, 400)) else { return gpu_skipped("no picture") };
    v.r.redraw_at_rest = true;
    v.together = true;
    v.clear = wgpu::Color::WHITE;
    v.r.chunks.cfg.big_tris = 0;
    v.r.chunks.sync(&v.device, &scene);
    let cam = |yaw: f32| OrbitCamera { target: Vec3::new(7.0, 7.0, 9.0), yaw, pitch: 0.3, distance: 80.0, scene_radius: 40.0, ..Default::default() };
    let (here, there) = ([cam(0.3), cam(1.9)], [cam(0.5), cam(2.1)]);
    for k in 0..200 {
        v.frame(if k % 2 == 0 { &here } else { &there });
        let s = v.r.chunks.frame_stats();
        if k > 4 && s.pending == 0 && s.draws <= 3 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let mut shot = |room: usize| {
        v.r.chunks.cfg.max_box_copies = room;
        v.frame(&there);
        let p = v.frame(&here);
        (p, v.r.chunks.frame_stats())
    };
    let ((own, a), (shared, b)) = (shot(0), shot(usize::MAX));
    assert!(a.moving && b.moving);
    assert_eq!((a.triangles, a.drawn), (b.triangles, b.drawn), "nothing is left out");
    assert!(b.draws <= 3 && a.draws >= 12, "{} draws instead of {}", b.draws, a.draws);
    for (n, (x, y)) in own.iter().zip(&shared).enumerate() {
        let drawn = x.chunks(4).filter(|p| p[0] < 250 || p[1] < 250 || p[2] < 250).count();
        let far = x.chunks(4).zip(y.chunks(4)).filter(|(p, q)| diff(p, q) > 24).count();
        assert!(drawn > 2000, "view {n}: {drawn} px of the bodies");
        assert!(far <= 20, "view {n}: {far} px differ");
    }
}
