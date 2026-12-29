//! Dolby Vision: profile 7 made over as 8.1, with metadata the `dolby_vision` crate generates.

mod common;

use std::sync::Arc;

use common::dual::*;
use common::*;
use dolby_vision::rpu::dovi_rpu::DoviRpu;
use dolby_vision::rpu::extension_metadata::blocks::ExtMetadataBlock;
use pley_demux::*;

fn check(what: &str, demuxer: &mut dyn Demuxer, pictures: &[Dual], full: bool) {
    let info = demuxer.info().clone();
    let (id, video) = videos(&info)[0];
    assert_eq!(videos(&info).len(), 1, "{what}");
    assert_eq!(video.dovi, Some(Dovi { profile: 8, level: 6, compatibility: 1, source_profile: 7 }), "{what}");
    assert_eq!((video.color.transfer, video.bit_depth, video.hdr10.unwrap().max_cll), (16, 10, 1000), "{what}");
    let samples = all(demuxer);
    let samples = of(&samples, id);
    assert_eq!(samples.len(), pictures.len(), "{what}");
    for (n, (got, (base, _))) in samples.iter().zip(pictures).enumerate() {
        let units = nals(&got.data);
        let (made, rest) = units.split_last().unwrap();
        // The base layer is as it was.
        assert_eq!(rest, nals(&base.data), "{what}, {n}");
        assert_eq!(got.keyframe, base.keyframe);
        let mut made = DoviRpu::parse_unspec62_nalu(made).unwrap();
        assert_eq!((made.dovi_profile, made.el_type.take()), (8, None), "{what}, {n}");
        let mapping = made.rpu_data_mapping.as_ref().unwrap();
        assert!(mapping.nlq.is_none() && made.header.disable_residual_flag, "{what}, {n}, {full}");
        let data = made.vdr_dm_data.unwrap();
        let level1 = data.get_block(1).unwrap();
        assert!(matches!(level1, ExtMetadataBlock::Level1(l) if l.max_pq == 2_000 + n as u16), "{what}, {n}");
        assert!(data.get_block(2).is_some());
    }
}

fn open(data: Vec<u8>, options: Options) -> Box<dyn Demuxer> {
    open_with(&Arc::new(Server::with("a", data)), "a", Kind::File, options).unwrap()
}

#[test]
fn profile_7_in_matroska() {
    for full in [false, true] {
        let pictures = dual_layer(full);
        check("mkv", &mut *open(in_matroska(&pictures), Options::default()), &pictures, full);
    }
}

fn in_mpeg_ts(pictures: &[Dual]) -> Vec<u8> {
    let units: Vec<Unit> = pictures
        .iter()
        .enumerate()
        .map(|(n, (sample, units))| {
            let time = |t: Ticks| 126_000 + t * 9 / 1000;
            let dts = 126_000 + n as i64 * 3_754 - 7_508;
            Unit { pid: 0x100, times: Some((time(sample.pts), dts)), data: with_codes(units), part: None }
        })
        .collect();
    let about = [&[0x05, 4][..], b"HDMV", &[0xB0, 5], &RECORD[..5]].concat();
    mux(&[(0x24, 0x100, &about)], &units)
}

#[test]
fn profile_7_in_mpeg_ts() {
    let pictures = dual_layer(true);
    check("ts", &mut *open(in_mpeg_ts(&pictures), Options::default()), &pictures, true);
}

/// A segment's own table may not say it: the master playlist does.
#[test]
fn profile_7_said_by_a_playlist() {
    let pictures = dual_layer(false);
    let units: Vec<Unit> = pictures
        .iter()
        .enumerate()
        .map(|(n, (sample, units))| {
            let dts = 118_492 + n as i64 * 3_754;
            Unit {
                pid: 0x100,
                times: Some((126_000 + sample.pts * 9 / 1000, dts)),
                data: with_codes(units),
                part: None,
            }
        })
        .collect();
    let server = Arc::new(Server::with("0.ts", mux(&[(0x24, 0x100, &[])], &units)));
    server.put("index.m3u8", b"#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXTINF:3.0,\n0.ts\n#EXT-X-ENDLIST\n".to_vec());
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,CODECS=\"dvh1.07.06\",VIDEO-RANGE=PQ\nindex.m3u8\n";
    server.put("master.m3u8", master.into());
    let mut demuxer = open_with(&server, "master.m3u8", Kind::Hls, Options::default()).unwrap();
    check("hls", &mut *demuxer, &pictures, false);
}

/// Left alone when asked to be, and where there is nothing to make over.
#[test]
fn what_is_left_as_it_is() {
    let pictures = dual_layer(true);
    let options = Options { dovi7_to_81: false, ..Options::default() };
    let mut demuxer = open(in_matroska(&pictures), options);
    let dovi = videos(demuxer.info())[0].1.dovi;
    assert_eq!(dovi, Some(Dovi { profile: 7, level: 6, compatibility: 6, source_profile: 7 }));
    for (got, (_, units)) in all(&mut *demuxer).iter().zip(&pictures) {
        assert_eq!(got.data, with_codes(units));
    }
}

/// Metadata nobody can read is left out: its picture shows without.
#[test]
fn damaged_metadata_is_passed_over() {
    let mut pictures = dual_layer(true);
    for (n, (_, units)) in pictures.iter_mut().enumerate() {
        let metadata = units.last_mut().unwrap();
        match n % 5 {
            0 => metadata[30 + n] ^= 0x10,
            1 => metadata.truncate(20 + n),
            2 => metadata.iter_mut().skip(6).for_each(|b| *b = 0xFF),
            3 => metadata.extend(vec![1; 20_000]),
            _ => {}
        }
    }
    let samples = all(&mut *open(in_matroska(&pictures), Options::default()));
    assert_eq!(samples.len(), pictures.len());
    for (n, (got, (base, _))) in samples.iter().zip(&pictures).enumerate() {
        let units = nals(&got.data);
        let with = usize::from(n % 5 == 4);
        assert_eq!(units.len(), nals(&base.data).len() + with, "{n}");
        assert_eq!(units.iter().any(|unit| unit[0] >> 1 == 62), n % 5 == 4, "{n}");
    }
}

/// What making a picture's metadata over takes: `cargo test --release --test dovi -- --ignored
/// --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_it_costs() {
    for full in [false, true] {
        let mut pictures = Vec::new();
        while pictures.len() < 5_000 {
            let before = pictures.len();
            pictures.extend(dual_layer(full).into_iter().zip(0..).map(|((mut sample, mut units), n)| {
                sample.pts = 0;
                *units.last_mut().unwrap() = rpu(before + n, full);
                (sample, units)
            }));
        }
        let size = pictures[0].1.last().unwrap().len();
        let server = Arc::new(Server::with("a", in_matroska(&pictures)));
        let time = |to_81: bool| {
            let options = Options { dovi7_to_81: to_81, ..Options::default() };
            let mut demuxer = open_with(&server, "a", Kind::File, options).unwrap();
            let started = std::time::Instant::now();
            while demuxer.next().unwrap().is_some() {}
            started.elapsed()
        };
        let best = |to_81| (0..5).map(|_| time(to_81)).min().unwrap();
        let each = (best(true) - best(false)) / pictures.len() as u32;
        println!("full {full}: {size} bytes of metadata, {each:?} a picture");
    }
}
