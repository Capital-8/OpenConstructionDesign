// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A software rasteriser starts without the x-ray programs; the first x-ray frame is whole all the same.
use super::*;
use crate::style::VisualStyle;

fn scene() -> Scene {
    Scene::new(vec![
        block(1, [170, 170, 168], [0., 0., 0.], [6., 3., 0.5]),
        block(2, [60, 90, 170], [1., 1., 0.1], [5., 2., 0.4]),
    ])
}

/// A view of `scene` on a software rasteriser; `all`: with every program built at the start.
fn view(all: bool) -> Result<Views, String> {
    let mut v = Views::new(&scene(), 1, (192, 128))?;
    let color = wgpu::TextureFormat::Rgba8UnormSrgb;
    let targets = Targets { color, depth: Some(wgpu::TextureFormat::Depth32Float), samples: 1 };
    let info = wgpu::AdapterInfo {
        name: "test".into(),
        vendor: 0,
        device: 0,
        device_type: wgpu::DeviceType::Cpu,
        driver: String::new(),
        driver_info: String::new(),
        backend: wgpu::Backend::Dx12,
    };
    v.r = if all { Renderer::new(&v.device, targets, &scene()) } else { Renderer::new_on(&v.device, targets, &scene(), &info) };
    v.r.set_adapter(&info);
    v.r.chunks.build_all(&v.device);
    Ok(v)
}

#[test]
fn a_software_start_leaves_xray_out_and_its_first_frame_is_whole() {
    let (mut lean, mut full) = match (view(false), view(true)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return gpu_skipped(&e),
    };
    // one set of four programs against two of six
    let (all, some) = (full.r.main_pipelines(), lean.r.main_pipelines());
    assert!(all == 12 && some == 4, "a 4-sample set was built at the start: {some} of {all}");
    let box_cut = Some(Aabb { min: Vec3::new(-1.0, -1.0, -1.0), max: Vec3::new(3.0, 4.0, 1.0) });
    let steps: [(&str, fn(FrameUniforms) -> FrameUniforms, Option<Aabb>); 5] = [
        ("shaded", |u| u.with_style(VisualStyle::Shaded), None),
        ("x-ray", |u| u.with_style(VisualStyle::XRay), None),
        ("x-ray cut by a box", |u| u.with_style(VisualStyle::XRay), box_cut),
        ("shaded again", |u| u.with_style(VisualStyle::Shaded), None),
        ("x-ray again", |u| u.with_style(VisualStyle::XRay), None),
    ];
    let mut shown: Vec<Vec<u8>> = vec![];
    for (k, (name, tweak, cut)) in steps.into_iter().enumerate() {
        let cam = eye_at(-1.1 + k as f32 * 0.1, 0.5, 12.0);
        let shot = |v: &mut Views| {
            (v.tweak, v.cut.0) = (tweak, cut);
            // the first frame of the step, and the view at rest
            let t = std::time::Instant::now();
            let first = v.frame(&[cam.clone()]).remove(0);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            (ms, [first, v.frame(&[cam.clone()]).remove(0)])
        };
        let ((ms, a), (ms_full, b)) = (shot(&mut lean), shot(&mut full));
        println!("XRAY-FIRST {name}: {ms:.0} ms, with every program ready {ms_full:.0} ms");
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(shadow_tests::pixels_off(a, b), 0, "{name}: another picture");
        }
        assert!(lean.r.health().usable);
        shown.push(a[0].clone());
        if k == 0 {
            // two of the six programs of every set
            let (all, some) = (full.r.main_pipelines(), lean.r.main_pipelines());
            assert!(all > 0 && some * 6 == all * 4, "x-ray was built for a shaded view: {some} of {all}");
        }
    }
    assert!(shadow_tests::pixels_off(&shown[0], &shown[1]) > 500, "x-ray looks like shaded");
}
