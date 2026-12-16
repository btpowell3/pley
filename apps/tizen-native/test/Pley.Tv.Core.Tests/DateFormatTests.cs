using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.Json;
using Pley.Tv.Core.Live;
using Pley.Tv.Core.Requests;
using Pley.Tv.Core.Ui;
using Xunit;

namespace Pley.Tv.Core.Tests;

/// <summary>
/// Settings' Date format and Time format as every app writes them: the web Samsung app's answers
/// (packages/tv/test/fixtures/date-format.json). Each case gives its language, format and region,
/// so these read nothing the app sets.
/// </summary>
public class DateFormatFixtureTests
{
    static readonly JsonElement Fixture = Fixtures.Load("date-format");

    static readonly (DateForm Form, string Name)[] Forms =
        { (DateForm.Full, "full"), (DateForm.Long, "long"), (DateForm.Short, "short"), (DateForm.Weekday, "weekday") };

    static readonly CultureInfo English = Languages.CultureOf("en", Array.Empty<string>());

    static string? Text(JsonElement c, string name) =>
        c.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.String ? v.GetString() : null;

    /// <summary>"2026-12-05" at noon.</summary>
    static DateTime Day(string iso) => DateTime.ParseExact(iso, "yyyy-MM-dd", CultureInfo.InvariantCulture).AddHours(12);

    [Fact]
    public void Offers_the_choices_in_the_fixtures_order()
    {
        Assert.Equal(Fixture.GetProperty("dateFormats").EnumerateArray().Select(f => f.GetString()!), DateFormats.Dates);
        Assert.Equal(Fixture.GetProperty("timeFormats").EnumerateArray().Select(f => f.GetString()!), DateFormats.Times);
    }

    [Fact]
    public void Takes_the_servers_format_while_the_TVs_is_Automatic()
    {
        foreach (var c in Fixture.GetProperty("serverDefault").EnumerateArray())
        {
            var kind = Text(c, "kind");
            var device = Text(c, "device");
            // Null from a server that names none.
            var server = Text(c, "server");
            var got = kind == "date" ? DateFormats.DateWith(device, server) : DateFormats.TimeWith(device, server);
            Assert.Equal((kind, device, server, Text(c, "out")), (kind, device, server, got));
        }
    }

    [Fact]
    public void Finds_a_tags_region()
    {
        foreach (var c in Fixture.GetProperty("regionOf").EnumerateArray())
            Assert.Equal((Text(c, "tag"), Text(c, "out")), (Text(c, "tag"), DateFormats.RegionOf(Text(c, "tag"))));
    }

    [Fact]
    public void Orders_English_by_the_region()
    {
        foreach (var c in Fixture.GetProperty("englishOrder").EnumerateArray())
            Assert.Equal((Text(c, "region"), Text(c, "out")), (Text(c, "region"), DateFormats.EnglishOrder(Text(c, "region"))));
    }

    [Fact]
    public void Writes_each_date_format()
    {
        foreach (var c in Fixture.GetProperty("dates").EnumerateArray())
        {
            var language = Text(c, "language")!;
            var format = Text(c, "format")!;
            var date = Text(c, "date")!;
            var culture = Languages.CultureOf(language, Array.Empty<string>());
            // English for every form; the other languages for the forms the case lists.
            foreach (var (form, name) in Forms)
            {
                if (Text(c, name) is not { } want) continue;
                Assert.Equal((language, format, date, name, want), (language, format, date, name, DateFormats.Date(Day(date), form, culture, format)));
            }
        }
    }

    [Fact]
    public void Writes_Englishs_Automatic_in_the_regions_order()
    {
        foreach (var c in Fixture.GetProperty("automaticEnglish").EnumerateArray())
        {
            var region = Text(c, "region");
            foreach (var (form, name) in Forms)
                Assert.Equal((region, name, Text(c, name)), (region, name, DateFormats.Date(Day(Text(c, "date")!), form, English, DateFormats.Automatic, region)));
        }
    }

    [Fact]
    public void Writes_times_on_the_clock_picked_else_the_TVs()
    {
        foreach (var c in Fixture.GetProperty("times").EnumerateArray())
        {
            // A time with no language is English's.
            var language = c.TryGetProperty("language", out _) ? Text(c, "language")! : "en";
            var culture = language == "en" ? English : Languages.CultureOf(language, Array.Empty<string>());
            var format = Text(c, "format")!;
            var device24 = c.GetProperty("device24").GetBoolean();
            var time = Text(c, "time")!;
            var at = DateTime.ParseExact("2026-12-05 " + time, "yyyy-MM-dd HH:mm", CultureInfo.InvariantCulture);
            Assert.Equal((language, format, device24, time, Text(c, "out")),
                (language, format, device24, time, DateFormats.Time(at, DateFormats.Uses24Hours(device24, format), culture)));
        }
    }

    [Fact]
    public void Writes_Japaneses_Automatic_with_the_year_first()
    {
        var japanese = Languages.CultureOf("ja", Array.Empty<string>());
        foreach (var c in Fixture.GetProperty("automaticJapanese").EnumerateArray())
        {
            var date = Text(c, "date")!;
            foreach (var (form, name) in Forms)
                Assert.Equal((date, name, Text(c, name)), (date, name, DateFormats.Date(Day(date), form, japanese, DateFormats.Automatic)));
        }
    }

    [Fact]
    public void Writes_a_twelve_hour_time_in_Chinese_and_Japanese_with_their_own_words_first()
    {
        foreach (var c in Fixture.GetProperty("twelveHourWords").EnumerateArray())
        {
            var language = Text(c, "language")!;
            var time = Text(c, "time")!;
            var at = DateTime.ParseExact("2026-12-05 " + time, "yyyy-MM-dd HH:mm", CultureInfo.InvariantCulture);
            var culture = Languages.CultureOf(language, Array.Empty<string>());
            Assert.Equal((language, time, Text(c, "out")), (language, time, DateFormats.Time(at, false, culture)));
        }
    }
}

/// <summary>The formats as kept on the TV, and the words of the other languages' dates.</summary>
public class DateFormatTests
{
    static DateTime Day(int year, int month, int day) => new DateTime(year, month, day, 12, 0, 0);

    [Fact]
    public void Reads_back_what_was_kept_Automatic_for_anything_else()
    {
        Assert.Equal("dmy-dots", DateFormats.DateOf("dmy-dots"));
        Assert.Equal("auto", DateFormats.DateOf("d/m/y"));
        Assert.Equal("auto", DateFormats.DateOf(null));
        Assert.Equal("24", DateFormats.TimeOf("24"));
        Assert.Equal("auto", DateFormats.TimeOf("24h"));
        var kept = new Settings { DateFormat = "y-m-d", TimeFormat = "13" }.Allowed();
        Assert.Equal(("auto", "auto"), (kept.DateFormat, kept.TimeFormat));
        kept = new Settings { DateFormat = "ymd", TimeFormat = "12" }.Allowed();
        Assert.Equal(("ymd", "12"), (kept.DateFormat, kept.TimeFormat));
    }

    [Fact]
    public void Writes_the_other_languages_Automatic_as_they_do()
    {
        Assert.Matches("^5 déc\\.? 2026$", DateFormats.Date(Day(2026, 12, 5), DateForm.Full, CultureInfo.GetCultureInfo("fr"), DateFormats.Automatic));
        Assert.Equal("5 de diciembre de 2026", DateFormats.Date(Day(2026, 12, 5), DateForm.Long, CultureInfo.GetCultureInfo("es"), DateFormats.Automatic));
        // German: a period after the day, a comma after the weekday.
        var german = CultureInfo.GetCultureInfo("de");
        Assert.Equal("5. Dezember 2026", DateFormats.Date(Day(2026, 12, 5), DateForm.Long, german, DateFormats.Automatic));
        Assert.Matches("^5\\. Dez\\.? 2026$", DateFormats.Date(Day(2026, 12, 5), DateForm.Full, german, DateFormats.Automatic));
        Assert.Matches("^5\\. Dez\\.?$", DateFormats.Date(Day(2026, 12, 5), DateForm.Short, german, DateFormats.Automatic));
        Assert.Matches("^Sa\\.?, 5\\. Dez\\.?$", DateFormats.Date(Day(2026, 12, 5), DateForm.Weekday, german, DateFormats.Automatic));
        // Turkish: the day first, and the weekday last.
        var turkish = CultureInfo.GetCultureInfo("tr");
        Assert.Equal("5 Aralık 2026", DateFormats.Date(Day(2026, 12, 5), DateForm.Long, turkish, DateFormats.Automatic));
        Assert.Equal("5 Ara 2026", DateFormats.Date(Day(2026, 12, 5), DateForm.Full, turkish, DateFormats.Automatic));
        Assert.Equal("5 Ara", DateFormats.Date(Day(2026, 12, 5), DateForm.Short, turkish, DateFormats.Automatic));
        Assert.Equal("5 Ara Cmt", DateFormats.Date(Day(2026, 12, 5), DateForm.Weekday, turkish, DateFormats.Automatic));
        Assert.Equal("05.12.2026", DateFormats.Date(Day(2026, 12, 5), DateForm.Full, turkish, "dmy-dots"));
        // Japanese: the year, the month and the day with their counters, the weekday after them, as Android's ICU writes them.
        var japanese = CultureInfo.GetCultureInfo("ja");
        Assert.Equal("2026年12月5日", DateFormats.Date(Day(2026, 12, 5), DateForm.Long, japanese, DateFormats.Automatic));
        Assert.Equal("2026年12月5日", DateFormats.Date(Day(2026, 12, 5), DateForm.Full, japanese, DateFormats.Automatic));
        Assert.Equal("12月5日", DateFormats.Date(Day(2026, 12, 5), DateForm.Short, japanese, DateFormats.Automatic));
        Assert.Equal("12月5日(土)", DateFormats.Date(Day(2026, 12, 5), DateForm.Weekday, japanese, DateFormats.Automatic));
        Assert.Equal("2026-12-05", DateFormats.Date(Day(2026, 12, 5), DateForm.Full, japanese, "ymd"));
        // Korean: the year first, each part with its word, and the weekday after the day.
        var korean = CultureInfo.GetCultureInfo("ko");
        Assert.Equal("2026년 12월 5일", DateFormats.Date(Day(2026, 12, 5), DateForm.Long, korean, DateFormats.Automatic));
        Assert.Equal("2026년 12월 5일", DateFormats.Date(Day(2026, 12, 5), DateForm.Full, korean, DateFormats.Automatic));
        Assert.Equal("12월 5일", DateFormats.Date(Day(2026, 12, 5), DateForm.Short, korean, DateFormats.Automatic));
        Assert.Equal("12월 5일 (토)", DateFormats.Date(Day(2026, 12, 5), DateForm.Weekday, korean, DateFormats.Automatic));
        Assert.Equal("2026-12-05", DateFormats.Date(Day(2026, 12, 5), DateForm.Full, korean, "ymd"));
        // A format picked writes the month as Korean does, its number: the catalog's format.date.monthNumber.
        Assert.Equal("5 12월 2026", DateFormats.Date(Day(2026, 12, 5), DateForm.Long, korean, "dmy"));
    }

    [Fact]
    public void Names_the_month_as_a_date_says_it_in_the_other_languages()
    {
        var day = Day(2026, 12, 5);
        Assert.Equal("5 décembre 2026", DateFormats.Date(day, DateForm.Long, CultureInfo.GetCultureInfo("fr"), "dmy"));
        Assert.Equal("5 grudnia 2026", DateFormats.Date(day, DateForm.Long, CultureInfo.GetCultureInfo("pl"), "dmy"));
        Assert.Equal("5 diciembre 2026", DateFormats.Date(day, DateForm.Long, CultureInfo.GetCultureInfo("es"), "dmy"));
        Assert.Equal("12月 5", DateFormats.Date(day, DateForm.Short, CultureInfo.GetCultureInfo("zh-CN"), "mdy"));
        Assert.Equal("12月 5, 2026", DateFormats.Date(day, DateForm.Full, CultureInfo.GetCultureInfo("zh-TW"), "mdy"));
        // Chinese's whole month's name is another ("十二月"): a date writes the number either way.
        Assert.Equal("5 12月 2026", DateFormats.Date(day, DateForm.Long, CultureInfo.GetCultureInfo("zh-CN"), "dmy"));
        // Japanese names a month by its number, as Chinese does.
        Assert.Equal("5 12月 2026", DateFormats.Date(day, DateForm.Long, CultureInfo.GetCultureInfo("ja"), "dmy"));
        Assert.Equal("土 5 12月", DateFormats.Date(day, DateForm.Weekday, CultureInfo.GetCultureInfo("ja-JP"), "dmy"));
        // A TV without Japanese's data names its months in English: the month is still its number.
        var bare = (CultureInfo)CultureInfo.GetCultureInfo("ja").Clone();
        bare.DateTimeFormat = (DateTimeFormatInfo)CultureInfo.InvariantCulture.DateTimeFormat.Clone();
        Assert.Equal("5 3月 2026", DateFormats.Date(Day(2026, 3, 5), DateForm.Long, bare, "dmy"));
        // Korean names a month by its number, as Chinese does.
        Assert.Equal("5 12월 2026", DateFormats.Date(day, DateForm.Long, CultureInfo.GetCultureInfo("ko"), "dmy"));
        Assert.Equal("12월 5", DateFormats.Date(day, DateForm.Short, CultureInfo.GetCultureInfo("ko-KR"), "mdy"));
        // And so it is on a TV without Korean's data, whose month names are English's.
        var bareKorean = (CultureInfo)CultureInfo.GetCultureInfo("ko").Clone();
        bareKorean.DateTimeFormat = (DateTimeFormatInfo)CultureInfo.InvariantCulture.DateTimeFormat.Clone();
        Assert.Equal("5 3월 2026", DateFormats.Date(Day(2026, 3, 5), DateForm.Long, bareKorean, "dmy"));
    }

    [Fact]
    public void A_twelve_hour_clock_keeps_the_languages_own_AM_and_PM()
    {
        var evening = new DateTime(2026, 12, 5, 21, 5, 0);
        var chinese = CultureInfo.GetCultureInfo("zh-CN");
        Assert.Equal(chinese.DateTimeFormat.PMDesignator + "9:05", DateFormats.Time(evening, false, chinese));
        Assert.Equal("21:05", DateFormats.Time(evening, true, chinese));
        Assert.Equal("9:05 PM", DateFormats.Time(evening, false, CultureInfo.GetCultureInfo("en-GB")));
        // Turkish writes its mark first, as Android's and the web app's 12-hour times do.
        var turkish = CultureInfo.GetCultureInfo("tr");
        Assert.Equal(turkish.DateTimeFormat.PMDesignator + " 9:05", DateFormats.Time(evening, false, turkish));
        Assert.Equal("21:05", DateFormats.Time(evening, true, turkish));
        // Japanese writes its mark before the time, with no space, as Chinese does: "午後9:05".
        var japanese = CultureInfo.GetCultureInfo("ja");
        Assert.Equal("午後9:05", DateFormats.Time(evening, false, japanese));
        Assert.Equal("午前9:05", DateFormats.Time(new DateTime(2026, 12, 5, 9, 5, 0), false, japanese));
        Assert.Equal("21:05", DateFormats.Time(evening, true, japanese));
        // Korean writes its mark first too: "오후 9:05".
        var korean = CultureInfo.GetCultureInfo("ko-KR");
        Assert.Equal("오후 9:05", DateFormats.Time(evening, false, korean));
        Assert.Equal("오전 12:30", DateFormats.Time(new DateTime(2026, 12, 5, 0, 30, 0), false, korean));
        Assert.Equal("21:05", DateFormats.Time(evening, true, korean));
    }

    [Fact]
    public void Korean_takes_its_AM_and_PM_from_its_catalog_and_the_others_from_the_culture()
    {
        var evening = new DateTime(2026, 12, 5, 21, 5, 0);
        // .NET on Linux, with ICU's abbreviated day periods, gives Korean "AM" and "PM", and a TV may too.
        static CultureInfo Marked(string name, string am, string pm)
        {
            var c = (CultureInfo)CultureInfo.GetCultureInfo(name).Clone();
            c.DateTimeFormat.AMDesignator = am;
            c.DateTimeFormat.PMDesignator = pm;
            return c;
        }
        var korean = Marked("ko-KR", "AM", "PM");
        Assert.Equal("오후 9:05", DateFormats.Time(evening, false, korean));
        Assert.Equal("오전 9:05", DateFormats.Time(new DateTime(2026, 12, 5, 9, 5, 0), false, korean));
        Assert.Equal(Strings.In("ko").T("format.clock.pm", ("time", "9:05")), DateFormats.Time(evening, false, korean));
        // A language whose catalog gives the time alone writes its culture's words, whatever they are.
        Assert.Equal("ÖÖ 9:05", DateFormats.Time(new DateTime(2026, 12, 5, 9, 5, 0), false, Marked("tr-TR", "ÖÖ", "ÖS")));
        Assert.Equal("9:05 nachm.", DateFormats.Time(evening, false, Marked("de-DE", "vorm.", "nachm.")));
        Assert.Equal("下午9:05", DateFormats.Time(evening, false, Marked("zh-CN", "上午", "下午")));
    }
}

/// <summary>The formats picked and the TV's region and clock, as the app sets them: alone, as the other tests read Automatic.</summary>
[Collection(LanguageShown.Name)]
public sealed class DateFormatInUseTests : IDisposable
{
    const long Noon = 1_761_825_600; // 30 Oct 2025, 12:00 UTC

    public void Dispose()
    {
        DateFormats.Reset();
        Strings.Reset();
    }

    [Fact]
    public void Writes_with_the_formats_picked_when_none_is_given()
    {
        Strings.Use("en");
        DateFormats.Use("ymd", "24");
        Assert.Equal("2026-12-05", DateFormats.Date(new DateTime(2026, 12, 5, 12, 0, 0), DateForm.Full));
        Assert.True(DateFormats.Uses24Hours(false));
        Assert.Equal("2024-03-12", ItemFormat.LongDate("2024-03-12"));
        var clock = new LiveClock(null, TimeZoneInfo.Utc);
        Assert.Equal("Sat 11-01", clock.Day(Noon + 2 * 86_400, Noon));
        Assert.Equal("21:00", new RequestText(() => Noon, TimeZoneInfo.Utc).DayOf(Noon + 9 * 3_600).Split(' ').Last());
        // What isn't a choice is Automatic.
        DateFormats.Use("d/m/y", "13");
        Assert.Equal((DateFormats.Automatic, DateFormats.Automatic), (DateFormats.DateFormat, DateFormats.TimeFormat));
    }

    [Fact]
    public void Englishs_Automatic_follows_the_TVs_region_and_its_clock()
    {
        Strings.Use("en", new[] { "en-US" });
        DateFormats.UseDevice("GB", false);
        Assert.Equal("12 March 2024", ItemFormat.LongDate("2024-03-12"));
        var clock = new LiveClock(null, TimeZoneInfo.Utc);
        Assert.Equal("Sat 1 Nov", clock.Day(Noon + 2 * 86_400, Noon));
        // A 12-hour TV, whatever its region.
        Assert.Equal("12:00 PM", clock.Time(Noon));
        DateFormats.UseDevice("US", true);
        Assert.Equal("March 12, 2024", ItemFormat.LongDate("2024-03-12"));
        Assert.Equal("Sat, Nov 1", clock.Day(Noon + 2 * 86_400, Noon));
        Assert.Equal("12:00", clock.Time(Noon));
        // The Time format picked, whatever the TV's.
        DateFormats.Use(DateFormats.Automatic, "12");
        Assert.Equal("12:00 PM", clock.Time(Noon));
    }

    [Fact]
    public void Automatic_writes_in_the_servers_formats_a_pick_in_its_own()
    {
        Strings.Use("en");
        DateFormats.UseDevice("US", false);
        DateFormats.UseServer("dmy-dots", "24");
        var day = new DateTime(2026, 12, 5, 21, 5, 0);
        Assert.Equal(("dmy-dots", "24"), (DateFormats.DateInForce, DateFormats.TimeInForce));
        Assert.Equal("05.12.2026", DateFormats.Date(day, DateForm.Full));
        Assert.Equal("12.03.2024", ItemFormat.LongDate("2024-03-12"));
        Assert.Equal("21:05", DateFormats.Time(day));
        // Settings' Automatic says what it writes: the server's, not the TV's.
        Assert.Equal("Automatic (05.12.2026)", SettingsText.DateFormatLabel("auto", day));
        Assert.Equal("Automatic (21:05)", SettingsText.TimeFormatLabel("auto", day));
        Assert.Equal("Dec 5, 2026", SettingsText.DateFormatLabel("mdy", day));
        Assert.Equal("12-hour (9:05 PM)", SettingsText.TimeFormatLabel("12", day));
        // This TV's own pick comes first; the choices stay the TV's.
        DateFormats.Use("ymd", "12");
        Assert.Equal(("ymd", "12"), (DateFormats.DateInForce, DateFormats.TimeInForce));
        Assert.Equal(("ymd", "12"), (DateFormats.DateFormat, DateFormats.TimeFormat));
        Assert.Equal("2026-12-05", DateFormats.Date(day, DateForm.Full));
        Assert.Equal("9:05 PM", DateFormats.Time(day));
        // A format this app doesn't have, or none, is Automatic: the TV's region and clock again.
        DateFormats.Use(null, null);
        DateFormats.UseServer("dd.mm.yyyy", null);
        Assert.Equal((DateFormats.Automatic, DateFormats.Automatic), (DateFormats.ServerDateFormat, DateFormats.ServerTimeFormat));
        Assert.Equal("Dec 5, 2026", DateFormats.Date(day, DateForm.Full));
        Assert.Equal("9:05 PM", DateFormats.Time(day));
    }

    [Fact]
    public void Settings_has_both_after_the_language_each_choice_written_in_itself()
    {
        Strings.Use("en");
        DateFormats.UseDevice("DE", true);
        var account = new FakeAccount();
        account.Me.Value = new Api.User { Id = 7, Name = "Ann", Scope = "library play profiles" };
        var m = new SettingsModel(account, new MeModel(account, new FakeScheduler()));
        var today = DateTime.Now;

        var date = (SettingsItem.Row)m.Items(SettingsCategory.Profile).First(i => i.Key == "row-date-format");
        Assert.Equal(("Date format", "calendar"), (date.Label, date.Icon));
        Assert.Equal($"Automatic ({DateFormats.Date(today, DateForm.Full, format: "dmy")})", date.Value);
        var dates = m.Panel(new SettingPick.DateFormat());
        Assert.Equal("Date format", dates.Title);
        Assert.Equal(0, dates.Focus);
        Assert.Equal(DateFormats.Dates.Select(f => f == "auto" ? $"Automatic ({DateFormats.Date(today, DateForm.Full, format: "dmy")})" : DateFormats.Date(today, DateForm.Full, format: f)),
            dates.Choices.Select(c => c.Label));
        m.Choose(new SettingPick.DateFormat(), 3);
        Assert.Equal("dmy-dots", account.Settings.Value.DateFormat);
        Assert.Equal(today.ToString("dd.MM.yyyy", CultureInfo.InvariantCulture), ((SettingsItem.Row)m.Items(SettingsCategory.Profile).First(i => i.Key == "row-date-format")).Value);
        Assert.Equal(3, m.Panel(new SettingPick.DateFormat()).Focus);

        var before = DateTime.Now;
        var times = m.Panel(new SettingPick.TimeFormat());
        var after = DateTime.Now;
        Assert.Equal("Time format", times.Title);
        // The time now, which may have moved on a minute while the panel was made.
        string[] Labels(DateTime now) => new[]
        {
            $"Automatic ({DateFormats.Time(now, true)})",
            $"24-hour ({DateFormats.Time(now, true)})",
            $"12-hour ({DateFormats.Time(now, false)})",
        };
        var labels = times.Choices.Select(c => c.Label).ToArray();
        Assert.True(labels.SequenceEqual(Labels(before)) || labels.SequenceEqual(Labels(after)), string.Join(" | ", labels));
        m.Choose(new SettingPick.TimeFormat(), 2);
        Assert.Equal("12", account.Settings.Value.TimeFormat);
        Assert.Equal("clock", ((SettingsItem.Row)m.Items(SettingsCategory.Profile).First(i => i.Key == "row-time-format")).Icon);
        m.Dispose();
    }

    [Fact]
    public void Its_words_are_in_every_language()
    {
        Strings.Use("pl");
        Assert.Equal("Format daty", SettingsText.DateFormat);
        Assert.Equal("Format godziny", SettingsText.TimeFormat);
        Assert.Equal("24-godzinny (21:05)", SettingsText.TimeFormatLabel("24", new DateTime(2026, 12, 5, 21, 5, 0)));
        Strings.Use("tr");
        Assert.Equal("Tarih biçimi", SettingsText.DateFormat);
        Assert.Equal("Saat biçimi", SettingsText.TimeFormat);
        Assert.Equal("24 saat (21:05)", SettingsText.TimeFormatLabel("24", new DateTime(2026, 12, 5, 21, 5, 0)));
        Strings.Use("ja");
        Assert.Equal("日付の形式", SettingsText.DateFormat);
        Assert.Equal("時刻の形式", SettingsText.TimeFormat);
        Assert.Equal("24時間制（21:05）", SettingsText.TimeFormatLabel("24", new DateTime(2026, 12, 5, 21, 5, 0)));
        Strings.Use("ko");
        Assert.Equal("날짜 형식", SettingsText.DateFormat);
        Assert.Equal("시간 형식", SettingsText.TimeFormat);
        Assert.Equal("24시간(21:05)", SettingsText.TimeFormatLabel("24", new DateTime(2026, 12, 5, 21, 5, 0)));
        Assert.Equal("12시간(오후 9:05)", SettingsText.TimeFormatLabel("12", new DateTime(2026, 12, 5, 21, 5, 0)));
        Strings.Use("zh-TW");
        Assert.Equal("時鐘格式", SettingsText.TimeFormat);
        Assert.Equal("2026-12-05", SettingsText.DateFormatLabel("ymd", new DateTime(2026, 12, 5, 12, 0, 0)));
        Strings.Use("fr");
        DateFormats.UseDevice(null, true);
        Assert.Equal("Automatique (21:05)", SettingsText.TimeFormatLabel("auto", new DateTime(2026, 12, 5, 21, 5, 0)));
    }
}
