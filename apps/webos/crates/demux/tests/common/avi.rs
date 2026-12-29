//! AVIs made in the tests, in every way the chunks of one can be found.

/// A chunk: its stream, whether the table calls it a keyframe, and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub stream: usize,
    pub keyframe: bool,
    pub data: Vec<u8>,
}

/// What is said of a stream: its header, its format, and the two letters its chunks are named by.
#[derive(Clone)]
pub struct About {
    pub header: Vec<u8>,
    pub format: Vec<u8>,
    pub letters: [u8; 2],
}

/// Which tables an AVI has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Table {
    None,
    /// At the end, counting from the list of chunks, from the beginning, or from elsewhere.
    Old(From),
    /// OpenDML's, a table in each part of so many chunks.
    Parts(usize),
    /// OpenDML's, by itself in the stream's header.
    Direct,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum From {
    List,
    Beginning,
    Elsewhere,
}

fn word(data: &[u8], at: usize) -> usize {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize
}

pub fn chunk(name: &[u8], body: &[u8]) -> Vec<u8> {
    let padding = &[0][..body.len() % 2];
    [name, &(body.len() as u32).to_le_bytes(), body, padding].concat()
}

pub fn list(name: &[u8], body: &[u8]) -> Vec<u8> {
    chunk(b"LIST", &[name, body].concat())
}

/// The header of a stream: its kind, the fraction of a second of what it counts in, how many
/// there are and how many bytes each has.
pub fn header(kind: &[u8; 4], scale: u32, rate: u32, length: u32, block: u32) -> Vec<u8> {
    let words = [0, 0, 0, 0, scale, rate, 0, length, 0, u32::MAX, block, 0, 0];
    [&kind[..], &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()].concat()
}

/// WAVEFORMATEX.
pub fn wave(tag: u16, channels: u16, rate: u32, bytes: u32, block: u16, bits: u16, config: &[u8]) -> Vec<u8> {
    let (rate, bytes) = (rate.to_le_bytes(), bytes.to_le_bytes());
    let [tag, channels, block, bits, size] =
        [tag, channels, block, bits, config.len() as u16].map(|short| short.to_le_bytes());
    [&tag[..], &channels, &rate, &bytes, &block, &bits, &size, config].concat()
}

/// The streams and the chunks of an AVI with one list of them.
pub fn taken_apart(data: &[u8]) -> (Vec<About>, Vec<Chunk>) {
    let (mut streams, mut chunks) = (Vec::<About>::new(), Vec::new());
    let (mut at, mut listed) = (12, 0);
    while at + 8 <= data.len() {
        let (name, size) = (&data[at..at + 4], word(data, at + 4));
        let body = &data[at + 8..at + 8 + size];
        match name {
            b"LIST" => {
                at += 12;
                continue;
            }
            b"strh" => streams.push(About { header: body.to_vec(), format: Vec::new(), letters: *b"dc" }),
            b"strf" => streams.last_mut().unwrap().format = body.to_vec(),
            b"idx1" => listed = at + 8,
            [a, b, letters @ ..] if a.is_ascii_digit() => {
                let stream = usize::from(a - b'0') * 10 + usize::from(b - b'0');
                streams[stream].letters = letters.try_into().unwrap();
                chunks.push(Chunk { stream, keyframe: false, data: body.to_vec() });
            }
            _ => {}
        }
        at += 8 + size.next_multiple_of(2);
    }
    for (n, chunk) in chunks.iter_mut().enumerate() {
        chunk.keyframe = data[listed + 16 * n + 4] & 0x10 != 0;
    }
    (streams, chunks)
}

/// The entries of one of OpenDML's tables, of places from `base` on.
fn entries(base: usize, name: &[u8], places: &[(usize, usize, bool)]) -> Vec<u8> {
    let head = [&[2, 0, 0, 1][..], &(places.len() as u32).to_le_bytes(), name, &(base as u64).to_le_bytes(), &[0; 4]];
    let entry = |(at, size, keyframe): &(usize, usize, bool)| {
        let size = *size as u32 | if *keyframe { 0 } else { 1 << 31 };
        [((at + 8 - base) as u32).to_le_bytes(), size.to_le_bytes()].concat()
    };
    [head.concat(), places.iter().flat_map(entry).collect()].concat()
}

/// An AVI of these chunks, `together` of them in each of its inner lists (none without).
pub fn avi(streams: &[About], chunks: &[Chunk], table: Table, together: usize) -> Vec<u8> {
    let name = |stream: usize| [format!("{stream:02}").as_bytes(), &streams[stream].letters].concat();
    let each = if let Table::Parts(each) = table { each } else { chunks.len().max(1) };
    let parts: Vec<&[Chunk]> = chunks.chunks(each).collect();
    // Written until the tables in front know the places behind them.
    let mut tables: Vec<Vec<u8>> = vec![Vec::new(); streams.len()];
    let (mut out, mut round) = (Vec::new(), 0);
    while round < 3 {
        round += 1;
        let head = streams.iter().zip(&tables).map(|(about, table)| {
            let index = if table.is_empty() { Vec::new() } else { chunk(b"indx", table) };
            list(b"strl", &[chunk(b"strh", &about.header), chunk(b"strf", &about.format), index].concat())
        });
        let head = list(b"hdrl", &[chunk(b"avih", &[0; 56]), head.collect::<Vec<_>>().concat()].concat());
        (out, tables) = (Vec::new(), vec![Vec::new(); streams.len()]);
        let mut supers = vec![Vec::new(); streams.len()];
        for (n, part) in parts.iter().enumerate() {
            let start = out.len();
            out.extend_from_slice(if n == 0 { b"RIFF\0\0\0\0AVI " } else { b"RIFF\0\0\0\0AVIX" });
            if n == 0 {
                out.extend_from_slice(&head);
            }
            let movi = out.len();
            out.extend_from_slice(b"LIST\0\0\0\0movi");
            let mut places: Vec<(usize, usize, usize, bool)> = Vec::new();
            for group in part.chunks(if together > 0 { together } else { usize::MAX }) {
                let inner = out.len();
                if together > 0 {
                    out.extend_from_slice(b"LIST\0\0\0\0rec ");
                }
                for one in group {
                    places.push((one.stream, out.len(), one.data.len(), one.keyframe));
                    out.extend(chunk(&name(one.stream), &one.data));
                }
                if together > 0 {
                    sized(&mut out, inner);
                }
            }
            let of = |stream| {
                let of = places.iter().filter(move |place| place.0 == stream);
                of.map(|(_, at, size, keyframe)| (*at, *size, *keyframe)).collect::<Vec<_>>()
            };
            for stream in 0..streams.len() {
                match table {
                    Table::Parts(_) => {
                        let inside =
                            chunk(format!("ix{stream:02}").as_bytes(), &entries(start, &name(stream), &of(stream)));
                        let (at, size) = (out.len() as u64, inside.len() as u32);
                        supers[stream].extend([&at.to_le_bytes()[..], &size.to_le_bytes(), &[0; 4]].concat());
                        out.extend(inside);
                    }
                    Table::Direct => tables[stream] = entries(movi, &name(stream), &of(stream)),
                    _ => {}
                }
            }
            sized(&mut out, movi);
            if let Table::Old(from) = table {
                let base = match from {
                    From::List => movi + 8,
                    From::Beginning => 0,
                    From::Elsewhere => 100,
                };
                let entry = |(stream, at, size, keyframe): &(usize, usize, usize, bool)| {
                    let words = [if *keyframe { 0x10 } else { 0 }, (at - base) as u32, *size as u32];
                    [name(*stream), words.iter().flat_map(|w| w.to_le_bytes()).collect()].concat()
                };
                out.extend(chunk(b"idx1", &places.iter().flat_map(entry).collect::<Vec<u8>>()));
            }
            sized(&mut out, start);
        }
        if let Table::Parts(_) = table {
            for (stream, supers) in supers.into_iter().enumerate() {
                let count = (parts.len() as u32).to_le_bytes();
                tables[stream] = [&[4, 0, 0, 0][..], &count, &name(stream), &[0; 12], &supers].concat();
            }
        }
    }
    out
}

/// Writes how long what starts at `at` became.
fn sized(out: &mut [u8], at: usize) {
    let size = (out.len() - at - 8) as u32;
    out[at + 4..at + 8].copy_from_slice(&size.to_le_bytes());
}
