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

/// A budget far too small for the model: every group in view is drawn, as copies or as one block,
/// and a slow turn does not make groups change back and forth.
#[test]
fn a_tight_budget_leaves_nothing_out_and_does_not_flicker() {
    let rig = crate::synth::rig(crate::synth::env_backends(), (16, 16), crate::renderer::Quality::Off, Default::default());
    let rig = match pollster::block_on(rig) {
        Ok(r) => r,
        Err(e) => return crate::reveal_export::gpu_skipped(&e),
    };
    let post = Arc::new(box_mesh(&Aabb { min: Vec3::ZERO, max: Vec3::new(0.4, 0.4, 2.5) }, 0, 0));
    let inst = (0..6400u32)
        .map(|e| Inst { m: Mat4::from_translation(Vec3::new((e % 80) as f32 * 2.0, (e / 80) as f32 * 2.0, 0.0)), element: e })
        .collect();
    let scene = Scene::new(vec![]).with_instanced(vec![Instanced::new(1, post, inst)]);
    let mut c = Chunks::default();
    c.cfg.big_tris = 0;
    c.cfg.sync_tris = u64::MAX;
    c.sync(&rig.device, &scene);
    let look = |c: &mut Chunks, turn: f32| {
        let mid = Vec3::new(80.0, 80.0, 1.0);
        let eye = mid + Vec3::new(turn.cos(), turn.sin(), 0.6) * 150.0;
        let vp = Mat4::perspective_infinite_reverse_rh(1.0, 1.0, 0.1) * Mat4::look_at_rh(eye, mid, Vec3::Z);
        c.cull(vp, (300, 300), eye, None);
        c.pump(&rig.device, &rig.queue);
        c.frame_stats()
    };
    for i in 0..400 {
        look(&mut c, (i % 2) as f32 * 0.01);
        if i > 4 && c.frame_stats().pending == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let all = look(&mut c, 0.0);
    assert_eq!((all.dropped, all.pending), (0, 0));
    (c.cfg.tris_moving, c.cfg.tris_moving_least) = (all.triangles / 3, 0);
    let (mut before, mut changes, mut blocks) = (HashSet::new(), HashMap::<u64, u32>::new(), 0);
    for i in 0..120 {
        let s = look(&mut c, i as f32 * 0.002);
        assert_eq!(s.drawn + s.boxes, s.chunks - s.culled - s.lod_skipped, "frame {i}: a group is missing");
        blocks = blocks.max(c.motion.blocks.len());
        if i > 0 {
            for k in c.motion.blocks.symmetric_difference(&before) {
                *changes.entry(*k).or_default() += 1;
            }
        }
        before = c.motion.blocks.clone();
    }
    assert!(blocks > 0, "the budget never acted");
    assert!(changes.values().all(|&n| n <= 2), "groups flicker: {changes:?}");
    // a second view with room for everything must not take over what this one shows as blocks
    let mine = c.motion.blocks.clone();
    let mut other = crate::perf::Motion::default();
    c.swap_motion(&mut other);
    c.cfg.tris_moving = u64::MAX;
    look(&mut c, 1.0);
    c.swap_motion(&mut other);
    assert_eq!(c.motion.blocks, mine, "another view changed the blocks of this one");
}

/// Groups the card culls are drawn from whole boxes and counted as such; the others by the faces that show.
#[test]
fn a_box_is_counted_as_it_is_drawn() {
    let rig = crate::synth::rig(crate::synth::env_backends(), (16, 16), crate::renderer::Quality::Off, Default::default());
    let rig = match pollster::block_on(rig) {
        Ok(r) => r,
        Err(e) => return crate::reveal_export::gpu_skipped(&e),
    };
    let post = Arc::new(box_mesh(&Aabb { min: Vec3::ZERO, max: Vec3::new(0.4, 0.4, 2.5) }, 0, 0));
    let inst = (0..100u32)
        .map(|e| Inst { m: Mat4::from_translation(Vec3::new((e % 10) as f32, (e / 10) as f32, 0.0)), element: e })
        .collect();
    let scene = Scene::new(vec![]).with_instanced(vec![Instanced::new(1, post, inst)]);
    for (card, triangles) in [(false, 600), (true, 1200)] {
        let mut c = Chunks::default();
        c.cfg.big_tris = 0;
        c.cfg.sync_tris = u64::MAX;
        c.enable_placement_cull(&rig.device, card.then(wgpu::DownlevelFlags::all));
        if card && c.cull_engine().is_none() {
            return crate::reveal_export::gpu_skipped("no culling on the card");
        }
        c.sync(&rig.device, &scene);
        c.closed = true;
        let mut got = 0;
        for i in 0..400 {
            let eye = Vec3::new(-20.0 - (i % 2) as f32 * 0.01, -20.0, 15.0);
            let vp = Mat4::perspective_infinite_reverse_rh(1.0, 1.0, 0.1)
                * Mat4::look_at_rh(eye, Vec3::new(5.0, 5.0, 1.0), Vec3::Z);
            c.cull(vp, (1000, 1000), eye, None);
            got = c.frame_stats().triangles;
            if got == triangles && c.frame_stats().pending == 0 {
                break;
            }
            c.pump(&rig.device, &rig.queue);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(got, triangles, "card culling {card}");
    }
}
