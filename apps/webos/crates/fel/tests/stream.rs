//! The converter on made-up films: every unit it gives out passes the model of the TV's decoder, and
//! holds the film's pictures untouched.

mod support;

use std::collections::BTreeMap;

use pley_fel::{Converter, Counts, Decoder, Plain, Refusal, Settings, Unit};
use support::check::{Checker, Seen};
use support::film::{self, Dice, FRAME, Frame, Style};
use support::metadata::{self, Piece};
use support::parse::{self, Slice};

/// Grey units before the film, there and after each jump.
const RUN_IN: usize = 40;

fn settings() -> Settings {
    Settings::new(Decoder::New, (24, 1))
}

fn units(frame: &Frame) -> impl Iterator<Item = &[u8]> {
    frame.units.iter().map(Vec::as_slice)
}

fn converter(film: &[Frame], settings: Settings) -> Result<Converter, Refusal> {
    Converter::new(settings, [], [], film.iter().take(3).flat_map(units))
}

fn convert(film: &[Frame], settings: Settings) -> (Vec<Unit>, Counts) {
    let mut converter = converter(film, settings).unwrap();
    let mut out = Vec::new();
    for frame in film {
        converter.push(units(frame), frame.time, &mut out).unwrap();
    }
    converter.flush(&mut out);
    (out, converter.counts())
}

/// Reads units with the model of the decoder.
fn check(out: &[Unit]) -> (Vec<Seen>, Checker) {
    let mut checker = Checker::new();
    let seen = out.iter().map(|unit| checker.read(&unit.data, unit.shown, unit.pts_ns)).collect();
    (seen, checker)
}

fn shown_times(out: &[Unit]) -> Vec<i64> {
    out.iter().filter(|unit| unit.shown).map(|unit| unit.pts_ns).collect()
}

/// The slices of one layer of the film, read by the tests' own parser.
struct Original {
    sps: Vec<Option<parse::Sps>>,
    pps: Vec<Option<parse::Pps>>,
}

impl Original {
    fn new() -> Self {
        Self { sps: vec![None; 16], pps: vec![None; 64] }
    }

    fn read<'a>(&mut self, units: impl Iterator<Item = &'a [u8]>) -> Vec<(Slice, &'a [u8])> {
        let mut slices = Vec::new();
        for unit in units {
            match parse::kind(unit) {
                33 => self.sps[0] = Some(parse::sps(unit)),
                34 => {
                    let pps = parse::pps(unit);
                    let id = pps.id as usize;
                    self.pps[id] = Some(pps);
                }
                0..=31 => {
                    let trees = |sps: &parse::Sps| sps.size.0.div_ceil(64) * sps.size.1.div_ceil(64);
                    let slice = parse::slice(unit, &self.pps, &self.sps, trees);
                    slices.push((slice.clone(), &unit[slice.data..]));
                }
                _ => {}
            }
        }
        slices
    }
}

/// What a slice says about how its blocks are coded: everything but its place in the stream.
fn coding(slice: &Slice) -> Slice {
    let references = slice.references.iter().filter(|(_, used)| *used).copied().collect();
    let (kind, layer, pps, order, output) = (0, 0, 0, 0, true);
    let at = parse::Places::default();
    Slice { kind, layer, pps, order, output, references, at, data: 0, ..slice.clone() }
}

/// The styles of film there are, and some there could be.
fn styles() -> Vec<Style> {
    let plain = Style::default();
    vec![
        plain.clone(),
        Style { groups: vec![13, 24, 5], distance: 8, slices: 3, ..plain.clone() },
        Style { mixed: true, slices: 4, seed: 5, ..plain.clone() },
        Style { distance: 1, order_bits: [4, 6], ..plain.clone() },
        // Open groups, whose first pictures refer to the group before.
        Style { keyframes: vec![20, 21, 21], groups: vec![24, 16], order_bits: [6, 5], ..plain.clone() },
        Style { keyframes: vec![21], mixed: true, slices: 2, ahead: 7, order_bits: [8, 6], seed: 9, ..plain.clone() },
        // Closed ones with pictures shown before their keyframe.
        Style { keyframes: vec![20, 19], groups: vec![17, 12], distance: 4, ..plain.clone() },
        // One keyframe and long counts.
        Style { groups: vec![400], order_bits: [4, 5], distance: 3, ..plain.clone() },
        Style { groups: vec![1], ..plain.clone() },
        Style { window: true, ..plain },
    ]
}

#[test]
fn every_kind_of_film_passes_the_decoder_s_model() {
    for style in styles() {
        let film = film::film(&style, 150);
        let (out, counts) = convert(&film, settings());
        let (seen, checker) = check(&out);
        // Every frame shows once, at its time.
        let mut times: Vec<i64> = film.iter().map(|frame| frame.time).collect();
        times.sort_unstable();
        assert_eq!(shown_times(&out), times, "{style:?}");
        let all = film.len() as u64;
        assert_eq!(counts, Counts { shown: all, enhanced: all, dropped: 0 }, "{style:?}");
        assert_eq!(out.len(), RUN_IN + 2 * film.len());
        // The buffers that are asked for are used, and no more.
        let vps = checker.vps.as_ref().unwrap();
        assert_eq!(vps.levels, [180; 3]);
        assert_eq!((vps.rate, checker.sps[0].as_ref().unwrap().rate), ((24, 1), (24, 1)));
        assert_eq!(checker.sps[0].as_ref().unwrap().colors, [9, 16, 9]);
        assert_eq!(checker.sps[1].as_ref().unwrap().colors, [9, 16, 9]);
        // A hidden unit says when the next one shows.
        for (at, unit) in out.iter().enumerate() {
            let next = out[at..].iter().find(|unit| unit.shown).unwrap();
            assert_eq!(unit.pts_ns, next.pts_ns);
            assert_eq!(unit.keyframe, seen[at].start);
        }
        // Hidden pictures are the film's, in its order, and the shown ones are made of them.
        let mut originals = [Original::new(), Original::new()];
        let mut hidden = std::iter::zip(&out, &seen).skip(RUN_IN).filter(|(unit, _)| !unit.shown);
        let mut numbers = BTreeMap::new();
        for frame in &film {
            let (unit, seen) = hidden.next().unwrap();
            if seen.start {
                numbers.clear();
            }
            numbers.insert(seen.order, frame.time);
            for (layer, original) in originals.iter_mut().enumerate() {
                let upper = layer == 1;
                let slices = if upper {
                    original.read(units(frame).filter(|unit| parse::kind(unit) != 63))
                } else {
                    original.read(units(frame).filter(|unit| parse::kind(unit) == 63).map(|unit| &unit[2..]))
                };
                assert_eq!(slices.len(), seen.slices[layer].len());
                for ((slice, data), (written, place)) in slices.iter().zip(&seen.slices[layer]) {
                    assert_eq!(coding(slice), coding(written), "{style:?}");
                    assert!(unit.data[place.clone()][written.data..] == **data, "the slice's data");
                }
            }
        }
        assert!(hidden.next().is_none());
    }
}

/// The frame a shown unit is made of has the same time, whatever the order they came in.
#[test]
fn shown_pictures_are_made_of_their_own_frame() {
    for style in styles() {
        let film = film::film(&style, 90);
        let (out, _) = convert(&film, settings());
        let (seen, _) = check(&out);
        let mut film = film.iter();
        let mut numbers = BTreeMap::new();
        for (unit, seen) in std::iter::zip(&out, &seen).skip(RUN_IN) {
            if seen.start {
                numbers.clear();
            }
            if unit.shown {
                assert_eq!(numbers[&seen.made_of.unwrap()], unit.pts_ns);
            } else {
                numbers.insert(seen.order, film.next().unwrap().time);
            }
        }
    }
}

#[test]
fn the_first_units_are_grey_and_hidden() {
    let film = film::film(&Style::default(), 10);
    let (out, _) = convert(&film, settings());
    let (seen, _) = check(&out);
    for (at, (unit, seen)) in std::iter::zip(&out, &seen).take(RUN_IN).enumerate() {
        assert!(!unit.shown && seen.order == at as i64 && seen.start == (at == 0));
        assert_eq!(seen.made_of, (at > 0).then_some(at as i64 - 1));
        // The upper layer's picture alone.
        if let Some([base, enhancement]) = seen.weights {
            assert_eq!((base, enhancement), ([(128, 0); 3], [(0, 0); 3]));
        }
    }
    // The film starts at its own keyframe, and shows it at once.
    assert!(seen[RUN_IN].start && !out[RUN_IN].shown && out[RUN_IN + 1].shown);
    // Mastering display and light level stay, the messages around them go.
    let kept =
        |unit: &Unit| parse::split(&unit.data).into_iter().find(|unit| parse::kind(unit) == 39).unwrap().to_vec();
    for unit in [&out[0], &out[RUN_IN]] {
        let messages = kept(unit);
        assert_eq!((messages[2], messages[3], messages.len()), (137, 24, 2 + 26 + 6 + 1));
        assert_eq!(messages[28..], [144, 4, 3, 232, 1, 144, 0x80]);
    }
}

#[test]
fn weights_and_metadata_are_what_the_film_s_say() {
    for step in [1, 2, 3] {
        let film = film::film(&Style { step: Some(step), ..Style::default() }, 30);
        let (out, _) = convert(&film, settings());
        let (seen, _) = check(&out);
        let mut frames: Vec<&Frame> = film.iter().collect();
        frames.sort_by_key(|frame| frame.time);
        let shown = std::iter::zip(&out, &seen).filter(|(unit, _)| unit.shown);
        for ((_, seen), frame) in shown.zip(frames) {
            let before = metadata::metadata(frame.units.last().unwrap());
            let after = metadata::metadata(seen.metadata.as_ref().unwrap());
            // The curves stay, the residual goes, and the matrix is profile 8.1's.
            assert_eq!((&before.pivots, &before.pieces), (&after.pivots, &after.pieces));
            assert!(before.smaller && !before.no_residual && !after.smaller && after.no_residual);
            assert_eq!(after.matrix, [9574, 0, 13802, 9574, 63996, 60188, 9574, 17610, 0]);
            // The offsets and the other matrix are profile 8.1's too, the rest is the film's.
            assert_eq!(
                after.display[..12],
                [1 << 24, 1 << 27, 1 << 27, 7222, 8771, 390, 2654, 12430, 1300, 0, 422, 15962]
            );
            assert_eq!(before.display[12..], after.display[12..]);
            let [base, enhancement] = seen.weights.unwrap();
            assert_eq!(seen.denominators, [6, 6]);
            // The whole range of both layers, against the composer's formula. A made sample is a whole
            // number, and the composer takes half a step off each residual.
            for color in 0..3 {
                for (sample, extra) in [(100, 480), (300, 512), (500, 513), (640, 560), (700, 470)] {
                    let made = {
                        let sum = (sample << 4) * base[color].0
                            + (extra << 4) * enhancement[color].0
                            + ((4 * base[color].1 + 4 * enhancement[color].1 + 1) << 10);
                        (sum >> 11).clamp(0, 1023) as f64
                    };
                    let colors = |own: f64| std::array::from_fn(|c| if c == color { own } else { 512.0 });
                    let shown = after.bend(color, colors(made));
                    let exact = before.bend(color, colors(sample as f64)) + before.residue(color, extra as f64);
                    let distance = (shown - exact) * 1024.0;
                    let steps = step as f64 / 4.0;
                    let allowed = 0.5 + 0.5 * steps + 0.06 * (extra as f64 - 512.0).abs() * steps;
                    assert!(distance.abs() < allowed, "color {color}: {sample} {extra}: {distance}");
                }
            }
        }
    }
}

#[test]
fn a_jump_ends_the_stream_and_starts_another() {
    for style in styles().into_iter().filter(|style| style.groups != [400]) {
        let film = film::film(&style, 150);
        let mut converter = converter(&film, settings()).unwrap();
        let mut out = Vec::new();
        for frame in &film[..60] {
            converter.push(units(frame), frame.time, &mut out).unwrap();
        }
        let before = out.len();
        // The film goes on from an earlier keyframe, or a later one.
        let keys: Vec<usize> = (1..film.len() - 1).filter(|at| film[*at].kind >= 16).collect();
        let mut checker = Checker::new();
        out.iter().for_each(|unit| drop(checker.read(&unit.data, unit.shown, unit.pts_ns)));
        for key in [keys[keys.len() - 1], keys[0]] {
            converter.reset_for_seek();
            let start = out.len();
            for frame in &film[key..] {
                converter.push(units(frame), frame.time, &mut out).unwrap();
            }
            converter.flush(&mut out);
            assert!(out[start].data.starts_with(&[0, 0, 0, 1, 0x48, 1, 0, 0, 0, 1, 0x48, 9]), "both layers end");
            assert!(out[start].keyframe && !out[start].shown);
            out[start..].iter().for_each(|unit| drop(checker.read(&unit.data, unit.shown, unit.pts_ns)));
            // Pictures before an open keyframe need what came before it, and are left out.
            let kept = |frame: &&Frame| film[key].kind != 21 || frame.place >= film[key].place;
            let mut times: Vec<i64> = film[key..].iter().filter(kept).map(|frame| frame.time).collect();
            times.sort_unstable();
            assert_eq!(shown_times(&out[start..]), times, "{style:?}");
        }
        assert!(before > RUN_IN);
    }
}

/// Without the units of the enhancement layer for a while.
#[test]
fn a_missing_enhancement_layer_is_bridged() {
    let style = Style { groups: vec![24], ..Style::default() };
    let mut film = film::film(&style, 120);
    let lost = 30..40;
    for frame in &mut film[lost.clone()] {
        frame.units.retain(|unit| parse::kind(unit) != 63);
    }
    let (out, counts) = convert(&film, settings());
    let (seen, _) = check(&out);
    // From the first lost picture to the next keyframe.
    let next = (lost.start..film.len()).find(|at| film[*at].kind == 20).unwrap();
    let without: Vec<i64> = film[lost.start..next].iter().map(|frame| frame.time).collect();
    let all = film.len() as u64;
    assert_eq!(counts, Counts { shown: all, enhanced: all - without.len() as u64, dropped: 0 });
    for (unit, seen) in std::iter::zip(&out, &seen).filter(|(unit, _)| unit.shown) {
        let [base, enhancement] = seen.weights.unwrap();
        let after = metadata::metadata(seen.metadata.as_ref().unwrap());
        let alone = without.contains(&unit.pts_ns);
        assert_eq!(base.iter().chain(&enhancement).all(|(weight, _)| [0, 128].contains(weight)), alone);
        assert_eq!(after.pivots[0], [0, 400, 1023], "the curves stay");
    }
    // It may be missing from the start, or for good.
    let mut film = film::film(&style, 60);
    let mut converter = converter(&film, settings()).unwrap();
    for frame in &mut film {
        frame.units.retain(|unit| parse::kind(unit) != 63);
    }
    let mut out = Vec::new();
    film.iter().for_each(|frame| converter.push(units(frame), frame.time, &mut out).unwrap());
    converter.flush(&mut out);
    check(&out);
    assert_eq!(converter.counts(), Counts { shown: film.len() as u64, enhanced: 0, dropped: 0 });
}

/// The enhancement layer has a keyframe where the base layer has none, and the other way around.
#[test]
fn keyframes_of_one_layer_alone_keep_the_count() {
    let long = film::film(&Style { groups: vec![48], distance: 1, ..Style::default() }, 96);
    let short = film::film(&Style { groups: vec![16], distance: 1, ..Style::default() }, 96);
    for (base, enhancement) in [(&long, &short), (&short, &long)] {
        let mut film = base.clone();
        for (frame, other) in film.iter_mut().zip(enhancement) {
            assert_eq!(frame.time, other.time);
            frame.units.retain(|unit| parse::kind(unit) != 63);
            frame.units.extend(other.units.iter().filter(|unit| parse::kind(unit) == 63).cloned());
            let last = frame.units.iter().position(|unit| parse::kind(unit) == 62).unwrap();
            let metadata = frame.units.remove(last);
            frame.units.push(metadata);
        }
        let (out, counts) = convert(&film, settings());
        check(&out);
        assert_eq!(counts, Counts { shown: 96, enhanced: 96, dropped: 0 });
    }
}

#[test]
fn a_change_of_parameters_starts_a_new_stream() {
    let mut film = film::film(&Style::default(), 48);
    let mut more = film::film(&Style { size: (320, 192), distance: 2, ..Style::default() }, 48);
    more.iter_mut().for_each(|frame| frame.time += 48 * FRAME);
    film.extend(more);
    let (out, counts) = convert(&film, settings());
    let (_, checker) = check(&out);
    assert_eq!(counts, Counts { shown: 96, enhanced: 96, dropped: 0 });
    assert_eq!(checker.vps.unwrap().sizes, [(160, 96), (320, 192)]);
    assert_eq!(out.iter().filter(|unit| unit.data.starts_with(&[0, 0, 0, 1, 0x48])).count(), 1);
}

#[test]
fn a_damaged_picture_costs_the_frames_up_to_the_next_keyframe() {
    let mut film = film::film(&Style::default(), 72);
    // A picture that others refer to.
    let lost = (30..40).find(|at| film[*at].kind == 1).unwrap();
    let slice = film[lost].units.iter().position(|unit| parse::kind(unit) < 32).unwrap();
    film[lost].units[slice].truncate(4);
    let (out, counts) = convert(&film, settings());
    check(&out);
    assert_eq!(counts.dropped, 48 - lost as u64);
    assert_eq!(counts.shown, 72 - counts.dropped);
}

/// A frame whose place has passed isn't shown, but goes to the decoder at once: such frames without
/// end must not pile up.
#[test]
fn frames_that_come_too_late_do_not_pile_up() {
    let film = film::film(&Style { distance: 1, groups: vec![2], keyframes: vec![21], ..Style::default() }, 10);
    let mut converter = converter(&film, settings()).unwrap();
    let mut out = Vec::new();
    film[..7].iter().for_each(|frame| converter.push(units(frame), frame.time, &mut out).unwrap());
    // Two keyframes that go on with the count, again and again.
    for _ in 0..50 {
        for late in [0, 2] {
            out.clear();
            converter.push(units(&film[late]), film[late].time, &mut out).unwrap();
            assert_eq!((out.len(), out[0].shown, out[0].pts_ns), (1, false, film[6].time));
        }
    }
    assert_eq!(converter.counts(), Counts { shown: 7, enhanced: 7, dropped: 100 });
}

#[test]
fn the_enhancement_layer_s_place_can_be_told() {
    let film = film::film(&Style::default(), 10);
    let read = |settings| check(&convert(&film, settings).0).1.pps[1].clone().unwrap();
    assert_eq!(read(settings()).phases, None);
    let placed = read(Settings { place_enhancement: true, ..settings() });
    // Half a line of the larger picture down: four sixteenths of a line of the smaller.
    assert_eq!(placed.phases, Some([0, 8, 8, 16]));
}

/// Lines that aren't shown are no part of what is laid over the other layer.
#[test]
fn only_what_is_shown_of_the_layers_is_aligned() {
    let film = film::film(&Style { window: true, ..Style::default() }, 10);
    let (_, checker) = check(&convert(&film, settings()).0);
    assert_eq!(checker.vps.as_ref().unwrap().sizes, [(128, 80), (256, 160)]);
    // In the finished picture, then in the enhancement layer, in steps of two lines.
    assert_eq!(checker.pps[1].as_ref().unwrap().regions, [[0, 0, 0, 8], [0, 0, 0, 4]]);
}

/// Metadata may leave out its curves when they are those of the frame before.
#[test]
fn metadata_that_repeats_its_curves_goes_out_whole() {
    let mut whole = film::film(&Style::default(), 48);
    let mut short = whole.clone();
    for (index, (whole, short)) in std::iter::zip(&mut whole, &mut short).enumerate() {
        let scene = index as u64 / 24;
        let last = film::metadata(Some(1), scene);
        let repeated = film::metadata_that_repeats(Some(1), scene);
        *short.units.last_mut().unwrap() = if index % 24 == 0 { last.clone() } else { repeated };
        *whole.units.last_mut().unwrap() = last;
    }
    assert_ne!(whole[1].units, short[1].units);
    assert!(convert(&whole, settings()) == convert(&short, settings()));
}

/// Where a residual can't be expressed, the base layer is shown.
#[test]
fn a_residual_that_is_too_strong_is_left_out() {
    let film = film::film(&Style { step: Some(8), ..Style::default() }, 30);
    let (out, counts) = convert(&film, settings());
    check(&out);
    assert_eq!((counts.shown, counts.enhanced), (film.len() as u64, 0));
}

#[test]
fn what_has_no_full_enhancement_layer_is_refused() {
    let refused = |film: &[Frame], settings| converter(film, settings).err().expect("refused");
    let minimal = film::film(&Style { step: None, ..Style::default() }, 5);
    assert_eq!(refused(&minimal, settings()), Refusal::NotFel);
    let full = film::film(&Style::default(), 5);
    let without = |kind: u8| {
        let mut film = full.clone();
        film.iter_mut().for_each(|frame| frame.units.retain(|unit| parse::kind(unit) != kind));
        film
    };
    assert_eq!(refused(&without(63), settings()), Refusal::NotFel);
    assert_eq!(refused(&without(62), settings()), Refusal::NotFel);
    assert!(matches!(refused(&without(33), settings()), Refusal::Unsupported(_)));
    let old = Settings::new(Decoder::Old, (24, 1));
    assert!(matches!(refused(&full, old), Refusal::Unsupported(_)));
    // Six pictures to hold are one too many, with the current one, the made one and one that stays free.
    let deep = film::film(&Style { distance: 64, groups: vec![128], ..Style::default() }, 128);
    assert!(matches!(refused(&deep, settings()), Refusal::Unsupported(_)));
    assert!(matches!(refused(&full, Settings::new(Decoder::New, (0, 1))), Refusal::Unsupported(_)));
}

/// Parameter sets from the container do as well as those in the stream.
#[test]
fn parameter_sets_may_come_from_the_container() {
    let mut film = film::film(&Style::default(), 30);
    let is_set = |unit: &Vec<u8>| (32..35).contains(&parse::kind(unit));
    let is_other_set = |unit: &Vec<u8>| parse::kind(unit) == 63 && (32..35).contains(&parse::kind(&unit[2..]));
    let base: Vec<Vec<u8>> = film[0].units.iter().filter(|unit| is_set(unit)).cloned().collect();
    let other: Vec<Vec<u8>> =
        film[0].units.iter().filter(|unit| is_other_set(unit)).map(|unit| unit[2..].to_vec()).collect();
    film.iter_mut().for_each(|frame| frame.units.retain(|unit| !is_set(unit) && !is_other_set(unit)));
    let first = film[..1].iter().flat_map(units);
    let (sets, others) = (base.iter().map(Vec::as_slice), other.iter().map(Vec::as_slice));
    let mut converter = Converter::new(settings(), sets.clone(), others, first).unwrap();
    let mut out = Vec::new();
    film.iter().for_each(|frame| converter.push(units(frame), frame.time, &mut out).unwrap());
    converter.flush(&mut out);
    check(&out);
    assert_eq!(converter.counts().enhanced, film.len() as u64);
    // The plain stream gets them at its keyframes.
    let mut plain = Plain::new(sets);
    for frame in &film {
        let mut data = Vec::new();
        plain.convert(units(frame), &mut data);
        let kinds: Vec<u8> = parse::split(&data).into_iter().map(parse::kind).collect();
        assert_eq!(kinds.contains(&33), frame.kind == 20);
        assert!(!kinds.contains(&63) && kinds.last() == Some(&62));
    }
}

#[test]
fn plain_metadata_keeps_a_minimal_layer_s_curves_alone() {
    for step in [None, Some(1)] {
        let film = film::film(&Style { step, ..Style::default() }, 3);
        let mut plain = Plain::new([]);
        for frame in &film {
            let mut data = Vec::new();
            plain.convert(units(frame), &mut data);
            let unit = *parse::split(&data).last().unwrap();
            let after = metadata::metadata(unit);
            assert!(after.no_residual && !after.smaller);
            assert_eq!(after.pivots[0], [0, 1023]);
            assert_eq!(after.pieces[0], [Piece::Polynomial(vec![0.0, 1.0])]);
        }
    }
}

/// Damages a film at random.
fn damage(film: &mut [Frame], dice: &mut Dice) {
    for _ in 0..1 + dice.below(12) {
        let frame = dice.below(film.len());
        let units = &mut film[frame].units;
        if units.is_empty() {
            continue;
        }
        let unit = dice.below(units.len());
        match dice.below(8) {
            0 => drop(units.remove(unit)),
            1 => {
                let twice = units[unit].clone();
                units.insert(dice.below(units.len() + 1), twice);
            }
            2 => {
                let length = dice.below(units[unit].len() + 1);
                units[unit].truncate(length);
            }
            3 => {
                let other = dice.below(units.len());
                units.swap(unit, other);
            }
            4 => {
                let other = dice.below(film.len());
                film.swap(frame, other);
            }
            // The headers are at the start.
            kind => {
                let length = units[unit].len();
                if length > 0 {
                    let at = dice.below(if kind == 5 { length } else { length.min(40) });
                    units[unit][at] ^= 1 << dice.below(8);
                }
            }
        }
    }
}

/// Takes the start codes out of units that damage put there: a unit of a container has none.
fn without_start_codes(film: &mut [Frame]) {
    for unit in film.iter_mut().flat_map(|frame| &mut frame.units) {
        for at in 2..unit.len() {
            if unit[at - 2..at] == [0, 0] && unit[at] < 3 {
                unit[at] = 3;
            }
        }
    }
}

/// Whatever comes in, nothing panics, and what goes out is still a stream the TV's decoder takes. For
/// 60 films, the same each time, or for the seconds `PLEY_FEL_FUZZ` says, from the seed
/// `PLEY_FEL_SEED`.
#[test]
fn damaged_films_make_sound_streams() {
    let seconds = std::env::var("PLEY_FEL_FUZZ").ok().and_then(|text| text.parse().ok());
    let seed = std::env::var("PLEY_FEL_SEED").ok().and_then(|text| u64::from_str_radix(&text, 16).ok());
    let mut dice = Dice(seed.unwrap_or(0x1234_5678_9ABC_DEF1));
    let styles = styles();
    let films: Vec<Vec<Frame>> = styles.iter().map(|style| film::film(style, 40)).collect();
    let mut rounds = 0;
    let mut sums = Counts::default();
    let start = std::time::Instant::now();
    while seconds.map_or(rounds < 60, |seconds| start.elapsed() < std::time::Duration::from_secs(seconds)) {
        let seed = dice.0;
        let mut film = films[dice.below(films.len())].clone();
        damage(&mut film, &mut dice);
        // Slice data goes through as it comes, so start codes within it do too.
        let checked = !dice.one_in(4);
        if checked {
            without_start_codes(&mut film);
        }
        let jump = dice.one_in(3).then(|| dice.below(film.len()));
        let result = std::panic::catch_unwind(|| {
            let Ok(mut converter) = converter(&film, settings()) else { return Counts::default() };
            let mut plain = Plain::new([]);
            let mut checker = Checker::new();
            for (at, frame) in film.iter().enumerate() {
                let mut out = Vec::new();
                if jump == Some(at) {
                    converter.reset_for_seek();
                }
                if converter.push(units(frame), frame.time, &mut out).is_err() {
                    break;
                }
                if at + 1 == film.len() {
                    converter.flush(&mut out);
                }
                // The film's times may go back when its frames are shuffled.
                if checked {
                    out.iter().for_each(|unit| drop(checker.read(&unit.data, unit.shown, 0)));
                }
                plain.convert(units(frame), &mut Vec::new());
            }
            converter.counts()
        });
        let counts = result.unwrap_or_else(|_| panic!("seed {seed:#x}"));
        sums.shown += counts.shown;
        sums.enhanced += counts.enhanced;
        sums.dropped += counts.dropped;
        rounds += 1;
    }
    println!("{rounds} films, {sums:?}, on from {:#x}", dice.0);
    // Damage costs the frames up to the next keyframe, no more.
    assert!(3 * sums.shown > sums.dropped && 2 * sums.enhanced > sums.shown);
}
