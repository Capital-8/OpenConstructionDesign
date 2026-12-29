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
        // a draw of its own: copies in the shared draw carry all 12 triangles
        c.cfg.max_box_copies = 0;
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

/// What is selected or under the mouse keeps its own shape in a turn whose budget holds only a box.
#[test]
fn a_selected_or_hovered_group_stays_itself_under_a_tight_budget() {
    let rig = crate::synth::rig(crate::synth::env_backends(), (16, 16), crate::renderer::Quality::Off, Default::default());
    let rig = match pollster::block_on(rig) {
        Ok(r) => r,
        Err(e) => return crate::reveal_export::gpu_skipped(&e),
    };
    // two groups of bodies of three boxes: 3600 triangles each, 1200 as boxes
    let groups = (0..2u32)
        .map(|k| {
            let mut body = SceneMesh { element: 0, tag: 0, positions: vec![], triangles: vec![] };
            for i in 0..3 {
                let min = Vec3::new(0.2 * i as f32 - 0.3, 0.1, -0.2);
                let b = box_mesh(&Aabb { min, max: min + Vec3::new(0.1, 0.4, 1.1 + 0.01 * k as f32) }, 0, 0);
                let base = body.positions.len() as u32;
                body.positions.extend(b.positions);
                body.triangles.extend(b.triangles.iter().map(|t| t.map(|v| v + base)));
            }
            let inst = (0..100u32)
                .map(|e| {
                    let at = Vec3::new(3.0 + (e % 10) as f32, 3.0 + (e / 10) as f32, 1.0 + 3.0 * k as f32);
                    Inst { m: Mat4::from_translation(at), element: 70_000 + k * 100 + e }
                })
                .collect();
            Instanced::new(u64::from(k) + 1, Arc::new(body), inst)
        })
        .collect();
    let scene = Scene::new(vec![]).with_instanced(groups);
    let mut c = Chunks::default();
    c.cfg.big_tris = 0;
    c.cfg.sync_tris = u64::MAX;
    (c.cfg.tris_moving, c.cfg.tris_moving_least) = (5_600, 5_600);
    c.sync(&rig.device, &scene);
    // one group selected, the other under the mouse
    c.set_hot([70_000, 70_100, 70_100, 70_200], &[], 1);
    for i in 0..400 {
        let eye = Vec3::new(-25.0 - (i % 2) as f32 * 0.01, 8.0, 5.0);
        let vp = Mat4::perspective_infinite_reverse_rh(1.0, 1.0, 0.1) * Mat4::look_at_rh(eye, Vec3::new(8.0, 8.0, 3.0), Vec3::Z);
        c.cull(vp, (1000, 1000), eye, None);
        c.pump(&rig.device, &rig.queue);
        if i > 8 && c.frame_stats().pending == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(c.frame_stats().moving);
    assert_eq!((c.visible.len(), c.impostors.len()), (2, 0), "{:?}", c.frame_stats());
    for d in &c.visible {
        let Src::Inst { proto, .. } = &c.list[d.chunk as usize].src else { panic!("a group of copies") };
        let own = c.protos[proto].gpu[0].as_ref().unwrap();
        assert!(Arc::ptr_eq(d.level.as_ref().unwrap(), own), "a selected group was drawn coarser");
    }
}
