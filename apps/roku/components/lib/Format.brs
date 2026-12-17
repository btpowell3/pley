' Times, progress, sizes and rates as the screens write them, in the
' language shown (I18n.brs; the words in locales/<language>/format.json).
' Durations and positions are milliseconds, as the server sends them.

' "1:02:03", or "12:34" under an hour.
function fmtClock(ms as dynamic) as string
    total = Int(httpNumber(ms, 0) / 1000)
    if total < 0 then total = 0
    hours = Int(total / 3600)
    minutes = Int((total mod 3600) / 60)
    seconds = total mod 60
    if hours > 0 then return hours.ToStr() + ":" + fmtTwo(minutes) + ":" + fmtTwo(seconds)
    return minutes.ToStr() + ":" + fmtTwo(seconds)
end function

function fmtTwo(value as integer) as string
    if value < 10 then return "0" + value.ToStr()
    return value.ToStr()
end function

' "1 h 42 min", "42 min"; "" without a duration. Short, the hours'
' minutes go without their word where the language writes them so ("1 h
' 42" in French and Spanish), for a poster's narrow caption.
function fmtDuration(ms as dynamic, short = false as boolean) as string
    total = httpNumber(ms, 0)
    if total <= 0 then return ""
    minutes = Int((total + 30000) / 60000)
    if minutes < 1 then minutes = 1
    hours = Int(minutes / 60)
    minutes = minutes mod 60
    if hours = 0 then return t("format.duration.minutes", { minutes: minutes })
    if minutes = 0 then return t("format.duration.hours", { hours: hours })
    if short then return t("format.duration.hoursMinutesShort", { hours: hours, minutes: minutes })
    return t("format.duration.hoursMinutes", { hours: hours, minutes: minutes })
end function

' "42 min left"; "" without a duration. Short as fmtDuration says, for a
' poster ("Quedan 1 h 30" fits under one where "Quedan 1 h 30 min" was
' cut).
function fmtLeft(positionMs as dynamic, durationMs as dynamic, short = false as boolean) as string
    remaining = httpNumber(durationMs, 0) - httpNumber(positionMs, 0)
    if httpNumber(durationMs, 0) <= 0 or remaining <= 0 then return ""
    return t("format.duration.left", { time: fmtDuration(remaining, short) })
end function

' How far along, from 0 to 1.
function fmtProgress(positionMs as dynamic, durationMs as dynamic) as float
    duration = httpNumber(durationMs, 0)
    position = httpNumber(positionMs, 0)
    if duration <= 0 or position <= 0 then return 0
    if position >= duration then return 1
    return position / duration
end function

' "S1 E2" ("S1 É2", "T1 E2"); "E2" without a season; "" without an
' episode.
function fmtEpisode(season as dynamic, episode as dynamic) as string
    s = httpNumber(season, -1)
    e = httpNumber(episode, -1)
    if e < 0 then return ""
    if s < 0 then return t("format.episode.episode", { episode: Int(e) })
    return t("format.episode.both", { season: Int(s), episode: Int(e) })
end function

' Whether a title has a place to resume from: started, not near its end.
function fmtResumable(positionMs as dynamic, durationMs as dynamic) as boolean
    position = httpNumber(positionMs, 0)
    if position < 1000 then return false
    duration = httpNumber(durationMs, 0)
    if duration <= 0 then return true
    return position < duration * 0.9
end function

' The line under a title on its details: "2019 · 1 h 42 min · PG-13 · ★ 7.5".
function fmtMeta(item as object) as string
    parts = []
    year = httpNumber(item.year, 0)
    if year > 0 then parts.Push(Int(year).ToStr())
    duration = fmtDuration(item.duration_ms)
    if duration <> "" then parts.Push(duration)
    rating = httpSentence(item.content_rating)
    if rating <> "" then parts.Push(rating)
    score = httpNumber(item.rating, 0)
    if score > 0 then parts.Push("★ " + fmtOneDecimal(score))
    return parts.Join(" · ")
end function

' "1 movie", "245 movies", "31 shows", "12 artists" for a library's kind.
function fmtCount(count as dynamic, kind as string) as string
    n = Int(httpNumber(count, 0))
    noun = "titles"
    if kind = "movies" then noun = "movies"
    if kind = "shows" then noun = "shows"
    if kind = "music" then noun = "artists"
    return t("format.counts." + noun, { count: n })
end function

' "3 of 175 movies": how many titles filters keep (shown) of the library's
' (total), as Android TV says it, in as many forms as the library holds;
' "" for a library of other titles, which has no such words.
function fmtCountOf(shown as dynamic, total as dynamic, kind as string) as string
    noun = ""
    if kind = "movies" then noun = "movies"
    if kind = "shows" then noun = "shows"
    if kind = "music" then noun = "artists"
    if noun = "" then return ""
    return t("format.counts." + noun + "Of", { count: Int(httpNumber(total, 0)), shown: Int(httpNumber(shown, 0)) })
end function

' 7.5, 8 (no ".0"); "7,5" in French, Spanish, German, Polish and Turkish.
function fmtOneDecimal(value as dynamic) as string
    tenths = Int(value * 10 + 0.5)
    if tenths mod 10 = 0 then return i18nNumber(Int(tenths / 10))
    return i18nNumber(tenths / 10, 1)
end function

' 23.976, 29.97, 50: up to three decimals, trailing zeros left out, as a
' frame rate is written ("23,976" in French, Spanish, German, Polish and
' Turkish).
function fmtThreeDecimals(value as dynamic) as string
    thousandths = Int(value * 1000 + 0.5)
    decimals = 0
    if thousandths mod 1000 > 0
        digits = Right("00" + urlValue(thousandths mod 1000), 3)
        while Right(digits, 1) = "0"
            digits = Left(digits, Len(digits) - 1)
        end while
        decimals = Len(digits)
    end if
    return i18nNumber(thousandths / 1000, decimals)
end function

' "8.2 Mbps", "24 Mbps", "640 kbps"; "" without one.
function fmtBitrate(bps as dynamic) as string
    value = httpNumber(bps, 0)
    if value <= 0 then return ""
    if value >= 10000000 then return t("format.bitrate.mbps", { n: i18nNumber(Int(value / 1000000 + 0.5)) })
    if value >= 1000000 then return t("format.bitrate.mbps", { n: fmtOneDecimal(value / 1000000) })
    return t("format.bitrate.kbps", { n: i18nNumber(Int(value / 1000 + 0.5)) })
end function

' 1536 → "1.5 KB", 150 MiB → "150 MB", "62.0 GB": three digits, in units
' of 1024, as the other apps write sizes. A size past 32 bits comes as a
' LongInteger, which the first division makes a Float.
function fmtBytes(bytes as dynamic) as string
    size = httpNumber(bytes, -1)
    if size < 0 then return ""
    units = ["B", "KB", "MB", "GB", "TB"]
    at = 0
    while size >= 1024 and at < units.Count() - 1
        size = size / 1024
        at = at + 1
    end while
    if size >= 100 or at = 0 then return t("format.bytes." + units[at], { n: i18nNumber(Int(size + 0.5)) })
    return t("format.bytes." + units[at], { n: i18nNumber(size, 1) })
end function

' The languages offered for the audio and subtitle defaults, as ISO 639-2/B
' codes (the other apps' 34), named in the language shown, in its
' alphabetical order: [[code, name]].
function fmtLanguages() as object
    codes = ["ara", "bul", "cat", "chi", "hrv", "cze", "dan", "dut", "eng", "fin", "fre", "ger", "gre", "heb", "hin", "hun", "ind",
        "ita", "jpn", "kor", "nor", "per", "pol", "por", "rum", "rus", "srp", "slo", "spa", "swe", "tha", "tur", "ukr", "vie"]
    named = []
    for each code in codes
        name = t("format.languages." + code)
        named.Push({ code: code, name: name, order: fmtSortKey(name) })
    end for
    named.SortBy("order")
    out = []
    for each language in named
        out.Push([language.code, language.name])
    end for
    return out
end function

' A name as it sorts: in lower case, its letters without their accents, as
' the other apps' localeCompare has them (Spanish's "Árabe" among the A's,
' French's "Hébreu" before "Hindi"). Ñ stays a letter of its own, as in
' Spanish. Polish letters sort with the one they are made from, as near
' as the names need ("Słowacki" before "Szwedzki", "Węgierski" before
' "Wietnamski"). German's umlauts sort with their vowel and ß as "ss", as
' German dictionaries have them ("Dänisch" before "Deutsch"). Capitals are
' mapped too, as LCase may leave them. Turkish has an order of its own
' (fmtTurkishSortKey).
function fmtSortKey(name as string) as string
    if i18nLanguage() = "tr" then return fmtTurkishSortKey(name)
    plain = {
        "á": "a", "à": "a", "â": "a", "ä": "a", "Á": "a", "À": "a", "Â": "a",
        "é": "e", "è": "e", "ê": "e", "ë": "e", "É": "e", "È": "e", "Ê": "e",
        "í": "i", "î": "i", "ï": "i", "Í": "i", "Î": "i",
        "ó": "o", "ô": "o", "ö": "o", "Ó": "o", "Ô": "o",
        "ú": "u", "ù": "u", "û": "u", "ü": "u", "Ú": "u",
        "ç": "c", "Ç": "c",
        "ą": "a", "ć": "c", "ę": "e", "ł": "l", "ń": "n", "ś": "s", "ź": "z", "ż": "z",
        "Ą": "a", "Ć": "c", "Ę": "e", "Ł": "l", "Ń": "n", "Ś": "s", "Ź": "z", "Ż": "z",
        "Ä": "a", "Ö": "o", "Ü": "u", "ß": "ss"
    }
    key = ""
    for each letter in LCase(name).Split("")
        if plain.DoesExist(letter) then letter = plain[letter]
        key = key + letter
    end for
    return key
end function

' A name as it sorts in Turkish, whose alphabet has Ç, Ğ, I (ı), Ö, Ş and
' Ü as letters of their own, each after the one it looks like ("Çekçe"
' after every C, ı between h and i: "Hırvatça" before "Hintçe", "Sırpça"
' before "Slovakça"). Each sorts as the letter before it with "~" after,
' which comes after every letter. İ and I are lowered the Turkish way,
' which LCase doesn't know; capitals are mapped too, as LCase may leave
' them.
function fmtTurkishSortKey(name as string) as string
    own = { "ç": "c~", "ğ": "g~", "ı": "h~", "ö": "o~", "ş": "s~", "ü": "u~", "Ç": "c~", "Ğ": "g~", "Ö": "o~", "Ş": "s~", "Ü": "u~" }
    key = ""
    for each letter in LCase(name.Replace("İ", "i").Replace("I", "ı")).Split("")
        if own.DoesExist(letter) then letter = own[letter]
        key = key + letter
    end for
    return key
end function

' A language's name, its code for one not offered, none for "". Files name
' some by their ISO 639-2/T code (fra for fre).
function fmtLanguageName(code as string, none as string) as string
    if code = "" then return none
    wanted = LCase(code)
    other = { fra: "fre", deu: "ger", zho: "chi", ces: "cze", nld: "dut", ell: "gre", fas: "per", ron: "rum", slk: "slo" }
    if other.DoesExist(wanted) then wanted = other[wanted]
    key = "format.languages." + wanted
    name = t(key)
    if name = key then return code
    return name
end function

' --- Resolutions and dynamic ranges ---
' A library's filters (lib/Library.brs) and smart filters (lib/Pages.brs)
' name them by the server's tokens (docs/API.md, GET
' /api/libraries/{id}/items).

' The resolutions, best first, as the other apps name them: [[token,
' label]]. 1080 holds 1440p too.
function fmtResolutions() as object
    return [["4k", "4K"], ["1080", "1080p"], ["720", "720p"], ["sd", "SD"]]
end function

' The dynamic ranges, best first; "hdr" is any of them but SDR. HDR10 and
' HDR10+ read as plain "HDR" and "HDR+", as on the posters.
function fmtDynamicRanges() as object
    return [["hdr", t("format.ranges.anyHdr")],["dolby_vision", "Dolby Vision"], ["hdr10plus", "HDR+"], ["hdr10", "HDR"], ["hlg", "HLG"], ["sdr", "SDR"]]
end function

' What table ([[token, label]]) calls token; "" for one it doesn't hold.
function fmtTokenLabel(table as object, token as dynamic) as string
    wanted = httpString(token)
    for each pair in table
        if pair[0] = wanted then return pair[1]
    end for
    return ""
end function

' --- Times to come and gone (requests' words, lib/Requests.brs) ---
' Roku has no relative-time formatter: these are the app's own, in the
' language shown. Times are unix seconds; zone is what fmtZoneSeconds
' gives.

' The seconds to add to a UTC time for this Roku's local time (its time
' zone, summer time as it is now).
function fmtZoneSeconds() as integer
    date = CreateObject("roDateTime")
    utc = date.AsSeconds()
    date.ToLocalTime()
    return date.AsSeconds() - utc
end function

' How far ahead at is: "in a moment", "in 20 min", "in 1 hour", "in 3
' hours", "tomorrow", "in 3 days".
function fmtUntil(at as dynamic, now as integer) as string
    diff = httpNumber(at, 0) - now
    if diff < 60 then return t("format.time.inMoment")
    minutes = Int((diff + 30) / 60)
    if minutes < 60 then return t("format.time.inMinutes", { n: minutes })
    hours = Int((diff + 1800) / 3600)
    if hours < 24 then return t("format.time.inHours", { count: hours })
    days = Int((diff + 43200) / 86400)
    if days <= 1 then return t("format.time.tomorrow")
    return t("format.time.inDays", { count: days })
end function

' How long ago at was: "now", "12 min ago", "1 hour ago", "3 hours ago",
' "yesterday", "3 days ago", else its day ("Mar 4, 2026").
function fmtAgo(at as dynamic, now as integer, zone as integer) as string
    seconds = httpNumber(at, 0)
    diff = now - seconds
    if diff < 60 then return t("format.time.now")
    if diff < 3600 then return t("format.time.minutesAgo", { n: Int(diff / 60) })
    if diff < 86400 then return t("format.time.hoursAgo", { count: Int(diff / 3600) })
    days = Int(diff / 86400)
    if days = 1 then return t("format.time.yesterday")
    if days < 30 then return t("format.time.daysAgo", { count: days })
    return fmtDateAt(seconds, zone, "full")
end function

' --- Dates and times ---
' As Settings' Date format and Time format write them, apart from the
' language, the same way on every app (packages/tv/test/fixtures/
' date-format.json, docs/TV_PLATFORMS.md#dates-and-times). Both are this
' Roku's, kept in its registry (MainScene.brs) and shown in m.global's
' dateFormat and timeFormat. While one is Automatic it takes the server's,
' which an administrator sets for everyone (GET /api/server's date_format
' and time_format, in the session's serverDateFormat and
' serverTimeFormat), and only where that is Automatic too the rule below.
' A thread that sets its own with fmtUse (the API task, the tests) writes
' with those instead.
'
' Automatic writes a date as the language shown does, except English,
' whose order is the region's: month first in the United States and the
' few regions that write it so, day first everywhere else. Month and
' weekday names are always the language shown's. Automatic's time is the
' language's (fmtAutomatic24).

function fmtDateFormats() as object
    return ["auto", "dmy", "mdy", "dmy-dots", "dmy-slashes", "mdy-slashes", "ymd"]
end function

function fmtTimeFormats() as object
    return ["auto", "24", "12"]
end function

' A date format from what was kept; Automatic for anything else.
function fmtDateFormatOf(value as dynamic) as string
    for each format in fmtDateFormats()
        if GetInterface(value, "ifString") <> invalid and value = format then return format
    end for
    return "auto"
end function

' A time format from what was kept; Automatic for anything else.
function fmtTimeFormatOf(value as dynamic) as string
    for each format in fmtTimeFormats()
        if GetInterface(value, "ifString") <> invalid and value = format then return format
    end for
    return "auto"
end function

' The date format written with: this Roku's (device) unless it is
' Automatic, else the server's default (server), which reads as Automatic
' when it is unknown or missing, as a Pley from before it has none.
function fmtDateFormatWith(device as dynamic, server as dynamic) as string
    picked = fmtDateFormatOf(device)
    if picked <> "auto" then return picked
    return fmtDateFormatOf(server)
end function

' The time format written with, as fmtDateFormatWith.
function fmtTimeFormatWith(device as dynamic, server as dynamic) as string
    picked = fmtTimeFormatOf(device)
    if picked <> "auto" then return picked
    return fmtTimeFormatOf(server)
end function

' A server's default formats, from the answer of its GET /api/server:
' { date, time }, Automatic for one it doesn't name.
function fmtServerFormats(data as dynamic) as object
    if GetInterface(data, "ifAssociativeArray") = invalid then return { date: "auto", time: "auto" }
    return { date: fmtDateFormatOf(data.date_format), time: fmtTimeFormatOf(data.time_format) }
end function

' A server's default formats as the registry keeps them ("dmy-dots 24"),
' so that a start before the server answers writes with them.
function fmtServerKeep(formats as object) as string
    return formats.date + " " + formats.time
end function

' The formats kept (fmtServerKeep's); Automatic for anything else.
function fmtServerKept(kept as dynamic) as object
    if GetInterface(kept, "ifString") = invalid then return { date: "auto", time: "auto" }
    parts = kept.Split(" ")
    if parts.Count() <> 2 then return { date: "auto", time: "auto" }
    return { date: fmtDateFormatOf(parts[0]), time: fmtTimeFormatOf(parts[1]) }
end function

' The server in use's default (the session's field); invalid on a thread
' without the scene's (the tests).
function fmtServerDefault(field as string) as dynamic
    g = GetGlobalAA()
    if GetInterface(g.global, "ifSGNodeField") = invalid or not g.global.hasField("session") then return invalid
    return g.global.session.getField(field)
end function

' The server in use's default date and time formats.
function fmtServerDateFormat() as string
    return fmtDateFormatOf(fmtServerDefault("serverDateFormat"))
end function

function fmtServerTimeFormat() as string
    return fmtTimeFormatOf(fmtServerDefault("serverTimeFormat"))
end function

' This thread writes dates and times with these formats from now on (the
' API task, as the scene's or the server's change; the tests).
sub fmtUse(dateFormat as string, timeFormat as string)
    GetGlobalAA().fmtFixed = { date: fmtDateFormatOf(dateFormat), time: fmtTimeFormatOf(timeFormat) }
end sub

' The date format picked on this Roku, as Settings checks it.
function fmtDateChoice() as string
    g = GetGlobalAA()
    if GetInterface(g.global, "ifSGNodeField") <> invalid and g.global.hasField("dateFormat") then return fmtDateFormatOf(g.global.dateFormat)
    return "auto"
end function

' The time format picked on this Roku, as Settings checks it.
function fmtTimeChoice() as string
    g = GetGlobalAA()
    if GetInterface(g.global, "ifSGNodeField") <> invalid and g.global.hasField("timeFormat") then return fmtTimeFormatOf(g.global.timeFormat)
    return "auto"
end function

' The date format written with: this thread's, else the one picked on
' this Roku or, for Automatic, the server's default.
function fmtDateFormat() as string
    g = GetGlobalAA()
    if g.fmtFixed <> invalid then return g.fmtFixed.date
    return fmtDateFormatWith(fmtDateChoice(), fmtServerDateFormat())
end function

' The time format written with, as fmtDateFormat.
function fmtTimeFormat() as string
    g = GetGlobalAA()
    if g.fmtFixed <> invalid then return g.fmtFixed.time
    return fmtTimeFormatWith(fmtTimeChoice(), fmtServerTimeFormat())
end function

' Both formats written with in a word, which a screen made with others is
' made again for (MainScene.brs).
function fmtFormatsKey() as string
    return fmtDateFormat() + " " + fmtTimeFormat()
end function

' The region of a language tag ("de-DE", "en_GB", "zh-Hant-TW", "es-419"
' → "DE", "GB", "TW", "419"); invalid for a tag without one.
function fmtRegionOf(tag as dynamic) as dynamic
    if GetInterface(tag, "ifString") = invalid then return invalid
    text = tag.Trim()
    dot = Instr(1, text, ".")
    if dot > 0 then text = Left(text, dot - 1)
    parts = text.Replace("_", "-").Split("-")
    letters = CreateObject("roRegex", "^([A-Za-z]{2}|[0-9]{3})$", "")
    for i = 1 to parts.Count() - 1
        if letters.IsMatch(parts[i]) then return UCase(parts[i])
    end for
    return invalid
end function

' English's order in a region: "mdy" in the United States and the regions
' that write it so (CLDR's en-US, en-CA, en-PH and the US's territories),
' and with none; else "dmy".
function fmtEnglishOrder(region as dynamic) as string
    if GetInterface(region, "ifString") = invalid or region = "" then return "mdy"
    for each monthFirst in ["US", "CA", "PH", "PR", "GU", "VI", "AS", "MP", "UM", "FM", "MH", "PW"]
        if UCase(region) = monthFirst then return "mdy"
    end for
    return "dmy"
end function

' This Roku's region: its account's country, the nearest a Roku has to a
' region setting, else the region of its language ("en_GB"); invalid for
' none. The tests set their own (fmtUseRegion).
function fmtRegion() as dynamic
    g = GetGlobalAA()
    if g.fmtRegionFixed <> invalid then return g.fmtRegionFixed.region
    if g.fmtDeviceRegion = invalid
        device = CreateObject("roDeviceInfo")
        region = fmtRegionOf("-" + httpString(device.GetUserCountryCode()))
        if region = invalid or Len(region) <> 2 then region = fmtRegionOf(device.GetCurrentLocale())
        g.fmtDeviceRegion = { region: region }
    end if
    return g.fmtDeviceRegion.region
end function

' This thread's region from now on (invalid for none), for the tests.
sub fmtUseRegion(region as dynamic)
    GetGlobalAA().fmtRegionFixed = { region: region }
end sub

' Whether the Roku's own clock is set to 24 hours.
function fmtDevice24() as boolean
    g = GetGlobalAA()
    if g.fmtClockFormat = invalid then g.fmtClockFormat = CreateObject("roDeviceInfo").GetClockFormat()
    return g.fmtClockFormat = "24h"
end function

' Whether times are written on a 24-hour clock: as the format says, the
' Roku's (device24) for Automatic.
function fmtUses24Hours(device24 as boolean, format as string) as boolean
    if format = "24" then return true
    if format = "12" then return false
    return device24
end function

' Whether times show on a 12-hour clock now: the Time format picked, else
' the server's default, else as the language tells the time: English on
' the Roku's clock, the other languages (French, Spanish, German, Polish,
' Turkish, Chinese, Japanese and Korean) on 24 hours, whatever a Roku set to
' 12 hours (most are) says.
function fmtTwelveHour() as boolean
    return not fmtUses24Hours(fmtAutomatic24(), fmtTimeFormat())
end function

' Whether Automatic tells the time in 24 hours: English as the Roku's clock
' says, the other languages always.
function fmtAutomatic24() as boolean
    return i18nLanguage() <> "en" or fmtDevice24()
end function

' at's time of day in local time: "9:05 PM", "21:05".
function fmtTimeOfDay(at as dynamic, zone as integer) as string
    date = CreateObject("roDateTime")
    date.FromSeconds(Int(httpNumber(at, 0) + zone))
    return fmtClockText(date.GetHours(), date.GetMinutes(), fmtTwelveHour())
end function

' A time of day: "9:05 PM" on a 12-hour clock ("9:05 p. m.", "下午9:05",
' "午後9:05", "오후 9:05" in the words of the language shown), else "21:05",
' "09:05".
' Japanese counts its hours from 0, as its clocks do: noon is "午後0:00".
function fmtClockText(hours as integer, minutes as integer, twelve as boolean) as string
    if not twelve then return fmtTwo(hours) + ":" + fmtTwo(minutes)
    shown = hours mod 12
    if shown = 0 and i18nLanguage() <> "ja" then shown = 12
    time = shown.ToStr() + ":" + fmtTwo(minutes)
    if hours >= 12 then return t("format.clock.pm", { time: time })
    return t("format.clock.am", { time: time })
end function

' A month's name (1 to 12) as a date says it: short ("Dec", "déc.",
' "Dez.", "gru", "Ara") or whole ("December", "décembre", "Dezember",
' "Aralık", Polish's "grudnia", Spanish's "diciembre" without its "de");
' Chinese's and Japanese's "12月" and Korean's "12월" both.
function fmtMonth(month as integer, whole = false as boolean) as string
    if month < 1 or month > 12 then return ""
    keys = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"]
    if whole then return t("format.date.monthsLong." + keys[month - 1])
    return t("format.date.months." + keys[month - 1])
end function

' A day's weekday, short: "Sat", "sam.", "sáb", "Sa.".
function fmtWeekday(year as integer, month as integer, day as integer) as string
    keys = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"]
    return t("format.date.weekdays." + keys[fmtDayOfWeek(year, month, day)])
end function

' 0 for a Sunday to 6 for a Saturday, by Sakamoto's method: a calendar
' day has no time zone, so no roDateTime.
function fmtDayOfWeek(year as integer, month as integer, day as integer) as integer
    offsets = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4]
    y = year
    if month < 3 then y = y - 1
    return (y + y \ 4 - y \ 100 + y \ 400 + offsets[month - 1] + day) mod 7
end function

' A day (month 1 to 12) as a date format writes it (format: one of
' fmtDateFormats(), "" for the one picked), in form: "full" with the year
' ("5 Dec 2026", "05.12.2026"), "long" with the month's whole name ("5
' December 2026"), "short" without the year ("5 Dec", "05.12."),
' "weekday" with the day of the week and no year ("Sat 5 Dec").
function fmtWriteDate(year as integer, month as integer, day as integer, form as string, format = "" as string) as string
    if format = "" then format = fmtDateFormat()
    style = format
    if style = "auto" and i18nLanguage() = "en" then style = fmtEnglishOrder(fmtRegion())
    whole = form = "full" or form = "long"
    if style = "auto"
        if whole then return t("format.date.monthDayYear", { month: fmtMonth(month, form = "long"), day: day, year: year })
        date = t("format.date.monthDay", { month: fmtMonth(month), day: day })
        if form = "weekday" then return t("format.date.weekdayDate", { weekday: fmtWeekday(year, month, day), date: date })
        return date
    end if
    d = day.ToStr()
    y = year.ToStr()
    dd = fmtTwo(day)
    mm = fmtTwo(month)
    prefix = ""
    if form = "weekday" then prefix = fmtWeekday(year, month, day) + " "
    if style = "dmy"
        name = fmtMonth(month, form = "long")
        if whole then return d + " " + name + " " + y
        return prefix + d + " " + name
    else if style = "mdy"
        name = fmtMonth(month, form = "long")
        if whole then return name + " " + d + ", " + y
        if form = "weekday" then return fmtWeekday(year, month, day) + ", " + name + " " + d
        return name + " " + d
    else if style = "dmy-dots"
        if whole then return dd + "." + mm + "." + y
        return prefix + dd + "." + mm + "."
    else if style = "dmy-slashes"
        if whole then return dd + "/" + mm + "/" + y
        return prefix + dd + "/" + mm
    else if style = "mdy-slashes"
        if whole then return mm + "/" + dd + "/" + y
        return prefix + mm + "/" + dd
    end if
    if whole then return y + "-" + mm + "-" + dd
    return prefix + mm + "-" + dd
end function

' at's day in local time, in form (fmtWriteDate's).
function fmtDateAt(at as dynamic, zone as integer, form as string) as string
    date = CreateObject("roDateTime")
    date.FromSeconds(Int(httpNumber(at, 0) + zone))
    return fmtWriteDate(date.GetYear(), date.GetMonth(), date.GetDayOfMonth(), form)
end function

' Today in local time, in form: Settings' examples.
function fmtToday(form as string, format = "" as string) as string
    date = CreateObject("roDateTime")
    date.ToLocalTime()
    return fmtWriteDate(date.GetYear(), date.GetMonth(), date.GetDayOfMonth(), form, format)
end function

' at's day in local time: "Nov 4" in the year now is in, else "Nov 4,
' 2027" (as the Date format writes them).
function fmtDay(at as dynamic, now as integer, zone as integer) as string
    form = "short"
    if fmtYear(at, zone) <> fmtYear(now, zone) then form = "full"
    return fmtDateAt(at, zone, form)
end function

function fmtYear(at as dynamic, zone as integer) as integer
    date = CreateObject("roDateTime")
    date.FromSeconds(Int(httpNumber(at, 0) + zone))
    return date.GetYear()
end function

' A day as TMDB writes it ("2026-11-04"): "Nov 4" in the year now is in,
' else "Nov 4, 2027"; "" for anything else. A day has no time zone.
function fmtDateText(text as dynamic, now as integer, zone as integer) as string
    re = CreateObject("roRegex", "^([0-9]{4})-([0-9]{2})-([0-9]{2})$", "")
    groups = re.Match(httpString(text))
    if groups.Count() < 4 then return ""
    year = groups[1].ToInt()
    month = groups[2].ToInt()
    day = groups[3].ToInt()
    if month < 1 or month > 12 or day < 1 or day > 31 then return ""
    form = "short"
    if year <> fmtYear(now, zone) then form = "full"
    return fmtWriteDate(year, month, day, form)
end function
