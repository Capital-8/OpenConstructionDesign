// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The gate of the edge lines on a software adapter. `fs_line` writes its depth, so no line is
//! rejected before its shader runs; there a hidden line costs as much as a shown one. This pass
//! stores how far back a line can still show, and a hidden line leaves after one read.

use super::{build_pipeline, scoped, Feat, P, DEPTH};

#[cfg(test)]
thread_local! {
    /// Every line is drawn in full, to compare pictures.
    pub(crate) static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn is_off() -> bool {
    #[cfg(test)]
    return OFF.get();
    #[cfg(not(test))]
    false
}

#[derive(Default)]
pub(super) struct LineGate {
    layout: Option<wgpu::BindGroupLayout>,
    /// Built for the first frame that draws edges: the first frames of a big model have none.
    pipeline: Option<wgpu::RenderPipeline>,
    failed: bool,
}

impl LineGate {
    /// The sources of the pass; `None` where the device refuses it: every line is drawn in full.
    pub(super) fn bind(&mut self, device: &wgpu::Device, depth: &wgpu::TextureView, seen: &wgpu::TextureView) -> Option<wgpu::BindGroup> {
        if self.failed {
            return None;
        }
        let layout = &*self.layout.get_or_insert_with(|| sources_layout(device));
        let view = |binding, v| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) };
        Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ddc-line-gate"),
            layout,
            entries: &[view(0, depth), view(1, seen)],
        }))
    }

    /// The program is there; a device that refuses it leaves the gate cleared, open to every line.
    pub(super) fn ready(&mut self, device: &wgpu::Device) -> bool {
        if let (None, false, Some(layout)) = (&self.pipeline, self.failed, &self.layout) {
            let (p, ok) = scoped(device, wgpu::ErrorFilter::Validation, || build(device, layout));
            self.failed = !ok;
            self.pipeline = ok.then_some(p);
        }
        self.pipeline.is_some()
    }

    /// Returns the draw calls recorded.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, sources: &wgpu::BindGroup) -> u32 {
        let Some(pipeline) = &self.pipeline else {
            return 0;
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, sources, &[]);
        pass.draw(0..3, 0..1);
        1
    }
}

fn sources_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let tex = |binding, sample_type| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("ddc-line-gate"),
        entries: &[tex(0, wgpu::TextureSampleType::Float { filterable: false }), tex(1, wgpu::TextureSampleType::Uint)],
    })
}

fn build(device: &wgpu::Device, sources: &wgpu::BindGroupLayout) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ddc-line-gate"),
        source: wgpu::ShaderSource::Wgsl(include_str!("line_gate.wgsl").into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[sources],
        push_constant_ranges: &[],
    });
    build_pipeline(device, P {
        feat: Feat::FULL,
        layout: &layout,
        module: &module,
        entry: ("vs_gate", Some("fs_gate")),
        mesh: false,
        topology: wgpu::PrimitiveTopology::TriangleList,
        color: None,
        depth: Some((DEPTH, true, wgpu::CompareFunction::Always)),
        bias: Default::default(),
        samples: 1,
    })
}
