//! Covers for libraries, as Jellyfin's apps and the compatibility APIs show
//! them: a wide picture (16:9), the one an administrator uploads, or, without
//! one, the posters of a few of the library's titles laid out across it. An
//! uploaded cover is a blob ([`crate::store`]); drawn ones are kept in
//! `cache/library-covers`, named by what they're drawn from, so a new title
//! draws a new one.

use std::path::PathBuf;

use image::imageops;
use image::{DynamicImage, GenericImageView, Rgb, RgbImage};

use crate::auth::AuthUser;
use crate::catalog::{ME_CTE, VISIBLE, VISIBLE_ITEMS};
use crate::db::Db;
use crate::error::{ApiResult, AppError};
use crate::library::{LibraryRow, get_library};
use crate::state::AppState;

/// A cover's size: wide, as a library's picture is on a TV and in Jellyfin's
/// apps (it is the library's Primary image there).
pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;

/// The posters a drawn cover shows: three, as a row along the wide picture.
pub const POSTERS: usize = 3;

/// Titles a drawn cover may take its posters from: a few more than it shows,
/// for titles whose poster can't be read.
const CANDIDATES: usize = 8;

/// A drawn cover's own version: a change to how covers are drawn draws them
/// again (as [`crate::collection_art`] does for collections).
const DRAWING: &[u8] = b"library cover 2\0";

/// A drawn cover's background, where fewer posters than it takes fill it.
const BACKGROUND: [u8; 3] = [11, 13, 18];

/// `picture` scaled to cover `width` × `height`, its middle kept. Cut to the
/// cell's shape first and scaled after, so a picture of an odd shape (a
/// poster 1 px wide) never grows past the cell.
fn cover(picture: &DynamicImage, width: u32, height: u32) -> RgbImage {
    let (w, h) = picture.dimensions();
    let (wide, tall) = (u64::from(w) * u64::from(height), u64::from(h) * u64::from(width));
    let (cw, ch) = if wide > tall {
        // Wider than the cell: its full height, the middle of its width.
        ((u64::from(h) * u64::from(width)).div_ceil(u64::from(height)) as u32, h)
    } else {
        (w, (u64::from(w) * u64::from(height)).div_ceil(u64::from(width)) as u32)
    };
    let (cw, ch) = (cw.clamp(1, w), ch.clamp(1, h));
    picture
        .crop_imm((w - cw) / 2, (h - ch) / 2, cw, ch)
        .resize_exact(width, height, image::imageops::FilterType::Triangle)
        .to_rgb8()
}

/// Where each of `count` posters goes (x, y, width, height) in the wide
/// picture, none twice: one fills it; two side by side; three, a column of
/// two on one side and one tall on the other.
fn cells(count: usize) -> Vec<(u32, u32, u32, u32)> {
    const GAP: u32 = 4;
    let (half, tall) = ((WIDTH - GAP) / 2, (HEIGHT - GAP) / 2);
    let (right, lower) = (half + GAP, tall + GAP);
    match count {
        0 => Vec::new(),
        1 => vec![(0, 0, WIDTH, HEIGHT)],
        2 => vec![(0, 0, half, HEIGHT), (right, 0, half, HEIGHT)],
        _ => vec![(0, 0, half, tall), (0, lower, half, tall), (right, 0, half, HEIGHT)],
    }
}

/// A library's cover: `posters` (the first up to three of its titles'), laid
/// out by how many there are ([`cells`]). A poster is cropped to its cell, so
/// a portrait poster in a wide cell keeps its middle, and never stretched.
pub fn draw(posters: &[DynamicImage]) -> RgbImage {
    let mut canvas = RgbImage::from_pixel(WIDTH, HEIGHT, Rgb(BACKGROUND));
    for (poster, (x, y, w, h)) in posters.iter().zip(cells(posters.len())) {
        imageops::replace(&mut canvas, &cover(poster, w, h), i64::from(x), i64::from(y));
    }
    canvas
}

/// The titles of library `library_id` a cover may be drawn from, for the
/// user `user_id`: those they may see, best rated first. Each with when it
/// last changed, which is what the cover's version reads.
async fn candidates(db: &Db, user_id: i64, library_id: i64, kind: &str) -> sqlx::Result<Vec<(i64, i64)>> {
    let sql = format!(
        "{ME_CTE} SELECT i.id, i.updated_at FROM {VISIBLE_ITEMS}
         WHERE {VISIBLE} AND i.library_id = ? AND i.kind = ?
         ORDER BY COALESCE(i.rating, 0) DESC, i.sort_title, i.id LIMIT {CANDIDATES}"
    );
    sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
        .bind(user_id)
        .bind(library_id)
        .bind(kind)
        .fetch_all(&db.read)
        .await
}

/// The version of `lib`'s cover as `user` sees it: `None` when there is none
/// to show (nothing uploaded, and no title to draw from). It changes with
/// what the cover shows, so a cover that changes gets a new address, and a
/// user who may see fewer titles never gets another's from a cache.
pub async fn version_of(db: &Db, user: &AuthUser, lib: &LibraryRow) -> sqlx::Result<Option<String>> {
    let candidates = candidates(db, user.id, lib.id, lib.kind().top_level_kind()).await?;
    Ok(cover_version(lib.custom_cover.as_deref(), &candidates, user.id))
}

/// The version [`version_of`] makes of a cover: its uploaded picture, or the
/// titles drawn from, and who is looking.
fn cover_version(custom: Option<&str>, candidates: &[(i64, i64)], user_id: i64) -> Option<String> {
    use sha2::{Digest, Sha256};
    if custom.is_none() && candidates.is_empty() {
        return None;
    }
    let mut hash = Sha256::new();
    hash.update(DRAWING);
    match custom {
        // An uploaded cover is the same whatever the library holds.
        Some(reference) => hash.update(format!("uploaded\0{reference}\0")),
        None => {
            hash.update(format!("drawn\0{user_id}\0"));
            for (id, updated) in candidates {
                hash.update(format!("{id}.{updated}\0"));
            }
        }
    }
    Some(hash.finalize().iter().take(6).map(|b| format!("{b:02x}")).collect())
}

/// The cover of library `id` for `user`: the file to serve, and whether Pley
/// drew it. `None`: no such library, not one they may open, or no cover.
pub async fn shown(state: &AppState, user: &AuthUser, id: i64) -> ApiResult<Option<(PathBuf, bool)>> {
    if !crate::access::can_open_library(&state.db, user, id).await? {
        return Ok(None);
    }
    let Some(lib) = get_library(&state.db, id).await? else { return Ok(None) };
    if let Some(reference) = &lib.custom_cover
        && let Some(path) = state.store.path(reference).filter(|p| p.is_file())
    {
        return Ok(Some((path, false)));
    }
    let candidates = candidates(&state.db, user.id, lib.id, lib.kind().top_level_kind()).await?;
    let mut posters = Vec::with_capacity(POSTERS);
    for (item, _) in &candidates {
        if let Ok(path) = crate::api::items::resolve_artwork(state, *item, "poster").await {
            posters.push(path);
            if posters.len() == POSTERS {
                break;
            }
        }
    }
    if posters.is_empty() {
        return Ok(None);
    }
    let cover = cover_version(None, &candidates, user.id).unwrap_or_default();
    Ok(Some((drawn(state, posters, cover).await?, true)))
}

/// The picture drawn from `posters` (files), drawn now unless an earlier one
/// is in the cache. Kept as [`crate::collection_art`] keeps its posters.
async fn drawn(state: &AppState, posters: Vec<PathBuf>, version: String) -> ApiResult<PathBuf> {
    let dir = state.config.cache_dir().join("library-covers");
    let path = dir.join(format!("{version}.jpg"));
    if path.is_file() {
        return Ok(path);
    }
    let _drawing = crate::images::UPLOAD_DECODES.acquire().await.map_err(|e| AppError::Internal(e.into()))?;
    let target = path.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let pictures: Vec<DynamicImage> = posters
            .iter()
            .filter_map(|p| std::fs::read(p).ok())
            .filter_map(|bytes| crate::images::decode(&bytes).ok())
            .collect();
        let picture = draw(&pictures);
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
        Ok(())
    })
    .await
    .map_err(|e| AppError::Internal(e.into()))?
    .map_err(AppError::Internal)?;
    Ok(path)
}

/// Gives library `id` the cover at `blob` (an upload), or none (`None`): the
/// drawn one again.
pub async fn set_custom(db: &Db, id: i64, blob: Option<&str>) -> sqlx::Result<()> {
    sqlx::query("UPDATE libraries SET custom_cover = ? WHERE id = ?").bind(blob).bind(id).execute(&db.write).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};

    use super::*;

    fn solid(rgb: [u8; 3]) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_pixel(300, 450, Rgb(rgb)))
    }

    #[test]
    fn a_cover_is_wide_and_fewer_posters_fill_it() {
        let (red, green, blue) = (solid([250, 0, 0]), solid([0, 250, 0]), solid([0, 0, 250]));
        let one = draw(std::slice::from_ref(&red));
        assert_eq!(one.dimensions(), (WIDTH, HEIGHT), "16:9");
        assert_eq!((one.get_pixel(10, 10).0, one.get_pixel(WIDTH - 10, HEIGHT - 10).0), ([250, 0, 0], [250, 0, 0]));
        let two = draw(&[red.clone(), green.clone()]);
        assert_eq!((two.get_pixel(10, 1000).0, two.get_pixel(WIDTH - 10, 10).0), ([250, 0, 0], [0, 250, 0]), "halves");
        let three = draw(&[red, green, blue]);
        // A column of two on the left, one tall on the right.
        assert_eq!(three.get_pixel(100, 100).0, [250, 0, 0]);
        assert_eq!(three.get_pixel(100, 900).0, [0, 250, 0]);
        assert_eq!(three.get_pixel(WIDTH - 100, 500).0, [0, 0, 250]);
    }

    #[test]
    fn a_portrait_poster_keeps_its_middle_in_a_wide_cell() {
        // A poster with a red middle and blue edges: the middle stays, uncut.
        let mut poster = RgbImage::from_pixel(300, 450, Rgb([0, 0, 250]));
        for x in 100..200 {
            for y in 0..450 {
                poster.put_pixel(x, y, Rgb([250, 0, 0]));
            }
        }
        let one = draw(&[DynamicImage::ImageRgb8(poster)]);
        assert_eq!(one.get_pixel(WIDTH / 2, HEIGHT / 2).0, [250, 0, 0], "the middle kept");
        assert_eq!(one.dimensions(), (WIDTH, HEIGHT));
    }

    #[test]
    fn a_cover_has_a_version_only_when_it_has_something_to_show() {
        let none = cover_version(None, &[], 1);
        assert_eq!(none, None, "an empty library has no cover");
        let drawn = cover_version(None, &[(7, 100)], 1).unwrap();
        assert_eq!(drawn.len(), 12);
        assert_ne!(drawn, cover_version(None, &[(7, 101)], 1).unwrap(), "a title changed");
        assert_ne!(drawn, cover_version(None, &[(8, 100)], 1).unwrap(), "another title");
        assert_ne!(drawn, cover_version(None, &[(7, 100)], 2).unwrap(), "another viewer, who may see other titles");
        let uploaded = cover_version(Some("blob:a.jpg"), &[(7, 100)], 1).unwrap();
        assert_ne!(uploaded, drawn);
        assert_eq!(uploaded, cover_version(Some("blob:a.jpg"), &[(7, 100)], 2).unwrap(), "the same for everyone");
    }
}
