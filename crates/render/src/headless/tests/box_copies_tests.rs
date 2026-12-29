// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Small moving copies against a draw per copy; `Views` is of the tests in `headless.rs`.

use super::*;
use crate::chunks::{box_mesh, Inst, Instanced};
use crate::scene::{tag_rgb, Aabb};
use crate::test_env::gpu_skipped;
use glam::{Mat4, Vec3};

/// Twelve layers of 100 boxes in three colours: each layer one group, or each box its own.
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
            // an own source: a lone copy would otherwise be merged into the mesh chunks
            groups.extend(inst.into_iter().map(|i| Instanced::new(u64::from(i.element), body.clone(), vec![i]).with_own()));
        } else {
            groups.push(Instanced::new(u64::from(k) + 1, body, inst));
        }
    }
    Scene::new(vec![]).with_instanced(groups)
}

/// Turning, the grouped copies show the picture of a draw per copy, pixel for pixel, and every
/// pixel belongs to the same element (told apart by selecting the elements bit by bit).
#[test]
fn moving_copies_show_the_picture_and_elements_of_separate_draws() {
    let cam = |yaw: f32| OrbitCamera { target: Vec3::new(7.0, 7.0, 9.0), yaw, pitch: 0.3, distance: 80.0, scene_radius: 40.0, ..Default::default() };
    let shots = |apart: bool| -> Result<Vec<Vec<u8>>, String> {
        let scene = layers(apart);
        let mut v = Views::new(&scene, 1, (640, 400))?;
        v.r.redraw_at_rest = true;
        v.clear = wgpu::Color::WHITE;
        v.r.chunks.cfg.big_tris = 0;
        v.r.chunks.cfg.sync_tris = u64::MAX;
        (v.r.chunks.cfg.impostor_px, v.r.chunks.cfg.impostor_max_px) = (0.0, 0.0);
        // a draw per copy is past the default: every draw gets the depth pass, as a group does
        v.r.chunks.cfg.prepass_draws_moving = u64::MAX;
        // a turning frame keeps the shadow map of an earlier one, whatever was loaded by then
        v.r.chunks.cfg.shadow_tris = 0;
        v.r.chunks.sync(&v.device, &scene);
        Ok((0..12u32)
            .map(|pass| {
                // pass 0 selects nothing, pass n the elements with bit n - 1 set
                let selected: Vec<(u32, u32)> = (1..=1200u32)
                    .filter(|e| pass > 0 && (e >> (pass - 1)) & 1 == 1)
                    .map(|e| (e, e + 1))
                    .collect();
                v.r.set_selection(selected.into());
                let mut picture = vec![];
                for k in 0..200 {
                    v.frame(&[cam(0.3)]);
                    picture = v.frame(&[cam(0.5)]).remove(0);
                    if k > 4 && v.r.chunks.frame_stats().pending == 0 {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let s = v.r.chunks.frame_stats();
                assert!(s.moving && s.pending == 0, "{s:?}");
                assert_eq!((s.triangles, s.draws), (14_400, if apart { 1200 } else { 12 }), "{s:?}");
                picture
            })
            .collect())
    };
    let (own, grouped) = match (shots(true), shots(false)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return gpu_skipped(&e),
    };
    let drawn = own[0].chunks(4).filter(|p| p[0] < 250 || p[1] < 250 || p[2] < 250).count();
    assert!(drawn > 2000, "{drawn} px of the bodies");
    for (pass, (a, b)) in own.iter().zip(&grouped).enumerate() {
        assert!(pass == 0 || *a != own[0], "pass {pass}: the selection shows");
        let far = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
        let first = a.chunks(4).zip(b.chunks(4)).enumerate().find(|(_, (p, q))| p != q);
        assert_eq!(far, 0, "pass {pass}: {far} px differ, first (pixel, colours) {first:?}");
    }
}

#[test]
fn probe_draw_per_copy_difference() {
    let cam = |yaw: f32| OrbitCamera { target: Vec3::new(7.0, 7.0, 9.0), yaw, pitch: 0.3, distance: 80.0, scene_radius: 40.0, ..Default::default() };
    // still: the same camera twice; frames: how many pairs are drawn before the picture is taken
    let shot = |apart: bool, still: bool, frames: u32, sorted_off: bool| -> Result<(Vec<u8>, String), String> {
        let scene = layers(apart);
        let mut v = Views::new(&scene, 1, (640, 400))?;
        v.r.redraw_at_rest = true;
        v.clear = wgpu::Color::WHITE;
        v.r.chunks.cfg.big_tris = 0;
        v.r.chunks.cfg.sync_tris = u64::MAX;
        (v.r.chunks.cfg.impostor_px, v.r.chunks.cfg.impostor_max_px) = (0.0, 0.0);
        v.r.chunks.cfg.prepass_draws_moving = if sorted_off { 0 } else { u64::MAX };
        v.r.chunks.cfg.shadow_tris = 0;
        v.r.chunks.sync(&v.device, &scene);
        let mut picture = vec![];
        for _ in 0..frames {
            v.frame(&[cam(if still { 0.5 } else { 0.3 })]);
            picture = v.frame(&[cam(0.5)]).remove(0);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let s = v.r.chunks.frame_stats();
        Ok((picture, format!("{s:?}")))
    };
    let diff = |a: &[u8], b: &[u8]| {
        let mut pairs = std::collections::HashMap::new();
        let (mut n, mut lo, mut hi) = (0, (640, 400), (0, 0));
        for (i, (p, q)) in a.chunks(4).zip(b.chunks(4)).enumerate().filter(|(_, (p, q))| p != q) {
            n += 1;
            lo = (lo.0.min(i % 640), lo.1.min(i / 640));
            hi = (hi.0.max(i % 640), hi.1.max(i / 640));
            *pairs.entry(([p[0], p[1], p[2]], [q[0], q[1], q[2]])).or_insert(0) += 1;
        }
        let mut top: Vec<_> = pairs.into_iter().collect();
        top.sort_by_key(|x: &(_, i32)| -x.1);
        top.truncate(6);
        format!("{n} px, box {lo:?}-{hi:?}, pairs {top:?}")
    };
    let mut said = String::new();
    let mut run = || -> Result<(), String> {
        let (g, gs) = shot(false, false, 30, false)?;
        let (a, as_) = shot(true, false, 30, false)?;
        said += &format!("\ngrouped {gs}\napart {as_}\n");
        said += &format!("MOVING grouped/apart: {}\n", diff(&g, &a));
        said += &format!("grouped/grouped again: {}\n", diff(&g, &shot(false, false, 30, false)?.0));
        said += &format!("apart/apart again: {}\n", diff(&a, &shot(true, false, 30, false)?.0));
        said += &format!("grouped 30/31 frames: {}\n", diff(&g, &shot(false, false, 31, false)?.0));
        said += &format!("apart 30/31 frames: {}\n", diff(&a, &shot(true, false, 31, false)?.0));
        said += &format!("NO PREPASS grouped/apart: {}\n", diff(&shot(false, false, 30, true)?.0, &shot(true, false, 30, true)?.0));
        let (gr, grs) = shot(false, true, 30, false)?;
        let (ar, ars) = shot(true, true, 30, false)?;
        said += &format!("still grouped {grs}\nstill apart {ars}\n");
        said += &format!("STILL grouped/apart: {}\n", diff(&gr, &ar));
        said += &format!("grouped moving/still: {}\n", diff(&g, &gr));
        said += &format!("apart moving/still: {}\n", diff(&a, &ar));
        said += &format!("grouped prepass on/off: {}\n", diff(&g, &shot(false, false, 30, true)?.0));
        said += &format!("apart prepass on/off: {}\n", diff(&a, &shot(true, false, 30, true)?.0));
        Ok(())
    };
    let r = run();
    panic!("probe {r:?}{said}");
}

#[test]
fn probe_selected_difference() {
    let cam = |yaw: f32| OrbitCamera { target: Vec3::new(7.0, 7.0, 9.0), yaw, pitch: 0.3, distance: 80.0, scene_radius: 40.0, ..Default::default() };
    let shot = |apart: bool, still: bool, sel: fn(u32) -> bool| -> Result<(Vec<u8>, String), String> {
        let scene = layers(apart);
        let mut v = Views::new(&scene, 1, (640, 400))?;
        v.r.redraw_at_rest = true;
        v.clear = wgpu::Color::WHITE;
        v.r.chunks.cfg.big_tris = 0;
        v.r.chunks.cfg.sync_tris = u64::MAX;
        (v.r.chunks.cfg.impostor_px, v.r.chunks.cfg.impostor_max_px) = (0.0, 0.0);
        v.r.chunks.cfg.prepass_draws_moving = u64::MAX;
        v.r.chunks.cfg.shadow_tris = 0;
        v.r.chunks.sync(&v.device, &scene);
        v.r.set_selection((1..=1200u32).filter(|e| sel(*e)).map(|e| (e, e + 1)).collect::<Vec<_>>().into());
        let mut picture = vec![];
        for _ in 0..30 {
            v.frame(&[cam(if still { 0.5 } else { 0.3 })]);
            picture = v.frame(&[cam(0.5)]).remove(0);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let s = v.r.chunks.frame_stats();
        Ok((picture, format!("draws {} moving {} hot-independent tris {}", s.draws, s.moving, s.triangles)))
    };
    let diff = |a: &[u8], b: &[u8]| {
        let mut pairs = std::collections::HashMap::new();
        let mut n = 0;
        for (p, q) in a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q) {
            n += 1;
            *pairs.entry(([p[0], p[1], p[2]], [q[0], q[1], q[2]])).or_insert(0) += 1;
        }
        let mut top: Vec<_> = pairs.into_iter().collect();
        top.sort_by_key(|x: &(_, i32)| -x.1);
        top.truncate(5);
        format!("{n} px {top:?}")
    };
    let none: fn(u32) -> bool = |_| false;
    let odd: fn(u32) -> bool = |e| e % 2 == 1;
    let all: fn(u32) -> bool = |_| true;
    let first: fn(u32) -> bool = |e| e <= 100;
    let mut said = String::new();
    let mut run = || -> Result<(), String> {
        for still in [false, true] {
            let (g0, a0) = (shot(false, still, none)?.0, shot(true, still, none)?.0);
            said += &format!("\nstill {still}: none grouped/apart: {}\n", diff(&g0, &a0));
            for (name, sel) in [("odd", odd), ("all", all), ("group 0", first)] {
                let ((g, gs), (a, as_)) = (shot(false, still, sel)?, shot(true, still, sel)?);
                said += &format!("still {still} {name}: [{gs}] [{as_}]\n  grouped/apart: {}\n", diff(&g, &a));
                said += &format!("  grouped none->sel: {}\n", diff(&g0, &g));
                said += &format!("  apart none->sel: {}\n", diff(&a0, &a));
                let at = 89259 * 4;
                said += &format!("  pixel: {:?} {:?} {:?} {:?}\n", &g0[at..at + 3], &a0[at..at + 3], &g[at..at + 3], &a[at..at + 3]);
            }
        }
        Ok(())
    };
    let r = run();
    panic!("probe {r:?}{said}");
}
