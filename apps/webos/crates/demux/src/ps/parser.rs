//! Takes the packets of a program stream apart: which stream each is of, and what its streams
//! turn out to be, since most files don't say.

use std::collections::VecDeque;

use crate::audio::{self, Cut};
use crate::bits::Bytes;
use crate::nal::units;
use crate::track::{Said, Stream, audio_track};
use crate::ts::{Carries, Event, Lane, Packet, Packets, carried, header, language, time};
use crate::{AudioCodec, AudioTrack, Ticks, VideoCodec, avc, codecs, hevc};

/// The numbers of the streams that aren't video or sound by themselves: the table of the others,
/// and those a DVD puts its other sounds into.
pub(super) const MAP: u8 = 0xBC;
const PRIVATE: u8 = 0xBD;

/// How much of a stream is looked at to tell what it is: from one keyframe to the next. And how
/// much of all of them together.
const LOOKED_AT: usize = 1 << 20;
const MAX_LOOKED_AT: usize = 16 << 20;

/// When what starts in a packet is shown and, if that differs, decoded.
type Time = (i64, Option<i64>);

/// Which stream a packet is of, when what is in it is due, and its data.
pub(super) struct Part<'a> {
    pub id: u32,
    pub time: Option<Time>,
    pub body: &'a [u8],
}

/// Whether a packet with this start code is one of a stream that may be read here.
pub(super) fn is_stream(code: u8) -> bool {
    matches!(code, PRIVATE | 0xC0..=0xEF)
}

/// Reads a packet, from its start code on.
pub(super) fn part(packet: &[u8]) -> Option<Part<'_>> {
    let code = *packet.get(3)?;
    if !is_stream(code) {
        return None;
    }
    let (time, body) = match packet.get(6)? >> 6 {
        2 => header(packet).map(|header| (header.time, header.body))?,
        _ => older(&packet[6..])?,
    };
    if code != PRIVATE {
        return Some(Part { id: code.into(), time, body });
    }
    // The first byte of a DVD's says which it is. Others have the sound by itself.
    let sub = *body.first()?;
    let plain = [&[0x0B, 0x77][..], &[0x7F, 0xFE], &[0xFF, 0xFE]].iter().any(|start| body.starts_with(start));
    let (sub, before) = match sub {
        _ if plain => (0, 0),
        // Its number, how many frames start here, and where the first does.
        0x80..=0x8F => (sub, 4),
        0xA0..=0xA7 => (sub, 1),
        _ => return None,
    };
    let id = u32::from(PRIVATE) << 8 | u32::from(sub);
    Some(Part { id, time, body: body.get(before..)? })
}

/// What MPEG-1 has before a packet's data.
fn older(mut data: &[u8]) -> Option<(Option<Time>, &[u8])> {
    let stuffing = data.iter().take(16).take_while(|b| **b == 0xFF).count();
    data = &data[stuffing..];
    if data.first()? >> 6 == 1 {
        data = data.get(2..)?;
    }
    match data.first()? >> 4 {
        2 => Some((Some((time(data)?, None)), &data[5..])),
        3 => Some((Some((time(data)?, Some(time(data.get(5..)?)?))), &data[10..])),
        _ if data[0] == 0x0F => Some((None, &data[1..])),
        _ => None,
    }
}

/// What a file says of one of its streams.
struct Entry {
    id: u8,
    carries: Option<Carries>,
    language: Option<String>,
}

/// The table of a file's streams, in a packet of its own.
fn map(packet: &[u8]) -> Option<Vec<Entry>> {
    let mut b = Bytes::new(packet.get(8..)?);
    let about = b.u16()?;
    b.skip(about.into())?;
    let length = usize::from(b.u16()?);
    let mut b = Bytes::new(b.take(length)?);
    let mut entries = Vec::new();
    while let (Some(kind), Some(id)) = (b.u8(), b.u8()) {
        let length = usize::from(b.u16()?);
        let about = b.take(length)?;
        entries.push(Entry { id, carries: carried(kind, about, false, false), language: language(about) });
    }
    Some(entries)
}

/// Gathers what the streams of a file are from its beginning.
#[derive(Default)]
pub(super) struct Finder {
    entries: Vec<Entry>,
    /// The beginning of each stream.
    streams: Vec<(u32, Vec<u8>)>,
    held: usize,
}

impl Finder {
    pub fn packet(&mut self, packet: &[u8]) {
        if packet.get(3) == Some(&MAP) {
            if let Some(entries) = map(packet) {
                self.entries = entries;
            }
            return;
        }
        let Some(Part { id, body, .. }) = part(packet) else { return };
        let known = self.streams.iter().position(|(known, _)| *known == id);
        let at = known.unwrap_or_else(|| {
            self.streams.push((id, Vec::new()));
            self.streams.len() - 1
        });
        let data = &mut self.streams[at].1;
        if data.len() < LOOKED_AT && self.held < MAX_LOOKED_AT {
            data.extend_from_slice(body);
            self.held += body.len();
        }
    }

    /// Whether what came so far has any video or sound in it.
    pub fn found(&self) -> bool {
        self.streams.iter().any(|(id, data)| self.carried(*id, data).is_some())
    }

    fn carried(&self, id: u32, data: &[u8]) -> Option<Carries> {
        let said =
            self.entries.iter().find(|e| u32::from(e.id) == id || id == u32::from(PRIVATE) << 8 && e.id == PRIVATE);
        match id {
            0xE0..=0xEF => pictures(data).map(Carries::Video),
            0xC0..=0xDF => sound(data, &[AudioCodec::Mp3, AudioCodec::Aac, AudioCodec::Ac3]),
            _ => match id as u8 {
                0x80..=0x87 => Some(Carries::Audio(AudioCodec::Ac3)),
                0x88..=0x8F => Some(Carries::Audio(AudioCodec::Dts)),
                0xA0..=0xA7 => Some(Carries::Lpcm),
                _ => sound(data, &[AudioCodec::Ac3, AudioCodec::Dts]),
            },
        }
        .or(said.and_then(|said| said.carries))
    }

    /// What puts the streams together, once their beginnings came.
    pub fn parser(&self, to_81: bool) -> Parser {
        let mut found: Vec<_> =
            self.streams.iter().filter_map(|(id, data)| Some((*id, self.carried(*id, data)?))).collect();
        // The video, and the sounds as a disc numbers them, whatever codec each has.
        let number = |id: u32| if id > 0xFF { id & 7 } else { id & 0x1F };
        found.sort_by_key(|(id, carries)| (!matches!(carries, Carries::Video(_)), number(*id), *id));
        let (mut lanes, mut streams, mut sounds) = (Vec::new(), Vec::new(), 0);
        for (id, carries) in found {
            let codec = match carries {
                Carries::Video(codec) => {
                    streams.push(Stream::video(id, codec, &[], Said::default(), to_81));
                    lanes.push(Reads::Frames(Box::new(Lane::of(id, carries, audio_track(AudioCodec::Aac, 0)))));
                    continue;
                }
                Carries::Audio(codec) => codec,
                Carries::Latm => AudioCodec::Aac,
                Carries::Lpcm => AudioCodec::Pcm,
                Carries::OtherSound => {
                    sounds += 1;
                    continue;
                }
            };
            let said = self.entries.iter().find(|entry| u32::from(entry.id) == id);
            let track = AudioTrack { language: said.and_then(|s| s.language.clone()), ..audio_track(codec, sounds) };
            sounds += 1;
            streams.push(Stream::audio(id, track.clone()));
            lanes.push(match carries {
                Carries::Lpcm => Reads::Numbers(Numbers::new(id, track)),
                _ => Reads::Frames(Box::new(Lane::of(id, carries, track))),
            });
        }
        Parser { lanes, events: VecDeque::from([Event::Streams(streams)]) }
    }
}

/// The codec of a stream of pictures, by the headers that are repeated in it. What it starts with
/// may be the middle of anything, so the ones that are told most surely come first.
fn pictures(data: &[u8]) -> Option<VideoCodec> {
    let has =
        |codec: VideoCodec, is: &dyn Fn(&[u8]) -> bool| units(data).any(|(a, b)| is(&data[a..b])).then_some(codec);
    has(VideoCodec::Mpeg2, &|unit| unit[0] == 0xB3 && unit.len() > 7)
        .filter(|_| codecs::mpeg2(data).is_some())
        .or_else(|| has(VideoCodec::H264, &|unit| unit[0] & 0x9F == 7 && avc::read_sequence(unit).is_some()))
        .or_else(|| has(VideoCodec::Hevc, &|unit| unit[0] == 0x42 && hevc::read_sequence(unit).is_some()))
        .or_else(|| codecs::mpeg4(data).map(|_| VideoCodec::Mpeg4))
        .or_else(|| codecs::vc1(data).map(|_| VideoCodec::Vc1))
}

/// The codec among `codecs` that several frames in a row are of.
fn sound(data: &[u8], codecs: &[AudioCodec]) -> Option<Carries> {
    const IN_A_ROW: usize = 3;
    let in_a_row = |cut: &dyn Fn(&[u8]) -> Cut| {
        // Frames are found soon, where there are any.
        (0..data.len().min(16 << 10)).any(|from| {
            let mut at = from;
            (0..IN_A_ROW).all(|_| match cut(&data[at..]) {
                Cut::Frame(frame, _) => {
                    at += frame.size;
                    true
                }
                // As many as there are.
                _ => at > from && at == data.len(),
            })
        })
    };
    let codec = codecs.iter().find(|codec| in_a_row(&|data| audio::cut(**codec, data, true)));
    let codec = codec.map(|codec| Carries::Audio(*codec));
    codec.or_else(|| in_a_row(&|data| audio::cut_loas(data, true)).then_some(Carries::Latm))
}

/// A stream being read.
enum Reads {
    Frames(Box<Lane>),
    Numbers(Numbers),
}

/// Puts the streams' packets together.
pub(super) struct Parser {
    lanes: Vec<Reads>,
    events: VecDeque<Event>,
}

impl Parser {
    pub fn packet(&mut self, packet: &[u8]) {
        let Some(Part { id, time, body }) = part(packet) else { return };
        for lane in &mut self.lanes {
            match lane {
                Reads::Frames(lane) if lane.id == id => lane.add_whole(time, body, &mut self.events),
                Reads::Numbers(numbers) if numbers.id == id => numbers.add(time, body, &mut self.events),
                _ => {}
            }
        }
    }
}

impl Packets for Parser {
    fn want(&mut self, wanted: impl Fn(u32) -> bool) {
        for lane in &mut self.lanes {
            match lane {
                Reads::Frames(lane) => lane.want(wanted(lane.id)),
                Reads::Numbers(numbers) => numbers.want(wanted(numbers.id)),
            }
        }
    }

    fn reset(&mut self) {
        for lane in &mut self.lanes {
            match lane {
                Reads::Frames(lane) => lane.reset(),
                Reads::Numbers(numbers) => numbers.reset(),
            }
        }
        self.events.retain(|event| !matches!(event, Event::Packet(_)));
    }

    fn finish(&mut self) {
        for lane in &mut self.lanes {
            if let Reads::Frames(lane) = lane {
                lane.finish(&mut self.events);
            }
        }
    }

    fn events(&mut self) -> &mut VecDeque<Event> {
        &mut self.events
    }

    fn streams(&self) -> impl Iterator<Item = (u32, bool)> + '_ {
        self.lanes.iter().map(|lane| match lane {
            Reads::Frames(lane) => (lane.id, lane.is_video()),
            Reads::Numbers(numbers) => (numbers.id, false),
        })
    }
}

/// A DVD's PCM.
struct Numbers {
    id: u32,
    track: AudioTrack,
    /// The bits of a number, as the disc has them.
    bits: u32,
    wanted: bool,
    /// What isn't whole yet, and when what comes next is due: so long after a time that was said.
    rest: Vec<u8>,
    next: Option<(i64, Ticks)>,
}

impl Numbers {
    fn new(id: u32, track: AudioTrack) -> Numbers {
        Numbers { id, track, bits: 0, wanted: true, rest: Vec::new(), next: None }
    }

    fn want(&mut self, wanted: bool) {
        if self.wanted != wanted {
            self.wanted = wanted;
            self.reset();
        }
    }

    fn reset(&mut self) {
        self.rest.clear();
        self.next = None;
    }

    fn add(&mut self, time: Option<Time>, body: &[u8], events: &mut VecDeque<Event>) {
        // How many frames start here and where the first does, its emphasis and number, how the
        // numbers are kept, and how loud they are.
        let Some((head, data)) = body.split_at_checked(6).filter(|_| self.wanted) else { return };
        let (bits, rate) = match (head[4] >> 6, head[4] >> 4 & 3) {
            (3, _) => return,
            (bits, rate) => (16 + 4 * u32::from(bits), [48_000, 96_000, 44_100, 32_000][usize::from(rate)]),
        };
        let channels = u32::from(head[4] & 7) + 1;
        if (self.bits, self.track.sample_rate, self.track.channels) != (bits, rate, channels) {
            self.reset();
            self.bits = bits;
            let track = &mut self.track;
            // 20 bits are filled up to 24.
            (track.sample_rate, track.channels, track.bits) = (rate, channels, if bits == 16 { 16 } else { 24 });
            track.bitrate = Some(rate * channels * bits);
            events.push_back(Event::Sound(self.id, track.clone()));
        }
        if let Some((pts, _)) = time {
            self.next = Some((pts, 0));
        }
        self.rest.extend_from_slice(data);
        let (made, read, samples) = made_over(&self.rest, channels as usize, bits);
        self.rest.drain(..read);
        let Some((pts, after)) = self.next.as_mut().filter(|_| samples > 0) else { return };
        let packet =
            Packet { id: self.id, pts: *pts, dts: None, after: *after, video: false, keyframe: true, data: made };
        *after += audio::samples(samples as u64, rate);
        events.push_back(Event::Packet(packet));
    }
}

/// A DVD's numbers little-endian and whole, how many bytes of `data` that were, and how many
/// samples of each channel. Those longer than 16 bits come in groups of two samples: first the
/// high 16 bits of each, then what is left of each.
fn made_over(data: &[u8], channels: usize, bits: u32) -> (Vec<u8>, usize, usize) {
    if bits == 16 {
        let whole = data.len() - data.len() % (2 * channels);
        let made = data[..whole].as_chunks::<2>().0.iter().flat_map(|b| [b[1], b[0]]).collect();
        return (made, whole, whole / (2 * channels));
    }
    let count = 2 * channels;
    let group = 2 * count + if bits == 20 { channels } else { count };
    let mut made = Vec::with_capacity(data.len() / group * count * 3);
    for group in data.chunks_exact(group) {
        let (high, low) = group.split_at(2 * count);
        for n in 0..count {
            let low = match (bits, n % 2) {
                (24, _) => low[n],
                (_, 0) => low[n / 2] & 0xF0,
                _ => low[n / 2] << 4,
            };
            made.extend([low, high[2 * n + 1], high[2 * n]]);
        }
    }
    let groups = data.len() / group;
    (made, groups * group, groups * 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_before_a_packets_data() {
        let time = [0x21, 0x00, 0x07, 0xD8, 0x61];
        let body = [1, 2, 3];
        let packet = |code: u8, head: &[u8]| [&[0, 0, 1, code, 0, 0][..], head, &body].concat();
        let read = |packet: &[u8]| part(packet).map(|p| (p.id, p.time, p.body.to_vec()));
        let pts = 0x3 << 15 | 0xD8 << 7 | 0x30;
        let stuffed = [&[0xFF, 0xFF, 0x60, 0x20][..], &time].concat();
        assert_eq!(read(&packet(0xE0, &stuffed)), Some((0xE0, Some((pts, None)), body.to_vec())));
        let both = [&[0x31][..], &time[1..], &[0x11], &time[1..]].concat();
        assert_eq!(read(&packet(0xC1, &both)), Some((0xC1, Some((pts, Some(pts))), body.to_vec())));
        assert_eq!(read(&packet(0xC1, &[0x0F])), Some((0xC1, None, body.to_vec())));
        assert_eq!(read(&packet(0xC1, &[0x81, 0x80, 5, 0x21, 0, 7, 0xD8, 0x61])).unwrap().1, Some((pts, None)));
        assert!(read(&packet(0xC1, &[0xFF; 20])).is_none());
        assert!(read(&packet(0xBE, &[0x0F])).is_none(), "padding");
        for short in 0..12 {
            read(&packet(0xE0, &both)[..short]);
        }
    }

    #[test]
    fn a_table_of_the_streams() {
        let entries = [0x1B, 0xE0, 0, 0, 0x0F, 0xC0, 0, 6, 0x0A, 4, b'd', b'e', b'u', 0, 0x81, 0xBD, 0, 0];
        let table = [&[0, 0, 1, MAP, 0, 28, 0xE0, 0xFF, 0, 0, 0, entries.len() as u8][..], &entries, &[0; 4]].concat();
        let found = map(&table).unwrap();
        let carries: Vec<_> = found.iter().map(|e| (e.id, e.carries.unwrap())).collect();
        use Carries::*;
        assert_eq!(
            carries,
            [(0xE0, Video(VideoCodec::H264)), (0xC0, Audio(AudioCodec::Aac)), (0xBD, Audio(AudioCodec::Ac3))]
        );
        assert_eq!(found[1].language.as_deref(), Some("deu"));
        assert!(map(&table[..20]).is_none());
    }

    #[test]
    fn numbers_of_a_dvd() {
        assert_eq!(made_over(&[1, 2, 3, 4, 5, 6], 2, 16), (vec![2, 1, 4, 3], 4, 1));
        // Two samples of two channels: 0x112233, 0x445566, 0x778899 and 0xAABBCC.
        let group = [0x11, 0x22, 0x44, 0x55, 0x77, 0x88, 0xAA, 0xBB, 0x33, 0x66, 0x99, 0xCC, 1];
        let made = vec![0x33, 0x22, 0x11, 0x66, 0x55, 0x44, 0x99, 0x88, 0x77, 0xCC, 0xBB, 0xAA];
        assert_eq!(made_over(&group, 2, 24), (made, 12, 2));
        // 0x11223, 0x44556, 0x77889 and 0xAABBC.
        let group = [0x11, 0x22, 0x44, 0x55, 0x77, 0x88, 0xAA, 0xBB, 0x36, 0x9C];
        let made = vec![0x30, 0x22, 0x11, 0x60, 0x55, 0x44, 0x90, 0x88, 0x77, 0xC0, 0xBB, 0xAA];
        assert_eq!(made_over(&group, 2, 20), (made, 10, 2));
    }
}
