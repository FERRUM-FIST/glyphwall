//! The graphics card side: a photo texture, a clock texture and one shader, drawn into a window or,
//! for previews, into memory.

use crate::device;
use windows::core::{s, Interface, Result, PCSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

/// What the shader is told each frame; see `draw.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Uniforms {
    pub view: [f32; 4],
    pub mouse: [f32; 4],
    pub color: [f32; 4],
    pub grade: [f32; 4],
    pub fx: [f32; 4],
    pub sky: [f32; 4],
    pub cam: [f32; 4],
    pub extra: [f32; 4],
    pub tint: [f32; 4],
    pub air: [f32; 4],
    pub rect: [f32; 4],
    pub ink: [f32; 4],
    pub trect: [f32; 4],
    pub tink: [f32; 4],
    pub ripple: [[f32; 4]; 4],
}

impl Uniforms {
    /// True when no effect would change a pixel beyond zoom and lean, so the short shader does.
    pub fn camera_only(&self) -> bool {
        let zero = |v: &[f32]| v.iter().all(|x| *x == 0.0);
        self.color == [1.0, 1.0, 0.0, 0.0]
            && self.grade == [1.0, 0.0, 0.0, 0.0]
            && zero(&[self.mouse[2], self.fx[0], self.fx[1], self.fx[2], self.extra[0]])
            && zero(&self.sky)
            && zero(&self.cam[1..])
            && zero(&[self.rect[2], self.trect[2]])
            && self.ripple.iter().all(|r| r[3] == 0.0)
    }
}

struct Picture {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    size: (u32, u32),
}

enum Target {
    Window(IDXGISwapChain1),
    Memory { texture: ID3D11Texture2D, staging: ID3D11Texture2D },
}

pub struct Stage {
    pub device: ID3D11Device,
    context: ID3D11DeviceContext,
    size: (u32, u32),
    target: Target,
    output: ID3D11RenderTargetView,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    plain: ID3D11PixelShader,
    constants: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    photo: Option<Picture>,
    face: Option<Picture>,
    words: Option<Picture>,
}

fn compile(entry: PCSTR, model: PCSTR) -> Result<Vec<u8>> {
    const SOURCE: &str = include_str!("draw.hlsl");
    let mut code = None;
    // SAFETY: the source outlives the call; on success `code` holds the bytes read below.
    unsafe {
        D3DCompile(SOURCE.as_ptr().cast(), SOURCE.len(), None, None, None, entry, model, 0, 0, &mut code, None)?;
        let code = code.expect("set on success");
        Ok(std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()).to_vec())
    }
}

fn texture(device: &ID3D11Device, size: (u32, u32), format: DXGI_FORMAT, bind: u32) -> Result<ID3D11Texture2D> {
    let description = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: if bind == 0 { D3D11_USAGE_STAGING } else { D3D11_USAGE_DEFAULT },
        BindFlags: bind,
        CPUAccessFlags: if bind == 0 { D3D11_CPU_ACCESS_READ.0 as u32 } else { 0 },
        MiscFlags: 0,
    };
    let mut made = None;
    // SAFETY: a complete description.
    unsafe { device.CreateTexture2D(&description, None, Some(&mut made))? };
    Ok(made.expect("set on success"))
}

impl Stage {
    /// Draws into `window`, `size` pixels large; `None` draws into memory for [`Stage::read`].
    pub fn new(window: Option<HWND>, size: (u32, u32)) -> Result<Self> {
        let device = device(D3D11_CREATE_DEVICE_VIDEO_SUPPORT)?;
        // SAFETY: standard Direct3D setup; every description is complete.
        unsafe {
            // Windows' decoder threads share the device with us.
            let _ = device.cast::<ID3D10Multithread>()?.SetMultithreadProtected(true);
            let context = device.GetImmediateContext()?;
            let target = match window {
                Some(window) => {
                    let factory: IDXGIFactory2 = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
                    let description = DXGI_SWAP_CHAIN_DESC1 {
                        Width: size.0,
                        Height: size.1,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                        BufferCount: 2,
                        Scaling: DXGI_SCALING_STRETCH,
                        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                        ..Default::default()
                    };
                    Target::Window(factory.CreateSwapChainForHwnd(&device, window, &description, None, None)?)
                }
                None => Target::Memory {
                    texture: texture(&device, size, DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_RENDER_TARGET.0 as u32)?,
                    staging: texture(&device, size, DXGI_FORMAT_R8G8B8A8_UNORM, 0)?,
                },
            };
            let surface: ID3D11Texture2D = match &target {
                Target::Window(swap) => swap.GetBuffer(0)?,
                Target::Memory { texture, .. } => texture.clone(),
            };
            let mut output = None;
            device.CreateRenderTargetView(&surface, None, Some(&mut output))?;
            let (mut vertex, mut pixel, mut plain) = (None, None, None);
            device.CreateVertexShader(&compile(s!("vs"), s!("vs_4_0"))?, None, Some(&mut vertex))?;
            device.CreatePixelShader(&compile(s!("ps"), s!("ps_4_0"))?, None, Some(&mut pixel))?;
            device.CreatePixelShader(&compile(s!("ps_plain"), s!("ps_4_0"))?, None, Some(&mut plain))?;
            let mut constants = None;
            let description = D3D11_BUFFER_DESC {
                ByteWidth: size_of::<Uniforms>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            device.CreateBuffer(&description, None, Some(&mut constants))?;
            let mut sampler = None;
            let description = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            device.CreateSamplerState(&description, Some(&mut sampler))?;
            Ok(Self {
                context,
                size,
                target,
                output: output.expect("set on success"),
                vertex: vertex.expect("set on success"),
                pixel: pixel.expect("set on success"),
                plain: plain.expect("set on success"),
                constants: constants.expect("set on success"),
                sampler: sampler.expect("set on success"),
                photo: None,
                face: None,
                words: None,
                device,
            })
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    fn picture(&self, size: (u32, u32), format: DXGI_FORMAT) -> Result<Picture> {
        let bind = (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32;
        let texture = texture(&self.device, size, format, bind)?;
        let mut view = None;
        // SAFETY: a view of the whole texture just made.
        unsafe { self.device.CreateShaderResourceView(&texture, None, Some(&mut view))? };
        Ok(Picture { texture, view: view.expect("set on success"), size })
    }

    /// The texture a video frame of `size` is written into.
    pub fn photo_texture(&mut self, size: (u32, u32)) -> Result<ID3D11Texture2D> {
        if self.photo.as_ref().is_none_or(|p| p.size != size) {
            self.photo = Some(self.picture(size, DXGI_FORMAT_B8G8R8A8_UNORM)?);
        }
        Ok(self.photo.as_ref().expect("just made").texture.clone())
    }

    /// Replaces the photo with `data`, four bytes a pixel, blue first.
    pub fn set_photo(&mut self, size: (u32, u32), data: &[u8]) -> Result<()> {
        let target = self.photo_texture(size)?;
        assert_eq!(data.len(), (size.0 * size.1 * 4) as usize);
        // SAFETY: `data` holds exactly the rows of the texture.
        unsafe { self.context.UpdateSubresource(&target, 0, None, data.as_ptr().cast(), size.0 * 4, 0) };
        Ok(())
    }

    /// The clock's lettering as one byte of coverage a pixel.
    pub fn set_face(&mut self, size: (u32, u32), data: &[u8]) -> Result<()> {
        let old = self.face.take();
        let face = self.coverage(old, size, data)?;
        self.face = Some(face);
        Ok(())
    }

    /// The line of text, in the same form.
    pub fn set_words(&mut self, size: (u32, u32), data: &[u8]) -> Result<()> {
        let old = self.words.take();
        let words = self.coverage(old, size, data)?;
        self.words = Some(words);
        Ok(())
    }

    fn coverage(&self, old: Option<Picture>, size: (u32, u32), data: &[u8]) -> Result<Picture> {
        let picture = match old.filter(|p| p.size == size) {
            Some(p) => p,
            None => self.picture(size, DXGI_FORMAT_R8_UNORM)?,
        };
        assert_eq!(data.len(), (size.0 * size.1) as usize);
        // SAFETY: `data` holds exactly the rows of the texture.
        unsafe { self.context.UpdateSubresource(&picture.texture, 0, None, data.as_ptr().cast(), size.0, 0) };
        Ok(picture)
    }

    pub fn draw(&self, uniforms: &Uniforms) -> Result<()> {
        // SAFETY: every object bound here is ours and alive; `uniforms` matches the buffer's size.
        unsafe {
            let c = &self.context;
            c.UpdateSubresource(&self.constants, 0, None, (uniforms as *const Uniforms).cast(), 0, 0);
            c.OMSetRenderTargets(Some(&[Some(self.output.clone())]), None);
            let port = D3D11_VIEWPORT {
                Width: self.size.0 as f32,
                Height: self.size.1 as f32,
                MaxDepth: 1.0,
                ..Default::default()
            };
            c.RSSetViewports(Some(&[port]));
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vertex, None);
            c.PSSetShader(if uniforms.camera_only() { &self.plain } else { &self.pixel }, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            let views = [&self.photo, &self.face, &self.words].map(|p| p.as_ref().map(|p| p.view.clone()));
            c.PSSetShaderResources(0, Some(&views));
            c.Draw(3, 0);
            if let Target::Window(swap) = &self.target {
                swap.Present(1, DXGI_PRESENT(0)).ok()?;
            }
        }
        Ok(())
    }

    /// The last picture drawn into memory, as RGBA rows.
    pub fn read(&self) -> Result<Vec<u8>> {
        let Target::Memory { texture, staging } = &self.target else { return Ok(Vec::new()) };
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let mut pixels = Vec::with_capacity(w * h * 4);
        // SAFETY: the mapping covers `h` rows of `RowPitch` bytes until unmapped.
        unsafe {
            self.context.CopyResource(staging, texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            for y in 0..h {
                let row = map.pData.cast::<u8>().add(y * map.RowPitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(row, w * 4));
            }
            self.context.Unmap(staging, 0);
        }
        Ok(pixels)
    }
}
