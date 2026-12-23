//! A recording's timestamps, made to run on from its start to its end.
//!
//! A broadcast's clock jumps or starts over when its provider's encoder
//! does, when the channel moves to another source and when Pley connects
//! again, and it starts anywhere. Watched live, that passes. In a file, a
//! player goes by the timestamps to seek and to say how long it is: what
//! was recorded after a jump is out of its reach, or plays in place of
//! something else. So a recording is written with the jumps taken out, from
//! near zero: every timestamp of its MPEG-TS (PCR, PTS and DTS) is moved by
//! the same amount until the next jump, and nothing else is changed.
//!
//! The picture's timestamps lead (the sound's, on a channel without one):
//! where they jump, the amount changes. What comes between, of another
//! stream or on the program clock, goes by the amount that puts it nearest
//! to what was written of it, before or after the jump.
//!
//! The file ends with the program clock. A player that reads how long an
//! MPEG-TS file is from its first and last (Android's) looks for it near the
//! end only, where a recording cut in the middle of a large picture has
//! none: it could then be neither seeked nor resumed.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use pley_transcoder_api::ts::{PACKET, SYNC, payload, sync};

/// Timestamps count 90,000 a second, in 33 bits.
const SECOND: i64 = 90_000;
const BITS: i64 = 1 << 33;
/// Where a recording's timestamps start: the sound may come a little before
/// the picture, and never at less than zero.
const START: i64 = 2 * SECOND;
/// Farther from the last than this is a jump. Not less: a picture may
/// change every few seconds only.
const FAR: i64 = 10 * SECOND;
/// Farther back than this is one too. Less is a stream whose pictures come
/// in their order of showing.
const BACK: i64 = SECOND;
/// From the last timestamp to the next one, over a jump, until the stream
/// said its own.
const STEP: i64 = SECOND / 25;
/// The most kept back until the timestamps that lead come.
const HELD: usize = 1 << 20;
/// Pictures on another PID, with none on the one that leads, before it
/// leads instead.
const LEADS: usize = 3;
/// What is read of a file's end for the timestamp it stops at.
const TAIL: u64 = 4 << 20;

pub(super) struct Timeline {
    /// What came and isn't written yet: the start of a packet, or packets
    /// that wait for the timestamps that lead.
    rest: Vec<u8>,
    /// What is added to the timestamps now; `None` until the first.
    offset: Option<i64>,
    /// What was before the last jump, and where that was: what comes late
    /// is still moved by it.
    before: Option<(i64, i64)>,
    leader: Option<Leader>,
    /// Where the file is: the last timestamp that leads.
    at: i64,
    /// Where each PID is.
    pids: HashMap<u16, i64>,
    clock: Option<Clock>,
}

/// The program clock, as last written.
struct Clock {
    pid: u16,
    at: i64,
    /// The count its PID's packets are at, which one without a payload
    /// repeats.
    count: u8,
}

struct Leader {
    pid: u16,
    video: bool,
    /// Its last timestamp, as it came.
    last: Option<i64>,
    step: i64,
}

/// A packet's timestamps: where they are in it.
#[derive(Default)]
struct Times {
    pid: u16,
    video: bool,
    /// The program clock's.
    pcr: Option<i64>,
    /// When what starts in it shows, and is decoded (when that's another
    /// moment): each its place and value.
    pts: Option<(usize, i64)>,
    dts: Option<(usize, i64)>,
}

impl Times {
    /// What it goes by: timestamps come in the order of decoding.
    fn stream(&self) -> Option<i64> {
        self.dts.or(self.pts).map(|(_, t)| t)
    }

    /// `None` for a packet without any.
    fn of(packet: &[u8]) -> Option<Self> {
        // Scrambled: nothing in it can be read.
        if packet[3] & 0xc0 != 0 {
            return None;
        }
        let mut times = Self { pid: pid(packet), ..Self::default() };
        if packet[3] & 0x20 != 0 && packet[4] >= 7 && packet[5] & 0x10 != 0 {
            let p = &packet[6..11];
            times.pcr = Some(
                i64::from(p[0]) << 25
                    | i64::from(p[1]) << 17
                    | i64::from(p[2]) << 9
                    | i64::from(p[3]) << 1
                    | i64::from(p[4] >> 7),
            );
        }
        if packet[1] & 0x40 != 0
            && let Some(pes) = payload(packet)
            && pes.len() >= 14
            && pes[..3] == [0, 0, 1]
            // Pictures, sound, and the private streams some sound comes as.
            && matches!(pes[3], 0xbd | 0xc0..=0xef | 0xfd)
            && pes[6] & 0xc0 == 0x80
        {
            let start = PACKET - pes.len();
            times.video = (0xe0..=0xef).contains(&pes[3]);
            times.pts = (pes[7] & 0x80 != 0).then(|| (start + 9, read(&pes[9..14])));
            times.dts = (pes[7] & 0xc0 == 0xc0 && pes.len() >= 19).then(|| (start + 14, read(&pes[14..19])));
        }
        (times.pcr.is_some() || times.pts.is_some()).then_some(times)
    }
}

fn pid(packet: &[u8]) -> u16 {
    u16::from(packet[1] & 0x1f) << 8 | u16::from(packet[2])
}

/// The timestamp in the five bytes of a PES header.
fn read(b: &[u8]) -> i64 {
    i64::from(b[0] >> 1 & 7) << 30
        | i64::from(b[1]) << 22
        | i64::from(b[2] >> 1) << 15
        | i64::from(b[3]) << 7
        | i64::from(b[4] >> 1)
}

fn write(b: &mut [u8], t: i64) {
    b[0] = b[0] & 0xf1 | (t >> 29) as u8 & 0x0e;
    b[1] = (t >> 22) as u8;
    b[2] = b[2] & 1 | (t >> 14) as u8 & 0xfe;
    b[3] = (t >> 7) as u8;
    b[4] = b[4] & 1 | (t << 1) as u8 & 0xfe;
}

fn write_pcr(b: &mut [u8], t: i64) {
    b[0] = (t >> 25) as u8;
    b[1] = (t >> 17) as u8;
    b[2] = (t >> 9) as u8;
    b[3] = (t >> 1) as u8;
    b[4] = b[4] & 0x7f | (t as u8 & 1) << 7;
}

/// `t`, of 33 bits, as the moment nearest to `near`.
fn nearest(t: i64, near: i64) -> i64 {
    near + (t - near + BITS / 2).rem_euclid(BITS) - BITS / 2
}

/// Where the next whole packet of `data` starts, from `from` on.
fn next_packet(data: &[u8], mut from: usize) -> Option<usize> {
    while from + PACKET <= data.len() {
        if data[from] == SYNC && data.get(from + PACKET).is_none_or(|&b| b == SYNC) {
            return Some(from);
        }
        // Lost (a packet cut short where two streams meet): from the next.
        from += 1 + sync(&data[from + 1..])?;
    }
    None
}

/// The packets of `data`: where each starts.
fn packets(data: &[u8]) -> impl Iterator<Item = usize> + '_ {
    std::iter::successors(next_packet(data, 0), |at| next_packet(data, at + PACKET))
}

impl Clock {
    /// A packet with nothing but the clock.
    fn packet(&self) -> [u8; PACKET] {
        let mut packet = [0xff; PACKET];
        let head = [SYNC, (self.pid >> 8) as u8, self.pid as u8, 0x20 | self.count, (PACKET - 5) as u8, 0x10];
        packet[..head.len()].copy_from_slice(&head);
        packet[6..12].copy_from_slice(&[0, 0, 0, 0, 0x7e, 0]);
        write_pcr(&mut packet[6..11], self.at);
        packet
    }
}

impl Timeline {
    /// For a file that is empty, or stops at timestamp `last`.
    pub fn new(last: Option<i64>) -> Self {
        Self {
            rest: Vec::new(),
            offset: None,
            before: None,
            leader: None,
            at: last.map_or(START, |last| last + STEP),
            pids: HashMap::new(),
            clock: None,
        }
    }

    /// What is to be written now that `chunk` came.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<u8> {
        self.rest.extend_from_slice(chunk);
        self.run(false)
    }

    /// What was kept back, once no more comes, and the program clock.
    pub fn finish(&mut self) -> Vec<u8> {
        let mut data = self.run(true);
        let Some(clock) = &self.clock else {
            data.append(&mut self.rest);
            return data;
        };
        // The start of a packet is of no use, and would hide the last one.
        if self.rest.len() >= PACKET {
            data.append(&mut self.rest);
        }
        data.extend(clock.packet());
        data
    }

    fn run(&mut self, last: bool) -> Vec<u8> {
        let mut data = std::mem::take(&mut self.rest);
        let mut done = 0;
        let mut from = 0;
        while let Some(at) = next_packet(&data, from) {
            from = at + PACKET;
            if let Some(times) = Times::of(&data[at..from]) {
                let must = last || data.len() - at > HELD;
                let Some(offset) = self.offset_of(&times, &data[from..], must) else {
                    done = at;
                    self.rest = data.split_off(done);
                    return data;
                };
                self.shift(&mut data[at..at + PACKET], &times, offset);
            }
            if let Some(clock) = &mut self.clock
                && clock.pid == pid(&data[at..from])
            {
                clock.count = data[at + 3] & 0x0f;
            }
            done = from;
        }
        // No packet begins in more than one's length: it isn't MPEG-TS, or
        // not here.
        if data.len() - done > 2 * PACKET {
            done = data.len() - PACKET;
        }
        self.rest = data.split_off(done);
        data
    }

    /// Moves the timestamps of `packet`.
    fn shift(&mut self, packet: &mut [u8], times: &Times, offset: i64) {
        let near = self.at;
        let moved = |t: i64| nearest(t + offset, near).max(0) % BITS;
        if let Some(t) = times.pcr {
            write_pcr(&mut packet[6..11], moved(t));
            self.clock = Some(Clock { pid: times.pid, at: moved(t), count: 0 });
        }
        for (at, t) in times.pts.into_iter().chain(times.dts) {
            write(&mut packet[at..at + 5], moved(t));
        }
        if let Some(t) = times.stream() {
            self.pids.insert(times.pid, moved(t));
        }
    }

    /// What is added to the timestamps of a packet, `after` being what came
    /// after it: `None` when that says too little yet, unless it `must` be
    /// known now.
    fn offset_of(&mut self, times: &Times, after: &[u8], must: bool) -> Option<i64> {
        if self.offset.is_none() || self.leader.is_none() {
            return self.first(times, after, must);
        }
        let leads = self.leader.as_ref().is_some_and(|l| l.pid == times.pid);
        if let Some(t) = times.stream().filter(|_| leads) {
            return Some(self.lead(t));
        }
        // A picture leads from its first on.
        if times.video && self.leader.as_ref().is_some_and(|l| !l.video) {
            self.follow(times.pid, true);
            return times.stream().map(|t| self.lead(t));
        }
        let t = times.stream().or(times.pcr)?;
        let near = self.pids.get(&times.pid).copied().filter(|p| (p - self.at).abs() <= FAR).unwrap_or(self.at);
        if let Some(offset) = self.known(t, near) {
            return Some(offset);
        }
        // Of neither side of the last jump: one comes, which the next
        // timestamp that leads says, or this one is astray.
        match self.next_lead(after) {
            Some((pid, video, next)) => {
                if self.leader.as_ref().is_some_and(|l| l.pid != pid) {
                    self.follow(pid, video);
                    if pid == times.pid {
                        return times.stream().map(|t| self.lead(t));
                    }
                }
                let coming = self.after(next);
                let fits = |offset: i64| (nearest(t + offset, self.at) - self.at).abs() <= FAR;
                Some(if fits(coming) { coming } else { self.offset? })
            }
            None if must => self.offset,
            None => None,
        }
    }

    /// The amount at the start, from the first picture; from the first
    /// sound when none comes.
    fn first(&mut self, times: &Times, after: &[u8], must: bool) -> Option<i64> {
        let own = times.stream().map(|t| (times.pid, times.video, t));
        let picture = own.filter(|o| o.1).or_else(|| streams(after).find(|s| s.1));
        let first = match picture {
            Some(first) => Some(first),
            None if must => own.or_else(|| streams(after).next()),
            None => return None,
        };
        // Nothing says when it is: as it came.
        let Some((pid, video, t)) = first else { return Some(self.offset.unwrap_or(0)) };
        self.leader = Some(Leader { pid, video, last: None, step: STEP });
        self.offset = Some(self.at - t);
        if times.pid == pid && times.stream().is_some() { Some(self.lead(t)) } else { self.offset }
    }

    /// PID `pid` leads from now on.
    fn follow(&mut self, pid: u16, video: bool) {
        self.at = self.pids.get(&pid).copied().filter(|p| *p > self.at).unwrap_or(self.at);
        self.leader = Some(Leader { pid, video, last: None, step: STEP });
    }

    /// The amount for timestamp `t` of the stream that leads, which the
    /// file is at from now on.
    fn lead(&mut self, t: i64) -> i64 {
        let offset = self.after(t);
        if let Some(now) = self.offset.filter(|now| *now != offset) {
            tracing::debug!("a recording's timestamps jump by {} s", (now - offset) / SECOND);
            self.before = Some((now, self.at));
        }
        self.offset = Some(offset);
        let at = nearest(t + offset, self.at);
        if let Some(leader) = &mut self.leader {
            if leader.last.is_some() && (1..=SECOND).contains(&(at - self.at)) {
                leader.step = at - self.at;
            }
            leader.last = Some(t);
        }
        self.at = at.max(0);
        offset
    }

    /// The amount for timestamp `t`, the next of the stream that leads: the
    /// one now, unless it jumps.
    fn after(&self, t: i64) -> i64 {
        let now = self.offset.unwrap_or(0);
        let Some(leader) = &self.leader else { return now };
        let moved = |offset: i64| nearest(t + offset, self.at) - self.at;
        if (-BACK..=FAR).contains(&moved(now)) {
            return now;
        }
        // Back to where it was: a timestamp was astray.
        if let Some((before, _)) = self.before
            && (-BACK..=BACK).contains(&moved(before))
        {
            return before;
        }
        self.at + if leader.last.is_some() { leader.step } else { STEP } - t
    }

    /// The amount, now or before the last jump, that puts `t` nearest to
    /// `near`, when that isn't far.
    fn known(&self, t: i64, near: i64) -> Option<i64> {
        let before = self.before.filter(|(_, at)| self.at - at <= FAR).map(|(offset, _)| offset);
        let far = |offset: &i64| (nearest(t + offset, near) - near).abs();
        self.offset.into_iter().chain(before).min_by_key(far).filter(|offset| far(offset) <= FAR)
    }

    /// The next timestamp that leads in `data`, with its PID: another's when
    /// the one that led has none among several of it.
    fn next_lead(&self, data: &[u8]) -> Option<(u16, bool, i64)> {
        let leader = self.leader.as_ref()?;
        let mut others: HashMap<u16, (usize, i64)> = HashMap::new();
        for (pid, video, t) in streams(data) {
            if pid == leader.pid {
                return Some((pid, video, t));
            }
            if video == leader.video {
                let other = others.entry(pid).or_insert((0, t));
                other.0 += 1;
                if other.0 >= LEADS {
                    return Some((pid, video, other.1));
                }
            }
        }
        None
    }
}

/// The timestamps of the streams in `data`: PID, whether it's a picture,
/// and the timestamp.
fn streams(data: &[u8]) -> impl Iterator<Item = (u16, bool, i64)> + '_ {
    packets(data).filter_map(|at| {
        let times = Times::of(&data[at..at + PACKET])?;
        Some((times.pid, times.video, times.stream()?))
    })
}

/// The end of the file at `path`, and where in it that starts.
fn tail(path: &Path) -> std::io::Result<(u64, Vec<u8>)> {
    let mut file = std::fs::File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(start))?;
    let mut data = Vec::new();
    file.take(TAIL).read_to_end(&mut data)?;
    Ok((start, data))
}

/// The timestamp the recording at `path` stops at, for more to be added to
/// it (`None` when it has none), and where: at the end of its last whole
/// packet, one cut short after it (the power went) being of no use.
pub(super) fn last_of(path: &Path) -> std::io::Result<(Option<i64>, u64)> {
    let (start, data) = tail(path)?;
    let end = packets(&data).last().map_or(0, |at| at + PACKET);
    let end = if data.len() - end < PACKET { end } else { data.len() };
    Ok((streams(&data).map(|(_, _, t)| t).max(), start + end as u64))
}

/// What the recording at `path` lacks to end with the program clock, as one
/// does whose writer never finished it (the server was killed): where its
/// last whole packet ends, and what goes there. `None` when it ends so, or
/// has no clock.
pub(super) fn end_of(path: &Path) -> std::io::Result<Option<(u64, [u8; PACKET])>> {
    let (start, data) = tail(path)?;
    let mut clock: Option<Clock> = None;
    let (mut end, mut finished) = (0, false);
    for at in packets(&data) {
        end = at + PACKET;
        let packet = &data[at..end];
        let count = packet[3] & 0x0f;
        let pcr = Times::of(packet).and_then(|times| times.pcr);
        match (&mut clock, pcr) {
            (_, Some(at)) => clock = Some(Clock { pid: pid(packet), at, count }),
            (Some(clock), None) if clock.pid == pid(packet) => clock.count = count,
            _ => {}
        }
        finished = pcr.is_some() && packet[3] & 0x30 == 0x20;
    }
    if finished && end == data.len() {
        return Ok(None);
    }
    Ok(clock.map(|clock| (start + end as u64, clock.packet())))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIDEO: u16 = 0x100;
    const SOUND: u16 = 0x101;

    fn packet(pid: u16, pcr: Option<i64>, pes: Option<(u8, i64, Option<i64>)>) -> Vec<u8> {
        let mut p = vec![SYNC, (pid >> 8) as u8, pid as u8, 0x10];
        if let Some(t) = pcr {
            p[3] |= 0x20;
            p.extend([7, 0x10, 0, 0, 0, 0, 0x7e, 0]);
            write_pcr(&mut p[6..11], t % BITS);
        }
        if let Some((id, pts, dts)) = pes {
            p[1] |= 0x40;
            p.extend([0, 0, 1, id, 0, 0, 0x80, if dts.is_some() { 0xc0 } else { 0x80 }, 10]);
            for (mark, t) in [(0x21, Some(pts)), (0x11, dts)] {
                let mut b = [mark, 0, 1, 0, 1];
                if let Some(t) = t {
                    write(&mut b, t % BITS);
                }
                p.extend(b);
            }
        }
        p.resize(PACKET, 0xff);
        p
    }

    /// `seconds` of a channel at 25 pictures a second, whose clock is at `clock`.
    fn stream(clock: i64, seconds: f64) -> Vec<u8> {
        let mut out = Vec::new();
        for i in 0..(seconds * 25.0) as i64 {
            let t = clock + i * STEP;
            // The program clock runs a second behind the pictures; the sound half a second.
            out.extend(packet(VIDEO, Some(t), Some((0xe0, t + SECOND + 2 * STEP, Some(t + SECOND)))));
            out.extend(packet(VIDEO, None, None));
            out.extend(packet(SOUND, None, Some((0xc0, t + SECOND / 2, None))));
        }
        out
    }

    fn times(data: &[u8], pid: u16) -> Vec<i64> {
        streams(data).filter(|s| s.0 == pid).map(|s| s.2).collect()
    }

    fn clocks(data: &[u8]) -> Vec<i64> {
        packets(data).filter_map(|at| Times::of(&data[at..at + PACKET])?.pcr).collect()
    }

    /// What is written of `parts`, coming `size` bytes at a time.
    fn written(last: Option<i64>, parts: &[Vec<u8>], size: usize) -> Vec<u8> {
        let mut timeline = Timeline::new(last);
        let mut out = Vec::new();
        for part in parts {
            for chunk in part.chunks(size) {
                out.extend(timeline.push(chunk));
            }
        }
        out.extend(timeline.finish());
        // It ends with the clock, where there is one, and is otherwise as long as what came.
        if !clocks(&out).is_empty() {
            let end = out.split_off(out.len() - PACKET);
            assert_eq!((end[3] & 0x30, clocks(&end)), (0x20, vec![*clocks(&out).last().unwrap()]));
        }
        assert_eq!(out.len(), parts.iter().map(Vec::len).sum::<usize>(), "every byte is written");
        out
    }

    /// Every timestamp a picture's length after the one before it, the first at `from`.
    fn runs_on(data: &[u8], from: i64) {
        let pictures = times(data, VIDEO);
        assert_eq!(pictures[0], from);
        assert!(pictures.windows(2).all(|w| w[1] - w[0] == STEP), "{pictures:?}");
        // The rest keep their distance to them.
        let sound = times(data, SOUND);
        assert_eq!(sound.len(), pictures.len());
        assert!(sound.iter().zip(&pictures).all(|(s, p)| p - s == SECOND / 2), "{sound:?}");
        assert!(clocks(data).iter().zip(&pictures).all(|(c, p)| p - c == SECOND), "{:?}", clocks(data));
    }

    #[test]
    fn a_recording_starts_near_zero_and_nothing_else_of_it_changes() {
        let clock = 5000 * SECOND + 17;
        let came = stream(clock, 4.0);
        for size in [100, 188, 1316, 70_000] {
            let out = written(None, std::slice::from_ref(&came), size);
            runs_on(&out, START);
            // The picture shows as long after it is decoded as it did.
            let first = Times::of(&out[..PACKET]).unwrap();
            assert_eq!(first.pts.unwrap().1 - first.dts.unwrap().1, 2 * STEP);
            // Moved back, it is as it came.
            let mut back = Timeline::new(None);
            back.at = clock + SECOND;
            let mut again = back.push(&out);
            again.extend(back.finish());
            assert!(again[..came.len()] == came);
        }
    }

    #[test]
    fn a_clock_that_starts_over_or_jumps_ahead_runs_on() {
        for (first, second) in [(8000, 10), (10, 8000), (100, 95), (100, 200)] {
            let parts = [stream(first * SECOND, 3.0), stream(second * SECOND, 3.0), stream(3000 * SECOND, 2.0)];
            for size in [188 * 7, 5000, 1 << 20] {
                let out = written(None, &parts, size);
                runs_on(&out, START);
                assert_eq!(times(&out, VIDEO).len(), 200);
            }
        }
    }

    #[test]
    fn a_clock_past_its_33_bits_isnt_a_jump() {
        let out = written(None, &[stream(BITS - 2 * SECOND, 5.0)], 1316);
        runs_on(&out, START);
    }

    #[test]
    fn a_recording_cut_in_a_large_picture_ends_with_its_clock() {
        // A picture of 1,000 packets, cut in its last one.
        let mut came = stream(700 * SECOND, 2.0);
        for i in 0..1000u16 {
            let mut p = packet(VIDEO, None, None);
            p[3] |= (i % 16) as u8;
            came.extend(p);
        }
        let mut timeline = Timeline::new(None);
        let mut out = timeline.push(&came[..came.len() - 100]);
        out.extend(timeline.finish());
        assert_eq!(out.len(), came.len(), "the packet cut short gives way to it");
        let end = &out[out.len() - PACKET..];
        // On the clock's own PID, at its last value, its count as the packet before it.
        assert_eq!((pid(end), end[3]), (VIDEO, 0x26));
        assert_eq!(clocks(end), [START - SECOND + 49 * STEP]);
        assert_eq!(times(end, VIDEO), Vec::<i64>::new());
    }

    #[test]
    fn a_file_its_writer_never_finished_gets_its_clock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1.ts");
        let end = |data: &[u8]| {
            std::fs::write(&path, data).unwrap();
            end_of(&path).unwrap()
        };
        let mut came = stream(700 * SECOND, 2.0);
        let mut whole = Timeline::new(None);
        let mut out = whole.push(&came);
        out.extend(whole.finish());
        assert_eq!(end(&out), None, "finished: nothing is missing");
        // Killed as it wrote a picture's packet.
        came.extend(packet(VIDEO, None, None));
        let mut killed = Timeline::new(None).push(&came);
        let cut = killed.len() - 100;
        killed.truncate(cut);
        let (at, clock) = end(&killed).expect("it has no clock at its end");
        assert_eq!(at as usize, came.len() - PACKET, "the packet cut short gives way to it");
        assert_eq!(clock[..], out[out.len() - PACKET..], "as its writer would have ended it");
        // Ended with it, nothing is missing.
        killed.truncate(at as usize);
        killed.extend(clock);
        assert_eq!(end(&killed), None);
        // No clock to end with.
        assert_eq!(end(b""), None);
        assert_eq!(end(&[7; 1000]), None);
    }

    #[test]
    fn a_file_added_to_goes_on_from_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("work.ts");
        let begun = written(None, &[stream(700 * SECOND, 2.0)], 1316);
        std::fs::write(&path, &begun).unwrap();
        let (last, end) = last_of(&path).unwrap();
        assert_eq!((last, end), (times(&begun, VIDEO).last().copied(), begun.len() as u64));
        // Stopped as it wrote a packet: from the end of the one before.
        std::fs::write(&path, [&begun[..], &begun[..88]].concat()).unwrap();
        assert_eq!(last_of(&path).unwrap(), (last, end));
        let more = written(last, &[stream(3 * SECOND, 2.0)], 1316);
        runs_on(&[begun, more].concat(), START);
        std::fs::write(&path, b"nothing of a stream").unwrap();
        assert_eq!(last_of(&path).unwrap(), (None, 0));
        // Not MPEG-TS: all of it stays.
        std::fs::write(&path, [7; 1000]).unwrap();
        assert_eq!(last_of(&path).unwrap(), (None, 1000));
    }

    #[test]
    fn sound_of_either_side_of_a_jump_keeps_its_place() {
        // The sound of the new clock comes before its first picture, and
        // some of the old one after it.
        let (old, new) = (stream(900 * SECOND, 1.0), stream(20 * SECOND, 1.0));
        let (old_sound, new_sound) = (old[old.len() - PACKET..].to_vec(), new[2 * PACKET..3 * PACKET].to_vec());
        let parts = [
            old[..old.len() - PACKET].to_vec(),
            new_sound,
            new[..PACKET].to_vec(),
            old_sound,
            new[3 * PACKET..].to_vec(),
        ];
        for size in [PACKET, 1 << 20] {
            let out = written(None, &parts, size);
            let pictures = times(&out, VIDEO);
            assert!(pictures.windows(2).all(|w| w[1] - w[0] == STEP), "{pictures:?}");
            let mut sound = times(&out, SOUND);
            sound.sort_unstable();
            assert!(sound.windows(2).all(|w| w[1] - w[0] == STEP), "{sound:?}");
        }
    }

    #[test]
    fn another_channels_pictures_lead_once_the_first_are_gone() {
        let mut other = stream(40 * SECOND, 3.0);
        for p in other.chunks_mut(PACKET) {
            let pid = u16::from(p[1] & 0x1f) << 8 | u16::from(p[2]);
            p[2] = if pid == VIDEO { 0x20 } else { 0x21 };
        }
        let out = written(None, &[stream(900 * SECOND, 2.0), other], 1316);
        let pictures = [times(&out, VIDEO), times(&out, 0x120)].concat();
        assert_eq!(pictures.len(), 125);
        assert!(pictures.windows(2).all(|w| (1..=2 * STEP).contains(&(w[1] - w[0]))), "{pictures:?}");
    }

    #[test]
    fn a_timestamp_astray_moves_nothing_after_it() {
        let came = stream(50 * SECOND, 3.0);
        let mut broken = came.clone();
        let at = 30 * 3 * PACKET;
        broken[at..at + PACKET].copy_from_slice(&packet(VIDEO, None, Some((0xe0, 77_000 * SECOND, None))));
        let (as_it_is, out) = (written(None, &[came], 1316), written(None, &[broken], 1316));
        assert!(as_it_is[at + 4 * PACKET..] == out[at + 4 * PACKET..]);
    }

    #[test]
    fn a_program_clock_of_its_own_is_left_to_it() {
        // A clock that has nothing to do with the pictures.
        let mut came = stream(50 * SECOND, 3.0);
        for p in came.chunks_mut(PACKET).step_by(3) {
            write_pcr(&mut p[6..11], 60_000 * SECOND);
        }
        let out = written(None, &[came], 1316);
        let pictures = times(&out, VIDEO);
        assert!(pictures.windows(2).all(|w| w[1] - w[0] == STEP), "{pictures:?}");
    }

    #[test]
    fn a_channel_without_pictures_goes_by_its_sound() {
        let radio = |clock: i64| {
            (0..6000i64).flat_map(|i| packet(SOUND, None, Some((0xc0, clock + i * STEP, None)))).collect::<Vec<u8>>()
        };
        let out = written(None, &[radio(9000 * SECOND), radio(4 * SECOND)], 5000);
        let sound = times(&out, SOUND);
        assert_eq!((sound[0], sound.len()), (START, 12_000));
        assert!(sound.windows(2).all(|w| w[1] - w[0] == STEP));
    }

    #[test]
    fn what_isnt_mpeg_ts_is_written_as_it_came() {
        let text = b"not a transport stream, G or not. ".repeat(500);
        assert!(written(None, std::slice::from_ref(&text), 1000) == text);
        // Tables alone, and a packet cut short where two streams meet.
        let tables = packet(0, None, None).repeat(10);
        assert!(written(None, std::slice::from_ref(&tables), 1000) == tables);
        let (first, second) = (stream(10 * SECOND, 2.0), stream(700 * SECOND, 2.0));
        let out = written(None, &[first[..first.len() - 100].to_vec(), second], 1316);
        assert!(times(&out, VIDEO).windows(2).all(|w| w[1] - w[0] == STEP));
    }
}
