//! What LG's pipeline says of itself, by the numbers its callback gives (webOS 5 and later).

use serde_json::Value;

const POSITION: i32 = 0x00;
const VIDEO_INFO: i32 = 0x04;
const ERROR_NUMBER: i32 = 0x12;
const ERROR_TEXT: i32 = 0x13;
const LOADED: i32 = 0x16;
const UNLOADED: i32 = 0x17;
const SEEK_DONE: i32 = 0x19;
const PLAYING: i32 = 0x1a;
const PAUSED: i32 = 0x1b;
const END: i32 = 0x1c;
const DROPPED: i32 = 0x30;
const SHOWN: i32 = 0x31;

/// The error of a decoder or a sound output that something else holds.
pub const NO_RESOURCES: i64 = 601;
/// The error of a decoder the TV gave to something else.
pub const TAKEN: i64 = 600;

/// What the pipeline says.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// Where it is, in ns of the streams' time: about five times a second.
    At(u64),
    Loaded,
    Unloaded,
    SeekDone,
    Playing,
    Paused,
    Ended,
    /// Pictures shown since the last time it said so.
    Shown(u32),
    Dropped(u32),
    Video(Picture),
    Failed {
        code: i64,
        text: String,
    },
}

/// The picture as the decoder says it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub fps: Option<f32>,
    /// `DolbyVision`, `HDR10`…
    pub hdr: Option<String>,
}

/// Whether an event of `kind` comes with a text: of others the pointer can lead to anything.
pub fn has_text(kind: i32) -> bool {
    matches!(kind, VIDEO_INFO | ERROR_NUMBER | ERROR_TEXT)
}

/// The event `kind`; none for what the player has no use for.
pub fn said(kind: i32, number: i64, text: Option<&str>) -> Option<Said> {
    let count = || u32::try_from(number).unwrap_or(0);
    Some(match kind {
        POSITION => Said::At(u64::try_from(number).ok()?),
        VIDEO_INFO => Said::Video(picture(text?)?),
        ERROR_NUMBER | ERROR_TEXT => {
            Said::Failed { code: number, text: text.unwrap_or_default().chars().take(200).collect() }
        }
        LOADED => Said::Loaded,
        UNLOADED => Said::Unloaded,
        SEEK_DONE => Said::SeekDone,
        PLAYING => Said::Playing,
        PAUSED => Said::Paused,
        END => Said::Ended,
        DROPPED => Said::Dropped(count()),
        SHOWN => Said::Shown(count()),
        _ => return None,
    })
}

fn picture(text: &str) -> Option<Picture> {
    let info: Value = serde_json::from_str(text).ok()?;
    // Some firmwares wrap it in an object named for the event.
    let info = info.get("videoInfo").or_else(|| info.get("video")).unwrap_or(&info);
    let number = |name: &str| info.get(name).and_then(Value::as_f64);
    let size = |name: &str| number(name).filter(|n| (1.0..=16384.0).contains(n)).map(|n| n as u32);
    Some(Picture {
        width: size("width")?,
        height: size("height")?,
        fps: number("frameRate").filter(|f| (1.0..=240.0).contains(f)).map(|f| f as f32),
        hdr: info.get("hdrType").and_then(Value::as_str).filter(|h| !h.is_empty()).map(str::to_string),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_events_that_matter_are_told_apart() {
        assert_eq!(said(0x00, 1_001_000_000, None), Some(Said::At(1_001_000_000)));
        assert_eq!(said(0x00, -1, None), None);
        assert_eq!(said(0x16, 0, None), Some(Said::Loaded));
        assert_eq!(said(0x31, 5, None), Some(Said::Shown(5)));
        assert_eq!(said(0x30, -5, None), Some(Said::Dropped(0)));
        assert_eq!(said(0x2c, 0, None), None);
        let refused = said(0x12, 601, Some("Resource Allocation Error"));
        assert_eq!(refused, Some(Said::Failed { code: NO_RESOURCES, text: "Resource Allocation Error".into() }));
    }

    #[test]
    fn only_some_events_have_a_text() {
        assert!(has_text(0x04) && has_text(0x12) && has_text(0x13));
        // webOS 10 gives a small struct of its own with this one.
        assert!(!has_text(0x2c) && !has_text(0x00));
    }

    #[test]
    fn the_picture_is_read_where_the_text_says_it() {
        let text = r#"{"context":"x","width":3840,"height":2160,"frameRate":23.976,"hdrType":"DolbyVision"}"#;
        let Some(Said::Video(p)) = said(0x04, 0, Some(text)) else { panic!("no picture") };
        assert_eq!((p.width, p.height, p.hdr.as_deref()), (3840, 2160, Some("DolbyVision")));
        let wrapped = said(0x04, 0, Some(r#"{"videoInfo":{"width":1920,"height":1080}}"#));
        assert!(matches!(wrapped, Some(Said::Video(p)) if p.width == 1920 && p.hdr.is_none()));
        assert_eq!(said(0x04, 0, Some("not JSON")), None);
        assert_eq!(said(0x04, 0, Some(r#"{"width":0,"height":0}"#)), None);
    }
}
