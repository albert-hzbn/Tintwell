//! Drawing into memory, and reading what was drawn.

use std::sync::mpsc;

use egui::{ClippedPrimitive, TexturesDelta};
use egui_wgpu::{RenderState, ScreenDescriptor, wgpu};

/// A picture of the size that was asked for, and memory to read it from.
pub struct Canvas {
    texture: wgpu::Texture,
    buffer: wgpu::Buffer,
    /// How many bytes a row has in the buffer, which is more than its pixels need.
    row: u32,
}

impl Canvas {
    pub fn new(state: &RenderState, [width, height]: [u32; 2]) -> Canvas {
        let texture = state.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("stage"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: state.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = state.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stage"),
            size: row as u64 * height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Canvas { texture, buffer, row }
    }

    /// Draws a frame, and gives its pixels as red, green, blue and opacity from the top left.
    pub fn draw(
        &self,
        state: &RenderState,
        shapes: &[ClippedPrimitive],
        pixels_per_point: f32,
    ) -> Option<Vec<u8>> {
        let size = self.texture.size();
        let screen = ScreenDescriptor { size_in_pixels: [size.width, size.height], pixels_per_point };
        let mut encoder = state.device.create_command_encoder(&Default::default());
        let mut commands =
            state.renderer.write().update_buffers(&state.device, &state.queue, &mut encoder, shapes, &screen);
        let view = self.texture.create_view(&Default::default());
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stage"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            })
            .forget_lifetime();
        state.renderer.read().render(&mut pass, shapes, &screen);
        drop(pass);
        let layout =
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.row), rows_per_image: None };
        let to = wgpu::TexelCopyBufferInfo { buffer: &self.buffer, layout };
        encoder.copy_texture_to_buffer(self.texture.as_image_copy(), to, size);
        commands.push(encoder.finish());
        state.queue.submit(commands);
        self.read(state)
    }

    fn read(&self, state: &RenderState) -> Option<Vec<u8>> {
        let (sender, mapped) = mpsc::channel();
        let all = self.buffer.slice(..);
        all.map_async(wgpu::MapMode::Read, move |result| drop(sender.send(result)));
        state.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        mapped.recv().ok()?.ok()?;
        let width = self.texture.width() as usize * 4;
        let mut pixels = Vec::with_capacity(width * self.texture.height() as usize);
        let bytes = all.get_mapped_range().ok()?;
        bytes.chunks_exact(self.row as usize).for_each(|row| pixels.extend_from_slice(&row[..width]));
        drop(bytes);
        self.buffer.unmap();
        Some(pixels)
    }
}

/// Takes over new pictures and letters. This is needed for frames that nobody sees too.
pub fn load(state: &RenderState, textures: &TexturesDelta) {
    let mut renderer = state.renderer.write();
    for (id, deltas) in &textures.set {
        deltas.iter().for_each(|delta| renderer.update_texture(&state.device, &state.queue, *id, delta));
    }
}

/// Lets go of those that are not needed after a frame.
pub fn free(state: &RenderState, textures: &TexturesDelta) {
    let mut renderer = state.renderer.write();
    textures.free.iter().for_each(|id| renderer.free_texture(id));
}
