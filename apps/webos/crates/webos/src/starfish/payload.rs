//! What LG's pipeline is told, as the JSON it takes.

use pley_demux::{AudioCodec, AudioTrack, SECOND, Ticks, VideoCodec, VideoTrack};
use serde_json::{Value, json};

/// The most the pipeline holds of the picture before it takes no more, in bytes.
const MOST_VIDEO: u32 = 8 << 20;
const MOST_AUDIO: u32 = 2 << 20;

/// How the pipeline names the video codecs it is fed; none for one this player doesn't play.
fn video_name(codec: VideoCodec) -> Option<&'static str> {
    match codec {
        VideoCodec::Hevc => Some("H265"),
        VideoCodec::H264 => Some("H264"),
        _ => None,
    }
}

/// And the sounds it decodes, or sends on, itself.
fn audio_name(codec: AudioCodec) -> Option<&'static str> {
    match codec {
        AudioCodec::Ac3 => Some("AC3"),
        AudioCodec::Eac3 => Some("AC3 PLUS"),
        _ => None,
    }
}

/// Whether the pipeline takes `codec` beside the picture.
pub fn takes_sound(codec: AudioCodec) -> bool {
    audio_name(codec).is_some()
}

/// Whether the pipeline takes `codec` from this player.
pub fn takes_picture(codec: VideoCodec) -> bool {
    video_name(codec).is_some()
}

/// What a pipeline is opened for.
#[derive(Clone, Copy, Debug)]
pub struct Film<'a> {
    pub app_id: &'a str,
    /// The exported window the picture goes to.
    pub window: Option<&'a str>,
    pub video: &'a VideoTrack,
    /// The sound the pipeline plays itself; none when it goes another way, or there is none.
    pub sound: Option<&'a AudioTrack>,
    /// Say that it is Dolby Vision (always as profile 8: profile 7 is made into that).
    pub dolby_vision: bool,
    pub start: Ticks,
}

/// `Load`'s payload; none for a picture or a sound the pipeline isn't given by this player.
pub fn load(film: &Film<'_>) -> Option<String> {
    let video = film.video;
    let mut codec = json!({ "video": video_name(video.codec)? });
    let (rate, scale) = video.fps.unwrap_or((24_000, 1001));
    let mut contents = json!({
        "format": "RAW",
        "provider": "pley",
        "esInfo": {
            "pauseAtDecodeTime": true,
            // LG's spelling.
            "seperatedPTS": true,
            "ptsToDecode": ns(film.start),
            "videoWidth": video.width,
            "videoHeight": video.height,
            "videoFpsValue": rate,
            "videoFpsScale": scale,
        },
    });
    if film.dolby_vision {
        contents["DolbyHdrInfo"] = json!({ "encryptionType": "clear", "profileId": 8, "trackType": "single" });
    }
    if let Some(sound) = film.sound {
        codec["audio"] = json!(audio_name(sound.codec)?);
        if sound.codec == AudioCodec::Eac3 {
            // The objects of Atmos count as two channels more.
            let channels = sound.channels + if sound.atmos { 2 } else { 0 };
            contents["ac3PlusInfo"] =
                json!({ "channels": channels, "frequency": f64::from(sound.sample_rate) / 1000.0 });
            if sound.atmos {
                contents["immersive"] = json!("ATMOS");
            }
        }
    }
    contents["codec"] = codec;
    // The decoder is set aside for this size: one asked for more than it does at once is refused.
    let (width, height, fps) = match video.codec {
        VideoCodec::Hevc => (3840, 2160, 60),
        _ if video.width > 1920 || video.height > 1088 => (3840, 2160, 30),
        _ => (1920, 1088, 60),
    };
    let sounds = film.sound.is_some();
    let mut option = json!({
        "appId": film.app_id,
        "needAudio": sounds,
        "queryPosition": false,
        "lowDelayMode": false,
        "seekMode": "keep-rate",
        "useDroppedFrameEvent": true,
        "transmission": { "contentsType": "LIVE", "trickType": "client-side" },
        "adaptiveStreaming": {
            "audioOnly": false,
            "adaptiveResolution": true,
            "maxWidth": width,
            "maxHeight": height,
            "maxFrameRate": fps,
        },
        "externalStreamingInfo": {
            "contents": contents,
            "streamQualityInfo": true,
            "streamQualityInfoNonFlushable": true,
            "streamQualityInfoCorruptedFrame": true,
            "audioSync": sounds,
            "restartStreaming": false,
            "bufferingCtrInfo": {
                "preBufferByte": 0,
                "bufferMinLevel": 0,
                "bufferMaxLevel": 0,
                "qBufferLevelVideo": 0,
                "qBufferLevelAudio": 0,
                "srcBufferLevelVideo": { "minimum": 1, "maximum": MOST_VIDEO },
                "srcBufferLevelAudio": { "minimum": 1, "maximum": if sounds { MOST_AUDIO } else { 32_768 } },
            },
        },
    });
    if let Some(window) = film.window {
        option["windowId"] = json!(window);
    }
    let payload: Value = json!({ "args": [{ "mediaTransportType": "BUFFERSTREAM", "option": option }] });
    Some(payload.to_string())
}

/// `Feed`'s payload: `size` bytes at `address`, to show at `pts` ns.
pub fn feed(address: usize, size: usize, pts: u64, es: u8) -> String {
    format!(r#"{{"bufferAddr":"{address:#x}","bufferSize":{size},"pts":{pts},"esData":{es}}}"#)
}

/// The pipeline's time: ns, and never below 0.
pub fn ns(time: Ticks) -> u64 {
    const PER_TICK: u64 = (1_000_000_000 / SECOND) as u64;
    u64::try_from(time).unwrap_or(0) * PER_TICK
}

#[cfg(test)]
pub mod tests {
    use pley_demux::{Color, Dovi};

    use super::*;

    /// A film in 4K at 23.976 a second.
    pub fn picture() -> VideoTrack {
        VideoTrack {
            codec: VideoCodec::Hevc,
            width: 3840,
            height: 2160,
            par: (1, 1),
            fps: Some((24_000, 1001)),
            interlaced: false,
            bit_depth: 10,
            profile: Some(2),
            level: Some(153),
            color: Color::default(),
            hdr10: None,
            hdr10plus: false,
            dovi: Some(Dovi { profile: 7, level: 6, compatibility: 6, source_profile: 7 }),
            rotation: 0,
            header: Vec::new(),
        }
    }

    pub fn sound(codec: AudioCodec, atmos: bool) -> AudioTrack {
        AudioTrack {
            ordinal: 0,
            codec,
            sample_rate: 48_000,
            channels: 6,
            bits: 0,
            bitrate: None,
            atmos,
            language: None,
            title: None,
            default: true,
            header: Vec::new(),
        }
    }

    fn option(film: &Film<'_>) -> Value {
        let payload: Value = serde_json::from_str(&load(film).unwrap()).unwrap();
        assert_eq!(payload["args"][0]["mediaTransportType"], "BUFFERSTREAM");
        payload["args"][0]["option"].clone()
    }

    #[test]
    fn a_dolby_vision_film_whose_sound_goes_another_way() {
        let video = picture();
        let film = Film {
            app_id: "app.pley.tv",
            window: Some("_Window_Id_1"),
            video: &video,
            sound: None,
            dolby_vision: true,
            start: 90 * SECOND,
        };
        let option = option(&film);
        assert_eq!((&option["windowId"], &option["needAudio"]), (&json!("_Window_Id_1"), &json!(false)));
        let streaming = &option["externalStreamingInfo"];
        assert_eq!(streaming["audioSync"], false);
        let contents = &streaming["contents"];
        assert_eq!(contents["codec"], json!({ "video": "H265" }));
        assert_eq!(contents["DolbyHdrInfo"]["profileId"], 8);
        assert_eq!(contents["esInfo"]["ptsToDecode"], 90_000_000_000u64);
        assert_eq!(
            (&contents["esInfo"]["videoFpsValue"], &contents["esInfo"]["videoFpsScale"]),
            (&json!(24_000), &json!(1001))
        );
    }

    #[test]
    fn sound_the_pipeline_plays_is_named_as_it_names_it() {
        let video = picture();
        let film = |sound| Film { app_id: "a", window: None, video: &video, sound, dolby_vision: false, start: 0 };
        let eac3 = sound(AudioCodec::Eac3, true);
        let atmos = option(&film(Some(&eac3)));
        let contents = &atmos["externalStreamingInfo"]["contents"];
        assert_eq!(contents["codec"]["audio"], "AC3 PLUS");
        assert_eq!(contents["ac3PlusInfo"], json!({ "channels": 8, "frequency": 48.0 }));
        assert_eq!((&contents["immersive"], &atmos["needAudio"]), (&json!("ATMOS"), &json!(true)));
        assert!(contents.get("DolbyHdrInfo").is_none() && atmos.get("windowId").is_none());
        let ac3 = sound(AudioCodec::Ac3, false);
        let contents = option(&film(Some(&ac3)))["externalStreamingInfo"]["contents"].clone();
        assert_eq!(contents["codec"]["audio"], "AC3");
        assert!(contents.get("ac3PlusInfo").is_none());
        // It knows no TrueHD.
        let truehd = sound(AudioCodec::TrueHd, true);
        assert_eq!(load(&film(Some(&truehd))), None);
        let av1 = VideoTrack { codec: VideoCodec::Av1, ..picture() };
        assert_eq!(load(&Film { video: &av1, ..film(None) }), None);
    }

    #[test]
    fn a_unit_is_named_by_its_address() {
        let payload = feed(0x7f12_a000, 123_456, 1_001_000_000, 1);
        assert_eq!(payload, r#"{"bufferAddr":"0x7f12a000","bufferSize":123456,"pts":1001000000,"esData":1}"#);
        assert_eq!((ns(10), ns(-5)), (1000, 0));
    }
}
