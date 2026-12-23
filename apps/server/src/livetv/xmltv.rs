//! XMLTV guides, read as they stream (they run to hundreds of megabytes),
//! twice: the channels first, wherever the guide lists them, then only the
//! programs of the channels wanted, within a window of time.
//!
//! ```xml
//! <tv>
//!   <channel id="bbc1.uk"><display-name>BBC One</display-name><icon src="…"/></channel>
//!   <programme start="20261029200000 +0000" stop="20261029210000 +0000" channel="bbc1.uk">
//!     <title>EastEnders</title><sub-title>…</sub-title><desc>…</desc>
//!     <category>Drama</category><episode-num system="xmltv_ns">39.180.</episode-num><new/>
//!   </programme>
//! </tv>
//! ```

use std::collections::HashSet;
use std::io::BufRead;

use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::QName;
use quick_xml::{Reader, XmlVersion};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct GuideChannel {
    pub id: String,
    pub names: Vec<String>,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Program {
    pub channel: String,
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    pub categories: Vec<String>,
    pub image: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub is_new: bool,
    pub is_live: bool,
    pub rating: Option<String>,
    /// The guide's id of the episode or film (`dd_progid`), which its
    /// repeats share: recordings tell episodes apart by it.
    pub program_key: Option<String>,
}

#[derive(Debug, Default)]
pub struct Guide {
    pub channels: Vec<GuideChannel>,
    pub programs: Vec<Program>,
    /// Every `<programme>` in it, kept or not.
    pub listed_programs: usize,
    /// Its `</tv>` was read. A guide without it broke off: a provider whose
    /// answer stopped early, or that wrote an error in place of the rest.
    pub ended: bool,
}

/// What a first read of a guide finds, before its programs are read.
#[derive(Debug, Default)]
pub struct Listing {
    /// Its channels, wherever the guide lists them among its programmes.
    pub channels: Vec<GuideChannel>,
    /// The channels with titled programs within the window read: those a channel
    /// matched by name is better given than a channel the guide has empty.
    pub scheduled: HashSet<String>,
    /// Every `<programme>` in it.
    pub listed_programs: usize,
    /// Its `<tv>` was read: a guide began, whether or not it ended.
    pub began: bool,
    /// Its `</tv>` was read (see [`Guide::ended`]).
    pub ended: bool,
}

/// The channels of the guide in `input`, and which of them have titled
/// programs ending after `from` and starting before `to` (unix seconds). Reading
/// stops at `</tv>`: what a provider writes after it isn't the guide.
pub fn list<R: BufRead>(input: R, from: i64, to: i64) -> Result<Listing, quick_xml::Error> {
    let mut listing = Listing::default();
    walk(input, from, to, None, &mut listing, &mut Vec::new())?;
    Ok(listing)
}

/// The programs of the channels in `keep` in the guide in `input`, those
/// ending before `from` or starting after `to` left out.
pub fn programs<R: BufRead>(
    input: R,
    from: i64,
    to: i64,
    keep: &HashSet<String>,
) -> Result<Vec<Program>, quick_xml::Error> {
    let mut programs = Vec::new();
    walk(input, from, to, Some(keep), &mut Listing::default(), &mut programs)?;
    Ok(programs)
}

/// When a program runs, if it ends after `from` and starts before `to`.
fn span(start: Option<i64>, stop: Option<i64>, from: i64, to: i64) -> Option<(i64, i64)> {
    match (start, stop) {
        (Some(start), Some(stop)) if stop > from && start < to && stop > start => Some((start, stop)),
        // A program without its end lasts until the next one: an hour said.
        (Some(start), None) if start + 3600 > from && start < to => Some((start, start + 3600)),
        _ => None,
    }
}

/// One read of a guide: its channels into `listing` (when `keep` is
/// `None`), or the programs of the channels in `keep` into `programs`.
fn walk<R: BufRead>(
    input: R,
    from: i64,
    to: i64,
    keep: Option<&HashSet<String>>,
    listing: &mut Listing,
    programs: &mut Vec<Program>,
) -> Result<(), quick_xml::Error> {
    // Text is trimmed once its element ends: `&amp;` and the like come as
    // events of their own, so the spaces around them are part of it.
    let mut reader = Reader::from_reader(input);
    // Providers write `A&E` and `Law & Order` as they are: read as written,
    // rather than the whole guide refused for it.
    reader.config_mut().allow_dangling_amp = true;
    let mut buf = Vec::new();
    // Where we are: the element whose text is read, and what is being built.
    let mut channel: Option<GuideChannel> = None;
    let mut program: Option<Program> = None;
    let mut text_of: Option<Vec<u8>> = None;
    let mut episode_system = String::new();
    let mut text = String::new();
    loop {
        let event = reader.read_event_into(&mut buf)?;
        match event {
            Event::Eof => break,
            Event::Start(e) if e.name().as_ref() == b"tv" => listing.began = true,
            Event::Start(e) if e.name().as_ref() == b"channel" => {
                if keep.is_some() {
                    reader.read_to_end_into(e.name(), &mut Vec::new())?;
                } else {
                    channel = Some(GuideChannel { id: attribute(&e, b"id").unwrap_or_default(), ..Default::default() });
                }
            }
            // A channel saying nothing of itself.
            Event::Empty(e) if e.name().as_ref() == b"channel" => {}
            // A guide of nothing.
            Event::Empty(e) if e.name().as_ref() == b"tv" => {
                listing.began = true;
                listing.ended = true;
                break;
            }
            Event::Start(e) if e.name().as_ref() == b"programme" => {
                listing.listed_programs += 1;
                let id = attribute(&e, b"channel").unwrap_or_default();
                let start = attribute(&e, b"start").as_deref().and_then(parse_time);
                let stop = attribute(&e, b"stop").as_deref().and_then(parse_time);
                let span = span(start, stop, from, to);
                // Read when kept, or when listing, to its title: an
                // untitled one is never shown.
                let wanted = match keep {
                    Some(keep) => keep.contains(&id),
                    None => !id.is_empty(),
                };
                program = match span {
                    Some((start, stop)) if wanted => Some(Program { channel: id, start, stop, ..Default::default() }),
                    _ => {
                        reader.read_to_end_into(e.name(), &mut Vec::new())?;
                        None
                    }
                };
            }
            Event::Empty(e) => {
                let name = e.name().as_ref().to_vec();
                if let Some(c) = channel.as_mut()
                    && name == b"icon"
                {
                    c.icon = c.icon.take().or_else(|| attribute(&e, b"src"));
                }
                if let Some(p) = program.as_mut() {
                    match name.as_slice() {
                        b"icon" | b"image" => p.image = p.image.take().or_else(|| attribute(&e, b"src")),
                        b"new" => p.is_new = true,
                        b"live" => p.is_live = true,
                        _ => {}
                    }
                }
            }
            Event::Start(e) => {
                let name = e.name().as_ref().to_vec();
                if program.is_some() || channel.is_some() {
                    if name == b"episode-num" {
                        episode_system = attribute(&e, b"system").unwrap_or_default();
                    }
                    if let Some(p) = program.as_mut() {
                        match name.as_slice() {
                            b"icon" => p.image = p.image.take().or_else(|| attribute(&e, b"src")),
                            b"new" => p.is_new = true,
                            b"live" => p.is_live = true,
                            _ => {}
                        }
                    }
                    if let Some(c) = channel.as_mut()
                        && name == b"icon"
                    {
                        c.icon = c.icon.take().or_else(|| attribute(&e, b"src"));
                    }
                    text.clear();
                    text_of = Some(name);
                }
            }
            Event::Text(t) => {
                if text_of.is_some() {
                    text.push_str(&t.xml10_content().unwrap_or_default());
                }
            }
            // `&amp;`, `&#233;`: XML's own; others (HTML's `&nbsp;`) are left out.
            Event::GeneralRef(r) => {
                if text_of.is_some() {
                    if let Ok(Some(c)) = r.resolve_char_ref() {
                        text.push(c);
                    } else if let Some(s) = r.decode().ok().as_deref().and_then(resolve_predefined_entity) {
                        text.push_str(s);
                    }
                }
            }
            Event::CData(t) => {
                if text_of.is_some() {
                    text.push_str(&String::from_utf8_lossy(&t));
                }
            }
            Event::End(e) if e.name().as_ref() == b"tv" => {
                listing.ended = true;
                break;
            }
            Event::End(e) => {
                let name = e.name().as_ref().to_vec();
                if name == b"channel" {
                    if let Some(c) = channel.take().filter(|c| !c.id.is_empty()) {
                        listing.channels.push(c);
                    }
                } else if name == b"programme" {
                    // Listing, one that comes to its end had no title.
                    if let Some(p) = program.take().filter(|p| !p.title.is_empty() && keep.is_some()) {
                        programs.push(p);
                    }
                } else if text_of.as_deref() == Some(name.as_slice()) {
                    let value = std::mem::take(&mut text).trim().to_owned();
                    text_of = None;
                    if value.is_empty() {
                        // The value element of `<rating>` ends here, or an empty one.
                    } else if let Some(c) = channel.as_mut() {
                        if name == b"display-name" {
                            c.names.push(value);
                        }
                    } else if keep.is_none() && name == b"title" {
                        // Listing, its title is all there is to know of it.
                        if let Some(p) = program.take() {
                            listing.scheduled.insert(p.channel);
                            reader.read_to_end_into(QName(b"programme"), &mut Vec::new())?;
                        }
                    } else if let Some(p) = program.as_mut() {
                        match name.as_slice() {
                            b"title" if p.title.is_empty() => p.title = value,
                            b"sub-title" if p.subtitle.is_none() => p.subtitle = Some(value),
                            b"desc" if p.description.is_none() => p.description = Some(value),
                            b"category" if !p.categories.contains(&value) => p.categories.push(value),
                            b"value" if p.rating.is_none() => p.rating = Some(value),
                            b"episode-num" => {
                                let (season, episode) = match episode_system.as_str() {
                                    "xmltv_ns" => xmltv_ns(&value),
                                    "onscreen" | "" => onscreen(&value),
                                    _ => (None, None),
                                };
                                p.season = p.season.or(season);
                                p.episode = p.episode.or(episode);
                                if episode_system == "dd_progid" && p.program_key.is_none() {
                                    p.program_key = program_key(&value);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
        buf.clear();
    }
    Ok(())
}

fn attribute(e: &BytesStart, name: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .and_then(|a| a.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.trim().to_owned()))
        .filter(|v| !v.is_empty())
}

/// `20261029200000 +0100` (seconds and the offset may be missing; no
/// offset is UTC) as unix seconds.
pub fn parse_time(text: &str) -> Option<i64> {
    let text = text.trim();
    let (stamp, offset) = match text.split_once(' ') {
        Some((stamp, offset)) => (stamp, Some(offset.trim())),
        None => match text.find(['+', '-']) {
            Some(i) if i >= 12 => (&text[..i], Some(&text[i..])),
            _ => (text, None),
        },
    };
    let digits = |range: std::ops::Range<usize>| stamp.get(range).and_then(|s| s.parse::<i64>().ok());
    let (year, month, day) = (digits(0..4)?, digits(4..6)?, digits(6..8)?);
    let (hour, minute) = (digits(8..10).unwrap_or(0), digits(10..12).unwrap_or(0));
    let second = digits(12..14).unwrap_or(0);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut secs = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    if let Some(offset) = offset.filter(|o| o.len() >= 5) {
        let sign = if offset.starts_with('-') { -1 } else { 1 };
        let h: i64 = offset.get(1..3)?.parse().ok()?;
        let m: i64 = offset.get(3..5)?.parse().ok()?;
        secs -= sign * (h * 3600 + m * 60);
    }
    Some(secs)
}

/// Days since 1970-01-01 of a date in the proleptic Gregorian calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A `dd_progid` (`EP012345670012`, `EP01234567.0012`, a film's
/// `MV012345670000`) as the key of one episode or film: not a show's alone
/// (`SH…`, or an episode numbered `0000`), which every episode of it shares.
fn program_key(text: &str) -> Option<String> {
    let key: String = text.trim().chars().filter(|c| *c != '.').collect();
    let generic = key.starts_with("SH") || (key.starts_with("EP") && key.ends_with("0000"));
    (!generic && (8..=64).contains(&key.len()) && key.chars().all(|c| c.is_ascii_alphanumeric())).then_some(key)
}

/// `xmltv_ns`: `season.episode.part`, counted from 0, each maybe `n/total`.
fn xmltv_ns(text: &str) -> (Option<i64>, Option<i64>) {
    let mut parts = text.split('.');
    let number = |part: Option<&str>| {
        part.and_then(|p| p.split('/').next()).and_then(|n| n.trim().parse::<i64>().ok()).map(|n| n + 1)
    };
    (number(parts.next()), number(parts.next()))
}

/// `S01E05`, `S1 E5`, `1x05`.
fn onscreen(text: &str) -> (Option<i64>, Option<i64>) {
    let upper = text.to_ascii_uppercase();
    let number_after = |s: &str, tag: char| -> Option<i64> {
        let i = s.find(tag)?;
        let digits: String = s[i + 1..].trim_start().chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    if upper.contains('S') && upper.contains('E') {
        return (number_after(&upper, 'S'), number_after(&upper, 'E'));
    }
    if let Some((s, e)) = upper.split_once('X') {
        return (s.trim().parse().ok(), e.trim().parse().ok());
    }
    (None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both reads of a guide, as the server makes them: its channels, then
    /// the programs of those `wanted` picks.
    fn read(input: &[u8], from: i64, to: i64, wanted: impl FnOnce(&Listing) -> HashSet<String>) -> Guide {
        let listing = list(input, from, to).unwrap();
        let keep = wanted(&listing);
        let programs = programs(input, from, to, &keep).unwrap();
        Guide { channels: listing.channels, programs, listed_programs: listing.listed_programs, ended: listing.ended }
    }

    const GUIDE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE tv SYSTEM "xmltv.dtd">
<tv generator-info-name="test">
  <channel id="bbc1.uk"><display-name lang="en">BBC One</display-name><display-name>BBC1</display-name><icon src="https://l/bbc1.png"/></channel>
  <channel id="itv.uk"><display-name>ITV</display-name></channel>
  <programme start="20261029200000 +0100" stop="20261029210000 +0100" channel="bbc1.uk">
    <title lang="en">EastEnders &amp; Friends</title>
    <sub-title>Episode 7</sub-title>
    <desc><![CDATA[Drama <in> the square.]]></desc>
    <category>Drama</category><category>Soap</category>
    <episode-num system="xmltv_ns">39.6.</episode-num>
    <episode-num system="dd_progid">EP00123456.0007</episode-num>
    <icon src="https://i/ee.jpg" />
    <rating system="UK"><value>12</value></rating>
    <new />
  </programme>
  <programme start="20261029210000 +0100" channel="bbc1.uk"><title>News</title><live/>
    <episode-num system="onscreen">S2 E14</episode-num></programme>
  <programme start="20261029200000 +0000" stop="20261029210000 +0000" channel="itv.uk"><title>Not wanted</title></programme>
  <programme start="20200101000000 +0000" stop="20200101010000 +0000" channel="bbc1.uk"><title>Long gone</title></programme>
</tv>"#;

    #[test]
    fn reads_the_programmes_of_the_channels_wanted() {
        let from = parse_time("20261029000000").unwrap();
        let to = from + 14 * 86_400;
        let mut seen = Vec::new();
        let guide = read(GUIDE.as_bytes(), from, to, |listing| {
            seen = listing.channels.clone();
            ["bbc1.uk".to_owned()].into()
        });
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].names, ["BBC One", "BBC1"]);
        assert_eq!(seen[0].icon.as_deref(), Some("https://l/bbc1.png"));
        assert_eq!(guide.programs.len(), 2);
        let ee = &guide.programs[0];
        assert_eq!(ee.title, "EastEnders & Friends");
        assert_eq!(ee.start, parse_time("20261029190000 +0000").unwrap());
        assert_eq!(ee.stop - ee.start, 3600);
        assert_eq!(ee.description.as_deref(), Some("Drama <in> the square."));
        assert_eq!(ee.categories, ["Drama", "Soap"]);
        assert_eq!((ee.season, ee.episode), (Some(40), Some(7)));
        assert_eq!(
            (ee.image.as_deref(), ee.rating.as_deref(), ee.is_new),
            (Some("https://i/ee.jpg"), Some("12"), true)
        );
        let news = &guide.programs[1];
        assert_eq!((news.is_live, news.season, news.episode, news.stop - news.start), (true, Some(2), Some(14), 3600));
    }

    #[test]
    fn references_in_text_and_attributes_are_resolved() {
        let guide = r#"<tv><channel id="a&amp;b"><display-name>Caf&#233; &lt;TV&gt;</display-name></channel>
  <programme start="20261029200000" stop="20261029210000" channel="a&amp;b">
    <title> Tom &amp; Jerry&nbsp;Show </title><desc>Line one
line two</desc></programme></tv>"#;
        let from = parse_time("20261029000000").unwrap();
        let mut names = Vec::new();
        let guide = read(guide.as_bytes(), from, from + 86_400, |listing| {
            names = listing.channels.iter().flat_map(|c| c.names.clone()).collect();
            listing.channels.iter().map(|c| c.id.clone()).collect()
        });
        assert_eq!(names, ["Café <TV>"]);
        assert_eq!(guide.programs[0].channel, "a&b");
        // HTML's entities aren't XML's: left out, the rest kept.
        assert_eq!(guide.programs[0].title, "Tom & JerryShow");
        assert_eq!(guide.programs[0].description.as_deref(), Some("Line one\nline two"));
    }

    #[test]
    fn channels_are_read_wherever_the_guide_lists_them() {
        // Each channel before its own programmes, as some providers write them.
        let guide = r#"<tv><channel id="a"><display-name>A</display-name></channel>
  <programme start="20261029200000" stop="20261029210000" channel="a"><title>On A</title></programme>
  <channel id="b"><display-name>B</display-name></channel>
  <programme start="20261029200000" stop="20261029210000" channel="b"><title>On B</title></programme>
  <channel id="c"><display-name>C</display-name></channel>
  <programme start="20200101000000" stop="20200101010000" channel="c"><title>Long gone</title></programme></tv>"#;
        let from = parse_time("20261029000000").unwrap();
        let listing = list(guide.as_bytes(), from, from + 86_400).unwrap();
        let ids: Vec<&str> = listing.channels.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert_eq!(listing.scheduled, ["a".to_owned(), "b".to_owned()].into(), "c's program ended long before");
        // A channel whose programs have no title has nothing to show.
        let untitled = r#"<tv><channel id="a"/><programme start="20261029200000" stop="20261029210000" channel="a"><title> </title></programme></tv>"#;
        assert!(list(untitled.as_bytes(), from, from + 86_400).unwrap().scheduled.is_empty());
        // Listing stops at a title, and goes on after its program.
        let titled = r#"<tv><programme start="20261029200000" stop="20261029210000" channel="a"><title>T</title><desc>D</desc><title>U</title></programme><channel id="z"/><programme start="20261029200000" stop="20261029210000" channel="b"><title/></programme></tv>"#;
        let listing = list(titled.as_bytes(), from, from + 86_400).unwrap();
        assert_eq!(listing.scheduled, ["a".to_owned()].into());
        assert_eq!((listing.listed_programs, listing.ended), (2, true));
        let read = read(guide.as_bytes(), from, from + 86_400, |l| l.channels.iter().map(|c| c.id.clone()).collect());
        let titles: Vec<&str> = read.programs.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["On A", "On B"]);
    }

    #[test]
    fn a_guide_that_breaks_off_says_so() {
        let from = parse_time("20261029000000").unwrap();
        let all = |listing: &Listing| listing.channels.iter().map(|c| c.id.clone()).collect();
        let whole = read(GUIDE.as_bytes(), from, from + 14 * 86_400, all);
        assert!(whole.ended);
        assert_eq!(whole.listed_programs, 4);
        // Cut between two programmes, as a provider's answer that stopped
        // early is: what came is read, without an error.
        let cut = GUIDE.find("<programme start=\"20261029210000").unwrap();
        let guide = read(&GUIDE.as_bytes()[..cut], from, from + 14 * 86_400, all);
        assert!(!guide.ended);
        assert_eq!((guide.channels.len(), guide.listed_programs, guide.programs.len()), (2, 1, 1));
        // A provider's error written in place of the programmes.
        let channels = &GUIDE[..GUIDE.find("<programme").unwrap()];
        let errored = format!(r#"{channels}{{"error":"There is an Database Error","status":false}}"#);
        let guide = read(errored.as_bytes(), from, from + 14 * 86_400, all);
        assert!(!guide.ended);
        assert_eq!((guide.channels.len(), guide.listed_programs), (2, 0));
    }

    #[test]
    fn what_comes_after_the_guide_is_left_alone() {
        let from = parse_time("20261029000000").unwrap();
        let all = |listing: &Listing| listing.channels.iter().map(|c| c.id.clone()).collect();
        let trailed = format!(
            "{GUIDE}
<b>Warning</b>: something & more <unclosed>"
        );
        let guide = read(trailed.as_bytes(), from, from + 14 * 86_400, all);
        assert!(guide.ended);
        assert_eq!(guide.programs.len(), 3);
        let empty = read("<?xml version=\"1.0\"?><tv/>".as_bytes(), from, from + 86_400, all);
        assert!(empty.ended && empty.channels.is_empty());
    }

    #[test]
    fn times_are_read_with_their_offsets() {
        assert_eq!(parse_time("19700101000000 +0000"), Some(0));
        assert_eq!(parse_time("19700101010000 +0100"), Some(0));
        assert_eq!(parse_time("19700101000000 -0130"), Some(5400));
        assert_eq!(parse_time("197001010100+0100"), Some(0));
        assert_eq!(parse_time("20261029200000"), Some(1_793_304_000));
        assert_eq!(parse_time("2026"), None);
        assert_eq!(onscreen("1x05"), (Some(1), Some(5)));
    }

    #[test]
    fn an_episodes_guide_id_is_its_key_but_a_shows_isnt() {
        assert_eq!(program_key("EP00123456.0007").as_deref(), Some("EP001234560007"));
        // A film's is its own, though numbered 0000.
        assert_eq!(program_key("MV00654321.0000").as_deref(), Some("MV006543210000"));
        assert_eq!(program_key("EP00123456.0000"), None);
        assert_eq!(program_key("SH00123456.0000"), None);
        assert_eq!(program_key("SH001234560012"), None);
        assert_eq!(program_key("EP0012"), None);
        assert_eq!(program_key("EP001234<0007"), None);
        let from = parse_time("20261029000000").unwrap();
        let guide = read(GUIDE.as_bytes(), from, from + 14 * 86_400, |_| ["bbc1.uk".to_owned()].into());
        assert_eq!(guide.programs[0].program_key.as_deref(), Some("EP001234560007"));
        assert_eq!(guide.programs[1].program_key, None);
    }

    /// A guide long enough to cut anywhere: channels, then programmes with
    /// what programmes hold (entities, CDATA, comments, empty elements), every
    /// fourth long gone, so skipped rather than read.
    fn long_guide() -> String {
        let mut xml = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE tv SYSTEM \"xmltv.dtd\">\n<tv generator-info-name=\"test\">\n",
        );
        for c in 0..6 {
            xml.push_str(&format!(
                "  <channel id=\"c{c}\"><display-name>Channel {c} &amp; Co</display-name><icon src=\"https://l/{c}.png\"/></channel>\n"
            ));
        }
        for p in 0..24 {
            let day = if p % 4 == 3 { "20200101" } else { "20261029" };
            xml.push_str(&format!(
                "  <programme start=\"{day}{p:02}0000 +0000\" stop=\"{day}{p:02}3000 +0000\" channel=\"c{}\">\n    \
                 <title lang=\"en\">Show {p} &amp; more</title>\n    <desc><![CDATA[About <it> ]]></desc><!-- a note -->\n    \
                 <category>Drama</category><new/>\n  </programme>\n",
                p % 6
            ));
        }
        xml.push_str("</tv>\n");
        xml
    }

    #[test]
    fn a_guide_cut_anywhere_never_reads_as_whole() {
        let from = parse_time("20261029000000").unwrap();
        let to = from + 86_400;
        let xml = long_guide();
        let whole = list(xml.as_bytes(), from, to).unwrap();
        assert!(whole.ended);
        assert_eq!((whole.channels.len(), whole.listed_programs, whole.scheduled.len()), (6, 24, 6));
        let end = xml.find("</tv>").unwrap() + "</tv>".len();
        let keep: HashSet<String> = whole.channels.iter().map(|c| c.id.clone()).collect();
        let kept = programs(xml.as_bytes(), from, to, &keep).unwrap().len();
        assert_eq!(kept, 18);
        for cut in 0..xml.len() {
            let part = &xml.as_bytes()[..cut];
            match list(part, from, to) {
                Ok(listing) if cut < end => assert!(!listing.ended, "cut at {cut} read as a whole guide"),
                Ok(listing) => {
                    assert!(listing.ended, "cut at {cut}, after its end");
                    assert_eq!((listing.channels.len(), listing.listed_programs), (6, 24), "cut at {cut}");
                }
                Err(_) => assert!(cut < end, "cut at {cut}, after its end, failed"),
            }
            // The second read neither panics nor finds more than there is.
            if let Ok(found) = programs(part, from, to, &keep) {
                assert!(found.len() <= kept, "cut at {cut}");
            }
        }
    }

    #[test]
    fn a_gzipped_guide_cut_anywhere_never_reads_as_whole() {
        use std::io::Write;
        let from = parse_time("20261029000000").unwrap();
        let to = from + 86_400;
        let xml = long_guide();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(xml.as_bytes()).unwrap();
        let gz = gz.finish().unwrap();
        let open = |bytes: &[u8]| {
            std::io::BufReader::new(flate2::bufread::MultiGzDecoder::new(std::io::Cursor::new(bytes.to_vec())))
        };
        let whole = list(open(&gz), from, to).unwrap();
        assert!(whole.ended && whole.listed_programs == 24);
        let mut read_whole = Vec::new();
        for cut in 0..gz.len() {
            match list(open(&gz[..cut]), from, to) {
                // All of the guide came, and only the stream's own end is
                // missing: its last bytes, which say nothing of the guide.
                Ok(listing) if listing.ended => {
                    assert_eq!((listing.channels.len(), listing.listed_programs), (6, 24), "cut at {cut}");
                    read_whole.push(cut);
                }
                Ok(listing) => assert!(!listing.ended),
                Err(_) => {}
            }
        }
        // Only cuts within the stream's last bytes (its end of block, check and length).
        assert!(read_whole.iter().all(|cut| gz.len() - cut <= 16), "{read_whole:?} of {}", gz.len());
    }

    #[test]
    fn a_guide_in_gzip_streams_one_after_another_is_read_whole() {
        use std::io::Write;
        let from = parse_time("20261029000000").unwrap();
        let xml = long_guide();
        let (first, second) = xml.split_at(xml.len() / 2);
        let mut gz = Vec::new();
        for part in [first, second] {
            let mut member = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            member.write_all(part.as_bytes()).unwrap();
            gz.extend(member.finish().unwrap());
        }
        let input = std::io::BufReader::new(flate2::bufread::MultiGzDecoder::new(&gz[..]));
        let listing = list(input, from, from + 86_400).unwrap();
        assert!(listing.ended);
        assert_eq!((listing.channels.len(), listing.listed_programs), (6, 24));
    }

    #[test]
    fn the_guides_end_in_a_comment_or_in_text_is_not_its_end() {
        let from = parse_time("20261029000000").unwrap();
        let guide = r#"<?xml version="1.0"?>
<tv><channel id="a"><display-name>A <![CDATA[</tv>]]></display-name></channel>
<!-- </tv> -->
<programme start="20261029200000" stop="20261029210000" channel="a"><title>One</title><desc><![CDATA[ </tv> </programme> ]]></desc></programme>
<?note </tv> ?>
<programme start="20261029210000" stop="20261029220000" channel="a"><title>Two &lt;/tv&gt;</title><!-- </programme></tv> --></programme>
<programme start="20200101000000" stop="20200101010000" channel="a"><title>Long gone</title><desc><![CDATA[</programme></tv>]]></desc><!-- </programme> --></programme>
<programme start="20261029220000" stop="20261029230000" channel="a"><title>Three</title></programme>
</tv>"#;
        let read = read(guide.as_bytes(), from, from + 86_400, |l| l.channels.iter().map(|c| c.id.clone()).collect());
        assert!(read.ended);
        assert_eq!(read.channels[0].names, ["A </tv>"]);
        assert_eq!(read.listed_programs, 4);
        let titles: Vec<&str> = read.programs.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["One", "Two </tv>", "Three"]);
        assert_eq!(read.programs[0].description.as_deref(), Some("</tv> </programme>"));
        // Without its real end, it broke off, whatever its text says.
        let cut = &guide[..guide.rfind("</tv>").unwrap()];
        assert!(!list(cut.as_bytes(), from, from + 86_400).unwrap().ended);
    }

    #[test]
    fn programmes_before_their_channels_are_read() {
        let from = parse_time("20261029000000").unwrap();
        let guide = r#"<tv>
  <programme start="20261029200000" stop="20261029210000" channel="b"><title>On B</title></programme>
  <programme start="20261029200000" stop="20261029210000" channel="a"><title>On A</title></programme>
  <programme start="20261029200000" stop="20261029210000" channel="nobody"><title>On none</title></programme>
  <channel id="a"><display-name>A</display-name></channel>
  <channel id="b"><display-name>B</display-name></channel>
</tv>"#;
        let listing = list(guide.as_bytes(), from, from + 86_400).unwrap();
        assert!(listing.ended);
        assert_eq!(listing.channels.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        // One no channel is listed for has programs all the same.
        assert_eq!(listing.scheduled, ["a", "b", "nobody"].map(str::to_owned).into());
        assert_eq!(listing.listed_programs, 3);
        let read = read(guide.as_bytes(), from, from + 86_400, |l| l.channels.iter().map(|c| c.id.clone()).collect());
        let titles: Vec<&str> = read.programs.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["On B", "On A"]);
    }

    #[test]
    fn a_channel_listed_twice_keeps_each_of_its_names() {
        // As providers list them: a channel for each stream, under one id.
        let from = parse_time("20261029000000").unwrap();
        let guide = r#"<tv>
  <channel id="mtv.es"><display-name>ES| MTV HD</display-name></channel>
  <channel id="mtv.es"><display-name>ES| MTV SD</display-name><icon src="https://l/mtv.png"/></channel>
  <channel id=""><display-name>No id</display-name></channel>
  <channel><display-name>No id either</display-name></channel>
  <channel id="bare"/>
  <programme start="20261029200000" stop="20261029210000" channel="mtv.es"><title>Once</title></programme>
</tv>"#;
        let listing = list(guide.as_bytes(), from, from + 86_400).unwrap();
        let names: Vec<(&str, &[String])> =
            listing.channels.iter().map(|c| (c.id.as_str(), c.names.as_slice())).collect();
        assert_eq!(names, [("mtv.es", &["ES| MTV HD".to_owned()][..]), ("mtv.es", &["ES| MTV SD".to_owned()][..])]);
        let read = read(guide.as_bytes(), from, from + 86_400, |l| l.channels.iter().map(|c| c.id.clone()).collect());
        assert_eq!(read.programs.len(), 1, "its programs once, however often it is listed");
    }

    #[test]
    fn only_a_program_with_a_title_gives_its_channel_a_schedule() {
        let from = parse_time("20261029000000").unwrap();
        let program = |channel: &str, inside: &str| {
            format!(
                r#"<programme start="20261029200000" stop="20261029210000" channel="{channel}">{inside}</programme>"#
            )
        };
        let guide = format!(
            "<tv>{}{}{}{}{}{}{}{}<programme start=\"20261029200000\" stop=\"20261029210000\" channel=\"empty\"/>\
             <programme start=\"20261029200000\" stop=\"20261029210000\"><title>No channel</title></programme></tv>",
            program("none", ""),
            program("blank", "<title>  \n </title>"),
            program("nbsp", "<title>&nbsp;</title>"),
            program("cdata-blank", "<title><![CDATA[  ]]></title>"),
            program("desc-only", "<desc>About it</desc>"),
            program("cdata", "<title><![CDATA[News & <more>]]></title>"),
            program("second", "<title lang=\"en\"></title><title lang=\"fr\">Journal</title>"),
            program("entity", "<title>&#233;</title>"),
        );
        let listing = list(guide.as_bytes(), from, from + 86_400).unwrap();
        assert!(listing.ended);
        assert_eq!(listing.scheduled, ["cdata", "second", "entity"].map(str::to_owned).into());
        // The one written as an empty element isn't counted: it says nothing.
        assert_eq!(listing.listed_programs, 9);
        let keep = ["none", "blank", "nbsp", "cdata-blank", "desc-only", "cdata", "second", "entity", "empty"]
            .map(str::to_owned)
            .into();
        let kept = programs(guide.as_bytes(), from, from + 86_400, &keep).unwrap();
        let titles: Vec<&str> = kept.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["News & <more>", "Journal", "é"]);
    }

    #[test]
    fn a_guide_that_opens_with_a_byte_order_mark_or_spaces_is_read() {
        let from = parse_time("20261029000000").unwrap();
        for before in ["\u{feff}", "\n\n  ", "\u{feff}\r\n"] {
            let guide = format!("{before}{GUIDE}");
            let listing = list(guide.as_bytes(), from, from + 14 * 86_400).unwrap();
            assert!(listing.ended, "{before:?}");
            assert_eq!((listing.channels.len(), listing.listed_programs), (2, 4), "{before:?}");
        }
        // Nothing at all, or nothing of a guide: not one that ended.
        for nothing in
            ["", " ", "\u{feff}", "<?xml version=\"1.0\"?>", "<html><body>Not found</body></html>", "{\"error\":true}"]
        {
            assert!(!list(nothing.as_bytes(), from, from + 86_400).is_ok_and(|l| l.ended), "{nothing:?}");
        }
    }

    #[test]
    fn a_guide_whose_elements_dont_close_as_they_opened_isnt_read() {
        let from = parse_time("20261029000000").unwrap();
        for guide in [
            "<tv><channel id=\"a\"><display-name>A</channel></tv>",
            "<tv><programme start=\"20261029200000\" channel=\"a\"><title>One</programme></tv>",
            "<tv><channel id=\"a\"></tv>",
        ] {
            assert!(list(guide.as_bytes(), from, from + 86_400).is_err(), "{guide}");
        }
    }

    #[test]
    fn an_ampersand_written_as_it_is_doesnt_stop_the_guide() {
        // As providers write a channel named A&E, or a title.
        let from = parse_time("20261029000000").unwrap();
        let guide = r#"<tv><channel id="ae"><display-name>A&E HD</display-name></channel>
  <programme start="20261029200000" stop="20261029210000" channel="ae"><title>Law & Order</title><desc>More &amp; more</desc></programme></tv>"#;
        let read = read(guide.as_bytes(), from, from + 86_400, |l| l.channels.iter().map(|c| c.id.clone()).collect());
        assert!(read.ended);
        assert_eq!(read.channels[0].names, ["A&E HD"]);
        assert_eq!(read.programs[0].title, "Law & Order");
        assert_eq!(read.programs[0].description.as_deref(), Some("More & more"));
    }
}
