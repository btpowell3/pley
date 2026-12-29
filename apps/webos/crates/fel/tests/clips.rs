//! Checks against real films. They need `PLEY_FEL_CLIPS`, a folder of Annex B streams (`*.hevc`) of
//! profile 7 films with both layers and the metadata in one track, and FFmpeg. Run them in a release
//! build: `cargo test --release -p pley-fel --test clips -- --ignored --nocapture`. `PLEY_FEL_CLIP`
//! picks the clips with these letters in their name, and `PLEY_FEL_OUT` is a folder that the
//! two-layer streams are written to.

mod support;

use std::path::PathBuf;

use pley_fel::{Converter, Decoder, Plain, Refusal, Settings, Unit};
use support::check::Checker;
use support::{enlarge, ffmpeg, film, metadata, parse, single, views};

const RATE: (u32, u32) = (24_000, 1001);

fn clips() -> Vec<PathBuf> {
    let folder = std::env::var("PLEY_FEL_CLIPS").expect("PLEY_FEL_CLIPS is the folder with the clips");
    let only = std::env::var("PLEY_FEL_CLIP").unwrap_or_default();
    let mut clips: Vec<PathBuf> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "hevc"))
        .filter(|path| path.file_stem().unwrap().to_str().unwrap().contains(&only))
        .collect();
    clips.sort();
    clips
}

/// The access units of a stream whose units each end with the metadata.
fn access_units(stream: &[u8]) -> Vec<Vec<&[u8]>> {
    let mut units = vec![Vec::new()];
    for unit in parse::split(stream) {
        units.last_mut().unwrap().push(unit);
        if parse::kind(unit) == 62 {
            units.push(Vec::new());
        }
    }
    units.retain(|unit| unit.iter().any(|nal| parse::kind(nal) < 32));
    units
}

/// The times of the frames, from the numbers of the pictures: as a container would have them.
fn times(units: &[Vec<&[u8]>]) -> Vec<i64> {
    let mut sps = vec![None; 16];
    let mut pps = vec![None; 64];
    let (mut anchor, mut base, mut most) = (0i64, 0i64, 0i64);
    let mut numbers = Vec::new();
    for unit in units {
        for nal in unit {
            match parse::kind(nal) {
                33 => {
                    let read = parse::sps(nal);
                    let id = read.id as usize;
                    sps[id] = Some(read);
                }
                34 => {
                    let read = parse::pps(nal);
                    let id = read.id as usize;
                    pps[id] = Some(read);
                }
                _ => {}
            }
        }
        let nal = unit.iter().find(|nal| parse::kind(nal) < 32).unwrap();
        let slice = parse::slice(nal, &pps, &sps, |sps| (sps.size.0.div_ceil(64)) * sps.size.1.div_ceil(64));
        if matches!(slice.kind, 19 | 20) {
            base = most;
            anchor = 0;
        }
        let round = 1 << sps[0].as_ref().unwrap().order_bits;
        let mut order = anchor - anchor.rem_euclid(round) + slice.order as i64;
        if order - anchor > round / 2 {
            order -= round;
        } else if anchor - order >= round / 2 {
            order += round;
        }
        if !matches!(slice.kind, 0 | 2 | 4 | 6..=9) {
            anchor = order;
        }
        most = most.max(base + order + 1);
        numbers.push(base + order);
    }
    numbers.into_iter().map(|number| number * 1_001_000_000_000 / 24_000_000).map(|us| us * 1000).collect()
}

fn converted(units: &[Vec<&[u8]>], settings: Settings) -> Result<(Converter, Vec<Unit>), Refusal> {
    let first = units.iter().take(24).flatten().copied();
    let mut converter = Converter::new(settings, [], [], first)?;
    let mut out = Vec::new();
    for (unit, time) in units.iter().zip(times(units)) {
        converter.push(unit.iter().copied(), time, &mut out)?;
    }
    converter.flush(&mut out);
    Ok((converter, out))
}

#[test]
#[ignore = "needs clips"]
fn the_decoder_holds_what_the_stream_asks_for() {
    for clip in clips() {
        let name = clip.file_stem().unwrap().to_owned();
        let stream = std::fs::read(&clip).unwrap();
        let units = access_units(&stream);
        let mut started = std::time::Instant::now();
        let mut result = converted(&units, Settings::new(Decoder::New, RATE));
        // The structure of a film with a minimal layer is worth a check too, with metadata made up.
        let full: Vec<Vec<u8>> = (0..24).map(|seed| film::metadata(Some(1), seed)).collect();
        if let Err(refusal) = &result {
            println!("{name:?}: {refusal}; as if it were full:");
            assert_eq!(*refusal, Refusal::NotFel);
            let mut units = units.clone();
            for (index, unit) in units.iter_mut().enumerate() {
                unit.iter_mut().filter(|nal| parse::kind(nal) == 62).for_each(|nal| *nal = &full[index % full.len()]);
            }
            started = std::time::Instant::now();
            result = converted(&units, Settings::new(Decoder::New, RATE));
        }
        let (converter, out) = result.unwrap();
        let took = started.elapsed();
        if let Some(folder) = std::env::var_os("PLEY_FEL_OUT") {
            let stream: Vec<u8> = out.iter().flat_map(|unit| &unit.data).copied().collect();
            std::fs::write(PathBuf::from(folder).join(&name).with_extension("two-layer"), stream).unwrap();
        }
        let mut checker = Checker::new();
        let (mut shown, mut last) = (0, i64::MIN);
        let mut runs = Vec::new();
        let mut run = 0;
        for unit in &out {
            checker.read(&unit.data, unit.shown, unit.pts_ns);
            run += 1;
            if unit.shown {
                assert!(unit.pts_ns > last);
                last = unit.pts_ns;
                shown += 1;
                runs.push(std::mem::take(&mut run) - 1);
            }
        }
        assert_eq!(shown, units.len());
        let bytes: usize = out.iter().map(|unit| unit.data.len()).sum();
        println!(
            "{name:?}: {} frames, {} units, {:?}, buffers {:?} of {:?}, at most {} hidden in a \
             row, {:.2} % larger, {took:?}",
            units.len(),
            out.len(),
            converter.counts(),
            checker.most,
            checker.vps.as_ref().unwrap().buffers,
            runs[1..].iter().max().unwrap(),
            (bytes as f64 / stream.len() as f64 - 1.0) * 100.0,
        );
    }
}

/// A layer of the film by itself, and its frames' checksums in decoding order.
fn film_checksums(units: &[Vec<&[u8]>], enhancement: bool) -> Vec<String> {
    let mut stream = Vec::new();
    for unit in units.iter().flatten() {
        match parse::kind(unit) {
            63 if enhancement => single::append(&mut stream, &unit[2..]),
            62 | 63 => {}
            _ if enhancement => {}
            _ => single::append(&mut stream, unit),
        }
    }
    let shown = ffmpeg::checksums(stream);
    assert_eq!(shown.len(), units.len());
    let times = times(units);
    let mut order: Vec<usize> = (0..units.len()).collect();
    order.sort_by_key(|index| times[*index]);
    let mut decoded = vec![String::new(); units.len()];
    order.into_iter().zip(shown).for_each(|(index, checksum)| decoded[index] = checksum);
    decoded
}

/// Both layers decode to the film's own pictures, bit for bit, and so do the lower layer's copies.
#[test]
#[ignore = "needs clips"]
fn both_layers_decode_as_the_film_does() {
    for clip in clips() {
        let name = clip.file_stem().unwrap().to_owned();
        let stream = std::fs::read(&clip).unwrap();
        let units = access_units(&stream);
        let Ok((_, out)) = converted(&units, Settings::new(Decoder::New, RATE)) else { continue };
        for (layer, enhancement) in [(0, true), (1, false)] {
            let expected = film_checksums(&units, enhancement);
            let mut checker = Checker::new();
            let mut alone = Vec::new();
            // What each picture of the stream must be: a film's picture, or none for a grey one.
            let mut pictures = Vec::new();
            let mut numbers = std::collections::HashMap::new();
            let mut film = 0;
            for (index, unit) in out.iter().enumerate() {
                let seen = checker.read(&unit.data, unit.shown, unit.pts_ns);
                if layer == 1 && seen.made_of.is_some() {
                    continue;
                }
                single::append_layer(&mut alone, &unit.data, &seen, layer, &checker, None);
                pictures.push(if index < 40 {
                    None
                } else if unit.shown {
                    Some(numbers[&seen.made_of.unwrap()])
                } else {
                    numbers.insert(seen.order, film);
                    film += 1;
                    Some(film - 1)
                });
            }
            assert_eq!(film, units.len());
            let decoded = ffmpeg::checksums(alone);
            assert_eq!(decoded.len(), pictures.len());
            let grey = decoded[0].clone();
            for (checksum, picture) in decoded.iter().zip(&pictures) {
                assert_eq!(*checksum, picture.map_or(grey.clone(), |index: usize| expected[index].clone()));
            }
            println!("{name:?}: layer {layer}: {} pictures of {film} frames are the film's", pictures.len());
        }
    }
}

/// The samples of a frame of 10-bit 4:2:0, one color after the other.
fn samples(bytes: &[u8]) -> Vec<u16> {
    bytes.as_chunks().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect()
}

/// The standard's explicit weighted prediction from two pictures (clause 8.5.3.3.4.3), 10 bits.
fn combined(first: u16, second: u16, weights: [(i64, i64); 2], denominator: u64) -> u16 {
    let shift = denominator + 4;
    let sum = (i64::from(first) << 4) * weights[0].0
        + (i64::from(second) << 4) * weights[1].0
        + ((weights[0].1 * 4 + weights[1].1 * 4 + 1) << shift);
    (sum >> (shift + 1)).clamp(0, 1023) as u16
}

/// The made pictures' slices, in a stream of one layer where another of the film's pictures takes the
/// enlarged enhancement layer's place, decode to what the weights say.
#[test]
#[ignore = "needs clips"]
fn made_pictures_are_the_weighted_sum() {
    const SIZE: usize = 3840 * 2160 * 3;
    for clip in clips() {
        let name = clip.file_stem().unwrap().to_owned();
        let stream = std::fs::read(&clip).unwrap();
        let units = access_units(&stream);
        let Ok((_, out)) = converted(&units[..60], Settings::new(Decoder::New, RATE)) else { continue };
        let mut checker = Checker::new();
        let mut alone = Vec::new();
        // For each picture: its number, and when it is made, of which two and how.
        let mut pictures = Vec::new();
        for unit in &out {
            let seen = checker.read(&unit.data, unit.shown, unit.pts_ns);
            let first = &seen.slices[1][0].0;
            let used = first.references.iter().position(|(_, used)| *used);
            let other = seen.made_of.map(|_| first.references.get(used.unwrap() + 1).map(|(delta, _)| *delta));
            if other == Some(None) {
                continue;
            }
            let other = other.flatten();
            single::append_layer(&mut alone, &unit.data, &seen, 1, &checker, other);
            let made = other.map(|other| {
                let colors: Vec<_> = (0..3).map(|color| seen.weights.unwrap().map(|side| side[color])).collect();
                (seen.made_of.unwrap(), seen.order + other, colors, seen.denominators)
            });
            pictures.push((seen.order, made));
        }
        let mut stored: std::collections::HashMap<i64, Vec<u16>> = std::collections::HashMap::new();
        let mut checked = 0;
        ffmpeg::run(alone, &["-pix_fmt", "yuv420p10le", "-f", "rawvideo"], SIZE, |index, bytes| {
            let (order, made) = &pictures[index];
            let decoded = samples(bytes);
            let Some((first, second, colors, denominators)) = made else {
                stored.retain(|held, _| (held - order).abs() < 24);
                stored.insert(*order, decoded);
                return;
            };
            let (first, second) = (&stored[first], &stored[second]);
            for (at, sample) in decoded.iter().enumerate() {
                let color = (at * 6 / decoded.len()).saturating_sub(3);
                let denominator = denominators[usize::from(color > 0)];
                assert_eq!(*sample, combined(first[at], second[at], colors[color], denominator), "{index} at {at}");
            }
            checked += 1;
        });
        assert!(checked > 40);
        println!("{name:?}: {checked} made pictures are the weighted sum, sample for sample");
    }
}

/// How far samples are from what they should be, in the 1024 values of 10 bits.
#[derive(Clone)]
struct Distances {
    /// Counts for each 1/64.
    counts: Vec<u64>,
    sum: f64,
    signed: f64,
}

impl Distances {
    fn new() -> Self {
        Self { counts: vec![0; 1 << 16], sum: 0.0, signed: 0.0 }
    }

    fn add(&mut self, distance: f64) {
        self.counts[((distance.abs() * 64.0) as usize).min((1 << 16) - 1)] += 1;
        self.sum += distance.abs();
        self.signed += distance;
    }

    fn join(&mut self, other: &Self) {
        self.counts.iter_mut().zip(&other.counts).for_each(|(count, other)| *count += other);
        self.sum += other.sum;
        self.signed += other.signed;
    }
}

impl std::fmt::Display for Distances {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let all: u64 = self.counts.iter().sum();
        let within = |share: f64| {
            let mut left = (all as f64 * share) as u64;
            let place = self.counts.iter().position(|count| {
                left = left.saturating_sub(*count);
                left == 0
            });
            place.unwrap() as f64 / 64.0
        };
        let (mean, bias) = (self.sum / all as f64, self.signed / all as f64);
        let most = self.counts.iter().rposition(|count| *count > 0).unwrap() as f64 / 64.0;
        write!(f, "mean {mean:.3} (bias {bias:+.3}), 99.9 % within {:.2}, most {most:.1}", within(0.999))
    }
}

/// One of the film's frames: what it is made of.
struct Sample {
    base: Vec<u16>,
    enhancement: Vec<u16>,
    metadata: metadata::Metadata,
    converted: metadata::Metadata,
    weights: [parse::Weighting; 2],
    denominators: [u64; 2],
}

const LUMA: usize = 3840 * 2160;

/// Cuts a frame into its colors.
fn color(frame: &[u16], color: usize) -> &[u16] {
    let luma = frame.len() * 2 / 3;
    match color {
        0 => &frame[..luma],
        1 => &frame[luma..luma + luma / 4],
        _ => &frame[luma + luma / 4..],
    }
}

/// Both layers' picture enlarged, luma then chroma, for where the enhancement layer's samples are:
/// where the standard takes for granted, or half a line lower.
fn enlarged(enhancement: &[u16], lower: bool) -> Vec<u16> {
    let mut large = enlarge::enlarge(color(enhancement, 0), 1920, [0, if lower { 8 } else { 0 }], true);
    for chroma in 1..3 {
        large.extend(enlarge::enlarge(color(enhancement, chroma), 960, [0, if lower { 8 } else { 4 }], false));
    }
    large
}

/// The luma beside a chroma sample (ETSI GS CCM 001, clause 5.4.2.3.3).
fn beside(luma: &[u16], x: usize, y: usize) -> f64 {
    let row = |y: usize| {
        let at = |x: usize| u32::from(luma[y * 3840 + x.min(3839)]);
        at((2 * x).saturating_sub(1)) + 2 * at(2 * x) + at(2 * x + 1)
    };
    f64::from((row(2 * y) + row(2 * y + 1) + 4) >> 3)
}

/// Bends every sample of a frame, and adds a residual when there is one.
fn composed(frame: &[u16], by: &metadata::Metadata, enhancement: Option<&[u16]>) -> Vec<f32> {
    let table: Vec<f64> = (0..1024).map(|sample| by.bend(0, [f64::from(sample), 512.0, 512.0])).collect();
    let mut out = Vec::with_capacity(frame.len());
    out.extend(color(frame, 0).iter().map(|sample| table[usize::from(*sample)] as f32));
    for chroma in 1..3 {
        for y in 0..1080 {
            for x in 0..1920 {
                let at = |chroma: usize| f64::from(color(frame, chroma)[y * 1920 + x]);
                out.push(by.bend(chroma, [beside(color(frame, 0), x, y), at(1), at(2)]) as f32);
            }
        }
    }
    if let Some(enhancement) = enhancement {
        let tables: Vec<Vec<f64>> = (0..3).map(|c| (0..1024).map(|e| by.residue(c, f64::from(e))).collect()).collect();
        for (at, (sum, sample)) in out.iter_mut().zip(enhancement).enumerate() {
            let color = if at < LUMA { 0 } else { 1 + (at - LUMA) / (LUMA / 4) };
            *sum = (*sum + tables[color][usize::from(*sample)] as f32).clamp(0.0, 1.0);
        }
    }
    out
}

/// What the TV shows, against what Dolby's composer makes: with both layers, and with the base layer
/// alone.
#[test]
#[ignore = "needs clips"]
fn the_picture_is_close_to_the_composer_s() {
    const EVERY: usize = 48;
    for clip in clips() {
        let name = clip.file_stem().unwrap().to_owned();
        let stream = std::fs::read(&clip).unwrap();
        let units = access_units(&stream);
        let Ok((_, out)) = converted(&units, Settings::new(Decoder::New, RATE)) else { continue };
        let times = times(&units);
        let mut order: Vec<usize> = (0..units.len()).collect();
        order.sort_by_key(|index| times[*index]);
        let mut checker = Checker::new();
        let seen: Vec<_> = out.iter().map(|unit| checker.read(&unit.data, unit.shown, unit.pts_ns)).collect();
        let shown: Vec<_> = seen.iter().filter(|seen| seen.metadata.is_some()).collect();
        let layer = |enhancement: bool| {
            let mut alone = Vec::new();
            for unit in units.iter().flatten() {
                match parse::kind(unit) {
                    63 if enhancement => single::append(&mut alone, &unit[2..]),
                    62 | 63 => {}
                    _ if enhancement => {}
                    _ => single::append(&mut alone, unit),
                }
            }
            let select = format!("select=not(mod(n\\,{EVERY}))");
            let size = if enhancement { LUMA / 4 * 3 } else { LUMA * 3 };
            let mut frames = Vec::new();
            let arguments = ["-vf", &select, "-pix_fmt", "yuv420p10le", "-f", "rawvideo"];
            ffmpeg::run(alone, &arguments, size, |_, bytes| frames.push(samples(bytes)));
            frames
        };
        let (enhancement, base) = (layer(true), layer(false));
        assert_eq!(enhancement.len(), units.len().div_ceil(EVERY));
        let all: Vec<Sample> = std::iter::zip(base, enhancement)
            .enumerate()
            .map(|(index, (base, enhancement))| {
                let place = index * EVERY;
                let rpu = units[order[place]].iter().find(|unit| parse::kind(unit) == 62).unwrap();
                Sample {
                    base,
                    enhancement,
                    metadata: metadata::metadata(rpu),
                    converted: metadata::metadata(shown[place].metadata.as_ref().unwrap()),
                    weights: shown[place].weights.unwrap(),
                    denominators: shown[place].denominators,
                }
            })
            .collect();
        let compare = |sample: &Sample| -> Vec<[Distances; 2]> {
            let places = [enlarged(&sample.enhancement, false), enlarged(&sample.enhancement, true)];
            let made = |enhancement: &[u16]| -> Vec<f32> {
                let both = sample.base.iter().zip(enhancement).enumerate();
                let made: Vec<u16> = both
                    .map(|(at, (base, enhancement))| {
                        let color = if at < LUMA { 0 } else { 1 + (at - LUMA) / (LUMA / 4) };
                        let denominator = sample.denominators[usize::from(color > 0)];
                        combined(*base, *enhancement, sample.weights.map(|side| side[color]), denominator)
                    })
                    .collect();
                composed(&made, &sample.converted, None)
            };
            let truth = places.each_ref().map(|place| composed(&sample.base, &sample.metadata, Some(place)));
            let alone: Vec<f32> = sample.base.iter().map(|sample| f32::from(*sample) / 1024.0).collect();
            let bent = composed(&sample.base, &sample.metadata, None);
            let against = |shown: &[f32], truth: &[f32]| {
                let mut distances = [Distances::new(), Distances::new()];
                for (at, (shown, truth)) in shown.iter().zip(truth).enumerate() {
                    distances[usize::from(at >= LUMA)].add(f64::from(shown - truth) * 1024.0);
                }
                distances
            };
            vec![
                against(&made(&places[0]), &truth[0]),
                against(&made(&places[0]), &truth[1]),
                against(&made(&places[1]), &truth[1]),
                against(&truth[0], &truth[1]),
                against(&alone, &truth[1]),
                against(&bent, &truth[1]),
            ]
        };
        let mut sums = vec![[Distances::new(), Distances::new()]; 6];
        for samples in all.chunks(6) {
            let results: Vec<_> = std::thread::scope(|scope| {
                let threads: Vec<_> = samples.iter().map(|sample| scope.spawn(|| compare(sample))).collect();
                threads.into_iter().map(|thread| thread.join().unwrap()).collect()
            });
            for result in &results {
                for (sum, distances) in sums.iter_mut().zip(result) {
                    std::iter::zip(sum, distances).for_each(|(sum, distances)| sum.join(distances));
                }
            }
        }
        println!("{name:?}: {} frames, distances in 10-bit values", all.len());
        let titles = [
            "two layers, samples where the standard says; composer alike",
            "two layers, samples where the standard says; composer half a line lower",
            "two layers, samples half a line lower; composer alike",
            "the composer with samples half a line lower, or not",
            "base layer alone (profile 8.1)",
            "base layer alone, bent by the film's curves",
        ];
        for (title, [luma, chroma]) in titles.iter().zip(&sums) {
            println!("  {title}\n    luma   {luma}\n    chroma {chroma}");
        }
    }
}

/// FFmpeg decodes the upper layer as the second view of a film in 3D, with its own parameter sets and
/// slices, and makes the same pictures of both layers as the weights say.
#[test]
#[ignore = "needs clips"]
fn the_upper_layer_decodes_as_a_second_view() {
    const SIZE: usize = 3840 * 2160 * 3;
    for clip in clips() {
        let name = clip.file_stem().unwrap().to_owned();
        let stream = std::fs::read(&clip).unwrap();
        let units = access_units(&stream);
        let Ok((_, out)) = converted(&units[..60], Settings::new(Decoder::New, RATE)) else { continue };
        let mut checker = Checker::new();
        let mut views = Vec::new();
        // What FFmpeg gives: each unit's lower picture, and the upper one when it shows.
        let mut pictures = Vec::new();
        for unit in &out {
            let seen = checker.read(&unit.data, unit.shown, unit.pts_ns);
            // Beside a made picture, the lower layer has another one than that which it is made of.
            let references = &seen.slices[1][0].0.references;
            let made = seen.made_of.map(|own| {
                let other = references.iter().map(|(delta, _)| seen.order + delta).find(|other| *other != own);
                (own, other.unwrap_or(own))
            });
            views::append_views(&mut views, &unit.data, &seen, made.map(|(_, other)| other - seen.order), &checker);
            pictures.push((seen.order, made, None));
            if let Some(made) = made.filter(|_| unit.shown) {
                pictures.push((seen.order, Some(made), Some((seen.weights.unwrap(), seen.denominators))));
            }
        }
        let mut film: std::collections::HashMap<i64, Vec<u16>> = std::collections::HashMap::new();
        let (mut decoded, mut checked) = (0, 0);
        let arguments = ["-map", "0:v:view:all", "-pix_fmt", "yuv420p10le", "-f", "rawvideo"];
        ffmpeg::run(views, &arguments, SIZE, |index, bytes| {
            let picture = samples(bytes);
            decoded += 1;
            match &pictures[index] {
                (order, None, _) => {
                    film.retain(|held, _| (held - order).abs() < 64);
                    film.insert(*order, picture);
                }
                (order, Some((_, other)), None) => {
                    assert!(picture == film[other], "{index}: the lower layer's copy");
                    // The grey pictures before the film are made of each other.
                    if *order < 40 {
                        film.insert(*order, picture);
                    }
                }
                (_, Some((own, other)), Some((weights, denominators))) => {
                    let (own, other) = (&film[own], &film[other]);
                    for (at, sample) in picture.iter().enumerate() {
                        let color = if at < LUMA { 0 } else { 1 + (at - LUMA) / (LUMA / 4) };
                        let denominator = denominators[usize::from(color > 0)];
                        let made = combined(own[at], other[at], weights.map(|side| side[color]), denominator);
                        assert_eq!(*sample, made, "{index} at {at}");
                    }
                    checked += usize::from(own != other);
                }
            }
        });
        assert_eq!(decoded, pictures.len());
        assert!(checked > 40);
        println!("{name:?}: {checked} pictures of the second view are made of both");
    }
}

/// The plain stream has the base layer's pictures, and metadata that FFmpeg reads as profile 8's.
#[test]
#[ignore = "needs clips"]
fn the_plain_stream_is_profile_8() {
    for clip in clips() {
        let name = clip.file_stem().unwrap().to_owned();
        let stream = std::fs::read(&clip).unwrap();
        let units = access_units(&stream);
        let mut plain = Plain::new([]);
        let mut data = Vec::new();
        let started = std::time::Instant::now();
        units.iter().for_each(|unit| plain.convert(unit.iter().copied(), &mut data));
        println!("{name:?}: {} frames in {:?}", units.len(), started.elapsed());
        let mut start = Vec::new();
        plain = Plain::new([]);
        units[..120].iter().for_each(|unit| plain.convert(unit.iter().copied(), &mut start));
        let mut base = Vec::new();
        for unit in units[..120].iter().flatten().filter(|unit| parse::kind(unit) < 62) {
            single::append(&mut base, unit);
        }
        assert_eq!(ffmpeg::checksums(start.clone()), ffmpeg::checksums(base));
        let mut frames = 0;
        ffmpeg::probe(start, &["-show_frames"], |section| {
            if section.contains("Dolby Vision Metadata") {
                frames += 1;
                for field in [
                    "rpu_type=2",
                    "vdr_rpu_profile=1",
                    "disable_residual_flag=1",
                    "el_spatial_resampling_filter_flag=0",
                ] {
                    assert!(section.lines().any(|line| line == field), "{field}: {section}");
                }
            }
        });
        assert_eq!(frames, 120);
    }
}
