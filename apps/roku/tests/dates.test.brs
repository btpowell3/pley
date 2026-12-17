' Settings' Date format and Time format: every case of the rule every app
' shares (packages/tv/test/fixtures/date-format.json, which the runner
' gives as pkg:/fixtures/date-format.json).

function datesTestFixture() as object
    data = ParseJson(ReadAsciiFile("pkg:/fixtures/date-format.json"))
    if data = invalid or httpArray(data.dates).Count() = 0
        tkFail("the fixture packages/tv/test/fixtures/date-format.json didn't load")
        return invalid
    end if
    return data
end function

' "2026-12-05" as [2026, 12, 5].
function datesTestDay(iso as string) as object
    parts = iso.Split("-")
    return [parts[0].ToInt(), parts[1].ToInt(), parts[2].ToInt()]
end function

function datesTestShow(value as dynamic) as string
    if value = invalid then return "none"
    return value
end function

sub test_dates_offer_the_fixtures_choices_in_order()
    fixture = datesTestFixture()
    if fixture = invalid then return
    tkEqual(fmtDateFormats(), fixture.dateFormats)
    tkEqual(fmtTimeFormats(), fixture.timeFormats)
end sub

sub test_dates_find_a_tags_region()
    fixture = datesTestFixture()
    if fixture = invalid then return
    for each c in fixture.regionOf
        tkEqual(fmtRegionOf(c.tag), c.out, datesTestShow(c.tag))
    end for
end sub

sub test_dates_order_english_by_the_region()
    fixture = datesTestFixture()
    if fixture = invalid then return
    for each c in fixture.englishOrder
        tkEqual(fmtEnglishOrder(c.region), c.out, datesTestShow(c.region))
    end for
end sub

sub test_dates_write_each_date_format()
    fixture = datesTestFixture()
    if fixture = invalid then return
    for each c in fixture.dates
        i18nUse(c.language)
        day = datesTestDay(c.date)
        for each form in ["full", "long", "short", "weekday"]
            want = c.Lookup(form)
            if want <> invalid
                tkEqual(fmtWriteDate(day[0], day[1], day[2], form, c.format), want, c.language + " " + c.format + " " + c.date + " " + form)
            end if
        end for
    end for
end sub

sub test_dates_write_englishs_automatic_in_the_regions_order()
    fixture = datesTestFixture()
    if fixture = invalid then return
    for each c in fixture.automaticEnglish
        fmtUseRegion(c.region)
        day = datesTestDay(c.date)
        for each form in ["full", "long", "short", "weekday"]
            tkEqual(fmtWriteDate(day[0], day[1], day[2], form, "auto"), c.Lookup(form), datesTestShow(c.region) + " " + form)
        end for
    end for
end sub

sub test_dates_write_times_on_the_clock_picked_else_the_rokus()
    fixture = datesTestFixture()
    if fixture = invalid then return
    for each c in fixture.times
        ' A time with no language is English's.
        language = c.language
        if language = invalid then language = "en"
        i18nUse(language)
        parts = c.time.Split(":")
        twelve = not fmtUses24Hours(c.device24, c.format)
        tkEqual(fmtClockText(parts[0].ToInt(), parts[1].ToInt(), twelve), c.out, c.format + " " + c.time)
    end for
end sub

sub test_dates_write_japaneses_automatic_with_the_year_first()
    fixture = datesTestFixture()
    if fixture = invalid then return
    i18nUse("ja")
    for each c in fixture.automaticJapanese
        day = datesTestDay(c.date)
        for each form in ["full", "long", "short", "weekday"]
            tkEqual(fmtWriteDate(day[0], day[1], day[2], form, "auto"), c.Lookup(form), c.date + " " + form)
        end for
    end for
    i18nUse("en")
end sub

' Chinese and Japanese write the half of the day first, in their own words.
sub test_dates_write_a_twelve_hour_time_in_chinese_and_japanese_words()
    fixture = datesTestFixture()
    if fixture = invalid then return
    for each c in fixture.twelveHourWords
        i18nUse(c.language)
        parts = c.time.Split(":")
        tkEqual(fmtClockText(parts[0].ToInt(), parts[1].ToInt(), true), c.out, c.language + " " + c.time)
    end for
    i18nUse("en")
end sub

sub test_dates_read_back_what_was_kept()
    tkEqual(fmtDateFormatOf("dmy-dots"), "dmy-dots")
    tkEqual(fmtDateFormatOf("d/m/y"), "auto")
    tkEqual(fmtDateFormatOf(invalid), "auto")
    tkEqual(fmtDateFormatOf(""), "auto", "nothing in the registry")
    tkEqual(fmtTimeFormatOf("24"), "24")
    tkEqual(fmtTimeFormatOf(24), "auto")
end sub

' While this Roku's format is Automatic it takes the server's default; one
' the server names that Pley doesn't know, or none, is Automatic.
sub test_dates_take_the_servers_default_for_automatic()
    fixture = datesTestFixture()
    if fixture = invalid then return
    tkTrue(httpArray(fixture.serverDefault).Count() > 0, "the fixture has the server's cases")
    for each c in fixture.serverDefault
        about = c.kind + " " + c.device + " " + datesTestShow(c.server)
        if c.kind = "date"
            tkEqual(fmtDateFormatWith(c.device, c.server), c.out, about)
        else
            tkEqual(fmtTimeFormatWith(c.device, c.server), c.out, about)
        end if
    end for
end sub

' GET /api/server's date_format and time_format; a Pley from before them
' names none.
sub test_dates_read_the_servers_defaults()
    tkEqual(fmtServerFormats(ParseJson("{""version"":""0.1.0"",""date_format"":""dmy-dots"",""time_format"":""24""}")), { date: "dmy-dots", time: "24" })
    tkEqual(fmtServerFormats(ParseJson("{""version"":""0.1.0"",""language"":""en""}")), { date: "auto", time: "auto" }, "a server from before them")
    tkEqual(fmtServerFormats(ParseJson("{""date_format"":""dd.mm.yyyy"",""time_format"":24}")), { date: "auto", time: "auto" }, "nothing Pley knows")
    tkEqual(fmtServerFormats(ParseJson("{""date_format"":null,""time_format"":""12""}")), { date: "auto", time: "12" })
    tkEqual(fmtServerFormats(invalid), { date: "auto", time: "auto" })
end sub

' The registry keeps a server's defaults for a start before it answers.
sub test_dates_keep_the_servers_defaults()
    tkEqual(fmtServerKept(fmtServerKeep({ date: "mdy-slashes", time: "12" })), { date: "mdy-slashes", time: "12" })
    tkEqual(fmtServerKept(fmtServerKeep({ date: "auto", time: "24" })), { date: "auto", time: "24" })
    tkEqual(fmtServerKept(""), { date: "auto", time: "auto" }, "a server never heard")
    tkEqual(fmtServerKept(invalid), { date: "auto", time: "auto" })
    tkEqual(fmtServerKept("d/m/y 24"), { date: "auto", time: "24" })
end sub

' The server's 24 or 12 hours win over Automatic's own clock, the
' language's; a format picked on the Roku wins over the server's.
sub test_dates_servers_clock_wins_over_automatics()
    fmtUse(fmtDateFormatWith("auto", "ymd"), fmtTimeFormatWith("auto", "24"))
    tkFalse(fmtTwelveHour(), "English on a 12-hour Roku, the server on 24 hours")
    tkEqual(fmtWriteDate(2026, 12, 5, "full"), "2026-12-05")
    i18nUse("fr")
    fmtUse("auto", fmtTimeFormatWith("auto", "12"))
    tkTrue(fmtTwelveHour(), "French, the server on 12 hours")
    fmtUse("auto", fmtTimeFormatWith("24", "12"))
    tkFalse(fmtTwelveHour(), "24 hours picked on the Roku")
    fmtUse("auto", fmtTimeFormatWith("auto", "auto"))
    tkFalse(fmtTwelveHour(), "French's Automatic, the server's too")
    i18nUse("en")
end sub

' The formats picked write every date and time the app writes, the
' requests' and Live TV's among them.
sub test_dates_follow_the_formats_picked()
    now = 1793534400
    fmtUse("ymd", "24")
    tkEqual(fmtWriteDate(2026, 12, 5, "full"), "2026-12-05")
    tkEqual(fmtDay(now + 3 * 86400, now, 0), "11-04")
    tkEqual(fmtDay(now + 65 * 86400, now, 0), "2027-01-05")
    tkEqual(fmtDateText("2026-11-04", now, 0), "11-04")
    tkEqual(fmtAgo(now - 40 * 86400, now, 0), "2026-09-22")
    tkFalse(fmtTwelveHour(), "24 hours on a 12-hour Roku")
    tkEqual(fmtTimeOfDay(now + 9 * 3600 + 300, 0), "21:05")
    fmtUse("dmy", "12")
    GetGlobalAA().fmtClockFormat = "24h"
    tkTrue(fmtTwelveHour(), "12 hours on a 24-hour Roku")
    tkEqual(fmtTimeOfDay(now + 9 * 3600 + 300, 0), "9:05 PM")
    tkEqual(fmtDay(now + 3 * 86400, now, 0), "4 Nov")
    tkEqual(fmtFormatsKey(), "dmy 12")
end sub

' Automatic tells the time as the language does: English on the Roku's
' clock, the other languages on 24 hours whatever the Roku says.
sub test_dates_automatic_time_is_the_languages()
    tkTrue(fmtTwelveHour(), "English on a 12-hour Roku")
    i18nUse("fr")
    tkFalse(fmtTwelveHour(), "French on a 12-hour Roku")
    tkEqual(fmtClockText(21, 5, fmtTwelveHour()), "21:05")
    fmtUse("auto", "12")
    tkEqual(fmtClockText(21, 5, fmtTwelveHour()), "9:05 PM", "12 hours picked")
    fmtUse("auto", "auto")
    i18nUse("de")
    tkFalse(fmtTwelveHour(), "German on a 12-hour Roku")
    tkEqual(fmtClockText(21, 5, fmtTwelveHour()), "21:05")
    i18nUse("tr")
    tkFalse(fmtTwelveHour(), "Turkish on a 12-hour Roku")
    tkEqual(fmtClockText(21, 5, fmtTwelveHour()), "21:05")
    fmtUse("auto", "12")
    tkEqual(fmtClockText(21, 5, fmtTwelveHour()), "ÖS 9:05", "12 hours picked")
    fmtUse("auto", "auto")
    i18nUse("ko")
    tkFalse(fmtTwelveHour(), "Korean on a 12-hour Roku")
    tkEqual(fmtClockText(21, 5, fmtTwelveHour()), "21:05")
    fmtUse("auto", "12")
    tkEqual(fmtClockText(21, 5, fmtTwelveHour()), "오후 9:05", "12 hours picked: the half of the day first")
    tkEqual(fmtClockText(0, 30, fmtTwelveHour()), "오전 12:30")
    fmtUse("auto", "auto")
    GetGlobalAA().fmtClockFormat = "24h"
    i18nUse("en")
    tkFalse(fmtTwelveHour(), "English on a 24-hour Roku")
    i18nUse("es")
    tkEqual(fmtClockText(9, 5, fmtTwelveHour()), "09:05", "zero-padded, as every app writes it")
    i18nUse("en")
end sub

' What Settings' Automatic is named by: 24 hours in French on a 12-hour
' Roku, the Roku's clock in English.
sub test_dates_automatic_clock_by_language()
    i18nUse("fr")
    tkTrue(fmtAutomatic24(), "French on a 12-hour Roku")
    i18nUse("en")
    tkFalse(fmtAutomatic24(), "English on a 12-hour Roku")
end sub

' English's Automatic in a region that writes the day first.
sub test_dates_english_automatic_in_britain()
    now = 1793534400
    fmtUseRegion("GB")
    tkEqual(fmtDay(now + 3 * 86400, now, 0), "4 Nov")
    tkEqual(fmtDay(now + 65 * 86400, now, 0), "5 Jan 2027")
    tkEqual(fmtWriteDate(2026, 12, 5, "weekday"), "Sat 5 Dec")
end sub

' The other languages' names, as a date says them; their Automatic as
' they write it.
sub test_dates_name_the_month_as_a_date_says_it()
    i18nUse("fr")
    tkEqual(fmtWriteDate(2026, 12, 5, "long", "dmy"), "5 décembre 2026")
    tkEqual(fmtWriteDate(2026, 12, 5, "weekday", "dmy"), "sam. 5 déc.")
    tkEqual(fmtWriteDate(2026, 12, 5, "full", "auto"), "5 déc. 2026")
    tkEqual(fmtWriteDate(2026, 12, 5, "weekday", "auto"), "sam. 5 déc.")
    i18nUse("de")
    tkEqual(fmtWriteDate(2026, 12, 5, "full", "auto"), "5. Dez. 2026")
    tkEqual(fmtWriteDate(2026, 12, 5, "long", "auto"), "5. Dezember 2026")
    tkEqual(fmtWriteDate(2026, 12, 5, "short", "auto"), "5. Dez.")
    tkEqual(fmtWriteDate(2026, 12, 5, "weekday", "auto"), "Sa., 5. Dez.")
    tkEqual(fmtWriteDate(2026, 12, 5, "full", "dmy"), "5 Dez. 2026", "the picked order is every language's")
    tkEqual(fmtWriteDate(2026, 12, 5, "full", "mdy"), "Dez. 5, 2026")
    i18nUse("tr")
    tkEqual(fmtWriteDate(2026, 12, 5, "full", "auto"), "5 Ara 2026")
    tkEqual(fmtWriteDate(2026, 12, 5, "long", "auto"), "5 Aralık 2026")
    tkEqual(fmtWriteDate(2026, 12, 5, "short", "auto"), "5 Ara")
    tkEqual(fmtWriteDate(2026, 12, 5, "weekday", "auto"), "5 Ara Cmt")
    tkEqual(fmtWriteDate(2026, 12, 5, "full", "dmy-dots"), "05.12.2026")
    tkEqual(fmtWriteDate(2026, 8, 31, "long", "dmy"), "31 Ağustos 2026")
    i18nUse("pl")
    tkEqual(fmtWriteDate(2026, 12, 5, "long", "dmy"), "5 grudnia 2026")
    tkEqual(fmtWriteDate(2026, 12, 5, "long", "auto"), "5 grudnia 2026")
    i18nUse("es")
    tkEqual(fmtWriteDate(2026, 12, 5, "long", "dmy"), "5 diciembre 2026")
    i18nUse("zh-CN")
    tkEqual(fmtWriteDate(2026, 12, 5, "short", "mdy"), "12月 5")
    tkEqual(fmtWriteDate(2026, 12, 5, "full", "auto"), "2026年12月5日")
    tkEqual(fmtWriteDate(2026, 12, 5, "weekday", "auto"), "12月5日 周六")
    i18nUse("zh-TW")
    tkEqual(fmtWriteDate(2026, 12, 5, "weekday", "auto"), "12月5日 週六")
    i18nUse("ja")
    tkEqual(fmtWriteDate(2026, 12, 5, "full", "auto"), "2026年12月5日")
    tkEqual(fmtWriteDate(2026, 12, 5, "long", "auto"), "2026年12月5日")
    tkEqual(fmtWriteDate(2026, 12, 5, "short", "auto"), "12月5日")
    tkEqual(fmtWriteDate(2026, 12, 5, "weekday", "auto"), "12月5日(土)")
    tkEqual(fmtWriteDate(2026, 12, 5, "full", "ymd"), "2026-12-05")
end sub

sub test_dates_know_the_day_of_the_week()
    tkEqual(fmtDayOfWeek(2026, 12, 5), 6, "a Saturday")
    tkEqual(fmtDayOfWeek(2026, 3, 9), 1, "a Monday")
    tkEqual(fmtDayOfWeek(2024, 2, 29), 4, "a leap day, a Thursday")
    tkEqual(fmtDayOfWeek(2000, 1, 1), 6, "a Saturday")
end sub
