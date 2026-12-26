//! Makes MPEG program streams that no encoder at hand writes.

/// The header of an MPEG-2 pack, which says nothing here but that it is one.
pub const PACK: [u8; 14] = [0, 0, 1, 0xBA, 0x44, 0, 4, 0, 4, 1, 1, 0x89, 0xC3, 0xF8];

/// A packet of the stream `code`. Without `sized` it doesn't say how long it is.
pub fn packet(code: u8, times: Option<(i64, i64)>, data: &[u8], sized: bool) -> Vec<u8> {
    let mut packet = [&super::pes(code, times)[..], data].concat();
    if sized {
        let length = u16::try_from(packet.len() - 6).unwrap();
        packet[4..6].copy_from_slice(&length.to_be_bytes());
    }
    packet
}

/// The table of a file's streams: each one's type, number and descriptors.
pub fn map(streams: &[(u8, u8, &[u8])]) -> Vec<u8> {
    let mut entries = Vec::new();
    for (kind, code, about) in streams {
        entries.extend([*kind, *code, 0, about.len() as u8]);
        entries.extend_from_slice(about);
    }
    let mut map = vec![0, 0, 1, 0xBC, 0, entries.len() as u8 + 10, 0xE0, 0xFF, 0, 0, 0, entries.len() as u8];
    map.extend_from_slice(&entries);
    let sum = super::crc32(&map).to_be_bytes();
    map.extend_from_slice(&sum);
    map
}

/// What a program stream is made of: packs' headers and packets.
pub fn taken_apart(mut data: &[u8]) -> Vec<&[u8]> {
    let mut units = Vec::new();
    while data.len() > 6 {
        assert!(data.starts_with(&[0, 0, 1]));
        let size = match data[3] {
            0xB9 => 4,
            0xBA if data[4] >> 6 == 1 => 14 + usize::from(data[13] & 7),
            0xBA => 12,
            _ => 6 + usize::from(u16::from_be_bytes([data[4], data[5]])),
        };
        let (unit, rest) = data.split_at(size);
        units.push(unit);
        data = rest;
    }
    units
}

/// Whether a unit is a packet of video or sound.
pub fn is_packet(unit: &[u8]) -> bool {
    matches!(unit[3], 0xBD | 0xC0..=0xEF)
}

/// Adds to every time in an MPEG-2 program stream, whose clock wraps after 33 bits.
pub fn shifted(data: &[u8], by: i64) -> Vec<u8> {
    let mut out = Vec::new();
    for unit in taken_apart(data) {
        let mut unit = unit.to_vec();
        if is_packet(&unit) {
            super::shift(&mut unit, by);
        }
        out.extend(unit);
    }
    out
}
