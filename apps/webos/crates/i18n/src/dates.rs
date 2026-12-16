//! Dates and times as Settings' Date format and Time format write them, apart from the language:
//! "5 Dec 2026" or "05.12.2026" in English, a 24-hour clock on a TV set to 12 hours. Every app
//! writes them the same way (docs/TV_PLATFORMS.md#dates-and-times,
//! packages/tv/test/fixtures/date-format.json).
//!
//! Automatic writes a date as the language shown does (its catalog's `format.dates`), except
//! English, whose order is the region's: month first in the United States and the few regions
//! that write it so, day first everywhere else. The month's and weekday's names are always the
//! language shown's.
//!
//! While the TV's own choice is Automatic it takes the server's, the default an administrator set
//! for every device (`GET /api/server`'s `date_format` and `time_format`), and only where that is
//! Automatic too, or one this version doesn't know, the rule above ([`DateFormat::or_servers`]).
//!
//! The date format in use is the app's ([`set_dates`] on the interface's thread), read from any
//! thread, as the language shown is.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::{Language, language, t};

/// How dates are written, apart from the language: Automatic until one is picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DateFormat {
    /// As the language shown writes them; English in the region's order.
    #[default]
    Auto,
    /// "5 Dec 2026".
    Dmy,
    /// "Dec 5, 2026".
    Mdy,
    /// "05.12.2026".
    DmyDots,
    /// "05/12/2026".
    DmySlashes,
    /// "12/05/2026".
    MdySlashes,
    /// "2026-12-05".
    Ymd,
}

impl DateFormat {
    /// Every format, in the order Settings offers them.
    pub const ALL: [DateFormat; 7] = [
        DateFormat::Auto,
        DateFormat::Dmy,
        DateFormat::Mdy,
        DateFormat::DmyDots,
        DateFormat::DmySlashes,
        DateFormat::MdySlashes,
        DateFormat::Ymd,
    ];

    /// Its id, as the TV keeps it and every app names it: `auto`, `dmy-dots`.
    pub const fn id(self) -> &'static str {
        match self {
            DateFormat::Auto => "auto",
            DateFormat::Dmy => "dmy",
            DateFormat::Mdy => "mdy",
            DateFormat::DmyDots => "dmy-dots",
            DateFormat::DmySlashes => "dmy-slashes",
            DateFormat::MdySlashes => "mdy-slashes",
            DateFormat::Ymd => "ymd",
        }
    }

    /// The format of an id; none for one this version doesn't know.
    pub fn from_id(id: &str) -> Option<DateFormat> {
        DateFormat::ALL.into_iter().find(|f| f.id() == id)
    }

    /// The server's default as `GET /api/server` names it: Automatic when it names none (a Pley
    /// from before the setting) or one this version doesn't know.
    pub fn of_server(id: Option<&str>) -> DateFormat {
        id.and_then(DateFormat::from_id).unwrap_or_default()
    }

    /// The format a TV writes with: its own pick, else the server's default, else Automatic.
    pub const fn or_servers(self, server: DateFormat) -> DateFormat {
        match self {
            DateFormat::Auto => server,
            picked => picked,
        }
    }

    const fn index(self) -> u8 {
        self as u8
    }

    fn from_index(i: u8) -> DateFormat {
        DateFormat::ALL.get(usize::from(i)).copied().unwrap_or_default()
    }
}

/// A 24- or 12-hour clock, apart from the TV's: Automatic (the TV's) until one is picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TimeFormat {
    /// The TV's own 12- or 24-hour setting.
    #[default]
    Auto,
    /// "21:05".
    Hours24,
    /// "9:05 PM".
    Hours12,
}

impl TimeFormat {
    /// Every format, in the order Settings offers them.
    pub const ALL: [TimeFormat; 3] = [TimeFormat::Auto, TimeFormat::Hours24, TimeFormat::Hours12];

    /// Its id, as the TV keeps it and every app names it: `auto`, `24`, `12`.
    pub const fn id(self) -> &'static str {
        match self {
            TimeFormat::Auto => "auto",
            TimeFormat::Hours24 => "24",
            TimeFormat::Hours12 => "12",
        }
    }

    /// The format of an id; none for one this version doesn't know.
    pub fn from_id(id: &str) -> Option<TimeFormat> {
        TimeFormat::ALL.into_iter().find(|f| f.id() == id)
    }

    /// The server's default as `GET /api/server` names it: Automatic when it names none (a Pley
    /// from before the setting) or one this version doesn't know.
    pub fn of_server(id: Option<&str>) -> TimeFormat {
        id.and_then(TimeFormat::from_id).unwrap_or_default()
    }

    /// The format a TV writes with: its own pick, else the server's default, else Automatic.
    pub const fn or_servers(self, server: TimeFormat) -> TimeFormat {
        match self {
            TimeFormat::Auto => server,
            picked => picked,
        }
    }

    /// Whether times are written on a 24-hour clock: this format's, else the TV's (`device`).
    pub const fn hours24(self, device: bool) -> bool {
        match self {
            TimeFormat::Auto => device,
            TimeFormat::Hours24 => true,
            TimeFormat::Hours12 => false,
        }
    }
}

/// How much of a date is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DateForm {
    /// With the year: "5 Dec 2026".
    Full,
    /// With the month's whole name: "5 December 2026" (the numeric formats write it as `Full`).
    Long,
    /// Without the year: "5 Dec", "05.12.".
    Short,
    /// With the day of the week, without the year: "Sat 5 Dec".
    Weekday,
}

/// The regions that write the month before the day in English (CLDR's en-US, en-CA, en-PH and the
/// United States' territories).
const MONTH_FIRST: [&str; 12] = ["US", "CA", "PH", "PR", "GU", "VI", "AS", "MP", "UM", "FM", "MH", "PW"];

/// The region of a language tag ("de-DE", "en_GB", "zh-Hant-TW", "es-419" → "DE", "GB", "TW",
/// "419"), if it has one.
pub fn region_of(tag: Option<&str>) -> Option<String> {
    let tag = tag?.trim();
    // A POSIX locale's encoding ("fr_FR.UTF-8") is no part of it.
    let tag = tag.split('.').next().unwrap_or(tag);
    tag.split(['-', '_']).skip(1).find_map(|part| {
        let letters = part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic());
        let digits = part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit());
        (letters || digits).then(|| part.to_ascii_uppercase())
    })
}

/// English's order in a region: month first in the United States and the regions that write it
/// so, and with none; day first everywhere else.
pub fn english_order(region: Option<&str>) -> DateFormat {
    match region {
        Some(r) if !MONTH_FIRST.iter().any(|m| m.eq_ignore_ascii_case(r)) => DateFormat::Dmy,
        _ => DateFormat::Mdy,
    }
}

/// The date format picked, for every thread that hasn't set one of its own.
static SHOWN_FORMAT: AtomicU8 = AtomicU8::new(DateFormat::Auto.index());
/// English's order in the TV's region, likewise.
static SHOWN_ENGLISH: AtomicU8 = AtomicU8::new(DateFormat::Mdy.index());

thread_local! {
    static OWN: Cell<Option<(DateFormat, DateFormat)>> = const { Cell::new(None) };
}

/// The date format picked and English's order: this thread's own when it set them, else the app's.
fn shown() -> (DateFormat, DateFormat) {
    OWN.with(Cell::get).unwrap_or_else(|| {
        (
            DateFormat::from_index(SHOWN_FORMAT.load(Ordering::Relaxed)),
            DateFormat::from_index(SHOWN_ENGLISH.load(Ordering::Relaxed)),
        )
    })
}

/// Writes dates in `format` from now on, English's Automatic in `region`'s order (the TV's, "DE"):
/// on this thread, and on every thread when this is the interface's.
pub fn set_dates(format: DateFormat, region: Option<&str>) {
    let dates = (format, english_order(region));
    OWN.with(|own| own.set(Some(dates)));
    if crate::on_ui_thread() {
        share(dates);
    }
}

/// Makes this thread's date format the app's ([`crate::share_from_this_thread`]).
pub(crate) fn share_from_this_thread() {
    share(shown());
}

fn share((format, english): (DateFormat, DateFormat)) {
    SHOWN_FORMAT.store(format.index(), Ordering::Relaxed);
    SHOWN_ENGLISH.store(english.index(), Ordering::Relaxed);
}

/// The date format picked.
pub fn date_format() -> DateFormat {
    shown().0
}

/// Runs `f` with dates written in `format` (English's Automatic in `region`'s order) on this
/// thread, then puts back what was, even when `f` panics: for tests, as [`crate::with_language`].
pub fn with_dates<T>(format: DateFormat, region: Option<&str>, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<(DateFormat, DateFormat)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OWN.with(|own| own.set(self.0));
        }
    }
    let _restore = Restore(OWN.with(|own| own.replace(Some((format, english_order(region))))));
    f()
}

/// A day (`month` 1–12, `day` 1–31) as the date format picked writes it, in the language shown.
pub fn date(year: i64, month: u32, day: u32, form: DateForm) -> String {
    date_in(date_format(), year, month, day, form)
}

/// A day as `format` writes it in the language shown: what each of Settings' choices shows.
pub fn date_in(format: DateFormat, year: i64, month: u32, day: u32, form: DateForm) -> String {
    let month = month.clamp(1, 12);
    let style = match format {
        DateFormat::Auto if language() == Language::En => shown().1,
        f => f,
    };
    let full = matches!(form, DateForm::Full | DateForm::Long);
    let weekday = || weekday_name(weekday_of(year, month, day));
    let before = || if form == DateForm::Weekday { format!("{} ", weekday()) } else { String::new() };
    match style {
        DateFormat::Auto => automatic(year, month, day, form),
        DateFormat::Dmy => {
            let name = month_name(month, form == DateForm::Long);
            if full { format!("{day} {name} {year}") } else { format!("{}{day} {name}", before()) }
        }
        DateFormat::Mdy => {
            let name = month_name(month, form == DateForm::Long);
            match form {
                DateForm::Full | DateForm::Long => format!("{name} {day}, {year}"),
                DateForm::Short => format!("{name} {day}"),
                DateForm::Weekday => format!("{}, {name} {day}", weekday()),
            }
        }
        DateFormat::DmyDots if full => format!("{day:02}.{month:02}.{year}"),
        DateFormat::DmyDots => format!("{}{day:02}.{month:02}.", before()),
        DateFormat::DmySlashes if full => format!("{day:02}/{month:02}/{year}"),
        DateFormat::DmySlashes => format!("{}{day:02}/{month:02}", before()),
        DateFormat::MdySlashes if full => format!("{month:02}/{day:02}/{year}"),
        DateFormat::MdySlashes => format!("{}{month:02}/{day:02}", before()),
        DateFormat::Ymd if full => format!("{year}-{month:02}-{day:02}"),
        DateFormat::Ymd => format!("{}{month:02}-{day:02}", before()),
    }
}

/// A day as the language shown writes it with no format picked.
fn automatic(year: i64, month: u32, day: u32, form: DateForm) -> String {
    match form {
        DateForm::Full => t!("format.dates.full", day = day, month = month_name(month, false), year = year),
        DateForm::Long => t!("format.dates.long", day = day, month = month_name(month, true), year = year),
        DateForm::Short => t!("format.dates.short", day = day, month = month_name(month, false)),
        DateForm::Weekday => t!(
            "format.dates.weekday",
            weekday = weekday_name(weekday_of(year, month, day)),
            day = day,
            month = month_name(month, false)
        ),
    }
}

/// A time of day: "21:05" on a 24-hour clock, "9:05 PM" on a 12-hour one (in the language shown's
/// words for the half of the day: "9:05 p. m."; Chinese and Japanese set them first, with no
/// space, "下午9:05" and "午後9:05", and Korean first with one, "오후 9:05", as every app writes
/// them). Japanese counts its hours from 0, as its clocks do: noon is "午後0:00".
pub fn time_of_day(hours: u32, minutes: u32, hours24: bool) -> String {
    if hours24 {
        return format!("{hours:02}:{minutes:02}");
    }
    let h12 = if hours.is_multiple_of(12) && language() != Language::Ja { 12 } else { hours % 12 };
    let half = if hours < 12 { t!("format.clock.am") } else { t!("format.clock.pm") };
    match language() {
        Language::Ja | Language::ZhCn | Language::ZhTw => format!("{half}{h12}:{minutes:02}"),
        Language::Ko => format!("{half} {h12}:{minutes:02}"),
        _ => format!("{h12}:{minutes:02} {half}"),
    }
}

/// The day of the week of a date, Sunday 0 (Howard Hinnant's `days_from_civil`; 1970-01-01 was a
/// Thursday).
fn weekday_of(year: i64, month: u32, day: u32) -> u32 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from((month + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days + 4).rem_euclid(7) as u32
}

/// A month's name as a date writes it, short ("Dec", "déc.", "gru") or whole ("December",
/// "décembre", Polish's "grudnia").
fn month_name(month: u32, long: bool) -> &'static str {
    match (month, long) {
        (1, false) => t!("format.dates.months.short.jan"),
        (2, false) => t!("format.dates.months.short.feb"),
        (3, false) => t!("format.dates.months.short.mar"),
        (4, false) => t!("format.dates.months.short.apr"),
        (5, false) => t!("format.dates.months.short.may"),
        (6, false) => t!("format.dates.months.short.jun"),
        (7, false) => t!("format.dates.months.short.jul"),
        (8, false) => t!("format.dates.months.short.aug"),
        (9, false) => t!("format.dates.months.short.sep"),
        (10, false) => t!("format.dates.months.short.oct"),
        (11, false) => t!("format.dates.months.short.nov"),
        (_, false) => t!("format.dates.months.short.dec"),
        (1, true) => t!("format.dates.months.long.january"),
        (2, true) => t!("format.dates.months.long.february"),
        (3, true) => t!("format.dates.months.long.march"),
        (4, true) => t!("format.dates.months.long.april"),
        (5, true) => t!("format.dates.months.long.may"),
        (6, true) => t!("format.dates.months.long.june"),
        (7, true) => t!("format.dates.months.long.july"),
        (8, true) => t!("format.dates.months.long.august"),
        (9, true) => t!("format.dates.months.long.september"),
        (10, true) => t!("format.dates.months.long.october"),
        (11, true) => t!("format.dates.months.long.november"),
        (_, true) => t!("format.dates.months.long.december"),
    }
}

/// A weekday's short name, Sunday 0 ("Sat", "sam.", "sáb", "周六", "土").
fn weekday_name(weekday: u32) -> &'static str {
    match weekday {
        0 => t!("format.dates.weekdays.sun"),
        1 => t!("format.dates.weekdays.mon"),
        2 => t!("format.dates.weekdays.tue"),
        3 => t!("format.dates.weekdays.wed"),
        4 => t!("format.dates.weekdays.thu"),
        5 => t!("format.dates.weekdays.fri"),
        _ => t!("format.dates.weekdays.sat"),
    }
}
