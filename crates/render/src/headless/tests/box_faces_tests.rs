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
    let scene = posts();
    let mut boxes: Vec<(u32, Mat4, Aabb)> = scene
        .instanced
        .iter()
        .flat_map(|g| g.inst.iter().map(|i| (i.element, i.m, Aabb { min: Vec3::ZERO, max: Vec3::new(0.3, 0.5, 2.5) })))
        .collect();
    boxes.push((9000, Mat4::IDENTITY, Aabb { min: Vec3::new(-2.0, -2.0, -0.3), max: Vec3::new(42.0, 42.0, 0.0) }));
    // the nearest box under a point of the picture: element, face (axis, high side), |n.v|, distance
    let hit = |c: &OrbitCamera, x: f32, y: f32| -> String {
        let ray = c.ray(x / 160.0 * 2.0 - 1.0, 1.0 - y / 120.0 * 2.0, 160.0 / 120.0);
        let mut best: Option<(f32, u32, usize, bool, f32)> = None;
        for &(e, m, b) in &boxes {
            let inv = m.inverse();
            let (o, d) = (inv.transform_point3(ray.origin), inv.transform_vector3(ray.dir));
            let (mut near, mut far, mut face) = (f32::NEG_INFINITY, f32::INFINITY, (0, false));
            for a in 0..3 {
                let (p, q) = ((b.min[a] - o[a]) / d[a], (b.max[a] - o[a]) / d[a]);
                if p.min(q) > near {
                    (near, face) = (p.min(q), (a, d[a] < 0.0));
                }
                far = far.min(p.max(q));
            }
            if near <= far && near > 0.0 && best.is_none_or(|b| near < b.0) {
                let mut n = Vec3::ZERO;
                n[face.0] = 1.0;
                let n = glam::Mat3::from_mat4(inv).transpose() * n;
                best = Some((near, e, face.0, face.1, n.normalize().dot(ray.dir).abs()));
            }
        }
        match best {
            Some((t, e, a, high, cos)) => format!("{e}:{}{} cos {cos:.4} t {t:.3}", ["x", "y", "z"][a], if high { "+" } else { "-" }),
            None => "sky".into(),
        }
    };
    let mut report = format!("samples {}\n", crate::graphics::FrameFx::from_quality(Quality::High).samples);
    for k in 0..20 {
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
        let (a, sa) = shot(true);
        let (b, sb) = shot(false);
        let (a2, _) = shot(true);
        let (b2, _) = shot(false);
        let off = shadow_tests::pixels_off;
        report += &format!(
            "cam {k}: whole/faces {} whole/whole {} faces/faces {} faces/faces-again-whole {} tris {} {}\n",
            off(&a, &b), off(&a, &a2), off(&b, &b2), off(&a2, &b2), sa.triangles, sb.triangles
        );
        let c = cam(k, 0.0);
        for (i, (p, q)) in a.chunks(4).zip(b.chunks(4)).enumerate().filter(|(_, (p, q))| p != q).take(if k < 4 { 6 } else { 2 }) {
            let (x, y) = ((i % 160) as f32, (i / 160) as f32);
            report += &format!("  ({x},{y}) {:?} {:?}\n", &p[..3], &q[..3]);
            for (dx, dy) in [(0.5, 0.5), (0.05, 0.05), (0.95, 0.05), (0.05, 0.95), (0.95, 0.95)] {
                report += &format!("    +({dx},{dy}) {}\n", hit(&c, x + dx, y + dy));
            }
        }
    }
    panic!("{report}");
}
