//! A track as it is read: what its container says of it, what its own stream says, and how its
//! samples are made into what Media Foundation takes.

use memchr::memmem;

use crate::codecs::{self, OBU_DELIMITER, OBU_SEQUENCE};
use crate::nal::{START_CODE, Units};
use crate::picture::{self, Messages, Picture, frame_rate};
use crate::{AudioCodec, AudioTrack, Color, Dovi, Hdr10, Track, VideoCodec, VideoTrack};
use crate::{SECOND, Ticks, audio, avc, dovi, hevc};

/// What a container says of its video, each thing only where it does.
#[derive(Clone, Debug, Default)]
pub(crate) struct Said {
    pub width: u32,
    pub height: u32,
    pub par: Option<(u32, u32)>,
    pub fps: Option<(u32, u32)>,
    pub interlaced: Option<bool>,
    pub color: Color,
    pub hdr10: Option<Hdr10>,
    pub dovi: Option<Dovi>,
    pub profile: Option<u32>,
    pub level: Option<u32>,
    pub bit_depth: Option<u8>,
    pub rotation: u16,
}

/// How a track's samples become what its decoder takes.
enum Making {
    /// As they are.
    None,
    /// H.264 and HEVC.
    Units(Units),
    Av1,
    /// Codecs whose header goes before every keyframe that has none.
    Headed,
    /// VC-1's frames, which Matroska may keep without their start codes.
    Vc1,
    /// Big-endian PCM of this many bytes a sample.
    Swapped(usize),
    /// PCM of one byte with a sign, which decoders take without.
    Signed,
}

/// A track being read.
pub(crate) struct Stream {
    pub id: u32,
    pub track: Track,
    making: Making,
    said: Said,
    picture: Option<Picture>,
    messages: Messages,
    to_81: bool,
    /// How much sound before a jump's place its decoder needs to sound right there.
    pub preroll: Ticks,
    /// Its first sample was looked at.
    pub learned: bool,
    /// Its container marks its keyframes: it marked one.
    pub marked: bool,
    /// Of sound: where it begins, all before that being priming.
    pub begin: Ticks,
    /// Where it ends when its last samples hold more, and how much of the end of the very next
    /// sample is padding, as containers say one or the other.
    pub end: Option<Ticks>,
    pub padding: Ticks,
    /// Where its next sample starts if nothing is missing, in samples of each channel: truer
    /// than a container's rounded times.
    next: Option<i64>,
    vorbis: Option<audio::Vorbis>,
}

/// What tells how long Vorbis' packets last.
fn vorbis(track: &AudioTrack) -> Option<audio::Vorbis> {
    if track.codec == AudioCodec::Vorbis { audio::Vorbis::new(&track.header) } else { None }
}

impl Stream {
    /// A video track. `config` is what the container keeps for the decoder: `avcC`, `hvcC` or
    /// `av1C`, else the stream's own headers.
    pub fn video(id: u32, codec: VideoCodec, config: &[u8], said: Said, to_81: bool) -> Stream {
        let mut header = Vec::new();
        let mut length_size = 0;
        let mut found = None;
        let mut messages = Messages::default();
        match codec {
            VideoCodec::H264 | VideoCodec::Hevc => {
                let coded = config.starts_with(&[0, 0, 1]) || config.starts_with(&START_CODE) || config.is_empty();
                let read = if codec == VideoCodec::H264 { avc::config } else { hevc::config };
                match read(config) {
                    Some((size, sets)) if !coded => (length_size, header) = (size, sets),
                    _ => header = config.to_vec(),
                }
                let learned = picture::learn(codec, &header);
                (found, messages) = (learned.picture, learned.messages);
            }
            VideoCodec::Av1 => {
                header = config.get(4..).unwrap_or_default().to_vec();
                (found, messages) = codecs::av1(&header);
            }
            VideoCodec::Mpeg2 => {
                header = config.to_vec();
                found = codecs::mpeg2(config);
            }
            VideoCodec::Mpeg4 => {
                header = config.to_vec();
                found = codecs::mpeg4(config);
            }
            VideoCodec::Vc1 => {
                // Some containers put a byte before the start code.
                let from = memchr::memmem::find(config, &[0, 0, 1]).unwrap_or(0);
                header = config[from..].to_vec();
                found = codecs::vc1(&header);
            }
            VideoCodec::Wmv3 => header = config.to_vec(),
            VideoCodec::Vp8 | VideoCodec::Vp9 => {}
        }
        let making = match codec {
            VideoCodec::H264 | VideoCodec::Hevc => {
                Making::Units(Units { codec, length_size, header: header.clone(), to_81: None })
            }
            VideoCodec::Av1 => Making::Av1,
            VideoCodec::Mpeg2 | VideoCodec::Mpeg4 => Making::Headed,
            VideoCodec::Vc1 => Making::Vc1,
            _ => Making::None,
        };
        let track = VideoTrack {
            codec,
            width: 0,
            height: 0,
            par: (1, 1),
            fps: None,
            interlaced: false,
            bit_depth: 8,
            profile: None,
            level: None,
            color: Color::default(),
            hdr10: None,
            hdr10plus: false,
            dovi: None,
            rotation: said.rotation,
            header,
        };
        let track = Track::Video(track);
        let mut stream = Stream {
            id,
            track,
            making,
            said,
            picture: found,
            messages,
            to_81,
            ..Stream::audio(id, audio_track(AudioCodec::Pcm, 0))
        };
        stream.describe();
        stream
    }

    pub fn audio(id: u32, track: AudioTrack) -> Stream {
        Stream {
            vorbis: vorbis(&track),
            id,
            track: Track::Audio(track),
            making: Making::None,
            said: Said::default(),
            picture: None,
            messages: Messages::default(),
            to_81: false,
            preroll: 0,
            learned: false,
            marked: false,
            begin: 0,
            end: None,
            padding: 0,
            next: None,
        }
    }

    /// The next sample may start anywhere.
    pub fn after_gap(&mut self) {
        self.next = None;
        self.vorbis.iter_mut().for_each(audio::Vorbis::after_gap);
    }

    /// How long a sample of sound at `pts` is heard, and what of it isn't (see [`Sample::trim`]).
    /// None when all of it is padding.
    pub fn heard(&mut self, pts: Ticks, said: Option<Ticks>, data: &[u8]) -> Option<(Option<Ticks>, (u32, u32))> {
        let padding = std::mem::take(&mut self.padding);
        let Track::Audio(track) = &self.track else { return Some((said, (0, 0))) };
        let rate = track.sample_rate;
        let length = match &mut self.vorbis {
            Some(vorbis) => vorbis.samples(data).map(|samples| audio::samples(u64::from(samples), rate)),
            None => audio_duration(track, data),
        };
        let Some(length) = length.or(said).filter(|_| rate > 0) else {
            return Some((said, (0, 0)));
        };
        let holds = audio::count(length, rate);
        let rounded = audio::count(pts, rate);
        let from = self.next.filter(|next| (next - rounded).abs() <= i64::from(rate / 500)).unwrap_or(rounded);
        // What only prepares the next frame says nothing of when that starts.
        self.next = (holds > 0).then_some(from + holds);
        let past = self.end.map_or(0, |end| from + holds - audio::count(end, rate));
        let last = past.max(audio::count(padding, rate)).clamp(0, holds);
        let first = (audio::count(self.begin, rate) - from).clamp(0, holds - last);
        if last == holds && holds > 0 {
            return None;
        }
        let duration = audio::samples((holds - last) as u64, rate);
        Some((Some(duration), (first as u32, last as u32)))
    }

    /// Big-endian PCM, made little-endian.
    pub fn swapped(mut self, bytes: usize) -> Stream {
        if bytes > 1 {
            self.making = Making::Swapped(bytes);
        }
        self
    }

    /// PCM of one byte with a sign, made one without.
    pub fn signed(mut self) -> Stream {
        self.making = Making::Signed;
        self
    }

    /// Sound turned out to be `track`.
    pub fn became(&mut self, track: AudioTrack) {
        self.vorbis = vorbis(&track);
        self.track = Track::Audio(track);
    }

    /// Whether `other`, of the same id, is still this one.
    pub fn goes_on_as(&self, other: &Stream) -> bool {
        match (&self.track, &other.track) {
            (Track::Video(a), Track::Video(b)) => a.codec == b.codec && self.said.dovi == other.said.dovi,
            (Track::Audio(a), Track::Audio(b)) => {
                let alike = |codec| matches!(codec, AudioCodec::Ac3 | AudioCodec::Eac3);
                let alike = a.codec == b.codec || alike(a.codec) && alike(b.codec);
                alike && (a.ordinal, &a.language) == (b.ordinal, &b.language)
            }
            _ => false,
        }
    }

    pub fn is_video(&self) -> bool {
        matches!(self.track, Track::Video(_))
    }

    /// Adds to what the container says, where it said nothing.
    pub fn also_said(&mut self, also: &Said) {
        self.said.dovi = self.said.dovi.or(also.dovi);
        if self.said.color.transfer == 2 {
            self.said.color = also.color;
        }
        self.said.fps = self.said.fps.or(also.fps);
        self.describe();
    }

    /// Whether enough is known of it to be played.
    pub fn described(&self) -> bool {
        match &self.track {
            Track::Video(video) => video.width > 0,
            Track::Audio(audio) => audio.sample_rate > 0,
        }
    }

    /// Whether the frame rate is still to be measured.
    pub fn without_rate(&self) -> bool {
        matches!(&self.track, Track::Video(v) if v.fps.is_none())
    }

    pub fn measured(&mut self, fps: Option<(u32, u32)>) {
        if let Track::Video(video) = &mut self.track {
            video.fps = video.fps.or(fps);
        }
    }

    /// Settles the video track from everything known: the stream itself knows its picture best,
    /// the container how it is to be shown.
    fn describe(&mut self) {
        let Track::Video(video) = &mut self.track else { return };
        let said = &self.said;
        let own = self.picture.as_ref();
        (video.width, video.height) = own.map_or((said.width, said.height), |p| (p.width, p.height));
        video.par = said.par.or(own.and_then(|p| p.par)).unwrap_or((1, 1));
        video.fps = said.fps.or(own.and_then(|p| p.fps).and_then(plausible)).or(video.fps);
        video.interlaced = said.interlaced.unwrap_or(own.is_some_and(|p| p.interlaced));
        video.bit_depth = own.map(|p| p.bit_depth).or(said.bit_depth).unwrap_or(8);
        video.profile = own.and_then(|p| p.profile).or(said.profile);
        video.level = own.and_then(|p| p.level).or(said.level);
        let mine = own.map(|p| p.color).unwrap_or_default();
        let or = |mine: u8, said: u8| if mine == 2 { said } else { mine };
        video.color = Color {
            primaries: or(mine.primaries, said.color.primaries),
            transfer: or(self.messages.transfer.unwrap_or(mine.transfer), said.color.transfer),
            matrix: or(mine.matrix, said.color.matrix),
            full_range: mine.full_range || own.is_none() && said.color.full_range,
        };
        video.hdr10 = self.messages.hdr10(said.hdr10);
        video.hdr10plus = self.messages.hdr10plus;
        video.dovi = said.dovi.map(|d| dovi::as_played(d, self.to_81));
        if let Making::Units(units) = &mut self.making {
            let to_81 = self.to_81 && said.dovi.is_some_and(|d| d.source_profile == 7);
            if to_81 != units.to_81.is_some() {
                units.to_81 = to_81.then(Default::default);
            }
        }
    }

    /// Makes a sample of what the container holds, and says whether it is a keyframe: as the
    /// container says or, as long as it never said so of any, as the picture itself shows.
    pub fn sample(&mut self, mut data: Vec<u8>, mut keyframe: bool) -> (Vec<u8>, bool) {
        self.marked |= keyframe;
        let mut header = &[][..];
        if let Track::Video(video) = &self.track {
            header = &video.header;
            // Those that are made over are looked at then.
            if !self.marked && !matches!(self.making, Making::Units(_)) {
                keyframe = codecs::is_keyframe(video.codec, &data, false);
            }
        }
        match &mut self.making {
            Making::None => {}
            Making::Units(units) => return units.sample(data, keyframe, !self.marked),
            Making::Av1 => {
                if keyframe
                    && !header.is_empty()
                    && let Some(at) = av1_header_place(&data)
                {
                    data.splice(at..at, header.iter().copied());
                }
            }
            Making::Headed => {
                if keyframe && header.get(..4).is_some_and(|start| !data.starts_with(start)) {
                    data.splice(0..0, header.iter().copied());
                }
            }
            Making::Vc1 => {
                if !data.starts_with(&[0, 0, 1]) {
                    data.splice(0..0, [0, 0, 1, 0x0D]);
                }
                if keyframe && data.get(3) != Some(&0x0F) {
                    data.splice(0..0, header.iter().copied());
                }
            }
            Making::Swapped(bytes) => {
                for sample in data.chunks_exact_mut(*bytes) {
                    sample.reverse();
                }
            }
            Making::Signed => data.iter_mut().for_each(|sample| *sample ^= 0x80),
        }
        (data, keyframe)
    }

    /// Learns from a track's first sample, already made over, what its container left out or got
    /// wrong. Whether anything a decoder is chosen by changed.
    pub fn learn(&mut self, sample: &[u8], keyframe: bool) -> bool {
        let before = self.track.clone();
        match &mut self.track {
            Track::Audio(track) => {
                self.learned = true;
                learn_audio(track, sample);
            }
            Track::Video(video) => {
                if !keyframe {
                    return false;
                }
                self.learned = true;
                match video.codec {
                    VideoCodec::H264 | VideoCodec::Hevc => {
                        let learned = picture::learn(video.codec, sample);
                        if learned.picture.is_some() {
                            self.picture = learned.picture;
                            // Sets the stream repeats only in part leave the container's whole, and
                            // so do those that were just put there.
                            let own = learned.complete && memmem::find(sample, &video.header).is_none();
                            if video.header.is_empty() || own {
                                video.header.clone_from(&learned.header);
                                if let Making::Units(units) = &mut self.making {
                                    units.header = learned.header;
                                }
                            }
                        }
                        let kept = self.messages;
                        self.messages = learned.messages;
                        self.messages.mastering = learned.messages.mastering.or(kept.mastering);
                        self.messages.light = learned.messages.light.or(kept.light);
                    }
                    VideoCodec::Av1 => {
                        let (picture, messages) = codecs::av1(sample);
                        self.picture = picture.or(self.picture.take());
                        self.messages = messages;
                        if video.header.is_empty()
                            && let Some((_, from, body)) = codecs::obus(sample).find(|(kind, ..)| *kind == OBU_SEQUENCE)
                        {
                            video.header = sample[from..body.end].to_vec();
                        }
                    }
                    VideoCodec::Vp9 => self.picture = codecs::vp9(sample).or(self.picture.take()),
                    VideoCodec::Mpeg2 => {
                        self.picture = codecs::mpeg2(sample).or(self.picture.take());
                        if video.header.is_empty()
                            && let Some(end) = headers_end(sample, |code| matches!(code, 0xB3 | 0xB5 | 0xB2), 0xB3)
                        {
                            video.header = sample[..end].to_vec();
                        }
                    }
                    VideoCodec::Mpeg4 => {
                        self.picture = codecs::mpeg4(sample).or(self.picture.take());
                        if video.header.is_empty()
                            && self.picture.is_some()
                            && let Some(end) = headers_end(sample, |code| code != 0xB6 && code != 0xB3, 0xB0)
                        {
                            video.header = sample[..end].to_vec();
                        }
                    }
                    VideoCodec::Vc1 => {
                        self.picture = codecs::vc1(sample).or(self.picture.take());
                        if video.header.is_empty()
                            && let Some(end) = headers_end(sample, |code| matches!(code, 0x0F | 0x0E), 0x0F)
                        {
                            video.header = sample[..end].to_vec();
                        }
                    }
                    VideoCodec::Vp8 | VideoCodec::Wmv3 => {}
                }
                self.describe();
            }
        }
        match (&self.track, before) {
            (Track::Video(now), Track::Video(mut before)) => {
                // Decoders take new parameter sets as they come.
                before.header.clone_from(&now.header);
                *now != before
            }
            (now, before) => *now != before,
        }
    }
}

/// Where the headers a sample starts with (`first`, and what `belongs`) end.
fn headers_end(sample: &[u8], belongs: impl Fn(u8) -> bool, first: u8) -> Option<usize> {
    let mut found = false;
    for (from, _) in crate::nal::units(sample) {
        let code = sample[from];
        found |= code == first;
        if found && !belongs(code) {
            let start = from - 3;
            return Some(if start > 0 && sample[start - 1] == 0 { start - 1 } else { start });
        }
    }
    None
}

/// A frame rate a header may say without being asked twice: some name the clock instead.
fn plausible((frames, seconds): (u32, u32)) -> Option<(u32, u32)> {
    let rate = f64::from(frames) / f64::from(seconds);
    if (5.0..=300.0).contains(&rate) { frame_rate(1.0 / rate) } else { None }
}

/// Where AV1's sequence header goes in a keyframe: after its delimiter. None when it has its own.
fn av1_header_place(data: &[u8]) -> Option<usize> {
    for (kind, from, _) in codecs::obus(data) {
        match kind {
            OBU_DELIMITER => {}
            OBU_SEQUENCE => return None,
            _ => return Some(from),
        }
    }
    None
}

/// A track of `codec` its container says nothing else of yet.
pub(crate) fn audio_track(codec: AudioCodec, ordinal: usize) -> AudioTrack {
    AudioTrack {
        ordinal,
        codec,
        sample_rate: 0,
        channels: 0,
        bits: 0,
        bitrate: None,
        atmos: false,
        language: None,
        title: None,
        default: false,
        header: Vec::new(),
    }
}

/// How long a sample of `track` lasts, as it says itself.
pub(crate) fn audio_duration(track: &AudioTrack, sample: &[u8]) -> Option<Ticks> {
    let ticks = match track.codec {
        AudioCodec::Aac => audio::aac_config(&track.header)?.duration(),
        AudioCodec::Ac3 | AudioCodec::Eac3 => {
            // An independent substream's frames follow each other; those that depend on them add none.
            let (mut at, mut ticks) = (0, 0);
            while let Some((frame, _, dependent)) = sample.get(at..).and_then(audio::ac3) {
                ticks += if dependent { 0 } else { frame.duration() };
                at += frame.size;
            }
            ticks
        }
        AudioCodec::Dts => audio::dts(sample)?.duration(),
        AudioCodec::TrueHd => {
            audio::samples(40, if track.sample_rate.is_multiple_of(11_025) { 44_100 } else { 48_000 })
        }
        AudioCodec::Mp3 | AudioCodec::Mp2 => audio::mpeg_audio(sample)?.0.duration(),
        AudioCodec::Opus => audio::samples(u64::from(audio::opus_samples(sample)?), 48_000),
        AudioCodec::Pcm | AudioCodec::PcmFloat => {
            let frame = (track.channels * track.bits.div_ceil(8)).max(1);
            audio::samples(sample.len() as u64 / u64::from(frame), track.sample_rate)
        }
        AudioCodec::Flac => audio::samples(u64::from(audio::flac_frame(sample)?.0), track.sample_rate),
        AudioCodec::Alac => {
            let samples = audio::alac_short(sample).or_else(|| crate::bits::be32(&track.header, 0))?;
            audio::samples(u64::from(samples), track.sample_rate)
        }
        // Takes the packet before as well.
        AudioCodec::Vorbis => return None,
    };
    (1..10 * SECOND).contains(&ticks).then_some(ticks)
}

/// Fills in an audio track from one of its frames, which knows best.
pub(crate) fn learn_audio(track: &mut AudioTrack, sample: &[u8]) {
    let frame = match track.codec {
        AudioCodec::Ac3 | AudioCodec::Eac3 => {
            let Some((_, frame, enhanced)) = audio::ac3_unit(sample, true) else { return };
            track.codec = if enhanced { AudioCodec::Eac3 } else { AudioCodec::Ac3 };
            frame
        }
        AudioCodec::Dts => {
            let Some(frame) = audio::dts(sample) else { return };
            frame
        }
        AudioCodec::TrueHd => {
            let Some((_, Some(frame))) = audio::truehd(sample) else { return };
            frame
        }
        AudioCodec::Mp2 | AudioCodec::Mp3 => {
            let Some((frame, layer)) = audio::mpeg_audio(sample) else { return };
            track.codec = if layer == 3 { AudioCodec::Mp3 } else { AudioCodec::Mp2 };
            frame
        }
        _ => return,
    };
    track.atmos |= frame.atmos;
    match track.codec {
        // DTS-HD's extension may hold more channels, at a higher rate, than the core says.
        AudioCodec::Dts => {
            track.channels = track.channels.max(frame.channels);
            track.sample_rate = track.sample_rate.max(frame.sample_rate);
            if frame.size <= 4096 && track.bitrate.is_none() {
                track.bitrate = frame.bitrate;
            }
        }
        AudioCodec::TrueHd => (track.channels, track.sample_rate) = (frame.channels, frame.sample_rate),
        _ => {
            (track.channels, track.sample_rate) = (frame.channels, frame.sample_rate);
            track.bitrate = track.bitrate.or(frame.bitrate);
        }
    }
}

/// The frame rate a frame's length in nanoseconds stands for.
pub(crate) fn rate_of_nanos(nanos: u64) -> Option<(u32, u32)> {
    frame_rate(nanos as f64 / 1e9)
}
