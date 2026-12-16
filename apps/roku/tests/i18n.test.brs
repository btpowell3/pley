' The language shown and its words (components/lib/I18n.brs). The order
' the language is chosen in is the other TVs' (packages/tv/test/fixtures/
' language.json, which the runner gives as pkg:/fixtures/language.json);
' scripts/locales.mjs checks the catalogs themselves.

function i18nTestFixture() as object
    return ParseJson(ReadAsciiFile("pkg:/fixtures/language.json"))
end function

sub test_i18n_picks_the_language_as_the_other_tvs_do()
    cases = i18nTestFixture().pickLanguage
    tkTrue(cases.Count() > 5, "the fixture's cases")
    for each c in cases
        tkEqual(i18nPick(c.account, c.server, c.device, invalid), c.out, FormatJson(c))
    end for
end sub

sub test_i18n_the_one_picked_on_the_roku_comes_after_the_accounts()
    cases = i18nTestFixture().pickLanguageWithChoice
    tkTrue(cases.Count() > 3, "the fixture's cases")
    for each c in cases
        tkEqual(i18nPick(c.account, c.server, c.device, c.choice), c.out, FormatJson(c))
    end for
end sub

sub test_i18n_tags_match_by_their_language()
    tkEqual(i18nSupported("fr_CA"), "fr", "Roku's own locale")
    tkEqual(i18nSupported("fr-CA"), "fr")
    tkEqual(i18nSupported("ES_mx"), "es")
    tkEqual(i18nSupported("en_US"), "en")
    tkEqual(i18nSupported("zh-CN"), "zh-CN")
    tkEqual(i18nSupported("zh_TW"), "zh-TW")
    tkEqual(i18nSupported("zh-Hans"), "zh-CN")
    tkEqual(i18nSupported("zh_Hant"), "zh-TW")
    tkEqual(i18nSupported("zh-HK"), "zh-TW", "a region that writes traditional characters")
    tkEqual(i18nSupported("zh"), "zh-CN", "Chinese without a script or region")
    tkEqual(i18nSupported("pl"), "pl")
    tkEqual(i18nSupported("pl-PL"), "pl")
    tkEqual(i18nSupported("pl_PL"), "pl", "Roku's own locale")
    tkEqual(i18nSupported("de"), "de")
    tkEqual(i18nSupported("de_AT"), "de", "German of any region")
    tkEqual(i18nSupported("de-CH"), "de")
    tkEqual(i18nSupported("tr"), "tr")
    tkEqual(i18nSupported("tr_TR"), "tr", "Roku's own locale")
    tkEqual(i18nSupported("TR-tr"), "tr")
    tkEqual(i18nSupported("ja"), "ja")
    tkEqual(i18nSupported("ja_JP"), "ja", "Roku's own locale")
    tkEqual(i18nSupported("JA-jp"), "ja")
    tkEqual(i18nSupported("ko"), "ko")
    tkEqual(i18nSupported("ko_KR"), "ko", "Roku's own locale")
    tkEqual(i18nSupported("KO-kr"), "ko")
    tkEqual(i18nSystem("en", "ko_KR"), "ko", "a Roku in Korean")
    tkEqual(i18nSupported("it_IT"), "")
    tkEqual(i18nSupported(""), "")
    tkEqual(i18nSupported(invalid), "")
    tkEqual(i18nDeviceLanguage("es_MX"), "es", "one tag, as Roku gives it")
    tkEqual(i18nSystem("", "it_IT"), "en")
    tkEqual(i18nSystem("es", "it_IT"), "es")
    tkEqual(i18nSystem("es", "fr_CA"), "fr")
    tkEqual(i18nName("fr"), "Français")
    tkEqual(i18nName("es"), "Español")
    tkEqual(i18nName("zh-CN"), "简体中文")
    tkEqual(i18nName("zh-TW"), "繁體中文")
    tkEqual(i18nName("pl"), "Polski")
    tkEqual(i18nName("de"), "Deutsch")
    tkEqual(i18nName("tr"), "Türkçe")
    tkEqual(i18nName("ja"), "日本語")
    tkEqual(i18nSystem("en", "ja_JP"), "ja")
    tkEqual(i18nName("ko"), "한국어")
end sub

sub test_i18n_counts_take_the_plural_form_cldr_gives()
    cases = [
        ["en", 0, "other"], ["en", 1, "one"], ["en", 2, "other"], ["en", 1000000, "other"],
        ["fr", 0, "one"], ["fr", 1, "one"], ["fr", 1.5, "one"], ["fr", 2, "other"], ["fr", 1000000, "many"], ["fr", 3000000, "many"], ["fr", 1000001, "other"],
        ["es", 0, "other"], ["es", 1, "one"], ["es", 1000000, "many"], ["es", 1500000, "other"],
        ["zh-CN", 0, "other"], ["zh-CN", 1, "other"], ["zh-CN", 1000000, "other"],
        ["zh-TW", 2, "other"], ["zh-TW", 1500000, "other"],
        ["pl", 1, "one"], ["pl", 2, "few"], ["pl", 5, "many"], ["pl", 12, "many"], ["pl", 22, "few"], ["pl", 25, "many"],
        ["pl", 0, "many"], ["pl", 4, "few"], ["pl", 11, "many"], ["pl", 14, "many"], ["pl", 21, "many"], ["pl", 104, "few"],
        ["pl", 112, "many"], ["pl", 1000000, "many"], ["pl", 1.5, "other"], ["pl", -3, "few"],
        ["de", 0, "other"], ["de", 1, "one"], ["de", 2, "other"], ["de", 1.5, "other"], ["de", 1000000, "other"],
        ["tr", 0, "other"], ["tr", 1, "one"], ["tr", 2, "other"], ["tr", 1.5, "other"], ["tr", 1000000, "other"],
        ["ja", 0, "other"], ["ja", 1, "other"], ["ja", 2, "other"], ["ja", 1.5, "other"], ["ja", 1000000, "other"],
        ["ko", 0, "other"], ["ko", 1, "other"], ["ko", 2, "other"], ["ko", 1.5, "other"], ["ko", 1000000, "other"]
    ]
    for each c in cases
        tkEqual(i18nPluralForm(c[0], c[1]), c[2], c[0] + " " + Str(c[1]).Trim())
    end for
end sub

sub test_i18n_numbers_are_written_the_languages_way()
    tkEqual(i18nNumber(1234), "1,234")
    tkEqual(i18nNumber(12345678), "12,345,678")
    tkEqual(i18nNumber(7.25, 1), "7.3")
    tkEqual(i18nNumber(-1500), "-1,500")
    i18nUse("fr")
    tkEqual(i18nNumber(12345), "12" + Chr(160) + "345")
    tkEqual(i18nNumber(1234), "1" + Chr(160) + "234")
    tkEqual(i18nNumber(7.5, 1), "7,5")
    i18nUse("es")
    tkEqual(i18nNumber(1234), "1234", "Spanish groups from five digits")
    tkEqual(i18nNumber(12345), "12.345")
    tkEqual(i18nNumber(0.25, 2), "0,25")
    i18nUse("zh-CN")
    tkEqual(i18nNumber(12345), "12,345", "Chinese groups with a comma")
    tkEqual(i18nNumber(7.25, 1), "7.3", "Chinese writes a decimal point")
    i18nUse("zh-TW")
    tkEqual(i18nNumber(12345), "12,345")
    tkEqual(i18nNumber(0.25, 2), "0.25")
    i18nUse("pl")
    tkEqual(i18nNumber(1234), "1234", "Polish groups from five digits")
    tkEqual(i18nNumber(12345), "12" + Chr(160) + "345", "with a no-break space")
    tkEqual(i18nNumber(1234567), "1" + Chr(160) + "234" + Chr(160) + "567")
    tkEqual(i18nNumber(7.4, 1), "7,4", "Polish writes a decimal comma")
    tkEqual(i18nNumber(-12345), "-12" + Chr(160) + "345")
    i18nUse("de")
    tkEqual(i18nNumber(1234), "1.234", "German groups from four digits")
    tkEqual(i18nNumber(1234567), "1.234.567")
    tkEqual(i18nNumber(7.4, 1), "7,4", "German writes a decimal comma")
    tkEqual(i18nNumber(-12345), "-12.345")
    i18nUse("tr")
    tkEqual(i18nNumber(1234), "1.234", "Turkish groups from four digits")
    tkEqual(i18nNumber(1234567), "1.234.567")
    tkEqual(i18nNumber(7.4, 1), "7,4", "Turkish writes a decimal comma")
    tkEqual(i18nNumber(-12345), "-12.345")
    i18nUse("ja")
    tkEqual(i18nNumber(1234), "1,234", "Japanese groups with a comma from four digits")
    tkEqual(i18nNumber(1234567), "1,234,567")
    tkEqual(i18nNumber(7.25, 1), "7.3", "Japanese writes a decimal point")
    i18nUse("ko")
    tkEqual(i18nNumber(1234), "1,234", "Korean groups with a comma from four digits")
    tkEqual(i18nNumber(1234567), "1,234,567")
    tkEqual(i18nNumber(7.4, 1), "7.4", "Korean writes a decimal point")
    tkEqual(i18nNumber(-12345), "-12,345")
    i18nUse("en")
end sub

' Words of a made-up area, in place of the package's.
sub i18nTestWords(shown as string)
    i18nUse(shown)
    GetGlobalAA().i18nCache = {
        language: shown,
        areas: {
            "en/test": { a: "Hello", b: "Only in English", files_one: "{{count}} file", files_other: "{{count}} files", left_one: "one left", left_other: "{{count, number}} left", nested: { deep: "{{name}} has {{n}} of {{ total, number }}" }, missing: "{{gone}} stays" },
            "fr/test": { a: "Bonjour", files_one: "{{count}} fichier", files_many: "{{count, number}} de fichiers", files_other: "{{count}} fichiers" },
            "es/test": { a: "Hola", files_one: "{{count}} archivo", files_other: "{{count}} archivos" },
            "pl/test": { a: "Cześć", files_one: "{{count}} plik", files_few: "{{count, number}} pliki", files_many: "{{count, number}} plików", files_other: "{{count}} pliku" }
        }
    }
end sub

sub test_i18n_words_fall_back_to_english_then_to_their_key()
    i18nTestWords("fr")
    tkEqual(t("test.a"), "Bonjour")
    tkEqual(t("test.b"), "Only in English")
    tkEqual(t("test.c"), "test.c")
    tkEqual(t("nothing"), "nothing", "a key without an area")
    i18nTestWords("en")
    tkEqual(t("test.a"), "Hello")
end sub

sub test_i18n_values_fill_in_by_name()
    i18nTestWords("en")
    tkEqual(t("test.nested.deep", { name: "Ann", n: 1234, total: 5678 }), "Ann has 1234 of 5,678")
    tkEqual(t("test.missing", { name: "Ann" }), "{{gone}} stays")
    tkEqual(t("test.missing"), "{{gone}} stays")
    tkEqual(t("test.nested.deep", { name: "{{n}}", n: 1, total: 2 }), "{{n}} has 1 of 2", "a value is never read as a name")
end sub

sub test_i18n_a_count_picks_its_form()
    i18nTestWords("en")
    tkEqual(t("test.files", { count: 1 }), "1 file")
    tkEqual(t("test.files", { count: 0 }), "0 files")
    tkEqual(t("test.left", { count: 1 }), "one left")
    tkEqual(t("test.left", { count: 1234 }), "1,234 left")
    i18nTestWords("fr")
    tkEqual(t("test.files", { count: 0 }), "0 fichier")
    tkEqual(t("test.files", { count: 2 }), "2 fichiers")
    tkEqual(t("test.files", { count: 1000000 }), "1" + Chr(160) + "000" + Chr(160) + "000 de fichiers")
    tkEqual(t("test.left", { count: 3 }), "3 left", "English's when French lacks the key")
    i18nTestWords("es")
    tkEqual(t("test.files", { count: 1000000 }), "1000000 archivos", "a form the language lacks is its other")
    i18nTestWords("pl")
    tkEqual(t("test.files", { count: 1 }), "1 plik")
    tkEqual(t("test.files", { count: 3 }), "3 pliki")
    tkEqual(t("test.files", { count: 13 }), "13 plików")
    tkEqual(t("test.files", { count: 12345 }), "12" + Chr(160) + "345 plików")
    tkEqual(t("test.left", { count: 2 }), "2 left", "English's when Polish lacks the key")
end sub

' Polish counts in four forms, in the package's words too.
sub test_i18n_polish_counts_in_the_packages_words()
    i18nUse("pl")
    words = []
    for each n in [1, 2, 5, 12, 22, 25]
        words.Push(t("format.counts.movies", { count: n }))
    end for
    tkEqual(words, ["1 film", "2 filmy", "5 filmów", "12 filmów", "22 filmy", "25 filmów"])
    tkEqual(t("browse.counts.episodes", { count: 24 }), "24 odcinki")
    tkEqual(t("requests.counts.requests", { count: 5 }), "5 próśb")
    tkEqual(t("format.counts.artists", { count: 3 }), "3 wykonawców", "people take the many form for few too")
    tkEqual(t("livetv.trouble.people", { count: 1 }), "1 osoba")
    tkEqual(t("format.time.hoursAgo", { count: 1 }), "godzinę temu", "one hour without its number")
    tkEqual(t("format.time.hoursAgo", { count: 23 }), "23 godziny temu")
    tkEqual(t("format.time.inHours", { count: 12 }), "za 12 godzin")
    i18nUse("en")
end sub

' German counts as English does, in one and other.
sub test_i18n_german_counts_in_two_forms()
    i18nUse("de")
    words = []
    for each n in [0, 1, 2, 1234]
        words.Push(t("format.counts.movies", { count: n }))
    end for
    tkEqual(words, ["0 Filme", "1 Film", "2 Filme", "1.234 Filme"])
    tkEqual(t("browse.counts.episodes", { count: 1 }), "1 Folge")
    tkEqual(t("requests.counts.requests", { count: 5 }), "5 Anfragen")
    tkEqual(t("livetv.trouble.people", { count: 2 }), "2 Personen")
    tkEqual(t("format.time.hoursAgo", { count: 1 }), "vor 1 Stunde")
    tkEqual(t("format.time.inDays", { count: 3 }), "in 3 Tagen")
    i18nUse("en")
end sub

' Turkish counts in one and other too, and a noun after a number stays as
' it is: "1 film", "2 film".
sub test_i18n_turkish_counts_in_two_forms()
    i18nUse("tr")
    words = []
    for each n in [0, 1, 2, 1234]
        words.Push(t("format.counts.movies", { count: n }))
    end for
    tkEqual(words, ["0 film", "1 film", "2 film", "1.234 film"])
    tkEqual(t("browse.counts.episodes", { count: 1 }), "1 bölüm")
    tkEqual(t("requests.counts.requests", { count: 5 }), "5 istek")
    tkEqual(t("livetv.trouble.people", { count: 2 }), "2 kişi")
    tkEqual(t("format.time.hoursAgo", { count: 1 }), "1 saat önce")
    tkEqual(t("format.time.inDays", { count: 3 }), "3 gün sonra")
    i18nUse("en")
end sub

' Capitals as the language writes them: Turkish's i is İ, its ı is I.
sub test_i18n_capitals_are_the_languages()
    tkEqual(i18nUpper("Live"), "LIVE")
    tkEqual(i18nUpper("More groups"), "MORE GROUPS")
    i18nUse("tr")
    tkEqual(i18nUpper("Canlı"), "CANLI")
    tkEqual(i18nUpper("Diğer gruplar"), "DİĞER GRUPLAR")
    tkEqual(i18nUpper("Bölgeler"), "BÖLGELER")
    tkEqual(i18nUpper("İzle ışık çiş üç"), "İZLE IŞIK ÇİŞ ÜÇ")
    tkEqual(i18nUpper(t("livetv.categories.moreGroups")), "DİĞER GRUPLAR")
    i18nUse("en")
end sub

' A sentence ends with a full stop in its own script: "。" after Chinese or
' Japanese, "." after the rest, Korean among them.
sub test_i18n_a_sentence_ends_with_its_scripts_full_stop()
    tkEqual(i18nEndSentence("リクエストはオフです"), "リクエストはオフです。")
    tkEqual(i18nEndSentence("请求已关闭"), "请求已关闭。")
    tkEqual(i18nEndSentence("接続できません。"), "接続できません。")
    tkEqual(i18nEndSentence("요청이 꺼져 있습니다"), "요청이 꺼져 있습니다.")
    tkEqual(i18nEndSentence("Requests are off"), "Requests are off.")
    tkEqual(i18nEndSentence("Done!"), "Done!")
    tkEqual(i18nEndSentence(""), "")
end sub

' Sentences follow Chinese's and Japanese's full stops with no space, the
' rest with one.
sub test_i18n_sentences_follow_a_cjk_full_stop_with_no_space()
    tkEqual(i18nJoinSentences("この動画はこのRokuでは再生できません。", "コーデックに対応していません。"), "この動画はこのRokuでは再生できません。コーデックに対応していません。")
    tkEqual(i18nJoinSentences("请求已关闭！", "稍后再试。"), "请求已关闭！稍后再试。")
    tkEqual(i18nJoinSentences("This video doesn't play on this Roku.", "Its codec isn't supported."), "This video doesn't play on this Roku. Its codec isn't supported.")
    tkEqual(i18nJoinSentences("Disk full.", "後でもう一度お試しください。"), "Disk full. 後でもう一度お試しください。")
    tkEqual(i18nJoinSentences("", "稍后再试。"), "稍后再试。")
    tkEqual(i18nJoinSentences("Requests are off.", ""), "Requests are off.")
end sub

sub test_i18n_the_package_words_are_read_in_the_language_shown()
    tkEqual(t("common.actions.cancel"), "Cancel")
    i18nUse("fr")
    tkEqual(t("common.actions.cancel"), "Annuler")
    i18nUse("es")
    tkEqual(t("common.actions.cancel"), "Cancelar")
    i18nUse("pl")
    tkEqual(t("common.actions.cancel"), "Anuluj")
    i18nUse("de")
    tkEqual(t("common.actions.cancel"), "Abbrechen")
    i18nUse("tr")
    tkEqual(t("common.actions.cancel"), "İptal")
    i18nUse("it")
    tkEqual(i18nLanguage(), "en", "a language Pley isn't in")
end sub

' What the scene knows: a Roku in French, not signed in, no server.
function i18nTestFacts(more as object) as object
    facts = { signedIn: false, accountHeard: false, account: "", server: "", serverHeard: false, serverLanguage: "", refused: false, device: "fr_CA", choice: "" }
    facts.Append(more)
    return facts
end function

sub test_i18n_a_start_shows_the_language_shown_last()
    tkEqual(i18nAtStart("es", "fr_CA"), "es")
    tkEqual(i18nAtStart("", "fr_CA"), "fr", "the first start: the Roku's")
    tkEqual(i18nAtStart("it", "it_IT"), "en", "neither known: English")
end sub

sub test_i18n_the_language_waits_for_what_picks_it()
    tkEqual(i18nShown(i18nTestFacts({})), "fr", "no server: the Roku's")
    tkEqual(i18nShown(i18nTestFacts({ signedIn: true, server: "http://nas:7539", serverHeard: true, serverLanguage: "en" })), "", "signed in: the account first")
    tkEqual(i18nShown(i18nTestFacts({ signedIn: true, accountHeard: true, account: "es", server: "http://nas:7539" })), "es", "the account's, the server unheard")
    tkEqual(i18nShown(i18nTestFacts({ signedIn: true, accountHeard: true, account: "", server: "http://nas:7539" })), "fr", "Automatic: the Roku's, which needs no server")
    tkEqual(i18nShown(i18nTestFacts({ device: "it_IT", server: "http://nas:7539" })), "", "a Roku in Italian waits for the server")
    tkEqual(i18nShown(i18nTestFacts({ device: "it_IT", server: "http://nas:7539", serverHeard: true, serverLanguage: "es" })), "es")
    tkEqual(i18nShown(i18nTestFacts({ device: "it_IT", server: "http://nas:7539", choice: "en" })), "en", "the one picked here needs no server")
    tkEqual(i18nShown(i18nTestFacts({ device: "it_IT", server: "http://nas:7539", serverHeard: true, serverLanguage: "" })), "en", "a server from before languages: English")
    tkEqual(i18nShown(i18nTestFacts({ signedIn: false, accountHeard: true, account: "es", choice: "en" })), "en", "signed out, the account counts no more")
end sub

sub test_i18n_the_settings_row_is_the_accounts_where_the_server_keeps_one()
    row = i18nRow(i18nTestFacts({ signedIn: true, accountHeard: true, account: "es", serverHeard: true, serverLanguage: "en", choice: "en" }))
    tkFalse(row.onDevice)
    tkEqual(row.current, "es")
    tkEqual(row.automatic, "en", "Automatic: the one picked with the globe")
    row = i18nRow(i18nTestFacts({ signedIn: true, accountHeard: true, account: "", serverLanguage: "es" }))
    tkFalse(row.onDevice, "a server not heard yet is asked")
    tkEqual(row.current, "")
    tkEqual(row.automatic, "fr", "the Roku's")
    row = i18nRow(i18nTestFacts({ signedIn: true, accountHeard: true, serverHeard: true, serverLanguage: "", choice: "es" }))
    tkTrue(row.onDevice, "a Pley from before languages names none")
    tkEqual(row.current, "es")
    tkEqual(row.automatic, "fr", "Automatic: the Roku's own, never the choice")
    row = i18nRow(i18nTestFacts({ device: "it_IT", signedIn: true, accountHeard: true, serverHeard: true, serverLanguage: "es", refused: true }))
    tkTrue(row.onDevice, "refused with a 404 or a 405")
    tkEqual(row.automatic, "es", "a Roku in Italian: the server's")
    row = i18nRow(i18nTestFacts({ signedIn: true, accountHeard: true, serverHeard: true, serverLanguage: "de" }))
    tkFalse(row.onDevice, "a later Pley in a language the Roku hasn't still keeps the account's")
end sub

' On a server that keeps no account's language, the one picked on the Roku
' shows at once: nothing of the account is waited for.
sub test_i18n_a_server_that_keeps_none_waits_for_no_account()
    server = "http://nas:7539"
    facts = i18nTestFacts({ signedIn: true, server: server, serverHeard: true, serverLanguage: "", choice: "es" })
    tkEqual(i18nShown(facts), "es", "a Pley from before languages")
    facts = i18nTestFacts({ signedIn: true, server: server, serverHeard: true, serverLanguage: "en", refused: true, choice: "es" })
    tkEqual(i18nShown(facts), "es", "one that answered a choice 404")
    facts = i18nTestFacts({ signedIn: true, server: server, serverHeard: true, serverLanguage: "de", choice: "es" })
    tkEqual(i18nShown(facts), "", "one that keeps an account's: its language first")
end sub

sub test_i18n_the_choices_name_automatic_and_each_language_in_itself()
    choice = i18nChoices("fr", "")
    tkEqual(choice.labels, ["Automatic (Français)", "English", "Français", "Español", "Deutsch", "Polski", "Türkçe", "简体中文", "繁體中文", "日本語", "한국어"])
    tkEqual(choice.values, ["", "en", "fr", "es", "de", "pl", "tr", "zh-CN", "zh-TW", "ja", "ko"])
    tkEqual(choice.current, 0)
    i18nUse("es")
    choice = i18nChoices("en", "es")
    tkEqual(choice.labels[0], "Automático (English)")
    tkEqual(choice.current, 3)
    choice = i18nChoices("en", "zh-TW")
    tkEqual(choice.current, 8, "Traditional Chinese's place in the settings")
    tkEqual(choice.labels[8], "繁體中文")
    i18nUse("pl")
    choice = i18nChoices("pl", "pl")
    tkEqual(choice.labels[0], "Automatycznie (Polski)")
    tkEqual(choice.current, 5, "Polish's place in the settings")
    tkEqual(choice.labels[5], "Polski")
    i18nUse("de")
    choice = i18nChoices("de", "de")
    tkEqual(choice.labels[0], "Automatisch (Deutsch)")
    tkEqual(choice.current, 4, "German comes after Spanish")
    tkEqual(choice.labels[4], "Deutsch")
    i18nUse("tr")
    choice = i18nChoices("tr", "tr")
    tkEqual(choice.labels[0], "Otomatik (Türkçe)")
    tkEqual(choice.current, 6, "Turkish comes after Polish")
    tkEqual(choice.labels[6], "Türkçe")
    i18nUse("ja")
    choice = i18nChoices("ja", "ja")
    tkEqual(choice.labels[0], "自動（日本語）")
    tkEqual(choice.current, 9, "Japanese comes after the Chinese ones")
    tkEqual(choice.labels[9], "日本語")
    tkEqual(choice.labels[1], "English", "the others keep their own names")
    i18nUse("ko")
    choice = i18nChoices("ko", "ko")
    tkEqual(choice.labels[0], "자동(한국어)")
    tkEqual(choice.current, 10, "Korean comes after Japanese")
    tkEqual(choice.labels[10], "한국어")
    tkEqual(choice.labels[9], "日本語", "the others keep their own names")
end sub

sub test_i18n_errors_and_sign_in_speak_the_language_shown()
    tkEqual(httpStatusSentence(500), "The server couldn't answer (HTTP 500).")
    i18nUse("fr")
    tkEqual(httpStatusSentence(500), "Le serveur n’a pas pu répondre (HTTP 500).")
    tkEqual(httpAnswer(0, "").message, "Le serveur est injoignable.")
    tkEqual(profNeedsLabel("password"), "Mot de passe")
    tkEqual(authSwitchOutcome(400, "{""error"":""invalid_grant"",""reason"":""wrong_pin""}").message, "Code PIN incorrect.")
    i18nUse("es")
    tkEqual(authDeviceRefusal(429, ""), "Hay demasiados inicios de sesión esperando en este servidor: vuelve a intentarlo en unos minutos.")
    tkEqual(profStartAsLabel([], 3), "Último perfil usado")
    i18nUse("pl")
    tkEqual(httpStatusSentence(500), "Serwer nie mógł odpowiedzieć (HTTP 500).")
    tkEqual(profNeedsLabel("password"), "Hasło")
    tkEqual(authSwitchOutcome(400, "{""error"":""invalid_grant"",""reason"":""wrong_pin""}").message, "Nieprawidłowy PIN.")
    i18nUse("de")
    tkEqual(httpStatusSentence(500), "Der Server konnte nicht antworten (HTTP 500).")
    tkEqual(profNeedsLabel("password"), "Passwort")
    tkEqual(authSwitchOutcome(400, "{""error"":""invalid_grant"",""reason"":""wrong_pin""}").message, "Falsche PIN.")
    i18nUse("tr")
    tkEqual(httpStatusSentence(500), "Sunucu yanıt veremedi (HTTP 500).")
    tkEqual(httpAnswer(0, "").message, "Sunucuya ulaşılamıyor.")
    tkEqual(profNeedsLabel("password"), "Parola")
    tkEqual(authSwitchOutcome(400, "{""error"":""invalid_grant"",""reason"":""wrong_pin""}").message, "Yanlış PIN.")
    i18nUse("ja")
    tkEqual(httpStatusSentence(500), "サーバーが応答できませんでした（HTTP 500）。")
    tkEqual(httpAnswer(0, "").message, "サーバーに接続できません。")
    tkEqual(profNeedsLabel("password"), "パスワード")
    tkEqual(authSwitchOutcome(400, "{""error"":""invalid_grant"",""reason"":""wrong_pin""}").message, "PINが違います。")
    i18nUse("ko")
    tkEqual(httpStatusSentence(500), "서버가 응답하지 못했습니다(HTTP 500).")
    tkEqual(httpAnswer(0, "").message, "서버에 연결할 수 없습니다.")
    tkEqual(profNeedsLabel("password"), "비밀번호")
    tkEqual(authSwitchOutcome(400, "{""error"":""invalid_grant"",""reason"":""wrong_pin""}").message, "PIN이 틀렸습니다.")
end sub

sub test_i18n_chinese_has_a_family_of_type_of_its_own()
    tkEqual(i18nFontFamily("zh-CN"), "noto-sc")
    tkEqual(i18nFontFamily("zh-TW"), "noto-tc")
    tkEqual(i18nFontFamily("fr"), "roboto")
    tkEqual(i18nFontFamily("pl"), "roboto", "Roboto has every Polish letter")
    tkEqual(i18nFontFamily("de"), "roboto", "and every German one")
    tkEqual(i18nFontFamily("tr"), "roboto", "and every Turkish one")
    tkEqual(i18nFontFamily("ja"), "noto-jp", "Japanese in Japan's forms")
    tkEqual(i18nFontFile("roboto", "bold"), "roboto-700")
    tkEqual(i18nFontFile("noto-sc", "regular"), "noto-sc-400")
    tkEqual(i18nFontFile("noto-tc", "medium"), "noto-tc-500")
    ' Japanese has one weight, its cut wide enough for the server's titles.
    tkEqual(i18nFontFile("noto-jp", "regular"), "noto-jp-500")
    tkEqual(i18nFontFile("noto-jp", "bold"), "noto-jp-500")
    tkTrue(i18nHasCjk("日本語"))
    tkTrue(i18nHasCjk("ライブTV"), "katakana")
    tkEqual(i18nFontFamily("ko"), "noto-kr", "Korean has one of its own too")
    ' Korean has one weight, its cut wide enough for the server's titles.
    tkEqual(i18nFontFile("noto-kr", "regular"), "noto-kr-500")
    tkEqual(i18nFontFile("noto-kr", "bold"), "noto-kr-500")
    tkEqual(i18nFontFamily(invalid), "roboto")
    tkTrue(i18nHasCjk("简体中文"))
    tkTrue(i18nHasCjk("Movies 電影"), "among Latin letters")
    tkFalse(i18nHasCjk("Español"), "Latin-1 isn't")
    tkFalse(i18nHasCjk("Zażółć gęślą jaźń „Polski” – Wczytywanie…"), "nor Polish, its quotes and dashes")
    tkFalse(i18nHasCjk("Größe „Ärger“ übel – Wird geladen…"), "nor German")
    tkFalse(i18nHasCjk("Çığ İşçi öğün “Türkçe” – Yükleniyor…"), "nor Turkish")
    tkFalse(i18nHasCjk(invalid))
    ' Hangul is drawn in Noto Sans KR, which only it of the app's fonts has.
    tkTrue(i18nHasCjk("한국어"))
    tkTrue(i18nHasHangul("한국어"))
    tkTrue(i18nHasHangul("Pley 설정"), "among Latin letters")
    tkFalse(i18nHasHangul("简体中文"), "Chinese isn't")
    tkFalse(i18nHasHangul("Çığ İşçi öğün “Türkçe” – Yükleniyor…"))
    tkFalse(i18nHasHangul(invalid))
end sub

sub test_a_line_breaks_between_words_or_chinese_and_japanese_characters()
    tkEqual(i18nWords("Subtitles will  look"), { words: ["Subtitles", "will", "look"], space: " " })
    tkEqual(i18nWords("자막이 이렇게"), { words: ["자막이", "이렇게"], space: " " }, "Korean has spaces")
    tkEqual(i18nWords("字幕です。"), { words: ["字", "幕", "で", "す。"], space: "" }, "no line starts with 。")
    tkEqual(i18nWords(""), { words: [], space: " " })
end sub
