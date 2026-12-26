//! The GL backend: three tiny programs, one streamed vertex buffer a frame, the
//! atlas texture, picture textures and their uploads.
//!
//! The blend is `ONE, ONE_MINUS_SRC_ALPHA` for color and alpha alike. It leaves
//! the same framebuffer as the straight-alpha separate blend measured on LG's
//! panels. Dithering is off (on Mali it printed a dot pattern on faint
//! gradients); no depth or stencil buffer is used.

use std::sync::Arc;

use glow::HasContext;

use crate::frame::Vertex;
use crate::gpu::{Draw, Fill, GfxError, Gpu, MAX_QUADS_PER_DRAW, Texture, quad_indices, vertex_bytes};

const ATTR_POS: u32 = 0;
const ATTR_UV: u32 = 1;
const ATTR_MASK: u32 = 2;
const ATTR_COLOR: u32 = 3;

const VERTEX_SHADER: &str = r#"
attribute vec2 a_pos;
attribute vec2 a_uv;
attribute vec2 a_mask;
attribute vec4 a_color;
uniform vec2 u_view;
varying highp vec2 v_uv;
varying highp vec2 v_mask;
varying mediump vec4 v_color;
void main() {
    v_uv = a_uv;
    v_mask = a_mask;
    v_color = a_color;
    gl_Position = vec4(a_pos.x * u_view.x - 1.0, 1.0 - a_pos.y * u_view.y, 0.0, 1.0);
}
"#;

/// Texture coordinates stay `highp` where the GPU has it: Midgard Malis
/// interpolate `mediump` in 16 bits, a texel off across a wide quad.
const FRAGMENT_HEADER: &str = r#"
#ifdef GL_ES
precision mediump float;
#ifdef GL_FRAGMENT_PRECISION_HIGH
#define TEXCOORD highp
#else
#define TEXCOORD mediump
#endif
#else
#define TEXCOORD
#endif
varying TEXCOORD vec2 v_uv;
varying TEXCOORD vec2 v_mask;
varying mediump vec4 v_color;
uniform sampler2D u_tex;
uniform sampler2D u_atlas;
"#;

// `COVERAGE` is the atlas's channel that holds a glyph's coverage, put in by [`program`].
const FRAGMENT_ATLAS: &str = "void main() { gl_FragColor = v_color * texture2D(u_atlas, v_mask).COVERAGE; }";
const FRAGMENT_PICTURE: &str = "void main() { gl_FragColor = v_color * texture2D(u_tex, v_uv); }";
const FRAGMENT_PICTURE_MASKED: &str =
    "void main() { gl_FragColor = v_color * texture2D(u_tex, v_uv) * texture2D(u_atlas, v_mask).COVERAGE; }";

struct Program {
    id: glow::Program,
    view: Option<glow::UniformLocation>,
}

/// A tiny target new textures are drawn into once, so the driver allocates
/// them then rather than in the middle of the next frame's first draw (a
/// 1280×720 backdrop cost 116 ms there on a 2019 set).
struct Warm {
    framebuffer: glow::Framebuffer,
    target: glow::Texture,
}

/// Draws with GL: GLES 2 on the TV, desktop GL in the simulator.
pub struct GlGpu {
    gl: Arc<glow::Context>,
    programs: [Program; 3],
    vbo: glow::Buffer,
    ibo: glow::Buffer,
    atlas: Option<glow::Texture>,
    /// The atlas's internal and pixel formats ([`Glsl::coverage_format`]).
    atlas_format: (u32, u32),
    warm: Option<Warm>,
    size: (u32, u32),
}

impl GlGpu {
    /// A backend over `gl`, which is current on this thread and stays so.
    pub fn new(gl: Arc<glow::Context>) -> Result<GlGpu, GfxError> {
        // SAFETY: the caller made the context current on this thread; every
        // object made here is used only with it.
        unsafe {
            let glsl = Glsl::of(&gl);
            // A core desktop profile draws nothing without a vertex array;
            // GLES 2 has none to bind.
            if glsl == Glsl::Core {
                let vao = gl.create_vertex_array().map_err(GfxError)?;
                gl.bind_vertex_array(Some(vao));
            }
            let programs = [
                program(&gl, glsl, FRAGMENT_ATLAS)?,
                program(&gl, glsl, FRAGMENT_PICTURE)?,
                program(&gl, glsl, FRAGMENT_PICTURE_MASKED)?,
            ];
            let vbo = gl.create_buffer().map_err(GfxError)?;
            let ibo = gl.create_buffer().map_err(GfxError)?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
            let indices: Vec<u8> = quad_indices().into_iter().flat_map(u16::to_ne_bytes).collect();
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &indices, glow::STATIC_DRAW);

            gl.disable(glow::DITHER);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::SCISSOR_TEST);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);

            let warm = make_warm(&gl);
            let atlas_format = glsl.coverage_format();
            Ok(GlGpu { gl, programs, vbo, ibo, atlas: None, atlas_format, warm, size: (1, 1) })
        }
    }

    /// Streams `vertices` into the vertex buffer and binds what draws read.
    ///
    /// # Safety
    ///
    /// The context is current.
    unsafe fn load(&self, vertices: &[Vertex]) {
        let gl = &self.gl;
        // SAFETY: the caller holds the context current.
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            // A fresh store each time: the driver needn't wait for draws still
            // reading the last one.
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, vertex_bytes(vertices), glow::STREAM_DRAW);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ibo));
            for attr in [ATTR_POS, ATTR_UV, ATTR_MASK, ATTR_COLOR] {
                gl.enable_vertex_attrib_array(attr);
            }
        }
    }
}

impl Gpu for GlGpu {
    fn make_atlas(&mut self, side: u32) -> Result<(), GfxError> {
        let gl = &self.gl;
        // SAFETY: the context is current (the contract of `new`).
        unsafe {
            let texture = gl.create_texture().map_err(GfxError)?;
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            texture_params(gl);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let (internal, format) = self.atlas_format;
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                internal as i32,
                side as i32,
                side as i32,
                0,
                format,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.active_texture(glow::TEXTURE0);
            if let Some(old) = self.atlas.replace(texture) {
                gl.delete_texture(old);
            }
        }
        Ok(())
    }

    fn write_atlas(&mut self, side: u32, from: u32, to: u32, rows: &[u8]) {
        let gl = &self.gl;
        // SAFETY: the context is current; `rows` holds the rows' `side` bytes each.
        unsafe {
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, self.atlas);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                from as i32,
                side as i32,
                (to - from) as i32,
                self.atlas_format.1,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(rows)),
            );
            gl.active_texture(glow::TEXTURE0);
        }
    }

    fn make_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> Option<Texture> {
        let gl = &self.gl;
        // SAFETY: the context is current (the contract of `new`).
        unsafe {
            let texture = gl.create_texture().ok()?;
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            texture_params(gl);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                width as i32,
                height as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(pixels)),
            );
            Some(Texture(texture.0))
        }
    }

    fn delete_texture(&mut self, texture: Texture) {
        // SAFETY: the context is current (the contract of `new`).
        unsafe { self.gl.delete_texture(glow::NativeTexture(texture.0)) }
    }

    /// Draws each new texture once into the warm-up target.
    fn warm_up(&mut self, textures: &[Texture]) {
        let (Some(warm), false) = (&self.warm, textures.is_empty()) else { return };
        let gl = &self.gl;
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let corner = |x: f32, y: f32| Vertex { pos: [x * w, y * h], uv: [x, y], mask: [0.0; 2], color: [255; 4] };
        let quad = [corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0), corner(1.0, 1.0)];
        // SAFETY: the context is current (the contract of `new`).
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(warm.framebuffer));
            gl.viewport(0, 0, 4, 4);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.use_program(Some(self.programs[1].id));
            self.load(&quad);
            set_attributes(gl, 0);
            for texture in textures {
                gl.bind_texture(glow::TEXTURE_2D, Some(glow::NativeTexture(texture.0)));
                gl.draw_elements(glow::TRIANGLES, 6, glow::UNSIGNED_SHORT, 0);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(0, 0, self.size.0 as i32, self.size.1 as i32);
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.size = (width, height);
        // SAFETY: the context is current (the contract of `new`).
        unsafe {
            for p in &self.programs {
                self.gl.use_program(Some(p.id));
                self.gl.uniform_2_f32(p.view.as_ref(), 2.0 / width as f32, 2.0 / height as f32);
            }
        }
    }

    fn begin(&mut self, clear: [f32; 4]) {
        let gl = &self.gl;
        // SAFETY: the context is current (the contract of `new`).
        unsafe {
            gl.viewport(0, 0, self.size.0 as i32, self.size.1 as i32);
            gl.clear_color(clear[0], clear[1], clear[2], clear[3]);
            gl.clear(glow::COLOR_BUFFER_BIT);
        }
    }

    fn draw(&mut self, vertices: &[Vertex], draws: &[Draw]) -> usize {
        let gl = &self.gl;
        let mut calls = 0;
        // SAFETY: the context is current (the contract of `new`); every draw's
        // quads are within `vertices`.
        unsafe {
            self.load(vertices);
            let mut program = usize::MAX;
            let mut texture = None;
            let mut blending = true;
            for draw in draws {
                let (p, picture) = match draw.fill {
                    Fill::Coverage => (0, None),
                    Fill::Picture(t) => (1, Some(t)),
                    Fill::PictureMasked(t) => (2, Some(t)),
                };
                if picture.is_some() && texture != picture {
                    gl.bind_texture(glow::TEXTURE_2D, picture.map(|t| glow::NativeTexture(t.0)));
                    texture = picture;
                }
                if p != program {
                    gl.use_program(Some(self.programs[p].id));
                    program = p;
                }
                if draw.blend != blending {
                    if draw.blend {
                        gl.enable(glow::BLEND);
                    } else {
                        gl.disable(glow::BLEND);
                    }
                    blending = draw.blend;
                }
                let mut first = draw.first as usize;
                let mut left = draw.quads as usize;
                while left > 0 {
                    let n = left.min(MAX_QUADS_PER_DRAW);
                    set_attributes(gl, first * 4 * std::mem::size_of::<Vertex>());
                    gl.draw_elements(glow::TRIANGLES, (n * 6) as i32, glow::UNSIGNED_SHORT, 0);
                    calls += 1;
                    first += n;
                    left -= n;
                }
            }
            if !blending {
                gl.enable(glow::BLEND);
            }
        }
        calls
    }
}

impl Drop for GlGpu {
    fn drop(&mut self) {
        // SAFETY: dropped on the thread that owns the context, like every use.
        unsafe {
            let gl = &self.gl;
            for p in &self.programs {
                gl.delete_program(p.id);
            }
            gl.delete_buffer(self.vbo);
            gl.delete_buffer(self.ibo);
            if let Some(atlas) = self.atlas {
                gl.delete_texture(atlas);
            }
            if let Some(w) = &self.warm {
                gl.delete_framebuffer(w.framebuffer);
                gl.delete_texture(w.target);
            }
        }
    }
}

/// Linear filtering, clamped edges, no mipmaps: pictures come at the size they
/// are drawn.
unsafe fn texture_params(gl: &glow::Context) {
    // SAFETY: the caller holds the context current with a texture bound.
    unsafe {
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    }
}

/// Points the attributes at the vertex buffer from byte `base` on.
unsafe fn set_attributes(gl: &glow::Context, base: usize) {
    let stride = std::mem::size_of::<Vertex>() as i32;
    let base = base as i32;
    // SAFETY: the caller holds the context current with the vertex buffer bound.
    unsafe {
        gl.vertex_attrib_pointer_f32(ATTR_POS, 2, glow::FLOAT, false, stride, base);
        gl.vertex_attrib_pointer_f32(ATTR_UV, 2, glow::FLOAT, false, stride, base + 8);
        gl.vertex_attrib_pointer_f32(ATTR_MASK, 2, glow::FLOAT, false, stride, base + 16);
        gl.vertex_attrib_pointer_f32(ATTR_COLOR, 4, glow::UNSIGNED_BYTE, true, stride, base + 24);
    }
}

/// The shading language the context runs the shaders in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Glsl {
    /// GLES 2: GLSL ES 1.00, the TV's.
    Es,
    /// Desktop OpenGL 2.1: GLSL 1.20.
    Legacy,
    /// A desktop core profile (3.2 and up), all macOS offers: GLSL 1.50.
    Core,
}

impl Glsl {
    fn of(gl: &glow::Context) -> Glsl {
        let version = gl.version();
        if version.is_embedded {
            Glsl::Es
        } else if (version.major, version.minor) >= (3, 2) {
            Glsl::Core
        } else {
            Glsl::Legacy
        }
    }

    /// What goes before the vertex shader and the fragment shader: the
    /// precision words defined away on desktop GL, and on a core profile
    /// GLSL ES 1.00's words put as 1.50 has them.
    fn preludes(self) -> (String, String) {
        const NO_PRECISION: &str = "#define lowp\n#define mediump\n#define highp\n";
        match self {
            Glsl::Es => ("#version 100\n".into(), "#version 100\n".into()),
            Glsl::Legacy => {
                let p = format!("#version 120\n{NO_PRECISION}");
                (p.clone(), p)
            }
            Glsl::Core => (
                format!("#version 150\n{NO_PRECISION}#define attribute in\n#define varying out\n"),
                format!(
                    "#version 150\n{NO_PRECISION}#define varying in\n#define texture2D texture\n\
                     #define gl_FragColor frag_color\nout vec4 frag_color;\n"
                ),
            ),
        }
    }

    /// The glyph atlas's texture format: alpha alone, or red where a core
    /// profile has no alpha-only texture (texture swizzles would need 3.3).
    fn coverage_format(self) -> (u32, u32) {
        match self {
            Glsl::Core => (glow::R8, glow::RED),
            _ => (glow::ALPHA, glow::ALPHA),
        }
    }

    /// The atlas's channel that holds the coverage, which the shaders name
    /// `COVERAGE`.
    fn coverage_channel(self) -> &'static str {
        if self == Glsl::Core { "r" } else { "a" }
    }
}

/// Compiles one program: the shared vertex shader and a fragment body, in
/// the context's [`Glsl`].
unsafe fn program(gl: &glow::Context, glsl: Glsl, fragment_main: &str) -> Result<Program, GfxError> {
    let (vertex_prelude, fragment_prelude) = glsl.preludes();
    let vertex = format!("{vertex_prelude}{VERTEX_SHADER}");
    let fragment_main = fragment_main.replace("COVERAGE", glsl.coverage_channel());
    let fragment = format!("{fragment_prelude}{FRAGMENT_HEADER}{fragment_main}\n");
    // SAFETY: the caller holds the context current.
    unsafe {
        let program = gl.create_program().map_err(GfxError)?;
        let mut shaders = Vec::new();
        for (kind, source) in [(glow::VERTEX_SHADER, &vertex), (glow::FRAGMENT_SHADER, &fragment)] {
            let shader = gl.create_shader(kind).map_err(GfxError)?;
            gl.shader_source(shader, source);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(GfxError(format!("shader: {}", gl.get_shader_info_log(shader))));
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        for (loc, name) in [(ATTR_POS, "a_pos"), (ATTR_UV, "a_uv"), (ATTR_MASK, "a_mask"), (ATTR_COLOR, "a_color")] {
            gl.bind_attrib_location(program, loc, name);
        }
        gl.link_program(program);
        for shader in shaders {
            gl.detach_shader(program, shader);
            gl.delete_shader(shader);
        }
        if !gl.get_program_link_status(program) {
            return Err(GfxError(format!("program: {}", gl.get_program_info_log(program))));
        }
        gl.use_program(Some(program));
        if let Some(t) = gl.get_uniform_location(program, "u_tex") {
            gl.uniform_1_i32(Some(&t), 0);
        }
        if let Some(a) = gl.get_uniform_location(program, "u_atlas") {
            gl.uniform_1_i32(Some(&a), 1);
        }
        let view = gl.get_uniform_location(program, "u_view");
        Ok(Program { id: program, view })
    }
}

/// The warm-up target, if the driver makes one.
unsafe fn make_warm(gl: &glow::Context) -> Option<Warm> {
    // SAFETY: the caller holds the context current.
    unsafe {
        let target = gl.create_texture().ok()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(target));
        texture_params(gl);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA as i32,
            4,
            4,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        let framebuffer = gl.create_framebuffer().ok()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(target), 0);
        let complete = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.bind_texture(glow::TEXTURE_2D, None);
        if complete {
            Some(Warm { framebuffer, target })
        } else {
            gl.delete_framebuffer(framebuffer);
            gl.delete_texture(target);
            None
        }
    }
}
