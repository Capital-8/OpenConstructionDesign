// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Copies of a box drawn by the faces that can be seen: half the triangles, the same picture.
use super::*;
use crate::chunks::{box_mesh, Inst, Instanced};
use glam::{Mat4, Quat};
use std::sync::Arc;

/// Posts in three directions, one of them mirrored, over a slab.
fn posts() -> Scene {
    let post = Arc::new(box_mesh(&Aabb { min: Vec3::ZERO, max: Vec3::new(0.3, 0.5, 2.5) }, 0, 7));
    let slab = box_mesh(&Aabb { min: Vec3::new(-2.0, -2.0, -0.3), max: Vec3::new(42.0, 42.0, 0.0) }, 9000, 3);
    let turns = [(0.0, 1.0), (0.7, 1.0), (2.1, -1.0)];
    let groups = turns.iter().enumerate().map(|(g, &(turn, side))| {
        let inst = (0..100u32)
            .map(|i| {
                let at = Vec3::new((i % 10) as f32 * 4.0 + g as f32 * 1.3, (i / 10) as f32 * 4.0, 0.0);
                let m = Mat4::from_scale_rotation_translation(Vec3::new(side, 1.0, 1.0), Quat::from_rotation_z(turn), at);
                Inst { m, element: g as u32 * 1000 + i }
            })
            .collect();
        Instanced::new(g as u64 + 1, post.clone(), inst)
    });
    Scene::new(vec![slab]).with_instanced(groups.collect())
}

#[test]
fn turning_boxes_look_the_same_with_half_their_triangles() {
    let mut v = match Views::new(&Scene::default(), 1, (160, 120)) {
        Ok(v) => v,
        Err(e) => return gpu_skipped(&e),
    };
    // a big model: only its moving frames leave anything out
    v.r.chunks.cfg.big_tris = 0;
    v.r.chunks.cfg.sync_tris = u64::MAX;
    // faces are left out of a group's own draw; the shared draw of small copies has whole boxes
    v.r.chunks.cfg.max_box_copies = 0;
    v.r.set_scene(&v.device, &posts());
    v.r.chunks.build_all(&v.device);
    let cam = |k: u32, step: f32| OrbitCamera {
        target: Vec3::new(20.0, 20.0, 1.0),
        yaw: k as f32 * 0.61 + step,
        pitch: [0.2, 0.7, 1.4, -0.3][k as usize % 4],
        distance: [50.0, 90.0, 130.0][k as usize % 3],
        scene_radius: 40.0,
        ortho: k % 5 == 4,
        ..Default::default()
    };
    let mut halved = 0;
    for k in 0..20 {
        // the same picture twice, each time reached from another camera, so both are moving frames
        let mut shot = |whole: bool| {
            v.r.chunks.whole_boxes = whole;
            for _ in 0..200 {
                v.frame(&[cam(k, 0.05)]);
                let p = v.frame(&[cam(k, 0.0)]).remove(0);
                let s = v.r.chunks.frame_stats();
                if s.pending == 0 {
                    return (p, s);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("camera {k}: still loading")
        };
        let ((a, whole), (b, three)) = (shot(true), shot(false));
        assert!(whole.moving && three.moving);
        assert_eq!((whole.drawn, whole.dropped), (three.drawn, three.dropped), "camera {k}");
        // where and what differs tells a hole from a tie of two faces
        let off: Vec<_> = a.chunks(4).zip(b.chunks(4)).enumerate().filter(|(_, (p, q))| p != q).map(|(i, (p, q))| (i % 160, i / 160, p, q)).take(8).collect();
        assert_eq!(shadow_tests::pixels_off(&a, &b), 0, "camera {k}: another picture, (x, y, whole, faces) {off:?}");
        assert!(three.triangles <= whole.triangles);
        halved += usize::from(three.triangles * 10 < whole.triangles * 6);
    }
    assert!(halved >= 8, "only {halved} of 20 cameras draw about half");
}
