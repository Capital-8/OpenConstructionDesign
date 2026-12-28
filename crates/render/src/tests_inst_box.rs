// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Instances drawn at their box level, on a real device.
use super::*;

/// Copies too small for their mesh while the camera moves are drawn as their boxes, not left out.
#[test]
fn moving_copies_far_off_are_drawn_as_boxes() {
    let rig = crate::synth::rig(crate::synth::env_backends(), (16, 16), crate::renderer::Quality::Off, Default::default());
    let rig = match pollster::block_on(rig) {
        Ok(r) => r,
        Err(e) => return crate::reveal_export::gpu_skipped(&e),
    };
    // three boxes: its own mesh has 36 triangles, its box 12
    let mut body = SceneMesh { element: 0, tag: 0, positions: vec![], triangles: vec![] };
    for i in 0..3 {
        let min = Vec3::new(0.2 * i as f32, 0.0, 0.0);
        let b = box_mesh(&Aabb { min, max: min + Vec3::new(0.1, 0.5, 1.0) }, 0, 0);
        let base = body.positions.len() as u32;
        body.positions.extend(b.positions);
        body.triangles.extend(b.triangles.iter().map(|t| t.map(|v| v + base)));
    }
    let inst = (0..100u32)
        .map(|e| Inst { m: Mat4::from_translation(Vec3::new((e % 10) as f32, (e / 10) as f32, 0.0)), element: e })
        .collect();
    let scene = Scene::new(vec![]).with_instanced(vec![Instanced::new(1, Arc::new(body), inst)]);
    let mut c = Chunks::default();
    c.cfg.big_tris = 0;
    c.cfg.sync_tris = u64::MAX;
    c.sync(&rig.device, &scene);
    // the box level is built in the background; the eye keeps moving so the frame stays lean
    for i in 0..400 {
        let eye = Vec3::new(-400.0 - (i % 2) as f32, 5.0, 1.0);
        let vp = Mat4::perspective_infinite_reverse_rh(1.0, 1.0, 0.1)
            * Mat4::look_at_rh(eye, Vec3::new(5.0, 5.0, 0.5), Vec3::Z);
        c.cull(vp, (1000, 1000), eye, None);
        let s = c.frame_stats();
        if s.triangles == 1200 && s.boxes == 0 {
            return;
        }
        c.pump(&rig.device, &rig.queue);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let s = c.frame_stats();
    panic!("100 boxes expected: {} triangles, {} chunk boxes, {} skipped", s.triangles, s.boxes, s.lod_skipped);
}

/// Groups of small copies share a draw call per colour while the camera moves: every copy is there,
/// at its own box and under its own number. At rest each group is drawn as before.
#[test]
fn moving_groups_of_small_copies_share_their_draws() {
    let rig = crate::synth::rig(crate::synth::env_backends(), (16, 16), crate::renderer::Quality::Off, Default::default());
    let rig = match pollster::block_on(rig) {
        Ok(r) => r,
        Err(e) => return crate::reveal_export::gpu_skipped(&e),
    };
    let tags = [crate::scene::tag_rgb([200, 60, 60], false), crate::scene::tag_rgb([60, 60, 200], false)];
    let (kinds, each) = (12u32, 100u32);
    let mut truth: HashMap<u32, Aabb> = HashMap::new();
    let groups: Vec<Instanced> = (0..kinds)
        .map(|k| {
            // a body of three boxes, so that its own mesh is not its box
            let mut body = SceneMesh { element: 0, tag: tags[k as usize % 2], positions: vec![], triangles: vec![] };
            for i in 0..3 {
                let min = Vec3::new(0.2 * i as f32 - 0.3, 0.1, -0.2);
                let b = box_mesh(&Aabb { min, max: min + Vec3::new(0.1, 0.4, 1.1 + 0.01 * k as f32) }, 0, 0);
                let base = body.positions.len() as u32;
                body.positions.extend(b.positions);
                body.triangles.extend(b.triangles.iter().map(|t| t.map(|v| v + base)));
            }
            let inst = (0..each)
                .map(|e| {
                    // all inside one chunk cell
                    let at = Vec3::new(3.0 + (e % 10) as f32, 3.0 + (e / 10) as f32, 1.0 + k as f32);
                    let turn = Mat4::from_rotation_z((e % 4) as f32 * std::f32::consts::FRAC_PI_2);
                    Inst { m: Mat4::from_translation(at) * turn, element: 70_000 + k * each + e }
                })
                .collect();
            let g = Instanced::new(u64::from(k) + 1, Arc::new(body), inst);
            truth.extend(g.inst.iter().map(|i| (i.element, g.world_bounds(i))));
            g
        })
        .collect();
    let scene = Scene::new(vec![]).with_instanced(groups);
    let view = |x: f32| {
        let eye = Vec3::new(x, 5.0, 1.0);
        let vp = Mat4::perspective_infinite_reverse_rh(1.0, 1.0, 0.1) * Mat4::look_at_rh(eye, Vec3::new(5.0, 5.0, 6.0), Vec3::Z);
        (vp, eye)
    };
    let all = u64::from(kinds * each) * 12;
    // room for every copy, and room for only some of the groups
    for room in [usize::MAX, 350] {
        let mut c = Chunks::default();
        c.cfg.big_tris = 0;
        c.cfg.sync_tris = u64::MAX;
        c.cfg.max_box_copies = room;
        c.sync(&rig.device, &scene);
        assert_eq!(c.list.len(), kinds as usize, "one chunk per group");
        for i in 0..400 {
            let (vp, eye) = view(-400.0 - (i % 2) as f32);
            c.cull(vp, (1000, 1000), eye, None);
            c.pump(&rig.device, &rig.queue);
            if c.frame_stats().triangles == all {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let s = c.frame_stats();
        assert_eq!((s.triangles, s.drawn, s.dropped, s.boxes), (all, kinds as usize, 0, 0), "room {room}: {s:?}");
        let own = c.visible.len();
        assert_eq!(c.impostors.len() + own * each as usize, (kinds * each) as usize, "room {room}");
        assert_eq!(s.draws, (own + c.imp_runs.len()) as u64);
        if room == usize::MAX {
            assert_eq!((own, s.draws), (0, 2), "a draw per colour");
        } else {
            assert_eq!(own, kinds as usize - 3, "three groups fit, the others keep their own draws");
        }
        let unit = Aabb { min: Vec3::ZERO, max: Vec3::ONE };
        let mut seen = HashSet::new();
        for &(tag, a, b) in &c.imp_runs {
            for r in &c.impostors[a as usize..b as usize] {
                let e = row_element(r);
                assert!(seen.insert(e), "element {e} twice");
                assert_eq!(tag & 0xFF_FFFF, tags[((e - 70_000) / each) as usize % 2] & 0xFF_FFFF);
                let m = Mat4::from_cols_array(&[r[0], r[1], r[2], 0.0, r[4], r[5], r[6], 0.0, r[8], r[9], r[10], 0.0, r[12], r[13], r[14], 1.0]);
                let (got, want) = (transform_box(&unit, &m), &truth[&e]);
                assert!(got.min.distance(want.min) < 1e-3 && got.max.distance(want.max) < 1e-3, "{e}: {got:?}, {want:?}");
            }
        }
        // the camera stops: the shared draws are for motion only
        let (vp, eye) = view(-400.0);
        for _ in 0..3 {
            c.cull(vp, (1000, 1000), eye, None);
            c.pump(&rig.device, &rig.queue);
        }
        let s = c.frame_stats();
        assert!(!s.moving && c.impostors.is_empty(), "{s:?}");
        assert_eq!((c.visible.len(), s.drawn), (kinds as usize, kinds as usize), "{s:?}");
    }
}

/// A flat body still gives its box three sides that are not zero, so that its faces have normals.
#[test]
fn a_flat_copy_has_a_box_with_normals() {
    let row = inst_row(&Inst { m: Mat4::from_translation(Vec3::new(3.0, 4.0, 5.0)), element: 9 });
    let r = copy_row(&row, &Aabb { min: Vec3::new(-1.0, -2.0, 0.0), max: Vec3::new(1.0, 2.0, 0.0) });
    assert_eq!((r[0], r[5], &r[12..15]), (2.0, 4.0, &[2.0, 2.0, 5.0][..]));
    assert!(r[10] > 0.0 && r[10] < 1e-3);
    assert_eq!((row_element(&r), r[15]), (9, 1.0));
}
