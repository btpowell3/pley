//! Dolby Vision profile 7 as discs have it, with metadata the `dolby_vision` crate generates.

use dolby_vision::rpu::ConversionMode;
use dolby_vision::rpu::dovi_rpu::DoviRpu;
use dolby_vision::rpu::extension_metadata::blocks::{ExtMetadataBlock, ExtMetadataBlockLevel1, ExtMetadataBlockLevel2};
use dolby_vision::rpu::generate::GenerateConfig;

use super::*;

/// A picture, and the units a dual-layer stream has for it.
pub type Dual = (Sample, Vec<Vec<u8>>);

/// Profile 7's metadata of picture `n`: with a full enhancement layer and curves for all of the
/// picture, or with an enhancement of nothing.
pub fn rpu(n: usize, full: bool) -> Vec<u8> {
    let level1 = ExtMetadataBlockLevel1 { min_pq: 0, max_pq: 2_000 + n as u16 % 2_000, avg_pq: 900 };
    let level2 = ExtMetadataBlockLevel2 { target_max_pq: 2_081, ..Default::default() };
    let config = GenerateConfig {
        default_metadata_blocks: vec![ExtMetadataBlock::Level1(level1), ExtMetadataBlock::Level2(level2)],
        ..Default::default()
    };
    let made = if full { DoviRpu::profile84_config(&config) } else { DoviRpu::profile81_config(&config) };
    let mut rpu = made.unwrap();
    rpu.convert_with_mode(ConversionMode::ToMel).unwrap();
    if full {
        let mapping = rpu.rpu_data_mapping.as_mut().unwrap();
        let nlq = mapping.nlq.as_mut().unwrap();
        nlq.nlq_offset = [512; 3];
        nlq.linear_deadzone_slope = [2_048; 3];
    }
    rpu.write_hevc_unspec62_nalu().unwrap()
}

/// A clip's pictures as a Blu-ray remux has them: each with its enhancement (one unit of its own
/// kind, or of another layer) and its metadata.
pub fn dual_layer(full: bool) -> Vec<Dual> {
    let samples = all(&mut *play("mkv-hdr10.mkv"));
    let pictures = samples.into_iter().filter(|s| s.track == 1).enumerate();
    let units = |(n, sample): (usize, Sample)| {
        let mut units: Vec<Vec<u8>> = nals(&sample.data).into_iter().map(<[u8]>::to_vec).collect();
        units.push([&[0x7E, 0x01][..], &vec![n as u8 | 1; 700]].concat());
        // The same slice again, of layer 1.
        units.push([&[0x02, 0x09][..], &[9; 50]].concat());
        units.push(rpu(n, full));
        (sample, units)
    };
    pictures.map(units).collect()
}

pub fn with_codes<'a>(units: impl IntoIterator<Item = &'a Vec<u8>>) -> Vec<u8> {
    units.into_iter().flat_map(|unit| [&[0, 0, 0, 1][..], unit].concat()).collect()
}

/// `dvcC`: profile 7, level 6, with metadata, enhancement and base layers.
pub const RECORD: [u8; 24] = {
    let mut record = [0; 24];
    (record[0], record[2], record[3], record[4]) = (1, 7 << 1, 6 << 3 | 0b111, 6 << 4);
    record
};

pub fn in_matroska(pictures: &[Dual]) -> Vec<u8> {
    let header = nals(&pictures[0].0.data).into_iter().filter(|unit| matches!(unit[0] >> 1, 32..=34));
    // `hvcC` with the parameter sets, each in an array of its own.
    let mut private =
        [&[1, 2, 0x20, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 30][..], &[0xF0, 0, 0xFC, 0xFD, 0xFA, 0xFA, 0, 0, 0x0F, 3]]
            .concat();
    for set in header {
        private.extend([0x80 | set[0] >> 1, 0, 1, (set.len() >> 8) as u8, set.len() as u8]);
        private.extend_from_slice(set);
    }
    let mapping = [element(0x41E7, b"dvcC"), element(0x41ED, &RECORD)].concat();
    let entry = vec![
        element(0x83, &[1]),
        element(0x86, b"V_MPEGH/ISO/HEVC"),
        element(0x63A2, &private),
        element(0xE0, &[element(0xB0, &[128]), element(0xBA, &[72])].concat()),
        element(0x41E4, &mapping),
    ];
    let blocks = pictures.iter().map(|(sample, units)| {
        let prefixed: Vec<u8> =
            units.iter().flat_map(|unit| [&(unit.len() as u32).to_be_bytes()[..], unit].concat()).collect();
        let time = (sample.pts / 10_000) as i16;
        element(0xA3, &block(1, time, if sample.keyframe { 0x80 } else { 0 }, &prefixed))
    });
    matroska(&[entry], &[(0, blocks.collect())])
}
