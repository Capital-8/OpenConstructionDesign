// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Which selected bodies need a drawn outline. The renderer already fills and edges the selected
//! elements, so a selection with very many edges is left to it: its lines cost the whole frame.

use ddc_render::{Aabb, Scene, VisualStyle};

use super::pick::{Bodies, Src};

/// Outline segments of a selection above which the renderer's highlight stands for them.
pub const OUTLINE_SEGMENTS: usize = 20_000;

/// The renderer marks this body: its elements are in the highlighted set and their geometry is
/// drawn (`unlit`: what it still waits for or could not fit).
pub fn is_lit(src: &Src, scene: &Scene, lit: &[(u32, u32)], unlit: &[(u32, u32)]) -> bool {
    use ddc_render::selset::contains;
    let has = |e: u32| contains(lit, e) && !contains(unlit, e);
    match src {
        Src::Scene(ms) => !ms.is_empty() && ms.iter().all(|&m| has(scene.meshes[m].element)),
        Src::Inst { g, k } => scene
            .instanced
            .get(*g)
            .and_then(|g| g.inst.get(*k))
            .is_some_and(|i| has(i.element)),
        Src::Own { .. } => false,
    }
}

/// The bodies of `sel` to outline, and one box around those left with no mark at all. Within
/// `budget` segments, and in the styles that draw no opaque faces, every body is outlined; above
/// it the `active` one and then, up to the budget, those the renderer does not light.
#[allow(clippy::too_many_arguments)]
pub fn outlined(
    bodies: &mut Bodies,
    scene: &Scene,
    sel: &[usize],
    active: Option<usize>,
    lit: &[(u32, u32)],
    unlit: &[(u32, u32)],
    style: VisualStyle,
    budget: usize,
) -> (Vec<usize>, Option<Aabb>) {
    if matches!(style, VisualStyle::Wireframe | VisualStyle::XRay) {
        return (sel.to_vec(), None);
    }
    let mut segments = 0;
    let over = sel.iter().any(|&i| {
        segments += bodies.feature(i, scene).edges.len();
        segments > budget
    });
    if !over {
        return (sel.to_vec(), None);
    }
    let mut out: Vec<usize> = active.into_iter().collect();
    let (mut spent, mut rest) = (0, Aabb::EMPTY);
    for &i in sel {
        if Some(i) == active || is_lit(&bodies.list[i].src, scene, lit, unlit) {
            continue;
        }
        let n = bodies.feature(i, scene).edges.len();
        if spent + n <= budget {
            spent += n;
            out.push(i);
        } else {
            rest.union(&bodies.list[i].aabb);
        }
    }
    (out, (!rest.is_empty()).then_some(rest))
}

/// The twelve edges of a box.
pub fn box_edges(b: &Aabb) -> [[ddc_render::glam::Vec3; 2]; 12] {
    let c = |k: usize| {
        ddc_render::glam::Vec3::new(
            if k & 1 == 0 { b.min.x } else { b.max.x },
            if k & 2 == 0 { b.min.y } else { b.max.y },
            if k & 4 == 0 { b.min.z } else { b.max.z },
        )
    };
    [
        (0, 1),
        (2, 3),
        (4, 5),
        (6, 7),
        (0, 2),
        (1, 3),
        (4, 6),
        (5, 7),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ]
    .map(|(a, z)| [c(a), c(z)])
}
