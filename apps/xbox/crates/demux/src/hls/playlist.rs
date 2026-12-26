//! HLS' playlists (RFC 8216), as far as playing takes them.

use std::sync::Arc;

use crate::picture::frame_rate;
use crate::{Color, Dovi, Error, FAR, Result, SECOND, Ticks};

/// Of a day in seconds.
const MAX_SEGMENTS: usize = 100_000;
/// The most all addresses take: each is as long as the playlist's own and its line together.
const MAX_ADDRESSES: usize = 64 << 20;

pub(crate) enum Playlist {
    Master(Vec<Variant>),
    Media(Media),
}

/// One of the versions a master playlist offers, and what it says of its video.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Variant {
    pub url: String,
    pub bandwidth: u64,
    pub dovi: Option<Dovi>,
    pub color: Color,
    pub fps: Option<(u32, u32)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Media {
    pub target: Ticks,
    /// The number of the first segment.
    pub sequence: u64,
    pub ended: bool,
    /// Where to start, from the beginning or (below 0) from the end.
    pub start: Option<Ticks>,
    pub segments: Vec<Segment>,
}

/// A resource, or a part of one: where it starts and its length.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Part {
    pub url: String,
    pub range: Option<(u64, u64)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Segment {
    pub part: Part,
    /// From the beginning of the playlist.
    pub start: Ticks,
    pub duration: Ticks,
    /// Its clock isn't that of the one before.
    pub discontinuity: bool,
    /// The server has none in its place.
    pub gap: bool,
    /// What MP4's segments need before them, the same for many.
    pub map: Option<Arc<Part>>,
}

impl Media {
    pub fn duration(&self) -> Ticks {
        self.segments.last().map_or(0, |s| s.start.saturating_add(s.duration).min(FAR))
    }

    /// The number after the last segment's.
    pub fn end(&self) -> u64 {
        self.sequence + self.segments.len() as u64
    }

    pub fn get(&self, number: u64) -> Option<&Segment> {
        self.segments.get(usize::try_from(number.checked_sub(self.sequence)?).ok()?)
    }
}

/// Reads a playlist that `base` answered with.
pub(crate) fn read(text: &str, base: &str) -> Result<Playlist> {
    let mut lines = text.trim_start_matches('\u{FEFF}').lines().map(str::trim).filter(|line| !line.is_empty());
    if !lines.next().is_some_and(|line| line.starts_with("#EXTM3U")) {
        return Err(Error::Format("no playlist".into()));
    }
    let mut variants = Vec::new();
    let mut variant = None;
    let mut media = Media::default();
    let mut segment = Segment::default();
    let mut map: Option<Arc<Part>> = None;
    let mut last_range: Option<Part> = None;
    let mut timed = false;
    let mut held = 0;
    let mut address = |line: &str| {
        let url = resolve(base, line);
        held += url.len();
        if held > MAX_ADDRESSES { Err(Error::Format("a playlist too large".into())) } else { Ok(url) }
    };
    for line in lines {
        let Some(tag) = line.strip_prefix('#') else {
            if let Some(found) = variant.take() {
                variants.push(Variant { url: address(line)?, ..found });
                continue;
            }
            if !std::mem::take(&mut timed) || media.segments.len() >= MAX_SEGMENTS {
                continue;
            }
            let mut found = std::mem::take(&mut segment);
            found.part.url = address(line)?;
            if let Some((from, len)) = &mut found.part.range {
                if *from == u64::MAX {
                    // On from the one before of the same resource.
                    let before = last_range.as_ref().filter(|part| part.url == found.part.url);
                    *from = before.and_then(|part| part.range).map_or(0, |(from, len)| from.saturating_add(len));
                }
                last_range = Some(Part { url: found.part.url.clone(), range: Some((*from, *len)) });
            }
            found.start = media.duration();
            found.map.clone_from(&map);
            media.segments.push(found);
            continue;
        };
        let (name, value) = tag.split_once(':').unwrap_or((tag, ""));
        match name {
            "EXT-X-STREAM-INF" => variant = Some(version(value)),
            "EXTINF" => {
                segment.duration = time(value.split(',').next().unwrap_or("")).unwrap_or(0).max(0);
                timed = true;
            }
            "EXT-X-BYTERANGE" => segment.part.range = range(value),
            "EXT-X-DISCONTINUITY" => segment.discontinuity = true,
            "EXT-X-GAP" => segment.gap = true,
            "EXT-X-MAP" => {
                let url = attribute(value, "URI").map(&mut address).transpose()?;
                let range = attribute(value, "BYTERANGE").and_then(range);
                let range = range.map(|(from, len)| (if from == u64::MAX { 0 } else { from }, len));
                map = url.map(|url| Arc::new(Part { url, range }));
            }
            "EXT-X-KEY" if attribute(value, "METHOD") != Some("NONE") => {
                return Err(Error::Unsupported("an encrypted playlist".into()));
            }
            "EXT-X-TARGETDURATION" => media.target = time(value).unwrap_or(0),
            "EXT-X-MEDIA-SEQUENCE" => media.sequence = value.parse().unwrap_or(0).min(u64::MAX / 2),
            "EXT-X-ENDLIST" => media.ended = true,
            "EXT-X-START" => media.start = attribute(value, "TIME-OFFSET").and_then(time),
            _ => {}
        }
    }
    if !variants.is_empty() {
        return Ok(Playlist::Master(variants));
    }
    media.target = media.target.clamp(SECOND / 2, 60 * SECOND);
    Ok(Playlist::Media(media))
}

/// Seconds, with or without a fraction.
fn time(value: &str) -> Option<Ticks> {
    let seconds: f64 = value.trim().parse().ok()?;
    (seconds.abs() < 1e7).then(|| (seconds * SECOND as f64).round() as Ticks)
}

/// `length@offset`, the offset `u64::MAX` when it isn't said.
fn range(value: &str) -> Option<(u64, u64)> {
    let (len, from) = value.split_once('@').map_or((value, None), |(len, from)| (len, Some(from)));
    let from = from.map_or(Some(u64::MAX), |from| from.trim().parse().ok().filter(|from| *from < u64::MAX / 2))?;
    Some((from, len.trim().parse().ok().filter(|len| *len < u64::MAX / 2)?))
}

/// The value of one of a tag's attributes, without its quotes.
fn attribute<'a>(list: &'a str, wanted: &str) -> Option<&'a str> {
    let mut rest = list;
    loop {
        let (name, after) = rest.split_once('=')?;
        let (value, next) = match after.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"')?,
            None => after.split_at(after.find(',').unwrap_or(after.len())),
        };
        if name.trim() == wanted {
            return Some(value.trim());
        }
        rest = next.trim_start_matches([',', ' ']);
    }
}

fn version(value: &str) -> Variant {
    let codecs = ["SUPPLEMENTAL-CODECS", "CODECS"].into_iter().filter_map(|name| attribute(value, name));
    let color = |transfer| Color { primaries: 9, transfer, matrix: 9, full_range: false };
    Variant {
        url: String::new(),
        bandwidth: attribute(value, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0),
        dovi: codecs.flat_map(|list| list.split(',')).find_map(dolby_vision),
        color: match attribute(value, "VIDEO-RANGE") {
            Some("PQ") => color(16),
            Some("HLG") => color(18),
            _ => Color::default(),
        },
        fps: attribute(value, "FRAME-RATE").and_then(|f| f.parse::<f64>().ok()).and_then(|f| frame_rate(1.0 / f)),
    }
}

/// `dvh1.08.06/db1p`: the profile, the level, and what the base layer shows by itself.
fn dolby_vision(codec: &str) -> Option<Dovi> {
    let (codec, brand) = codec.trim().split_once('/').unwrap_or((codec.trim(), ""));
    let mut parts = codec.split('.');
    let name = parts.next()?;
    if !matches!(name, "dvh1" | "dvhe" | "dva1" | "dvav" | "dav1") {
        return None;
    }
    let profile = parts.next()?.parse().ok().filter(|p| *p <= 10)?;
    let level = parts.next()?.parse().ok()?;
    let compatibility = match (brand, profile) {
        ("db1p", _) => 1,
        ("db2g", _) => 2,
        ("db4h", _) => 4,
        (_, 7) => 6,
        _ => 0,
    };
    Some(Dovi { profile, level, compatibility, source_profile: profile })
}

/// The address `url` stands for in what `base` answered.
pub(crate) fn resolve(base: &str, url: &str) -> String {
    let scheme = base.find("://").map_or(0, |at| at + 3);
    let colon = url.find(':').filter(|at| url[..*at].bytes().all(|b| b.is_ascii_alphanumeric()));
    if colon.is_some_and(|at| at > 1) {
        return url.to_owned();
    }
    if let Some(host) = url.strip_prefix("//") {
        return format!("{}{host}", &base[..scheme]);
    }
    // Without a host, as a file is named, all of it is a path.
    let path = match scheme {
        0 => 0,
        _ => scheme + base[scheme..].find(['/', '?', '#']).unwrap_or(base.len() - scheme),
    };
    let query = path + base[path..].find(['?', '#']).unwrap_or(base.len() - path);
    if url.starts_with('?') {
        return format!("{}{url}", &base[..query]);
    }
    let rooted = url.starts_with('/');
    let folder = if rooted { "" } else { base[path..query].rsplit_once('/').map_or("", |(folder, _)| folder) };
    let (relative, rest) = url.split_at(url.find(['?', '#']).unwrap_or(url.len()));
    let mut folders: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    let mut parts = relative.trim_start_matches('/').split('/').peekable();
    while let Some(part) = parts.next() {
        match part {
            "." | ".." => {
                if part == ".." {
                    folders.pop();
                }
                if parts.peek().is_none() {
                    folders.push("");
                }
            }
            part => folders.push(part),
        }
    }
    let slash = if scheme > 0 || rooted || base.starts_with('/') { "/" } else { "" };
    format!("{}{slash}{}{rest}", &base[..path], folders.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(text: &str) -> Media {
        match read(text, "http://server/api/media/key/index.m3u8?x=1") {
            Ok(Playlist::Media(media)) => media,
            Ok(Playlist::Master(_)) => panic!("a master playlist"),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn addresses() {
        let base = "http://server:7539/api/media/key/index.m3u8?x=/1";
        for (url, expected) in [
            ("0.ts", "http://server:7539/api/media/key/0.ts"),
            ("s1.ts?job=2", "http://server:7539/api/media/key/s1.ts?job=2"),
            ("../other/./a.ts", "http://server:7539/api/media/other/a.ts"),
            ("/a/b.ts", "http://server:7539/a/b.ts"),
            ("//cdn/a.ts", "http://cdn/a.ts"),
            ("https://cdn/a.ts", "https://cdn/a.ts"),
            ("?y=2", "http://server:7539/api/media/key/index.m3u8?y=2"),
            ("../../../../../a.ts", "http://server:7539/a.ts"),
        ] {
            assert_eq!(resolve(base, url), expected);
        }
        assert_eq!(resolve("http://server", "a.ts"), "http://server/a.ts");
        assert_eq!(resolve("folder/index.m3u8", "a.ts"), "folder/a.ts");
        assert_eq!(resolve("index.m3u8", "a.ts"), "a.ts");
    }

    #[test]
    fn a_whole_file() {
        let media = media(
            "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:5\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n\
             #EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4.004,\n0.m4s\n#EXTINF:3.5,title, with a comma\n1.m4s\n#EXT-X-ENDLIST\n",
        );
        assert!(media.ended);
        assert_eq!((media.target, media.sequence, media.duration()), (5 * SECOND, 0, 75_040_000));
        let second = media.get(1).unwrap();
        assert_eq!((second.part.url.as_str(), second.start), ("http://server/api/media/key/1.m4s", 40_040_000));
        assert_eq!(second.map.as_ref().unwrap().url, "http://server/api/media/key/init.mp4");
        assert_eq!(media.get(2), None);
    }

    #[test]
    fn segments_longer_than_time() {
        let media = media(&format!("#EXTM3U\n{}", "#EXTINF:9999999,\na\n".repeat(100_000)));
        assert!(media.duration() >= media.segments[99].start);
    }

    #[test]
    fn a_channel() {
        let media = media(
            "#EXTM3U\r\n#EXT-X-TARGETDURATION:2\r\n#EXT-X-MEDIA-SEQUENCE:17\r\n#EXT-X-START:TIME-OFFSET=-4.5,PRECISE=YES\r\n\
             #EXTINF:1.0,\r\n#EXT-X-BYTERANGE:100@50\r\na.ts\r\n#EXTINF:1.0,\r\n#EXT-X-BYTERANGE:70\r\na.ts\r\n\
             #EXT-X-DISCONTINUITY\r\n#EXT-X-GAP\r\n#EXTINF:1.0,\r\nb.ts\r\n",
        );
        assert!(!media.ended);
        assert_eq!((media.sequence, media.end(), media.start), (17, 20, Some(-45_000_000)));
        assert_eq!(media.get(17).unwrap().part.range, Some((50, 100)));
        assert_eq!(media.get(18).unwrap().part.range, Some((150, 70)));
        let last = media.get(19).unwrap();
        assert!(last.discontinuity && last.gap && last.part.range.is_none());
        assert_eq!(media.get(16), None);
    }

    #[test]
    fn what_a_master_says() {
        let text = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=9000,CODECS=\"hvc1.2.4.L153.B0,ec-3\",\
                    SUPPLEMENTAL-CODECS=\"dvh1.08.06/db1p\",VIDEO-RANGE=PQ,FRAME-RATE=23.976\nindex.m3u8\n\
                    #EXT-X-STREAM-INF:BANDWIDTH=500,CODECS=\"dvh1.05.06,mp4a.40.2\"\nv1.m3u8\n";
        let Ok(Playlist::Master(variants)) = read(text, "http://server/a/master.m3u8") else { panic!() };
        assert_eq!((variants[0].url.as_str(), variants[0].bandwidth), ("http://server/a/index.m3u8", 9000));
        assert_eq!(variants[0].dovi, Some(Dovi { profile: 8, level: 6, compatibility: 1, source_profile: 8 }));
        assert_eq!((variants[0].color.transfer, variants[0].fps), (16, Some((24000, 1001))));
        assert_eq!(variants[1].dovi.map(|d| (d.profile, d.compatibility)), Some((5, 0)));
        assert_eq!(variants[1].color, Color::default());
    }

    #[test]
    fn what_is_no_playlist_or_cannot_be_read() {
        assert!(matches!(read("<html>", "a"), Err(Error::Format(_))));
        let key = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n#EXTINF:1,\na.ts\n";
        assert!(matches!(read(key, "a"), Err(Error::Unsupported(_))));
        assert!(matches!(read("#EXTM3U\n#EXTINF:nonsense\na\n#EXT-X-MAP:URI=\"", "a"), Ok(Playlist::Media(_))));
    }
}
