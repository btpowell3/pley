//! What stays the same in the two-layer stream while the film's parameters do: its own parameter
//! sets, and the slice data of the pictures the converter adds.

use crate::cabac;
use crate::params::{self, Alignment, Refused, Sequence};

/// The ids of the added pictures' parameters, in the lower and the upper layer. The film's follow.
pub(crate) const ADDED: [u32; 2] = [0, 1];

/// The picture buffers the TV's decoder has for the 4K layer.
const MOST_BUFFERS: u32 = 8;

#[derive(Clone, Debug)]
pub(crate) struct Form {
    /// The base layer's parameters, which is the upper layer here, and the enhancement layer's.
    pub base: Sequence,
    pub enhancement: Sequence,
    /// The pictures the decoder is given to hold at most, the current one included: the lower layer's,
    /// then the upper's.
    pub buffers: [u32; 2],
    /// VPS, SPSs and the PPSs of added pictures, in the order of the stream.
    pub sets: Vec<Vec<u8>>,
    /// Slice data for a grey picture and for a copy, for each layer.
    pub grey: [Vec<u8>; 2],
    pub copy: [Vec<u8>; 2],
}

impl Form {
    pub fn new(
        base: Sequence,
        enhancement: Sequence,
        rate: (u32, u32),
        down: Option<[u32; 2]>,
    ) -> Result<Self, Refused> {
        let (width, height) = base.shown();
        let (el_width, el_height) = enhancement.shown();
        if width > 4096 || height > 2304 {
            return Err("a picture larger than 4K");
        }
        if width == 0 || height == 0 || (width, height) != (2 * el_width, 2 * el_height) {
            return Err("an enhancement layer that isn't half the size");
        }
        // One more than the film needs, for the made picture. Both layers' pictures leave together, and
        // the lower layer keeps one to copy where the film's is missing, whatever the film needs.
        let buffers = [base.buffers.max(enhancement.buffers).max(2) + 1, base.buffers + 1];
        // LG's decoder drops a picture to show, without a word, when it needs the last buffer there is.
        // So the stream asks for one that nothing ever takes.
        let asked = [buffers[0], buffers[1] + 1];
        if asked[1] > MOST_BUFFERS || asked[0] > 16 {
            return Err("more reference pictures than the TV's decoder holds");
        }
        let windows =
            (base.window != [0; 4] || enhancement.window != [0; 4]).then_some((enhancement.window, base.window));
        let alignment = Alignment { windows, down };
        let sizes = [(enhancement.width, enhancement.height), (base.width, base.height)];
        let sets = vec![
            params::write_video(&base, asked, sizes, rate),
            enhancement.write(0, &base, asked[0], rate),
            base.write(1, &base, asked[1], rate),
            params::write_added(0, ADDED[0], alignment),
            params::write_added(1, ADDED[1], alignment),
        ];
        Ok(Self {
            buffers,
            sets,
            grey: [cabac::grey(enhancement.blocks), cabac::grey(base.blocks)],
            copy: [cabac::copy(enhancement.blocks), cabac::copy(base.blocks)],
            base,
            enhancement,
        })
    }

    /// The parameters of a layer of the two-layer stream: 0 is the enhancement layer.
    pub fn sequence(&self, layer: usize) -> &Sequence {
        if layer == 0 { &self.enhancement } else { &self.base }
    }
}
