// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Probe, never joins: writes the pictures of the copies scene to `DDC_DUMP`.

use super::*;
use crate::chunks::{box_mesh, Inst, Instanced};
use crate::scene::{tag_rgb, Aabb};
use glam::{Mat4, Vec3};

fn layers(apart: bool) -> Scene {
    let colours = [[200, 60, 60], [60, 160, 60], [60, 60, 200]];
    let mut groups = vec![];
    for k in 0..12u32 {
        let b = Aabb { min: Vec3::new(-0.3, -0.2, 0.0), max: Vec3::new(0.3, 0.2, 1.2) };
        let body = std::sync::Arc::new(box_mesh(&b, 0, tag_rgb(colours[k as usize % 3], false)));
        let inst: Vec<Inst> = (0..100u32)
            .map(|e| {
                let at = Vec3::new((e % 10) as f32 * 1.5, (e / 10) as f32 * 1.5, k as f32 * 1.5);
                Inst { m: Mat4::from_translation(at) * Mat4::from_rotation_z(e as f32 * 0.4), element: k * 100 + e + 1 }
            })
            .collect();
        if apart {
            groups.extend(inst.into_iter().map(|i| Instanced::new(u64::from(i.element), body.clone(), vec![i]).with_own()));
        } else {
            groups.push(Instanced::new(u64::from(k) + 1, body, inst));
        }
    }
    Scene::new(vec![]).with_instanced(groups)
}

#[test]
fn probe_dump() {
    let out = std::path::PathBuf::from(std::env::var("DDC_DUMP").expect("DDC_DUMP"));
    let cam = |yaw: f32| OrbitCamera { target: Vec3::new(7.0, 7.0, 9.0), yaw, pitch: 0.3, distance: 80.0, scene_radius: 40.0, ..Default::default() };
    for variant in ["default", "crease0", "noprepass", "noedges", "nocontour", "noidedges", "nofx"] {
        for apart in [false, true] {
            for (name, step) in [("none", 0u32), ("odd", 2)] {
                let scene = layers(apart);
                let mut v = Views::new(&scene, 1, (640, 400)).expect("device");
                v.r.redraw_at_rest = true;
                v.clear = wgpu::Color::WHITE;
                v.r.chunks.cfg.big_tris = 0;
                v.r.chunks.cfg.sync_tris = u64::MAX;
                (v.r.chunks.cfg.impostor_px, v.r.chunks.cfg.impostor_max_px) = (0.0, 0.0);
                v.r.chunks.cfg.prepass_draws_moving = if variant == "noprepass" { 0 } else { u64::MAX };
                v.r.chunks.cfg.shadow_tris = 0;
                if variant == "crease0" {
                    v.r.chunks.cfg.crease_limit = 0;
                }
                let mut fx = crate::graphics::FrameFx::from_quality(Quality::High);
                let off = variant == "nofx";
                if variant == "noedges" || off {
                    fx.edges = false;
                }
                if variant == "nocontour" || off {
                    fx.contour = false;
                }
                if variant == "noidedges" || off {
                    fx.id_edges = false;
                }
                if variant != "default" && variant != "crease0" && variant != "noprepass" {
                    v.fx = Some(fx);
                }
                v.r.chunks.sync(&v.device, &scene);
                let selected: Vec<(u32, u32)> = (1..=1200u32).filter(|e| step > 0 && (e - 1) % step == 0).map(|e| (e, e + 1)).collect();
                v.r.set_selection(selected.into());
                let mut picture = vec![];
                for _ in 0..30 {
                    v.frame(&[cam(0.3)]);
                    picture = v.frame(&[cam(0.5)]).remove(0);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let s = v.r.chunks.frame_stats();
                let side = if apart { "apart" } else { "grouped" };
                println!("{variant} {side} {name}: draws {} moving {}", s.draws, s.moving);
                std::fs::write(out.join(format!("{variant}_{side}_{name}.raw")), &picture).unwrap();
            }
        }
    }
}
