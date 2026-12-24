//! Per-monitor state: grid layout, uniforms and bindings.

use crate::{atlas, Rasterizer, Scene};
use bytemuck::{Pod, Zeroable};
use glyphwall_core::glyphs;
use glyphwall_core::interaction::MAX_IMPULSES;
use glyphwall_core::ColorMode;

/// Everything that varies from frame to frame, in output-local pixels.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameInput {
    pub time: f32,
    pub cursor: [f32; 2],
    /// Cursor offset from the centre, -1..1 per axis.
    pub parallax: [f32; 2],
    pub glow: f32,
    /// From [`glyphwall_core::Bursts::uniform`]; zero draws the plain picture.
    pub effect: u32,
    /// `x, y, age, strength`; zero strength means unused.
    pub impulses: [[f32; 4]; MAX_IMPULSES],
    /// Which mouse effect is drawn over the scene, as [`glyphwall_core::mouse::Mouse`]; zero: none.
    pub mouse: u32,
    pub mouse_color: Option<u32>,
    pub effect_color: Option<u32>,
    /// Nothing is to break apart by itself: a scene with a round of its own stands still in it.
    pub hold: bool,
    /// Where the pointer is and was, newest first: `x, y, age, strength`.
    pub trail: [[f32; 4]; MAX_IMPULSES],
}

/// Mirrors `Globals` in `common.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Globals {
    viewport: [f32; 2],
    cell: [f32; 2],
    origin: [f32; 2],
    cursor: [f32; 2],
    parallax: [f32; 2],
    glow: f32,
    time: f32,
    grid: [u32; 2],
    atlas_cell: [u32; 2],
    atlas_cols: u32,
    mode: u32,
    letters: u32,
    effect: u32,
    tint: [f32; 4],
    background: [f32; 4],
    impulses: [[f32; 4]; MAX_IMPULSES],
    mouse_color: [f32; 4],
    effect_color: [f32; 4],
    touch: [u32; 4],
    trail: [[f32; 4]; MAX_IMPULSES],
}

/// How a scene's grid maps onto a monitor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub grid: [u32; 2],
    pub cell: [f32; 2],
    pub origin: [f32; 2],
    pub atlas_cell: (u16, u16),
}

impl Layout {
    pub fn new(scene: &Scene, width: u32, height: u32, scale: f32) -> Self {
        let (w, h) = (width as f32, height as f32);
        match scene {
            // Built-ins pick whole-pixel cells at the monitor's DPI and fill the screen.
            Scene::Builtin { cell_px, .. } => {
                let cell_h = (*cell_px as f32 * scale).round().clamp(8.0, 256.0);
                let cell_w = (cell_h / 2.0).round();
                let grid = [(w / cell_w).ceil() as u32, (h / cell_h).ceil() as u32];
                let origin = [
                    ((w - grid[0] as f32 * cell_w) / 2.0).floor(),
                    ((h - grid[1] as f32 * cell_h) / 2.0).floor(),
                ];
                let atlas_cell = (cell_w as u16, cell_h as u16);
                Self { grid, cell: [cell_w, cell_h], origin, atlas_cell }
            }
            // Baked grids are scaled to cover the monitor, keeping their aspect ratio.
            Scene::Cells { cols, rows, cell_w, cell_h, .. } => {
                let (gw, gh) =
                    (*cols as f32 * *cell_w as f32, *rows as f32 * *cell_h as f32);
                let zoom = (w / gw).max(h / gh);
                // A grid with partial edge cells would otherwise be stretched by a hair; staying at
                // a whole-number zoom keeps glyphs pixel-exact.
                let whole = zoom.round();
                let covers = whole >= 1.0 && (whole / zoom - 1.0).abs() < 0.02
                    && gw * whole >= w - 0.5 && gh * whole >= h - 0.5;
                let zoom = if covers { whole } else { zoom };
                let cell = [*cell_w as f32 * zoom, *cell_h as f32 * zoom];
                let px = |v: f32| v.round().clamp(1.0, 256.0) as u16;
                Self {
                    grid: [*cols as u32, *rows as u32],
                    cell,
                    origin: [((w - gw * zoom) / 2.0).round(), ((h - gh * zoom) / 2.0).round()],
                    atlas_cell: (px(cell[0]), px(cell[1])),
                }
            }
        }
    }
}

pub struct Target {
    pub scale: f32,
    pub uniforms: wgpu::Buffer,
    atlas: wgpu::Texture,
    layout: Layout,
    bindings: wgpu::BindGroup,
    base: Globals,
}

fn rgb(c: u32, a: f32) -> [f32; 4] {
    let channel = |shift: u32| (c >> shift & 0xff) as f32 / 255.0;
    [channel(16), channel(8), channel(0), a]
}

impl Target {
    #[allow(clippy::too_many_arguments)]
    pub fn new<'a>(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bind_layout: &wgpu::BindGroupLayout,
        cells: &wgpu::Buffer,
        scene: &Scene,
        (width, height, scale): (u32, u32, f32),
        mut existing: impl Iterator<Item = &'a Target>,
        rasterizer: &mut Rasterizer,
    ) -> Self {
        let layout = Layout::new(scene, width, height, scale);
        // Monitors with the same cell size share one atlas.
        let atlas = existing
            .find(|t| t.layout.atlas_cell == layout.atlas_cell)
            .map(|t| t.atlas.clone())
            .unwrap_or_else(|| atlas::create(device, queue, layout.atlas_cell, rasterizer));
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: bind_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: cells.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        &atlas.create_view(&Default::default()),
                    ),
                },
            ],
        });
        let letters = matches!(scene, Scene::Builtin { letters: true, .. }) as u32;
        let (mode, tint, background, spill) = match scene {
            // Built-ins bring their own colours, like cells with full colour.
            Scene::Builtin { tint, .. } => (ColorMode::Full as u32, tint.map_or([1.0, 1.0, 1.0, 0.0], |c| rgb(c, 1.0)), 0, 0.0),
            // For cells the shader applies the ink itself.
            Scene::Cells { color, tint, background, glow, .. } => {
                (*color as u32, rgb(*tint, 0.0), *background, *glow)
            }
        };
        let base = Globals {
            viewport: [width as f32, height as f32],
            cell: layout.cell,
            origin: layout.origin,
            grid: layout.grid,
            atlas_cell: [layout.atlas_cell.0 as u32, layout.atlas_cell.1 as u32],
            atlas_cols: glyphs::ATLAS_COLS as u32,
            mode,
            letters,
            tint,
            background: rgb(background, spill),
            ..Zeroable::zeroed()
        };
        Self { scale, uniforms, atlas, layout, bindings, base }
    }

    pub fn globals(&self, frame: &FrameInput) -> Globals {
        Globals {
            cursor: frame.cursor,
            parallax: frame.parallax,
            glow: frame.glow,
            time: frame.time,
            effect: frame.effect,
            impulses: frame.impulses,
            mouse_color: frame.mouse_color.map_or([0.0; 4], |c| rgb(c, 1.0)),
            effect_color: frame.effect_color.map_or([0.0; 4], |c| rgb(c, 1.0)),
            touch: [frame.mouse, frame.hold as u32, 0, 0],
            trail: frame.trail,
            ..self.base
        }
    }

    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        view: &wgpu::TextureView,
    ) {
        let [r, g, b, _] = self.base.background.map(f64::from);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.draw(0..4, 0..self.layout.grid[0] * self.layout.grid[1]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphwall_core::ColorMode;

    fn cells(cols: u16, rows: u16) -> Scene {
        Scene::Cells {
            cols,
            rows,
            cell_w: 8,
            cell_h: 16,
            color: ColorMode::Mono,
            tint: 0,
            background: 0,
            glow: 0.5,
        }
    }

    #[test]
    fn globals_match_the_shader_struct() {
        assert_eq!(size_of::<Globals>(), 416);
        assert_eq!(size_of::<Globals>() % 16, 0);
    }

    #[test]
    fn built_ins_follow_dpi_with_whole_pixel_cells() {
        let scene = Scene::Builtin { id: "rain", cell_px: 16, tint: None, letters: true };
        let hd = Layout::new(&scene, 1920, 1080, 1.0);
        assert_eq!((hd.cell, hd.grid), ([8.0, 16.0], [240, 68]));
        let uhd = Layout::new(&scene, 3840, 2160, 2.0);
        assert_eq!((uhd.cell, uhd.grid), ([16.0, 32.0], [240, 68]));
        let odd = Layout::new(&scene, 2560, 1440, 1.25);
        assert_eq!(odd.cell, [10.0, 20.0]);
    }

    #[test]
    fn native_size_grids_stay_pixel_exact() {
        // 68 rows of 16 px overhang a 1080p screen by 8 px; that must not cause rescaling.
        let l = Layout::new(&cells(240, 68), 1920, 1080, 1.0);
        assert_eq!((l.cell, l.origin), ([8.0, 16.0], [0.0, -4.0]));
        let l = Layout::new(&cells(240, 68), 3840, 2160, 1.5);
        assert_eq!(l.cell, [16.0, 32.0]);
    }

    #[test]
    fn grids_always_cover_the_monitor() {
        for (w, h) in [(1920, 1080), (2560, 1440), (3440, 1440), (1080, 1920), (1366, 768)] {
            for scene in [cells(240, 68), cells(100, 100), cells(480, 20)] {
                let l = Layout::new(&scene, w, h, 1.0);
                for (axis, size) in [w as f32, h as f32].into_iter().enumerate() {
                    let end = l.origin[axis] + l.grid[axis] as f32 * l.cell[axis];
                    assert!(l.origin[axis] <= 0.5 && end >= size - 1.0, "{w}x{h} {l:?}");
                }
            }
        }
    }
}
