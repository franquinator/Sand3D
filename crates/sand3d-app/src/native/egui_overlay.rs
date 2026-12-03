use egui_wgpu::{Renderer as EguiRenderer, ScreenDescriptor};

/// Everything egui needs to paint one frame.
pub(super) struct EguiPaintFrame<'a> {
    pub(super) paint_jobs: &'a [egui::ClippedPrimitive],
    pub(super) textures_delta: &'a egui::TexturesDelta,
    pub(super) screen: &'a ScreenDescriptor,
}

pub(super) fn paint_egui(
    egui_renderer: &mut EguiRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    frame: EguiPaintFrame<'_>,
) {
    let EguiPaintFrame {
        paint_jobs,
        textures_delta,
        screen,
    } = frame;

    for (id, image_deltas) in &textures_delta.set {
        for image_delta in image_deltas {
            egui_renderer.update_texture(device, queue, *id, image_delta);
        }
    }
    for id in &textures_delta.free {
        egui_renderer.free_texture(id);
    }

    let command_buffers = egui_renderer.update_buffers(device, queue, encoder, paint_jobs, screen);
    if !command_buffers.is_empty() {
        queue.submit(command_buffers);
    }

    {
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sand3d-egui-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            })
            .forget_lifetime();
        egui_renderer.render(&mut pass, paint_jobs, screen);
    }
}
