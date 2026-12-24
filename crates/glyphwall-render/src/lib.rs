//! GlyphWall's renderer: one pipeline, one instanced draw, one `R8` atlas.
//!
//! There are no vertex buffers and no intermediate render targets. The vertex shader works out glyph
//! and colour once per cell, blank cells collapse to nothing, and the fragment shader is a single
//! texel fetch. Per frame the CPU writes one small uniform block per monitor plus, for `.gwall`
//! playback, just the cells that changed, through a reusable ring of staging memory.

mod atlas;
mod target;

pub use target::FrameInput;

use glyphwall_core::format::{ColorMode, Header};
use std::num::NonZeroU64;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use target::{Globals, Target};
use wgpu::util::StagingBelt;

// `BAKED`: name, vertex and fragment bytecode of every shader, made by build.rs.
include!(concat!(env!("OUT_DIR"), "/baked.rs"));

/// Not sRGB: the shaders work directly in display space and nothing is blended.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
/// One queued frame means two swap-chain buffers, the minimum for the flip model.
const FRAME_LATENCY: u32 = 1;
const SWAP_BUFFERS: u64 = FRAME_LATENCY as u64 + 1;

/// Rasterises one text glyph into a zeroed `width x height` coverage buffer.
pub type Rasterizer = Box<dyn FnMut(char, u16, u16, &mut [u8])>;

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn context(what: &str) -> impl Fn(String) -> Error + '_ {
    move |e| Error(format!("{what}: {e}"))
}

/// What to draw.
#[derive(Clone, Debug, PartialEq)]
pub enum Scene {
    Builtin {
        id: &'static str,
        /// Cell height in pixels at 100 % scaling.
        cell_px: u16,
        tint: Option<u32>,
        /// Draw with ASCII letters instead of Braille dots and katakana.
        letters: bool,
    },
    /// Cells supplied through [`Renderer::update_cells`].
    Cells {
        cols: u16,
        rows: u16,
        cell_w: u16,
        cell_h: u16,
        color: ColorMode,
        tint: u32,
        background: u32,
        /// Light around the characters, 0..=1.
        glow: f32,
    },
}

impl Scene {
    pub fn from_header(h: &Header) -> Self {
        Scene::Cells {
            cols: h.cols,
            rows: h.rows,
            cell_w: h.cell_w,
            cell_h: h.cell_h,
            color: h.color,
            tint: h.tint,
            background: h.background,
            glow: h.glow,
        }
    }

    fn cells(&self) -> usize {
        match self {
            Scene::Builtin { .. } => 1,
            Scene::Cells { cols, rows, .. } => *cols as usize * *rows as usize,
        }
    }

    /// Name of the shader file that draws it.
    fn file(&self) -> &'static str {
        match self {
            Scene::Builtin { id, .. } => id,
            Scene::Cells { .. } => "cells",
        }
    }

    fn shader(&self) -> Result<String> {
        let body = match self {
            Scene::Cells { .. } => include_str!("shaders/cells.wgsl"),
            Scene::Builtin { id, .. } => match *id {
                "starfield" => include_str!("shaders/starfield.wgsl"),
                "rain" => include_str!("shaders/rain.wgsl"),
                "ripple" => include_str!("shaders/ripple.wgsl"),
                "synthwave" => include_str!("shaders/synthwave.wgsl"),
                "aurora" => include_str!("shaders/aurora.wgsl"),
                "sea" => include_str!("shaders/sea.wgsl"),
                "fire" => include_str!("shaders/fire.wgsl"),
                "donut" => include_str!("shaders/donut.wgsl"),
                "galaxy" => include_str!("shaders/galaxy.wgsl"),
                "city" => include_str!("shaders/city.wgsl"),
                "wormhole" => include_str!("shaders/wormhole.wgsl"),
                "planet" => include_str!("shaders/planet.wgsl"),
                "blackhole" => include_str!("shaders/blackhole.wgsl"),
                "sakura" => include_str!("shaders/sakura.wgsl"),
                "peaks" => include_str!("shaders/peaks.wgsl"),
                "raindrops" => include_str!("shaders/raindrops.wgsl"),
                "jellyfish" => include_str!("shaders/jellyfish.wgsl"),
                "storm" => include_str!("shaders/storm.wgsl"),
                other => return Err(Error(format!("unknown wallpaper {other:?}"))),
            },
        };
        Ok(format!("{}\n{body}", include_str!("shaders/common.wgsl")))
    }
}

/// Everything a preview of one size needs, kept from one capture to the next.
struct Offscreen {
    size: (u32, u32),
    target: Target,
    texture: wgpu::Texture,
    readback: wgpu::Buffer,
}

/// One scene and what it needs on the GPU. Monitors that show the same wallpaper share it.
struct Stage {
    scene: Scene,
    pipeline: wgpu::RenderPipeline,
    cells: wgpu::Buffer,
    /// Changed cells that have not reached the GPU yet.
    dirty: Range<usize>,
    belt: StagingBelt,
}

impl Stage {
    fn new(device: &wgpu::Device, scene: Scene, pipeline: wgpu::RenderPipeline) -> Self {
        let (cells, belt) = create_buffers(device, &scene);
        Self { scene, pipeline, cells, dirty: 0..0, belt }
    }
}

struct Output {
    /// Index of the scene it shows.
    stage: usize,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    target: Target,
    acquired: Option<wgpu::SurfaceTexture>,
}

/// Failure flags raised from wgpu callbacks, which may run on any thread.
#[derive(Default)]
struct Health {
    lost: AtomicBool,
    message: Mutex<Option<String>>,
}

impl Health {
    fn fail(&self, message: String) {
        self.lost.store(true, Ordering::Release);
        if let Ok(mut slot) = self.message.lock() {
            slot.get_or_insert(message);
        }
    }
}

pub struct Renderer {
    // Field order is drop order: surfaces go before the device and instance.
    outputs: Vec<Output>,
    offscreen: Option<Offscreen>,
    /// Never empty; previews use the first one.
    stages: Vec<Stage>,
    layout: wgpu::BindGroupLayout,
    rasterizer: Rasterizer,
    health: Arc<Health>,
    /// Set by tests to compile shaders here instead of using the ready-made ones.
    compile_here: bool,
    /// How many pipelines had to be compiled here.
    compiled_here: AtomicUsize,
    queue: wgpu::Queue,
    device: wgpu::Device,
    adapter: wgpu::Adapter,
    instance: wgpu::Instance,
}

impl Renderer {
    /// Opens the most power-efficient DX12 adapter and prepares `scene`.
    pub fn new(scene: Scene, rasterizer: Rasterizer) -> Result<Self> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::DX12;
        descriptor.flags = wgpu::InstanceFlags::empty();
        // FXC ships with Windows; DXC would add a 20 MB DLL for shaders this small.
        descriptor.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            ..Default::default()
        }))
        .map_err(|e| context("no DirectX 12 adapter")(e.to_string()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("glyphwall"),
            // Lets the shaders compiled at build time be used.
            required_features: adapter.features() & wgpu::Features::PASSTHROUGH_SHADERS,
            required_limits: wgpu::Limits {
                // Sizes the descriptor heap; the default million entries would hold 32 MB of VRAM.
                max_non_sampler_bindings: 4096,
                ..wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits())
            },
            // The smallest heap blocks the allocator accepts; everything we own fits in one.
            memory_hints: wgpu::MemoryHints::Manual {
                suballocated_device_memory_block_size: 4 << 20..8 << 20,
            },
            ..Default::default()
        }))
        .map_err(|e| context("could not open the GPU")(e.to_string()))?;

        let health = Arc::new(Health::default());
        let on_lost = health.clone();
        device.set_device_lost_callback(move |reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                on_lost.fail(format!("GPU device lost: {message}"));
            }
        });
        let on_error = health.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            on_error.fail(format!("GPU error: {e}"));
        }));

        let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                buffer(0, wgpu::BufferBindingType::Uniform),
                buffer(1, wgpu::BufferBindingType::Storage { read_only: true }),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let compiled_here = AtomicUsize::new(0);
        let pipeline = create_pipeline(&device, &layout, &scene, false, &compiled_here)?;
        let stages = vec![Stage::new(&device, scene, pipeline)];
        Ok(Self {
            outputs: Vec::new(),
            offscreen: None,
            stages,
            layout,
            rasterizer,
            health,
            compile_here: false,
            compiled_here,
            queue,
            device,
            adapter,
            instance,
        })
    }

    pub fn adapter_name(&self) -> String {
        self.adapter.get_info().name
    }

    /// For tests: scenes set from now on compile their shader here, as on a GPU that cannot take
    /// the ready-made one.
    pub fn compile_shaders_here(&mut self) {
        self.compile_here = true;
    }

    /// How many shaders had to be compiled here so far.
    pub fn compiled_here(&self) -> usize {
        self.compiled_here.load(Ordering::Relaxed)
    }

    pub fn scene(&self) -> &Scene {
        &self.stages[0].scene
    }

    /// Set once the GPU was reset, removed or reported an error; build a new renderer.
    pub fn failure(&self) -> Option<String> {
        if !self.health.lost.load(Ordering::Acquire) {
            return None;
        }
        let message = self.health.message.lock().ok().and_then(|m| m.clone());
        Some(message.unwrap_or_else(|| "GPU device lost".into()))
    }

    /// Shows one scene everywhere. On failure the previous ones stay active.
    pub fn set_scene(&mut self, scene: Scene) -> Result<()> {
        let everywhere = vec![0; self.outputs.len()];
        self.set_scenes(vec![scene], &everywhere)
    }

    /// Switches wallpapers: output `i` shows `scenes[shown[i]]`. Scenes that stay keep their cells.
    /// On failure the previous scenes stay active.
    pub fn set_scenes(&mut self, scenes: Vec<Scene>, shown: &[usize]) -> Result<()> {
        if scenes.is_empty() || shown.len() != self.outputs.len() || shown.iter().any(|s| *s >= scenes.len()) {
            return Err(Error("every output needs a scene".into()));
        }
        let shader = |s: &Scene| match s {
            Scene::Builtin { id, .. } => *id,
            Scene::Cells { .. } => "",
        };
        // Everything that can fail comes first. Should a shader have to be compiled here after all,
        // that takes a second, so several new ones are compiled at the same time.
        let mut ready: Vec<_> = self.stages.iter().map(|s| (shader(&s.scene), s.pipeline.clone())).collect();
        let mut missing: Vec<&Scene> = Vec::new();
        for scene in &scenes {
            let known = ready.iter().map(|r| r.0).chain(missing.iter().map(|m| shader(m)));
            if !known.into_iter().any(|id| id == shader(scene)) {
                missing.push(scene);
            }
        }
        let compile = |scene: &Scene| {
            create_pipeline(&self.device, &self.layout, scene, self.compile_here, &self.compiled_here)
        };
        if let [one] = missing[..] {
            ready.push((shader(one), compile(one)?));
        } else {
            let compiled: Vec<_> = std::thread::scope(|scope| {
                let threads: Vec<_> = missing.iter().map(|m| scope.spawn(|| compile(m))).collect();
                threads.into_iter().map(|t| t.join()).collect()
            });
            for (scene, pipeline) in missing.iter().zip(compiled) {
                let pipeline = pipeline.map_err(|_| Error("the shader compiler crashed".into()))?;
                ready.push((shader(scene), pipeline?));
            }
        }
        let find = |s| ready.iter().find(|r| r.0 == shader(s)).map(|r| r.1.clone());
        let pipelines: Vec<wgpu::RenderPipeline> = scenes.iter().filter_map(find).collect();

        let mut old: Vec<Option<Stage>> = std::mem::take(&mut self.stages).into_iter().map(Some).collect();
        let mut kept_from = Vec::new();
        for (scene, pipeline) in scenes.into_iter().zip(pipelines) {
            let same = old.iter().position(|s| s.as_ref().is_some_and(|s| s.scene == scene));
            kept_from.push(same);
            let kept = same.and_then(|i| old[i].take());
            self.stages.push(kept.unwrap_or_else(|| Stage::new(&self.device, scene, pipeline)));
        }
        if kept_from[0] != Some(0) {
            self.offscreen = None;
        }
        for (i, stage) in shown.iter().enumerate() {
            let before = std::mem::replace(&mut self.outputs[i].stage, *stage);
            if kept_from[*stage] != Some(before) {
                let (w, h) = (self.outputs[i].config.width, self.outputs[i].config.height);
                let scale = self.outputs[i].target.scale;
                self.outputs[i].target = self.create_target(*stage, w, h, scale);
            }
        }
        Ok(())
    }

    /// Attaches a window that shows scene number `stage`. `scale` is the monitor's DPI scale (1.0 = 96 dpi).
    ///
    /// # Safety
    /// `hwnd` must be a valid window that outlives this output, i.e. until
    /// [`Renderer::clear_outputs`] or the renderer is dropped.
    pub unsafe fn add_output(
        &mut self,
        stage: usize,
        hwnd: std::num::NonZeroIsize,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<()> {
        if stage >= self.stages.len() {
            return Err(Error("every output needs a scene".into()));
        }
        let window = raw_window_handle::Win32WindowHandle::new(hwnd);
        // SAFETY: forwarded to the caller.
        let surface = unsafe {
            self.instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_window_handle::WindowsDisplayHandle::new().into()),
                raw_window_handle: window.into(),
            })
        }
        .map_err(|e| context("could not create a swap chain")(e.to_string()))?;
        if !self.adapter.is_surface_supported(&surface) {
            return Err(Error("the GPU cannot present to this window".into()));
        }
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: FORMAT,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: FRAME_LATENCY,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: Vec::new(),
        };
        surface.configure(&self.device, &config);
        let target = self.create_target(stage, config.width, config.height, scale);
        self.outputs.push(Output { stage, surface, config, target, acquired: None });
        Ok(())
    }

    pub fn clear_outputs(&mut self) {
        self.outputs.clear();
    }

    pub fn output_count(&self) -> usize {
        self.outputs.len()
    }

    fn create_target(&mut self, stage: usize, width: u32, height: u32, scale: f32) -> Target {
        let existing = self.outputs.iter().map(|o| &o.target);
        Target::new(
            &self.device,
            &self.queue,
            &self.layout,
            &self.stages[stage].cells,
            &self.stages[stage].scene,
            (width, height, scale),
            existing,
            &mut self.rasterizer,
        )
    }

    /// Marks cells of one scene as changed. They are uploaded with the next frame; call
    /// [`Renderer::render`] with the same words.
    pub fn update_cells(&mut self, stage: usize, changed: Range<usize>) {
        if changed.is_empty() {
            return;
        }
        let slot = &mut self.stages[stage].dirty;
        let before = slot.clone();
        *slot = if before.is_empty() {
            changed
        } else {
            before.start.min(changed.start)..before.end.max(changed.end)
        };
    }

    /// Draws and presents one frame on every output for which `input` returns something. `words`
    /// gives the cells of a scene. Returns the number of outputs presented.
    pub fn render<'a>(
        &mut self,
        words: impl Fn(usize) -> &'a [u32],
        mut input: impl FnMut(usize) -> Option<FrameInput>,
    ) -> usize {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut presented = 0;
        for i in 0..self.outputs.len() {
            let Some(frame) = input(i) else { continue };
            let output = &mut self.outputs[i];
            let texture = match output.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t) => t,
                wgpu::CurrentSurfaceTexture::Suboptimal(stale) => {
                    drop(stale);
                    output.surface.configure(&self.device, &output.config);
                    continue;
                }
                wgpu::CurrentSurfaceTexture::Outdated => {
                    output.surface.configure(&self.device, &output.config);
                    continue;
                }
                wgpu::CurrentSurfaceTexture::Lost => {
                    self.health.fail("the swap chain was lost".into());
                    continue;
                }
                _ => continue,
            };
            let globals = output.target.globals(&frame);
            let belt = &mut self.stages[output.stage].belt;
            write(belt, &mut encoder, &output.target.uniforms, 0, bytemuck::bytes_of(&globals));
            output.acquired = Some(texture);
            presented += 1;
        }
        if presented == 0 {
            // Nothing was recorded; changed cells stay queued for the next attempt.
            return 0;
        }
        for (i, stage) in self.stages.iter_mut().enumerate() {
            upload_dirty(stage, &mut encoder, words(i));
        }
        for output in &self.outputs {
            if let Some(texture) = &output.acquired {
                let view = texture.texture.create_view(&Default::default());
                output.target.draw(&mut encoder, &self.stages[output.stage].pipeline, &view);
            }
        }
        self.stages.iter_mut().for_each(|s| s.belt.finish());
        self.queue.submit([encoder.finish()]);
        self.stages.iter_mut().for_each(|s| s.belt.recall());
        for output in &mut self.outputs {
            if let Some(texture) = output.acquired.take() {
                self.queue.present(texture);
            }
        }
        presented
    }

    /// Lets wgpu release finished work, so nothing lingers while rendering is suspended.
    pub fn settle(&mut self) {
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_millis(200)),
        });
    }

    /// Video memory held by swap chains, the atlas and buffers.
    pub fn estimated_vram(&self) -> u64 {
        let swap: u64 = self
            .outputs
            .iter()
            .map(|o| o.config.width as u64 * o.config.height as u64 * 4 * SWAP_BUFFERS)
            .sum();
        let heaps = self.device.generate_allocator_report().map_or(0, |r| r.total_reserved_bytes);
        swap + heaps
    }

    /// Renders one frame of the first scene off-screen and returns it as tightly packed RGBA. Used by tests and previews.
    pub fn capture(
        &mut self,
        size: (u32, u32),
        scale: f32,
        words: &[u32],
        frame: &FrameInput,
    ) -> Result<Vec<u8>> {
        let width = size.0;
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let fits = |o: &Offscreen| o.size == size && o.target.scale == scale;
        if !self.offscreen.as_ref().is_some_and(fits) {
            self.offscreen = Some(self.create_offscreen(size, scale, stride));
        }
        let Some(Offscreen { target, texture, readback, .. }) = &self.offscreen else {
            return Err(Error("no off-screen target".into()));
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let globals = target.globals(frame);
        let stage = &mut self.stages[0];
        write(&mut stage.belt, &mut encoder, &target.uniforms, 0, bytemuck::bytes_of(&globals));
        upload_dirty(stage, &mut encoder, words);
        target.draw(&mut encoder, &stage.pipeline, &texture.create_view(&Default::default()));
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        stage.belt.finish();
        self.queue.submit([encoder.finish()]);
        stage.belt.recall();
        readback.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| context("GPU wait failed")(e.to_string()))?;
        if let Some(message) = self.failure() {
            return Err(Error(message));
        }
        let view = readback.slice(..).get_mapped_range().map_err(|e| Error(e.to_string()))?;
        let pixels = view
            .chunks_exact(stride as usize)
            .flat_map(|row| row[..width as usize * 4].chunks_exact(4))
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect();
        drop(view);
        readback.unmap();
        Ok(pixels)
    }

    fn create_offscreen(&mut self, size: (u32, u32), scale: f32, stride: u32) -> Offscreen {
        let (width, height) = size;
        let target = self.create_target(0, width, height, scale);
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: stride as u64 * height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Offscreen { size, target, texture, readback }
    }
}

fn write(
    belt: &mut StagingBelt,
    encoder: &mut wgpu::CommandEncoder,
    buffer: &wgpu::Buffer,
    offset: u64,
    bytes: &[u8],
) {
    let size = NonZeroU64::new(bytes.len() as u64).expect("never empty");
    belt.write_buffer(encoder, buffer, offset, size).copy_from_slice(bytes);
}

fn upload_dirty(stage: &mut Stage, encoder: &mut wgpu::CommandEncoder, words: &[u32]) {
    let range = std::mem::replace(&mut stage.dirty, 0..0);
    if let Some(changed) = words.get(range.clone()).filter(|c| !c.is_empty()) {
        write(&mut stage.belt, encoder, &stage.cells, range.start as u64 * 4, bytemuck::cast_slice(changed));
    }
}

fn create_buffers(device: &wgpu::Device, scene: &Scene) -> (wgpu::Buffer, StagingBelt) {
    let bytes = (scene.cells() * 4) as u64;
    let cells = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cells"),
        size: bytes.max(16),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    // One chunk holds a whole frame's writes: every cell plus the uniforms of a few monitors.
    let uniforms = 4 * (size_of::<Globals>() as u64).next_multiple_of(256);
    (cells, StagingBelt::new(device.clone(), bytes + uniforms))
}

/// The ready-made bytecode where the GPU takes it, otherwise the shader compiled now.
fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    scene: &Scene,
    compile_here: bool,
    compiled_here: &AtomicUsize,
) -> Result<wgpu::RenderPipeline> {
    let source = scene.shader()?;
    let ready = !compile_here && device.features().contains(wgpu::Features::PASSTHROUGH_SHADERS);
    if let Some((_, vertex, fragment)) = BAKED.iter().find(|b| ready && b.0 == scene.file()) {
        let module = |name: &'static str, code: &'static [u8]| {
            let entry = wgpu::PassthroughShaderEntryPoint { name: name.into(), workgroup_size: (0, 0, 0) };
            // SAFETY: build.rs compiled it from our own source for exactly this layout.
            unsafe {
                device.create_shader_module_passthrough(wgpu::ShaderModuleDescriptorPassthrough {
                    entry_points: vec![entry].into(),
                    dxil: Some(code.into()),
                    ..Default::default()
                })
            }
        };
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = build_pipeline(device, layout, &module("vs_main", vertex), &module("fs_main", fragment));
        if pollster::block_on(scope.pop()).is_none() {
            return Ok(pipeline);
        }
    }
    compiled_here.fetch_add(1, Ordering::Relaxed);
    compile_pipeline(device, layout, source)
}

fn compile_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    source: String,
) -> Result<wgpu::RenderPipeline> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = build_pipeline(device, layout, &module, &module);
    let Some(e) = pollster::block_on(scope.pop()) else { return Ok(pipeline) };
    let details = pollster::block_on(module.get_compilation_info());
    let first = details.messages.first().map(|m| m.message.clone());
    Err(context("shader error")(first.unwrap_or_else(|| e.to_string())))
}

fn build_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    vertex: &wgpu::ShaderModule,
    fragment: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: vertex,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: fragment,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(FORMAT.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}
