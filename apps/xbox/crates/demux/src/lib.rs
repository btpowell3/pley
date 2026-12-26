//! Reads a video or a song into the samples Media Foundation's decoders take: Matroska, MP4,
//! MPEG-TS, AVI, MPEG program streams and the server's HLS, from an address read with byte ranges.
//!
//! The app reads files itself because the console's own readers don't say enough: they never
//! name Dolby Vision to the display, read Matroska slowly over a network, and tell nobody how
//! much they hold. The console's decoders do the decoding.

mod audio;
mod avc;
mod avi;
mod bits;
mod codecs;
mod dovi;
mod hevc;
mod hls;
mod meter;
mod mkv;
mod mp4;
mod music;
mod nal;
mod order;
mod picture;
mod ps;
mod reading;
mod search;
mod source;
mod track;
mod ts;
mod vfw;

use std::fmt;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use meter::Meter;
use reading::Reading;
use source::Reader;

/// A time or a length in units of 100 ns, Media Foundation's.
pub type Ticks = i64;

/// A second in [`Ticks`].
pub const SECOND: Ticks = 10_000_000;

/// The furthest a time may lie from 0, 28 years: arithmetic with what damaged files say holds.
pub(crate) const FAR: Ticks = 1 << 53;

/// Why something couldn't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The server didn't answer, or the connection broke: worth trying again.
    Network(String),
    /// The server refused, with its HTTP status.
    Status(u16),
    /// The file isn't what it says it is, or is damaged past reading on.
    Format(String),
    /// A container, or a feature of one, that isn't read here.
    Unsupported(String),
    /// The caller gave up ([`Fetch`] says so when its request is canceled).
    Canceled,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Network(e) => write!(f, "network: {e}"),
            Error::Status(s) => write!(f, "HTTP {s}"),
            Error::Format(e) => write!(f, "damaged: {e}"),
            Error::Unsupported(e) => write!(f, "not read here: {e}"),
            Error::Canceled => f.write_str("canceled"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Reads addresses for the demuxers: the app's own HTTP client, a file in the tests.
pub trait Fetch: Send + Sync {
    /// The bytes of `url` from `from` on, `len` of them (to the end when none).
    fn get(&self, url: &str, from: u64, len: Option<u64>) -> Result<Body>;

    /// Waits before asking a server again (for a live playlist's next segment, a segment not made
    /// yet). A client that can wake up when its reading is canceled says [`Error::Canceled`] then,
    /// and when it is asked to wait no time at all: what goes on without a request does so now and
    /// then.
    fn wait(&self, time: Duration) -> Result<()> {
        std::thread::sleep(time);
        Ok(())
    }
}

/// An answer being read.
pub struct Body {
    /// An error made of an [`Error`] is passed on as it is ([`Error::Canceled`]); any other is
    /// [`Error::Network`].
    pub read: Box<dyn Read + Send>,
    /// Where the bytes start: 0 when the server ignored the range.
    pub from: u64,
    /// The whole resource's length, when the server says.
    pub total: Option<u64>,
    pub content_type: Option<String>,
    /// The address that answered, after redirects: what a playlist's own addresses are relative to.
    pub url: String,
}

/// What is known of an address before it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A file, told by its first bytes.
    File,
    /// A master or media playlist with an end.
    Hls,
    /// A playlist that goes on growing, played from its live edge.
    LiveHls,
    /// An MPEG-TS without an end, played as it comes.
    LiveTs,
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Where to start: the first sample is the keyframe at or before it (the live edge for live).
    pub start: Ticks,
    /// Rewrite Dolby Vision profile 7 as 8.1: its enhancement layer left out and its metadata
    /// made over for a player of the base layer alone.
    pub dovi7_to_81: bool,
    /// The most bytes held of the file ahead of what was asked for.
    pub read_ahead: usize,
}

impl Default for Options {
    fn default() -> Options {
        Options { start: 0, dovi7_to_81: true, read_ahead: 8 << 20 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VideoCodec {
    H264,
    Hevc,
    Vp8,
    Vp9,
    Av1,
    Mpeg2,
    /// MPEG-4 Part 2 (DivX, Xvid).
    Mpeg4,
    /// VC-1 advanced profile.
    Vc1,
    /// VC-1 simple and main profiles (Windows Media Video 9).
    Wmv3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AudioCodec {
    Aac,
    Ac3,
    Eac3,
    TrueHd,
    Dts,
    Flac,
    Alac,
    Mp3,
    Mp2,
    Opus,
    Vorbis,
    /// Little-endian interleaved integers.
    Pcm,
    /// Little-endian interleaved floats.
    PcmFloat,
}

/// Colors as ISO/IEC 23091-2 numbers them (2: not said).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    pub full_range: bool,
}

impl Default for Color {
    fn default() -> Color {
        Color { primaries: 2, transfer: 2, matrix: 2, full_range: false }
    }
}

/// SMPTE ST 2086 and CTA-861.3 metadata, in the units HEVC's SEI and DXGI use: chromaticities in
/// 0.00002, luminances in 0.0001 cd/m², light levels in cd/m².
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hdr10 {
    pub red: (u16, u16),
    pub green: (u16, u16),
    pub blue: (u16, u16),
    pub white: (u16, u16),
    pub max_luminance: u32,
    pub min_luminance: u32,
    pub max_cll: u16,
    pub max_fall: u16,
}

/// The Dolby Vision configuration record, as it plays (8.1 for a profile 7 made over).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dovi {
    pub profile: u8,
    pub level: u8,
    /// `dv_bl_signal_compatibility_id`: 1 HDR10, 2 SDR, 4 HLG, 0 none.
    pub compatibility: u8,
    /// The profile the file holds.
    pub source_profile: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoTrack {
    pub codec: VideoCodec,
    /// The coded picture without its cropping.
    pub width: u32,
    pub height: u32,
    /// Pixel aspect ratio, width over height.
    pub par: (u32, u32),
    /// Frames a second, as a fraction, when the file says or its first samples show.
    pub fps: Option<(u32, u32)>,
    pub interlaced: bool,
    pub bit_depth: u8,
    pub profile: Option<u32>,
    pub level: Option<u32>,
    pub color: Color,
    pub hdr10: Option<Hdr10>,
    pub hdr10plus: bool,
    pub dovi: Option<Dovi>,
    /// How far the picture is to be turned clockwise to stand upright: 0, 90, 180 or 270 degrees
    /// (a phone's videos).
    pub rotation: u16,
    /// What the decoder needs before the first sample: H.264's and HEVC's parameter sets with
    /// start codes, MPEG-2's sequence header, VC-1's sequence and entry point headers…
    pub header: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioTrack {
    /// Its place among the file's audio tracks, from 0.
    pub ordinal: usize,
    pub codec: AudioCodec,
    pub sample_rate: u32,
    pub channels: u32,
    pub bits: u32,
    /// Bits a second, when known.
    pub bitrate: Option<u32>,
    /// E-AC-3 with Atmos objects (JOC), TrueHD with Atmos.
    pub atmos: bool,
    /// ISO 639, as the file says it.
    pub language: Option<String>,
    pub title: Option<String>,
    pub default: bool,
    /// What the decoder needs: AAC's AudioSpecificConfig, FLAC's `fLaC` and STREAMINFO, ALAC's
    /// magic cookie, `OpusHead`, Vorbis' three headers in Xiph lacing.
    pub header: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Track {
    Video(VideoTrack),
    Audio(AudioTrack),
}

/// What an address holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaInfo {
    /// `mkv`, `mp4`, `ts`, `avi`, `mpg`, `hls`; of songs `flac`, `mp3`, `aac`, `ac3`, `dts`, `ogg` or `wav`.
    pub container: &'static str,
    pub duration: Option<Ticks>,
    /// Tracks by the id their samples carry. Those of codecs not read here are left out.
    pub tracks: Vec<(u32, Track)>,
}

/// One access unit, as its decoder takes it: H.264 and HEVC with start codes, their parameter
/// sets before every keyframe; whole audio frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub track: u32,
    /// When it shows, on the file's timeline. A live channel's starts at 0 with the first keyframe
    /// read, or with the beginning of its playlist when it has one ([`Demuxer::window`]). Below 0
    /// for what is decoded but not to be seen or heard: an encoder's priming, frames before an
    /// edit's start.
    pub pts: Ticks,
    /// When it is decoded, where the container says.
    pub dts: Option<Ticks>,
    pub duration: Option<Ticks>,
    pub keyframe: bool,
    /// The first after a gap: the decoder's state doesn't carry over.
    pub discontinuity: bool,
    /// How much of the sound it decodes to isn't to be heard, at its start (an encoder's priming,
    /// and whatever else lies before 0) and at its end (padding), in samples of each channel at
    /// the track's rate. Songs follow each other without a gap when just this is left out.
    pub trim: (u32, u32),
    pub data: Vec<u8>,
}

/// Reads one source in its own order. Calls wait on the network: they run on a thread of their own.
pub trait Demuxer: Send {
    fn info(&self) -> &MediaInfo;

    /// Which tracks [`Demuxer::next`] gives samples of; the others are passed over.
    fn select(&mut self, video: Option<u32>, audio: Option<u32>);

    /// The next sample of a chosen track; none at the end. After [`Error::Network`] it may be
    /// asked again, and goes on where it was.
    fn next(&mut self) -> Result<Option<Sample>>;

    /// Moves to the keyframe at or before `to` and says where it landed: the next sample of the
    /// video is that keyframe, and the audio starts at or just before it.
    fn seek(&mut self, to: Ticks) -> Result<Ticks>;

    /// What changed in [`Demuxer::info`] since the last sample, once: a live channel's new
    /// format, an HLS discontinuity.
    fn changed(&mut self) -> bool {
        false
    }

    /// How far a live channel can be gone back, and the end of what there is; none for what has an
    /// end. Playing starts a little before that, and a jump to it or past it lands there too.
    fn window(&self) -> Option<(Ticks, Ticks)> {
        None
    }
}

/// Opens `url` and reads far enough to know its tracks. Until [`Demuxer::select`] is called, the
/// first video and the default audio are read.
pub fn open(fetch: Arc<dyn Fetch>, url: &str, kind: Kind, options: Options) -> Result<Box<dyn Demuxer>> {
    let options = Options { start: options.start.clamp(0, FAR), ..options };
    let meter = Arc::new(Meter::new(fetch));
    let fetch = meter.clone();
    match kind {
        Kind::File => {
            let mut reader = Reader::new(fetch, url, options.read_ahead);
            let head = reader.peek(12)?;
            if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
                let (mkv, tracks) = mkv::Mkv::open(reader, options.dovi7_to_81)?;
                return Ok(Box::new(Reading::open(mkv, tracks, options.start, meter)?));
            }
            if head
                .get(4..8)
                .is_some_and(|name| matches!(name, b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip"))
            {
                let (mp4, tracks) = mp4::Mp4::open(reader, options.dovi7_to_81)?;
                return Ok(Box::new(Reading::open(mp4, tracks, options.start, meter)?));
            }
            if head.starts_with(b"RIFF") && head.get(8..) == Some(b"AVI ") {
                let (avi, tracks) = avi::Avi::open(reader, options.dovi7_to_81)?;
                return Ok(Box::new(Reading::open(avi, tracks, options.start, meter)?));
            }
            if let Some(layout) = ts::layout(reader.peek_more(16 << 10)?) {
                let (ts, tracks) = ts::Ts::open(reader, layout, options.dovi7_to_81, false)?;
                return Ok(Box::new(Reading::open(ts, tracks, options.start, meter)?));
            }
            if let Some(first) = ps::starts(reader.peek_more(16 << 10)?) {
                let (ps, tracks) = ps::Ps::open(reader, first, options.dovi7_to_81)?;
                return Ok(Box::new(Reading::open(ps, tracks, options.start, meter)?));
            }
            let song = music::open(reader, options.start, meter)?;
            song.ok_or_else(|| Error::Unsupported("no container known here".into()))
        }
        Kind::LiveTs => {
            let mut reader = Reader::new(fetch, url, options.read_ahead).endless();
            let head = reader.peek(5 * 192)?;
            let layout = ts::layout(head).ok_or_else(|| Error::Format("no MPEG-TS".into()))?;
            let (ts, tracks) = ts::Ts::open(reader, layout, options.dovi7_to_81, true)?;
            Ok(Box::new(Reading::open(ts, tracks, 0, meter)?))
        }
        Kind::Hls | Kind::LiveHls => {
            let live = kind == Kind::LiveHls;
            let Options { start, dovi7_to_81, read_ahead } = options;
            let (hls, tracks) = hls::Hls::open(fetch, url, live, start, dovi7_to_81, read_ahead)?;
            Ok(Box::new(Reading::open(hls, tracks, if live { 0 } else { start }, meter)?))
        }
    }
}
