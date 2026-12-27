//! Covers for libraries, as Jellyfin's apps show them: a wide picture
//! (16:9), the one an administrator uploads, or, without one, one Pley draws:
//! the posters of a few of the library's titles, the best rated in front and
//! the others fanned out behind it, over a blurred backdrop. An uploaded
//! cover is a blob ([`crate::store`]); drawn ones are kept in
//! `cache/library-covers`, named by what they're drawn from, so two people
//! who see the same titles share one, and a new title draws a new one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use axum::body::Bytes;
use image::imageops::{self, FilterType};
use image::{DynamicImage, GenericImageView, Rgb, RgbImage};

use crate::auth::AuthUser;
use crate::catalog::{ME_CTE, VISIBLE, VISIBLE_ITEMS};
use crate::error::{ApiResult, AppError};
use crate::library::{LibraryKind, LibraryRow, get_library};
use crate::state::AppState;

/// A cover's size: wide, as Jellyfin's apps draw a library (it is the
/// library's Primary image there), and as large as the largest tile they
/// show it on: some load it whole whatever the tile's size, so it is no
/// larger.
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;

/// The titles a drawn cover shows at most: one in front, two to each side.
pub const TITLES: usize = 5;

/// A drawn cover's own version: a change to how covers are drawn draws them
/// again (as [`crate::collection_art`] does for collections).
const DRAWING: &[u8] = b"library cover 5\0";

/// The height of the poster in front, when the posters fit across at that
/// height: most of the cover's, so the posters still read on a small tile.
const FRONT_HEIGHT: f32 = 534.0;
/// How much smaller each poster is than the one in front of it, and how much
/// of its width that one hides.
const STEP: f32 = 0.86;
const OVERLAP: f32 = 0.22;
/// How much darker each poster is than the one in front of it.
const SHADE: f32 = 0.1;
/// The space between two posters that share the front (an even number of
/// them), and the least left at the cover's sides.
const GAP: f32 = 30.0;
const MARGIN: f32 = 60.0;
/// The shapes (width to height) a poster is drawn in: its own, within these,
/// so a film's poster and an album's square both keep their shape, and a
/// picture of an odd shape (a banner taken for a poster) doesn't take the
/// row.
const NARROWEST: f32 = 0.6;
const WIDEST: f32 = 1.0;

/// The background is worked out at an eighth of the cover's size and scaled
/// up: the same softness, a fraction of the work.
const SMALL: (u32, u32) = (WIDTH / 8, HEIGHT / 8);

/// The longest side of a picture kept while a cover is drawn: over twice what
/// a poster is drawn at.
const LARGEST: u32 = 1280;

/// The picture at `path`, no larger than a cover needs it: a cover holds
/// several at once, and at their full size they could take hundreds of MB.
fn picture_at(path: &Path) -> Option<DynamicImage> {
    let picture = crate::images::decode(&crate::images::read(path)?).ok()?;
    let large = picture.width().max(picture.height()) > LARGEST;
    Some(if large { picture.thumbnail(LARGEST, LARGEST) } else { picture })
}

/// `picture` scaled to cover `width` × `height`, its middle kept. Cut to the
/// shape first and scaled after, so a picture of an odd shape (a poster 1 px
/// wide) never grows past it.
fn cover(picture: &DynamicImage, width: u32, height: u32, filter: FilterType) -> RgbImage {
    let (w, h) = picture.dimensions();
    let (wide, tall) = (u64::from(w) * u64::from(height), u64::from(h) * u64::from(width));
    let (cw, ch) = if wide > tall {
        // Wider than the shape: its full height, the middle of its width.
        ((u64::from(h) * u64::from(width)).div_ceil(u64::from(height)) as u32, h)
    } else {
        (w, (u64::from(w) * u64::from(height)).div_ceil(u64::from(width)) as u32)
    };
    let (cw, ch) = (cw.clamp(1, w), ch.clamp(1, h));
    picture.crop_imm((w - cw) / 2, (h - ch) / 2, cw, ch).resize_exact(width, height, filter).to_rgb8()
}

/// A rectangle with round corners, in the cover's pixels: where a poster
/// goes.
#[derive(Debug, Clone, Copy)]
struct Frame {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radius: f32,
    /// How many posters stand in front of it: 0 for the front.
    depth: u8,
}

impl Frame {
    /// How far outside the frame a point is, in pixels; negative inside it.
    fn outside(&self, px: f32, py: f32) -> f32 {
        let qx = (px - (self.x + self.width / 2.0)).abs() - (self.width / 2.0 - self.radius);
        let qy = (py - (self.y + self.height / 2.0)).abs() - (self.height / 2.0 - self.radius);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - self.radius
    }

    fn center(&self) -> f32 {
        self.x + self.width / 2.0
    }
}

/// Where the posters go, each one's frame: the first in the middle and in
/// front, the next to its right, the next to its left and so on outwards,
/// each smaller than the one before it ([`STEP`]) and partly behind it
/// ([`OVERLAP`]). An even number share the front, the first two side by
/// side. Each is as wide as its own shape makes it ([`NARROWEST`] to
/// [`WIDEST`]), and all are smaller when they wouldn't fit across.
fn frames(posters: &[DynamicImage]) -> Vec<Frame> {
    let shapes: Vec<f32> =
        posters.iter().map(|p| (p.width() as f32 / p.height().max(1) as f32).clamp(NARROWEST, WIDEST)).collect();
    let count = shapes.len();
    // The posters from the left: …, the third, the first, the second, ….
    let mut across = Vec::with_capacity(count);
    for poster in 0..count {
        if poster % 2 == 1 { across.push(poster) } else { across.insert(0, poster) }
    }
    let middle = count.saturating_sub(1) / 2;
    let depth = |place: usize| match place.checked_sub(middle) {
        // Right of the first: an even number's second is in front too.
        Some(right) if count.is_multiple_of(2) => right.saturating_sub(1),
        Some(right) => right,
        None => middle - place,
    };
    // Laid out from 0 at the full size, then scaled to fit and centered.
    let mut laid: Vec<(f32, f32, f32)> = Vec::with_capacity(count);
    for (place, poster) in across.iter().enumerate() {
        let height = FRONT_HEIGHT * STEP.powi(depth(place) as i32);
        let width = height * shapes[*poster];
        let x = match laid.last() {
            None => 0.0,
            Some((x, before, _)) if depth(place) == depth(place - 1) => x + before + GAP,
            // The one behind is hidden by a part of its own width.
            Some((x, before, _)) => {
                x + before - OVERLAP * if depth(place) > depth(place - 1) { width } else { *before }
            }
        };
        laid.push((x, width, height));
    }
    let across_all = laid.last().map_or(1.0, |(x, width, _)| x + width);
    let scale = ((WIDTH as f32 - 2.0 * MARGIN) / across_all).min(1.0);
    let left = (WIDTH as f32 - across_all * scale) / 2.0;
    let mut frames = vec![None; count];
    for (place, (x, width, height)) in laid.into_iter().enumerate() {
        let (width, height) = ((width * scale).round(), (height * scale).round());
        frames[across[place]] = Some(Frame {
            x: (left + x * scale).round(),
            y: ((HEIGHT as f32 - height) / 2.0).round(),
            width,
            height,
            radius: (height * 0.024).round(),
            depth: depth(place) as u8,
        });
    }
    frames.into_iter().flatten().collect()
}

/// What a cover without a backdrop takes its light from: each poster
/// stretched over the part of the cover it stands in, so that, blurred, each
/// glows in its own colors behind itself. [`SMALL`] in size.
fn glow(posters: &[DynamicImage], frames: &[Frame]) -> RgbImage {
    let (width, height) = SMALL;
    let scale = width as f32 / WIDTH as f32;
    let mut across: Vec<(&DynamicImage, f32)> =
        posters.iter().zip(frames).map(|(p, f)| (p, f.center() * scale)).collect();
    across.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut out = RgbImage::new(width, height);
    for (place, (poster, center)) in across.iter().enumerate() {
        // From halfway to the poster before it to halfway to the next.
        let from = if place == 0 { 0.0 } else { (across[place - 1].1 + center) / 2.0 };
        let to = across.get(place + 1).map_or(width as f32, |next| (center + next.1) / 2.0);
        let (from, to) = (from.round() as u32, (to.round() as u32).min(width));
        if from < to {
            imageops::replace(&mut out, &cover(poster, to - from, height, FilterType::Triangle), i64::from(from), 0);
        }
    }
    out
}

/// A pixel's grain, -1 to 1, the same at every drawing: it keeps the
/// background's slow gradients from showing as bands.
fn grain(x: u32, y: u32) -> f32 {
    let mut hash = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    hash ^= hash >> 15;
    hash = hash.wrapping_mul(0x2C1B_3C6D);
    hash ^= hash >> 12;
    let (a, b) = (hash & 0xFF, (hash >> 8) & 0xFF);
    (a as f32 - b as f32) / 255.0
}

/// The cover's background, from `light` (a blurred picture, [`SMALL`] in
/// size): its colors a little stronger, darkened, more towards the edges
/// and more where it is bright, so the posters stand out on it whatever it
/// shows, a white backdrop too.
fn background(light: &RgbImage) -> RgbImage {
    let soft = imageops::resize(light, WIDTH, HEIGHT, FilterType::CatmullRom);
    let (cx, cy) = (WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0);
    RgbImage::from_fn(WIDTH, HEIGHT, |x, y| {
        let (dx, dy) = ((x as f32 - cx) / cx, (y as f32 - cy) / cy);
        let color = soft.get_pixel(x, y).0.map(f32::from);
        let gray = 0.299 * color[0] + 0.587 * color[1] + 0.114 * color[2];
        let bright = gray / 255.0;
        let light = (0.6 - 0.3 * (dx * dx + dy * dy).min(2.0) / 2.0) * (1.0 - 0.45 * bright * bright);
        let grain = grain(x, y);
        Rgb(color.map(|c| ((gray + (c - gray) * 1.15) * light + grain).round().clamp(0.0, 255.0) as u8))
    })
}

/// Draws `poster` in `frame` on `canvas`: its shadow under it (on the
/// posters behind it too), the poster with round corners, darker the further
/// back it stands, and a faint light edge that keeps a dark poster apart
/// from a dark background.
fn place(canvas: &mut RgbImage, poster: &DynamicImage, frame: Frame) {
    let (shadow, drop) = (frame.height * 0.11, frame.height * 0.03);
    let (width, height) = (frame.width as u32, frame.height as u32);
    let picture = cover(poster, width, height, FilterType::Lanczos3);
    let shade = 1.0 - SHADE * f32::from(frame.depth);
    let fallen = Frame { y: frame.y + drop, ..frame };
    let (left, top) = ((frame.x - shadow).max(0.0) as u32, (frame.y - shadow).max(0.0) as u32);
    let right = ((frame.x + frame.width + shadow) as u32).min(WIDTH);
    let bottom = ((frame.y + frame.height + shadow + drop) as u32).min(HEIGHT);
    for y in top..bottom {
        for x in left..right {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let pixel = canvas.get_pixel_mut(x, y);
            // The shadow: darkest under the poster, gone `shadow` pixels out.
            let dark = (1.0 - fallen.outside(px, py).max(0.0) / shadow).clamp(0.0, 1.0);
            let mut color = pixel.0.map(|c| f32::from(c) * (1.0 - 0.62 * dark * dark));
            let out = frame.outside(px, py);
            // Half a pixel either side of the edge is partly covered.
            let covered = (0.5 - out).clamp(0.0, 1.0);
            if covered > 0.0 {
                let (ix, iy) = ((px - frame.x) as u32, (py - frame.y) as u32);
                let mut inside =
                    picture.get_pixel(ix.min(width - 1), iy.min(height - 1)).0.map(|c| f32::from(c) * shade);
                if out > -1.5 {
                    inside = inside.map(|c| c + (255.0 - c) * 0.16);
                }
                color = std::array::from_fn(|i| color[i] + (inside[i] - color[i]) * covered);
            }
            pixel.0 = color.map(|c| c.round() as u8);
        }
    }
}

/// A library's cover: `posters` (its first titles', up to [`TITLES`]), the
/// first in front and the others behind it to either side ([`frames`]), over
/// `backdrop` blurred and darkened; without a backdrop, over the posters'
/// own colors ([`glow`]). `None` without a poster: there is nothing to draw.
pub fn draw(posters: &[DynamicImage], backdrop: Option<&DynamicImage>) -> Option<RgbImage> {
    let posters = &posters[..posters.len().min(TITLES)];
    if posters.is_empty() {
        return None;
    }
    let frames = frames(posters);
    // A backdrop keeps its light and its large shapes; the posters' colors
    // run into one another.
    let light = match backdrop {
        Some(backdrop) => imageops::blur(&cover(backdrop, SMALL.0, SMALL.1, FilterType::Triangle), 4.0),
        None => imageops::blur(&glow(posters, &frames), 19.0),
    };
    let mut canvas = background(&light);
    // From the back to the front.
    let mut order: Vec<usize> = (0..posters.len()).collect();
    order.sort_by_key(|poster| std::cmp::Reverse(frames[*poster].depth));
    for poster in order {
        place(&mut canvas, &posters[poster], frames[poster]);
    }
    Some(canvas)
}

/// A title a cover is drawn from, with what its artwork is: a change to any
/// of it is another cover.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct Title {
    library_id: i64,
    id: i64,
    updated_at: i64,
    poster: Option<String>,
    backdrop: Option<String>,
}

/// A library's cover, as someone sees it.
#[derive(Debug, Clone)]
pub struct Cover {
    /// What it shows, in a few characters: the address and the tag it is
    /// listed with carry it, so a cover that changes is fetched again, and
    /// one that hasn't may be kept for good.
    pub version: String,
    from: From,
}

#[derive(Debug, Clone)]
enum From {
    /// The picture an administrator uploaded.
    Uploaded(PathBuf),
    /// Drawn from these titles, the first of those the viewer may see.
    Titles(Vec<Title>),
}

impl Cover {
    /// Whether it is an administrator's picture, not one Pley drew.
    pub fn uploaded(&self) -> bool {
        matches!(self.from, From::Uploaded(_))
    }
}

/// An uploaded cover's version: its picture's, the same for everyone.
fn uploaded_version(reference: &str) -> String {
    version(&[b"uploaded\0", reference.as_bytes()])
}

/// A drawn cover's version: how covers are drawn, and the titles it shows
/// with their artwork. Not who is looking: two people who see the same
/// titles see the same cover.
fn drawn_version(titles: &[Title]) -> String {
    let titles: Vec<String> = titles
        .iter()
        .map(|t| {
            let (poster, backdrop) = (t.poster.as_deref().unwrap_or_default(), t.backdrop.as_deref());
            format!("{}\0{}\0{poster}\0{}\0", t.id, t.updated_at, backdrop.unwrap_or_default())
        })
        .collect();
    let mut parts = vec![DRAWING];
    parts.extend(titles.iter().map(String::as_bytes));
    version(&parts)
}

fn version(parts: &[&[u8]]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hex::encode(&hash.finalize()[..8])
}

/// The kind of the titles a library's cover is drawn from: what the library
/// lists, but a music library's albums, not its artists. An album's cover is
/// in its files or beside them, while few artists have a picture.
fn drawn_kind(kind: LibraryKind) -> &'static str {
    match kind {
        LibraryKind::Music => "album",
        kind => kind.top_level_kind(),
    }
}

/// The titles the covers of `libraries` are drawn from for user `user_id`:
/// in each, the best rated of those they may see that have a poster, up to
/// [`TITLES`]. An album's or an audiobook's may still be in its files, read
/// when it is first asked for: those come after the ones that have theirs.
async fn titles(state: &AppState, user_id: i64, libraries: &[&LibraryRow]) -> sqlx::Result<Vec<Title>> {
    let (audio, video): (Vec<&LibraryRow>, Vec<&LibraryRow>) =
        libraries.iter().copied().partition(|lib| lib.kind().is_audio());
    let mut titles = first_titles(state, user_id, &video, "").await?;
    titles.extend(first_titles(state, user_id, &audio, "i.poster IS NULL, ").await?);
    Ok(titles)
}

/// [`titles`] of `libraries`, in one query for them all, ordered by `first`
/// before their rating. Without it, each library's titles are read from the
/// top of its index by rating.
async fn first_titles(
    state: &AppState,
    user_id: i64,
    libraries: &[&LibraryRow],
    first: &'static str,
) -> sqlx::Result<Vec<Title>> {
    if libraries.is_empty() {
        return Ok(Vec::new());
    }
    // Ids are numbers and kinds Pley's own words: nothing of a request's.
    let wanted: Vec<String> = libraries
        .iter()
        .map(|lib| {
            if lib.is_mixed() {
                format!("({}, 'movie'), ({}, 'show')", lib.id, lib.id)
            } else {
                format!("({}, '{}')", lib.id, drawn_kind(lib.kind()))
            }
        })
        .collect();
    let sql = format!(
        "{ME_CTE}, wanted(library, kind) AS (VALUES {})
         SELECT t.library_id, t.id, t.updated_at, t.poster, t.backdrop
         FROM wanted w JOIN items t ON t.id IN (
             SELECT i.id FROM {VISIBLE_ITEMS}
             WHERE i.library_id = w.library AND i.kind = w.kind
               AND (i.poster IS NOT NULL OR i.kind IN ('album', 'audiobook')) AND {VISIBLE}
             ORDER BY {first}i.rating DESC, i.id DESC LIMIT {TITLES})
         ORDER BY t.library_id, t.poster IS NULL, t.rating DESC, t.id DESC",
        wanted.join(", ")
    );
    sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str())).bind(user_id).fetch_all(&state.db.read).await
}

/// The covers of `libraries` (ones `user` may open) as `user` sees them, by
/// library; a library with no picture uploaded and no title to draw from has
/// none. An uploaded picture whose file is gone doesn't count: the library's
/// cover is drawn.
pub async fn covers(state: &AppState, user: &AuthUser, libraries: &[LibraryRow]) -> sqlx::Result<HashMap<i64, Cover>> {
    let mut covers = HashMap::with_capacity(libraries.len());
    let mut drawn = Vec::new();
    for lib in libraries {
        let uploaded = lib.custom_cover.as_deref().and_then(|reference| {
            let path = state.store.path(reference).filter(|p| p.is_file())?;
            Some(Cover { version: uploaded_version(reference), from: From::Uploaded(path) })
        });
        match uploaded {
            Some(cover) => {
                covers.insert(lib.id, cover);
            }
            None => drawn.push(lib),
        }
    }
    let mut by_library: HashMap<i64, Vec<Title>> = HashMap::new();
    for title in titles(state, user.id, &drawn).await? {
        by_library.entry(title.library_id).or_default().push(title);
    }
    for (library, titles) in by_library {
        covers.insert(library, Cover { version: drawn_version(&titles), from: From::Titles(titles) });
    }
    Ok(covers)
}

/// The cover of library `id` as `user` sees it. `None`: no such library, not
/// one they may open, or no cover.
pub async fn cover_of(state: &AppState, user: &AuthUser, id: i64) -> ApiResult<Option<Cover>> {
    if !crate::access::can_open_library(&state.db, user, id).await? {
        return Ok(None);
    }
    let Some(lib) = get_library(&state.db, id).await? else { return Ok(None) };
    Ok(covers(state, user, std::slice::from_ref(&lib)).await?.remove(&id))
}

/// A cover's picture, to serve.
pub struct Picture {
    pub path: PathBuf,
    /// Whether it shows all its version says. A drawn cover leaves out a
    /// title whose picture isn't there just now (its drive is away): it is
    /// never kept for good as the cover of that version.
    pub whole: bool,
}

/// What a drawn cover's file in the cache is named by: the pictures it is
/// drawn from, each as it is now, so a poster replaced by another of the same
/// name draws a new cover, and so does one that is back.
fn drawn_name(posters: &[PathBuf], backdrop: Option<&PathBuf>) -> String {
    let named = |path: &PathBuf| {
        let meta = std::fs::metadata(path).ok();
        let modified = meta.as_ref().and_then(|m| m.modified().ok());
        format!("{}\0{:?}\0{modified:?}\0", path.display(), meta.map(|m| m.len()))
    };
    let mut pictures: Vec<String> = posters.iter().map(named).collect();
    pictures.push(format!("backdrop\0{}", backdrop.map(named).unwrap_or_default()));
    let mut parts = vec![DRAWING];
    parts.extend(pictures.iter().map(String::as_bytes));
    version(&parts)
}

/// The cover's picture: the uploaded one, or the drawn one, drawn now unless
/// it's in the cache. `None` when none of its titles' posters can be read:
/// nothing is drawn, and nothing kept.
pub async fn picture(state: &AppState, cover: &Cover) -> ApiResult<Option<Picture>> {
    let titles = match &cover.from {
        From::Uploaded(path) => return Ok(Some(Picture { path: path.clone(), whole: true })),
        From::Titles(titles) => titles,
    };
    let mut whole = true;
    let mut posters = Vec::with_capacity(titles.len());
    let mut backdrop = None;
    for title in titles {
        match crate::api::items::resolve_artwork(state, title.id, "poster").await {
            Ok(poster) => posters.push(poster),
            Err(_) => whole = false,
        }
        // The best rated title's that has one.
        if backdrop.is_none() && title.backdrop.is_some() {
            backdrop = crate::api::items::resolve_artwork(state, title.id, "backdrop").await.ok();
            whole &= backdrop.is_some();
        }
    }
    let dir = state.config.cache_dir().join("library-covers");
    let name = drawn_name(&posters, backdrop.as_ref());
    let path = dir.join(format!("{name}.jpg"));
    if path.is_file() {
        return Ok(Some(Picture { path, whole }));
    }
    let _drawing = crate::images::UPLOAD_DECODES.acquire().await.map_err(|e| AppError::Internal(e.into()))?;
    let target = path.clone();
    let drew = tokio::task::spawn_blocking(move || -> anyhow::Result<bool> {
        let pictures: Vec<DynamicImage> = posters.iter().filter_map(|path| picture_at(path)).collect();
        let backdrop = backdrop.and_then(|path| picture_at(&path));
        let Some(picture) = draw(&pictures, backdrop.as_ref()) else { return Ok(false) };
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88).encode_image(&picture)?;
        std::fs::create_dir_all(&dir)?;
        // Written aside and moved in place, so a request at the same time
        // never reads half a picture; aside under a name of its own, as two
        // requests may draw the same cover at once.
        static DRAWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let draw = DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let partial = dir.join(format!("{name}.{}.{draw}.part", std::process::id()));
        std::fs::write(&partial, jpeg)?;
        std::fs::rename(&partial, &target)?;
        Ok(true)
    })
    .await
    .map_err(|e| AppError::Internal(e.into()))?
    .map_err(AppError::Internal)?;
    Ok(drew.then_some(Picture { path, whole }))
}

/// Stores an uploaded picture as a cover: cut to the cover's shape around its
/// middle and no larger than a cover, so what the administrator sees after
/// the upload is what every app gets. Re-encoded as JPEG, as other uploaded
/// pictures are ([`crate::api::editing::store_picture`]). Returns its
/// reference.
pub async fn store_upload(state: &AppState, body: Bytes) -> ApiResult<String> {
    if body.is_empty() || body.len() > crate::api::editing::UPLOAD_MAX_BYTES {
        return Err(AppError::bad_request("pictures must be smaller than 25 MB"));
    }
    let _decoding = crate::images::UPLOAD_DECODES.acquire().await.map_err(|e| AppError::Internal(e.into()))?;
    let jpeg = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, AppError> {
        let picture =
            crate::images::decode(&body).map_err(|_| AppError::bad_request("that file is not a supported picture"))?;
        // The widest 16:9 cut of it, up to a cover's size: a small picture
        // isn't blown up.
        let widest = u64::from(picture.width()).min(u64::from(picture.height()) * 16 / 9);
        let width = (widest.min(u64::from(WIDTH)) as u32).max(16);
        let cut = cover(&picture, width, (width * 9).div_ceil(16), FilterType::Lanczos3);
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92)
            .encode_image(&cut)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("encoding picture: {e}")))?;
        Ok(out)
    })
    .await
    .map_err(|e| AppError::Internal(e.into()))??;
    state.store.put(&jpeg, "jpg").await.map_err(|e| AppError::Internal(e.into()))
}

/// Gives library `id` the cover at `blob` (an upload), or none (`None`): the
/// drawn one again.
pub async fn set_custom(db: &crate::db::Db, id: i64, blob: Option<&str>) -> sqlx::Result<()> {
    sqlx::query("UPDATE libraries SET custom_cover = ? WHERE id = ?").bind(blob).bind(id).execute(&db.write).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A poster 300 × 450: `rgb`, with a white band along its top and a black
    /// one along its bottom, so a cut one shows.
    fn poster(rgb: [u8; 3]) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(300, 450, |_, y| match y {
            0..30 => Rgb([255, 255, 255]),
            420.. => Rgb([0, 0, 0]),
            _ => Rgb(rgb),
        }))
    }

    fn near(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 12)
    }

    const COLORS: [[u8; 3]; 6] =
        [[230, 30, 30], [30, 200, 30], [30, 30, 230], [220, 200, 30], [200, 30, 200], [30, 200, 200]];

    #[test]
    fn a_cover_is_wide_with_the_first_poster_whole_in_front_and_the_others_behind_it() {
        for count in 1..=TITLES {
            let posters: Vec<DynamicImage> = COLORS[..count].iter().map(|c| poster(*c)).collect();
            let picture = draw(&posters, None).unwrap();
            assert_eq!(picture.dimensions(), (WIDTH, HEIGHT), "16:9");
            let frames = frames(&posters);
            assert_eq!(frames.len(), count);
            assert_eq!(frames[0].depth, 0, "{count}: the first is in front");
            for (index, (frame, color)) in frames.iter().zip(COLORS).enumerate() {
                assert!(frame.x >= MARGIN - 1.0 && frame.x + frame.width <= WIDTH as f32 - MARGIN + 1.0, "{count}");
                assert!(frame.y >= 0.0 && frame.y + frame.height <= HEIGHT as f32, "{count}");
                assert!((frame.width / frame.height - 2.0 / 3.0).abs() < 0.01, "a poster keeps its shape");
                // Each shows where no other covers it: the front ones in their
                // middle, the others at their outer side.
                let x = match frame.depth {
                    0 => frame.center(),
                    _ if frame.center() < WIDTH as f32 / 2.0 => frame.x + frame.width * 0.2,
                    _ => frame.x + frame.width * 0.8,
                };
                let at = |part: f32| picture.get_pixel(x as u32, (frame.y + frame.height * part) as u32).0;
                let shade = |rgb: [u8; 3]| rgb.map(|c| (f32::from(c) * (1.0 - SHADE * f32::from(frame.depth))) as u8);
                assert!(near(at(0.5), shade(color)), "{count}, {index}: {:?}", at(0.5));
                // Its top and its bottom are there: its height isn't cut.
                let (white, black) = (near(at(0.03), shade([255, 255, 255])), near(at(0.97), [0, 0, 0]));
                assert!(white && black, "{count}, {index}");
            }
            // The front is the largest, and each one further out is smaller.
            assert!(frames.iter().all(|f| f.height <= frames[0].height));
            assert!(frames.iter().filter(|f| f.depth > 0).all(|f| f.height < frames[0].height));
            // The same on both sides.
            let left = frames.iter().map(|f| f.x).fold(f32::MAX, f32::min);
            let right = frames.iter().map(|f| f.x + f.width).fold(0.0, f32::max);
            assert!((left - (WIDTH as f32 - right)).abs() <= 2.0, "{count}: centered");
            // Beside the posters, the background: dark, never a poster's color.
            let corner = picture.get_pixel(20, 20).0;
            assert!(corner.iter().all(|c| *c < 170), "{corner:?}");
        }
    }

    #[test]
    fn the_posters_fan_out_from_the_first_to_either_side() {
        let posters: Vec<DynamicImage> = COLORS[..5].iter().map(|c| poster(*c)).collect();
        let frames = frames(&posters);
        // From the left: the fifth, the third, the first, the second, the fourth.
        let across: Vec<f32> = [4, 2, 0, 1, 3].map(|poster: usize| frames[poster].center()).to_vec();
        assert!(across.windows(2).all(|pair| pair[0] < pair[1]), "{across:?}");
        assert_eq!(frames.iter().map(|f| f.depth).collect::<Vec<_>>(), [0, 1, 1, 2, 2]);
        // Each is partly behind the one before it, never wholly.
        let (first, second, fourth) = (frames[0], frames[1], frames[3]);
        assert!(second.x < first.x + first.width && second.x + second.width * 0.5 > first.x + first.width);
        assert!(fourth.x < second.x + second.width && fourth.x + fourth.width * 0.5 > second.x + second.width);
        // An even number share the front, side by side.
        let frames = super::frames(&posters[..4]);
        assert_eq!(frames.iter().map(|f| f.depth).collect::<Vec<_>>(), [0, 0, 1, 1]);
        let gap = frames[1].x - (frames[0].x + frames[0].width);
        assert!((gap - GAP * frames[0].height / FRONT_HEIGHT).abs() <= 1.0, "{gap}");
    }

    #[test]
    fn a_cover_shows_no_more_posters_than_it_has_room_for() {
        let posters: Vec<DynamicImage> = COLORS.iter().map(|c| poster(*c)).collect();
        assert_eq!(draw(&posters, None), draw(&posters[..TITLES], None));
    }

    #[test]
    fn a_square_cover_stays_square_and_an_odd_shape_is_held_to_a_posters() {
        let album = DynamicImage::ImageRgb8(RgbImage::from_pixel(500, 500, Rgb([30, 200, 30])));
        let banner = DynamicImage::ImageRgb8(RgbImage::from_pixel(1000, 100, Rgb([30, 30, 230])));
        let sliver = DynamicImage::ImageRgb8(RgbImage::from_pixel(1, 900, Rgb([230, 30, 30])));
        let frames = frames(&[album.clone(), banner.clone(), sliver.clone()]);
        assert_eq!(frames[0].width, frames[0].height);
        assert_eq!(frames[1].width, frames[1].height, "no wider than a square");
        assert!((frames[2].width / frames[2].height - NARROWEST).abs() < 0.01);
        assert!(draw(&[album, banner, sliver], None).is_some());
        // Five squares are too wide for their full height: smaller, within the sides.
        let albums = vec![DynamicImage::ImageRgb8(RgbImage::from_pixel(500, 500, Rgb([30, 200, 30]))); TITLES];
        let frames = super::frames(&albums);
        assert!(frames[0].height < FRONT_HEIGHT);
        assert!(frames.iter().all(|f| f.x >= MARGIN - 1.0 && f.x + f.width <= WIDTH as f32 - MARGIN + 1.0));
    }

    #[test]
    fn the_background_is_the_backdrop_and_without_one_the_posters_own_colors() {
        let posters = [poster([230, 30, 30]), poster([30, 30, 230])];
        let backdrop = DynamicImage::ImageRgb8(RgbImage::from_pixel(1280, 720, Rgb([30, 200, 30])));
        let with = draw(&posters, Some(&backdrop)).unwrap();
        let [r, g, b] = with.get_pixel(60, HEIGHT / 2).0;
        assert!(g > 60 && r < 40 && b < 40, "the backdrop's color, darkened: {r} {g} {b}");
        // Each side takes its light from the poster that stands there.
        let without = draw(&posters, None).unwrap();
        let [r, _, b] = without.get_pixel(60, HEIGHT / 2).0;
        assert!(r > 60 && b < 40, "the first poster's color, darkened: {r} {b}");
        let [r, _, b] = without.get_pixel(WIDTH - 60, HEIGHT / 2).0;
        assert!(b > 60 && r < 40, "the second poster's color, darkened: {r} {b}");
    }

    #[test]
    fn a_bright_backdrop_is_still_a_dark_ground() {
        let white = DynamicImage::ImageRgb8(RgbImage::from_pixel(1280, 720, Rgb([255, 255, 255])));
        let picture = draw(&[poster([230, 30, 30])], Some(&white)).unwrap();
        for (x, y) in [(60, HEIGHT / 2), (WIDTH / 2, 30), (20, 20)] {
            assert!(picture.get_pixel(x, y).0.iter().all(|c| *c < 100), "{:?}", picture.get_pixel(x, y));
        }
    }

    #[test]
    fn a_large_picture_is_held_no_larger_than_a_cover_needs_it() {
        let dir = tempfile::tempdir().unwrap();
        let save = |name: &str, width: u32, height: u32| {
            let path = dir.path().join(name);
            RgbImage::from_pixel(width, height, Rgb([30, 200, 30])).save(&path).unwrap();
            picture_at(&path).unwrap().dimensions()
        };
        assert_eq!(save("large.png", 2000, 3000), (853, 1280), "its shape kept");
        assert_eq!(save("small.png", 200, 300), (200, 300));
        assert!(picture_at(&dir.path().join("gone.png")).is_none());
    }

    #[test]
    fn a_drawn_covers_file_is_named_by_its_pictures_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.jpg"), dir.path().join("b.jpg"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let both = drawn_name(&[a.clone(), b.clone()], None);
        assert_eq!(both, drawn_name(&[a.clone(), b.clone()], None));
        assert_ne!(both, drawn_name(std::slice::from_ref(&a), None), "one left out");
        assert_ne!(both, drawn_name(std::slice::from_ref(&a), Some(&b)), "a backdrop is no poster");
        std::fs::write(&b, "another").unwrap();
        assert_ne!(both, drawn_name(&[a, b], None), "replaced by one of the same name");
    }

    #[test]
    fn nothing_is_drawn_without_a_poster() {
        let backdrop = DynamicImage::ImageRgb8(RgbImage::from_pixel(1280, 720, Rgb([30, 30, 230])));
        assert!(draw(&[], None).is_none());
        assert!(draw(&[], Some(&backdrop)).is_none());
    }

    fn title(id: i64, updated_at: i64, poster: &str) -> Title {
        Title { library_id: 1, id, updated_at, poster: Some(poster.to_owned()), backdrop: None }
    }

    #[test]
    fn a_drawn_covers_version_is_what_it_shows() {
        let drawn = drawn_version(&[title(7, 100, "a.jpg"), title(8, 100, "b.jpg")]);
        assert_eq!(drawn.len(), 16);
        assert_eq!(drawn, drawn_version(&[title(7, 100, "a.jpg"), title(8, 100, "b.jpg")]), "the same for everyone");
        assert_ne!(drawn, drawn_version(&[title(7, 101, "a.jpg"), title(8, 100, "b.jpg")]), "a title changed");
        assert_ne!(drawn, drawn_version(&[title(7, 100, "c.jpg"), title(8, 100, "b.jpg")]), "another poster");
        assert_ne!(drawn, drawn_version(&[title(8, 100, "b.jpg"), title(7, 100, "a.jpg")]), "another order");
        assert_ne!(drawn, drawn_version(&[title(7, 100, "a.jpg")]), "a title fewer");
        let backdrop = Title { backdrop: Some("wide.jpg".into()), ..title(7, 100, "a.jpg") };
        assert_ne!(drawn, drawn_version(&[backdrop, title(8, 100, "b.jpg")]), "a backdrop");
        assert_ne!(uploaded_version("blob:a.jpg"), uploaded_version("blob:b.jpg"));
    }

    /// Draws covers from real artwork, to look at after a change to how they
    /// are drawn: `PLEY_COVER_ART` is a folder of `<name>-poster.jpg` files,
    /// some with a `<name>-fanart.jpg` beside them (as
    /// `scripts/store-library/art.mjs` makes them), and the covers of its
    /// first one, two, three… titles go to `PLEY_COVER_OUT`, with and without
    /// their backdrop, each at its full size and as small as a tile shows it.
    #[test]
    #[ignore = "draws the artwork in PLEY_COVER_ART into PLEY_COVER_OUT"]
    fn covers_of_real_artwork() {
        let (art, out) = (std::env::var("PLEY_COVER_ART").unwrap(), std::env::var("PLEY_COVER_OUT").unwrap());
        let mut names: Vec<String> = std::fs::read_dir(&art)
            .unwrap()
            .filter_map(|entry| entry.unwrap().file_name().to_str()?.strip_suffix("-poster.jpg").map(str::to_owned))
            .collect();
        names.sort();
        let read = |name: &str, kind: &str| {
            let bytes = std::fs::read(format!("{art}/{name}-{kind}.jpg")).ok()?;
            crate::images::decode(&bytes).ok()
        };
        let posters: Vec<DynamicImage> = names.iter().filter_map(|name| read(name, "poster")).collect();
        let backdrop = names.first().and_then(|name| read(name, "fanart"));
        std::fs::create_dir_all(&out).unwrap();
        for count in 1..=posters.len().min(TITLES + 1) {
            for (suffix, backdrop) in [("", backdrop.as_ref()), ("-no-backdrop", None)] {
                let picture = draw(&posters[..count], backdrop).unwrap();
                picture.save(format!("{out}/cover-{count}{suffix}.jpg")).unwrap();
                let small = imageops::resize(&picture, 400, 225, FilterType::Lanczos3);
                small.save(format!("{out}/cover-{count}{suffix}-small.jpg")).unwrap();
            }
        }
    }
}
