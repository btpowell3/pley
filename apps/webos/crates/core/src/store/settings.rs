//! The device's settings, each with its default (the Android TV app's
//! Settings): stored only when they
//! differ from the default, so a new default reaches everyone who never
//! changed it; read one by one, so a value this version doesn't know falls
//! back to the default without losing the others.
//!
//! The profile's track defaults are the server's (`PUT /api/me/track-defaults`),
//! not settings of the TV.

use std::collections::BTreeMap;
use std::io;

use pley_base::{Product, product};
use pley_i18n::{DateFormat, TimeFormat};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use super::{Store, keys};
use crate::model::{QUALITY_PRESETS, QualityPreset, quality_preset};

/// Text subtitles' size, a share of the video's height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleSize {
    Small,
    #[default]
    Normal,
    Large,
    Huge,
}

impl SubtitleSize {
    /// In Settings' order.
    pub const ALL: [SubtitleSize; 4] =
        [SubtitleSize::Small, SubtitleSize::Normal, SubtitleSize::Large, SubtitleSize::Huge];

    /// The text's size as a share of the video's height: 3.8, 4.8, 6 and 7.6 %.
    pub fn fraction(self) -> f32 {
        match self {
            SubtitleSize::Small => 0.038,
            SubtitleSize::Normal => 0.048,
            SubtitleSize::Large => 0.06,
            SubtitleSize::Huge => 0.076,
        }
    }

    /// The name Settings shows.
    pub fn label(self) -> &'static str {
        match self {
            SubtitleSize::Small => pley_i18n::t!("settings.display.sizes.small"),
            SubtitleSize::Normal => pley_i18n::t!("settings.display.sizes.normal"),
            SubtitleSize::Large => pley_i18n::t!("settings.display.sizes.large"),
            SubtitleSize::Huge => pley_i18n::t!("settings.display.sizes.huge"),
        }
    }
}

/// What text subtitles are drawn on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleBackground {
    /// An outline around the letters.
    #[default]
    None,
    DarkBox,
}

impl SubtitleBackground {
    /// In Settings' order.
    pub const ALL: [SubtitleBackground; 2] = [SubtitleBackground::None, SubtitleBackground::DarkBox];

    /// The name Settings shows.
    pub fn label(self) -> &'static str {
        match self {
            SubtitleBackground::None => pley_i18n::t!("settings.display.backgrounds.none"),
            SubtitleBackground::DarkBox => pley_i18n::t!("settings.display.backgrounds.darkBox"),
        }
    }
}

/// The face text subtitles are drawn in (bold).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleFont {
    #[default]
    Sans,
    Serif,
    Monospace,
    /// Offered only where the TV has a casual face.
    Casual,
}

impl SubtitleFont {
    /// In Settings' order.
    pub const ALL: [SubtitleFont; 4] =
        [SubtitleFont::Sans, SubtitleFont::Serif, SubtitleFont::Monospace, SubtitleFont::Casual];

    /// The name Settings shows.
    pub fn label(self) -> &'static str {
        match self {
            SubtitleFont::Sans => pley_i18n::t!("settings.display.fonts.sans"),
            SubtitleFont::Serif => pley_i18n::t!("settings.display.fonts.serif"),
            SubtitleFont::Monospace => pley_i18n::t!("settings.display.fonts.monospace"),
            SubtitleFont::Casual => pley_i18n::t!("settings.display.fonts.casual"),
        }
    }
}

/// How far text subtitles sit above the bottom.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitlePosition {
    #[default]
    Bottom,
    Raised,
    Higher,
    Highest,
}

impl SubtitlePosition {
    /// In Settings' order.
    pub const ALL: [SubtitlePosition; 4] =
        [SubtitlePosition::Bottom, SubtitlePosition::Raised, SubtitlePosition::Higher, SubtitlePosition::Highest];

    /// The raise as a share of the video's height: 0, 5, 10 and 15 %.
    pub fn raise(self) -> f32 {
        match self {
            SubtitlePosition::Bottom => 0.0,
            SubtitlePosition::Raised => 0.05,
            SubtitlePosition::Higher => 0.10,
            SubtitlePosition::Highest => 0.15,
        }
    }

    /// The name Settings shows.
    pub fn label(self) -> &'static str {
        match self {
            SubtitlePosition::Bottom => pley_i18n::t!("settings.display.positions.bottom"),
            SubtitlePosition::Raised => pley_i18n::t!("settings.display.positions.raised"),
            SubtitlePosition::Higher => pley_i18n::t!("settings.display.positions.higher"),
            SubtitlePosition::Highest => pley_i18n::t!("settings.display.positions.highest"),
        }
    }
}

/// A surround format that can be sent as it is to a TV or receiver.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PassthroughFormat {
    Ac3,
    Eac3,
    /// Dolby Atmos in E-AC-3.
    Eac3Joc,
    TrueHd,
    Dts,
    /// DTS-HD and DTS:X.
    DtsHd,
}

impl PassthroughFormat {
    /// In the Audio settings' order.
    pub const ALL: [PassthroughFormat; 6] = [
        PassthroughFormat::Ac3,
        PassthroughFormat::Eac3,
        PassthroughFormat::Eac3Joc,
        PassthroughFormat::TrueHd,
        PassthroughFormat::Dts,
        PassthroughFormat::DtsHd,
    ];

    /// The name the capability report uses.
    pub fn codec(self) -> &'static str {
        match self {
            PassthroughFormat::Ac3 => "ac3",
            PassthroughFormat::Eac3 => "eac3",
            PassthroughFormat::Eac3Joc => "eac3-joc",
            PassthroughFormat::TrueHd => "truehd",
            PassthroughFormat::Dts => "dts",
            PassthroughFormat::DtsHd => "dts-hd",
        }
    }

    /// The name Settings shows.
    pub fn label(self) -> &'static str {
        match self {
            PassthroughFormat::Ac3 => "Dolby Digital",
            PassthroughFormat::Eac3 => "Dolby Digital Plus",
            PassthroughFormat::Eac3Joc => "Dolby Atmos",
            PassthroughFormat::TrueHd => "Dolby TrueHD",
            PassthroughFormat::Dts => "DTS",
            PassthroughFormat::DtsHd => "DTS-HD and DTS:X",
        }
    }
}

/// Whether a format is sent as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PassthroughChoice {
    /// As the TV or receiver says it plays.
    #[default]
    Auto,
    /// Always pass it through.
    On,
    /// Never: Pley converts it.
    Off,
}

impl PassthroughChoice {
    /// In Settings' order.
    pub const ALL: [PassthroughChoice; 3] = [PassthroughChoice::Auto, PassthroughChoice::On, PassthroughChoice::Off];
}

/// The passthrough choice of every format.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct PassthroughChoices {
    pub ac3: PassthroughChoice,
    pub eac3: PassthroughChoice,
    pub eac3_joc: PassthroughChoice,
    pub truehd: PassthroughChoice,
    pub dts: PassthroughChoice,
    pub dts_hd: PassthroughChoice,
}

impl PassthroughChoices {
    /// The choice for `f`.
    pub fn get(&self, f: PassthroughFormat) -> PassthroughChoice {
        match f {
            PassthroughFormat::Ac3 => self.ac3,
            PassthroughFormat::Eac3 => self.eac3,
            PassthroughFormat::Eac3Joc => self.eac3_joc,
            PassthroughFormat::TrueHd => self.truehd,
            PassthroughFormat::Dts => self.dts,
            PassthroughFormat::DtsHd => self.dts_hd,
        }
    }

    /// Sets the choice for `f`.
    pub fn set(&mut self, f: PassthroughFormat, choice: PassthroughChoice) {
        let slot = match f {
            PassthroughFormat::Ac3 => &mut self.ac3,
            PassthroughFormat::Eac3 => &mut self.eac3,
            PassthroughFormat::Eac3Joc => &mut self.eac3_joc,
            PassthroughFormat::TrueHd => &mut self.truehd,
            PassthroughFormat::Dts => &mut self.dts,
            PassthroughFormat::DtsHd => &mut self.dts_hd,
        };
        *slot = choice;
    }
}

/// When the display follows a video's frame rate, where the device can switch it
/// ([`crate::Device::matches_frame_rate`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameRateMatching {
    /// For videos of 10 minutes or more: a trailer or a clip isn't worth the screen going blank
    /// while the TV switches.
    #[default]
    Auto,
    Always,
    Off,
}

impl FrameRateMatching {
    /// In Settings' order.
    pub const ALL: [FrameRateMatching; 3] =
        [FrameRateMatching::Auto, FrameRateMatching::Always, FrameRateMatching::Off];

    /// The shortest video Auto switches for.
    pub const AUTO_FROM_MS: u64 = 10 * 60 * 1000;

    /// Whether the display follows a video this long; one whose length isn't known counts as
    /// short.
    pub fn follows(self, duration_ms: Option<u64>) -> bool {
        match self {
            FrameRateMatching::Auto => duration_ms.is_some_and(|d| d >= FrameRateMatching::AUTO_FROM_MS),
            FrameRateMatching::Always => true,
            FrameRateMatching::Off => false,
        }
    }

    /// The name Settings shows.
    pub fn label(self) -> &'static str {
        match self {
            FrameRateMatching::Auto => pley_i18n::t!("settings.playback.refresh.auto"),
            FrameRateMatching::Always => pley_i18n::t!("settings.playback.refresh.always"),
            FrameRateMatching::Off => pley_i18n::t!("settings.playback.refresh.off"),
        }
    }
}

/// What Home shows above its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeBanner {
    /// The title to go on with, and it stays: what Pley for LG TV has always shown.
    Resume,
    /// New titles, My List's and top rated ones, turning by themselves.
    Featured,
    /// Home opens on its rows.
    Off,
}

impl HomeBanner {
    /// In Settings' order.
    pub const ALL: [HomeBanner; 3] = [HomeBanner::Resume, HomeBanner::Featured, HomeBanner::Off];

    /// The name Settings shows.
    pub fn label(self) -> &'static str {
        match self {
            HomeBanner::Resume => pley_i18n::t!("settings.display.banner.resume"),
            HomeBanner::Featured => pley_i18n::t!("settings.display.banner.featured"),
            HomeBanner::Off => pley_i18n::t!("settings.display.banner.off"),
        }
    }
}

impl Default for HomeBanner {
    /// An LG TV keeps the banner it has always had; elsewhere there is none until it is turned
    /// on, as on Android TV.
    fn default() -> HomeBanner {
        match product() {
            Product::Lg => HomeBanner::Resume,
            Product::Xbox => HomeBanner::Off,
        }
    }
}

/// A theme and an accent, by their ids in `packages/themes/themes.json`; no accent for the theme's
/// own. Midnight in its own accent by default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemePick {
    pub theme: String,
    #[serde(default)]
    pub accent: Option<String>,
}

impl Default for ThemePick {
    fn default() -> ThemePick {
        ThemePick { theme: "midnight".into(), accent: None }
    }
}

/// The TV's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// The id of the quality the player starts at: `original`, `auto` or a
    /// preset (`30m` … `2m`). Automatic by default.
    pub quality: String,
    /// Up Next plays the next episode after a 10 second countdown.
    pub autoplay_next: bool,
    /// The readout of how a video plays, over it.
    pub playback_details: bool,
    /// Which surround formats are sent as they are; feeds the capability report.
    pub passthrough: PassthroughChoices,
    /// Dolby Vision plays as HDR10 where the device lets one choose
    /// ([`crate::Device::dolby_vision_choice`]); feeds the capability report.
    pub without_dolby_vision: bool,
    /// The app plays Dolby Vision FEL and TrueHD itself, an experiment, where the device can
    /// ([`crate::Device::own_player_choice`]); feeds the capability report.
    pub own_player: bool,
    pub match_frame_rate: FrameRateMatching,
    pub subtitle_size: SubtitleSize,
    pub subtitle_background: SubtitleBackground,
    pub subtitle_font: SubtitleFont,
    pub subtitle_position: SubtitlePosition,
    pub home_banner: HomeBanner,
    /// No zooming, sliding or fading: things change in place.
    pub reduce_motion: bool,
    /// The box that counts frames, at the top while something moves.
    pub show_frame_rate: bool,
    /// How dates are written, apart from the language: Automatic until one is picked.
    #[serde(with = "date_format_id")]
    pub date_format: DateFormat,
    /// A 24- or 12-hour clock, apart from the TV's: Automatic (the TV's) until one is picked.
    #[serde(with = "time_format_id")]
    pub time_format: TimeFormat,
    /// Each profile's theme and accent on this TV (docs/THEMES.md), by server and profile id
    /// (profile ids are a server's own). A profile with none shows Midnight in its own accent, as
    /// the pages outside a profile do. The profile signed in is known from the saved sign-in
    /// before the first frame, so nothing else is kept for a start.
    pub themes: BTreeMap<String, BTreeMap<i64, ThemePick>>,
    /// "Always start as": the profile that skips "Who's watching?", by server
    /// (profile ids are a server's own).
    pub always_start_as: BTreeMap<String, i64>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            quality: "auto".into(),
            autoplay_next: true,
            playback_details: false,
            passthrough: PassthroughChoices::default(),
            without_dolby_vision: false,
            own_player: false,
            match_frame_rate: FrameRateMatching::Auto,
            subtitle_size: SubtitleSize::Normal,
            subtitle_background: SubtitleBackground::None,
            subtitle_font: SubtitleFont::Sans,
            subtitle_position: SubtitlePosition::Bottom,
            home_banner: HomeBanner::default(),
            reduce_motion: false,
            show_frame_rate: false,
            date_format: DateFormat::Auto,
            time_format: TimeFormat::Auto,
            themes: BTreeMap::new(),
            always_start_as: BTreeMap::new(),
        }
    }
}

/// The date format kept by its id (`dmy-dots`), as every app names it; Automatic for one this
/// version doesn't know.
mod date_format_id {
    use super::*;

    pub fn serialize<S: Serializer>(f: &DateFormat, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(f.id())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<DateFormat, D::Error> {
        Ok(DateFormat::from_id(&String::deserialize(d)?).unwrap_or_default())
    }
}

/// The time format kept by its id (`24`, `12`); Automatic for one this version doesn't know.
mod time_format_id {
    use super::*;

    pub fn serialize<S: Serializer>(f: &TimeFormat, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(f.id())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<TimeFormat, D::Error> {
        Ok(TimeFormat::from_id(&String::deserialize(d)?).unwrap_or_default())
    }
}

fn field<T: DeserializeOwned>(map: &Map<String, Value>, key: &str, into: &mut T) {
    if let Some(v) = map.get(key)
        && let Ok(x) = serde_json::from_value(v.clone())
    {
        *into = x;
    }
}

impl Settings {
    /// The settings kept in `store`, over the defaults.
    pub fn load(store: &Store) -> Settings {
        store.get::<Value>(keys::SETTINGS).map(|v| Settings::from_json(&v)).unwrap_or_default()
    }

    /// Keeps the settings that differ from their defaults.
    pub fn save(&self, store: &Store) -> io::Result<()> {
        store.set(keys::SETTINGS, &self.to_json())
    }

    /// Settings read field by field over the defaults: a field of another
    /// shape, or a quality this version doesn't offer, keeps its default.
    pub fn from_json(v: &Value) -> Settings {
        let mut s = Settings::default();
        let Some(map) = v.as_object() else { return s };
        field(map, "quality", &mut s.quality);
        if quality_preset(&s.quality).is_none() {
            s.quality = Settings::default().quality;
        }
        field(map, "autoplay_next", &mut s.autoplay_next);
        field(map, "playback_details", &mut s.playback_details);
        if let Some(p) = map.get("passthrough").and_then(Value::as_object) {
            for (key, slot) in [
                ("ac3", &mut s.passthrough.ac3),
                ("eac3", &mut s.passthrough.eac3),
                ("eac3_joc", &mut s.passthrough.eac3_joc),
                ("truehd", &mut s.passthrough.truehd),
                ("dts", &mut s.passthrough.dts),
                ("dts_hd", &mut s.passthrough.dts_hd),
            ] {
                field(p, key, slot);
            }
        }
        field(map, "without_dolby_vision", &mut s.without_dolby_vision);
        field(map, "own_player", &mut s.own_player);
        field(map, "match_frame_rate", &mut s.match_frame_rate);
        field(map, "subtitle_size", &mut s.subtitle_size);
        field(map, "subtitle_background", &mut s.subtitle_background);
        field(map, "subtitle_font", &mut s.subtitle_font);
        field(map, "subtitle_position", &mut s.subtitle_position);
        field(map, "home_banner", &mut s.home_banner);
        field(map, "reduce_motion", &mut s.reduce_motion);
        field(map, "show_frame_rate", &mut s.show_frame_rate);
        if let Some(f) = map.get("date_format").and_then(Value::as_str).and_then(DateFormat::from_id) {
            s.date_format = f;
        }
        if let Some(f) = map.get("time_format").and_then(Value::as_str).and_then(TimeFormat::from_id) {
            s.time_format = f;
        }
        field(map, "themes", &mut s.themes);
        field(map, "always_start_as", &mut s.always_start_as);
        s
    }

    /// The settings that differ from their defaults, as kept.
    pub fn to_json(&self) -> Value {
        let (Ok(Value::Object(mut mine)), Ok(Value::Object(defaults))) =
            (serde_json::to_value(self), serde_json::to_value(Settings::default()))
        else {
            return Value::Object(Map::new());
        };
        if let (Some(Value::Object(p)), Some(Value::Object(d))) =
            (mine.get_mut("passthrough"), defaults.get("passthrough"))
        {
            p.retain(|k, v| d.get(k) != Some(v));
        }
        mine.retain(|k, v| match v {
            Value::Object(o) if o.is_empty() => false,
            _ => defaults.get(k) != Some(v),
        });
        Value::Object(mine)
    }

    /// The quality the player starts at.
    pub fn quality_preset(&self) -> &'static QualityPreset {
        quality_preset(&self.quality).unwrap_or(&QUALITY_PRESETS[1])
    }

    /// Profile `profile`'s theme and accent on `server`: Midnight in its own accent when it has
    /// picked none on this TV.
    pub fn theme_of(&self, server: &str, profile: i64) -> ThemePick {
        self.themes.get(server).and_then(|p| p.get(&profile)).cloned().unwrap_or_default()
    }

    /// Keeps `pick` as profile `profile`'s on `server`.
    pub fn set_theme(&mut self, server: &str, profile: i64, pick: ThemePick) {
        self.themes.entry(server.to_string()).or_default().insert(profile, pick);
    }

    /// The profile that skips "Who's watching?" on `server`.
    pub fn always_start_as(&self, server: &str) -> Option<i64> {
        self.always_start_as.get(server).copied()
    }

    /// Sets (or clears) the profile that skips "Who's watching?" on `server`.
    pub fn set_always_start_as(&mut self, server: &str, profile: Option<i64>) {
        match profile {
            Some(p) => self.always_start_as.insert(server.to_string(), p),
            None => self.always_start_as.remove(server),
        };
    }
}
