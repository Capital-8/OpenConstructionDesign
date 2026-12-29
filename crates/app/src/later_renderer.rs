// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! In the browser the programs of the 3D renderer link while the page goes on: the plan shows at
//! once and the renderer comes a few frames later (`ddc_render::prelink`).

use ddc_render::{Renderer, Scene};
use egui_wgpu::RenderState;

/// The scene of the renderer still to come.
struct Held(Scene);

/// Starts the links; [`poll`] puts the renderer in once they are done.
pub(crate) fn hold(rs: &RenderState, scene: &Scene) {
    keep(rs, scene);
    poll(rs);
}

fn keep(rs: &RenderState, scene: &Scene) {
    let res = &mut rs.renderer.write().callback_resources;
    res.remove::<Renderer>();
    res.insert(Held(scene.clone()));
}

/// Each frame until the renderer is in.
pub(crate) fn poll(rs: &RenderState) {
    if rs.renderer.read().callback_resources.get::<Held>().is_none() {
        return;
    }
    // no lock is held here: the build reads the pass's sample count from `rs`
    let empty = Scene::default();
    let Some(mut r) = ddc_render::prelink::staged("start", || crate::shell::build_renderer(rs, &empty)) else {
        return;
    };
    let res = &mut rs.renderer.write().callback_resources;
    if let Some(Held(scene)) = res.remove::<Held>() {
        r.set_scene(&rs.device, &scene);
        res.insert(r);
    }
}

/// The model's new scene, for the renderer or the one to come.
pub(crate) fn set_scene(rs: &RenderState, scene: &Scene) {
    let res = &mut rs.renderer.write().callback_resources;
    if let Some(r) = res.get_mut::<Renderer>() {
        r.set_scene(&rs.device, scene);
    } else if let Some(h) = res.get_mut::<Held>() {
        h.0 = scene.clone();
    }
}

/// The model is gone: its geometry leaves the renderer, or the scene kept for it.
pub(crate) fn release(rs: &RenderState, gone: &Scene) {
    let res = &mut rs.renderer.write().callback_resources;
    if let Some(r) = res.get_mut::<Renderer>() {
        if r.holds_model() {
            r.release_model(&rs.device);
        }
    } else if let Some(h) = res.get_mut::<Held>() {
        h.0 = gone.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renderer_still_linking_takes_the_newest_scene_and_comes_on_a_later_frame() {
        let Ok(rs) = crate::ai::render_off::gpu() else {
            assert!(std::env::var_os("DDC_REQUIRE_GPU").is_none(), "no adapter");
            return eprintln!("skipped: no adapter");
        };
        let _one = crate::ai::render_off::one_picture();
        keep(&rs, &Scene::new(vec![]));
        let held = || rs.renderer.read().callback_resources.get::<Held>().map(|h| h.0.meshes.len());
        assert!(rs.renderer.read().callback_resources.get::<Renderer>().is_none());
        set_scene(&rs, &Scene::new(vec![Default::default()]));
        assert_eq!(held(), Some(1));
        release(&rs, &Scene::default());
        assert_eq!(held(), Some(0));
        set_scene(&rs, &Scene::new(vec![Default::default()]));
        poll(&rs);
        assert!(held().is_none() && rs.renderer.read().callback_resources.get::<Renderer>().is_some());
    }
}
