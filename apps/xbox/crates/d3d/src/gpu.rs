//! The renderer's Direct3D 11 backend: three small pixel shaders, one vertex buffer written afresh
//! for each batch of quads, the atlas and the pictures' textures.

use std::num::NonZeroU32;
use std::rc::Rc;

use pley_gfx::frame::Vertex;
use pley_gfx::gpu::{Draw, Fill, MAX_QUADS_PER_DRAW, quad_indices, vertex_bytes};
use pley_gfx::{GfxError, Gpu, Texture};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_INDEX_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_VERTEX_BUFFER,
    D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BOX, D3D11_BUFFER_DESC,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE, D3D11_FILL_SOLID,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_INPUT_ELEMENT_DESC, D3D11_INPUT_PER_VERTEX_DATA, D3D11_MAP_WRITE_DISCARD,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SAMPLER_DESC,
    D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_DYNAMIC, D3D11_USAGE_IMMUTABLE, D3D11_VIEWPORT, ID3D11BlendState, ID3D11Buffer, ID3D11Device,
    ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R16_UINT, DXGI_FORMAT_R32G32_FLOAT,
    DXGI_SAMPLE_DESC,
};
use windows::core::{PCSTR, Result};

use crate::Screen;

const VERTEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vertex.cso"));
const COVERAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/coverage.cso"));
const PICTURE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/picture_fill.cso"));
const PICTURE_MASKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/picture_masked.cso"));

const STRIDE: u32 = size_of::<Vertex>() as u32;
/// Vertices the buffer holds at first: a page of posters takes about 2,000.
const FIRST_VERTICES: usize = 8192;

/// The renderer's backend over a [`Screen`].
pub struct D3dGpu {
    screen: Rc<Screen>,
    vertex: ID3D11VertexShader,
    /// By [`Fill`]: coverage, a picture, a picture masked.
    pixels: [ID3D11PixelShader; 3],
    layout: ID3D11InputLayout,
    sampler: ID3D11SamplerState,
    /// Premultiplied blending, and none.
    blend: [ID3D11BlendState; 2],
    raster: ID3D11RasterizerState,
    indices: ID3D11Buffer,
    vertices: ID3D11Buffer,
    /// How many vertices the buffer holds.
    room: usize,
    surface: ID3D11Buffer,
    atlas: Option<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
    /// The pictures' textures, a [`Texture`] being its place here, from 1.
    textures: Vec<Option<ID3D11ShaderResourceView>>,
    free: Vec<NonZeroU32>,
}

impl D3dGpu {
    /// A backend that draws on `screen`.
    pub fn new(screen: Rc<Screen>) -> std::result::Result<D3dGpu, GfxError> {
        D3dGpu::make(screen).map_err(|e| GfxError(format!("Direct3D: {e}")))
    }

    fn make(screen: Rc<Screen>) -> Result<D3dGpu> {
        let device = screen.device();
        let element = |name: PCSTR, index: u32, format: DXGI_FORMAT, at: u32| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            SemanticIndex: index,
            Format: format,
            InputSlot: 0,
            AlignedByteOffset: at,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            InstanceDataStepRate: 0,
        };
        let (position, coordinates, color) =
            (PCSTR(c"POSITION".as_ptr().cast()), PCSTR(c"TEXCOORD".as_ptr().cast()), PCSTR(c"COLOR".as_ptr().cast()));
        let elements = [
            element(position, 0, DXGI_FORMAT_R32G32_FLOAT, 0),
            element(coordinates, 0, DXGI_FORMAT_R32G32_FLOAT, 8),
            element(coordinates, 1, DXGI_FORMAT_R32G32_FLOAT, 16),
            element(color, 0, DXGI_FORMAT_R8G8B8A8_UNORM, 24),
        ];
        let sampler = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            ..Default::default()
        };
        let raster = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        let indices: Vec<u8> = quad_indices().into_iter().flat_map(u16::to_ne_bytes).collect();
        // SAFETY: compiled shaders and descriptions that outlive the calls; each call that
        // succeeds fills its option.
        unsafe {
            let mut vertex = None;
            device.CreateVertexShader(VERTEX, None, Some(&mut vertex))?;
            let mut layout = None;
            device.CreateInputLayout(&elements, VERTEX, Some(&mut layout))?;
            let mut state = None;
            device.CreateSamplerState(&sampler, Some(&mut state))?;
            let mut rules = None;
            device.CreateRasterizerState(&raster, Some(&mut rules))?;
            Ok(D3dGpu {
                vertex: made(vertex),
                pixels: [
                    pixel_shader(device, COVERAGE)?,
                    pixel_shader(device, PICTURE)?,
                    pixel_shader(device, PICTURE_MASKED)?,
                ],
                layout: made(layout),
                sampler: made(state),
                blend: [blend(device, true)?, blend(device, false)?],
                raster: made(rules),
                indices: buffer(device, &indices, D3D11_BIND_INDEX_BUFFER.0 as u32)?,
                vertices: vertex_buffer(device, FIRST_VERTICES)?,
                room: FIRST_VERTICES,
                surface: buffer(device, &view(screen.size()), D3D11_BIND_CONSTANT_BUFFER.0 as u32)?,
                atlas: None,
                textures: Vec::new(),
                free: Vec::new(),
                screen,
            })
        }
    }

    fn texture(&self, texture: Texture) -> Option<&ID3D11ShaderResourceView> {
        self.textures.get(texture.0.get() as usize - 1)?.as_ref()
    }

    /// Sets everything a draw needs but its picture and its shader. A swap chain that flips
    /// unbinds its buffer each time it presents, and suspending clears the lot, so it is all set
    /// again with each batch of quads.
    fn bind(&self) -> Result<()> {
        let context = self.screen.context();
        let (width, height) = self.screen.size();
        let target = self.screen.target()?;
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: width as f32,
            Height: height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        // SAFETY: objects of this device that outlive the calls.
        unsafe {
            context.OMSetRenderTargets(Some(&[Some(target)]), None);
            context.RSSetViewports(Some(&[viewport]));
            context.RSSetState(&self.raster);
            context.IASetInputLayout(&self.layout);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.IASetIndexBuffer(&self.indices, DXGI_FORMAT_R16_UINT, 0);
            let (vertices, stride, offset) = (Some(self.vertices.clone()), STRIDE, 0);
            context.IASetVertexBuffers(0, 1, Some(&vertices), Some(&stride), Some(&offset));
            context.VSSetShader(&self.vertex, None);
            context.VSSetConstantBuffers(0, Some(&[Some(self.surface.clone())]));
            context.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            context.PSSetShaderResources(1, Some(&[self.atlas.as_ref().map(|(_, view)| view.clone())]));
        }
        Ok(())
    }

    /// Writes `vertices` into the buffer, in memory the GPU isn't reading.
    fn load(&mut self, vertices: &[Vertex]) -> Result<()> {
        if vertices.len() > self.room {
            let room = vertices.len().next_power_of_two();
            self.vertices = vertex_buffer(self.screen.device(), room)?;
            self.room = room;
        }
        let bytes = vertex_bytes(vertices);
        let context = self.screen.context();
        // SAFETY: the buffer holds `room` vertices, no fewer than are written.
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&self.vertices, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped.pData.cast::<u8>(), bytes.len());
            context.Unmap(&self.vertices, 0);
        }
        Ok(())
    }
}

impl Gpu for D3dGpu {
    fn make_atlas(&mut self, side: u32) -> std::result::Result<(), GfxError> {
        // Empty until written, as the renderer writes every row before it draws from it.
        let atlas = texture(self.screen.device(), (side, side), DXGI_FORMAT_R8_UNORM, D3D11_USAGE_DEFAULT, None);
        self.atlas = Some(atlas.map_err(|e| GfxError(format!("the glyphs' texture: {e}")))?);
        Ok(())
    }

    fn write_atlas(&mut self, side: u32, from: u32, to: u32, rows: &[u8]) {
        let Some((atlas, _)) = &self.atlas else { return };
        if from >= to || rows.len() < (side * (to - from)) as usize {
            return;
        }
        let band = D3D11_BOX { left: 0, top: from, front: 0, right: side, bottom: to, back: 1 };
        // SAFETY: `rows` holds the band's rows of `side` bytes, checked above.
        unsafe { self.screen.context().UpdateSubresource(atlas, 0, Some(&band), rows.as_ptr().cast(), side, 0) };
    }

    fn make_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> Option<Texture> {
        if width == 0 || height == 0 || pixels.len() < width as usize * height as usize * 4 {
            return None;
        }
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let made =
            texture(self.screen.device(), (width, height), format, D3D11_USAGE_IMMUTABLE, Some((pixels, width * 4)));
        let view = match made {
            Ok((_, view)) => view,
            Err(e) => {
                log::warn!("a picture of {width}×{height} wasn't taken by the GPU: {e}");
                return None;
            }
        };
        if let Some(place) = self.free.pop() {
            self.textures[place.get() as usize - 1] = Some(view);
            return Some(Texture(place));
        }
        self.textures.push(Some(view));
        NonZeroU32::new(self.textures.len() as u32).map(Texture)
    }

    fn delete_texture(&mut self, texture: Texture) {
        if let Some(place) = self.textures.get_mut(texture.0.get() as usize - 1)
            && place.take().is_some()
        {
            self.free.push(texture.0);
        }
    }

    /// Nothing to do: a texture is whole once it is made.
    fn warm_up(&mut self, _textures: &[Texture]) {}

    fn resize(&mut self, width: u32, height: u32) {
        let resized = self.screen.resize((width, height)).and_then(|()| {
            self.surface =
                buffer(self.screen.device(), &view(self.screen.size()), D3D11_BIND_CONSTANT_BUFFER.0 as u32)?;
            Ok(())
        });
        if let Err(e) = resized {
            log::warn!("the interface stays at its size: {e}");
        }
    }

    fn begin(&mut self, clear: [f32; 4]) {
        self.screen.set_shows(clear[3] > 0.0);
        if let Ok(target) = self.screen.target() {
            // SAFETY: the view of the frame's own buffer.
            unsafe { self.screen.context().ClearRenderTargetView(&target, &clear) };
        }
    }

    fn draw(&mut self, vertices: &[Vertex], draws: &[Draw]) -> usize {
        if draws.is_empty() {
            return 0;
        }
        if self.load(vertices).and_then(|()| self.bind()).is_err() {
            // The GPU is gone, most likely: showing the frame says so, which one without anything in it
            // wouldn't.
            self.screen.set_shows(true);
            return 0;
        }
        if !self.screen.shows() {
            let seen = draws.iter().filter(|d| d.blend).any(|d| {
                let first = d.first as usize * 4;
                vertices[first..first + d.quads as usize * 4].iter().any(|v| v.color[3] > 0)
            });
            self.screen.set_shows(seen);
        }
        let context = self.screen.context();
        let mut calls = 0;
        let (mut shader, mut picture, mut blending) = (usize::MAX, None, None);
        for draw in draws {
            let (fill, wanted) = match draw.fill {
                Fill::Coverage => (0, None),
                Fill::Picture(t) => (1, Some(t)),
                Fill::PictureMasked(t) => (2, Some(t)),
            };
            // SAFETY: objects of this device; the quads are within the vertices loaded.
            unsafe {
                if let Some(t) = wanted.filter(|_| picture != wanted) {
                    let Some(view) = self.texture(t) else { continue };
                    context.PSSetShaderResources(0, Some(&[Some(view.clone())]));
                    picture = wanted;
                }
                if shader != fill {
                    context.PSSetShader(&self.pixels[fill], None);
                    shader = fill;
                }
                if blending != Some(draw.blend) {
                    context.OMSetBlendState(&self.blend[usize::from(!draw.blend)], None, u32::MAX);
                    blending = Some(draw.blend);
                }
                let (mut first, mut left) = (draw.first as usize, draw.quads as usize);
                while left > 0 {
                    let n = left.min(MAX_QUADS_PER_DRAW);
                    context.DrawIndexed((n * 6) as u32, 0, (first * 4) as i32);
                    calls += 1;
                    first += n;
                    left -= n;
                }
            }
        }
        calls
    }
}

/// What a call that succeeded put in its option.
fn made<T>(object: Option<T>) -> T {
    object.expect("an object when the call succeeds")
}

/// The constant buffer: two over the surface's size, and the padding a buffer's 16 bytes need.
fn view(size: (u32, u32)) -> Vec<u8> {
    [2.0 / size.0 as f32, 2.0 / size.1 as f32, 0.0, 0.0].into_iter().flat_map(f32::to_ne_bytes).collect()
}

unsafe fn pixel_shader(device: &ID3D11Device, code: &[u8]) -> Result<ID3D11PixelShader> {
    let mut shader = None;
    // SAFETY: a compiled pixel shader (the caller's).
    unsafe { device.CreatePixelShader(code, None, Some(&mut shader))? };
    Ok(made(shader))
}

/// Premultiplied blending for color and alpha alike, or none: what is drawn replaces what is there.
fn blend(device: &ID3D11Device, on: bool) -> Result<ID3D11BlendState> {
    let target = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: on.into(),
        SrcBlend: D3D11_BLEND_ONE,
        DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_ONE,
        DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    let desc = D3D11_BLEND_DESC { RenderTarget: [target; 8], ..Default::default() };
    let mut state = None;
    // SAFETY: a description that outlives the call.
    unsafe { device.CreateBlendState(&desc, Some(&mut state))? };
    Ok(made(state))
}

/// A buffer that keeps `bytes`.
fn buffer(device: &ID3D11Device, bytes: &[u8], bind: u32) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes.len() as u32,
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: bind,
        ..Default::default()
    };
    let data = D3D11_SUBRESOURCE_DATA { pSysMem: bytes.as_ptr().cast(), ..Default::default() };
    let mut buffer = None;
    // SAFETY: `bytes` is as long as the description says, and is copied before the call returns.
    unsafe { device.CreateBuffer(&desc, Some(&data), Some(&mut buffer))? };
    Ok(made(buffer))
}

fn vertex_buffer(device: &ID3D11Device, vertices: usize) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: vertices as u32 * STRIDE,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        ..Default::default()
    };
    let mut buffer = None;
    // SAFETY: a description that outlives the call.
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer))? };
    Ok(made(buffer))
}

/// A texture without mipmaps and the view shaders read it through, holding `data` (its bytes, and
/// how many a row takes) when given.
fn texture(
    device: &ID3D11Device,
    size: (u32, u32),
    format: DXGI_FORMAT,
    usage: D3D11_USAGE,
    data: Option<(&[u8], u32)>,
) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: usage,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let data = data.map(|(bytes, pitch)| D3D11_SUBRESOURCE_DATA {
        pSysMem: bytes.as_ptr().cast(),
        SysMemPitch: pitch,
        ..Default::default()
    });
    let (mut texture, mut view) = (None, None);
    // SAFETY: the data covers the texture's rows (the callers check), and is copied before the
    // call returns.
    unsafe {
        device.CreateTexture2D(&desc, data.as_ref().map(std::ptr::from_ref), Some(&mut texture))?;
        let texture: ID3D11Texture2D = made(texture);
        device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
        Ok((texture, made(view)))
    }
}
