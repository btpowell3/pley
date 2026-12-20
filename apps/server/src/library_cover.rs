//! Covers for libraries, as Jellyfin's apps show them: a wide picture
//! (16:9), the one an administrator uploads, or, without one, one Pley draws:
//! the posters of a few of the library's titles, whole, in a row over a
//! blurred backdrop. An uploaded cover is a blob ([`crate::store`]); drawn
//! ones are kept in `cache/library-covers`, named by what they're drawn from,
//! so two people who see the same titles share one, and a new title draws a
//! new one.

use std::collections::HashMap;
use std::path::PathBuf;

use axum::body::Bytes;
use image::imageops::{self, FilterType};
use image::{DynamicImage, GenericImageView, Rgb, RgbImage};

use crate::auth::AuthUser;
use crate::catalog::{ME_CTE, VISIBLE, VISIBLE_ITEMS};
use crate::error::{ApiResult, AppError};
use crate::library::{LibraryRow, get_library};
use crate::state::AppState;

/// A cover's size: wide, as Jellyfin's apps draw a library (it is the
/// library's Primary image there).
pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;

/// The titles a drawn cover shows at most: their posters side by side.
pub const TITLES: usize = 4;

/// A drawn cover's own version: a change to how covers are drawn draws them
/// again (as [`crate::collection_art`] does for collections).
const DRAWING: &[u8] = b"library cover 3\0";

/// The height of the row of posters, when they fit across at that height.
const ROW_HEIGHT: f32 = 700.0;
/// The space between two posters, and the least left at the sides.
const GAP: f32 = 56.0;
const MARGIN: f32 = 130.0;
/// The shapes (width to height) a poster is drawn in: its own, within these,
/// so a film's poster and an album's square both show whole, and a picture of
/// an odd shape (a banner taken for a poster) doesn't take the row.
const NARROWEST: f32 = 0.6;
const WIDEST: f32 = 1.0;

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

/// The cover's background: `picture` filling it, blurred until only its
/// colors and light are left, and darkened, more towards the edges, so the
/// posters stand out on it whatever it shows.
fn background(picture: &DynamicImage) -> RgbImage {
    // Blurred small and scaled up: the same softness, a fraction of the work.
    let small = cover(picture, WIDTH / 8, HEIGHT / 8, FilterType::Triangle);
    let soft = imageops::resize(&imageops::blur(&small, 9.0), WIDTH, HEIGHT, FilterType::CatmullRom);
    let (cx, cy) = (WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0);
    RgbImage::from_fn(WIDTH, HEIGHT, |x, y| {
        let (dx, dy) = ((x as f32 - cx) / cx, (y as f32 - cy) / cy);
        let light = 0.58 - 0.2 * (dx * dx + dy * dy).min(2.0) / 2.0;
        Rgb(soft.get_pixel(x, y).0.map(|c| (f32::from(c) * light) as u8))
    })
}

/// A rectangle with round corners, in the cover's pixels.
#[derive(Clone, Copy)]
struct Frame {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radius: f32,
}

impl Frame {
    /// How far outside the frame a point is, in pixels; negative inside it.
    fn outside(&self, px: f32, py: f32) -> f32 {
        let qx = (px - (self.x + self.width / 2.0)).abs() - (self.width / 2.0 - self.radius);
        let qy = (py - (self.y + self.height / 2.0)).abs() - (self.height / 2.0 - self.radius);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - self.radius
    }
}

/// Where the posters go: side by side at one height, each as wide as its own
/// shape makes it ([`NARROWEST`] to [`WIDEST`]), the row in the middle;
/// smaller when they wouldn't fit across.
fn frames(posters: &[DynamicImage]) -> Vec<Frame> {
    let shapes: Vec<f32> =
        posters.iter().map(|p| (p.width() as f32 / p.height().max(1) as f32).clamp(NARROWEST, WIDEST)).collect();
    let gaps = GAP * shapes.len().saturating_sub(1) as f32;
    let room = WIDTH as f32 - 2.0 * MARGIN - gaps;
    let height = ROW_HEIGHT.min(room / shapes.iter().sum::<f32>().max(NARROWEST)).floor();
    let widths: Vec<f32> = shapes.iter().map(|shape| (height * shape).round()).collect();
    let mut x = ((WIDTH as f32 - widths.iter().sum::<f32>() - gaps) / 2.0).round();
    let y = ((HEIGHT as f32 - height) / 2.0).round();
    let mut out = Vec::with_capacity(widths.len());
    for width in widths {
        out.push(Frame { x, y, width, height, radius: (height * 0.022).round() });
        x += width + GAP;
    }
    out
}

/// Draws `poster` in `frame` on `canvas`: its shadow under it, the poster
/// with round corners, and a faint light edge that keeps a dark poster apart
/// from a dark background.
fn place(canvas: &mut RgbImage, poster: &DynamicImage, frame: Frame) {
    const SHADOW: f32 = 70.0;
    const DROP: f32 = 22.0;
    let (width, height) = (frame.width as u32, frame.height as u32);
    let picture = cover(poster, width, height, FilterType::Lanczos3);
    let fallen = Frame { y: frame.y + DROP, ..frame };
    let (left, top) = ((frame.x - SHADOW).max(0.0) as u32, (frame.y - SHADOW).max(0.0) as u32);
    let right = ((frame.x + frame.width + SHADOW) as u32).min(WIDTH);
    let bottom = ((frame.y + frame.height + SHADOW + DROP) as u32).min(HEIGHT);
    for y in top..bottom {
        for x in left..right {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let pixel = canvas.get_pixel_mut(x, y);
            // The shadow: darkest under the poster, gone SHADOW pixels out.
            let shade = (1.0 - fallen.outside(px, py).max(0.0) / SHADOW).clamp(0.0, 1.0);
            let mut color = pixel.0.map(|c| f32::from(c) * (1.0 - 0.6 * shade * shade));
            let out = frame.outside(px, py);
            // Half a pixel either side of the edge is partly covered.
            let covered = (0.5 - out).clamp(0.0, 1.0);
            if covered > 0.0 {
                let (ix, iy) = ((px - frame.x) as u32, (py - frame.y) as u32);
                let mut inside = picture.get_pixel(ix.min(width - 1), iy.min(height - 1)).0.map(f32::from);
                if out > -2.0 {
                    inside = inside.map(|c| c + (255.0 - c) * 0.14);
                }
                color = std::array::from_fn(|i| color[i] + (inside[i] - color[i]) * covered);
            }
            pixel.0 = color.map(|c| c as u8);
        }
    }
}

/// A library's cover: `posters` (its first titles', up to [`TITLES`]), each
/// whole, side by side ([`frames`]) over `backdrop` blurred and darkened;
/// without a backdrop, over the first poster treated the same way. `None`
/// without a poster: there is nothing to draw.
pub fn draw(posters: &[DynamicImage], backdrop: Option<&DynamicImage>) -> Option<RgbImage> {
    let posters = &posters[..posters.len().min(TITLES)];
    let mut canvas = background(backdrop.unwrap_or(posters.first()?));
    for (poster, frame) in posters.iter().zip(frames(posters)) {
        place(&mut canvas, poster, frame);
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

/// The titles the covers of `libraries` are drawn from for user `user_id`:
/// in each, the best rated of those they may see that have a poster (an
/// audiobook's is read from its files when first asked for), up to
/// [`TITLES`]. One query for them all, each library's titles read from the
/// top of its index by rating.
async fn titles(state: &AppState, user_id: i64, libraries: &[&LibraryRow]) -> sqlx::Result<Vec<Title>> {
    if libraries.is_empty() {
        return Ok(Vec::new());
    }
    // Ids are numbers and kinds Pley's own words: nothing of a request's.
    let wanted: Vec<String> =
        libraries.iter().map(|lib| format!("({}, '{}')", lib.id, lib.kind().top_level_kind())).collect();
    let sql = format!(
        "{ME_CTE}, wanted(library, kind) AS (VALUES {})
         SELECT t.library_id, t.id, t.updated_at, t.poster, t.backdrop
         FROM wanted w JOIN items t ON t.id IN (
             SELECT i.id FROM {VISIBLE_ITEMS}
             WHERE i.library_id = w.library AND i.kind = w.kind
               AND (i.poster IS NOT NULL OR i.kind = 'audiobook') AND {VISIBLE}
             ORDER BY i.rating DESC, i.id DESC LIMIT {TITLES})
         ORDER BY t.library_id, t.rating DESC, t.id DESC",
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

/// The cover's picture, a file to serve: the uploaded one, or the drawn one,
/// drawn now unless it's in the cache. `None` when none of its titles'
/// posters can be read: nothing is drawn, and nothing kept.
pub async fn file(state: &AppState, cover: &Cover) -> ApiResult<Option<PathBuf>> {
    let titles = match &cover.from {
        From::Uploaded(path) => return Ok(Some(path.clone())),
        From::Titles(titles) => titles,
    };
    let dir = state.config.cache_dir().join("library-covers");
    let path = dir.join(format!("{}.jpg", cover.version));
    if path.is_file() {
        return Ok(Some(path));
    }
    let mut posters = Vec::with_capacity(titles.len());
    let mut backdrop = None;
    for title in titles {
        if let Ok(poster) = crate::api::items::resolve_artwork(state, title.id, "poster").await {
            posters.push(poster);
        }
        // The best rated title's that has one.
        if backdrop.is_none() && title.backdrop.is_some() {
            backdrop = crate::api::items::resolve_artwork(state, title.id, "backdrop").await.ok();
        }
    }
    let _drawing = crate::images::UPLOAD_DECODES.acquire().await.map_err(|e| AppError::Internal(e.into()))?;
    let (target, version) = (path.clone(), cover.version.clone());
    let drew = tokio::task::spawn_blocking(move || -> anyhow::Result<bool> {
        let read = |path: &PathBuf| crate::images::decode(&std::fs::read(path).ok()?).ok();
        let pictures: Vec<DynamicImage> = posters.iter().filter_map(read).collect();
        let Some(picture) = draw(&pictures, backdrop.as_ref().and_then(read).as_ref()) else { return Ok(false) };
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88).encode_image(&picture)?;
        std::fs::create_dir_all(&dir)?;
        // Written aside and moved in place, so a request at the same time
        // never reads half a picture; aside under a name of its own, as two
        // requests may draw the same cover at once.
        static DRAWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let draw = DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let partial = dir.join(format!("{version}.{}.{draw}.part", std::process::id()));
        std::fs::write(&partial, jpeg)?;
        std::fs::rename(&partial, &target)?;
        Ok(true)
    })
    .await
    .map_err(|e| AppError::Internal(e.into()))?
    .map_err(AppError::Internal)?;
    Ok(drew.then_some(path))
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

    const COLORS: [[u8; 3]; 5] = [[230, 30, 30], [30, 200, 30], [30, 30, 230], [220, 200, 30], [200, 30, 200]];

    #[test]
    fn a_cover_is_wide_and_shows_each_poster_whole() {
        for count in 1..=TITLES {
            let posters: Vec<DynamicImage> = COLORS[..count].iter().map(|c| poster(*c)).collect();
            let picture = draw(&posters, None).unwrap();
            assert_eq!(picture.dimensions(), (WIDTH, HEIGHT), "16:9");
            let frames = frames(&posters);
            assert_eq!(frames.len(), count);
            for (frame, color) in frames.iter().zip(COLORS) {
                assert!(frame.x >= MARGIN - 1.0 && frame.x + frame.width <= WIDTH as f32 - MARGIN + 1.0, "{count}");
                assert!((frame.width / frame.height - 2.0 / 3.0).abs() < 0.01, "a poster keeps its shape");
                let at = |part: f32| {
                    picture.get_pixel((frame.x + frame.width / 2.0) as u32, (frame.y + frame.height * part) as u32).0
                };
                assert!(near(at(0.5), color), "{count}: {:?}", at(0.5));
                // Its top and its bottom are there: nothing of it is cut off.
                assert!(near(at(0.03), [255, 255, 255]) && near(at(0.97), [0, 0, 0]), "{count}");
            }
            // In their order, from the left, and the same on both sides.
            assert!(frames.windows(2).all(|pair| pair[0].x + pair[0].width < pair[1].x));
            let (first, last) = (frames[0], frames[count - 1]);
            assert!((first.x - (WIDTH as f32 - last.x - last.width)).abs() <= 2.0, "{count}: centered");
            // Beside the posters, the background: dark, never a poster's color.
            let corner = picture.get_pixel(20, 20).0;
            assert!(corner.iter().all(|c| *c < 170), "{corner:?}");
        }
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
        assert_eq!(frames[2].width, (frames[2].height * NARROWEST).round());
        assert!(draw(&[album, banner, sliver], None).is_some());
    }

    #[test]
    fn the_background_is_the_backdrop_and_without_one_the_first_poster() {
        let posters = [poster([230, 30, 30])];
        let backdrop = DynamicImage::ImageRgb8(RgbImage::from_pixel(1280, 720, Rgb([30, 30, 230])));
        let with = draw(&posters, Some(&backdrop)).unwrap();
        let [r, _, b] = with.get_pixel(60, HEIGHT / 2).0;
        assert!(b > 60 && r < 40, "the backdrop's color, darkened: {r} {b}");
        let without = draw(&posters, None).unwrap();
        let [r, _, b] = without.get_pixel(60, HEIGHT / 2).0;
        assert!(r > 60 && b < 40, "the poster's color, darkened: {r} {b}");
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
    /// their backdrop.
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
            }
        }
    }
}
