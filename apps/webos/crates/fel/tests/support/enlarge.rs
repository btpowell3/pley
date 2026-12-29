//! Scalable HEVC's enlargement of the lower layer's picture to twice its size, sample for sample as
//! the standard has it (H.265, clause H.8.1.4), 10 bits.

/// The filters for each sixteenth between two samples; the other half are these backwards.
const LUMA: [[i32; 8]; 9] = [
    [0, 0, 0, 64, 0, 0, 0, 0],
    [0, 1, -3, 63, 4, -2, 1, 0],
    [-1, 2, -5, 62, 8, -3, 1, 0],
    [-1, 3, -8, 60, 13, -4, 1, 0],
    [-1, 4, -10, 58, 17, -5, 1, 0],
    [-1, 4, -11, 52, 26, -8, 3, -1],
    [-1, 3, -9, 47, 31, -10, 4, -1],
    [-1, 4, -11, 45, 34, -10, 4, -1],
    [-1, 4, -11, 40, 40, -11, 4, -1],
];
const CHROMA: [[i32; 4]; 9] = [
    [0, 64, 0, 0],
    [-2, 62, 4, 0],
    [-2, 58, 10, -2],
    [-4, 56, 14, -2],
    [-4, 54, 16, -2],
    [-6, 52, 20, -2],
    [-6, 46, 28, -4],
    [-4, 42, 30, -4],
    [-4, 36, 36, -4],
];

/// Where each of the larger picture's samples lies: the whole sample before it, and the filter.
fn places(count: usize, phase: i64, luma: bool) -> Vec<(i64, Vec<i32>)> {
    let scale = 32768;
    let add = -((scale * phase + 8) >> 4);
    let filter = |sixteenth: usize| -> Vec<i32> {
        let table = |index: usize| if luma { LUMA[index].to_vec() } else { CHROMA[index].to_vec() };
        if sixteenth <= 8 { table(sixteenth) } else { table(16 - sixteenth).into_iter().rev().collect() }
    };
    let place = |at: i64| (at * scale + add + (1 << 11)) >> 12;
    (0..count as i64).map(|at| (place(at) >> 4, filter((place(at) & 15) as usize))).collect()
}

/// Twice as large in both directions. `phases` are across and down.
pub fn enlarge(small: &[u16], width: usize, phases: [i64; 2], luma: bool) -> Vec<u16> {
    let height = small.len() / width;
    let (across, down) = (places(2 * width, phases[0], luma), places(2 * height, phases[1], luma));
    let before = if luma { 3 } else { 1 };
    let mut wide = vec![0i32; 2 * width * height];
    for (row, line) in small.chunks(width).zip(wide.chunks_mut(2 * width)) {
        for ((at, filter), out) in across.iter().zip(line) {
            let sample = |i: usize| i32::from(row[(at + i as i64 - before).clamp(0, width as i64 - 1) as usize]);
            *out = filter.iter().enumerate().map(|(i, weight)| weight * sample(i)).sum::<i32>() >> 2;
        }
    }
    let mut large = vec![0u16; 4 * small.len()];
    for ((at, filter), out) in down.iter().zip(large.chunks_mut(2 * width)) {
        let line = |i: usize| (at + i as i64 - before).clamp(0, height as i64 - 1) as usize * 2 * width;
        for (x, out) in out.iter_mut().enumerate() {
            let sum: i32 = filter.iter().enumerate().map(|(i, weight)| weight * wide[line(i) + x]).sum();
            *out = ((sum + (1 << 9)) >> 10).clamp(0, 1023) as u16;
        }
    }
    large
}

#[test]
fn a_flat_picture_stays_flat() {
    let table = LUMA.iter().map(|filter| filter.iter().sum::<i32>()).chain(CHROMA.iter().map(|f| f.iter().sum()));
    assert!(table.into_iter().all(|sum| sum == 64));
    for (phases, luma) in [([0, 0], true), ([0, 8], true), ([0, 4], false), ([0, 8], false)] {
        assert!(enlarge(&[700; 32 * 16], 32, phases, luma).iter().all(|sample| *sample == 700));
    }
}
