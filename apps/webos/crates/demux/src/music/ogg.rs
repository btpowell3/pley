//! Ogg: Opus, Vorbis and FLAC in pages, each with the number of its last sample. A file may hold
//! several streams one behind the other ("chained"): songs that were joined, or a radio's, which
//! begins another with every song.

use std::ops::Range;

use super::{ID, NEAR};
use crate::audio::{self, Vorbis, count};
use crate::reading::{Container, Tracks};
use crate::source::Reader;
use crate::track::{Stream, audio_track};
use crate::{AudioCodec, AudioTrack, Error, FAR, Result, SECOND, Ticks, Track, search};

const HEADER: usize = 27;
/// The longest packet believed, tags with pictures in them among them.
const MAX_PACKET: usize = 16 << 20;
/// How far is read for the headers.
const MAX_START: u64 = 32 << 20;
/// How far the next page may be when something is damaged.
const MAX_LOST: u64 = 4 << 20;
/// How much of the end is read for the last page: as long as one gets.
const TAIL: u64 = 64 << 10;

/// How many of a file's streams are remembered, to go back to, and how many that begin together
/// are told apart from those that come later.
const MAX_LINKS: usize = 10_000;
const MAX_BESIDE: usize = 100;

const CONTINUES: u8 = 1;
const FIRST: u8 = 2;
const LAST: u8 = 4;

struct Page {
    /// Where in the file it starts.
    at: u64,
    flags: u8,
    /// The number of the last sample whose packet ends here.
    last: Option<i64>,
    serial: u32,
    /// Where each packet, or the part of one, lies in `data`; whether the last one ends here.
    parts: Vec<Range<usize>>,
    whole: bool,
    data: Vec<u8>,
}

/// One of the streams that come one behind the other.
struct Link {
    track: AudioTrack,
    serial: u32,
    /// The streams that begin with it, itself among them: their pages lie between its own.
    beside: Vec<u32>,
    /// What Vorbis' packets last is told by the one before.
    vorbis: Option<Vorbis>,
    /// The number of the first packet's first sample, once a page said it, and of the sample that
    /// is heard first.
    start: Option<i64>,
    base: i64,
    /// Where its first page is, and the first one with sound.
    at: u64,
    first: u64,
    /// When it begins.
    began: Ticks,
}

pub(crate) struct Ogg {
    reader: Reader,
    /// The stream being read.
    link: Link,
    /// Where the first page of each that was come to is, and when it begins.
    links: Vec<(u64, Ticks)>,
    /// How long the file is, as far as one stream tells.
    duration: Option<Ticks>,
    /// Where the sound that was read so far ends.
    until: Ticks,
    /// The beginning of a packet that goes on on the next page.
    begun: Option<Vec<u8>>,
    /// The number of the next packet's first sample.
    next: Option<i64>,
}

/// Reads the next page; none at the end.
fn page(reader: &mut Reader) -> Result<Option<Page>> {
    let head = reader.peek(HEADER)?;
    if head.len() < HEADER {
        return Ok(None);
    }
    if !head.starts_with(b"OggS\0") && !next_page(reader)? {
        return Ok(None);
    }
    let place = reader.position();
    let head = reader.peek(HEADER + 255)?;
    let Some((head, rest)) = head.split_first_chunk::<HEADER>() else { return Ok(None) };
    let Some(sizes) = rest.get(..usize::from(head[26])) else { return Ok(None) };
    let last = i64::from_le_bytes([head[6], head[7], head[8], head[9], head[10], head[11], head[12], head[13]]);
    let serial = u32::from_le_bytes([head[14], head[15], head[16], head[17]]);
    let (mut parts, mut from, mut at) = (Vec::new(), 0, 0);
    for size in sizes {
        at += usize::from(*size);
        if *size < 255 {
            parts.push(from..at);
            from = at;
        }
    }
    let whole = sizes.last().is_none_or(|size| *size < 255);
    if !whole {
        parts.push(from..at);
    }
    let (flags, size) = (head[5], HEADER + sizes.len());
    reader.consume(size);
    let mut data = Vec::new();
    match reader.read_to(&mut data, at) {
        // Cut short: what there is of it is of no use.
        Err(Error::Format(_)) => return Ok(None),
        other => other?,
    }
    Ok(Some(Page { at: place, flags, last: Some(last).filter(|last| *last >= 0), serial, parts, whole, data }))
}

/// Goes to the next page from inside of one.
fn next_page(reader: &mut Reader) -> Result<bool> {
    Ok(reader.find(b"OggS\0", MAX_LOST)?.is_some())
}

impl Page {
    fn first_packet(&self) -> &[u8] {
        self.parts.first().map(|part| &self.data[part.clone()]).unwrap_or_default()
    }
}

impl Link {
    /// Reads the headers of the stream that begins where `reader` stands, or with `page`, when that
    /// was read from there already. Behind another stream it begins at once, if at all.
    fn read(reader: &mut Reader, mut page: Option<Page>, began: Ticks) -> Result<Link> {
        let unknown = || Error::Unsupported("Ogg without Opus, Vorbis or FLAC".into());
        let follows = page.is_some();
        let at = page.as_ref().map_or(reader.position(), |page| page.at);
        let mut beside = Vec::new();
        let mut found: Option<(u32, AudioTrack)> = None;
        let mut headers: Vec<Vec<u8>> = Vec::new();
        let mut begun = false;
        let mut needed = 1;
        // The last one may go on on the next page as well.
        while headers.len() < needed || begun && headers.len() == needed {
            if reader.position().saturating_sub(at) > MAX_START {
                return Err(unknown());
            }
            let page = match page.take() {
                Some(page) => page,
                None => self::page(reader)?.ok_or_else(unknown)?,
            };
            let begins = page.flags & FIRST != 0;
            if begins && beside.len() < MAX_BESIDE {
                beside.push(page.serial);
            }
            if found.is_none() {
                if follows && !begins {
                    return Err(unknown());
                }
                let Some((track, count)) = first_header(page.first_packet()) else { continue };
                (found, needed) = (Some((page.serial, track)), count);
            }
            if !found.as_ref().is_some_and(|(serial, _)| *serial == page.serial) {
                continue;
            }
            let count = page.parts.len();
            for (n, part) in page.parts.into_iter().enumerate() {
                let data = &page.data[part];
                match headers.last_mut().filter(|_| begun) {
                    Some(header) if header.len() + data.len() > MAX_PACKET => return Err(unknown()),
                    Some(header) => header.extend_from_slice(data),
                    None => headers.push(data.to_vec()),
                }
                begun = n + 1 == count && !page.whole;
            }
        }
        let (serial, mut track) = found.ok_or_else(unknown)?;
        let mut before = 0;
        match track.codec {
            AudioCodec::Vorbis => {
                let [first, second, third, ..] = &headers[..] else { return Err(unknown()) };
                let mut header = vec![2];
                for size in [first.len(), second.len()] {
                    header.extend(std::iter::repeat_n(255, size / 255));
                    header.push((size % 255) as u8);
                }
                track.header = [&header[..], first, second, third].concat();
            }
            AudioCodec::Opus => before = i64::from(u16::from_le_bytes([track.header[10], track.header[11]])),
            _ => {}
        }
        let vorbis = Vorbis::new(&track.header).filter(|_| track.codec == AudioCodec::Vorbis);
        if track.codec == AudioCodec::Vorbis && vorbis.is_none() {
            return Err(Error::Format("Vorbis with damaged headers".into()));
        }
        let first = reader.position();
        Ok(Link { track, serial, beside, vorbis, start: None, base: before, at, first, began })
    }

    /// Takes in what the first page that ends a packet says, whose packets last `sum` samples: a
    /// recording may start at any number.
    fn settle(&mut self, page: &Page, sum: i64) {
        if let (None, Some(last)) = (self.start, page.last) {
            let start = if page.flags & LAST != 0 { 0 } else { last.saturating_sub(sum) };
            self.start = Some(start);
            self.base = self.base.saturating_add(start.max(0));
        }
    }

    /// The same before that page's turn.
    fn look_ahead(&mut self, reader: &Reader) -> Result<()> {
        let mut reader = reader.another();
        reader.seek(self.first);
        while self.start.is_none()
            && let Some(page) = page(&mut reader)?
        {
            if page.flags & FIRST != 0 {
                // There is no sound in this one.
                break;
            }
            if page.serial == self.serial {
                let sum = self.lengths(&page, None).into_iter().sum();
                self.settle(&page, sum);
            }
        }
        self.vorbis.iter_mut().for_each(Vorbis::after_gap);
        Ok(())
    }

    /// Whether what plays `other` plays it too.
    fn goes_on_from(&self, other: &Link) -> bool {
        let of = |track: &AudioTrack| (track.codec, track.sample_rate, track.channels, track.bits);
        of(&self.track) == of(&other.track)
    }

    /// When a sample is heard.
    fn time(&self, sample: i64) -> Ticks {
        let since = audio::time(sample.saturating_sub(self.base), self.track.sample_rate);
        (self.began + since).clamp(-FAR, FAR)
    }

    /// The number of the sample that is heard at `time`.
    fn number(&self, time: Ticks) -> i64 {
        count(time - self.began, self.track.sample_rate).saturating_add(self.base)
    }

    /// How many samples each packet that ends on a page adds; `begun` is the beginning of one that
    /// goes on there.
    fn lengths(&mut self, page: &Page, begun: Option<&[u8]>) -> Vec<i64> {
        let ended = page.parts.len() - usize::from(!page.whole && !page.parts.is_empty());
        let length = |(n, part): (usize, &Range<usize>)| {
            // Its beginning says it.
            let continues = n == 0 && page.flags & CONTINUES != 0;
            let packet = if continues { begun.unwrap_or_default() } else { &page.data[part.clone()] };
            if packet.is_empty() {
                return 0;
            }
            let samples = match (&mut self.vorbis, self.track.codec) {
                (Some(vorbis), _) => vorbis.samples(packet),
                (None, AudioCodec::Opus) => audio::opus_samples(packet),
                _ => audio::flac_frame(packet).map(|(samples, _, _)| samples),
            };
            samples.map_or(0, i64::from)
        };
        page.parts[..ended].iter().enumerate().map(length).collect()
    }
}

impl Ogg {
    pub fn open(mut reader: Reader) -> Result<(Ogg, Tracks)> {
        let mut link = Link::read(&mut reader, None, 0)?;
        link.look_ahead(&reader)?;
        let mut stream = Stream::audio(ID, link.track.clone());
        stream.preroll = match link.track.codec {
            AudioCodec::Opus => SECOND * 80 / 1000,
            // As long as the longest block.
            AudioCodec::Vorbis => audio::samples(8192, link.track.sample_rate),
            _ => 0,
        };
        let (links, next) = (vec![(link.at, 0)], link.start);
        let mut ogg = Ogg { reader, link, links, duration: None, until: 0, begun: None, next };
        let mut tracks = Tracks::new("ogg");
        ogg.duration = ogg.last()?.map(|last| ogg.link.time(last));
        (stream.end, tracks.info.duration) = (ogg.duration, ogg.duration);
        tracks.streams.push(stream);
        Ok((ogg, tracks))
    }

    /// The number after the last sample, as the last page has it.
    fn last(&self) -> Result<Option<i64>> {
        let mut reader = self.reader.another();
        let Some(len) = reader.len() else { return Ok(None) };
        reader.seek(len.saturating_sub(TAIL + HEADER as u64 + 255).max(self.link.first));
        let mut last = None;
        while next_page(&mut reader)? {
            match self.number(&mut reader)? {
                Some((serial, number, _)) if serial == self.link.serial => last = number.or(last),
                _ => {}
            }
            reader.consume(4);
        }
        Ok(last)
    }

    /// What the page `reader` stands at says of itself: whose it is, its last sample's number and
    /// its flags.
    fn number(&self, reader: &mut Reader) -> Result<Option<(u32, Option<i64>, u8)>> {
        let head = reader.peek(HEADER)?.first_chunk::<HEADER>();
        Ok(head.map(|head| {
            let number =
                i64::from_le_bytes([head[6], head[7], head[8], head[9], head[10], head[11], head[12], head[13]]);
            let serial = u32::from_le_bytes([head[14], head[15], head[16], head[17]]);
            (serial, Some(number).filter(|number| *number >= 0), head[5])
        }))
    }

    /// Goes on with the stream that begins with `page`, behind the one before. False where that is
    /// another kind of sound, or none: nothing of it is read then.
    fn enter(&mut self, page: Page, tracks: &mut Tracks) -> Result<bool> {
        let at = page.at;
        let known = self.links.binary_search_by_key(&at, |(at, _)| *at);
        let began = known.map_or(self.until, |n| self.links[n].1);
        let link = match Link::read(&mut self.reader, Some(page), began) {
            Err(Error::Format(_) | Error::Unsupported(_)) => None,
            link => Some(link?).filter(|link| link.goes_on_from(&self.link)),
        };
        let Some(link) = link else {
            self.reader.seek(at);
            return Ok(false);
        };
        if let Err(n) = known
            && self.links.len() < MAX_LINKS
        {
            self.links.insert(n, (at, began));
        }
        // It was the first one's.
        (self.duration, tracks.info.duration) = (None, None);
        if self.until > self.link.began {
            tracks.gap_in(0);
        }
        self.change(link, tracks);
        Ok(true)
    }

    /// Goes to the front of another stream.
    fn change(&mut self, link: Link, tracks: &mut Tracks) {
        (self.begun, self.next, self.until) = (None, link.start, link.began);
        self.link = link;
        let stream = &mut tracks.streams[0];
        (stream.begin, stream.end) = (self.link.began, None);
        if !matches!(&stream.track, Track::Audio(track) if track.header == self.link.track.header) {
            stream.became(self.link.track.clone());
            if tracks.is_primed() {
                tracks.announce();
            }
        }
    }

    fn pass(&mut self, page: Page, tracks: &mut Tracks) {
        if page.flags & CONTINUES == 0 {
            self.begun = None;
        }
        let lengths = self.link.lengths(&page, self.begun.as_deref());
        let continued = page.flags & CONTINUES != 0;
        let sum: i64 = lengths.iter().sum();
        if self.link.start.is_none() {
            self.link.settle(&page, sum);
            self.next = self.link.start;
        }
        // Where the page's number and the packets don't agree, something is missing: but the last
        // page's number may leave out padding.
        if let Some(last) = page.last.filter(|_| page.flags & LAST == 0)
            && !lengths.is_empty()
        {
            let start = last.saturating_sub(sum);
            if self.next.is_some_and(|next| next.abs_diff(start) > 1) {
                tracks.gap_in(0);
            }
            self.next = Some(start);
        }
        let last = page.last.filter(|_| page.flags & LAST != 0);
        if let Some(next) = self.next {
            let given = next.saturating_add(sum);
            self.until = self.link.time(last.map_or(given, |last| last.min(given))).max(self.link.began);
        }
        // What the end of the file says is another stream's when this one goes on past it.
        let end = if last.is_some() { Some(self.until) } else { self.duration };
        tracks.streams[0].end = end.filter(|end| self.until <= *end);
        let count = page.parts.len();
        for (n, part) in page.parts.into_iter().enumerate() {
            let data = &page.data[part];
            let started = n > 0 || !continued;
            if n + 1 == count && !page.whole {
                match &mut self.begun {
                    Some(begun) if !started && begun.len() + data.len() <= MAX_PACKET => begun.extend_from_slice(data),
                    begun => *begun = started.then(|| data.to_vec()),
                }
                break;
            }
            let packet = match (started, self.begun.take()) {
                (true, _) => data.to_vec(),
                (false, Some(mut begun)) => {
                    begun.extend_from_slice(data);
                    begun
                }
                (false, None) => Vec::new(),
            };
            let Some(next) = &mut self.next else { continue };
            let start = *next;
            *next = next.saturating_add(lengths.get(n).copied().unwrap_or(0));
            if !packet.is_empty() {
                let pts = self.link.time(start);
                tracks.packet(0, pts, None, None, true, packet);
            }
        }
    }
}

impl Ogg {
    /// Reads the next page; false at the end.
    fn read_on(&mut self, tracks: &mut Tracks) -> Result<bool> {
        let Some(page) = page(&mut self.reader)? else { return Ok(false) };
        let own = page.serial == self.link.serial;
        // Streams joined with no care for that may have the same number.
        if page.flags & FIRST != 0 && (!own || first_header(page.first_packet()).is_some()) {
            return self.enter(page, tracks);
        }
        if own {
            self.pass(page, tracks);
        }
        Ok(true)
    }
}

/// The track a stream's first packet tells of, and how many packets of headers there are.
fn first_header(packet: &[u8]) -> Option<(AudioTrack, usize)> {
    if packet.starts_with(b"OpusHead") && packet.len() >= 19 {
        let mut track = audio_track(AudioCodec::Opus, 0);
        (track.sample_rate, track.channels) = (48_000, u32::from(packet[9]));
        track.header = packet.to_vec();
        return Some((track, 2));
    }
    if let Some((channels, rate)) = audio::vorbis_info(packet) {
        let mut track = audio_track(AudioCodec::Vorbis, 0);
        (track.sample_rate, track.channels) = (rate, channels);
        return Some((track, 3));
    }
    // A version, the count of headers after this one, and FLAC's own beginning.
    let rest = packet.strip_prefix(b"\x7FFLAC\x01")?;
    let more = usize::from(u16::from_be_bytes([*rest.get(1)?, *rest.get(2)?]));
    let mut track = audio_track(AudioCodec::Flac, 0);
    track.header = audio::flac_header(rest.get(7..)?)?;
    (track.sample_rate, track.channels, track.bits, _) = audio::flac_info(&track.header[8..])?;
    Some((track, 1 + more.clamp(1, 1000)))
}

impl Container for Ogg {
    fn step(&mut self, tracks: &mut Tracks) -> Result<bool> {
        let at = self.reader.position();
        self.read_on(tracks).inspect_err(|_| self.reader.seek(at))
    }

    fn seek(&mut self, tracks: &mut Tracks, to: Ticks) -> Result<bool> {
        let after = self.links.partition_point(|(_, began)| *began <= to);
        let (at, began) = self.links[after.saturating_sub(1)];
        let mut reader = self.reader.another();
        if at != self.link.at {
            reader.seek(at);
            let mut link = Link::read(&mut reader, None, began)?;
            link.look_ahead(&reader)?;
            self.change(link, tracks);
        }
        let link = &self.link;
        let to = link.number(to - tracks.streams[0].preroll);
        let next = self.links.get(after);
        let at = match next.map(|(at, _)| *at).or(reader.len()) {
            Some(len) if to > link.base => {
                let length = next.map(|(_, began)| *began).or(self.duration).map(|end| link.number(end));
                search::last_before(link.first..len, NEAR, length, to, |from, end| {
                    reader.seek(from);
                    while next_page(&mut reader)? && reader.position() < end {
                        let at = reader.position();
                        let Some((serial, number, flags)) = self.number(&mut reader)? else { break };
                        // All of this stream is before one that comes later.
                        if flags & FIRST != 0 || !link.beside.contains(&serial) {
                            break;
                        }
                        // The last one's number may leave out padding: its packets are timed from
                        // the page before.
                        if let Some(number) = number.filter(|_| serial == link.serial && flags & LAST == 0) {
                            return Ok(Some((at, number)));
                        }
                        reader.consume(4);
                    }
                    Ok(None)
                })?
            }
            _ => link.first,
        };
        self.reader.seek(at);
        self.begun = None;
        self.next = self.link.start.filter(|_| at == self.link.first);
        self.link.vorbis.iter_mut().for_each(Vorbis::after_gap);
        Ok(true)
    }
}
