//! Artwork delivery: resizes images to a few width buckets (cached on disk so
//! each size is only computed once) and generates missing artwork on demand
//! through the transcoder (video frame grabs, embedded cover art).

use std::io::{BufRead, BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use dashmap::DashMap;
use fast_image_resize as fir;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageReader, ImageResult, Limits};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use crate::error::AppError;

/// Pictures come from users and the internet, and a small file can claim
/// huge dimensions: decoding stops at these limits instead of allocating.
const MAX_DIMENSION: u32 = 12_000;
const MAX_DECODE_BYTES: u64 = 256 * 1024 * 1024;

/// Uploaded pictures decoded at the same time (each can take a few hundred MB).
pub static UPLOAD_DECODES: Semaphore = Semaphore::const_new(2);

fn limited<R: BufRead + Seek>(mut reader: ImageReader<R>, dimension: u32, bytes: u64) -> ImageResult<DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(dimension);
    limits.max_image_height = Some(dimension);
    limits.max_alloc = Some(bytes);
    reader.limits(limits);
    reader.decode()
}

/// Decode a picture (any supported format) within the size limits.
pub fn decode(bytes: &[u8]) -> ImageResult<DynamicImage> {
    limited(ImageReader::new(Cursor::new(bytes)).with_guessed_format()?, MAX_DIMENSION, MAX_DECODE_BYTES)
}

/// Decode a profile picture, which ends up 256 pixels wide: anyone signed in
/// may upload one, so it may take a fraction of what artwork may.
pub fn decode_avatar(bytes: &[u8]) -> ImageResult<DynamicImage> {
    limited(ImageReader::new(Cursor::new(bytes)).with_guessed_format()?, 4096, 96 << 20)
}

/// The EXIF tag Kometa marks a poster with once it has drawn its overlay on
/// it (`"overlay"`): that poster is never taken for an original again.
const OVERLAY_TAG: u16 = 0x04BC;
const OVERLAY: &[u8] = b"overlay";

/// Whether a picture carries Kometa's overlay mark.
pub fn has_overlay_mark(bytes: &[u8]) -> bool {
    use image::ImageDecoder;
    let marks = |chunk: &[u8]| exif_text(chunk, OVERLAY_TAG).is_some_and(|text| text == OVERLAY);
    if image::guess_format(bytes).is_ok_and(|format| format == image::ImageFormat::WebP) {
        return webp_exif(bytes).is_some_and(marks);
    }
    let exif = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_decoder().ok())
        .and_then(|mut decoder| decoder.exif_metadata().ok().flatten());
    exif.is_some_and(|chunk| marks(&chunk))
}

/// The EXIF chunk of a WebP, as far as the file has it. The decoder reserves
/// the size the chunk says it has before it reads it, 4 GB at most, which a
/// few bytes can claim and which ends the server where the system refuses.
fn webp_exif(bytes: &[u8]) -> Option<&[u8]> {
    // Chunks follow `RIFF`, the file's size and `WEBP`: a name, a size, and
    // as many bytes, an odd count filled up with one more.
    let mut at: usize = 12;
    loop {
        let (name, size) = bytes.get(at..at.checked_add(8)?)?.split_at(4);
        let size = usize::try_from(u32::from_le_bytes(size.try_into().ok()?)).ok()?;
        let start = at + 8;
        let end = start.checked_add(size)?;
        if name == b"EXIF" {
            return bytes.get(start..end);
        }
        at = end.checked_add(size % 2)?;
    }
}

/// An EXIF chunk with Kometa's overlay mark alone, for a picture that had it.
pub fn overlay_exif() -> Vec<u8> {
    let value = [OVERLAY, b"\0"].concat();
    let mut chunk = Vec::with_capacity(26 + value.len());
    chunk.extend_from_slice(b"II*\0");
    chunk.extend_from_slice(&8u32.to_le_bytes()); // the first directory, right after
    chunk.extend_from_slice(&1u16.to_le_bytes()); // of one entry:
    chunk.extend_from_slice(&OVERLAY_TAG.to_le_bytes());
    chunk.extend_from_slice(&2u16.to_le_bytes()); // text
    chunk.extend_from_slice(&(value.len() as u32).to_le_bytes());
    chunk.extend_from_slice(&26u32.to_le_bytes()); // after the directory
    chunk.extend_from_slice(&0u32.to_le_bytes()); // and no other directory
    chunk.extend_from_slice(&value);
    chunk
}

/// The text (or bytes) of `tag` in the first directory of an EXIF chunk,
/// without its trailing NULs.
fn exif_text(chunk: &[u8], tag: u16) -> Option<&[u8]> {
    let chunk = chunk.strip_prefix(b"Exif\0\0").unwrap_or(chunk);
    let little = match chunk.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b: [u8; 2] = chunk.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let u32_at = |at: usize| -> Option<usize> {
        let b: [u8; 4] = chunk.get(at..at.checked_add(4)?)?.try_into().ok()?;
        usize::try_from(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }).ok()
    };
    let directory = u32_at(4)?;
    for n in 0..usize::from(u16_at(directory)?) {
        let entry = directory.checked_add(2 + n * 12)?;
        if u16_at(entry)? != tag {
            continue;
        }
        // One byte a value: bytes, text or undefined.
        if !matches!(u16_at(entry + 2)?, 1 | 2 | 7) {
            return None;
        }
        let count = u32_at(entry + 4)?;
        let at = if count <= 4 { entry + 8 } else { u32_at(entry + 8)? };
        let value = chunk.get(at..at.checked_add(count)?)?;
        let end = value.iter().rposition(|b| *b != 0).map_or(0, |last| last + 1);
        return Some(&value[..end]);
    }
    None
}

const BUCKETS: [u32; 8] = [160, 240, 320, 480, 640, 960, 1280, 1920];
const JPEG_QUALITY: u8 = 82;

pub struct Images {
    cache_dir: PathBuf,
    limiter: Semaphore,
    /// Per-item locks so concurrent requests don't generate the same artwork twice.
    generating: DashMap<i64, Arc<tokio::sync::Mutex<()>>>,
    /// The same for resizing, by the name the resized picture is kept under.
    resizing: DashMap<String, Arc<tokio::sync::Mutex<()>>>,
    /// Frame grabs that failed lately, by file and version: not run again
    /// on every request for the picture.
    failed_grabs: DashMap<(i64, String), Instant>,
}

/// How long a failed frame grab is not tried again.
const GRAB_RETRY: Duration = Duration::from_secs(60 * 60);

pub struct ImageBytes {
    pub bytes: Bytes,
    pub content_type: &'static str,
    pub etag: String,
}

impl Images {
    pub fn new(cache_dir: PathBuf) -> Self {
        let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
        Self {
            cache_dir,
            limiter: Semaphore::new(workers),
            generating: DashMap::new(),
            resizing: DashMap::new(),
            failed_grabs: DashMap::new(),
        }
    }

    /// Whether the frame grab of this file version failed within the hour.
    pub fn grab_failed_lately(&self, file_id: i64, fingerprint: &str) -> bool {
        self.failed_grabs.get(&(file_id, fingerprint.to_owned())).is_some_and(|at| at.elapsed() < GRAB_RETRY)
    }

    pub fn grab_failed(&self, file_id: i64, fingerprint: &str) {
        if self.failed_grabs.len() > 10_000 {
            self.failed_grabs.retain(|_, at| at.elapsed() < GRAB_RETRY);
        }
        self.failed_grabs.insert((file_id, fingerprint.to_owned()), Instant::now());
    }

    pub fn generation_lock(&self, item_id: i64) -> Arc<tokio::sync::Mutex<()>> {
        self.generating.entry(item_id).or_default().clone()
    }

    pub fn release_generation_lock(&self, item_id: i64) {
        self.generating.remove_if(&item_id, |_, lock| Arc::strong_count(lock) <= 1);
    }

    /// Serve `source`, resized to the bucket at or above `width` when smaller
    /// than the original. Read from the file opened and checked
    /// ([`crate::library::walk::open_of_its_kind`]), not by its name again:
    /// a library's `poster.jpg` swapped for a link meanwhile hands out no
    /// other file.
    pub async fn load(&self, source: &Path, width: Option<u32>) -> Result<ImageBytes, AppError> {
        let named = source.to_path_buf();
        let (file, meta) = tokio::task::spawn_blocking(move || crate::library::walk::open_of_its_kind(&named))
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .ok_or_else(|| AppError::not_found("image not found"))?;
        if meta.len() > MAX_PICTURE_BYTES {
            return Err(AppError::not_found("image not found"));
        }
        let mtime = meta.modified().ok().map(crate::util::system_time_secs).unwrap_or(0);
        let bucket = width.map(|w| *BUCKETS.iter().find(|b| **b >= w).unwrap_or(&BUCKETS[BUCKETS.len() - 1]));
        let mut hasher = Sha256::new();
        hasher.update(source.to_string_lossy().as_bytes());
        hasher.update(meta.len().to_le_bytes());
        hasher.update(mtime.to_le_bytes());
        hasher.update(bucket.unwrap_or(0).to_le_bytes());
        let key = hex::encode(&hasher.finalize()[..16]);
        let etag = format!("\"{key}\"");

        let Some(bucket) = bucket else {
            let bytes = crate::util::blocking(move || Ok(whole(file)?)).await.map_err(AppError::Internal)?;
            return Ok(ImageBytes { content_type: content_type_of(source, &bytes), bytes: bytes.into(), etag });
        };

        let out = self.cache_dir.join(&key[..2]).join(&key);
        if let Some((bytes, content_type)) = kept(&out).await {
            return Ok(ImageBytes { bytes, content_type, etag });
        }
        // Whoever asks for it meanwhile waits for this one.
        let _turn = self.turn(&key).await;
        if let Some((bytes, content_type)) = kept(&out).await {
            return Ok(ImageBytes { bytes, content_type, etag });
        }

        let _permit = self.limiter.acquire().await.map_err(|e| AppError::Internal(e.into()))?;
        let (bytes, made) =
            crate::util::blocking(move || resized_or_whole(file, bucket, &out)).await.map_err(AppError::Internal)?;
        // Already small enough (or not decodable): the original.
        let content_type = made.unwrap_or_else(|| content_type_of(source, &bytes));
        Ok(ImageBytes { bytes: bytes.into(), content_type, etag })
    }

    /// Waits until nobody else resizes the picture kept as `key`.
    async fn turn(&self, key: &str) -> Turn<'_> {
        let lock = self.resizing.entry(key.to_owned()).or_default().clone();
        let mut turn = Turn { resizing: &self.resizing, key: key.to_owned(), held: None };
        turn.held = Some(lock.lock_owned().await);
        turn
    }
}

/// A turn at resizing a picture. Its lock leaves the map with the last who
/// wanted it, also when a client hangs up while it waits.
struct Turn<'a> {
    resizing: &'a DashMap<String, Arc<tokio::sync::Mutex<()>>>,
    key: String,
    held: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.held = None;
        self.resizing.remove_if(&self.key, |_, lock| Arc::strong_count(lock) <= 1);
    }
}

/// The resized picture kept as `out`: a JPEG, or a PNG when it is
/// see-through (a channel's logo).
async fn kept(out: &Path) -> Option<(Bytes, &'static str)> {
    for (ext, content_type) in [("jpg", "image/jpeg"), ("png", "image/png")] {
        if let Ok(bytes) = tokio::fs::read(out.with_extension(ext)).await {
            return Some((bytes.into(), content_type));
        }
    }
    None
}

/// The largest picture file read here (artwork is a few MB): a file of a
/// library named like a picture is read into memory whole only up to this.
const MAX_PICTURE_BYTES: u64 = 64 << 20;

/// The bytes of the picture at `path`, opened and checked as
/// [`Images::load`] opens it; `None` when it can't be read, or is larger than
/// a picture is.
pub fn read(path: &Path) -> Option<Vec<u8>> {
    let (file, meta) = crate::library::walk::open_of_its_kind(path)?;
    if meta.len() > MAX_PICTURE_BYTES {
        return None;
    }
    whole(file).ok()
}

/// All of `file`, from its start, up to [`MAX_PICTURE_BYTES`].
fn whole(mut file: std::fs::File) -> std::io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take(MAX_PICTURE_BYTES).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// `file` resized to `width` and kept beside `out` ([`resize_to_file`]), or
/// all of it as it is when it isn't wider or can't be decoded: its bytes,
/// and their type when they were made here.
fn resized_or_whole(
    mut file: std::fs::File,
    width: u32,
    out: &Path,
) -> anyhow::Result<(Vec<u8>, Option<&'static str>)> {
    if let Ok(Some((bytes, content_type))) = resize_to_file(&mut file, width, out) {
        return Ok((bytes, Some(content_type)));
    }
    Ok((whole(file)?, None))
}

/// Resize `file`, a picture, to `width` (keeping aspect ratio) and write it
/// beside `out` (its extension added): a JPEG, or a PNG when the picture is
/// see-through. Returns `None` when the picture is not wider than the target.
fn resize_to_file(file: &mut std::fs::File, width: u32, out: &Path) -> anyhow::Result<Option<(Vec<u8>, &'static str)>> {
    let (w, h) = ImageReader::new(BufReader::new(&mut *file)).with_guessed_format()?.into_dimensions()?;
    if w <= width {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(0))?;
    let img =
        limited(ImageReader::new(BufReader::new(&mut *file)).with_guessed_format()?, MAX_DIMENSION, MAX_DECODE_BYTES)?;
    let height = ((h as f64) * (width as f64) / (w as f64)).round().max(1.0) as u32;
    let resized = scaled(&img, width, height);
    let mut buf = Vec::with_capacity((width * height / 4) as usize);
    let (ext, content_type) = if see_through(&resized) {
        resized.to_rgba8().write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)?;
        ("png", "image/png")
    } else {
        JpegEncoder::new_with_quality(&mut buf, JPEG_QUALITY).encode_image(&resized.to_rgb8())?;
        ("jpg", "image/jpeg")
    };
    if let Err(e) = keep(&buf, &out.with_extension(ext)) {
        // It is sent all the same.
        tracing::debug!("a resized picture couldn't be kept: {e}");
    }
    Ok(Some((buf, content_type)))
}

/// Writes `bytes` to `path`, aside at first under a name of its own: a
/// request whose client hung up may still be writing the same picture.
fn keep(bytes: &[u8], path: &Path) -> std::io::Result<()> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let write = WRITES.fetch_add(1, Ordering::Relaxed);
    let partial = path.with_extension(format!("{}.{write}.part", std::process::id()));
    let kept = std::fs::write(&partial, bytes).and_then(|()| std::fs::rename(&partial, path));
    if kept.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    kept
}

/// `img` scaled to `width` × `height`, each pixel the average of those it
/// stands for (a see-through one counts for less, so that a logo keeps its
/// color at its edges). `fast_image_resize` does it in about a tenth of
/// `image`'s time for the kinds nearly every picture is; the others (gray, 16
/// bits a color) are left to `image`, unless they are see-through.
fn scaled(img: &DynamicImage, width: u32, height: u32) -> DynamicImage {
    let with_simd = |pixels: &[u8], kind: fir::PixelType, see_through: bool| -> Option<Vec<u8>> {
        let from = fir::images::ImageRef::new(img.width(), img.height(), pixels, kind).ok()?;
        let mut to = fir::images::Image::new(width, height, kind);
        // Weighing by alpha takes a copy of the whole picture.
        let options = fir::ResizeOptions::new()
            .resize_alg(fir::ResizeAlg::Convolution(fir::FilterType::Bilinear))
            .use_alpha(see_through);
        fir::Resizer::new().resize(&from, &mut to, &options).ok()?;
        Some(to.into_vec())
    };
    let scaled = match img {
        DynamicImage::ImageRgb8(rgb) => with_simd(rgb, fir::PixelType::U8x3, false)
            .and_then(|pixels| Some(DynamicImage::ImageRgb8(image::RgbImage::from_raw(width, height, pixels)?))),
        DynamicImage::ImageRgba8(rgba) => with_simd(rgba, fir::PixelType::U8x4, see_through(img))
            .and_then(|pixels| Some(DynamicImage::ImageRgba8(image::RgbaImage::from_raw(width, height, pixels)?))),
        other if other.color().has_alpha() => {
            return scaled(&DynamicImage::ImageRgba8(other.to_rgba8()), width, height);
        }
        _ => None,
    };
    scaled.unwrap_or_else(|| img.resize_exact(width, height, image::imageops::FilterType::Triangle))
}

/// Whether any of a picture is see-through.
pub fn see_through(img: &DynamicImage) -> bool {
    match img {
        DynamicImage::ImageRgba8(rgba) => rgba.pixels().any(|p| p[3] < 255),
        _ => img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p[3] < 255),
    }
}

pub fn content_type_of(path: &Path, bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return "image/png";
    }
    if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp";
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return "image/jpeg";
    }
    match path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        _ => "image/jpeg",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn resizes_and_caches() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("poster.png");
        image::RgbImage::from_pixel(1000, 1500, image::Rgb([200, 100, 50])).save(&src).unwrap();
        let images = Images::new(dir.path().join("cache"));

        let small = images.load(&src, Some(300)).await.unwrap();
        assert_eq!(small.content_type, "image/jpeg");
        let decoded = image::load_from_memory(&small.bytes).unwrap();
        assert_eq!(decoded.width(), 320);
        assert_eq!(decoded.height(), 480);

        // Second call is served from the cache with the same ETag.
        let again = images.load(&src, Some(300)).await.unwrap();
        assert_eq!(again.etag, small.etag);

        // Wider than the source: original bytes.
        let original = images.load(&src, Some(1920)).await.unwrap();
        assert_eq!(original.content_type, "image/png");
    }

    /// A page asks for a picture once for each place it shows it, and
    /// several people open it at once: each gets it resized, never the
    /// original or half a file.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_picture_asked_for_many_times_at_once_comes_resized() {
        let dir = tempfile::tempdir().unwrap();
        let images = Arc::new(Images::new(dir.path().join("cache")));
        for n in 0..8 {
            let src = dir.path().join(format!("poster{n}.png"));
            image::RgbImage::from_pixel(1000, 1500, image::Rgb([200, 100, n])).save(&src).unwrap();
            let asked = (0..16).map(|_| {
                let (images, src) = (images.clone(), src.clone());
                tokio::spawn(async move { images.load(&src, Some(300)).await.unwrap() })
            });
            for answer in futures::future::join_all(asked).await {
                let answer = answer.unwrap();
                assert_eq!(answer.content_type, "image/jpeg", "the original");
                assert_eq!(image::load_from_memory(&answer.bytes).unwrap().width(), 320);
            }
        }
        assert!(images.resizing.is_empty(), "no lock is kept");
        let left = walkdir::WalkDir::new(dir.path().join("cache")).into_iter().filter_map(Result::ok);
        assert_eq!(left.filter(|e| e.file_type().is_file()).count(), 8, "nothing is left beside the pictures");
    }

    #[tokio::test]
    async fn a_picture_resized_meanwhile_is_not_resized_again() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("poster.png");
        image::RgbImage::from_pixel(1000, 1500, image::Rgb([200, 100, 50])).save(&src).unwrap();
        let images = Arc::new(Images::new(dir.path().join("cache")));
        let etag = images.load(&src, Some(300)).await.unwrap().etag;
        let key = etag.trim_matches('"');
        let file = dir.path().join("cache").join(&key[..2]).join(format!("{key}.jpg"));
        std::fs::remove_file(&file).unwrap();

        let turn = images.turn(key).await;
        let waiting = tokio::spawn({
            let (images, src) = (images.clone(), src.clone());
            async move { images.load(&src, Some(300)).await.unwrap() }
        });
        let gone = tokio::spawn({
            let images = images.clone();
            async move { images.load(&src, Some(300)).await.unwrap() }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        gone.abort();
        std::fs::write(&file, b"made meanwhile").unwrap();
        drop(turn);
        assert_eq!(&waiting.await.unwrap().bytes[..], b"made meanwhile");
        assert!(gone.await.is_err_and(|e| e.is_cancelled()));
        assert!(images.resizing.is_empty(), "no lock is kept, not even by who hung up");

        // Nor when the last who waits hangs up as its turn comes.
        let turn = images.turn(key).await;
        let last = tokio::spawn({
            let (images, key) = (images.clone(), key.to_owned());
            async move { drop(images.turn(&key).await) }
        });
        tokio::task::yield_now().await;
        drop(turn);
        last.abort();
        assert!(last.await.is_err_and(|e| e.is_cancelled()));
        assert!(images.resizing.is_empty(), "the last who waited kept its lock");
    }

    #[tokio::test]
    async fn a_picture_that_cant_be_kept_is_sent_resized() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("poster.png");
        image::RgbImage::from_pixel(1000, 1500, image::Rgb([200, 100, 50])).save(&src).unwrap();
        // A file where the cache's folder would be.
        let cache = dir.path().join("cache");
        std::fs::write(&cache, b"").unwrap();
        let answer = Images::new(cache).load(&src, Some(300)).await.unwrap();
        assert_eq!(answer.content_type, "image/jpeg");
        assert_eq!(image::load_from_memory(&answer.bytes).unwrap().width(), 320);
    }

    /// Scaled as `image` scales them, but for a rounding: every kind of
    /// picture, to sizes that don't divide its own.
    #[test]
    fn pictures_are_scaled_as_before() {
        let rgb = image::RgbImage::from_fn(311, 467, |x, y| {
            image::Rgb([(x * 7 % 256) as u8, (y * 5 % 256) as u8, ((x * y) % 256) as u8])
        });
        let rgb = DynamicImage::ImageRgb8(rgb);
        for picture in [rgb.clone(), DynamicImage::ImageRgba8(rgb.to_rgba8()), rgb.grayscale(), rgb.to_rgb16().into()] {
            for (width, height) in [(160, 240), (97, 1), (310, 466)] {
                let now = scaled(&picture, width, height);
                assert_eq!((now.width(), now.height(), now.color()), (width, height, picture.color()));
                assert!(!see_through(&now), "{:?} to {width}x{height}", picture.color());
                let before = picture.resize_exact(width, height, image::imageops::FilterType::Triangle).to_rgb8();
                let off = now.to_rgb8().iter().zip(before.iter()).map(|(a, b)| a.abs_diff(*b)).max();
                assert!(off <= Some(2), "{:?} to {width}x{height}: {off:?} off", picture.color());
            }
        }
    }

    #[test]
    fn a_logo_keeps_its_color_at_its_edges() {
        // White on see-through black, as logos are saved.
        let logo = image::RgbaImage::from_fn(90, 90, |x, _| image::Rgba(if x < 40 { [255; 4] } else { [0; 4] }));
        let logo = DynamicImage::ImageRgba8(logo);
        // Of any kind: a white logo is often saved in gray.
        for logo in [logo.to_luma_alpha8().into(), logo.to_rgba16().into(), logo] {
            let small = scaled(&logo, 40, 40).to_rgba8();
            let edge: Vec<_> = small.pixels().filter(|p| p[3] > 0 && p[3] < 255).collect();
            assert!(!edge.is_empty());
            assert!(edge.iter().all(|p| p[0] >= 254), "{:?}: {edge:?}", logo.color());
        }
    }

    #[tokio::test]
    async fn see_through_pictures_stay_see_through() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("logo.png");
        let mut logo = image::RgbaImage::from_pixel(800, 400, image::Rgba([0, 0, 0, 0]));
        for x in 200..600 {
            logo.put_pixel(x, 200, image::Rgba([10, 10, 10, 255]));
        }
        logo.save(&src).unwrap();
        let images = Images::new(dir.path().join("cache"));
        for _ in 0..2 {
            let small = images.load(&src, Some(240)).await.unwrap();
            assert_eq!(small.content_type, "image/png");
            let decoded = image::load_from_memory(&small.bytes).unwrap().to_rgba8();
            assert_eq!((decoded.width(), decoded[(0, 0)][3]), (240, 0), "no black box behind it");
        }
    }

    fn jpeg(exif: Option<Vec<u8>>) -> Vec<u8> {
        use image::ImageEncoder;
        let mut out = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut out, 80);
        if let Some(exif) = exif {
            encoder.set_exif_metadata(exif).unwrap();
        }
        encoder.encode_image(&image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3]))).unwrap();
        out
    }

    #[test]
    fn kometas_overlay_mark_is_read() {
        assert!(has_overlay_mark(&jpeg(Some(overlay_exif()))));
        assert!(!has_overlay_mark(&jpeg(None)));
        // Big-endian, as other writers make it, and another tag.
        let mut chunk = b"MM\0*\0\0\0\x08\0\x01\x04\xBC\0\x02\0\0\0\x04ovl\0\0\0\0\0".to_vec();
        assert_eq!(exif_text(&chunk, OVERLAY_TAG), Some(&b"ovl"[..]));
        chunk[11] = 0xBD;
        assert_eq!(exif_text(&chunk, OVERLAY_TAG), None);
        assert_eq!(exif_text(b"II*\0\xff\xff\xff\xff", OVERLAY_TAG), None, "a directory past the end");
    }

    /// In a WebP too, after its other chunks, and never by the size a chunk
    /// only says it has.
    #[test]
    fn a_webps_overlay_mark_is_read_as_far_as_the_file_goes() {
        let chunk = |name: &[u8; 4], data: &[u8]| {
            let size = u32::try_from(data.len()).unwrap().to_le_bytes();
            [&name[..], &size, data, if data.len() % 2 == 1 { b"\0" } else { b"" }].concat()
        };
        let webp = |chunks: &[Vec<u8>]| {
            let chunks = chunks.concat();
            [b"RIFF", &u32::try_from(chunks.len() + 4).unwrap().to_le_bytes()[..], b"WEBP", &chunks].concat()
        };
        let mut plain = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3]))
            .write_to(&mut plain, image::ImageFormat::WebP)
            .unwrap();
        let picture = plain.into_inner().split_off(12);
        // The extended header (EXIF, 8 by 8), an odd chunk, the picture.
        let head = chunk(b"VP8X", &[8, 0, 0, 0, 7, 0, 0, 7, 0, 0]);
        let odd = chunk(b"ABCD", b"odd");
        let marked = webp(&[head.clone(), odd.clone(), picture.clone(), chunk(b"EXIF", &overlay_exif())]);
        assert!(decode(&marked).is_ok(), "a picture other readers take");
        assert!(has_overlay_mark(&marked));
        assert!(!has_overlay_mark(&webp(&[head.clone(), odd, picture.clone()])));

        let mut claims = webp(&[head, picture, chunk(b"EXIF", b"")]);
        let size = claims.len() - 4;
        claims[size..].copy_from_slice(&(u32::MAX - 16).to_le_bytes());
        assert!(!has_overlay_mark(&claims));
        assert!(!has_overlay_mark(b"RIFF\0\0\0\0WEBP"));
    }
}
