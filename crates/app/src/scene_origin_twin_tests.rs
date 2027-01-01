// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The same model with the scene origin at zero and forced away from it: every scene point must
//! move by exactly the origin. A cast that skips the origin stays where it was.

use crate::edit3d::pick::{Cat, Target};
use crate::edit3d::scene3d::{self, compose};
use crate::editor::Editor;
use crate::scene_origin::SceneOrigin;
use ddc_render::glam::Vec3;

/// Exact in f32 and f64, so the shift itself adds no error.
const FORCED: SceneOrigin = SceneOrigin { x: 1234.5, y: -987.25, z: 0.0 };

/// Vertices of the provider bodies of `t`, in scene order.
fn points(ed: &mut Editor, t: Target) -> Vec<Vec3> {
    let (sc, targets) = compose(ed);
    sc.meshes
        .iter()
        .filter(|m| scene3d::target_of(m.element, &targets) == Some(Some(t)))
        .flat_map(|m| m.positions.iter().map(|p| Vec3::from_array(*p)))
        .collect()
}

/// The bodies of `targets` follow the origin.
fn assert_follows(ed: &mut Editor, targets: &[Target]) {
    for &t in targets {
        ed.plan_origin = SceneOrigin::default();
        let near = points(ed, t);
        ed.plan_origin = FORCED;
        let far = points(ed, t);
        assert!(!near.is_empty(), "{t:?} is not in the scene");
        assert_eq!(near.len(), far.len(), "{t:?}");
        for (n, f) in near.iter().zip(&far) {
            let w = FORCED.to_world(*f);
            let d = [w[0] - f64::from(n.x), w[1] - f64::from(n.y), w[2] - f64::from(n.z)];
            assert!(d.iter().all(|d| d.abs() < 1e-3), "{t:?}: {n} became {f}");
        }
    }
    ed.plan_origin = SceneOrigin::default();
}

#[test]
fn columns_beams_and_roofs_follow_the_scene_origin() {
    let mut ed = Editor::new_in_memory().unwrap();
    let lv = ed.level;
    let mt = match ed.model.member_types().unwrap().first() {
        Some(t) => t.0,
        None => ed.model.add_catalog_member_type("R 400x400").unwrap(),
    };
    let column = ed
        .model
        .add_column(&ddc_model::ColumnSpec {
            level: lv,
            top_level: None,
            member_type: mt,
            structural: true,
            at: (2.0, 3.0),
            base_offset: 0.0,
            top_offset: 3.0,
            rotation: 0.3,
            top_at: None,
        })
        .unwrap();
    let beam = ed
        .model
        .add_beam(&ddc_model::BeamSpec {
            top_level: None,
            level: lv,
            member_type: mt,
            a: (0.0, 1.0, 3.0),
            b: (4.0, 2.0, 3.0),
            bulge: 0.0,
            yjust: ddc_model::Just::Center,
            zjust: ddc_model::Just::Center,
            rotation: 0.0,
            start_ext: 0.0,
            end_ext: 0.0,
            join_start: ddc_model::BeamJoin::default(),
            join_end: ddc_model::BeamJoin::default(),
        })
        .unwrap();
    let layer = [ddc_model::LayerSpec { material: "c".into(), thickness: 0.2 }];
    let st = ed.model.add_slab_type("S origin", &layer).unwrap();
    let roof = ed
        .model
        .add_roof(&ddc_model::RoofSpec {
            level: lv,
            slab_type: st,
            offset: 3.0,
            overhang: 0.0,
            fascia: 0.2,
            kind: ddc_model::RoofKind::Footprint {
                ring: vec![(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)],
                slopes: vec![Some(30.0); 4],
                mansard: None,
            },
        })
        .unwrap();
    ed.reload().unwrap();
    let targets = [Target::new(Cat::Column, column), Target::new(Cat::Beam, beam), Target::new(Cat::Roof, roof)];
    assert_follows(&mut ed, &targets);
}

/// Every mesh of the active level's bodies (walls, openings, curtain walls, slabs).
fn walls_follow(ed: &mut Editor) {
    let flat = |ed: &Editor| -> Vec<Vec3> {
        ed.scene().meshes.iter().flat_map(|m| m.positions.iter().map(|p| Vec3::from_array(*p))).collect()
    };
    ed.plan_origin = SceneOrigin::default();
    let near = flat(ed);
    ed.plan_origin = FORCED;
    let far = flat(ed);
    ed.plan_origin = SceneOrigin::default();
    assert!(!near.is_empty());
    assert_eq!(near.len(), far.len());
    for (n, f) in near.iter().zip(&far) {
        let w = FORCED.to_world(*f);
        let d = [w[0] - f64::from(n.x), w[1] - f64::from(n.y), w[2] - f64::from(n.z)];
        assert!(d.iter().all(|d| d.abs() < 1e-3), "{n} became {f}");
    }
}

#[test]
fn walls_openings_and_slabs_follow_the_scene_origin() {
    let mut ed = Editor::new_in_memory().unwrap();
    let lv = ed.level;
    let wt = ed.types[0].id;
    let wall = ed
        .model
        .add_wall(&ddc_model::WallSpec {
            a: (0.0, 0.0),
            b: (8.0, 1.0),
            level: lv,
            base_offset: 0.0,
            height: 3.0,
            wall_type: wt,
            offset0: None,
        })
        .unwrap();
    ed.model
        .add_opening(wall, &ddc_model::OpeningSpec {
            along: 2.0,
            width: 1.2,
            sill: 0.9,
            height: 1.4,
            kind: "window".into(),
        })
        .unwrap();
    ed.reload().unwrap();
    walls_follow(&mut ed);
}

#[test]
fn pipe_and_duct_bodies_follow_the_scene_origin() {
    use ddc_geom::mep::{Domain, Section, Shape, SystemKind};
    let mut ed = Editor::new_in_memory().unwrap();
    let lv = ed.level;
    let air = ed.model.add_mep_system("Supply", SystemKind::SupplyAir).unwrap();
    let water = ed.model.add_mep_system("Cold", SystemKind::ColdWater).unwrap();
    for (d, sys, y) in [(Domain::Duct, air, 1.0), (Domain::Pipe, water, 2.0)] {
        let sec = Section::new(d, Shape::Round { d: 0.1 });
        let run = ddc_model::RunSpec::new(sys, lv, sec, vec![(0.0, y, 2.5), (4.0, y, 2.5), (4.0, y + 3.0, 2.5)]);
        ed.model.add_mep_run(&run).unwrap();
    }
    ed.reload().unwrap();
    let mut flat = |o: SceneOrigin| -> Vec<Vec3> {
        ed.plan_origin = o;
        let sc = crate::mep3d::scene(&mut ed);
        sc.meshes.iter().flat_map(|m| m.positions.iter().map(|p| Vec3::from_array(*p))).collect()
    };
    let (near, far) = (flat(SceneOrigin::default()), flat(FORCED));
    assert!(!near.is_empty());
    assert_eq!(near.len(), far.len());
    for (n, f) in near.iter().zip(&far) {
        let w = FORCED.to_world(*f);
        let d = [w[0] - f64::from(n.x), w[1] - f64::from(n.y), w[2] - f64::from(n.z)];
        assert!(d.iter().all(|d| d.abs() < 1e-3), "{n} became {f}");
    }
}

/// Grips stand where the body stands, and a plan drag of an end writes the same model.
#[test]
fn grips_and_their_drags_follow_the_scene_origin() {
    use crate::edit3d::grips::{self, Role3};
    let mut ed = Editor::new_in_memory().unwrap();
    let lv = ed.level;
    let wt = ed.types[0].id;
    let wall = ed
        .model
        .add_wall(&ddc_model::WallSpec {
            a: (0.0, 0.0),
            b: (8.0, 1.0),
            level: lv,
            base_offset: 0.0,
            height: 3.0,
            wall_type: wt,
            offset0: None,
        })
        .unwrap();
    let window = ed
        .model
        .add_opening(wall, &ddc_model::OpeningSpec { along: 2.0, width: 1.2, sill: 0.9, height: 1.4, kind: "window".into() })
        .unwrap();
    let shift = |f: Vec3, n: Vec3| {
        let w = FORCED.to_world(f);
        let d = [w[0] - f64::from(n.x), w[1] - f64::from(n.y), w[2] - f64::from(n.z)];
        assert!(d.iter().all(|d| d.abs() < 1e-3), "{n} became {f}");
    };
    for t in [Target::new(Cat::Wall, wall), Target::new(Cat::Opening, window)] {
        let near = grips::grips_of(&ed.model, SceneOrigin::default(), t);
        let far = grips::grips_of(&ed.model, FORCED, t);
        assert!(!near.is_empty());
        assert_eq!(near.len(), far.len());
        for (n, f) in near.iter().zip(&far) {
            shift(f.pos, n.pos);
            shift(f.anchor, n.anchor);
            let to = Vec3::new(0.5, 0.25, 0.0);
            let a = grips::preview(&ed.model, SceneOrigin::default(), n, n.pos + to).unwrap();
            let b = grips::preview(&ed.model, FORCED, f, f.pos + to).unwrap();
            for (n, f) in a.iter().flatten().zip(b.iter().flatten()) {
                shift(*f, *n);
            }
        }
    }
    let end = grips::grips_of(&ed.model, FORCED, Target::new(Cat::Wall, wall))
        .into_iter()
        .find(|g| matches!(&g.role, Role3::Plan(p) if p.role == crate::grips::Role::End(1)))
        .unwrap();
    grips::apply(&mut ed.model, FORCED, &end, end.pos + Vec3::new(1.0, 0.0, 0.0)).unwrap();
    let b: (f64, f64) = ed.model.sql().query_row("SELECT bx, by FROM wall WHERE id=?1", [wall], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert!((b.0 - 9.0).abs() < 1e-3 && (b.1 - 1.0).abs() < 1e-3, "{b:?}");
}

#[test]
fn a_linked_model_is_placed_relative_to_the_scene_origin() {
    let xf = ddc_model::links::Transform::default();
    let a = [12.0, -7.0, 4.0];
    let at = |o: SceneOrigin| crate::links_ui::source::matrix(&xf, o, a).w_axis.truncate();
    let w = FORCED.to_world(at(FORCED));
    let n = at(SceneOrigin::default());
    assert!((w[0] - f64::from(n.x)).abs() < 1e-3 && (w[1] - f64::from(n.y)).abs() < 1e-3 && (w[2] - f64::from(n.z)).abs() < 1e-3);
}

/// A wall `far` metres from zero in plan, read with the scene zero at `zero`; each number is the
/// distance in mm from the same wall built beside zero: corners and edges (also what snaps and
/// casts shadows), picked face, label anchor, section cut.
fn errors_mm(far: f64, connected: bool) -> [f64; 4] {
    use crate::editor::Sel;
    use ddc_geom::v2;
    let read = |far: f64, zero: SceneOrigin| -> [Vec<[f64; 3]>; 3] {
        let mut ed = Editor::new_in_memory().unwrap();
        ed.commit_walls(vec![(v2(far + 0.123, far + 0.456), v2(far + 6.137, far + 0.456))]);
        ed.reload().unwrap();
        ed.plan_origin = zero;
        let wall = Sel::Wall(ed.walls[0].id);
        ed.selection = vec![wall];
        let scene = ed.scene();
        let body = scene.bounds_of(ed.element_range(wall).unwrap()).unwrap();
        let o = ed.scene_origin();
        let back = |p: [f64; 3]| [p[0] - far, p[1] - far, p[2]];
        let ray = ddc_render::Ray { origin: o.to_scene([far + 3.0, far - 5.0, 1.5]), dir: Vec3::Y };
        let bodies = crate::edit3d::pick::Bodies::build(&ed, &scene);
        let hit = bodies.hits(&scene, &ray).first().unwrap().point;
        let mut app = crate::shell::EditorApp::new(ed, None, "test".into());
        app.scene = app.ed.scene();
        let label = crate::ai::ui::connect::point_input(&app).hits[0].1;
        [
            vec![back(o.to_world(body.min)), back(o.to_world(body.max))],
            vec![back(o.to_world(hit))],
            vec![back(label)],
        ]
    };
    let zero = if connected { SceneOrigin { x: far, y: far, z: 0.0 } } else { SceneOrigin::default() };
    let gap = |a: &[[f64; 3]], b: &[[f64; 3]]| {
        let d = |(a, b): (&[f64; 3], &[f64; 3])| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt();
        a.iter().zip(b).map(d).fold(0.0, f64::max) * 1000.0
    };
    let (near, there) = (read(0.0, SceneOrigin::default()), read(far, zero));
    // a section box face is given in model metres and cast once into the scene
    let face = [far + 3.0123, far + 0.4567, 1.5];
    let cut = gap(&[zero.to_world(zero.to_scene(face))], &[face]);
    [gap(&near[0], &there[0]), gap(&near[1], &there[1]), gap(&near[2], &there[2]), cut]
}

#[test]
fn what_is_left_far_from_zero_in_millimetres() {
    for far in [500_000.0, 5_000_000.0] {
        let (unconnected, connected) = (errors_mm(far, false), errors_mm(far, true));
        println!("{} km [corner, pick, label, cut] mm: no origin {unconnected:.3?}, origin {connected:.3?}", far / 1000.0);
        assert!(connected.iter().all(|e| *e < 1.0), "{far}: {connected:?}");
        assert!(unconnected[0] > 1.0, "{far}: the measure sees no rounding: {unconnected:?}");
    }
}
