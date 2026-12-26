//! The renderer: builds a frame's quads, keeps the atlas and the pictures'
//! textures current on the GPU within a budget, and has the [`Gpu`] draw.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pley_base::{Color, DisplayList, ImageId, RgbaImage};

use crate::atlas::{self, Atlas};
use crate::frame::{Builder, Inputs, Mesh, Paint, TexRef, Textures};
use crate::glyphs::GlyphSource;
use crate::gpu::{Draw, Fill, GfxError, Gpu, Texture};
use crate::images::ImageCache;
use crate::images::decode::premultiply;

/// A made picture not drawn for this many frames loses its texture.
const RAW_KEEP_FRAMES: u64 = 3;

/// What a frame cost and what it left to do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    pub quads: usize,
    pub draw_calls: usize,
    /// Pictures uploaded during this frame and their bytes.
    pub uploads: usize,
    pub upload_bytes: usize,
    /// Times the atlas filled up mid-frame and was emptied.
    pub atlas_resets: usize,
    /// CPU time in [`Renderer::render`]: building the quads, then the GPU's calls.
    pub build: Duration,
    pub submit: Duration,
    /// Draw another frame soon: pictures wait to upload, or became ready after
    /// this frame's display list was made.
    pub more: bool,
}

/// A made picture's texture.
struct RawTexture {
    texture: Texture,
    width: u32,
    height: u32,
    last_used: u64,
}

/// Draws display lists.
pub struct Renderer {
    gpu: Box<dyn Gpu>,
    glyphs: Arc<dyn GlyphSource>,
    atlas: Atlas,
    raws: HashMap<u64, RawTexture>,
    mesh: Mesh,
    /// The mesh's batches as the GPU draws them, kept for its memory.
    draws: Vec<Draw>,
    size: (u32, u32),
    scale: f32,
    frame: u64,
    /// Bytes uploaded in the frame `upload_frame`.
    uploaded: usize,
    upload_frame: u64,
    stats: FrameStats,
}

impl Renderer {
    /// A renderer drawing with `gpu` for a `size` surface at `scale` device
    /// pixels per dp, rasterising glyphs with `glyphs`.
    pub fn new(
        gpu: Box<dyn Gpu>,
        glyphs: Arc<dyn GlyphSource>,
        size: (u32, u32),
        scale: f32,
    ) -> Result<Renderer, GfxError> {
        Renderer::with_atlas(gpu, glyphs, size, scale, atlas::DEFAULT_SIDE)
    }

    /// As [`Renderer::new`] with an atlas page of `atlas_side` texels.
    pub fn with_atlas(
        mut gpu: Box<dyn Gpu>,
        glyphs: Arc<dyn GlyphSource>,
        size: (u32, u32),
        scale: f32,
        atlas_side: u32,
    ) -> Result<Renderer, GfxError> {
        let atlas = Atlas::new(atlas_side);
        gpu.make_atlas(atlas.side())?;
        let mut renderer = Renderer {
            gpu,
            glyphs,
            atlas,
            raws: HashMap::new(),
            mesh: Mesh::default(),
            draws: Vec::new(),
            size: (0, 0),
            scale,
            frame: 0,
            uploaded: 0,
            upload_frame: u64::MAX,
            stats: FrameStats::default(),
        };
        renderer.resize(size.0, size.1, scale);
        Ok(renderer)
    }

    /// The surface's new size in device pixels and device pixels per dp.
    pub fn resize(&mut self, width: u32, height: u32, scale: f32) {
        self.size = (width.max(1), height.max(1));
        self.scale = scale;
        self.gpu.resize(self.size.0, self.size.1);
    }

    /// Draws with `gpu` from now on, the one before being gone with everything on it.
    pub fn remake(&mut self, mut gpu: Box<dyn Gpu>, images: &mut ImageCache) -> Result<(), GfxError> {
        self.atlas.reset();
        gpu.make_atlas(self.atlas.side())?;
        gpu.resize(self.size.0, self.size.1);
        self.raws.clear();
        images.lost();
        self.gpu = gpu;
        Ok(())
    }

    /// Device pixels per dp.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Uploads decoded pictures within this frame's budget
    /// ([`ImageCacheConfig::upload_budget`](crate::ImageCacheConfig)), so those
    /// that make it can be drawn in the display list built next. Call it before
    /// building the frame's list; [`Renderer::render`] uploads what budget is
    /// left. Returns whether decoded pictures still wait.
    pub fn prepare(&mut self, images: &mut ImageCache) -> bool {
        images.pump();
        if self.upload_frame != self.frame {
            self.upload_frame = self.frame;
            self.uploaded = 0;
        }
        let budget = images.config().upload_budget;
        let mut uploaded = Vec::new();
        while let Some(bytes) = images.next_upload_bytes() {
            if self.uploaded > 0 && self.uploaded + bytes > budget {
                break;
            }
            let Some((req, picture)) = images.take_upload() else { break };
            let texture = self.gpu.make_texture(picture.width, picture.height, &picture.pixels);
            let Some(texture) = texture else {
                // Nor will it take the next one: those wait for another frame.
                images.refused(req);
                break;
            };
            images.install(req, texture, picture.width, picture.height);
            self.uploaded += bytes;
            self.stats.uploads += 1;
            self.stats.upload_bytes += bytes;
            uploaded.push(texture);
        }
        self.gpu.warm_up(&uploaded);
        for texture in images.evict() {
            self.gpu.delete_texture(texture);
        }
        images.has_uploads()
    }

    /// Draws `list` into the frame the platform presents next (call
    /// [`Renderer::prepare`] first to get this frame's uploads into the list).
    pub fn render(&mut self, list: &DisplayList, images: &mut ImageCache) -> FrameStats {
        let uploads_before = self.stats.uploads;
        let waiting = self.prepare(images);
        let late_uploads = self.stats.uploads > uploads_before;
        let start = Instant::now();
        let mut submit = Duration::ZERO;
        self.gpu.begin(premultiplied(list.clear));
        let mut builder = Builder::new(self.size.0, self.size.1, self.scale);
        let mut from = 0;
        let mut last_stop = usize::MAX;
        loop {
            self.mesh.clear();
            let result = {
                let mut textures = FrameTextures {
                    gpu: &mut *self.gpu,
                    images: &mut *images,
                    raws: &mut self.raws,
                    frame: self.frame,
                };
                let mut cx = Inputs { atlas: &mut self.atlas, glyphs: &*self.glyphs, textures: &mut textures };
                builder.run(&list.cmds, from, &mut self.mesh, &mut cx)
            };
            let t = Instant::now();
            self.draw_mesh(images);
            submit += t.elapsed();
            match result {
                Ok(()) => break,
                Err(stop) => {
                    // The atlas filled up: what was built is drawn; start the
                    // page afresh and go on from the command that stopped. A
                    // command that stops twice in a row gets what fits.
                    builder.lenient = stop == last_stop;
                    last_stop = stop;
                    from = stop;
                    self.atlas.reset();
                    self.stats.atlas_resets += 1;
                }
            }
        }
        self.end_frame(images);
        let mut stats = std::mem::take(&mut self.stats);
        stats.build = start.elapsed().saturating_sub(submit);
        stats.submit = submit;
        stats.more = waiting || late_uploads;
        stats
    }

    fn end_frame(&mut self, images: &mut ImageCache) {
        images.end_frame();
        let frame = self.frame;
        let gpu = &mut self.gpu;
        self.raws.retain(|_, r| {
            let keep = frame - r.last_used < RAW_KEEP_FRAMES;
            if !keep {
                gpu.delete_texture(r.texture);
            }
            keep
        });
        self.frame += 1;
    }

    /// Uploads the atlas's changed rows, then has the GPU draw the mesh: one
    /// draw a batch, but for a picture whose texture is gone.
    fn draw_mesh(&mut self, images: &mut ImageCache) {
        if self.mesh.batches.is_empty() {
            return;
        }
        for (from, to) in self.atlas.take_dirty() {
            self.gpu.write_atlas(self.atlas.side(), from, to, self.atlas.rows(from, to));
        }
        self.draws.clear();
        for batch in &self.mesh.batches {
            let mut texture = |t: TexRef| match t {
                TexRef::Image(id) => images.texture(id).map(|(texture, _, _)| texture),
                TexRef::Raw(key) => self.raws.get(&key).map(|r| r.texture),
            };
            let fill = match batch.paint {
                Paint::Atlas | Paint::Punch => Some(Fill::Coverage),
                Paint::Picture(t) => texture(t).map(Fill::Picture),
                Paint::PictureMasked(t) => texture(t).map(Fill::PictureMasked),
            };
            let Some(fill) = fill else { continue };
            let blend = batch.paint != Paint::Punch;
            self.draws.push(Draw { fill, blend, first: batch.first, quads: batch.quads });
        }
        self.stats.draw_calls += self.gpu.draw(&self.mesh.vertices, &self.draws);
        self.stats.quads += self.mesh.quads();
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        for r in self.raws.values() {
            self.gpu.delete_texture(r.texture);
        }
    }
}

/// Textures as the frame builder sees them: the cache's pictures and the
/// renderer's made ones, uploaded on first sight of their key.
struct FrameTextures<'a> {
    gpu: &'a mut dyn Gpu,
    images: &'a mut ImageCache,
    raws: &'a mut HashMap<u64, RawTexture>,
    frame: u64,
}

impl Textures for FrameTextures<'_> {
    fn image(&mut self, id: ImageId) -> Option<(u32, u32)> {
        self.images.texture(id).map(|(_, w, h)| (w, h))
    }

    fn raw(&mut self, key: u64, image: &RgbaImage) -> Option<(u32, u32)> {
        if let Some(r) = self.raws.get_mut(&key) {
            r.last_used = self.frame;
            return Some((r.width, r.height));
        }
        if image.width == 0 || image.height == 0 || image.pixels.len() != (image.width * image.height * 4) as usize {
            return None;
        }
        let mut pixels = image.pixels.clone();
        premultiply(&mut pixels);
        let texture = self.gpu.make_texture(image.width, image.height, &pixels)?;
        self.raws.insert(key, RawTexture { texture, width: image.width, height: image.height, last_used: self.frame });
        Some((image.width, image.height))
    }
}

fn premultiplied(c: Color) -> [f32; 4] {
    let a = c.a as f32 / 255.0;
    [c.r as f32 / 255.0 * a, c.g as f32 / 255.0 * a, c.b as f32 / 255.0 * a, a]
}
