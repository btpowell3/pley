using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Pley.Tv.Core;

/// <summary>
/// How much of a date is written: <see cref="Full"/> with the year ("5 Dec 2026"), <see cref="Long"/>
/// with the month's whole name ("5 December 2026"), <see cref="Short"/> without the year ("5 Dec"),
/// <see cref="Weekday"/> with the day of the week and no year ("Sat 5 Dec").
/// </summary>
public enum DateForm
{
    Full,
    Long,
    Short,
    Weekday,
}

/// <summary>
/// Dates and times as Settings' Date format and Time format write them, apart from the language:
/// "5 Dec 2026" or "05.12.2026" in English, a 24-hour clock on a TV set to 12 hours. Every app
/// writes them the same way (packages/tv/test/fixtures/date-format.json, docs/TV_PLATFORMS.md).
///
/// Automatic writes a date as the language shown does, except English, whose order is the TV's
/// region's: month first in the United States and the few regions that write it so, day first
/// everywhere else. Its words (month and weekday names) are always the language shown's.
/// Automatic's clock is the TV's 12- or 24-hour setting.
///
/// A server has a Date format and a Time format of its own for the TVs left on Automatic (an
/// administrator's, GET /api/server): while this TV's choice is Automatic it takes the server's,
/// and only where that is Automatic too, the rule above (<see cref="DateWith"/>, <see cref="TimeWith"/>).
///
/// The formats picked, the server's and the TV's region and clock are the app's, set from any
/// thread (<see cref="Use"/>, <see cref="UseServer"/>, <see cref="UseDevice"/>); until then,
/// Automatic, no region, and the clock of the culture dates are written in.
/// </summary>
public static class DateFormats
{
    public const string Automatic = "auto";

    /// <summary>The Date format's choices, in the order Settings lists them.</summary>
    public static readonly IReadOnlyList<string> Dates = new[] { Automatic, "dmy", "mdy", "dmy-dots", "dmy-slashes", "mdy-slashes", "ymd" };

    /// <summary>The Time format's choices, in the order Settings lists them.</summary>
    public static readonly IReadOnlyList<string> Times = new[] { Automatic, "24", "12" };

    /// <summary>The regions that write the month before the day in English (CLDR's en-US, en-CA, en-PH and the US's territories).</summary>
    static readonly string[] MonthFirst = { "US", "CA", "PH", "PR", "GU", "VI", "AS", "MP", "UM", "FM", "MH", "PW" };

    static readonly string[] EnglishMonths =
        { "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December" };

    static readonly string[] EnglishDays = { "Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat" };

    static volatile string dateFormat = Automatic, timeFormat = Automatic;
    static volatile string serverDateFormat = Automatic, serverTimeFormat = Automatic;
    static volatile string? deviceRegion;
    /// <summary>The TV's 24-hour setting: 1 on, 0 off, -1 not known.</summary>
    static volatile int device24 = -1;

    /// <summary>The Date format picked: one of <see cref="Dates"/>.</summary>
    public static string DateFormat => dateFormat;

    /// <summary>The Time format picked: one of <see cref="Times"/>.</summary>
    public static string TimeFormat => timeFormat;

    /// <summary>The Date format of the server in use, for a TV on Automatic: one of <see cref="Dates"/>, Automatic when it has none.</summary>
    public static string ServerDateFormat => serverDateFormat;

    /// <summary>The Time format of the server in use, for a TV on Automatic: one of <see cref="Times"/>, Automatic when it has none.</summary>
    public static string ServerTimeFormat => serverTimeFormat;

    /// <summary>The Date format dates are written in now: the one picked, else the server's (<see cref="DateWith"/>).</summary>
    public static string DateInForce => DateWith(dateFormat, serverDateFormat);

    /// <summary>The Time format times are written in now: the one picked, else the server's (<see cref="TimeWith"/>).</summary>
    public static string TimeInForce => TimeWith(timeFormat, serverTimeFormat);

    /// <summary>The TV's region, as the app last said it (<see cref="UseDevice"/>); null for none.</summary>
    public static string? DeviceRegion => deviceRegion;

    /// <summary>Whether the TV draws in 24-hour time, as the app last said it (<see cref="UseDevice"/>); null when it can't say.</summary>
    public static bool? Device24 => device24 switch { 1 => true, 0 => false, _ => (bool?)null };

    /// <summary>The formats picked in Settings, from now on; what isn't one of the choices is Automatic.</summary>
    public static void Use(string? date, string? time)
    {
        dateFormat = DateOf(date);
        timeFormat = TimeOf(time);
    }

    /// <summary>The formats of the server in use, from now on (none: Automatic); what isn't one of the choices is Automatic.</summary>
    public static void UseServer(string? date, string? time)
    {
        serverDateFormat = DateOf(date);
        serverTimeFormat = TimeOf(time);
    }

    /// <summary>
    /// The TV's region ("DE", null for none), which orders English's Automatic, and whether it
    /// draws in 24-hour time (null when it can't say: the clock of the culture dates are written in).
    /// </summary>
    public static void UseDevice(string? region, bool? clock24)
    {
        deviceRegion = string.IsNullOrWhiteSpace(region) ? null : region!.Trim().ToUpperInvariant();
        device24 = clock24 switch { true => 1, false => 0, _ => -1 };
    }

    /// <summary>Automatic, no region and the culture's clock again, as before the app set them: tests that set them put them back.</summary>
    internal static void Reset()
    {
        dateFormat = Automatic;
        timeFormat = Automatic;
        serverDateFormat = Automatic;
        serverTimeFormat = Automatic;
        deviceRegion = null;
        device24 = -1;
    }

    /// <summary>A Date format from what was kept; Automatic for anything else.</summary>
    public static string DateOf(string? kept) => kept != null && Dates.Contains(kept) ? kept : Automatic;

    /// <summary>A Time format from what was kept; Automatic for anything else.</summary>
    public static string TimeOf(string? kept) => kept != null && Times.Contains(kept) ? kept : Automatic;

    /// <summary>
    /// The Date format a TV writes with: the one <paramref name="picked"/> on it, unless that is
    /// Automatic; then the <paramref name="server"/>'s, which is Automatic when it names none or
    /// one this app doesn't have.
    /// </summary>
    public static string DateWith(string? picked, string? server)
    {
        var own = DateOf(picked);
        return own != Automatic ? own : DateOf(server);
    }

    /// <summary>The Time format a TV writes with: the one <paramref name="picked"/> on it, unless that is Automatic; then the <paramref name="server"/>'s.</summary>
    public static string TimeWith(string? picked, string? server)
    {
        var own = TimeOf(picked);
        return own != Automatic ? own : TimeOf(server);
    }

    /// <summary>The region of a language tag ("de-DE", "en_GB", "zh-Hant-TW", "fr_FR.UTF-8" → "DE", "GB", "TW", "FR"), if it has one.</summary>
    public static string? RegionOf(string? tag)
    {
        var name = (tag ?? "").Trim();
        var dot = name.IndexOf('.');
        if (dot >= 0) name = name.Substring(0, dot);
        var parts = name.Split('-', '_');
        for (var i = 1; i < parts.Length; i++)
        {
            var part = parts[i];
            if ((part.Length == 2 && part.All(IsAsciiLetter)) || (part.Length == 3 && part.All(c => c >= '0' && c <= '9')))
                return part.ToUpperInvariant();
        }
        return null;
    }

    /// <summary>English's order in a region: "mdy" in the United States and the regions that write it so (and with none), else "dmy".</summary>
    public static string EnglishOrder(string? region) =>
        string.IsNullOrWhiteSpace(region) || MonthFirst.Contains(region!.Trim().ToUpperInvariant()) ? "mdy" : "dmy";

    // ---- times

    /// <summary>
    /// Whether times are written on a 24-hour clock: <paramref name="format"/> (without, the one
    /// picked, else the server's: <see cref="TimeInForce"/>), else <paramref name="device24"/>.
    /// </summary>
    public static bool Uses24Hours(bool device24, string? format = null)
    {
        var f = format ?? TimeInForce;
        return f == Automatic ? device24 : f == "24";
    }

    /// <summary>
    /// Whether the TV draws in 24-hour time, as its settings say; when it can't say, the clock of
    /// <paramref name="culture"/> (the language shown's without).
    /// </summary>
    public static bool DeviceClock24(CultureInfo? culture = null) =>
        device24 switch { 1 => true, 0 => false, _ => (culture ?? Strings.Culture).DateTimeFormat.ShortTimePattern.IndexOf('H') >= 0 };

    /// <summary>Whether times are written on a 24-hour clock now: the Time format picked, else the server's, else the TV's (<see cref="DeviceClock24"/>).</summary>
    public static bool Clock24(CultureInfo? culture = null) => Uses24Hours(DeviceClock24(culture));

    /// <summary>A time of day on the clock in force (<see cref="Clock24"/>): "21:05" or "9:05 PM".</summary>
    public static string Time(DateTime at, CultureInfo? culture = null) => Time(at, Clock24(culture), culture);

    /// <summary>
    /// A time of day: "21:05", "09:05" on a 24-hour clock; "9:05 PM", "12:30 AM" on a 12-hour one.
    /// A language whose catalog's format.clock.am and pm add words to the time writes those
    /// ("오후 9:05" in Korean): ICU's abbreviated day periods are "AM" and "PM" in Korean, which
    /// .NET gives on Linux and a TV may too. The others' are the time alone, and they write the AM
    /// and PM words of <paramref name="culture"/> (the language shown's without), as the app wrote
    /// its times before ("下午9:05" in Chinese, "午後9:05" in Japanese, "ÖS 9:05" in Turkish).
    /// Japanese counts its hours from 0, as its clocks and Android's ICU do: noon is "午後0:00".
    /// </summary>
    public static string Time(DateTime at, bool hours24, CultureInfo? culture = null)
    {
        var minutes = Two(at.Minute);
        if (hours24) return $"{Two(at.Hour)}:{minutes}";
        var c = culture ?? Strings.Culture;
        var hour = at.Hour % 12 == 0 && c.TwoLetterISOLanguageName != "ja" ? 12 : at.Hour % 12;
        var clock = $"{hour.ToString(CultureInfo.InvariantCulture)}:{minutes}";
        var am = at.Hour < 12;
        var english = culture == null ? Strings.Language == Languages.English : IsEnglish(culture);
        if (!english)
        {
            var key = am ? "format.clock.am" : "format.clock.pm";
            var words = culture == null
                ? Strings.T(key, ("time", clock))
                : Strings.In(Languages.Supported(culture.Name) ?? Languages.English, culture).T(key, ("time", clock));
            if (words != clock) return words;
        }
        var mark = english ? null : am ? c.DateTimeFormat.AMDesignator : c.DateTimeFormat.PMDesignator;
        if (string.IsNullOrWhiteSpace(mark)) return $"{clock} {(am ? "AM" : "PM")}";
        return c.TwoLetterISOLanguageName switch
        {
            "zh" or "ja" => mark + clock,
            // Turkish writes the mark first, as CLDR's 12-hour time has it.
            "tr" => $"{mark} {clock}",
            _ => $"{clock} {mark}",
        };
    }

    // ---- dates

    /// <summary>
    /// <paramref name="day"/> as <paramref name="format"/> (without, the one picked, else the
    /// server's: <see cref="DateInForce"/>) writes it, in the words of <paramref name="culture"/> (the language shown's without).
    /// </summary>
    public static string Date(DateTime day, DateForm form, CultureInfo? culture = null, string? format = null) =>
        Date(day, form, culture, format, deviceRegion);

    /// <summary>The day as the other overload writes it, with English's Automatic in <paramref name="region"/>'s order.</summary>
    public static string Date(DateTime day, DateForm form, CultureInfo? culture, string? format, string? region)
    {
        var c = culture ?? Strings.Culture;
        var english = culture == null ? Strings.Language == Languages.English : IsEnglish(culture);
        var picked = format != null ? DateOf(format) : DateInForce;
        var style = picked == Automatic && english ? EnglishOrder(region) : picked;
        return style == Automatic ? AutomaticIn(day, form, c) : In(style, day, form, english, c);
    }

    /// <summary>
    /// A day as the language writes it, in the order its culture puts the day and the month, as
    /// Java's medium and long styles do for the languages people use: .NET has no medium style of
    /// its own. Spanish joins a day, a month written out and the year with "de": "12 de marzo de 2024".
    /// German writes the day with a period, and a comma after the weekday: "12. März 2024", "Sa., 1. Nov.".
    /// Turkish puts the weekday last: "1 Kas Cmt". Japanese writes the year, the month and the day with their
    /// counters, and the weekday after them: "2024年3月12日", "11月1日(土)", as Android's ICU does; the
    /// counters are the culture's, from its long date without the weekday and its month and day. Korean
    /// writes the year, the month and the day each with its word, and the weekday after them in brackets:
    /// "2024년 11월 1일", "11월 1일 (토)".
    /// </summary>
    static string AutomaticIn(DateTime day, DateForm form, CultureInfo c)
    {
        var dayFirst = c.DateTimeFormat.MonthDayPattern.TrimStart().StartsWith("d", StringComparison.Ordinal);
        var language = c.TwoLetterISOLanguageName;
        if (language == "ja")
        {
            var monthDay = c.DateTimeFormat.MonthDayPattern;
            return day.ToString(form switch
            {
                DateForm.Short => monthDay,
                DateForm.Weekday => monthDay + "(ddd)",
                _ => c.DateTimeFormat.LongDatePattern.Replace("dddd", "").Trim(),
            }, c);
        }
        if (language == "ko")
        {
            return day.ToString(form switch
            {
                DateForm.Short => "M월 d일",
                DateForm.Weekday => "M월 d일 (ddd)",
                _ => "yyyy년 M월 d일",
            }, c);
        }
        if (language == "de")
        {
            return day.ToString(form switch
            {
                DateForm.Long => "d. MMMM yyyy",
                DateForm.Short => "d. MMM",
                DateForm.Weekday => "ddd, d. MMM",
                _ => "d. MMM yyyy",
            }, c);
        }
        var pattern = form switch
        {
            DateForm.Long => !dayFirst ? "MMMM d, yyyy" : language == "es" ? "d 'de' MMMM 'de' yyyy" : "d MMMM yyyy",
            DateForm.Short => dayFirst ? "d MMM" : "MMM d",
            DateForm.Weekday => language == "tr" ? "d MMM ddd" : dayFirst ? "ddd d MMM" : "ddd MMM d",
            _ => dayFirst ? "d MMM yyyy" : "MMM d, yyyy",
        };
        return day.ToString(pattern, c);
    }

    static string In(string style, DateTime day, DateForm form, bool english, CultureInfo c)
    {
        var d = day.Day.ToString(CultureInfo.InvariantCulture);
        var y = day.Year.ToString(CultureInfo.InvariantCulture);
        var dd = Two(day.Day);
        var mm = Two(day.Month);
        var withYear = form is DateForm.Full or DateForm.Long;
        var weekday = form == DateForm.Weekday ? WeekdayName(day, english, c) : null;
        var before = weekday != null ? weekday + " " : "";
        switch (style)
        {
            case "dmy":
            {
                var month = MonthName(day, form == DateForm.Long, english, c);
                return withYear ? $"{d} {month} {y}" : $"{before}{d} {month}";
            }
            case "mdy":
            {
                var month = MonthName(day, form == DateForm.Long, english, c);
                if (withYear) return $"{month} {d}, {y}";
                return weekday != null ? $"{weekday}, {month} {d}" : $"{month} {d}";
            }
            case "dmy-dots":
                return withYear ? $"{dd}.{mm}.{y}" : $"{before}{dd}.{mm}.";
            case "dmy-slashes":
                return withYear ? $"{dd}/{mm}/{y}" : $"{before}{dd}/{mm}";
            case "mdy-slashes":
                return withYear ? $"{mm}/{dd}/{y}" : $"{before}{mm}/{dd}";
            default:
                return withYear ? $"{y}-{mm}-{dd}" : $"{before}{mm}-{dd}";
        }
    }

    /// <summary>
    /// A month's name, short or whole: English's own, else the culture's as a date says it. .NET's custom
    /// formats name the month so when the day is in the pattern (Polish's "5 grudnia", where the month
    /// alone is "grudzień"), so the day is written with it and taken off again. Chinese, Japanese and
    /// Korean name a month by its number, as Android and Apple write it: their catalog's
    /// format.date.monthNumber adds a word to the number ("12月", "12월"), where the others' is the number
    /// alone. Not as the culture does, whose whole name may be another ("十二月"), and which is English's
    /// on a TV without their data. Another culture that names it by its number gives its short name
    /// alone: the day's digits can't be taken out of it.
    /// </summary>
    static string MonthName(DateTime day, bool whole, bool english, CultureInfo c)
    {
        if (english) return whole ? EnglishMonths[day.Month - 1] : EnglishMonths[day.Month - 1].Substring(0, 3);
        var number = day.Month.ToString(CultureInfo.InvariantCulture);
        var numbered = Strings.In(Languages.Supported(c.Name) ?? Languages.English, c).T("format.date.monthNumber", ("number", number));
        if (numbered != number) return numbered;
        var alone = c.DateTimeFormat.GetAbbreviatedMonthName(day.Month);
        if (alone.Any(char.IsDigit)) return alone;
        var written = day.ToString(whole ? "d MMMM" : "d MMM", c);
        var name = new string(written.Where(ch => !char.IsDigit(ch)).ToArray()).TrimStart(' ', '.', ',', ' ').TrimEnd(' ', ',', ' ');
        // Spanish writes "5 de diciembre": the "de" goes with the day.
        return name.StartsWith("de ", StringComparison.Ordinal) ? name.Substring(3) : name;
    }

    static string WeekdayName(DateTime day, bool english, CultureInfo c) =>
        english ? EnglishDays[(int)day.DayOfWeek] : day.ToString("ddd", c);

    static bool IsEnglish(CultureInfo culture) => culture.TwoLetterISOLanguageName == Languages.English;

    static bool IsAsciiLetter(char c) => (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z');

    static string Two(int n) => n.ToString("00", CultureInfo.InvariantCulture);
}
