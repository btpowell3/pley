//! The packer against FFmpeg's, on real films. `PLEY_TRUEHD` names a folder with, for each film,
//! its units, FFmpeg's bursts and, if they are there, its timestamps:
//!
//! ```text
//! ffmpeg -i film.mkv -map 0:a:0 -c copy -f truehd film.thd
//! ffmpeg -i film.mkv -map 0:a:0 -c copy -f spdif -spdif_flags be film.spdif
//! ffprobe -select_streams a:0 -show_entries packet=pts_time -of csv=p=0 film.mkv > film.times
//! ```
//!
//! Run with `--release -- --ignored --nocapture`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use pley_stream::{BURST, Format, Packer};

/// Counts what is allocated, to show that packing allocates nothing.
struct Counting;

static ALLOCATED: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call goes to the system's allocator as it came.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATED.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's promises are the system allocator's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn films() -> Vec<PathBuf> {
    let folder = std::env::var_os("PLEY_TRUEHD").expect("PLEY_TRUEHD names a folder");
    let files = std::fs::read_dir(folder).expect("a folder").flatten().map(|f| f.path());
    let mut films: Vec<_> = files.filter(|f| f.extension().is_some_and(|e| e == "thd")).collect();
    films.sort();
    assert!(!films.is_empty(), "no .thd files");
    films
}

/// The units of a film one by one, with their times in 100 ns.
fn units(film: &Path) -> (Vec<u8>, Vec<(i64, std::ops::Range<usize>)>) {
    let data = std::fs::read(film).expect("the film's units");
    let times = std::fs::read_to_string(film.with_extension("times")).unwrap_or_default();
    let mut times = times.lines().map(|t| t.trim_end_matches(',').parse::<f64>().expect("a time"));
    let rate = Format::read(&data).map_or(48_000, |f| i64::from(f.link_rate() / 4));
    let (mut units, mut at) = (Vec::new(), 0);
    while at + 4 <= data.len() {
        let size = (usize::from(data[at] & 0x0F) << 8 | usize::from(data[at + 1])) * 2;
        assert!(size > 0, "no unit at {at}");
        let pts = times.next().map_or(units.len() as i64 * 400_000_000 / rate, |t| (t * 1e7).round() as i64);
        units.push((pts, at..data.len().min(at + size)));
        at += size;
    }
    (data, units)
}

#[test]
#[ignore = "needs films"]
fn bursts_are_ffmpegs() {
    let mut different = 0;
    for film in films() {
        let (data, units) = units(&film);
        let theirs = std::fs::read(film.with_extension("spdif")).expect("FFmpeg's bursts");
        let (mut ours, mut wrong) = (0, None);
        let mut packer = Packer::new();
        let (mut last, mut steps, mut first) = (None, 0, 0);
        for (pts, unit) in &units {
            packer.push(*pts, &data[unit.clone()], |b| {
                if theirs.get(ours * BURST..(ours + 1) * BURST) != Some(b.data) {
                    wrong.get_or_insert(ours);
                }
                // To the nanosecond a burst's time is rounded to.
                if last.is_some_and(|l: i64| (l - b.pts_ns).abs() > 1) {
                    steps += 1;
                }
                last = Some(b.pts_ns + b.duration_ns);
                first += usize::from(b.first);
                ours += 1;
            });
        }
        let name = film.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        println!(
            "{name}: {ours} bursts, FFmpeg's {}, first different {wrong:?}; {} {:?}; {first} runs, \
             {steps} steps in time",
            theirs.len() / BURST,
            packer.format().map_or("?", |f| f.name()),
            packer.counts(),
        );
        different += usize::from(wrong.is_some() || ours * BURST != theirs.len());
    }
    assert_eq!(different, 0);
}

#[test]
#[ignore = "needs films"]
fn packing_is_fast_and_allocates_nothing() {
    for film in films() {
        let (data, units) = units(&film);
        let mut packer = Packer::new();
        let mut sum = 0u64;
        let before = ALLOCATED.load(Ordering::Relaxed);
        let start = Instant::now();
        let mut bursts = 0u64;
        for (pts, unit) in &units {
            packer.push(*pts, &data[unit.clone()], |b| {
                bursts += 1;
                sum += u64::from(b.data[BURST / 3]);
            });
        }
        let took = start.elapsed();
        let allocated = ALLOCATED.load(Ordering::Relaxed) - before;
        println!(
            "{sum:>8}: {bursts} bursts in {took:?}, {:?} each, {:.0} MB/s in, {:.0} MB/s out, {allocated} allocations",
            took / bursts.max(1) as u32,
            data.len() as f64 / 1e6 / took.as_secs_f64(),
            bursts as f64 * BURST as f64 / 1e6 / took.as_secs_f64(),
        );
        assert_eq!(allocated, 0);
    }
}

/// Stretches of films one after another, each from a major sync, as a disc's seamless branches
/// join theirs: every unit is there, and the sound stays with its timestamps.
#[test]
#[ignore = "needs films"]
fn branches_lose_nothing() {
    let films: Vec<_> = films().iter().map(|f| units(f)).collect();
    for (cut, name) in [(-7_000, "short"), (0, "exact"), (7_000, "long")] {
        let mut packer = Packer::new();
        let (mut given, mut bursts, mut pts, mut furthest) = (0, 0i64, 0i64, 0i64);
        for n in 0..200 {
            let (data, units) = &films[n % films.len()];
            let major = |u: &(i64, std::ops::Range<usize>)| Format::read(&data[u.1.clone()]);
            if units.first().and_then(major).is_none_or(|f| f.sample_rate != 48_000) {
                continue;
            }
            let from = (n * 997) % (units.len() / 2);
            let from = from + units[from..].iter().take_while(|u| major(u).is_none()).count();
            for (nth, (_, unit)) in units[from..].iter().take(500 + n * 7).enumerate() {
                given += 1;
                // To the millisecond, as Matroska has them.
                let stamp = (pts + nth as i64 * 25_000 / 3) / 10_000 * 10_000;
                packer.push(stamp, &data[unit.clone()], |b| {
                    furthest = furthest.max((b.pts_ns - bursts * b.duration_ns).abs());
                    bursts += 1;
                });
            }
            pts += (500 + n as i64 * 7) * 25_000 / 3 + cut;
        }
        let counts = packer.counts();
        println!("{name}: {counts:?} of {given}, {bursts} bursts, {:.1} ms apart at most", furthest as f64 / 1e6);
        assert!(counts.dropped == 0 || cut < 0);
        assert!(furthest < 65_000_000);
    }
}

/// A film's units hurt at random for `PLEY_FUZZ_SECONDS` (10): nothing panics, and no more comes
/// out than went in, with what a break may fill.
#[test]
#[ignore = "needs films"]
fn damage_never_panics() {
    let seconds = std::env::var("PLEY_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
    let end = Instant::now() + Duration::from_secs(seconds);
    let films: Vec<_> = films().iter().map(|f| units(f)).collect();
    let mut state = 1u64;
    let mut dice = move |most: u64| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % most.max(1)
    };
    let (mut rounds, mut bursts, mut joins, mut dropped) = (0u64, 0u64, 0u64, 0u64);
    while Instant::now() < end {
        let mut packer = Packer::new();
        let mut given = 0u64;
        for _ in 0..1 + dice(4) {
            // A stretch of a film, another's after it, as a branch joins them, or after a seek.
            let (data, units) = &films[dice(films.len() as u64) as usize];
            let from = dice(units.len() as u64) as usize;
            let count = 1 + dice(2000) as usize;
            let shift = match dice(4) {
                0 => dice(1 << 40) as i64 - (1 << 39),
                1 => dice(20_000_000) as i64 - 10_000_000,
                _ => 0,
            };
            let hurt = dice(200);
            for (pts, unit) in units.iter().skip(from).take(count) {
                let mut unit = data[unit.clone()].to_vec();
                let mut pts = pts + shift;
                if dice(200) < hurt.saturating_sub(190) {
                    let len = unit.len() as u64;
                    match dice(6) {
                        0 => unit.truncate(dice(len) as usize),
                        1 => unit[dice(len) as usize] ^= 1 << dice(8),
                        2 => unit[dice(len.min(60)) as usize] = dice(256) as u8,
                        3 => pts = (dice(1 << 31) << 33) as i64,
                        4 => unit.extend_from_within(..),
                        _ => continue,
                    }
                }
                given += u64::from(!unit.is_empty());
                packer.push(pts, &unit, |b| {
                    assert_eq!(b.data.len(), BURST);
                    bursts += 1;
                });
            }
            if dice(3) == 0 {
                packer.reset();
            }
        }
        packer.finish(|_| bursts += 1);
        let counts = packer.counts();
        assert!(counts.written + counts.dropped >= given);
        joins += counts.joins;
        dropped += counts.dropped;
        rounds += 1;
    }
    println!("{rounds} rounds, {bursts} bursts, {joins} joins, {dropped} units dropped");
}
