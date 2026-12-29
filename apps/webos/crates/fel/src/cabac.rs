//! The slice data of the pictures the converter adds, coded with HEVC's arithmetic coder (H.265,
//! clause 9.3).
//!
//! There are two kinds. In a copy every block is skipped: it takes what the slice header's references
//! give, with no motion and nothing added. A grey picture is intra coded with nothing added either, so
//! that every sample keeps the value prediction starts from, the middle of the range. The data only
//! depends on the sequence's parameters, so each is made once and goes out behind many headers.

use crate::bits::{Writer, escape};

/// `rangeTabLps`: what the less probable value takes of the range.
#[rustfmt::skip]
const LEAST_RANGE: [[u8; 4]; 64] = [
    [128, 176, 208, 240], [128, 167, 197, 227], [128, 158, 187, 216], [123, 150, 178, 205],
    [116, 142, 169, 195], [111, 135, 160, 185], [105, 128, 152, 175], [100, 122, 144, 166],
    [95, 116, 137, 158], [90, 110, 130, 150], [85, 104, 123, 142], [81, 99, 117, 135],
    [77, 94, 111, 128], [73, 89, 105, 122], [69, 85, 100, 116], [66, 80, 95, 110],
    [62, 76, 90, 104], [59, 72, 86, 99], [56, 69, 81, 94], [53, 65, 77, 89],
    [51, 62, 73, 85], [48, 59, 69, 80], [46, 56, 66, 76], [43, 53, 63, 72],
    [41, 50, 59, 69], [39, 48, 56, 65], [37, 45, 54, 62], [35, 43, 51, 59],
    [33, 41, 48, 56], [32, 39, 46, 53], [30, 37, 43, 50], [29, 35, 41, 48],
    [27, 33, 39, 45], [26, 31, 37, 43], [24, 30, 35, 41], [23, 28, 33, 39],
    [22, 27, 32, 37], [21, 26, 30, 35], [20, 24, 29, 33], [19, 23, 27, 31],
    [18, 22, 26, 30], [17, 21, 25, 28], [16, 20, 23, 27], [15, 19, 22, 25],
    [14, 18, 21, 24], [14, 17, 20, 23], [13, 16, 19, 22], [12, 15, 18, 21],
    [12, 14, 17, 20], [11, 14, 16, 19], [11, 13, 15, 18], [10, 12, 15, 17],
    [10, 12, 14, 16], [9, 11, 13, 15], [9, 11, 12, 14], [8, 10, 12, 14],
    [8, 9, 11, 13], [7, 9, 11, 12], [7, 9, 10, 12], [7, 8, 10, 11],
    [6, 8, 9, 11], [6, 7, 9, 10], [6, 7, 8, 9], [2, 2, 2, 2],
];

/// `transIdxLps`: the state after the less probable value.
const AFTER_LEAST: [u8; 64] = [
    0, 0, 1, 2, 2, 4, 4, 5, 6, 7, 8, 9, 9, 11, 11, 12, 13, 13, 15, 15, 16, 16, 18, 18, 19, 19, 21, 21, 22, 22, 23, 24,
    24, 25, 26, 26, 27, 27, 28, 29, 29, 30, 30, 30, 31, 32, 32, 33, 33, 33, 34, 34, 35, 35, 35, 36, 36, 36, 37, 37, 37,
    38, 38, 63,
];

/// The quantizer the added pictures' slices give: it only sets where the contexts start.
const QUANTIZER: i32 = 26;

/// How probable a value is, learned as the slice goes on.
#[derive(Clone, Copy)]
struct Context {
    state: u8,
    likely: bool,
}

impl Context {
    fn new(initial: u8) -> Self {
        let (slope, offset) = (i32::from(initial >> 4) * 5 - 45, (i32::from(initial & 15) << 3) - 16);
        let start = (((slope * QUANTIZER) >> 4) + offset).clamp(1, 126);
        let likely = start > 63;
        Self { state: (if likely { start - 64 } else { 63 - start }) as u8, likely }
    }
}

/// The arithmetic coder.
struct Coder {
    low: u32,
    range: u32,
    first: bool,
    /// Bits that wait for a carry to be known.
    waiting: u32,
    out: Writer,
}

impl Coder {
    fn new() -> Self {
        Self { low: 0, range: 510, first: true, waiting: 0, out: Writer::with_capacity(512) }
    }

    fn bit(&mut self, context: &mut Context, value: bool) {
        let least = u32::from(LEAST_RANGE[usize::from(context.state & 63)][(self.range >> 6 & 3) as usize]);
        self.range -= least;
        if value == context.likely {
            context.state = (context.state + 1).min(62);
        } else {
            self.low += self.range;
            self.range = least;
            if context.state == 0 {
                context.likely = !context.likely;
            }
            context.state = AFTER_LEAST[usize::from(context.state & 63)];
        }
        self.renormalize();
    }

    fn even(&mut self, value: bool) {
        self.low <<= 1;
        if value {
            self.low += self.range;
        }
        self.carry(1024, 512);
    }

    /// A value that ends something when it is true.
    fn end(&mut self, value: bool) {
        self.range -= 2;
        if value {
            self.low += self.range;
            self.range = 2;
        }
        self.renormalize();
    }

    fn renormalize(&mut self) {
        while self.range < 256 {
            self.carry(512, 256);
            self.range <<= 1;
            self.low <<= 1;
        }
    }

    /// Writes the bit that is settled: one when `low` reached `whole`, zero when it is below `half`,
    /// and none yet between the two.
    fn carry(&mut self, whole: u32, half: u32) {
        if self.low >= whole {
            self.low -= whole;
            self.settle(true);
        } else if self.low < half {
            self.settle(false);
        } else {
            self.low -= half;
            self.waiting += 1;
        }
    }

    fn settle(&mut self, value: bool) {
        if self.first {
            self.first = false;
        } else {
            self.out.flag(value);
        }
        for _ in 0..std::mem::take(&mut self.waiting) {
            self.out.flag(!value);
        }
    }

    /// The bytes, after [`Self::end`]. The coder's last bit is the slice's stop bit.
    fn finish(mut self) -> Vec<u8> {
        self.settle(self.low >> 9 & 1 == 1);
        self.out.bits(2, (self.low >> 7 & 3) | 1);
        self.out.into_bytes()
    }
}

/// What the block structure of a sequence's pictures is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Blocks {
    pub width: u32,
    pub height: u32,
    /// Base-2 logarithms of the smallest coding block's size and the coding tree block's.
    pub least_coding: u32,
    pub tree: u32,
    /// Those of the smallest and largest transform blocks.
    pub least_transform: u32,
    pub most_transform: u32,
    /// How often an intra block's transform may split.
    pub intra_splits: u32,
    /// The logarithms of the smallest and largest blocks that may hold plain samples, when any may.
    pub plain: Option<(u32, u32)>,
}

impl Blocks {
    /// The number of coding tree blocks.
    pub fn trees(&self) -> u32 {
        self.width.div_ceil(1 << self.tree) * self.height.div_ceil(1 << self.tree)
    }
}

/// The slice data of a picture whose every block is skipped, ready for the stream.
/// The same for a P slice and a B slice: the contexts of what it codes start alike in both.
pub(crate) fn copy(blocks: Blocks) -> Vec<u8> {
    Picture::new(blocks, false).code()
}

/// The slice data of a grey intra picture, ready for the stream.
pub(crate) fn grey(blocks: Blocks) -> Vec<u8> {
    Picture::new(blocks, true).code()
}

struct Picture {
    blocks: Blocks,
    intra: bool,
    coder: Coder,
    split: [Context; 3],
    skip: [Context; 3],
    whole: Context,
    predicted: Context,
    chroma_mode: Context,
    transform_split: [Context; 3],
    luma: [Context; 2],
    chroma: Context,
    /// The depth of the blocks above the current ones, and to their left, by the smallest size.
    above: Vec<u8>,
    left: Vec<u8>,
}

impl Picture {
    fn new(blocks: Blocks, intra: bool) -> Self {
        let contexts = |initial: [u8; 3]| initial.map(Context::new);
        let across = blocks.width.div_ceil(1 << blocks.least_coding) as usize;
        let down = blocks.height.div_ceil(1 << blocks.least_coding) as usize;
        Self {
            blocks,
            intra,
            coder: Coder::new(),
            split: contexts(if intra { [139, 141, 157] } else { [107, 139, 126] }),
            skip: contexts([197, 185, 201]),
            whole: Context::new(184),
            predicted: Context::new(184),
            chroma_mode: Context::new(63),
            transform_split: contexts([153, 138, 138]),
            luma: [111, 141].map(Context::new),
            chroma: Context::new(94),
            above: vec![0; across],
            left: vec![0; down],
        }
    }

    fn code(mut self) -> Vec<u8> {
        let size = 1 << self.blocks.tree;
        let mut left = self.blocks.trees();
        for y in (0..self.blocks.height).step_by(size) {
            for x in (0..self.blocks.width).step_by(size) {
                self.tree(x, y, self.blocks.tree, 0);
                left -= 1;
                self.coder.end(left == 0);
            }
        }
        let mut data = Vec::new();
        escape(&self.coder.finish(), &mut data);
        data
    }

    fn tree(&mut self, x: u32, y: u32, log2: u32, depth: u8) {
        let Blocks { width, height, least_coding, .. } = self.blocks;
        if x >= width || y >= height {
            return;
        }
        let size = 1 << log2;
        let (column, row) = ((x >> least_coding) as usize, (y >> least_coding) as usize);
        let inside = x + size <= width && y + size <= height;
        if inside && log2 > least_coding {
            // Whole blocks are never split, and the value's context says how its neighbors were.
            let deeper =
                usize::from(x > 0 && self.left[row] > depth) + usize::from(y > 0 && self.above[column] > depth);
            self.coder.bit(&mut self.split[deeper], false);
        } else if log2 > least_coding {
            // What reaches over the picture's edge splits, and the stream doesn't say so.
            let half = size / 2;
            for (right, below) in [(0, 0), (half, 0), (0, half), (half, half)] {
                self.tree(x + right, y + below, log2 - 1, depth + 1);
            }
            return;
        }
        if self.intra {
            self.intra_block(log2);
        } else {
            self.coder.bit(&mut self.skip[usize::from(x > 0) + usize::from(y > 0)], true);
        }
        let least = 1 << (log2 - least_coding);
        self.above.iter_mut().skip(column).take(least).for_each(|above| *above = depth);
        self.left.iter_mut().skip(row).take(least).for_each(|left| *left = depth);
    }

    /// An intra block that takes the most probable mode, in luma and chroma, and has no residual.
    fn intra_block(&mut self, log2: u32) {
        if log2 == self.blocks.least_coding {
            self.coder.bit(&mut self.whole, true);
        }
        if self.blocks.plain.is_some_and(|(least, most)| (least..=most).contains(&log2)) {
            self.coder.end(false);
        }
        self.coder.bit(&mut self.predicted, true);
        self.coder.even(false);
        self.coder.bit(&mut self.chroma_mode, false);
        self.transform(log2, 0);
    }

    fn transform(&mut self, log2: u32, depth: usize) {
        let Blocks { least_transform, most_transform, intra_splits, .. } = self.blocks;
        if log2 <= most_transform && log2 > least_transform && depth < intra_splits as usize {
            self.coder.bit(&mut self.transform_split[(5 - log2.min(5)) as usize % 3], false);
        }
        if depth == 0 {
            // Below a block without chroma residual the stream doesn't mention it again.
            self.coder.bit(&mut self.chroma, false);
            self.coder.bit(&mut self.chroma, false);
        }
        if log2 > most_transform {
            (0..4).for_each(|_| self.transform(log2 - 1, depth + 1));
        } else {
            self.coder.bit(&mut self.luma[usize::from(depth == 0)], false);
        }
    }
}
