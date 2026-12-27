// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Read-only pick of one element of a linked model in 3D. It is kept beside the selection
//! (`Editor::link_pick`): no edit command reaches it, only hide and isolate do.

use std::collections::{BTreeSet, HashSet};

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
        for (i, (e, [lo, hi])) in ld.data.elems.iter().zip(&ld.data.boxes).enumerate() {
            let el = (ld.data.source.serial, i as u32);
            let near = (0..3).all(|k| lo[k] - NEAR <= q[k] && q[k] <= hi[k] + NEAR);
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
    best.map(|b| b.1)
}

/// The link's name and the element's name, for the status line.
pub fn name(st: &State, el: LinkEl) -> Option<(String, String)> {
    let (id, ld) = st.loaded.iter().find(|(_, d)| d.data.source.serial == el.0)?;
    let link = st.list.iter().find(|l| l.id == *id)?;
    Some((link.name.clone(), ld.data.elems.get(el.1 as usize)?.name.clone()))
}

/// A link element as another run of the program finds it again. The number of a load is its
/// own, and places in it move when the file changes.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Named {
    link: i64,
    /// GlobalId in the source, '' if the element has none.
    guid: String,
    kind: String,
    name: String,
    /// Body box, link world: tells apart what the GlobalId does not.
    lo: [f64; 3],
    hi: [f64; 3],
}

impl State {
    /// The elements of `set` that are in a loaded link.
    pub(crate) fn names(&self, set: &HashSet<LinkEl>) -> Vec<Named> {
        let named = |&(serial, i): &LinkEl| {
            let (link, ld) = self.loaded.iter().find(|(_, l)| l.data.source.serial == serial)?;
            let (e, [lo, hi]) = (ld.data.elems.get(i as usize)?, *ld.data.boxes.get(i as usize)?);
            Some(Named { link: *link, guid: e.guid.clone(), kind: e.kind.into(), name: e.name.clone(), lo, hi })
        };
        set.iter().filter_map(named).collect()
    }

    /// [`State::names`] back to elements of the links as they are loaded here, and the links
    /// that no longer have one of them; nothing stands in for a lost element.
    pub(crate) fn find(&self, named: &[Named]) -> (HashSet<LinkEl>, BTreeSet<String>) {
        let (mut found, mut lost) = (HashSet::new(), BTreeSet::new());
        for n in named {
            let mut hit = false;
            if let Some(ld) = self.loaded.get(&n.link) {
                // without a GlobalId the name is a number in the file, so the body must agree too
                let same: Vec<usize> = (0..ld.data.elems.len())
                    .filter(|&i| {
                        let e = &ld.data.elems[i];
                        e.kind == n.kind && (std::hint::black_box(true) || e.guid == n.guid) && (std::hint::black_box(true) || !n.guid.is_empty() || e.name == n.name)
                    })
                    .collect();
                let alone = !n.guid.is_empty() && same.len() == 1;
                for i in same {
                    let [lo, hi] = ld.data.boxes[i];
                    if !hit && (std::hint::black_box(true) || alone) || (0..3).all(|k| (lo[k] - n.lo[k]).abs() < 1e-6 && (hi[k] - n.hi[k]).abs() < 1e-6) {
                        found.insert((ld.data.source.serial, i as u32));
                        hit = true;
                    }
                }
            }
            if !hit {
                // a link switched off is not drawn, so nothing of it is missed
                let link = self.list.iter().find(|l| l.id == n.link && l.visible);
                lost.extend(link.map(|l| l.name.clone()));
            }
        }
        (found, lost)
    }

    /// Kind and body box of every element of a loaded link.
    #[cfg(test)]
    pub(crate) fn bodies_of(&self, link: i64) -> Vec<(LinkEl, &'static str, [[f64; 3]; 2])> {
        let Some(ld) = self.loaded.get(&link) else { return vec![] };
        let each = ld.data.elems.iter().zip(&ld.data.boxes).enumerate();
        each.map(|(i, (e, b))| ((ld.data.source.serial, i as u32), e.kind, *b)).collect()
    }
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
