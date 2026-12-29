//! The packer against streams made here, unit by unit, as TrueHD lays them out.

use crate::mat::{DATA_AT, END_AT, MIDDLE_AT, RESUME_AT};
use crate::unit::crc;
use crate::{BURST, Format, Packer};

const MS: i64 = 1_000_000;

// ---- a stream, built unit by unit

/// A deterministic run of numbers.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, most: u64) -> u64 {
        self.next() % most
    }
}

/// The format of a major sync: its rate's code, its channels' bits, its substreams.
#[derive(Clone, Copy)]
struct Kind {
    rate: u8,
    substreams: usize,
    atmos: bool,
}

const ATMOS: Kind = Kind { rate: 0, substreams: 4, atmos: true };

/// A unit of `size` bytes due at `input`; with a major sync when it has an `output`.
fn unit(kind: Kind, size: usize, input: u16, output: Option<u16>, dice: &mut Dice) -> Vec<u8> {
    let mut u = vec![(size >> 9) as u8, (size / 2) as u8, (input >> 8) as u8, input as u8];
    if output.is_some() {
        u.extend([0xF8, 0x72, 0x6F, 0xBA, kind.rate << 4, 0x17, 0x80, 0x4F, 0xB7, 0x52, 0x10, 0, 0, 0, 0x88, 0]);
        u.extend([(kind.substreams as u8) << 4 | 3, if kind.atmos { 0xFC } else { 0x7C }]);
        // The channels' meaning, going on for 4 bytes past its 8, and the check.
        u.extend([0, 0, 0, 0, 0, 0, 0, 1, 0x10, 0, 0, 0]);
        let check = crc(&u[4..u.len() - 2]);
        u.extend(check.to_be_bytes());
    }
    let directory = u.len();
    let mut check = u[..4].iter().fold(0, |x, b| x ^ b);
    for n in 0..kind.substreams {
        // The second substream says something more of itself, as some do.
        u.extend(if n == 1 { &[0xA0, 0x20, 0x01, 0x10][..] } else { &[0x20, 0x20][..] });
    }
    check = u[directory..].iter().fold(check, |x, b| x ^ b);
    if let Some(output) = output {
        u.extend([0xF1, 0xEA, (output >> 8) as u8, output as u8]);
    }
    // Never two zero bytes in a row, so that a unit's end shows.
    while u.len() < size {
        u.push(dice.next() as u8 | 1);
    }
    u.truncate(size);
    u[0] |= ((check >> 4) ^ (check & 0x0F) ^ 0x0F) << 4;
    u
}

/// A stream as an encoder writes one: a major sync every 128 units, units of all sizes, and an
/// input timing that varies.
struct Stream {
    kind: Kind,
    dice: Dice,
    /// The next unit's place in the stream, and its sound's time.
    nth: usize,
    output: u16,
    pts_ns: i64,
}

#[derive(Clone)]
struct Made {
    pts: i64,
    data: Vec<u8>,
}

impl Stream {
    fn new(kind: Kind, output: u16, pts_ns: i64) -> Stream {
        Stream { kind, dice: Dice(u64::from(output)), nth: 0, output, pts_ns }
    }

    fn base(&self) -> i64 {
        if self.kind.rate < 8 { 48_000 } else { 44_100 }
    }

    fn unit(&mut self) -> Made {
        let samples = 40u16 << (self.kind.rate & 7);
        let major = self.nth.is_multiple_of(128);
        // A major sync is big and sent early; what follows it catches up.
        let wait = samples / 40 * if major { 60 } else { 41 + self.dice.below(6) as u16 };
        let size = if major { 1100 } else { 200 + 2 * self.dice.below(500) as usize };
        let input = self.output.wrapping_sub(wait);
        let data = unit(self.kind, size, input, major.then_some(self.output), &mut self.dice);
        // Timestamps in whole milliseconds, as Matroska has them.
        let made = Made { pts: (self.pts_ns / MS) * 10_000, data };
        self.nth += 1;
        self.output = self.output.wrapping_add(samples);
        self.pts_ns += 40 * 1_000_000_000 / self.base();
        made
    }

    fn units(&mut self, count: usize) -> Vec<Made> {
        (0..count).map(|_| self.unit()).collect()
    }
}

// ---- what comes out, taken apart

struct Out {
    pts_ns: i64,
    first: bool,
    data: Vec<u8>,
}

fn pack(packer: &mut Packer, units: &[Made]) -> Vec<Out> {
    let mut bursts = Vec::new();
    for u in units {
        packer.push(u.pts, &u.data, |b| {
            assert_eq!(b.data.len(), BURST);
            bursts.push(Out { pts_ns: b.pts_ns, first: b.first, data: b.data.to_vec() });
        });
    }
    bursts
}

fn pack_all(units: &[Made]) -> (Vec<Out>, Packer) {
    let mut packer = Packer::new();
    let mut bursts = pack(&mut packer, units);
    packer.finish(|b| bursts.push(Out { pts_ns: b.pts_ns, first: b.first, data: b.data.to_vec() }));
    (bursts, packer)
}

/// The units in bursts, each with its place from the first burst's start, once the codes are
/// checked and taken out.
fn unpack(bursts: &[Out]) -> Vec<(usize, Vec<u8>)> {
    let mut bytes = Vec::new();
    for (n, b) in bursts.iter().enumerate() {
        let codes = (&b.data[..DATA_AT], &b.data[MIDDLE_AT..RESUME_AT], &b.data[END_AT..]);
        assert_eq!(
            codes,
            (&bursts[0].data[..DATA_AT], &bursts[0].data[MIDDLE_AT..RESUME_AT], &bursts[0].data[END_AT..])
        );
        bytes.extend((DATA_AT..MIDDLE_AT).chain(RESUME_AT..END_AT).map(|at| (n * BURST + at, b.data[at])));
    }
    let mut units = Vec::new();
    let mut at = 0;
    while at + 2 <= bytes.len() {
        let size = (usize::from(bytes[at].1 & 0x0F) << 8 | usize::from(bytes[at + 1].1)) * 2;
        if size == 0 {
            at += 2;
            continue;
        }
        let end = bytes.len().min(at + size);
        units.push((bytes[at].0, bytes[at..end].iter().map(|b| b.1).collect()));
        at = end;
    }
    units
}

fn data(units: &[Made]) -> Vec<Vec<u8>> {
    units.iter().map(|u| u.data.clone()).collect()
}

fn unpacked(bursts: &[Out]) -> Vec<Vec<u8>> {
    unpack(bursts).into_iter().map(|u| u.1).collect()
}

/// FNV-1a, to pin many bytes with a few.
fn hash(bursts: &[Out]) -> u64 {
    let bytes = bursts.iter().flat_map(|b| &b.data);
    bytes.fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01B3))
}

// ---- an unbroken stream

#[test]
fn a_burst_has_its_header_and_codes_and_each_unit_where_it_is_due() {
    let units = Stream::new(ATMOS, 1000, 0).units(300);
    let (bursts, _) = pack_all(&units);
    let first = &bursts[0].data;
    assert_eq!(first[..10], [0xF8, 0x72, 0x4E, 0x1F, 0x00, 0x16, 0xEF, 0xF0, 0x07, 0x9E]);
    assert_eq!(first[MIDDLE_AT..MIDDLE_AT + 4], [0xC3, 0xC1, 0x42, 0x49]);
    assert_eq!(first[END_AT..END_AT + 4], [0xC3, 0xC2, 0xC0, 0xC4]);
    assert_eq!(first[END_AT + 14..], [0x97, 0x11, 0, 0, 0, 0, 0, 0, 0, 0]);
    let placed = unpack(&bursts);
    assert_eq!(unpacked(&bursts), data(&units));
    // 64 bytes to a sample at 48 kHz, from the end of the burst's header.
    let input = |u: &[u8]| u16::from_be_bytes([u[2], u[3]]);
    let start = input(&units[0].data);
    assert_eq!(placed[0].0, 28);
    for (at, u) in &placed[1..] {
        let due = 8 + 64 * usize::from(input(u).wrapping_sub(start));
        let codes = [MIDDLE_AT..RESUME_AT, 0..DATA_AT, END_AT..BURST];
        assert!(*at == due || codes.iter().any(|c| c.contains(&(due % BURST))), "{at} for {due}");
    }
}

#[test]
fn bursts_are_the_bytes_ffmpeg_writes() {
    for (rate, expected) in PINNED {
        let mut packer = Packer::new();
        let bursts = pack(&mut packer, &pinned(rate));
        assert_eq!((bursts.len(), hash(&bursts)), expected, "rate {rate}");
    }
}

/// What `ffmpeg -f truehd -i {rate}.thd -c copy -f spdif -spdif_flags be {rate}.spdif` makes of
/// the units of [`pinned`], by their rate's code: its bursts and their hash.
const PINNED: [(u8, (usize, u64)); 3] =
    [(0, (41, 0xE0FF_0B82_C046_3271)), (1, (41, 0xD52E_3880_6D6E_FDCA)), (10, (41, 0xE6D0_16C9_6E98_6754))];

fn pinned(rate: u8) -> Vec<Made> {
    Stream::new(Kind { rate, ..ATMOS }, 65_000, 0).units(1000)
}

#[test]
#[ignore = "writes the pinned units in the folder PLEY_TRUEHD, for FFmpeg and tests/clips.rs"]
fn write_pinned() {
    let folder = std::path::PathBuf::from(std::env::var_os("PLEY_TRUEHD").expect("PLEY_TRUEHD names a folder"));
    for (rate, _) in PINNED {
        std::fs::write(folder.join(format!("{rate}.thd")), data(&pinned(rate)).concat()).expect("written");
    }
}

#[test]
fn bursts_follow_each_other_in_time() {
    let (bursts, _) = pack_all(&Stream::new(ATMOS, 7, 5_000 * MS).units(24 * 50));
    for (n, b) in bursts.iter().enumerate() {
        assert_eq!((b.pts_ns, b.first), (5_000 * MS + 20 * MS * n as i64, n == 0));
    }
    let mut packer = Packer::new();
    let mut times = Vec::new();
    for u in Stream::new(Kind { rate: 8, ..ATMOS }, 7, 0).units(24 * 441) {
        packer.push(u.pts, &u.data, |b| times.push((b.pts_ns, b.duration_ns)));
    }
    // 960 samples at 44.1 kHz; no error adds up.
    assert_eq!(times[..3], [(0, 21_768_707), (21_768_707, 21_768_707), (43_537_414, 21_768_707)]);
    assert_eq!(times[294].0, 6_400 * MS);
}

#[test]
fn samples_of_many_units_give_what_single_ones_do() {
    let units = Stream::new(ATMOS, 40_000, 0).units(500);
    let together: Vec<Made> = units
        .chunks(12)
        .map(|c| Made { pts: c[0].pts, data: c.iter().flat_map(|u| u.data.clone()).collect() })
        .collect();
    let (one, many) = (pack_all(&units).0, pack_all(&together).0);
    assert_eq!(hash(&one), hash(&many));
    assert_eq!(one.last().map(|b| b.pts_ns), many.last().map(|b| b.pts_ns));
}

#[test]
fn a_track_says_what_it_is() {
    let read = |kind| Format::read(&unit(kind, 400, 0, Some(60), &mut Dice(1)));
    let atmos = read(ATMOS).expect("a major sync");
    assert_eq!(atmos, Format { sample_rate: 48_000, channels: 8, atmos: true });
    assert_eq!((atmos.name(), atmos.link_rate()), ("TrueHD Atmos", 192_000));
    let plain = read(Kind { rate: 9, substreams: 3, atmos: false }).expect("a major sync");
    assert_eq!(plain, Format { sample_rate: 88_200, channels: 8, atmos: false });
    assert_eq!((plain.name(), plain.link_rate()), ("TrueHD", 176_400));
    assert_eq!(Format::read(&unit(ATMOS, 400, 0, None, &mut Dice(1))), None);
    assert_eq!(read(Kind { rate: 5, ..ATMOS }), None);
}

// ---- starts, seeks and ends

#[test]
fn a_run_starts_at_a_major_sync() {
    let mut stream = Stream::new(ATMOS, 1000, 0);
    let units = stream.units(300);
    // From the middle, the units before the major sync at 128 are left out.
    let (bursts, packer) = pack_all(&units[50..]);
    assert_eq!(unpacked(&bursts), data(&units[128..]));
    assert_eq!(bursts[0].pts_ns, units[128].pts * 100);
    assert_eq!((packer.counts().dropped, packer.counts().joins), (78, 0));
}

#[test]
fn a_seek_leaves_nothing_of_the_place_before() {
    let mut stream = Stream::new(ATMOS, 1000, 0);
    let units = stream.units(600);
    let mut packer = Packer::new();
    pack(&mut packer, &units[..200]);
    packer.reset();
    let after = pack(&mut packer, &units[256..]);
    let mut fresh = Packer::new();
    assert_eq!(hash(&after), hash(&pack(&mut fresh, &units[256..])));
    assert!(after[0].first && !after[1].first);
    assert_eq!(after[0].pts_ns, units[256].pts * 100);
}

#[test]
fn the_end_is_filled_with_silence() {
    let units = Stream::new(ATMOS, 1000, 0).units(30);
    let mut packer = Packer::new();
    assert_eq!(pack(&mut packer, &units).len(), 1);
    let mut last = Vec::new();
    packer.finish(|b| last.push(b.data.to_vec()));
    assert_eq!(last.len(), 1);
    packer.finish(|_| panic!("finished twice"));
    assert_eq!(unpacked(&pack_all(&units).0), data(&units));
}

#[test]
fn a_cut_films_first_timestamp_gives_way_to_the_next_ones() {
    // The first unit at 0, the others from 98 ms: a film cut between two keyframes.
    let mut units = Stream::new(ATMOS, 1000, 98 * MS).units(200);
    units[0].pts = 0;
    let (bursts, packer) = pack_all(&units);
    assert_eq!(unpacked(&bursts), data(&units));
    assert_eq!(packer.counts().joins, 0);
    for (n, b) in bursts.iter().enumerate() {
        assert!((b.pts_ns - 98 * MS - 20 * MS * n as i64).abs() <= MS, "{n}: {}", b.pts_ns);
    }
}

// ---- breaks

/// The gap in samples between the sound of two units, by their places and their waits, the counters
/// of each being its own stream's.
fn sound_gap(before: &(usize, Vec<u8>), wait_before: i64, after: &(usize, Vec<u8>), wait_after: i64) -> i64 {
    let due = |place: usize| (place as i64 - 8) / 64;
    due(after.0) + wait_after - due(before.0) - wait_before - 40
}

#[test]
fn a_seamless_branch_goes_on_without_a_gap() {
    // Counters that jump forward, back and across their wrap; cuts up to a unit short or long.
    for (n, output) in [0u16, 900, 30_000, 45_000, 65_500].into_iter().enumerate() {
        let mut one = Stream::new(ATMOS, 20_000, 0);
        let mut units = one.units(300);
        let mut two = Stream::new(ATMOS, output, one.pts_ns + (n as i64 - 2) * 400_000);
        units.extend(two.units(300));
        let (bursts, packer) = pack_all(&units);
        assert_eq!(unpacked(&bursts), data(&units), "nothing is left out");
        let placed = unpack(&bursts);
        // The last unit waited 41 to 46 samples for its sound, the major sync waits 60.
        let input = |u: &Made| u16::from_be_bytes([u.data[2], u.data[3]]);
        let wait = i64::from((20_000u16.wrapping_add(299 * 40)).wrapping_sub(input(&units[299])));
        assert_eq!(sound_gap(&placed[299], wait, &placed[300], 60), 0);
        assert_eq!(packer.counts().joins, 1);
        assert!(bursts.len() <= 600 / 24 + 1);
    }
}

#[test]
fn a_branch_due_before_the_last_unit_ends_waits_by_whole_units() {
    let mut one = Stream::new(ATMOS, 20_000, 0);
    let mut units = one.units(300);
    let mut two = Stream::new(ATMOS, 5_000, one.pts_ns);
    let mut after = two.units(300);
    // Its major sync waits 300 samples in the decoder, and the units after it as long at first.
    for (n, u) in after.iter_mut().enumerate().take(100) {
        let input = 5_000u16.wrapping_add(n as u16 * 40).wrapping_sub(300 - n as u16 * 2);
        u.data = unit(ATMOS, 1000, input, (n == 0).then_some(5_000), &mut Dice(n as u64));
    }
    units.extend(after);
    let (bursts, packer) = pack_all(&units);
    assert_eq!(unpacked(&bursts), data(&units));
    let placed = unpack(&bursts);
    let input = |u: &Made| u16::from_be_bytes([u.data[2], u.data[3]]);
    let wait = i64::from((20_000u16.wrapping_add(299 * 40)).wrapping_sub(input(&units[299])));
    let gap = sound_gap(&placed[299], wait, &placed[300], 300);
    assert!(gap > 0 && gap % 40 == 0 && gap <= 300, "{gap}");
    // From there on, each is on time.
    assert_eq!(placed[301].0 - placed[300].0, 42 * 64);
    assert_eq!(packer.counts().joins, 1);
}

#[test]
fn many_branches_stay_in_step_with_the_timestamps() {
    // Each branch 0.7 ms short, then each 0.7 ms long.
    for cut in [700_000i64, -700_000] {
        let (mut pts, mut units) = (0, Vec::new());
        for n in 0..90u16 {
            let mut stream = Stream::new(ATMOS, n.wrapping_mul(7919), pts);
            units.extend(stream.units(256));
            pts = stream.pts_ns + cut;
        }
        let (bursts, packer) = pack_all(&units);
        // Early sound is held back at once, late sound goes on until leaving some out is worth it.
        // The last burst is up to 20 ms longer than its sound; timestamps are rounded to 1 ms.
        let apart = pts - bursts.len() as i64 * 20 * MS;
        assert!((-60 * MS..4 * MS).contains(&apart), "{apart} ns apart");
        let written = packer.counts().written;
        assert_eq!(written + packer.counts().dropped, units.len() as u64);
        assert!(if cut > 0 { written == units.len() as u64 } else { packer.counts().dropped == 128 });
        // The bursts' times say where the sound really is.
        for b in &bursts {
            assert!(units.iter().any(|u| (u.pts * 100 - b.pts_ns).abs() <= 3 * MS));
        }
    }
}

#[test]
fn a_hole_in_a_stream_is_as_long_as_the_counters_say() {
    let units = Stream::new(ATMOS, 60_000, 0).units(900);
    // From one unit to a third of a second, starting anywhere.
    for (from, to) in [(200, 201), (200, 203), (130, 256), (100, 500)] {
        let kept = [&units[..from], &units[to..]].concat();
        let (bursts, packer) = pack_all(&kept);
        let whole = unpack(&pack_all(&units).0);
        let placed = unpack(&bursts);
        // All that is there from the next major sync on is where it was without the hole.
        let next = to.next_multiple_of(128);
        assert_eq!(placed[placed.len() - (900 - next)..], whole[next..], "{from} to {to}");
        assert_eq!(packer.counts().joins, 1);
        // One unit missing can't be told from the counters until the major sync.
        assert!(packer.counts().dropped as usize <= next - to);
        for (n, b) in bursts.iter().enumerate() {
            assert!((b.pts_ns - 20 * MS * n as i64).abs() <= MS);
        }
    }
}

#[test]
fn a_gap_between_streams_is_filled_by_whole_units() {
    let mut one = Stream::new(ATMOS, 20_000, 0);
    let mut units = one.units(300);
    let mut two = Stream::new(ATMOS, 5_000, one.pts_ns + 75 * MS);
    units.extend(two.units(300));
    let (bursts, _) = pack_all(&units);
    let placed = unpack(&bursts);
    let input = |u: &Made| u16::from_be_bytes([u.data[2], u.data[3]]);
    let wait = i64::from((20_000u16.wrapping_add(299 * 40)).wrapping_sub(input(&units[299])));
    let gap = sound_gap(&placed[299], wait, &placed[300], 60);
    assert_eq!(gap % 40, 0);
    assert!((gap - 75 * 48).abs() <= 48 + 20, "{gap}");
    for (n, b) in bursts.iter().enumerate() {
        assert_eq!(b.pts_ns, 20 * MS * n as i64);
    }
}

#[test]
fn an_overlap_leaves_out_what_was_already_heard() {
    let mut one = Stream::new(ATMOS, 20_000, 0);
    let mut units = one.units(300);
    let mut two = Stream::new(ATMOS, 5_000, one.pts_ns - 100 * MS);
    units.extend(two.units(512));
    let (bursts, packer) = pack_all(&units);
    let kept = [&units[..300], &units[300 + 128..]].concat();
    assert_eq!(unpacked(&bursts), data(&kept));
    assert_eq!((packer.counts().dropped, packer.counts().joins), (128, 1));
}

#[test]
fn timestamps_far_away_start_a_new_run() {
    for far in [20_000 * MS, -200 * MS, -20_000 * MS] {
        let mut one = Stream::new(ATMOS, 20_000, 30_000 * MS);
        let mut units = one.units(300);
        let start = one.pts_ns + far - if far == -200 * MS { 400 * MS } else { 0 };
        units.extend(Stream::new(ATMOS, 5_000, start).units(300));
        let (bursts, packer) = pack_all(&units);
        let runs: Vec<usize> = (0..bursts.len()).filter(|n| bursts[*n].first).collect();
        assert_eq!(runs, [0, 13]);
        assert_eq!(bursts[13].pts_ns, start / MS * MS);
        assert_eq!(unpacked(&bursts[..13]), data(&units[..300]));
        assert_eq!(unpacked(&bursts[13..]), data(&units[300..]));
        assert_eq!(packer.counts().dropped, 0);
    }
}

#[test]
fn a_change_of_rate_starts_a_new_run() {
    let mut one = Stream::new(ATMOS, 20_000, 0);
    let mut units = one.units(256);
    units.extend(Stream::new(Kind { rate: 8, ..ATMOS }, 5_000, one.pts_ns).units(256));
    let (bursts, packer) = pack_all(&units);
    assert_eq!(bursts.iter().filter(|b| b.first).count(), 2);
    assert_eq!(unpacked(&bursts), data(&units));
    assert_eq!(packer.format().map(|f| f.sample_rate), Some(44_100));
}

// ---- damage

#[test]
fn a_damaged_unit_is_left_out_with_those_that_need_it() {
    let units = Stream::new(ATMOS, 1000, 0).units(400);
    let cut = |u: &mut Made| u.data.truncate(100);
    let flipped = |u: &mut Made| u.data[2] ^= 0x10;
    let empty = |u: &mut Made| u.data.fill(0);
    for damage in [&cut as &dyn Fn(&mut Made), &flipped, &empty] {
        let mut hurt = units.clone();
        damage(&mut hurt[200]);
        let (bursts, packer) = pack_all(&hurt);
        assert_eq!(unpacked(&bursts), data(&[&units[..200], &units[256..]].concat()));
        assert_eq!((packer.counts().dropped, packer.counts().joins), (56, 1));
        assert_eq!(bursts.len(), pack_all(&units).0.len(), "as long as it was");
    }
}

#[test]
fn units_too_big_for_their_time_are_left_out() {
    let mut dice = Dice(3);
    let units: Vec<Made> = (0..2000u16)
        .map(|n| {
            let input = n.wrapping_mul(40);
            let data = unit(ATMOS, 8000, input, n.is_multiple_of(16).then(|| input.wrapping_add(50)), &mut dice);
            Made { pts: i64::from(n) * 8_333, data }
        })
        .collect();
    let (bursts, packer) = pack_all(&units);
    // 1.67 s of sound: what was written is no longer, but for what a break may be late by.
    assert!((80..=90).contains(&bursts.len()), "{}", bursts.len());
    assert!(packer.counts().dropped > 1000);
}

#[test]
fn nothing_makes_it_panic_or_go_on_without_end() {
    let mut dice = Dice(42);
    for round in 0..150u64 {
        let rate = [0, 1, 2, 8, 9, 10][round as usize % 6];
        let mut stream = Stream::new(Kind { rate, ..ATMOS }, dice.next() as u16, dice.next() as i64 >> dice.below(40));
        let mut units = stream.units(300);
        for _ in 0..dice.below(8) {
            let n = dice.below(300) as usize;
            let len = units[n].data.len() as u64;
            match dice.below(6) {
                0 => units[n].data.truncate(dice.below(len) as usize),
                1 => units[n].data[dice.below(len.min(48)) as usize] ^= 1 << dice.below(8),
                2 => units[n].pts = dice.next() as i64 >> dice.below(60),
                3 => units[n].data = (0..dice.below(5000)).map(|_| dice.next() as u8).collect(),
                4 => units.truncate(n + 1),
                _ => units[n..].iter_mut().for_each(|u| u.pts = u.pts.saturating_add(3_000_000)),
            }
            if units.len() < 300 {
                break;
            }
        }
        let (bursts, packer) = pack_all(&units);
        let most = 300 / 24 + 2 + 27 * (packer.counts().joins as usize + 1);
        assert!(bursts.len() <= most, "round {round}: {} bursts, {:?}", bursts.len(), packer.counts());
        for b in &bursts {
            assert_eq!(b.data[..DATA_AT], bursts[0].data[..DATA_AT]);
            assert_eq!(b.data[END_AT..], bursts[0].data[END_AT..]);
        }
    }
}
