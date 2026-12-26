//! The sound moved against the picture, for a receiver or a screen that lags (the Android app's
//! `AudioDelays`): positive is later. Steps of 50 ms, at most 5 s either way, for one title: the
//! next plays in sync. Offered where the engine can ([`PlayerEngine::set_audio_delay`]).
//!
//! [`PlayerEngine::set_audio_delay`]: pley_core::media::PlayerEngine::set_audio_delay

use crate::quality::shown_number;

/// One press of the row moves the sound this much.
pub const AUDIO_DELAY_STEP_MS: i32 = 50;
/// The sound moves at most this far either way.
pub const AUDIO_DELAY_MAX_MS: i32 = 5_000;
/// Dropped frames don't count for this long after the picture waited for a later sound.
pub const AUDIO_DELAY_QUIET_MS: i64 = 3_000;

/// `ms` to the nearest step, within 5 s.
pub fn clamp_audio_delay(ms: i64) -> i32 {
    let step = i64::from(AUDIO_DELAY_STEP_MS);
    let stepped = ms.saturating_add(step / 2).div_euclid(step).saturating_mul(step);
    stepped.clamp(-i64::from(AUDIO_DELAY_MAX_MS), i64::from(AUDIO_DELAY_MAX_MS)) as i32
}

/// The delay as its row shows it: "+0.25 s", "−1.5 s" (a true minus sign), "0 s"; "+0,25 s" in French.
pub fn audio_delay_label(ms: i32) -> String {
    let sign = match ms {
        1.. => "+",
        ..0 => "\u{2212}",
        0 => "",
    };
    format!("{sign}{} s", shown_number(f64::from(ms.unsigned_abs()) / 1000.0))
}

#[cfg(test)]
mod tests {
    use pley_i18n::{Language, with_language};

    use super::*;

    #[test]
    fn steps_of_50_ms_within_5_s() {
        assert_eq!([0, 24, 25, 74, -24, -26].map(clamp_audio_delay), [0, 0, 50, 50, 0, -50]);
        assert_eq!([5_000, 5_050, -9_000, i64::MAX, i64::MIN].map(clamp_audio_delay), [5000, 5000, -5000, 5000, -5000]);
    }

    #[test]
    fn labels_as_android_writes_them() {
        assert_eq!([0, 50, 250, 1_000, -1_500].map(audio_delay_label), ["0 s", "+0.05 s", "+0.25 s", "+1 s", "−1.5 s"]);
        with_language(Language::Fr, || assert_eq!(audio_delay_label(-250), "−0,25 s"));
    }
}
