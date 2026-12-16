' The languages the app is in: English, French, Spanish, German, Polish,
' Turkish, Simplified and Traditional Chinese, Japanese and Korean, and the
' words of each, looked up with t().
'
' The words are in locales/<language>/<area>.json, in the format of the
' other apps' catalogs (i18next's: nested keys, {{name}} for values,
' _one, _few, _many and _other for counts). A key is its area and its path:
' t("signin.servers.title") reads servers.title in locales/<language>/
' signin.json. Roku's own tr() follows the device's language only, so it
' can't show the account's; these are read with ParseJson, an area at a
' time, the first time a component (or a task) asks for one of its words,
' and kept in its m until the language changes. A word a language lacks
' shows in English.
'
' The language shown is m.global.language, which the scene sets
' (MainScene.brs); a thread that sets its own with i18nUse (the API task
' for each request, the tests) reads that instead.

function i18nLanguages() as object
    return ["en", "fr", "es", "de", "pl", "tr", "zh-CN", "zh-TW", "ja", "ko"]
end function

' The language Pley has for a tag ("fr-CA", "FR_ca", "fr" → "fr",
' "pl_PL" → "pl", "de_AT" → "de", "tr_TR" → "tr", "zh-Hant" → "zh-TW",
' "zh" → "zh-CN", "ja_JP" → "ja", "ko_KR" → "ko"); "" for none.
function i18nSupported(tag as dynamic) as string
    if GetInterface(tag, "ifString") = invalid then return ""
    parts = LCase(tag.Trim().Replace("_", "-")).Split("-")
    if parts.Count() = 0 then return ""
    base = parts[0]
    ' Chinese is two languages: Traditional by its script or a region that
    ' writes it.
    if base = "zh"
        for each part in parts
            if part = "hant" or part = "tw" or part = "hk" or part = "mo" then return "zh-TW"
        end for
        return "zh-CN"
    end if
    for each language in i18nLanguages()
        if language = base then return language
    end for
    return ""
end function

' The first of the device's languages (tags, its preferred first) that
' Pley has; "" for none.
function i18nDeviceLanguage(tags as dynamic) as string
    if GetInterface(tags, "ifArray") = invalid then return i18nSupported(tags)
    for each tag in tags
        language = i18nSupported(tag)
        if language <> "" then return language
    end for
    return ""
end function

' The language to show, as on the other TVs: the account's, else the one
' picked on this Roku (choice, with the globe before signing in), else the
' Roku's own when Pley has it, else the server's, else English. Anything
' Pley isn't in counts as none (packages/tv/test/fixtures/language.json).
function i18nPick(account as dynamic, server as dynamic, device as dynamic, choice as dynamic) as string
    language = i18nSupported(account)
    if language = "" then language = i18nSupported(choice)
    if language = "" then language = i18nSystem(server, device)
    return language
end function

' What Automatic is with no choice: the Roku's language when Pley has it,
' else the server's, else English.
function i18nSystem(server as dynamic, device as dynamic) as string
    language = i18nDeviceLanguage(device)
    if language = "" then language = i18nSupported(server)
    if language = "" then language = "en"
    return language
end function

' The language to show at a start, before anything is heard: the one shown
' last (kept in the registry), else the Roku's, else English.
function i18nAtStart(shownLast as dynamic, device as dynamic) as string
    language = i18nSupported(shownLast)
    if language = "" then language = i18nSystem("", device)
    return language
end function

' The language to show now, or "" while it waits to hear what it needs:
' signed in, the account's language (GET /api/auth/me), on a server that
' keeps one; on a Roku in a language Pley doesn't have with none picked,
' the server's (GET /api/server), when there is a server. Meanwhile the
' language shown stays, so nothing flashes. facts: { signedIn,
' accountHeard, account, server (its address, "" for none), serverHeard,
' serverLanguage, refused, device, choice }.
function i18nShown(facts as object) as string
    account = ""
    if facts.signedIn = true and not i18nKeepsNone(facts)
        if facts.accountHeard <> true then return ""
        account = facts.account
    end if
    if i18nSupported(account) = "" and i18nSupported(facts.choice) = "" and i18nDeviceLanguage(facts.device) = ""
        if i18nText(facts.server) <> "" and facts.serverHeard <> true then return ""
    end if
    return i18nPick(account, facts.serverLanguage, facts.device, facts.choice)
end function

' Whether the server in use keeps no account's language: a Pley from before
' languages, whose GET /api/server names none (whatever language it names
' counts, one this Roku hasn't too), or one that answered a choice 404 or
' 405 (refused, until another server is in use).
function i18nKeepsNone(facts as object) as boolean
    return facts.refused = true or (facts.serverHeard = true and i18nText(facts.serverLanguage) = "")
end function

' Settings' Language row, as the other TVs have it: { onDevice, automatic,
' current }. A server that keeps an account's language (its GET /api/server
' names one) keeps the choice for the account, on all its devices, and
' Automatic is what this Roku would show (the one picked with the globe,
' else its own, else the server's). On one that keeps none
' (i18nKeepsNone) the row is this Roku's, as the globe picks it, and
' Automatic is the Roku's own language. current: the language chosen, ""
' for Automatic.
function i18nRow(facts as object) as object
    if i18nKeepsNone(facts)
        return { onDevice: true, automatic: i18nSystem(facts.serverLanguage, facts.device), current: i18nSupported(facts.choice) }
    end if
    return { onDevice: false, automatic: i18nPick("", facts.serverLanguage, facts.device, facts.choice), current: i18nSupported(facts.account) }
end function

' The languages to choose from, as a list of choices ({ labels, values,
' current }): "Automatic (Français)", then each language in itself; the
' value "" is Automatic.
function i18nChoices(automatic as string, current as string) as object
    choice = { labels: [t("settings.language.automatic", { language: i18nName(automatic) })], values: [""], current: 0 }
    for each language in i18nLanguages()
        if language = current then choice.current = choice.values.Count()
        choice.labels.Push(i18nName(language))
        choice.values.Push(language)
    end for
    return choice
end function

' The family of type a language is drawn in (Type.brs): Roboto, or for
' Chinese Noto Sans SC or TC, for Japanese Noto Sans JP and for Korean Noto
' Sans KR, which have their characters, each in its own region's forms.
function i18nFontFamily(language as dynamic) as string
    if language = "zh-CN" then return "noto-sc"
    if language = "zh-TW" then return "noto-tc"
    if language = "ja" then return "noto-jp"
    if language = "ko" then return "noto-kr"
    return "roboto"
end function

' The file of a family's weight ("regular", "medium" or "bold") in fonts/:
' "roboto-700". Japanese and Korean have one weight, Medium, for all three:
' Japanese's cut has every kanji of JIS X 0208's first level and Korean's
' every Hangul syllable of KS X 1001, for the server's titles and names,
' and three such cuts would outgrow the package
' (scripts/subset-roku-cjk.py).
function i18nFontFile(family as string, weight as string) as string
    if family = "noto-jp" then return "noto-jp-500"
    if family = "noto-kr" then return "noto-kr-500"
    files = { regular: "400", medium: "500", bold: "700" }
    file = files[weight]
    if file = invalid then file = "400"
    return family + "-" + file
end function

' Whether text has a Chinese, Japanese or Korean character (U+2E80 on),
' which Roboto lacks.
function i18nHasCjk(text as dynamic) as boolean
    if GetInterface(text, "ifString") = invalid then return false
    for i = 1 to Len(text)
        if Asc(Mid(text, i, 1)) >= &h2E80 then return true
    end for
    return false
end function

' What a line of text breaks between, and what joins it again: its words,
' or for Chinese and Japanese, written without spaces, its characters, a
' closing mark staying with the one before it. { words, space }.
function i18nWords(text as string) as object
    words = []
    if Instr(1, text, " ") > 0 or not i18nHasCjk(text)
        for each word in text.Split(" ")
            if word <> "" then words.Push(word)
        end for
        return { words: words, space: " " }
    end if
    for i = 1 to Len(text)
        char = Mid(text, i, 1)
        if words.Count() > 0 and Instr(1, "。、，！？：；）」』", char) > 0
            words.Push(words.Pop() + char)
        else
            words.Push(char)
        end if
    end for
    return { words: words, space: "" }
end function

' text with a full stop at its end, unless it ends one already: "。"
' after Chinese or Japanese writing (CJK punctuation such as 」, kana, a
' CJK character or a full-width form), "." after the rest, Korean among them.
function i18nEndSentence(text as string) as string
    if text = "" then return text
    last = Right(text, 1)
    if Instr(1, ".…!?。！？", last) > 0 then return text
    code = Asc(last)
    if (code >= &h3000 and code <= &h30FF) or (code >= &h3400 and code <= &h9FFF) or (code >= &hFF00 and code <= &hFFEF) then return text + "。"
    return text + "."
end function

' Two sentences one after the other, an empty one left out: a space
' between them, but none after Chinese's or Japanese's "。", "！" or "？",
' which those languages write with no space after them.
function i18nJoinSentences(first as string, second as string) as string
    if first = "" then return second
    if second = "" then return first
    if Instr(1, "。！？", Right(first, 1)) > 0 then return first + second
    return first + " " + second
end function

' Whether text has a Korean letter (Hangul, its syllables or its jamo),
' which only Noto Sans KR of the app's fonts has.
function i18nHasHangul(text as dynamic) as boolean
    if GetInterface(text, "ifString") = invalid then return false
    for i = 1 to Len(text)
        at = Asc(Mid(text, i, 1))
        if (at >= &hAC00 and at <= &hD7FF) or (at >= &h1100 and at <= &h11FF) or (at >= &h3130 and at <= &h318F) then return true
    end for
    return false
end function

' A language's name in itself: "English", "Français", "Español",
' "Deutsch", "Polski", "Türkçe", "简体中文", "繁體中文", "日本語", "한국어".
' The Chinese keys need quotes: a hyphen in a BrightScript name would read
' as a minus.
function i18nName(language as string) as string
    names = { en: "English", fr: "Français", es: "Español", "zh-CN": "简体中文", "zh-TW": "繁體中文", pl: "Polski", de: "Deutsch", tr: "Türkçe", ja: "日本語", ko: "한국어" }
    name = names[language]
    if name = invalid then return language
    return name
end function

' The language the words are shown in now.
function i18nLanguage() as string
    g = GetGlobalAA()
    fixed = g.i18nFixed
    if GetInterface(fixed, "ifString") <> invalid and fixed <> "" then return fixed
    if GetInterface(g.global, "ifSGNodeField") <> invalid
        shown = g.global.language
        if GetInterface(shown, "ifString") <> invalid and shown <> "" then return shown
    end if
    return "en"
end function

' This thread shows its words in language from now on (the API task, for
' each request; the tests); "" goes back to the scene's.
sub i18nUse(language as string)
    GetGlobalAA().i18nFixed = i18nSupported(language)
end sub

' --- Counting ---

' The plural form of n in language, as CLDR has it: English "one" is
' exactly 1, as are German's and Turkish's; French "one" is 0 to 1.99…;
' Spanish "one" is 1. French and Spanish say "many" for a whole number of
' millions (1 000 000, 2 000 000…); Chinese, Japanese and Korean have only
' "other". Polish counts in four: "one" is 1, "few" a whole number ending
' in 2 to 4 but not 12 to 14 (2, 3, 24), "many" every other whole number
' (0, 5, 12, 25), "other" one with a fraction (1,5).
function i18nPluralForm(language as string, n as dynamic) as string
    if language = "zh-CN" or language = "zh-TW" or language = "ja" or language = "ko" then return "other"
    value = i18nNumeric(n)
    if value < 0 then value = -value
    whole = Int(value)
    if language = "en" or language = "de" or language = "tr"
        if value = 1 then return "one"
        return "other"
    end if
    if language = "pl"
        if whole <> value then return "other"
        if whole = 1 then return "one"
        last = whole mod 10
        lastTwo = whole mod 100
        if last >= 2 and last <= 4 and (lastTwo < 12 or lastTwo > 14) then return "few"
        return "many"
    end if
    if language = "fr"
        if whole = 0 or whole = 1 then return "one"
    else if value = 1
        return "one"
    end if
    if whole = value and whole <> 0 and whole mod 1000000 = 0 then return "many"
    return "other"
end function

' --- Numbers ---

' n as the language shown writes it: "12,345" in English, Chinese, Japanese
' and Korean, "12 345" in French and Polish (a no-break space), "12.345" in
' Spanish, German and Turkish; Spanish and Polish group from five digits
' ("1234"), German and Turkish from four ("1.234"). Decimals, when given,
' after "." or "," (a "." in Chinese, Japanese and Korean, a "," in German,
' Polish and Turkish).
function i18nNumber(n as dynamic, decimals = 0 as integer) as string
    value = i18nNumeric(n)
    language = i18nLanguage()
    negative = value < 0
    if negative then value = -value
    scale = 1
    for i = 1 to decimals
        scale = scale * 10
    end for
    ' A whole number stays one: a Float keeps only 7 digits.
    if decimals = 0 and (GetInterface(value, "ifInt") <> invalid or GetInterface(value, "ifLongInt") <> invalid)
        rounded = value
    else
        rounded = Int(value * scale + 0.5)
    end if
    whole = rounded \ scale
    digits = i18nDigits(whole)
    group = ","
    point = "."
    if language = "fr"
        ' A no-break space, not the narrow one French prefers: every Latin font draws U+00A0, while a
        ' Roku's system font may not have U+202F.
        group = Chr(160)
        point = ","
    else if language = "es" or language = "de" or language = "tr"
        group = "."
        point = ","
    else if language = "pl"
        group = Chr(160)
        point = ","
    end if
    if Len(digits) > 4 or (Len(digits) = 4 and language <> "es" and language <> "pl")
        out = ""
        while Len(digits) > 3
            out = group + Right(digits, 3) + out
            digits = Left(digits, Len(digits) - 3)
        end while
        digits = digits + out
    end if
    if decimals > 0
        fraction = i18nDigits(rounded - whole * scale)
        while Len(fraction) < decimals
            fraction = "0" + fraction
        end while
        digits = digits + point + fraction
    end if
    if negative and rounded > 0 then digits = "-" + digits
    return digits
end function

' n when it is a number, else 0.
function i18nNumeric(n as dynamic) as dynamic
    for each kind in ["ifInt", "ifLongInt", "ifFloat", "ifDouble"]
        if GetInterface(n, kind) <> invalid then return n
    end for
    return 0
end function

' A whole number's digits ("12345").
function i18nDigits(whole as dynamic) as string
    if GetInterface(whole, "ifLongInt") <> invalid or GetInterface(whole, "ifInt") <> invalid then return whole.ToStr()
    if whole < 2147483647 and whole > -2147483647 then return Int(whole).ToStr()
    return Str(whole).Trim()
end function

' text in capitals, as the language shown writes them: Turkish's i is İ
' in capitals and its ı is I ("Canlı" → "CANLI", "Diğer gruplar" →
' "DİĞER GRUPLAR"), where UCase gives every i an I whatever the language.
' Turkish's own letters are written in capitals here too, as UCase may
' leave them.
function i18nUpper(text as string) as string
    if i18nLanguage() = "tr"
        capitals = { "i": "İ", "ı": "I", "ç": "Ç", "ğ": "Ğ", "ö": "Ö", "ş": "Ş", "ü": "Ü" }
        for each letter in capitals
            text = text.Replace(letter, capitals[letter])
        end for
    end if
    return UCase(text)
end function

' --- Words ---

' The words of key ("signin.servers.title") in the language shown, with
' values ({ name: "Anna" }) in their {{names}}; with a count among them,
' the plural form it takes. English stands in for words a language lacks;
' the key itself shows when no language has them.
function t(key as string, values = invalid as dynamic) as string
    shown = i18nLanguage()
    g = GetGlobalAA()
    if g.i18nCache = invalid or g.i18nCache.language <> shown then g.i18nCache = { language: shown, areas: {} }
    count = invalid
    if GetInterface(values, "ifAssociativeArray") <> invalid and values.DoesExist("count") then count = values.count
    text = i18nTemplate(shown, key, count)
    if text = invalid and shown <> "en" then text = i18nTemplate("en", key, count)
    if text = invalid then return key
    if values = invalid or Instr(1, text, "{{") = 0 then return text
    return i18nFill(text, values)
end function

' The words of key in language, before their values: the plural form
' count takes when it counts; invalid when language lacks them.
function i18nTemplate(language as string, key as string, count as dynamic) as dynamic
    parts = key.Split(".")
    last = parts.Count() - 1
    if last < 1 then return invalid
    at = i18nArea(language, parts[0])
    for i = 1 to last - 1
        at = at[parts[i]]
        if GetInterface(at, "ifAssociativeArray") = invalid then return invalid
    end for
    leaf = parts[last]
    if count <> invalid
        text = at[leaf + "_" + i18nPluralForm(language, count)]
        if GetInterface(text, "ifString") = invalid then text = at[leaf + "_other"]
        if GetInterface(text, "ifString") <> invalid then return text
    end if
    text = at[leaf]
    if GetInterface(text, "ifString") = invalid then return invalid
    return text
end function

' An area's words in language ({} when it has no such file), read once
' for this component (or thread) until the language shown changes.
function i18nArea(language as string, area as string) as object
    g = GetGlobalAA()
    if g.i18nCache = invalid then g.i18nCache = { language: i18nLanguage(), areas: {} }
    areas = g.i18nCache.areas
    key = language + "/" + area
    words = areas[key]
    if words = invalid
        words = ParseJson(ReadAsciiFile("pkg:/locales/" + key + ".json"))
        if GetInterface(words, "ifAssociativeArray") = invalid then words = {}
        areas[key] = words
    end if
    return words
end function

' text with its {{names}} written in from values, {{name, number}} as the
' language shown writes numbers. A value is written as it is: what it
' holds is never read as a name.
function i18nFill(text as string, values as object) as string
    out = ""
    rest = text
    while true
        openAt = Instr(1, rest, "{{")
        if openAt = 0 then exit while
        closeAt = Instr(openAt + 2, rest, "}}")
        if closeAt = 0 then exit while
        inside = Mid(rest, openAt + 2, closeAt - openAt - 2)
        name = inside.Trim()
        style = ""
        comma = Instr(1, name, ",")
        if comma > 0
            style = Mid(name, comma + 1).Trim()
            name = Left(name, comma - 1).Trim()
        end if
        value = values.Lookup(name)
        if value = invalid
            written = "{{" + inside + "}}"
        else if style = "number" and GetInterface(value, "ifString") = invalid
            written = i18nNumber(value)
        else
            written = i18nText(value)
        end if
        out = out + Left(rest, openAt - 1) + written
        rest = Mid(rest, closeAt + 2)
    end while
    return out + rest
end function

' A value as text: strings as they are, numbers without Str()'s space.
function i18nText(value as dynamic) as string
    if GetInterface(value, "ifString") <> invalid then return value
    if GetInterface(value, "ifInt") <> invalid or GetInterface(value, "ifLongInt") <> invalid then return value.ToStr()
    if GetInterface(value, "ifFloat") <> invalid or GetInterface(value, "ifDouble") <> invalid
        if value = Int(value) then return i18nDigits(value)
        return Str(value).Trim()
    end if
    if GetInterface(value, "ifBoolean") <> invalid
        if value then return "true"
        return "false"
    end if
    return ""
end function
