//! What the console plays, reported to the server (capabilities version 2): it then sends files as
//! they are wherever the console's decoders and the TV take them. From what Microsoft says each
//! console decodes, the decoders the system lists and the modes the TV takes. Pure: the
//! same facts give the same report.

use pley_base::Tier;
use pley_core::device::{CapsOverrides, CapsReport, OwnPlayer};
use pley_core::model::{ClientCaps, DeviceCaps, DisplayCaps, DolbyVisionDecoder, DynamicRange, HlsCaps, VideoDecoder};
use pley_i18n::t;

use crate::device::Console;
use crate::display::Modes;

/// What the demuxer opens, by the server's names.
const CONTAINERS: [&str; 17] = [
    "mkv", "webm", "mka", "mp4", "m4v", "mov", "m4a", "ts", "m2ts", "mpegts", "mp3", "aac", "flac", "ogg", "oga",
    "opus", "wav",
];
/// Those of them with a video the console is told is Dolby Vision.
const DOLBY_VISION_CONTAINERS: [&str; 7] = ["mkv", "mp4", "m4v", "mov", "ts", "m2ts", "mpegts"];

/// Subtitles the app draws itself: text as WebVTT from the server, pictures from their `.mks`.
const SUBTITLES: [&str; 8] =
    ["subrip", "ass", "ssa", "webvtt", "mov_text", "hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"];

/// Sounds every console decodes. PCM is handed over as it is.
const SOUNDS: [&str; 13] = [
    "aac",
    "mp3",
    "ac3",
    "eac3",
    "flac",
    "alac",
    "pcm_s16le",
    "pcm_s24le",
    "pcm_s32le",
    "pcm_f32le",
    "pcm_s16be",
    "pcm_s24be",
    "pcm_bluray",
];

const HD: (i64, i64) = (1920, 1080);
const UHD: (i64, i64) = (4096, 2160);

/// What the report is made of.
#[derive(Clone, Debug)]
pub struct Facts {
    pub console: Console,
    pub model: String,
    /// `Xbox OS 10.0.26100.4061`.
    pub system: String,
    pub tier: Tier,
    pub modes: Modes,
    /// The window's pixels, where the display doesn't say its own.
    pub screen: (u32, u32),
    /// The decoders the system has beyond those of every console, by ffprobe's names.
    pub decoders: Vec<&'static str>,
}

/// The report for these facts and settings, with Diagnostics' lines.
pub fn xbox_caps(f: &Facts, o: &CapsOverrides) -> CapsReport {
    let has = |codec: &str| f.decoders.contains(&codec);
    let first = f.console == Console::One;
    // No level is given: encoders write what they like, and a decoder minds the size and the rate.
    let mut video = vec![decoder("h264", Some(&["Constrained Baseline", "Baseline", "Main", "High"]), HD, 8)];
    // The first console has HEVC in software alone, too slow for much of what there is.
    if !first {
        video.push(decoder("hevc", Some(&["Main", "Main 10"]), UHD, 10));
    }
    if has("vp9") && matches!(f.console, Console::OneX | Console::SeriesS | Console::SeriesX | Console::Other) {
        video.push(decoder("vp9", Some(&["Profile 0", "Profile 2"]), UHD, 10));
    }
    // No console of these decodes AV1 by itself: a newer one may.
    if has("av1") && f.console == Console::Other {
        video.push(decoder("av1", Some(&["Main"]), UHD, 10));
    }
    for codec in ["mpeg2video", "mpeg4", "vc1", "wmv3"] {
        if has(codec) {
            video.push(decoder(codec, None, HD, 8));
        }
    }

    // HDR10+ has no way out of an Xbox: it shows as HDR10. HLG isn't among the console's modes.
    let mut hdr_types = Vec::new();
    if !first && f.modes.all.iter().any(|m| m.hdr10) {
        hdr_types.push(DynamicRange::Hdr10);
    }
    let dolby_vision = !first && !o.without_dolby_vision && f.modes.all.iter().any(|m| m.dolby_vision);
    let mut dolby_vision_profiles = Vec::new();
    if dolby_vision {
        hdr_types.push(DynamicRange::DolbyVision);
        // The demuxer makes 7, a Blu-ray's, into 8.
        dolby_vision_profiles.extend([5, 7, 8].map(|profile| DolbyVisionDecoder { profile, max_level: None }));
    }

    let mut audio_decode = strings(&SOUNDS);
    audio_decode.extend(["mp2", "opus", "vorbis"].into_iter().filter(|c| has(c)).map(str::to_owned));
    let sent = [("truehd", o.truehd()), ("dts", o.dts())];
    let audio_passthrough: Vec<String> = sent.iter().filter(|(_, on)| *on).map(|(c, _)| c.to_string()).collect();

    let largest = f.modes.all.iter().map(|m| (m.width, m.height)).max_by_key(|(w, h)| u64::from(*w) * u64::from(*h));
    let (width, height) = largest.unwrap_or(f.screen);
    let mut refresh_rates: Vec<f64> = Vec::new();
    for mode in &f.modes.all {
        let hz = (mode.hz * 1000.0).round() / 1000.0;
        if !refresh_rates.contains(&hz) {
            refresh_rates.push(hz);
        }
    }
    refresh_rates.sort_by(f64::total_cmp);
    if refresh_rates.is_empty() {
        refresh_rates.push(60.0);
    }

    let mut video_codecs: Vec<String> = Vec::new();
    for d in &video {
        if !video_codecs.contains(&d.codec) {
            video_codecs.push(d.codec.clone());
        }
    }
    let caps = ClientCaps {
        containers: strings(&CONTAINERS),
        video_codecs,
        audio_codecs: audio_decode.iter().chain(&audio_passthrough).cloned().collect(),
        hdr: hdr_types.contains(&DynamicRange::Hdr10),
        dolby_vision,
        caps_version: Some(2),
        video,
        hdr_types,
        dolby_vision_profiles,
        dolby_vision_hdr10plus: false,
        audio_decode,
        audio_passthrough,
        // Not E-AC-3: FFmpeg's was reported to play without sound on a console.
        audio_convert: Some(strings(&["ac3", "aac"])),
        // Whatever the output takes: the console mixes down what is more.
        audio_channels: 8,
        subtitle_codecs: strings(&SUBTITLES),
        audio_track_switching: true,
        picture_subtitles_sideload: true,
        // One size per stream (no `variants`): the player opens the next one beside it.
        hls: HlsCaps { master_playlist: true, segments: strings(&["ts", "fmp4"]), variants: None },
        display: Some(DisplayCaps { width: width.into(), height: height.into(), refresh_rates }),
        device: Some(DeviceCaps {
            form: "tv".into(),
            tier: Some(f.tier.as_str().into()),
            fire_tv: false,
            model: Some(f.model.clone()),
        }),
    };
    let lines = lines(f, &caps);
    CapsReport { caps, lines, dv_containers: strings(&DOLBY_VISION_CONTAINERS), own_player: OwnPlayer::default() }
}

fn decoder(codec: &str, profiles: Option<&[&str]>, (width, height): (i64, i64), depth: i64) -> VideoDecoder {
    VideoDecoder {
        codec: codec.into(),
        hardware: true,
        profiles: profiles.map(strings),
        max_width: Some(width),
        max_height: Some(height),
        max_fps: Some(60.0),
        max_bit_depth: Some(depth),
        max_level: None,
    }
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn lines(f: &Facts, caps: &ClientCaps) -> Vec<String> {
    let display = caps.display.clone().unwrap_or_default();
    let rates: Vec<String> = display.refresh_rates.iter().map(|hz| format!("{hz}")).collect();
    let panel = format!("{}×{} · {} Hz", display.width, display.height, rates.join(", "));
    let hdr = caps.hdr_types.iter().map(|t| if *t == DynamicRange::Hdr10 { "HDR10" } else { "Dolby Vision" });
    let hdr = hdr.collect::<Vec<_>>().join(", ");
    let video = caps.video.iter().map(|d| {
        let number = |n: Option<i64>| n.unwrap_or(0);
        format!("{} {}×{}@{}", d.codec, number(d.max_width), number(d.max_height), d.max_fps.unwrap_or(0.0))
    });
    let video = video.collect::<Vec<_>>().join(", ");
    let mut out = vec![
        t!("diagnostics.lines.tv", model = f.model),
        f.system.clone(),
        t!("diagnostics.lines.panel", panel = panel),
        t!("diagnostics.lines.hdr", formats = if hdr.is_empty() { t!("diagnostics.lines.none") } else { &hdr }),
    ];
    if caps.dolby_vision {
        let profiles: Vec<String> = caps.dolby_vision_profiles.iter().map(|p| p.profile.to_string()).collect();
        out.push(t!(
            "diagnostics.lines.dolbyVision",
            profiles = profiles.join(", "),
            containers = DOLBY_VISION_CONTAINERS.join(", ").to_uppercase()
        ));
    }
    out.push(t!("diagnostics.lines.video", decoders = video));
    out.push(t!("diagnostics.lines.audioDecoded", formats = caps.audio_decode.join(", ")));
    let sent = caps.audio_passthrough.join(", ");
    out.push(t!(
        "diagnostics.lines.sent",
        formats = if sent.is_empty() { t!("diagnostics.lines.nothing") } else { &sent }
    ));
    out.push(t!("diagnostics.lines.streams", segments = caps.hls.segments.join(", ")));
    out
}

#[cfg(test)]
mod tests {
    use pley_core::store::{PassthroughChoice, PassthroughFormat};

    use super::*;
    use crate::display::Mode;

    fn mode(width: u32, height: u32, hz: f64, hdr10: bool, dolby_vision: bool) -> Mode {
        Mode { width, height, hz, bits_per_pixel: 30, bt2020: hdr10, hdr10, dolby_vision }
    }

    /// A console on a TV that shows Dolby Vision, with every decoder the system may have.
    fn on(console: Console) -> Facts {
        let all = vec![
            mode(1920, 1080, 60.0, false, false),
            mode(3840, 2160, 59.940_06, true, true),
            mode(3840, 2160, 23.976_02, true, true),
        ];
        Facts {
            console,
            model: "Xbox".into(),
            system: "Xbox OS 10.0".into(),
            tier: Tier::High,
            modes: Modes { now: all.first().copied(), all },
            screen: (1920, 1080),
            decoders: vec!["vp9", "av1", "mpeg2video", "mpeg4", "vc1", "wmv3", "mp2", "opus", "vorbis"],
        }
    }

    fn caps(f: &Facts) -> ClientCaps {
        xbox_caps(f, &CapsOverrides::default()).caps
    }

    fn most(caps: &ClientCaps, codec: &str) -> Option<(i64, i64)> {
        caps.video.iter().find(|d| d.codec == codec).map(|d| (d.max_width.unwrap(), d.max_bit_depth.unwrap()))
    }

    #[test]
    fn each_console_says_what_it_decodes() {
        use Console::*;
        for console in [One, OneS, OneX, SeriesS, SeriesX, Other] {
            let caps = caps(&on(console));
            assert_eq!(most(&caps, "h264"), Some((1920, 8)), "{console:?}");
            assert_eq!(most(&caps, "hevc"), (console != One).then_some((4096, 10)), "{console:?}");
            assert_eq!(most(&caps, "vp9"), (!matches!(console, One | OneS)).then_some((4096, 10)), "{console:?}");
            assert_eq!(most(&caps, "av1").is_some(), console == Other, "{console:?}");
            assert_eq!(caps.hdr_types.is_empty(), console == One, "{console:?}");
            assert!(caps.video.iter().all(|d| d.max_fps == Some(60.0) && d.hardware));
        }
    }

    #[test]
    fn a_decoder_the_system_lacks_isnt_claimed() {
        let bare = caps(&Facts { decoders: Vec::new(), ..on(Console::SeriesX) });
        assert_eq!(bare.video_codecs, ["h264", "hevc"]);
        assert!(!bare.plays_audio("opus") && bare.plays_audio("flac"));
        assert!(caps(&on(Console::SeriesX)).plays_audio("opus"));
    }

    #[test]
    fn hdr_is_what_the_tv_shows() {
        let mut f = on(Console::SeriesS);
        let all = caps(&f);
        assert_eq!(all.hdr_types, [DynamicRange::Hdr10, DynamicRange::DolbyVision]);
        assert_eq!(all.dolby_vision_profiles.iter().map(|p| p.profile).collect::<Vec<_>>(), [5, 7, 8]);
        let off = CapsOverrides { without_dolby_vision: true, ..CapsOverrides::default() };
        let off = xbox_caps(&f, &off).caps;
        assert!(off.hdr_types == [DynamicRange::Hdr10] && off.dolby_vision_profiles.is_empty() && !off.dolby_vision);
        f.modes.all.iter_mut().for_each(|m| m.dolby_vision = false);
        assert_eq!(caps(&f).hdr_types, [DynamicRange::Hdr10]);
        f.modes.all.iter_mut().for_each(|m| m.hdr10 = false);
        assert!(caps(&f).hdr_types.is_empty() && !caps(&f).hdr);
    }

    #[test]
    fn truehd_and_dts_go_to_a_receiver_only_when_settings_ask() {
        let f = on(Console::SeriesX);
        assert!(caps(&f).audio_passthrough.is_empty() && !caps(&f).plays_audio("dts"));
        let mut o = CapsOverrides::default();
        o.passthrough.set(PassthroughFormat::Dts, PassthroughChoice::On);
        let asked = xbox_caps(&f, &o).caps;
        assert_eq!(asked.audio_passthrough, ["dts"]);
        assert!(asked.plays_audio("dts") && !asked.plays_audio("truehd"));
    }

    #[test]
    fn e_ac_3_plays_as_it_is_but_sound_is_not_converted_to_it() {
        let caps = caps(&on(Console::SeriesX));
        assert!(caps.audio_decode.contains(&"eac3".to_owned()));
        assert_eq!(caps.audio_convert, Some(strings(&["ac3", "aac"])));
    }

    #[test]
    fn the_display_is_the_tvs_or_the_window() {
        let display = caps(&on(Console::OneX)).display.unwrap();
        assert_eq!((display.width, display.height), (3840, 2160));
        assert_eq!(display.refresh_rates, [23.976, 59.94, 60.0]);
        let window = caps(&Facts { modes: Modes::default(), ..on(Console::Other) }).display.unwrap();
        assert_eq!((window.width, window.height, window.refresh_rates), (1920, 1080, vec![60.0]));
    }

    #[test]
    fn diagnostics_say_what_the_report_says() {
        let report = xbox_caps(&on(Console::SeriesX), &CapsOverrides::default());
        assert_eq!(report.lines[2..4], ["Panel: 3840×2160 · 23.976, 59.94, 60 Hz", "HDR: HDR10, Dolby Vision"]);
        assert_eq!(report.lines[4], "Dolby Vision: profiles 5, 7, 8, from MKV, MP4, M4V, MOV, TS, M2TS, MPEGTS");
        assert!(report.lines[5].starts_with("Video: h264 1920×1080@60, hevc 4096×2160@60, vp9 "));
        assert_eq!(report.lines[7], "Sent to the receiver: nothing");
    }
}
