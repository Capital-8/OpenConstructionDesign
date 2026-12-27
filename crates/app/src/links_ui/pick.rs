// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Read-only pick of one element of a linked model in 3D. It is kept beside the selection
//! (`Editor::link_pick`): no edit command reaches it, only hide and isolate do.

use ddc_geom::math::v3;
use ddc_geom::mesh_dist::closest_on_triangle;
use ddc_render::glam::Vec3;

use super::State;
use crate::editor::Editor;
use crate::isolate::{LinkEl, Vis};
use crate::shell::EditorApp;

/// Colour of the picked element (0xRRGGBB).
pub const COLOR: u32 = 0x2F_80_ED;
/// How far the clicked point may be from the body it was seen on, m (a scene is f32).
const NEAR: f64 = 0.02;

/// The shown link element whose body holds the scene point `p`.
pub fn at(st: &State, ed: &Editor, vis: &Vis, p: Vec3) -> Option<LinkEl> {
    let world = ed.scene_origin().to_world(p);
    let mut best: Option<(f64, LinkEl)> = None;
    for l in st.list.iter().filter(|l| l.visible) {
        let Some(ld) = st.loaded.get(&l.id) else { continue };
        let q = l.xf.inverse(world);
        for (i, e) in ld.data.elems.iter().enumerate() {
            let el = (ld.data.source.serial, i as u32);
            let near = (0..3).all(|k| {
                let (lo, hi) = e.body.pos.iter().fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v[k]), b.max(v[k])));
                lo - NEAR <= q[k] && q[k] <= hi + NEAR
            });
            if !near || !vis.link_visible(el) {
                continue;
            }
            let at = v3(q[0], q[1], q[2]);
            let c = |i: u32| {
                let v = e.body.pos[i as usize];
                v3(v[0], v[1], v[2])
            };
            for t in &e.body.tri {
                let d = (closest_on_triangle(at, c(t[0]), c(t[1]), c(t[2])) - at).len();
                if d <= NEAR && best.is_none_or(|b| d < b.0) {
                    best = Some((d, el));
                }
            }
        }
    }
    best.filter(|b| b.0 < 0.0).map(|b| b.1)
}

/// The link's name and the element's name, for the status line.
pub fn name(st: &State, el: LinkEl) -> Option<(String, String)> {
    let (id, ld) = st.loaded.iter().find(|(_, d)| d.data.source.serial == el.0)?;
    let link = st.list.iter().find(|l| l.id == *id)?;
    Some((link.name.clone(), ld.data.elems.get(el.1 as usize)?.name.clone()))
}

/// Takes the last click of the 3D view; a selection in this model or an unloaded link ends the pick.
pub fn frame(a: &mut EditorApp) {
    if let Some(click) = a.view.e3.link_click.take() {
        a.ed.link_pick = click.and_then(|p| at(&a.links, &a.ed, &a.plan.b.vis, p));
        if let Some((link, elem)) = a.ed.link_pick.and_then(|e| name(&a.links, e)) {
            let tag = a.sh.cat.t("project.read_only_tag");
            a.ed.say(crate::status::Severity::Info, format!("{link}: {elem} ({tag})"));
        }
    }
    if let Some(e) = a.ed.link_pick {
        if !a.ed.selection.is_empty() || name(&a.links, e).is_none() {
            a.ed.link_pick = None;
        }
    }
}
