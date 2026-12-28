// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Which selected bodies need a drawn outline. The renderer already fills and edges the selected
//! elements, so a selection with very many edges is left to it: its lines cost the whole frame.

use ddc_render::{Scene, VisualStyle};

use super::pick::{Bodies, Src};

/// Outline segments of a selection above which the renderer's highlight stands for them.
pub const OUTLINE_SEGMENTS: usize = 20_000;

/// The bodies of `sel` to outline. All of them within `budget` segments, and in the styles that
/// draw no opaque faces; above it the `active` one and those the renderer does not light.
pub fn outlined(
    bodies: &mut Bodies,
    scene: &Scene,
    sel: &[usize],
    active: Option<usize>,
    lit: &[(u32, u32)],
    style: VisualStyle,
    budget: usize,
) -> Vec<usize> {
    if matches!(style, VisualStyle::Wireframe | VisualStyle::XRay) {
        return sel.to_vec();
    }
    let mut segments = 0;
    let over = sel.iter().any(|&i| {
        segments += bodies.feature(i, scene).edges.len();
        segments > budget
    });
    if !over {
        return sel.to_vec();
    }
    let has = |e: u32| ddc_render::selset::contains(lit, e);
    sel.iter()
        .copied()
        .filter(|&i| {
            Some(i) == active
                || !match &bodies.list[i].src {
                    Src::Scene(ms) => {
                        !ms.is_empty() && ms.iter().all(|&m| has(scene.meshes[m].element))
                    }
                    Src::Inst { g, k } => scene
                        .instanced
                        .get(*g)
                        .and_then(|g| g.inst.get(*k))
                        .is_some_and(|i| has(i.element)),
                    Src::Own { .. } => false,
                }
        })
        .collect()
}
