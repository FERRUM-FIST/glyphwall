//! Uploads the CPU-built glyph atlas as a single `R8Unorm` texture.

use crate::Rasterizer;
use glyphwall_core::glyphs::Atlas;

pub fn create(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cell: (u16, u16),
    rasterizer: &mut Rasterizer,
) -> wgpu::Texture {
    let atlas = Atlas::build(cell.0, cell.1, |ch, px| rasterizer(ch, cell.0, cell.1, px));
    let size = wgpu::Extent3d {
        width: atlas.width(),
        height: atlas.height(),
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("atlas"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        texture.as_image_copy(),
        &atlas.pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width),
            rows_per_image: None,
        },
        size,
    );
    texture
}
