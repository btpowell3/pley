//! `.strm` files: a text file in a movie or show library that names the
//! address (`http://` or `https://`) or local path of its media, as Kodi,
//! Jellyfin and Emby read them. Its name places it like any video's (title,
//! year, episode), and the artwork, subtitles and NFO file beside it are
//! its own.
//!
//! * **The file.** The first line that isn't empty and doesn't start with
//!   `#` is the address or path ([`parse`]). Kodi's `|User-Agent=…&Referer=…`
//!   after an `http` or `https` address gives headers to ask with. A local
//!   path must be absolute and name a video or audio file, opened and checked
//!   like a library link ([`walk::open_of_its_kind`]); anything else
//!   (relative paths, `file://`, other schemes, or non-media files) is
//!   refused.
//! * **Nobody but the server reads it.** The address or path often carries a
//!   password, token, or host layout, so it never leaves the server: not to
//!   apps, not to the transcoder or FFmpeg's command line, not to the log. A
//!   player that plays the media as it is gets it through Pley ([`serve`]),
//!   with ranges; the transcoder reads it at an address of the server's own
//!   ([`input`], `/api/strm/{key}/…`), which answers only to it.
//! * **Asked only when someone wants it.** A scan never asks the address
//!   (a library of links to a hosting service would ask it thousands of
//!   times): what the media is (its streams, its length, its size) is found
//!   the first time its item is opened ([`glance`]) or played ([`ready`]),
//!   and kept for as long as the file names that address. What an address
//!   gives is handed to a player as it is only once it was read as video
//!   or audio at the address the file names now, reached as it is reached
//!   now ([`serve`]): again after the file changes or the server starts. Seek previews,
//!   intro detection and frame grabs, which read a whole file, aren't made
//!   for it.
//! * **Or by every scan, by an administrator's choice.** With `strm_probe`
//!   on, a scan, once done, has the server find what the media of each of
//!   the library's files is that it isn't known for yet ([`find_unknown`]),
//!   a few at a time: listings show their badges and sizes before anyone
//!   opens them.
//! * **Addresses on the internet stay there.** An address on the internet,
//!   named by the file or reached through one of this network, can't lead
//!   (by a redirect, or a name that changes what it resolves to) to one of
//!   this network or computer, whose answer would be handed out as the
//!   video. An address the file itself names on this network is
//!   asked, that being where a NAS or a download service is, and its name
//!   is held to this network from then on: it can't become a host on the
//!   internet that redirects back in. A name only a redirect gives is of
//!   the internet, however it resolves: its owner could make it resolve
//!   here.
//! * **An administrator's choice.** `.strm` files are read only once an
//!   administrator turns them on (`strm_files`, Settings → Server). Off,
//!   scans leave them out and nothing asks what they name.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use parking_lot::Mutex;
use pley_transcoder_api::MediaInfo;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use ring::hmac;
use sha2::{Digest, Sha256};
use url::Url;

use crate::catalog::FileRow;
use crate::error::{ApiResult, AppError};
use crate::library::walk;
use crate::oauth::fetch::{PublicOnly, is_public};
use crate::state::AppState;
use crate::transcoder::TranscoderError;

/// The most of a `.strm` file that is read: an address and a few comments.
const MAX_FILE: u64 = 64 * 1024;
/// The longest address, with its headers.
const MAX_ADDRESS: usize = 8 * 1024;
/// The headers a `.strm` file may ask with (Kodi's `|name=value&…`).
const HEADERS: [HeaderName; 7] = [
    header::USER_AGENT,
    header::REFERER,
    header::ORIGIN,
    header::COOKIE,
    header::AUTHORIZATION,
    header::ACCEPT,
    header::ACCEPT_LANGUAGE,
];
/// Those of them that go to the address's own host only: not to where it
/// redirects (as reqwest has it for the redirects it follows).
const OWN_HOST_ONLY: [HeaderName; 2] = [header::COOKIE, header::AUTHORIZATION];

/// Why a `.strm` file isn't played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    Unreadable,
    TooBig,
    Empty,
    NotAnAddress,
    Unsupported,
}

impl Refused {
    /// What is wrong with the file, to follow "its .strm file".
    pub fn what(self) -> &'static str {
        match self {
            Refused::Unreadable => "can't be read",
            Refused::TooBig => "is too big to be one",
            Refused::Empty => "names no address",
            Refused::NotAnAddress => "names an address that can't be read",
            Refused::Unsupported => "names something other than an http or https address or a media path",
        }
    }
}

/// What a `.strm` file names: an `http`/`https` address (with optional
/// Kodi headers) or an absolute local path to a media file.
#[derive(Clone, PartialEq, Eq)]
pub enum Target {
    Url { url: Url, headers: Vec<(HeaderName, HeaderValue)> },
    Path(PathBuf),
}

/// The host only for URLs (the rest may be a password or a token), and no
/// directory layout for local paths.
impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Target::Url { url, .. } => {
                write!(f, "Target({}://{}/…)", url.scheme(), url.host_str().unwrap_or_default())
            }
            Target::Path(_) => write!(f, "Target(path)"),
        }
    }
}

impl Target {
    /// Tells this target (and its headers) from any other, without saying
    /// what it is: kept with the file's details ([`ready`]).
    pub fn key(&self) -> String {
        let mut hasher = Sha256::new();
        match self {
            Target::Url { url, headers } => {
                hasher.update(url.as_str().as_bytes());
                for (name, value) in headers {
                    hasher.update(b"\n");
                    hasher.update(name.as_str().as_bytes());
                    hasher.update(b":");
                    hasher.update(value.as_bytes());
                }
            }
            Target::Path(path) => {
                hasher.update(b"path\n");
                hasher.update(path.to_string_lossy().as_bytes());
            }
        }
        hex::encode(&hasher.finalize()[..16])
    }

    /// The extension the target's path ends with, when it is a plain word
    /// (`mkv`, `webm`): what tells WebM from other Matroska files.
    fn extension(&self) -> Option<String> {
        let name = match self {
            Target::Url { url, .. } => url.path_segments()?.next_back()?,
            Target::Path(path) => path.file_name()?.to_str()?,
        };
        let (_, ext) = name.rsplit_once('.')?;
        (1..=5)
            .contains(&ext.len())
            .then_some(ext)
            .filter(|e| e.bytes().all(|b| b.is_ascii_alphanumeric()))
            .map(str::to_ascii_lowercase)
    }
}

/// What a `.strm` file's bytes name (see the module's documentation).
pub fn parse(bytes: &[u8]) -> Result<Target, Refused> {
    let line = first_line(bytes)?;
    let line = line.as_str();
    if line.len() > MAX_ADDRESS {
        return Err(Refused::NotAnAddress);
    }
    let prefix = line.get(..8).unwrap_or(line).to_ascii_lowercase();
    if prefix.starts_with("http://") || prefix.starts_with("https://") {
        let (address, headers) = match line.split_once('|') {
            Some((address, options)) => match kodi_headers(options) {
                Some(headers) => (address.trim_end(), headers),
                // Not Kodi's options: a `|` of the address's own.
                None => (line, Vec::new()),
            },
            None => (line, Vec::new()),
        };
        let url = Url::parse(address).map_err(|_| Refused::NotAnAddress)?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
            return Err(Refused::NotAnAddress);
        }
        return Ok(Target::Url { url, headers });
    }
    let path = Path::new(line);
    if is_local_media(path) {
        return Ok(Target::Path(path.to_path_buf()));
    }
    Err(Refused::Unsupported)
}

/// Whether `path` is one a `.strm` file may name: absolute, and named as a
/// video or audio file. On Windows, on a drive (`C:\…`) only: opening a
/// network path (`\\host\share\…`, `\\?\UNC\…`) signs in to that host as
/// the account Pley runs as, so a `.strm` file could have the server hand
/// its credentials to any computer; a device path (`\\.\…`, `\\?\…`) is no
/// file to play.
fn is_local_media(path: &Path) -> bool {
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix))
        if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
    {
        return false;
    }
    path.is_absolute() && walk::is_playable_extension(path)
}

/// The first line of a `.strm` file that isn't empty or a comment (`#`),
/// trimmed. The file is UTF-8, or UTF-16 with a byte order mark (what
/// Windows' Notepad calls Unicode); only that line has to be text, so a
/// comment in another encoding (a title with an accent) doesn't matter.
fn first_line(bytes: &[u8]) -> Result<String, Refused> {
    let utf16 = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|pair| unit(*pair)).collect();
        let text = String::from_utf16_lossy(&units);
        let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'));
        line.map(str::to_owned).ok_or(Refused::Empty)
    };
    match bytes {
        [0xFF, 0xFE, ..] => utf16(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => utf16(u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            let line = bytes
                .split(|b| matches!(b, b'\n' | b'\r'))
                .map(<[u8]>::trim_ascii)
                .find(|l| !l.is_empty() && !l.starts_with(b"#"))
                .ok_or(Refused::Empty)?;
            std::str::from_utf8(line).map(str::to_owned).map_err(|_| Refused::NotAnAddress)
        }
    }
}

/// Kodi's options after an address's `|` (`name=value&name=value`, values
/// URL-encoded): the headers among them that a file may set. `None` when
/// what follows the `|` isn't options at all.
fn kodi_headers(options: &str) -> Option<Vec<(HeaderName, HeaderValue)>> {
    let mut headers = Vec::new();
    let mut any = false;
    for part in options.split('&').filter(|part| !part.is_empty()) {
        let (name, _) = part.split_once('=')?;
        let Ok(name) = HeaderName::from_bytes(name.trim().as_bytes()) else { return None };
        any = true;
        let Some((_, value)) = url::form_urlencoded::parse(part.as_bytes()).next() else { continue };
        if HEADERS.contains(&name)
            && !headers.iter().any(|(set, _)| *set == name)
            && let Ok(value) = HeaderValue::from_str(value.trim())
        {
            headers.push((name, value));
        }
    }
    any.then_some(headers)
}

/// What the `.strm` file at `path` names, with the file's size and time.
/// Opened as a library's files are ([`walk::open_of_its_kind`]): a link
/// leads only to another `.strm` file. Blocking.
fn read(path: &Path) -> Result<(Target, u64, Option<SystemTime>), Refused> {
    if !walk::is_strm(path) {
        return Err(Refused::Unreadable);
    }
    let (file, meta) = walk::open_of_its_kind(path).ok_or(Refused::Unreadable)?;
    if meta.len() > MAX_FILE {
        return Err(Refused::TooBig);
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(|_| Refused::Unreadable)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(Refused::TooBig);
    }
    Ok((parse(&bytes)?, meta.len(), meta.modified().ok()))
}

/// [`Target::key`] of what the `.strm` file at `path` names, for a scan;
/// `None` for a file that names nothing to play. Blocking.
pub fn key_of(path: &Path) -> Option<String> {
    match read(path) {
        Ok((target, ..)) => Some(target.key()),
        Err(why) => {
            tracing::warn!("{}: the .strm file {}", path.display(), why.what());
            None
        }
    }
}

/// Why a `.strm` file's media didn't come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failed {
    Refused(Refused),
    /// The address didn't answer, or its answer stopped.
    Unreachable,
    /// The address answered with this, not with media.
    Answered(StatusCode),
    /// What the file names isn't video or audio.
    NotMedia,
    /// The local file the `.strm` file names isn't there.
    Missing,
    /// The local file the `.strm` file names can't be read or isn't a file of its kind.
    TargetUnreadable,
    /// The server has no address the transcoder can read it at.
    NoWayIn,
    /// The administrator turned `.strm` files off.
    TurnedOff,
}

impl From<Refused> for Failed {
    fn from(why: Refused) -> Self {
        Failed::Refused(why)
    }
}

impl From<Failed> for AppError {
    fn from(failed: Failed) -> Self {
        match failed {
            Failed::Refused(why) => AppError::NotFound(format!("this item's .strm file {}", why.what())),
            Failed::Answered(StatusCode::NOT_FOUND | StatusCode::GONE) => {
                AppError::NotFound("the address this item's .strm file names has nothing there any more".into())
            }
            Failed::Answered(status) => {
                AppError::Unavailable(format!("the address this item's .strm file names answered {}", status.as_u16()))
            }
            Failed::Unreachable => {
                AppError::Unavailable("the address this item's .strm file names didn't answer".into())
            }
            Failed::NotMedia => {
                AppError::NotFound("the address this item's .strm file names gave no video or audio".into())
            }
            Failed::Missing => AppError::NotFound("the file this item's .strm file names isn't there".into()),
            Failed::TargetUnreadable => {
                AppError::NotFound("the file this item's .strm file names can't be read".into())
            }
            Failed::NoWayIn => AppError::Unavailable(
                "the transcoder can't reach this server to read a .strm file's media: it needs the server's address"
                    .into(),
            ),
            Failed::TurnedOff => AppError::NotFound(".strm files are turned off on this server".into()),
        }
    }
}

/// A `.strm` file as it was last read: what it names, and what is known of
/// the media there.
pub struct Link {
    path: String,
    size: u64,
    mtime: Option<SystemTime>,
    target: Target,
    /// What the server's own address for it ends with ([`Relay::address`]).
    key: String,
    /// Whether the address is on the internet: found once, when it is first
    /// asked, and held to from then on.
    public: tokio::sync::OnceCell<bool>,
    /// The media's size (0: not known yet).
    len: AtomicU64,
    /// Where the address last redirected to, and when: asked there for a
    /// while, rather than through the address once more for each range.
    resolved: Mutex<Option<(Url, Instant)>>,
    /// What its media was found to be when it was read through this very
    /// link (this address, of the internet or of this network as `public`
    /// has it), and its size: none until then ([`look`]).
    seen: Mutex<Option<(Arc<MediaInfo>, i64)>>,
    /// Names the address the last look at it was probed at
    /// ([`Relay::look_address`]): that look's alone, so the transcoder reads
    /// it rather than answer with what it probed before (the file's other
    /// address, or this one before a scan of every file).
    nonce: Mutex<String>,
    /// Whether the transcoder read media at that address, through this link.
    read: AtomicBool,
    /// When it was last used ([`Relay::links`] forgets the oldest).
    used: AtomicI64,
}

impl Link {
    /// The media's size, once an answer told.
    pub fn media_len(&self) -> Option<u64> {
        Some(self.len.load(Ordering::Relaxed)).filter(|len| *len > 0)
    }

    /// [`Target::key`] of what it names.
    pub fn target_key(&self) -> String {
        self.target.key()
    }

    fn seen(&self) -> Option<(Arc<MediaInfo>, i64)> {
        self.seen.lock().clone()
    }

    /// Whether the local file it names is no longer `size` bytes, the size
    /// its media was found at: replaced since under the same name (a better
    /// copy, say), so what was found of it is forgotten and it is looked at
    /// again. Never for an address, nor for a file that can't be told now
    /// (opening it says why).
    async fn replaced(&self, size: i64) -> bool {
        let Target::Path(path) = &self.target else { return false };
        let named = path.clone();
        let len = tokio::task::spawn_blocking(move || std::fs::metadata(named).map(|meta| meta.len())).await;
        let replaced = matches!(len, Ok(Ok(len)) if i64::try_from(len).ok() != Some(size));
        if replaced {
            *self.seen.lock() = None;
        }
        replaced
    }
}

/// How long a redirect's end is asked directly.
const RESOLVED_FOR: Duration = Duration::from_secs(10 * 60);
/// The most redirects an address is followed through.
const REDIRECTS: usize = 10;
/// How long the transcoder's host's addresses are kept ([`transcoder_ips`]),
/// and how soon a request from another address has them looked up again.
const TRANSCODER_LOOKUP_FOR: Duration = Duration::from_secs(60);
const TRANSCODER_LOOKUP_AGAIN: Duration = Duration::from_secs(5);
/// The `.strm` files remembered as read; the least recently used go first.
const LINKS_KEPT: usize = 4096;
/// How long a file whose media wasn't found isn't asked again when it is
/// played, and when its item is only opened.
const FAILED_FOR: Duration = Duration::from_secs(20);
const FAILED_TO_OPEN_FOR: Duration = Duration::from_secs(10 * 60);
/// How long opening an item waits for what its `.strm` files' media is.
const GLANCE: Duration = Duration::from_millis(2500);
/// How long a look at a file's media may take: an address slower than that
/// to say what it holds is taken as one that doesn't answer.
const LOOK: Duration = Duration::from_secs(45);
/// What the name of a look's address starts with ([`Relay::look_address`]).
const LOOK_NAME: &str = "look-";
/// How many of a library's `.strm` files a scan has its media found for
/// at once ([`find_unknown`]).
const FINDING: usize = 2;
/// How long a scan leaves a file whose media it didn't find before it asks
/// its address again: scans end often (each change a watched folder sees),
/// and a hosting service isn't to be asked about the same expired link at
/// every one. A file that names another address since is asked at once.
const SCAN_FAILED_FOR: Duration = Duration::from_secs(24 * 60 * 60);
/// How often a scan's walk tells the apps that listings changed, rather than
/// once a file: they fetch the library again each time.
const TELL_EVERY: Duration = Duration::from_secs(30);

/// A library whose `.strm` files a scan's walk is finding the media of
/// ([`walk`]).
#[derive(Default)]
struct Walk {
    /// Another scan ended meanwhile: the walk goes once more.
    again: bool,
    /// A file's media was found since the apps were last told.
    changed: bool,
    /// The files it is looking at now. What is found of them waits for its
    /// next word to the apps; what is found of another, opened or played
    /// meanwhile, is told at once.
    looking: HashSet<i64>,
}

#[derive(Default)]
struct Links {
    by_path: HashMap<String, Arc<Link>>,
    by_key: HashMap<String, Arc<Link>>,
}

/// Reads what `.strm` files name, for players and for the transcoder.
pub struct Relay {
    key: hmac::Key,
    /// Reaches addresses on the internet only, wherever they redirect to.
    public: reqwest::Client,
    /// Reaches any address: for one the file names on this network.
    any: reqwest::Client,
    /// The names `.strm` files gave for addresses of this network: `any`
    /// resolves them to this network only ([`Inside`]).
    inside: Arc<Mutex<HashSet<String>>>,
    links: Mutex<Links>,
    /// One look at a file's media at a time ([`ready`]).
    probing: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
    /// A file's last failed look: when, why, and through which link's key
    /// (a file that names another address since is looked at again).
    failed: Mutex<HashMap<i64, (Instant, Failed, String)>>,
    /// A file whose media a scan didn't find: when, and through which link's
    /// key ([`SCAN_FAILED_FOR`]).
    scan_failed: Mutex<HashMap<i64, (Instant, String)>>,
    /// The libraries a scan's walk is going through ([`walk`]).
    walks: Mutex<HashMap<i64, Walk>>,
    /// The addresses of the transcoder's host, and when they were looked up.
    transcoder_ips: Mutex<Option<(Instant, Vec<IpAddr>)>>,
    /// Where the transcoder reaches this server, when it isn't where the
    /// server listens ([`Relay::listen_at`]).
    address: Mutex<Option<String>>,
}

/// Whether `url` names, in numbers, an address of this network or
/// computer. One it names by a name is the resolver's to tell
/// ([`PublicOnly`]), as it connects.
fn written_as_private(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => !is_public(IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => !is_public(IpAddr::V6(ip)),
        Some(url::Host::Domain(_)) => false,
        None => true,
    }
}

/// The resolver of the client that reaches any address. A name found to be
/// of this network ([`Relay::of_network`]) resolves to this network only:
/// were it to name a host on the internet later (a name that changes what
/// it resolves to), that host could redirect to wherever it liked here,
/// its answer handed out as the video.
struct Inside(Arc<Mutex<HashSet<String>>>);

impl Resolve for Inside {
    fn resolve(&self, name: Name) -> Resolving {
        let name = name.as_str().to_ascii_lowercase();
        let held = self.0.lock().contains(&name);
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0))
                .await?
                .filter(|addr| !held || !is_public(addr.ip()))
                .collect();
            if found.is_empty() {
                return Err(format!("{name} is no longer on this network").into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

/// The client for addresses on the internet (`inside`: none), which
/// reaches nothing else, or the one that reaches any address. That one
/// follows no redirect: [`Relay::ask`] does, a hop at a time.
fn http_client(inside: Option<Arc<Mutex<HashSet<String>>>>) -> reqwest::Client {
    let mut headers = HeaderMap::new();
    // The media as it is: nothing to decompress.
    headers.insert(header::ACCEPT_ENCODING, HeaderValue::from_static("identity"));
    let redirects = match inside {
        Some(_) => reqwest::redirect::Policy::none(),
        None => reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= REDIRECTS {
                return attempt.error("too many redirects");
            }
            if written_as_private(attempt.url()) {
                return attempt.error("a redirect to this network");
            }
            attempt.follow()
        }),
    };
    let mut builder = reqwest::Client::builder()
        .redirect(redirects)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(60))
        .no_gzip()
        .default_headers(headers)
        .user_agent(concat!("Pley/", env!("CARGO_PKG_VERSION")));
    builder = match inside {
        Some(names) => builder.dns_resolver(Arc::new(Inside(names))),
        None => builder.dns_resolver(Arc::new(PublicOnly)),
    };
    builder.build().expect("http client")
}

impl Relay {
    /// With a key derived from the server's `secret.key`, so that a file's
    /// address for the transcoder stays the same from one start to the next
    /// (the transcoder keeps what it read of it by that address); a key
    /// that can't be read gives one for this run only.
    pub fn new(data_dir: &Path) -> Self {
        let secret = crate::two_step::load_key(&data_dir.join(crate::two_step::KEY_FILE)).unwrap_or_else(|_| {
            let mut secret = [0u8; 32];
            getrandom::fill(&mut secret).expect("the system's random numbers");
            secret
        });
        let inside = Arc::new(Mutex::new(HashSet::new()));
        Self {
            key: crate::two_step::derived_key(&secret, b"pley strm relay"),
            public: http_client(None),
            any: http_client(Some(inside.clone())),
            inside,
            links: Mutex::default(),
            probing: Mutex::default(),
            failed: Mutex::default(),
            scan_failed: Mutex::default(),
            walks: Mutex::default(),
            transcoder_ips: Mutex::default(),
            address: Mutex::new(None),
        }
    }

    /// Tells the transcoder to read `.strm` files' media at `base`
    /// (`http://host:port`) rather than where the server listens.
    pub fn listen_at(&self, base: &str) {
        *self.address.lock() = Some(base.trim_end_matches('/').to_owned());
    }

    /// The `.strm` file at `path` as it is now: read again only when the
    /// file changed.
    pub async fn link(&self, path: &str) -> Result<Arc<Link>, Refused> {
        let (named, known) = (std::path::PathBuf::from(path), self.links.lock().by_path.get(path).cloned());
        let read = tokio::task::spawn_blocking(move || {
            let meta = std::fs::metadata(&named).map_err(|_| Refused::Unreadable)?;
            if let Some(known) = known.filter(|k| k.size == meta.len() && k.mtime == meta.modified().ok()) {
                return Ok(Err(known));
            }
            read(&named).map(Ok)
        })
        .await
        .map_err(|_| Refused::Unreadable)??;
        let link = match read {
            Err(known) => known,
            Ok((target, size, mtime)) => {
                let tag = hmac::sign(&self.key, format!("{path}\n{}", target.key()).as_bytes());
                let link = Arc::new(Link {
                    path: path.to_owned(),
                    size,
                    mtime,
                    key: hex::encode(&tag.as_ref()[..16]),
                    target,
                    public: tokio::sync::OnceCell::new(),
                    len: AtomicU64::new(0),
                    resolved: Mutex::new(None),
                    seen: Mutex::new(None),
                    nonce: Mutex::default(),
                    read: AtomicBool::new(false),
                    // Not the oldest: another request's clean-up keeps it.
                    used: AtomicI64::new(crate::util::now()),
                });
                let mut links = self.links.lock();
                if links.by_key.len() >= LINKS_KEPT {
                    let mut oldest: Vec<_> = links.by_key.values().map(|l| l.used.load(Ordering::Relaxed)).collect();
                    oldest.sort_unstable();
                    let cut = oldest[oldest.len() / 4];
                    links.by_path.retain(|_, l| l.used.load(Ordering::Relaxed) > cut);
                    links.by_key.retain(|_, l| l.used.load(Ordering::Relaxed) > cut);
                }
                // The address a job still reads the file's last version at
                // stays, until it is the oldest.
                links.by_path.insert(path.to_owned(), link.clone());
                links.by_key.insert(link.key.clone(), link.clone());
                link
            }
        };
        link.used.store(crate::util::now(), Ordering::Relaxed);
        Ok(link)
    }

    /// Why a look at file `id`'s media through `link` failed, less than
    /// `within` ago.
    fn failed_lately(&self, id: i64, link: &Link, within: Duration) -> Option<Failed> {
        let failed = self.failed.lock();
        failed.get(&id).filter(|(at, _, key)| *key == link.key && at.elapsed() < within).map(|(_, why, _)| *why)
    }

    /// Whether a scan failed to find file `id`'s media through `link`, less
    /// than [`SCAN_FAILED_FOR`] ago.
    fn scan_failed_lately(&self, id: i64, link: &Link) -> bool {
        self.scan_failed.lock().get(&id).is_some_and(|(at, key)| *key == link.key && at.elapsed() < SCAN_FAILED_FOR)
    }

    /// Whether library `library_id`'s walk tells the apps itself that file
    /// `file_id`'s media was found ([`walk`]), being what looks at it: it
    /// then knows there is a change to tell.
    fn holds_news(&self, library_id: i64, file_id: i64) -> bool {
        match self.walks.lock().get_mut(&library_id) {
            Some(walk) if walk.looking.contains(&file_id) => {
                walk.changed = true;
                true
            }
            _ => false,
        }
    }

    /// Has library `library_id`'s walk, when one goes, hold what is found of
    /// file `file_id` (`looking`), or no longer.
    fn walk_looks_at(&self, library_id: i64, file_id: i64, looking: bool) {
        if let Some(walk) = self.walks.lock().get_mut(&library_id) {
            if looking {
                walk.looking.insert(file_id);
            } else {
                walk.looking.remove(&file_id);
            }
        }
    }

    /// Ends library `library_id`'s walk ([`walk`]), unless another scan
    /// ended while it went (`None`: it goes once more). Ended, whether it
    /// still holds a find it hasn't told the apps of. Its last word comes
    /// after its last look, so none is expected; one would be lost with the
    /// walk, nothing else telling them of it.
    fn end_walk(&self, library_id: i64) -> Option<bool> {
        let mut walks = self.walks.lock();
        match walks.get_mut(&library_id) {
            Some(walk) if walk.again => {
                walk.again = false;
                None
            }
            _ => Some(walks.remove(&library_id).is_some_and(|walk| walk.changed)),
        }
    }

    /// The file the server's own address ending in `key` is for.
    fn by_key(&self, key: &str) -> Option<Arc<Link>> {
        let link = self.links.lock().by_key.get(key).cloned()?;
        link.used.store(crate::util::now(), Ordering::Relaxed);
        Some(link)
    }

    /// Where the transcoder reads `link`'s media: an address of the
    /// server's own, which says nothing of the one the file names. It ends
    /// like that one, for what tells formats apart by their name.
    async fn address(&self, state: &AppState, link: &Link) -> Result<String, Failed> {
        self.address_named(state, link, "media").await
    }

    /// Where the transcoder probes `link`'s media for a new look at it
    /// ([`look`]): an address of that look's own. The transcoder keeps what
    /// it probed by address, and would answer for [`Relay::address`], which
    /// stays the same for as long as the file names its address, or for an
    /// earlier look's, without reading anything through this link.
    async fn look_address(&self, state: &AppState, link: &Link) -> Result<String, Failed> {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).expect("the system's random numbers");
        let nonce = hex::encode(nonce);
        let address = self.address_named(state, link, &format!("{LOOK_NAME}{nonce}")).await?;
        *link.nonce.lock() = nonce;
        link.read.store(false, Ordering::Relaxed);
        Ok(address)
    }

    async fn address_named(&self, state: &AppState, link: &Link, name: &str) -> Result<String, Failed> {
        let told = self.address.lock().clone();
        let base = match told {
            Some(base) => base,
            None => own_address(state).await.ok_or(Failed::NoWayIn)?,
        };
        let ext = link.target.extension().map(|ext| format!(".{ext}")).unwrap_or_default();
        Ok(format!("{base}/api/strm/{}/{name}{ext}", link.key))
    }

    /// Whether `url` is of this network or computer: written so in
    /// numbers, or a name held to it ([`Inside`]). A name a `.strm` file
    /// itself names (`named`) with no address on the internet is held from
    /// then on. Any other, one a redirect gives, is of the internet however
    /// it resolves: whoever answers for it could make it resolve here.
    async fn of_network(&self, url: &Url, named: bool) -> Result<bool, Failed> {
        let name = match url.host() {
            Some(url::Host::Ipv4(_) | url::Host::Ipv6(_)) => return Ok(written_as_private(url)),
            Some(url::Host::Domain(name)) => name.to_ascii_lowercase(),
            None => return Err(Failed::Refused(Refused::NotAnAddress)),
        };
        if self.inside.lock().contains(&name) {
            return Ok(true);
        }
        if !named {
            return Ok(false);
        }
        let port = url.port_or_known_default().unwrap_or(80);
        let found: Vec<SocketAddr> =
            tokio::net::lookup_host((name.as_str(), port)).await.map_err(|_| Failed::Unreachable)?.collect();
        if found.is_empty() {
            return Err(Failed::Unreachable);
        }
        let inside = !found.iter().any(|addr| is_public(addr.ip()));
        if inside {
            self.inside.lock().insert(name);
        }
        Ok(inside)
    }

    /// Asks `url` for `range` of `link`'s media. An address on the internet
    /// is asked with the client that reaches nothing else, wherever it
    /// redirects. One of this network is followed here, a hop at a time,
    /// and from its first hop to the internet on with that client: no host
    /// there leads back in, whatever address of this network led to it.
    async fn ask(
        &self,
        link: &Link,
        target_url: &Url,
        target_headers: &[(HeaderName, HeaderValue)],
        url: &Url,
        range: Option<&HeaderValue>,
    ) -> Result<reqwest::Response, Failed> {
        let public = *link
            .public
            .get_or_try_init(|| async { Ok::<_, Failed>(!self.of_network(target_url, true).await?) })
            .await?;
        let mut url = url.clone();
        for _ in 0..=REDIRECTS {
            if public || !self.of_network(&url, false).await? {
                return Self::get(&self.public, link, target_url, target_headers, &url, range).await;
            }
            let response = Self::get(&self.any, link, target_url, target_headers, &url, range).await?;
            let to = response.headers().get(header::LOCATION).and_then(|to| to.to_str().ok());
            match to.filter(|_| response.status().is_redirection()).map(|to| url.join(to)) {
                None => return Ok(response),
                Some(Ok(next)) if matches!(next.scheme(), "http" | "https") => url = next,
                Some(_) => return Err(Failed::Unreachable),
            }
        }
        Err(Failed::Unreachable)
    }

    async fn get(
        client: &reqwest::Client,
        link: &Link,
        target_url: &Url,
        target_headers: &[(HeaderName, HeaderValue)],
        url: &Url,
        range: Option<&HeaderValue>,
    ) -> Result<reqwest::Response, Failed> {
        let own_host = url.origin() == target_url.origin();
        let mut request = client.get(url.clone());
        for (name, value) in target_headers {
            if own_host || !OWN_HOST_ONLY.contains(name) {
                request = request.header(name, value);
            }
        }
        if let Some(range) = range {
            request = request.header(header::RANGE, range);
        }
        request.send().await.map_err(|err| {
            // Without the address: it may hold a password or a token.
            tracing::debug!("{}: its address didn't answer: {}", link.path, err.without_url());
            Failed::Unreachable
        })
    }

    /// Asks `link`'s address for `range` of its media (all of it without
    /// one): where it last redirected to first, while that still answers.
    async fn fetch(&self, link: &Link, range: Option<&HeaderValue>) -> Result<reqwest::Response, Failed> {
        let Target::Url { url: target_url, headers: target_headers } = &link.target else {
            return Err(Failed::NotMedia);
        };
        let answers = |status: StatusCode| {
            matches!(status, StatusCode::OK | StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE)
        };
        let resolved = link.resolved.lock().clone().filter(|(_, at)| at.elapsed() < RESOLVED_FOR);
        if let Some((url, _)) = resolved {
            match self.ask(link, target_url, target_headers, &url, range).await {
                Ok(response) if answers(response.status()) => {
                    note_size(link, &response);
                    return Ok(response);
                }
                _ => *link.resolved.lock() = None,
            }
        }
        let response = self.ask(link, target_url, target_headers, target_url, range).await?;
        if !answers(response.status()) {
            tracing::debug!("{}: its address answered {}", link.path, response.status());
            return Err(Failed::Answered(response.status()));
        }
        // Not for an address with a name and password: those are sent to
        // the address itself only, so where it leads would be asked without.
        if target_url.username().is_empty() && target_url.password().is_none() && response.url() != target_url {
            *link.resolved.lock() = Some((response.url().clone(), Instant::now()));
        }
        note_size(link, &response);
        Ok(response)
    }

    /// Why FFprobe couldn't read `link`'s media.
    async fn probe_failure(&self, link: &Link) -> Failed {
        match &link.target {
            Target::Url { .. } => {
                let first_byte = HeaderValue::from_static("bytes=0-0");
                self.fetch(link, Some(&first_byte)).await.err().unwrap_or(Failed::NotMedia)
            }
            Target::Path(path) => open_local(path).await.err().unwrap_or(Failed::NotMedia),
        }
    }

    /// `link`'s media as the answer to a request with `method` and
    /// `headers` (its `Range`), said to be `content_type`: the bytes as they
    /// come, never the remote address's own headers.
    pub async fn respond(
        &self,
        link: &Link,
        method: &Method,
        headers: &HeaderMap,
        content_type: &'static str,
    ) -> Result<Response, Failed> {
        if let Target::Path(path) = &link.target {
            let (file, meta) = open_local(path).await?;
            link.len.store(meta.len(), Ordering::Relaxed);
            return crate::api::playback::serve_open_file(
                file,
                meta,
                content_type,
                method,
                headers,
                Some("private, no-store"),
            )
            .await
            .map_err(|_| Failed::TargetUnreadable);
        }
        let head = method == Method::HEAD;
        let asked = headers.get(header::RANGE).filter(|range| is_byte_range(range));
        // A HEAD is asked as one byte: not every address answers a HEAD.
        let first_byte = HeaderValue::from_static("bytes=0-0");
        let upstream = self.fetch(link, if head { Some(&first_byte) } else { asked }).await?;
        let status = upstream.status();
        let told = |name: HeaderName| upstream.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let range = told(header::CONTENT_RANGE).and_then(|value| content_range(&value));
        let length = told(header::CONTENT_LENGTH).and_then(|value| value.parse::<u64>().ok());
        let total = match status {
            StatusCode::OK => length,
            _ => range.and_then(|(_, total)| total),
        };
        let ranges = status == StatusCode::PARTIAL_CONTENT
            || told(header::ACCEPT_RANGES).is_some_and(|unit| unit.eq_ignore_ascii_case("bytes"));

        let mut response = Response::new(Body::empty());
        let out = response.headers_mut();
        out.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
        out.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
        if ranges {
            out.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        }
        if head {
            if let Some(total) = total {
                out.insert(header::CONTENT_LENGTH, HeaderValue::from(total));
            }
            return Ok(response);
        }
        match (status, range) {
            (StatusCode::PARTIAL_CONTENT, Some((Some((first, last)), total))) => {
                let total = total.map_or_else(|| "*".to_owned(), |total| total.to_string());
                let value = format!("bytes {first}-{last}/{total}");
                out.insert(header::CONTENT_RANGE, HeaderValue::from_str(&value).map_err(|_| Failed::Unreachable)?);
                let length = (last - first).checked_add(1).ok_or(Failed::Unreachable)?;
                out.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
                *response.status_mut() = StatusCode::PARTIAL_CONTENT;
            }
            (StatusCode::RANGE_NOT_SATISFIABLE, range) => {
                let total = range.and_then(|(_, total)| total).or(link.media_len());
                if let Some(value) = total.and_then(|total| HeaderValue::from_str(&format!("bytes */{total}")).ok()) {
                    out.insert(header::CONTENT_RANGE, value);
                }
                *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
                return Ok(response);
            }
            (StatusCode::OK, _) => {
                if let Some(length) = length {
                    out.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
                }
            }
            // Part of it, with nothing to say which part.
            _ => return Err(Failed::Unreachable),
        }
        *response.body_mut() = Body::from_stream(upstream.bytes_stream());
        Ok(response)
    }
}

/// Opens the local media file named by a `.strm` path safely
/// ([`walk::open_of_its_kind`]): a link must lead to a video or audio file.
async fn open_local(path: &Path) -> Result<(std::fs::File, std::fs::Metadata), Failed> {
    let named = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        if !is_local_media(&named) {
            return Err(Failed::Refused(Refused::Unsupported));
        }
        if let Some(opened) = walk::open_of_its_kind(&named) {
            return Ok(opened);
        }
        let missing = match std::fs::symlink_metadata(&named) {
            Err(err) => err.kind() == std::io::ErrorKind::NotFound,
            Ok(meta) if meta.file_type().is_symlink() => {
                std::fs::metadata(&named).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
            }
            Ok(_) => false,
        };
        Err(if missing { Failed::Missing } else { Failed::TargetUnreadable })
    })
    .await
    .map_err(|_| Failed::TargetUnreadable)?
}

/// Keeps the media's size, when `response` says it: all of it is that
/// long, or a part of it says how long the whole is.
fn note_size(link: &Link, response: &reqwest::Response) {
    let told = |name: HeaderName| response.headers().get(name).and_then(|v| v.to_str().ok());
    let total = match response.status() {
        StatusCode::OK => told(header::CONTENT_LENGTH).and_then(|length| length.parse().ok()),
        _ => told(header::CONTENT_RANGE).and_then(content_range).and_then(|(_, total)| total),
    };
    if let Some(total) = total.filter(|total| *total > 0) {
        link.len.store(total, Ordering::Relaxed);
    }
}

/// Whether `range` asks for one range of bytes: `bytes=a-b`, `bytes=a-` or
/// `bytes=-n`. Anything else isn't passed on.
fn is_byte_range(range: &HeaderValue) -> bool {
    let Some(span) = range.to_str().ok().and_then(|value| value.trim().strip_prefix("bytes=")) else { return false };
    let Some((first, last)) = span.split_once('-') else { return false };
    let number = |text: &str| text.len() <= 19 && text.bytes().all(|b| b.is_ascii_digit());
    number(first) && number(last) && !(first.is_empty() && last.is_empty())
}

/// What a `Content-Range` says: the first and last byte it holds (none for
/// `*`), and the size of the whole, when it says.
type ContentRange = (Option<(u64, u64)>, Option<u64>);

/// `bytes first-last/total` as numbers; `bytes */total` has no span, and a
/// total of `*` isn't known.
fn content_range(value: &str) -> Option<ContentRange> {
    let (span, total) = value.trim().strip_prefix("bytes")?.trim_start().split_once('/')?;
    let total = match total.trim() {
        "*" => None,
        total => Some(total.parse().ok()?),
    };
    let span = match span.trim() {
        "*" => None,
        span => {
            let (first, last) = span.split_once('-')?;
            let (first, last): (u64, u64) = (first.trim().parse().ok()?, last.trim().parse().ok()?);
            if last < first {
                return None;
            }
            Some((first, last))
        }
    };
    Some((span, total))
}

/// The transcoder's host, when it runs elsewhere (`transcoder_url`).
fn transcoder_host(state: &AppState) -> Option<(String, u16)> {
    let url = Url::parse(state.config.transcoder_url.as_deref()?).ok()?;
    Some((url.host_str()?.trim_matches(['[', ']']).to_owned(), url.port_or_known_default()?))
}

/// The addresses of the transcoder's host (`transcoder_url`): looked up
/// again once those known are `older` than that, not for each request.
async fn transcoder_ips(state: &AppState, older: Duration) -> Vec<IpAddr> {
    let Some((host, port)) = transcoder_host(state) else { return Vec::new() };
    if let Some((at, ips)) = &*state.strm.transcoder_ips.lock()
        && at.elapsed() < older
    {
        return ips.clone();
    }
    let ips: Vec<IpAddr> = match tokio::net::lookup_host((host.as_str(), port)).await {
        Ok(found) => found.map(|addr| addr.ip().to_canonical()).collect(),
        Err(_) => Vec::new(),
    };
    if !ips.is_empty() {
        *state.strm.transcoder_ips.lock() = Some((Instant::now(), ips.clone()));
    }
    ips
}

/// Where the transcoder reaches this server: on this computer for the one
/// the server runs, else at the address this computer has towards it.
async fn own_address(state: &AppState) -> Option<String> {
    use crate::network::Kind;
    let web: Vec<SocketAddr> = state
        .network
        .listeners()
        .into_iter()
        .filter(|l| l.kind == Kind::Web && l.error.is_none() && l.address.port() != 0)
        .map(|l| l.address)
        .collect();
    let towards = match transcoder_host(state) {
        None => None,
        // No packet is sent: connecting a UDP socket only picks the route.
        Some((_, port)) => {
            let there = SocketAddr::new(*transcoder_ips(state, TRANSCODER_LOOKUP_FOR).await.first()?, port);
            let socket = std::net::UdpSocket::bind(if there.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).ok()?;
            socket.connect(there).ok()?;
            Some(socket.local_addr().ok()?.ip().to_canonical())
        }
    };
    let address = match towards {
        // Elsewhere: the listener on that address, or on all of its kind.
        // One on all IPv6 addresses takes IPv4 too, but on Windows.
        Some(ip) if !ip.is_loopback() => {
            let takes = |l: &&SocketAddr| {
                l.ip() == ip
                    || (l.ip().is_unspecified() && (l.is_ipv4() == ip.is_ipv4() || l.is_ipv6() && !cfg!(windows)))
            };
            web.iter().find(takes).map(|l| SocketAddr::new(ip, l.port()))?
        }
        // On this computer: a listener on its own name for itself or on all
        // its addresses first, else any it has.
        _ => {
            let listener = web.iter().find(|l| l.ip().is_loopback() || l.ip().is_unspecified()).or(web.first())?;
            let loopback: IpAddr =
                if listener.is_ipv4() { [127, 0, 0, 1].into() } else { std::net::Ipv6Addr::LOCALHOST.into() };
            if listener.ip().is_unspecified() { SocketAddr::new(loopback, listener.port()) } else { *listener }
        }
    };
    Some(format!("http://{address}"))
}

/// Whether a request for a file's media at the server's own address comes
/// from the transcoder: from this computer for the one the server runs,
/// from its host for one elsewhere, and through no proxy (a proxy on this
/// computer would make every request look local). The address's key is
/// what the transcoder was given; this keeps one read in a log from being
/// of use anywhere else.
async fn from_transcoder(state: &AppState, peer: Option<IpAddr>, headers: &HeaderMap) -> bool {
    const FORWARDED: [&str; 3] = ["forwarded", "x-forwarded-for", "x-real-ip"];
    if FORWARDED.iter().any(|name| headers.contains_key(*name)) {
        return false;
    }
    // Without a connection (tests), the key alone.
    let Some(peer) = peer.map(|ip| ip.to_canonical()) else { return true };
    // This computer: by its own name for itself, or (a server that listens
    // on one address only is reached there by its own transcoder too) from
    // an address it listens on.
    let own = |listener: crate::network::Listener| {
        listener.kind == crate::network::Kind::Web
            && listener.error.is_none()
            && listener.address.ip().to_canonical() == peer
    };
    if peer.is_loopback() || state.network.listeners().into_iter().any(own) {
        return true;
    }
    // A transcoder whose address changed (a container started again) is
    // looked up again, a few seconds on.
    transcoder_ips(state, TRANSCODER_LOOKUP_FOR).await.contains(&peer)
        || transcoder_ips(state, TRANSCODER_LOOKUP_AGAIN).await.contains(&peer)
}

/// `GET /api/strm/{key}/{name}`: a `.strm` file's media, for the
/// transcoder ([`input`]). No account asks: the key in the address is what
/// the transcoder was given, and only it is answered.
pub async fn relay(
    axum::extract::State(state): axum::extract::State<AppState>,
    crate::auth::PeerIp(peer): crate::auth::PeerIp,
    axum::extract::Path((key, name)): axum::extract::Path<(String, String)>,
    request: axum::extract::Request,
) -> ApiResult<Response> {
    if !on(&state) || !from_transcoder(&state, peer, request.headers()).await {
        return Err(AppError::not_found("not found"));
    }
    let link = state.strm.by_key(&key).ok_or_else(|| AppError::not_found("not found"))?;
    // A look's address is the last look's: another link made for the file
    // since (the file was written again) isn't the one being looked at.
    let look = name.strip_prefix(LOOK_NAME).map(|rest| rest.split('.').next().unwrap_or(rest));
    if look.is_some_and(|nonce| nonce.is_empty() || nonce != link.nonce.lock().as_str()) {
        return Err(AppError::not_found("not found"));
    }
    let response = state.strm.respond(&link, request.method(), request.headers(), "application/octet-stream").await?;
    if look.is_some() && response.status().is_success() {
        link.read.store(true, Ordering::Relaxed);
    }
    Ok(response)
}

/// What the transcoder is given to read `file`: its path, or for a `.strm`
/// file the server's own address for its media.
pub async fn input(state: &AppState, file: &FileRow) -> ApiResult<String> {
    if !file.is_strm() {
        return Ok(file.path.clone());
    }
    let link = link(state, file).await?;
    remote_inputs(state)?;
    Ok(state.strm.address(state, &link).await?)
}

/// Whether the administrator has `.strm` files on.
fn on(state: &AppState) -> bool {
    state.settings.get().strm_files
}

/// The link of `file`, a `.strm` file, as it names it now.
async fn link(state: &AppState, file: &FileRow) -> ApiResult<Arc<Link>> {
    if !on(state) {
        return Err(Failed::TurnedOff.into());
    }
    Ok(state.strm.link(&file.path).await.map_err(Failed::from)?)
}

/// Whether the transcoder reads an address: an older one doesn't.
fn remote_inputs(state: &AppState) -> ApiResult<()> {
    if state.transcoder.info().is_some_and(|info| info.capabilities.remote_inputs) {
        return Ok(());
    }
    Err(if state.transcoder.is_available() {
        AppError::NotImplemented("the transcoder is too old to read a .strm file's media".into())
    } else {
        AppError::Unavailable("the transcoder isn't running: try again in a moment".into())
    })
}

/// A `.strm` file's media as a player's direct play or download gets it:
/// the bytes, with ranges, said to be what the file was found to hold.
///
/// Only once FFprobe read video or audio through the very link the bytes
/// come by: the address the file names now, of the internet or of this
/// network as it was then. What a scan kept isn't enough: the file may name
/// another address since, or its name resolve elsewhere since the server
/// started, and what is there would be handed out unread.
pub async fn serve(state: &AppState, file: &FileRow, method: &Method, headers: &HeaderMap) -> ApiResult<Response> {
    let link = link(state, file).await?;
    let info = match link.seen() {
        Some((info, size)) if !link.replaced(size).await => info,
        _ => {
            find(state, file.clone(), &link, Wanted::Seen, true).await?;
            link.seen().ok_or(Failed::NotMedia)?.0
        }
    };
    let name = format!("media.{}", info.container.as_deref().unwrap_or_default());
    let content_type = match mime_guess::from_path(&name).first_raw() {
        Some(kind) if kind.starts_with("video/") || kind.starts_with("audio/") => kind,
        _ => "application/octet-stream",
    };
    Ok(state.strm.respond(&link, method, headers, content_type).await?)
}

/// The name `file` is saved under when it is downloaded: its own, or for a
/// `.strm` file its name ending as what its media is (`Film.mkv`).
pub fn download_name(file: &FileRow) -> String {
    let path = Path::new(&file.path);
    let text = |name: Option<&std::ffi::OsStr>| name.map(|n| n.to_string_lossy().into_owned());
    match file.container.as_deref().filter(|_| file.is_strm()) {
        Some(container) if !container.is_empty() && container.bytes().all(|b| b.is_ascii_alphanumeric()) => {
            format!("{}.{container}", text(path.file_stem()).unwrap_or_else(|| "file".into()))
        }
        _ => text(path.file_name()).unwrap_or_else(|| "file".into()),
    }
}

/// The `Content-Disposition` that saves a download as `name`. A header holds
/// only ASCII, so a name with other characters goes in `filename*`, UTF-8
/// and percent-encoded (RFC 6266), behind an ASCII `filename` for players
/// that read only that one.
pub fn attachment(name: &str) -> HeaderValue {
    let plain = |c: char| (c.is_ascii_graphic() && c != '"' && c != '\\') || c == ' ';
    let ascii: String = name.chars().map(|c| if plain(c) { c } else { '_' }).collect();
    let mut value = format!("attachment; filename=\"{ascii}\"");
    if ascii != name {
        value.push_str("; filename*=UTF-8''");
        for byte in name.bytes() {
            // RFC 8187's attr-char: what goes in as it is.
            if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
                value.push(char::from(byte));
            } else {
                value.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    HeaderValue::from_str(&value).unwrap_or(HeaderValue::from_static("attachment"))
}

/// `file` with what its media is: for a `.strm` file that hasn't been
/// played since it named its address, found now (the transcoder probes it
/// through the server) and kept. Any other file as it is.
pub async fn ready(state: &AppState, file: FileRow) -> ApiResult<FileRow> {
    ready_for(state, file, true).await
}

/// [`ready`], for a playback waiting for it (`urgent`: the transcoder's
/// probes of its own for those) or for a page opening.
async fn ready_for(state: &AppState, file: FileRow, urgent: bool) -> ApiResult<FileRow> {
    if !file.is_strm() {
        return Ok(file);
    }
    let link = link(state, &file).await?;
    match known(state, &file, &link).await? {
        Some(known) => Ok(known),
        None => find(state, file, &link, Wanted::Details, urgent).await,
    }
}

/// `file` with what its media is, when that is known without a look: what
/// is kept, when it is of the address the file names now, or for a file
/// that names another since its scan, what a look through `link` found.
/// Neither for a local file replaced since ([`Link::replaced`]).
async fn known(state: &AppState, file: &FileRow, link: &Link) -> sqlx::Result<Option<FileRow>> {
    let key: Option<Option<String>> = sqlx::query_scalar("SELECT link_key FROM media_files WHERE id = ?")
        .bind(file.id)
        .fetch_optional(&state.db.read)
        .await?;
    let scanned = key.flatten().is_some_and(|key| key == link.target_key());
    let found = match link.seen() {
        _ if scanned => file.media_info.is_some().then(|| file.clone()),
        Some((info, size)) => Some(described(file, &info, size)),
        None => None,
    };
    Ok(match found {
        Some(found) if link.replaced(found.size).await => None,
        found => found,
    })
}

/// What a look at a file's media is for ([`find`]).
#[derive(Clone, Copy, PartialEq)]
enum Wanted {
    /// Its details, to show or to decide a playback by: those kept do.
    Details,
    /// Its bytes handed out as they are: only a look through the link
    /// they come by does ([`serve`]).
    Seen,
}

/// Has `file`'s media looked at through `link`, one look at a time, and
/// not again for a moment where it failed.
async fn find(state: &AppState, file: FileRow, link: &Arc<Link>, wanted: Wanted, urgent: bool) -> ApiResult<FileRow> {
    let relay = &state.strm;
    let turn = relay.probing.lock().entry(file.id).or_default().clone();
    let _one_at_a_time = turn.lock().await;
    // Found by the request that had the turn before this one?
    let file = crate::catalog::file(&state.db, file.id).await?.ok_or_else(|| AppError::not_found("file not found"))?;
    let found = match (wanted, link.seen()) {
        (Wanted::Seen, Some((info, size))) => Some(described(&file, &info, size)),
        (Wanted::Seen, None) => None,
        (Wanted::Details, _) => known(state, &file, link).await?,
    };
    if let Some(found) = found {
        return Ok(found);
    }
    if let Some(failed) = relay.failed_lately(file.id, link, FAILED_FOR) {
        return Err(failed.into());
    }
    let found = look(state, &file, link, urgent).await;
    // The turns nobody waits for any more.
    relay.probing.lock().retain(|_, turn| Arc::strong_count(turn) > 1);
    match found {
        Ok(found) => {
            relay.failed.lock().remove(&file.id);
            Ok(found)
        }
        Err(Ok(failed)) => {
            let mut failures = relay.failed.lock();
            failures.retain(|_, (at, _, _)| at.elapsed() < FAILED_TO_OPEN_FOR);
            failures.insert(file.id, (Instant::now(), failed, link.key.clone()));
            Err(failed.into())
        }
        Err(Err(other)) => Err(other),
    }
}

/// Finds what the media of item `item_id`'s `.strm` files is, when it isn't
/// known yet, as someone opens the item: its page then shows the tracks and
/// the size, and a download knows what it takes. Waited for a moment only
/// (the look goes on by itself), and not tried again for a while where it
/// failed: the item opens as it is then. Whether anything was found.
pub async fn glance(state: &AppState, item_id: i64) -> bool {
    if !on(state) || !state.transcoder.info().is_some_and(|info| info.capabilities.remote_inputs) {
        return false;
    }
    let Ok(files) = crate::catalog::files_for_item(&state.db, item_id).await else { return false };
    let mut unknown = Vec::new();
    for file in files.into_iter().filter(|f| f.is_strm() && f.media_info.is_none()) {
        let Ok(link) = state.strm.link(&file.path).await else { continue };
        if state.strm.failed_lately(file.id, &link, FAILED_TO_OPEN_FOR).is_none() {
            unknown.push(file);
        }
    }
    if unknown.is_empty() {
        return false;
    }
    let state = state.clone();
    let looking = tokio::spawn(async move {
        let mut found = false;
        for file in unknown {
            found |= ready_for(&state, file, false).await.is_ok();
        }
        found
    });
    matches!(tokio::time::timeout(GLANCE, looking).await, Ok(Ok(true)))
}

/// Finds what the media of library `library_id`'s `.strm` files is, those
/// it isn't known for yet, as a scan of it ends when an administrator turned
/// that on (`strm_probe`): as [`ready`] finds it, a few files at a time and
/// none whose address failed lately. Whether anything was asked for; a
/// failure of an address is kept as a look's are, for the next scan.
pub async fn find_unknown(state: &AppState, library_id: i64) -> bool {
    use futures::StreamExt as _;
    if !finding(state) {
        return false;
    }
    let Ok(ids) = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM media_files WHERE library_id = ? AND container = 'strm' AND media_info IS NULL ORDER BY id",
    )
    .bind(library_id)
    .fetch_all(&state.db.read)
    .await
    else {
        return false;
    };
    let mut found = false;
    let mut looking = futures::stream::iter(ids)
        .map(|id| {
            let state = state.clone();
            async move { find_one(&state, id).await }
        })
        .buffer_unordered(FINDING);
    let mut told = Instant::now();
    while let Some(one) = looking.next().await {
        found |= one;
        if told.elapsed() >= TELL_EVERY {
            tell(state, library_id);
            told = Instant::now();
        }
    }
    tell(state, library_id);
    found
}

/// Has each scan that ends walk its library for what its `.strm` files play
/// ([`walk`]), when that is turned on. The walk goes on a task of its own:
/// this one keeps up with the events.
pub fn follow_scans(state: &AppState) {
    let (state, mut events) = (state.clone(), state.events.subscribe());
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(crate::events::ServerEvent::ScanFinished { library_id, .. }) => walk(&state, library_id),
                // The events it fell behind on are dropped, a scan's end
                // perhaps among them: every library is walked, as if each
                // had just been scanned.
                // Off this task, which reads on meanwhile, so as not to fall behind again.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) if finding(&state) => {
                    let state = state.clone();
                    tokio::spawn(async move { walk_all(&state).await });
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                _ => {}
            }
        }
    });
}

/// Walks every movie and TV library ([`walk`]): as the setting is turned
/// on, and when [`follow_scans`] may have missed a scan's end.
pub async fn walk_all(state: &AppState) {
    match crate::library::list_libraries(&state.db).await {
        Ok(libraries) => {
            for lib in libraries {
                if matches!(lib.kind(), crate::library::LibraryKind::Movies | crate::library::LibraryKind::Shows) {
                    walk(state, lib.id);
                }
            }
        }
        Err(err) => tracing::warn!("finding what .strm files' media are failed: {err}"),
    }
}

/// Has a walk find what library `library_id`'s `.strm` files play
/// ([`find_unknown`]), as a scan of it ends or the setting is turned on: one
/// walk a library at a time, off the caller's task, and once more when
/// another scan ends while it goes. A walk tells the apps every so often
/// that listings changed, and once at its end, not once a file.
pub fn walk(state: &AppState, library_id: i64) {
    {
        let mut walks = state.strm.walks.lock();
        if let Some(walk) = walks.get_mut(&library_id) {
            walk.again = true;
            return;
        }
        walks.insert(library_id, Walk::default());
    }
    let state = state.clone();
    tokio::spawn(async move {
        let changed = loop {
            find_unknown(&state, library_id).await;
            if let Some(changed) = state.strm.end_walk(library_id) {
                break changed;
            }
        };
        // Found after the walk last told the apps: they hear of it now.
        if changed {
            state.events.send(crate::events::ServerEvent::LibraryChanged { library_id });
        }
    });
}

/// Tells the apps that library `library_id`'s listings changed, when its
/// walk found something since it last did.
fn tell(state: &AppState, library_id: i64) {
    let changed = state.strm.walks.lock().get_mut(&library_id).is_some_and(|walk| std::mem::take(&mut walk.changed));
    if changed {
        state.events.send(crate::events::ServerEvent::LibraryChanged { library_id });
    }
}

/// Whether a scan finds what `.strm` files' media is: both settings on,
/// and a transcoder that can read an address.
fn finding(state: &AppState) -> bool {
    let settings = state.settings.get();
    settings.strm_files
        && settings.strm_probe
        && state.transcoder.info().is_some_and(|info| info.capabilities.remote_inputs)
}

/// [`find_unknown`] for file `id`: whether its address was asked for.
async fn find_one(state: &AppState, id: i64) -> bool {
    // Turned off meanwhile: the rest is left.
    if !finding(state) {
        return false;
    }
    let Ok(Some(file)) = crate::catalog::file(&state.db, id).await else { return false };
    // Known since, by a page opened while the scan ran.
    if !file.is_strm() || file.media_info.is_some() {
        return false;
    }
    let Ok(link) = state.strm.link(&file.path).await else { return false };
    if state.strm.failed_lately(file.id, &link, FAILED_TO_OPEN_FOR).is_some()
        || state.strm.scan_failed_lately(file.id, &link)
    {
        return false;
    }
    let (id, library_id) = (file.id, file.library_id);
    // What is found of it waits for the walk's next word to the apps.
    state.strm.walk_looks_at(library_id, id, true);
    let found = ready_for(state, file, false).await;
    state.strm.walk_looks_at(library_id, id, false);
    match found {
        Ok(_) => {
            state.strm.scan_failed.lock().remove(&id);
        }
        Err(why) => {
            tracing::debug!("{}: a scan didn't find what its media is: {}", link.path, why);
            // Its address failed (not the transcoder, say): later scans
            // leave it for a day.
            if state.strm.failed_lately(id, &link, FAILED_TO_OPEN_FOR).is_some() {
                let mut failed = state.strm.scan_failed.lock();
                failed.retain(|_, (at, _)| at.elapsed() < SCAN_FAILED_FOR);
                failed.insert(id, (Instant::now(), link.key.clone()));
            }
        }
    }
    true
}

/// [`ready`]'s look at `file`'s media. A failure of the address or its
/// media (remembered for a moment), or any other error.
async fn look(
    state: &AppState,
    file: &FileRow,
    link: &Arc<Link>,
    urgent: bool,
) -> Result<FileRow, Result<Failed, AppError>> {
    remote_inputs(state).map_err(Err)?;
    let address = state.strm.look_address(state, link).await.map_err(Ok)?;
    let probed = async {
        if urgent { state.transcoder.probe_now(&address).await } else { state.transcoder.probe(&address).await }
    };
    let info = match tokio::time::timeout(LOOK, probed).await {
        Ok(Ok(info)) => info,
        // FFprobe read it and found no media: what the address or file
        // answered says why, when it wasn't media at all.
        Ok(Err(TranscoderError::Api { code, .. })) if code == "ffmpeg_failed" => {
            return Err(Ok(state.strm.probe_failure(link).await));
        }
        // An address too slow to tell what it holds, as one that doesn't answer.
        Err(_) | Ok(Err(TranscoderError::Api { status: 504, .. })) => return Err(Ok(Failed::Unreachable)),
        Ok(Err(other)) => return Err(Err(other.into())),
    };
    if !info
        .streams
        .iter()
        .any(|s| matches!(s.kind, pley_transcoder_api::StreamKind::Video | pley_transcoder_api::StreamKind::Audio))
    {
        return Err(Ok(Failed::NotMedia));
    }
    // Read through this link, not answered from what a transcoder knew.
    if !link.read.load(Ordering::Relaxed) {
        return Err(Ok(Failed::NotMedia));
    }
    let size = link.media_len().and_then(|len| i64::try_from(len).ok()).unwrap_or(0);
    *link.seen.lock() = Some((Arc::new(info.clone()), size));
    save(state, file, link, &info, size).await.map_err(|err| Err(err.into()))?;
    Ok(described(file, &info, size))
}

/// `file` as its media was found to be.
fn described(file: &FileRow, info: &MediaInfo, size: i64) -> FileRow {
    let (video, audio) = (info.video(), info.default_audio());
    let mut found = file.clone();
    found.container = info.container.clone();
    found.duration_ms = info.duration_ms;
    found.bitrate = bitrate_of(info, size);
    found.width = video.and_then(|v| v.width);
    found.height = video.and_then(|v| v.height);
    found.video_codec = video.map(|v| v.codec.clone());
    found.audio_codec = audio.map(|a| a.codec.clone());
    found.media_info = serde_json::to_string(info).ok();
    found.size = size;
    found
}

/// The media's bitrate: the whole's, or without one (an address that
/// didn't say its size when it was probed) the one its size and length make.
fn bitrate_of(info: &MediaInfo, size: i64) -> Option<i64> {
    info.bitrate.or_else(|| info.duration_ms.filter(|ms| *ms > 0 && size > 0).map(|ms| size.saturating_mul(8000) / ms))
}

/// Keeps what `file`'s media was found to be, for as long as the file
/// names the address it was found at. Nothing is written, or said to the
/// apps, when it is what was kept already (a look after the server
/// started).
async fn save(state: &AppState, file: &FileRow, link: &Link, info: &MediaInfo, size: i64) -> sqlx::Result<()> {
    let (video, audio) = (info.video(), info.default_audio());
    let bitrate = bitrate_of(info, size);
    let json = serde_json::to_string(info).map_err(|err| sqlx::Error::Encode(Box::new(err)))?;
    let now = crate::util::now();
    let mut tx = state.db.write.begin().await?;
    let kept = sqlx::query(
        "UPDATE media_files SET container = ?1, duration_ms = ?2, bitrate = ?3, width = ?4, height = ?5,
            video_codec = ?6, dynamic_range = ?7, audio_codec = ?8, media_info = ?9, size = ?10, updated_at = ?11
         WHERE id = ?12 AND link_key = ?13 AND (media_info IS NOT ?9 OR size IS NOT ?10)",
    )
    .bind(&info.container)
    .bind(info.duration_ms)
    .bind(bitrate)
    .bind(video.and_then(|v| v.width))
    .bind(video.and_then(|v| v.height))
    .bind(video.map(|v| v.codec.clone()))
    .bind(video.map(|v| v.dynamic_range().as_str()))
    .bind(audio.map(|a| a.codec.clone()))
    .bind(&json)
    .bind(size)
    .bind(now)
    .bind(file.id)
    .bind(link.target_key())
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;
    if kept {
        // The item is as long as its file, as a scan has it for a file on disk.
        sqlx::query(
            "UPDATE items SET duration_ms = ?1, updated_at = ?2
             WHERE id = ?3 AND ?1 IS NOT NULL AND duration_ms IS NOT ?1",
        )
        .bind(info.duration_ms)
        .bind(now)
        .bind(file.item_id)
        .execute(&mut *tx)
        .await?;
        // Listings show an item's files (sizes, bitrates, 4K and HDR badges).
        sqlx::query(
            "INSERT INTO listing_versions (scope, id, version) VALUES ('library', ?, 1)
             ON CONFLICT (scope, id) DO UPDATE SET version = version + 1",
        )
        .bind(file.library_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    if kept {
        tracing::info!("{}: its media is {} now", file.path, info.container.as_deref().unwrap_or("known"));
        // A scan's walk through the library tells the apps itself, every so
        // often: not once a file, each of which has them fetch it again.
        if !state.strm.holds_news(file.library_id, file.id) {
            state.events.send(crate::events::ServerEvent::LibraryChanged { library_id: file.library_id });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_keeps_its_name_in_ascii_and_in_utf8() {
        assert_eq!(attachment("Film (2020).mkv"), "attachment; filename=\"Film (2020).mkv\"");
        assert_eq!(
            attachment("Amélie \"2001\".mkv"),
            "attachment; filename=\"Am_lie _2001_.mkv\"; filename*=UTF-8''Am%C3%A9lie%20%222001%22.mkv"
        );
        assert_eq!(
            attachment("千と千尋.mp4"),
            "attachment; filename=\"____.mp4\"; filename*=UTF-8''%E5%8D%83%E3%81%A8%E5%8D%83%E5%B0%8B.mp4"
        );
        assert_eq!(attachment("a\r\nb"), "attachment; filename=\"a__b\"; filename*=UTF-8''a%0D%0Ab");
    }

    fn address(text: &str) -> Result<String, Refused> {
        parse(text.as_bytes()).map(|target| match target {
            Target::Url { url, .. } => url.to_string(),
            Target::Path(path) => path.to_string_lossy().into_owned(),
        })
    }

    #[test]
    fn the_first_line_that_is_not_a_comment_is_the_address() {
        assert_eq!(address("https://media.example/film.mkv").unwrap(), "https://media.example/film.mkv");
        let commented = "\u{feff}#EXTM3U\r\n\r\n#KODIPROP:mimetype=video/mp4\r\n  http://nas.lan:8080/a%20b.mp4?t=1 \r\nhttp://other/\r\n";
        assert_eq!(address(commented).unwrap(), "http://nas.lan:8080/a%20b.mp4?t=1");
        assert_eq!(address("HTTPS://Media.Example/Film.mkv").unwrap(), "https://media.example/Film.mkv");
        assert_eq!(address("http://user:secret@host/dav/film.mkv").unwrap(), "http://user:secret@host/dav/film.mkv");
        for nothing in ["", "\n\n", "# only a comment\n"] {
            assert_eq!(address(nothing), Err(Refused::Empty), "{nothing:?}");
        }
    }

    #[test]
    fn only_http_addresses_and_local_media_paths_are_read() {
        #[cfg(not(windows))]
        let valid_paths =
            ["/mnt/media/film.mkv", "/CloudNAS/115/音乐/song.flac", "/mnt/media/episode.RMVB", "/mnt/media/film.f4v"];
        #[cfg(windows)]
        let valid_paths = [r"C:\Media\film.mkv", "D:/Cloud/115/film.mkv", "D:/Media/episode.RMVB", "D:/Media/film.f4v"];
        for path in valid_paths {
            assert_eq!(parse(path.as_bytes()), Ok(Target::Path(PathBuf::from(path))), "{path}");
        }
        let mut refused = vec![
            "/etc/passwd",
            "/var/lib/pley/pley.db",
            "/mnt/media/other.strm",
            "/mnt/media/disc.iso",
            "../episode.rmvb",
            "film.f4v",
            "file:///etc/passwd",
            "../film.mkv",
            "film.mkv",
            "rtsp://camera/stream",
            "rtmp://host/live",
            "smb://nas/media/film.mkv",
            "ftp://host/film.mkv",
            "concat:http://a|http://b",
            "plugin://plugin.video.example/?id=1",
            // A network or device path on Windows; no absolute path elsewhere.
            r"\\nas\media\film.mkv",
            r"\\?\UNC\nas\media\film.mkv",
            r"\\?\C:\Media\film.mkv",
            r"\\?\GLOBALROOT\Device\film.mkv",
            r"\\.\pipe\film.mkv",
            r"C:film.mkv",
        ];
        if cfg!(windows) {
            refused.push("//nas/media/film.mkv");
        } else {
            refused.push(r"C:\Media\film.mkv");
        }
        for other in refused {
            assert_eq!(address(other), Err(Refused::Unsupported), "{other}");
        }
        for broken in ["http://", "https://", "http://[::1/film.mkv", "http://host:port/"] {
            assert_eq!(address(broken), Err(Refused::NotAnAddress), "{broken}");
        }
        assert_eq!(parse(&[0xC3, 0x28, b'h']), Err(Refused::NotAnAddress), "not text");
        // Only the address has to be text: a comment in another encoding doesn't matter.
        let latin1 = [b"#EXTINF:-1,Am\xE9lie\r\n".as_slice(), b"http://host/film.mkv\r\n"].concat();
        assert_eq!(
            parse(&latin1),
            Ok(Target::Url { url: Url::parse("http://host/film.mkv").unwrap(), headers: Vec::new() })
        );
        assert_eq!(address(&format!("http://host/{}", "a".repeat(MAX_ADDRESS))), Err(Refused::NotAnAddress));
    }

    #[test]
    fn notepads_unicode_is_read() {
        let text = "http://host/film.mkv\r\n";
        let mut le = vec![0xFF, 0xFE];
        le.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        let mut be = vec![0xFE, 0xFF];
        be.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        for bytes in [le, be] {
            assert_eq!(
                parse(&bytes),
                Ok(Target::Url { url: Url::parse("http://host/film.mkv").unwrap(), headers: Vec::new() })
            );
        }
    }

    #[test]
    fn kodis_headers_after_the_address_are_asked_with() {
        let target = parse(
            b"http://host/film.mkv|User-Agent=VLC%2F3.0&Referer=http://site/&Host=evil&Range=bytes%3D0-&seekable=0",
        )
        .unwrap();
        let Target::Url { url, headers: parsed_headers } = &target else {
            panic!("expected URL target");
        };
        assert_eq!(url.as_str(), "http://host/film.mkv");
        let headers: Vec<(&str, &str)> =
            parsed_headers.iter().map(|(n, v)| (n.as_str(), v.to_str().unwrap())).collect();
        assert_eq!(headers, [("user-agent", "VLC/3.0"), ("referer", "http://site/")]);
        // A `|` that isn't Kodi's is the address's own.
        let plain = parse(b"http://host/a|b.mkv").unwrap();
        let Target::Url { url: plain_url, headers: plain_headers } = &plain else {
            panic!("expected URL target");
        };
        assert!(plain_headers.is_empty());
        assert_eq!(plain_url.path(), "/a|b.mkv");
        // Another address, or other headers: another key.
        assert_ne!(target.key(), parse(b"http://host/film.mkv").unwrap().key());
        assert_ne!(parse(b"http://host/film.mkv").unwrap().key(), parse(b"http://host/film2.mkv").unwrap().key());
        assert_eq!(target.key().len(), 32);
    }

    #[test]
    fn a_target_shows_its_host_only() {
        let target =
            parse(b"https://user:secret@media.example/dl/TOKEN/film.mkv?key=SECRET|Cookie=session%3DSECRET").unwrap();
        let shown = format!("{target:?}");
        assert_eq!(shown, "Target(https://media.example/…)");
        assert_eq!(target.extension().as_deref(), Some("mkv"));
        assert_eq!(parse(b"http://host/stream").unwrap().extension(), None);
        assert_eq!(parse(b"http://host/a.b/c.verylongext").unwrap().extension(), None);

        #[cfg(not(windows))]
        let local = parse(b"/CloudNAS/secret_dir/film.mkv").unwrap();
        #[cfg(windows)]
        let local = parse(br"C:\CloudNAS\secret_dir\film.mkv").unwrap();
        assert_eq!(format!("{local:?}"), "Target(path)");
        assert_eq!(local.extension().as_deref(), Some("mkv"));
        assert_eq!(local.key().len(), 32);
        assert_ne!(local.key(), parse(b"http://host/film.mkv").unwrap().key());
    }

    #[test]
    fn an_address_written_in_numbers_is_told_apart_as_it_is() {
        for private in [
            "http://127.0.0.1:7539/api/settings",
            "http://192.168.1.10/film.mkv",
            "http://10.0.0.2/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/",
            "http://[::1]/",
            "http://[fd00::1]/",
            "http://[::ffff:192.168.1.10]/",
            "http://0.0.0.0/",
        ] {
            assert!(written_as_private(&Url::parse(private).unwrap()), "{private}");
        }
        for public in ["http://93.184.216.34/film.mkv", "https://[2606:4700::1111]/", "https://media.example/film.mkv"]
        {
            assert!(!written_as_private(&Url::parse(public).unwrap()), "{public}");
        }
    }

    /// The client for addresses on the internet follows a redirect to
    /// neither an address of this computer written in numbers nor one named
    /// by a name; the client for addresses of this network follows none.
    #[tokio::test]
    async fn the_internets_client_follows_no_redirect_inside() {
        use axum::routing::get;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let to = |host: &str| {
            let location = format!("http://{host}:{}/inside", addr.port());
            get(move || async move { (StatusCode::FOUND, [(header::LOCATION, location)]) })
        };
        let app = axum::Router::new()
            .route("/numbers", to("127.0.0.1"))
            .route("/name", to("localhost"))
            .route("/inside", get(|| async { "of this network" }));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let inside = Arc::new(Mutex::new(HashSet::new()));
        let (public, any) = (http_client(None), http_client(Some(inside.clone())));
        for through in ["numbers", "name"] {
            let url = format!("http://{addr}/{through}");
            let refused = public.get(&url).send().await;
            assert!(refused.is_err(), "{through}: {:?}", refused.map(|r| r.status()));
            // The other client leaves redirects to the relay ([`Relay::ask`]).
            assert_eq!(any.get(&url).send().await.unwrap().status(), StatusCode::FOUND, "{through}");
        }
        // A name held to this network still resolves, to this network.
        inside.lock().insert("localhost".into());
        let held = any.get(format!("http://localhost:{}/inside", addr.port())).send().await.unwrap();
        assert_eq!(held.text().await.unwrap(), "of this network");
    }

    #[tokio::test]
    async fn an_address_of_this_network_is_followed_within_it() {
        use axum::routing::get;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let to = |location: String| get(move || async move { (StatusCode::FOUND, [(header::LOCATION, location)]) });
        let app = axum::Router::new()
            .route("/numbers", to(format!("http://127.0.0.1:{}/inside", addr.port())))
            .route("/name", to(format!("http://localhost:{}/inside", addr.port())))
            .route("/inside", get(|| async { "of this network" }));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let dir = tempfile::tempdir().unwrap();
        let relay = Relay::new(dir.path());
        let fetch = async |name: &str, address: String| {
            let file = dir.path().join(format!("{name}.strm"));
            std::fs::write(&file, address).unwrap();
            let link = relay.link(file.to_str().unwrap()).await.unwrap();
            Ok::<_, Failed>(relay.fetch(&link, None).await?.text().await.unwrap())
        };
        // To an address of this network written in numbers.
        assert_eq!(fetch("Numbers", format!("http://{addr}/numbers")).await.as_deref(), Ok("of this network"));
        // A name only a redirect gives is asked as one on the internet, with
        // the client that reaches nothing here.
        assert_eq!(fetch("Name", format!("http://{addr}/name")).await, Err(Failed::Unreachable));
        assert!(!relay.inside.lock().contains("localhost"));
        // A name a file gives for this network is held to it, and followed.
        let named = format!("http://localhost:{}/name", addr.port());
        assert_eq!(fetch("Named", named).await.as_deref(), Ok("of this network"));
        assert!(relay.inside.lock().contains("localhost"));
    }

    #[tokio::test]
    async fn a_span_longer_than_any_is_refused() {
        use axum::routing::get;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = axum::Router::new().route(
            "/film.mkv",
            get(|| async {
                (StatusCode::PARTIAL_CONTENT, [(header::CONTENT_RANGE, format!("bytes 0-{}/*", u64::MAX))], "x")
            }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let dir = tempfile::tempdir().unwrap();
        let relay = Relay::new(dir.path());
        let file = dir.path().join("Film.strm");
        std::fs::write(&file, format!("http://{addr}/film.mkv")).unwrap();
        let link = relay.link(file.to_str().unwrap()).await.unwrap();
        let answer = relay.respond(&link, &Method::GET, &HeaderMap::new(), "video/x-matroska").await;
        assert_eq!(answer.err(), Some(Failed::Unreachable));
    }

    #[test]
    fn a_walk_tells_as_it_ends_what_was_found_after_its_last_word() {
        let dir = tempfile::tempdir().unwrap();
        let relay = Relay::new(dir.path());
        // Nothing found since it last told the apps: it ends saying nothing.
        relay.walks.lock().insert(1, Walk::default());
        assert_eq!(relay.end_walk(1), Some(false));
        // Found after its last word: told as it ends.
        relay.walks.lock().insert(1, Walk::default());
        relay.walk_looks_at(1, 7, true);
        assert!(relay.holds_news(1, 7));
        assert!(!relay.holds_news(1, 8), "a file it isn't looking at is told of at once");
        relay.walk_looks_at(1, 7, false);
        assert_eq!(relay.end_walk(1), Some(true));
        assert!(!relay.holds_news(1, 7), "ended");
        // Another scan ended meanwhile: it goes once more, holding what it
        // found for its next word.
        relay.walks.lock().insert(1, Walk { again: true, ..Walk::default() });
        relay.walk_looks_at(1, 7, true);
        assert!(relay.holds_news(1, 7));
        assert_eq!(relay.end_walk(1), None);
        assert_eq!(relay.end_walk(1), Some(true));
        assert!(relay.walks.lock().is_empty());
    }

    #[test]
    fn one_range_of_bytes_is_passed_on() {
        for range in ["bytes=0-", "bytes=10-20", "bytes=-500", " bytes=5-5"] {
            assert!(is_byte_range(&HeaderValue::from_static(range)), "{range}");
        }
        for other in ["bytes=-", "bytes=0-1,5-6", "bytes=a-b", "items=0-1", "bytes=0", "bytes=99999999999999999999-"] {
            assert!(!is_byte_range(&HeaderValue::from_static(other)), "{other}");
        }
        assert_eq!(content_range("bytes 0-9/100"), Some((Some((0, 9)), Some(100))));
        assert_eq!(content_range("bytes 5-9/*"), Some((Some((5, 9)), None)));
        assert_eq!(content_range("bytes */100"), Some((None, Some(100))));
        for bad in ["bytes 9-0/100", "0-9/100", "bytes 0-9", "bytes a-b/c"] {
            assert_eq!(content_range(bad), None, "{bad}");
        }
    }
}
