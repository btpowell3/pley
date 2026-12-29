//! Dolby Vision's metadata, the RPU (NAL unit type 62): read, changed and written again.
//!
//! The parts before the display management data are read into fields, since the composition
//! ([`crate::compose`]) works from them. The display management data itself is only copied, with the
//! color matrices of profile 8.1 put in.

use crate::bits::{Reader, Writer, escape, unescape};
use crate::nal;

/// The first byte of an RPU's payload, and its last.
const PREFIX: u32 = 25;
const END: u8 = 0x80;
/// More bytes than any RPU has: UHD Blu-rays' are 200 to 400.
const LONGEST: usize = 16 << 10;
/// The most pieces a curve has, in the streams there are and in FFmpeg's reader.
const MOST_PIECES: u32 = 8;
/// Coefficients are kept as whole numbers of 2^-denominator; whole parts beyond this are damage.
const LARGEST_WHOLE: i32 = 1 << 17;

/// A whole RPU.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rpu {
    pub header: Header,
    pub mapping: Mapping,
    pub display: Option<Display>,
}

/// What precedes the mapping, for RPUs of type 2 whose numbers are fixed-point: all there are.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Header {
    format: u32,
    profile: u32,
    level: u32,
    chroma_explicit_filter: bool,
    /// The fraction bits of every coefficient.
    pub denominator: u32,
    normalized: u32,
    pub full_range: bool,
    pub bl_depth: u32,
    /// The enhancement layer's, with bits above the low eight that carry something else.
    el_depth_code: u32,
    pub hdr_depth: u32,
    spatial_filter: bool,
    /// 1 when the display management data leaves out its matrices.
    compression: u32,
    /// The enhancement layer is a quarter of the base layer's size.
    pub el_is_smaller: bool,
    /// There is no enhancement layer to add.
    pub no_residual: bool,
}

/// How the base layer maps to the finished picture, and what the enhancement layer's values mean.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mapping {
    pub id: u32,
    color_space: u32,
    chroma_format: u32,
    /// Luma, Cb, Cr.
    pub curves: [Curve; 3],
    /// The enhancement layer's dequantizer, when it is used.
    pub residual: Option<[Residual; 3]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Curve {
    /// Where the pieces start, in the base layer's values, and where the last one ends.
    pub pivots: Vec<u32>,
    pub pieces: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Piece {
    /// `c0 + c1 x`, or `c0 + c1 x + c2 x²`: two or three coefficients, `x` from 0 to 1.
    Polynomial(Vec<i64>),
    /// Multivariate regression over the three colors: the constant, then seven for each order.
    Mmr(Vec<i64>),
}

/// The linear dead zone dequantizer of one color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Residual {
    /// The enhancement layer's value that adds nothing.
    pub offset: u32,
    /// The most it adds.
    pub most: i64,
    /// What each step adds.
    pub slope: i64,
    /// What the first step adds on top.
    pub threshold: i64,
}

/// The display management data, copied but for its matrices.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Display {
    /// The ids and the scene refresh flag.
    ids: [u32; 3],
    colors: Option<Colors>,
    /// The blocks of content mapping version 2.9, then those of 4.0 when they are there.
    blocks: Vec<Block>,
    blocks_40: Option<Vec<Block>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Colors {
    ycc_to_rgb: [u32; 9],
    ycc_offset: [u32; 3],
    rgb_to_lms: [u32; 9],
    /// The transfer function and its parameters: 16, 16, 16 and 32 bits.
    transfer: [u32; 4],
    depth: u32,
    space: u32,
    chroma: u32,
    range: u32,
    /// The darkest and brightest of the source, and its diagonal.
    source: [u32; 3],
}

#[derive(Clone, Debug, PartialEq)]
struct Block {
    level: u32,
    data: Vec<u8>,
}

/// Profile 8.1's matrices: BT.2020's YCbCr in narrow range to RGB, and RGB to LMS.
const YCC_TO_RGB_81: [i16; 9] = [9574, 0, 13802, 9574, -1540, -5348, 9574, 17610, 0];
const YCC_OFFSET_81: [u32; 3] = [16_777_216, 134_217_728, 134_217_728];
const RGB_TO_LMS_81: [i16; 9] = [7222, 8771, 390, 2654, 12430, 1300, 0, 422, 15962];

impl Header {
    pub fn el_depth(&self) -> u32 {
        (self.el_depth_code & 0xFF) + 8
    }

    fn read(r: &mut Reader) -> Option<Self> {
        // Type 2, as in every profile from 4 on.
        (r.bits(6)? == 2).then_some(())?;
        let format = r.bits(11)?;
        let (profile, level) = (r.bits(4)?, r.bits(4)?);
        // The sequence's information, which every RPU carries.
        r.flag()?.then_some(())?;
        let chroma_explicit_filter = r.flag()?;
        // Fixed-point numbers. No stream is known to have the other kind.
        (r.bits(2)? == 0 && format & 0x700 == 0).then_some(())?;
        let denominator = r.ue().filter(|bits| (15..=32).contains(bits))?;
        let normalized = r.bits(2)?;
        let full_range = r.flag()?;
        let bl_depth = r.ue_up_to(4)? + 8;
        let el_depth_code = r.ue().filter(|code| code & 0xFF <= 4)?;
        let hdr_depth = r.ue_up_to(8)? + 8;
        Some(Self {
            format,
            profile,
            level,
            chroma_explicit_filter,
            denominator,
            normalized,
            full_range,
            bl_depth,
            el_depth_code,
            hdr_depth,
            spatial_filter: r.flag()?,
            compression: r.bits(3)?,
            el_is_smaller: r.flag()?,
            no_residual: r.flag()?,
        })
    }

    fn write(&self, w: &mut Writer) {
        w.bits(6, 2);
        w.bits(11, self.format);
        w.bits(4, self.profile);
        w.bits(4, self.level);
        w.flag(true);
        w.flag(self.chroma_explicit_filter);
        w.bits(2, 0);
        w.ue(self.denominator);
        w.bits(2, self.normalized);
        w.flag(self.full_range);
        w.ue(self.bl_depth - 8);
        w.ue(self.el_depth_code);
        w.ue(self.hdr_depth - 8);
        w.flag(self.spatial_filter);
        w.bits(3, self.compression);
        w.flag(self.el_is_smaller);
        w.flag(self.no_residual);
    }

    fn signed(&self, r: &mut Reader) -> Option<i64> {
        let whole = r.se().filter(|whole| whole.abs() <= LARGEST_WHOLE)?;
        Some((i64::from(whole) << self.denominator) + i64::from(r.bits(self.denominator)?))
    }

    fn unsigned(&self, r: &mut Reader) -> Option<i64> {
        let whole = r.ue_up_to(LARGEST_WHOLE as u32)?;
        Some((i64::from(whole) << self.denominator) + i64::from(r.bits(self.denominator)?))
    }

    fn write_signed(&self, w: &mut Writer, value: i64) {
        w.se((value >> self.denominator) as i32);
        self.write_fraction(w, value);
    }

    fn write_unsigned(&self, w: &mut Writer, value: i64) {
        w.ue((value >> self.denominator) as u32);
        self.write_fraction(w, value);
    }

    fn write_fraction(&self, w: &mut Writer, value: i64) {
        w.bits(self.denominator, (value & ((1i64 << self.denominator) - 1)) as u32);
    }
}

impl Curve {
    /// Leaves the base layer's values as they are.
    pub fn identity(header: &Header) -> Self {
        Self {
            pivots: vec![0, (1 << header.bl_depth) - 1],
            pieces: vec![Piece::Polynomial(vec![0, 1 << header.denominator])],
        }
    }

    fn read_piece(r: &mut Reader, header: &Header) -> Option<Piece> {
        let coefficients =
            |r: &mut Reader, count: u32| (0..count).map(|_| header.signed(r)).collect::<Option<Vec<i64>>>();
        match r.ue()? {
            0 => {
                let order = r.ue_up_to(1)? + 1;
                if order == 1 {
                    // Straight lines given by their ends: no stream has them.
                    (!r.flag()?).then_some(())?;
                }
                coefficients(r, order + 1).map(Piece::Polynomial)
            }
            1 => {
                let order = r.bits(2).filter(|order| *order <= 2)? + 1;
                coefficients(r, 1 + 7 * order).map(Piece::Mmr)
            }
            _ => None,
        }
    }

    fn write_piece(w: &mut Writer, header: &Header, piece: &Piece) {
        let coefficients = match piece {
            Piece::Polynomial(coefficients) => {
                w.ue(0);
                w.ue(coefficients.len() as u32 - 2);
                if coefficients.len() == 2 {
                    w.flag(false);
                }
                coefficients
            }
            Piece::Mmr(coefficients) => {
                w.ue(1);
                w.bits(2, coefficients.len() as u32 / 7 - 1);
                coefficients
            }
        };
        for coefficient in coefficients {
            header.write_signed(w, *coefficient);
        }
    }
}

impl Mapping {
    fn read(r: &mut Reader, header: &Header) -> Option<Self> {
        let (id, color_space, chroma_format) = (r.ue_up_to(15)?, r.ue()?, r.ue()?);
        let mut curves = [Curve::default(), Curve::default(), Curve::default()];
        for curve in &mut curves {
            let pieces = r.ue_up_to(MOST_PIECES - 1)? + 1;
            let mut pivot = 0;
            for _ in 0..=pieces {
                // Each is coded as its distance from the one before.
                pivot += r.bits(header.bl_depth)?;
                curve.pivots.push(pivot);
            }
        }
        if !header.no_residual {
            // The one method there is, and the two pivots of its one piece.
            (r.bits(3)? == 0).then_some(())?;
            r.skip(2 * header.bl_depth as usize)?;
        }
        // The picture isn't cut into tiles with metadata of their own.
        (r.ue()? == 0 && r.ue()? == 0).then_some(())?;
        for curve in &mut curves {
            for _ in 1..curve.pivots.len() {
                curve.pieces.push(Curve::read_piece(r, header)?);
            }
        }
        let residual = if header.no_residual {
            None
        } else {
            let mut one = || {
                Some(Residual {
                    offset: r.bits(header.el_depth())?,
                    most: header.unsigned(r)?,
                    slope: header.unsigned(r)?,
                    threshold: header.unsigned(r)?,
                })
            };
            Some([one()?, one()?, one()?])
        };
        Some(Self { id, color_space, chroma_format, curves, residual })
    }

    fn write(&self, w: &mut Writer, header: &Header) {
        w.ue(self.id);
        w.ue(self.color_space);
        w.ue(self.chroma_format);
        for curve in &self.curves {
            w.ue(curve.pieces.len() as u32 - 1);
            let mut before = 0;
            for pivot in &curve.pivots {
                w.bits(header.bl_depth, pivot - before);
                before = *pivot;
            }
        }
        if let Some(residual) = &self.residual {
            w.bits(3, 0);
            w.bits(header.bl_depth, 0);
            w.bits(header.bl_depth, (1 << header.bl_depth) - 1);
            self.write_pieces(w, header);
            for color in residual {
                w.bits(header.el_depth(), color.offset);
                header.write_unsigned(w, color.most);
                header.write_unsigned(w, color.slope);
                header.write_unsigned(w, color.threshold);
            }
        } else {
            self.write_pieces(w, header);
        }
    }

    fn write_pieces(&self, w: &mut Writer, header: &Header) {
        w.ue(0);
        w.ue(0);
        for piece in self.curves.iter().flat_map(|curve| &curve.pieces) {
            Curve::write_piece(w, header, piece);
        }
    }
}

impl Display {
    fn read(r: &mut Reader, header: &Header) -> Option<Self> {
        let ids = [r.ue()?, r.ue()?, r.ue()?];
        let colors = if header.compression == 0 { Some(Colors::read(r)?) } else { None };
        let blocks = Block::read_all(r)?;
        // More than the padding of the last byte: the blocks of version 4.0.
        let blocks_40 = if r.left() >= 8 { Some(Block::read_all(r)?) } else { None };
        Some(Self { ids, colors, blocks, blocks_40 })
    }

    fn write(&self, w: &mut Writer) {
        for id in self.ids {
            w.ue(id);
        }
        if let Some(colors) = &self.colors {
            colors.write(w);
        }
        Block::write_all(w, &self.blocks);
        if let Some(blocks) = &self.blocks_40 {
            Block::write_all(w, blocks);
        }
    }
}

impl Colors {
    fn read(r: &mut Reader) -> Option<Self> {
        let mut take = |bits: u32| r.bits(bits);
        let mut nine = [0; 9];
        for value in &mut nine {
            *value = take(16)?;
        }
        let ycc_to_rgb = nine;
        let ycc_offset = [take(32)?, take(32)?, take(32)?];
        for value in &mut nine {
            *value = take(16)?;
        }
        Some(Self {
            ycc_to_rgb,
            ycc_offset,
            rgb_to_lms: nine,
            transfer: [take(16)?, take(16)?, take(16)?, take(32)?],
            depth: take(5)?,
            space: take(2)?,
            chroma: take(2)?,
            range: take(2)?,
            source: [take(12)?, take(12)?, take(10)?],
        })
    }

    fn write(&self, w: &mut Writer) {
        self.ycc_to_rgb.iter().for_each(|value| w.bits(16, *value));
        self.ycc_offset.iter().for_each(|value| w.bits(32, *value));
        self.rgb_to_lms.iter().for_each(|value| w.bits(16, *value));
        for (bits, value) in [16, 16, 16, 32].into_iter().zip(self.transfer) {
            w.bits(bits, value);
        }
        w.bits(5, self.depth);
        w.bits(2, self.space);
        w.bits(2, self.chroma);
        w.bits(2, self.range);
        w.bits(12, self.source[0]);
        w.bits(12, self.source[1]);
        w.bits(10, self.source[2]);
    }

    fn become_81(&mut self) {
        self.ycc_to_rgb = YCC_TO_RGB_81.map(|value| u32::from(value as u16));
        self.ycc_offset = YCC_OFFSET_81;
        self.rgb_to_lms = RGB_TO_LMS_81.map(|value| u32::from(value as u16));
        self.space = 0;
    }
}

impl Block {
    fn read_all(r: &mut Reader) -> Option<Vec<Self>> {
        let count = r.ue_up_to(254)?;
        if count > 0 {
            r.align();
        }
        (0..count)
            .map(|_| {
                let length = r.ue_up_to(1024)?;
                let level = r.bits(8)?;
                let data = (0..length).map(|_| r.bits(8).map(|byte| byte as u8)).collect::<Option<_>>()?;
                Some(Self { level, data })
            })
            .collect()
    }

    fn write_all(w: &mut Writer, blocks: &[Self]) {
        w.ue(blocks.len() as u32);
        if !blocks.is_empty() {
            w.align();
        }
        for block in blocks {
            w.ue(block.data.len() as u32);
            w.bits(8, block.level);
            block.data.iter().for_each(|byte| w.bits(8, u32::from(*byte)));
        }
    }
}

impl Rpu {
    /// Reads a NAL unit of type 62. `before` is the last RPU, whose mapping one may repeat.
    pub fn read(unit: &[u8], before: Option<&Rpu>) -> Option<Self> {
        if unit.len() > LONGEST || nal::kind(unit)? != nal::RPU {
            return None;
        }
        let mut payload = Vec::with_capacity(unit.len());
        unescape(unit.get(2..)?, LONGEST, &mut payload);
        let end = payload.iter().rposition(|byte| *byte != 0)?;
        // The prefix, the fields, four bytes of checksum and the end's byte.
        (payload[end] == END && end >= 6).then_some(())?;
        let (fields, checksum) = payload[..end].split_at(end - 4);
        (crc(&fields[1..]).to_be_bytes() == checksum).then_some(())?;
        let mut r = Reader::new(fields);
        (r.bits(8)? == PREFIX).then_some(())?;
        let header = Header::read(&mut r)?;
        let (with_display, repeats) = (r.flag()?, r.flag()?);
        let mapping = if repeats {
            let id = r.ue()?;
            before.map(|before| &before.mapping).filter(|mapping| mapping.id == id)?.clone()
        } else {
            Mapping::read(&mut r, &header)?
        };
        let display = if with_display { Some(Display::read(&mut r, &header)?) } else { None };
        (r.left() < 8).then_some(())?;
        Some(Self { header, mapping, display })
    }

    /// The NAL unit, with its own mapping whether or not it repeated another's.
    pub fn write(&self) -> Vec<u8> {
        let mut w = Writer::with_capacity(512);
        w.bits(8, PREFIX);
        self.header.write(&mut w);
        w.flag(self.display.is_some());
        w.flag(false);
        self.mapping.write(&mut w, &self.header);
        if let Some(display) = &self.display {
            display.write(&mut w);
        }
        w.align();
        w.bits(32, crc(&w.bytes()[1..]));
        w.bits(8, END.into());
        let mut unit = Vec::with_capacity(w.bytes().len() + 16);
        unit.extend(nal::header(nal::RPU, 0));
        escape(w.bytes(), &mut unit);
        unit
    }

    /// Whether the enhancement layer adds nothing: a minimal one, which only carries the metadata.
    pub fn is_minimal(&self) -> bool {
        let one = 1i64 << self.header.denominator;
        self.mapping.residual.as_ref().is_some_and(|residual| {
            residual.iter().all(|r| *r == Residual { offset: 0, most: one, slope: 0, threshold: 0 })
        })
    }

    /// Becomes profile 8.1's, for a picture that has what the enhancement layer adds: the curves stay.
    pub fn become_81(&mut self) {
        self.header.el_is_smaller = false;
        self.header.no_residual = true;
        self.mapping.residual = None;
        if let Some(colors) = self.display.as_mut().and_then(|display| display.colors.as_mut()) {
            colors.become_81();
        }
    }

    /// Becomes profile 8.1's for the base layer alone. A minimal layer's curves hold for it. A full
    /// one's only make sense with what the layer adds, so the picture is taken as it is.
    pub fn become_81_alone(&mut self) {
        if self.header.no_residual {
            return;
        }
        if !self.is_minimal() {
            self.mapping.curves = [(); 3].map(|()| Curve::identity(&self.header));
        }
        self.become_81();
    }
}

/// MPEG-2's CRC-32, which RPUs end with.
fn crc(data: &[u8]) -> u32 {
    data.iter().fold(0xFFFF_FFFF, |crc, byte| {
        (0..8).fold(crc ^ (u32::from(*byte) << 24), |crc, _| {
            if crc & 0x8000_0000 != 0 { (crc << 1) ^ 0x04C1_1DB7 } else { crc << 1 }
        })
    })
}
