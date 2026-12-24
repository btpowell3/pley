use std::collections::{BTreeMap, BTreeSet};

use pley_base::Product;
use pley_base::product::with_product;
use serde_json::Value;

use crate::numbers::{group, write_decimal};
use crate::{
    CATALOGS, Language, catalog, count, fill, of_system, pick, plural, plural_forms, supported, t, with_language,
};

/// The order the TV apps choose the language in (packages/tv/test/fixtures/language.json), which
/// the Samsung apps' tests read too.
const FIXTURE: &str = include_str!("../../../../../packages/tv/test/fixtures/language.json");

fn text(v: &Value) -> Option<&str> {
    v.as_str()
}

fn device(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

#[test]
fn the_language_is_picked_in_the_shared_order() {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let cases = fixture["pickLanguage"].as_array().unwrap();
    assert!(!cases.is_empty());
    for c in cases {
        let out = pick(text(&c["account"]), None, text(&c["server"]), &device(&c["device"]));
        assert_eq!(out.code(), c["out"].as_str().unwrap(), "{c}");
    }
    let cases = fixture["pickLanguageWithChoice"].as_array().unwrap();
    assert!(!cases.is_empty());
    for c in cases {
        let out = pick(text(&c["account"]), text(&c["choice"]), text(&c["server"]), &device(&c["device"]));
        assert_eq!(out.code(), c["out"].as_str().unwrap(), "{c}");
    }
}

#[test]
fn automatic_is_the_tvs_language_else_the_servers_else_english() {
    assert_eq!(of_system(Some("es"), &["fr-CA".into()]), Language::Fr);
    assert_eq!(of_system(Some("es"), &["it-IT".into()]), Language::Es);
    assert_eq!(of_system(None, &["it-IT".into()]), Language::En);
    assert_eq!(of_system(Some("pt"), &[]), Language::En);
}

#[test]
fn chinese_tags_pick_the_right_language() {
    assert_eq!(supported(Some("zh-CN")), Some(Language::ZhCn));
    assert_eq!(supported(Some("zh-TW")), Some(Language::ZhTw));
    assert_eq!(supported(Some("zh-cn")), Some(Language::ZhCn));
    assert_eq!(supported(Some("ZH_tw")), Some(Language::ZhTw));
    assert_eq!(supported(Some("zh-Hans")), Some(Language::ZhCn));
    assert_eq!(supported(Some("zh_Hant")), Some(Language::ZhTw));
    assert_eq!(supported(Some("zh-HK")), Some(Language::ZhTw));
    assert_eq!(supported(Some("zh-MO")), Some(Language::ZhTw));
    assert_eq!(supported(Some("zh")), Some(Language::ZhCn));
    assert_eq!(supported(Some("zh-SG")), Some(Language::ZhCn));
}

#[test]
fn polish_tags_pick_polish() {
    for tag in ["pl", "pl-PL", "pl_PL", "PL", "pl_PL.UTF-8"] {
        assert_eq!(supported(Some(tag)), Some(Language::Pl), "{tag}");
    }
    assert_eq!(of_system(Some("en"), &["pl-PL".into()]), Language::Pl);
    assert_eq!((Language::Pl.code(), Language::Pl.name(), Language::Pl.letters()), ("pl", "Polski", "PL"));
}

#[test]
fn german_tags_pick_german() {
    for tag in ["de", "de-DE", "de_AT", "DE", "de_CH.UTF-8"] {
        assert_eq!(supported(Some(tag)), Some(Language::De), "{tag}");
    }
    assert_eq!(of_system(Some("en"), &["de-DE".into()]), Language::De);
    assert_eq!((Language::De.code(), Language::De.name(), Language::De.letters()), ("de", "Deutsch", "DE"));
}

#[test]
fn turkish_tags_pick_turkish() {
    for tag in ["tr", "tr-TR", "tr_CY", "TR", "tr_TR.UTF-8"] {
        assert_eq!(supported(Some(tag)), Some(Language::Tr), "{tag}");
    }
    assert_eq!(of_system(Some("en"), &["tr-TR".into()]), Language::Tr);
    assert_eq!((Language::Tr.code(), Language::Tr.name(), Language::Tr.letters()), ("tr", "Türkçe", "TR"));
}

#[test]
fn japanese_tags_pick_japanese() {
    for tag in ["ja", "ja-JP", "ja_JP", "JA", "ja_JP.UTF-8"] {
        assert_eq!(supported(Some(tag)), Some(Language::Ja), "{tag}");
    }
    assert_eq!(of_system(Some("en"), &["ja-JP".into()]), Language::Ja);
    assert_eq!((Language::Ja.code(), Language::Ja.name(), Language::Ja.letters()), ("ja", "日本語", "JA"));
    // In the lists right after the Chinese ones.
    assert_eq!(Language::ALL[8], Language::Ja);
    assert_eq!(Language::ALL[7], Language::ZhTw);
}

#[test]
fn korean_tags_pick_korean() {
    for tag in ["ko", "ko-KR", "ko_KR", "KO", "ko_KR.UTF-8", "ko-Kore-KR"] {
        assert_eq!(supported(Some(tag)), Some(Language::Ko), "{tag}");
    }
    assert_eq!(of_system(Some("en"), &["ko-KR".into()]), Language::Ko);
    assert_eq!(pick(None, None, Some("ko"), &["it-IT".into()]), Language::Ko);
    assert_eq!((Language::Ko.code(), Language::Ko.name(), Language::Ko.letters()), ("ko", "한국어", "KO"));
    // Korean comes last in the lists, after Japanese.
    assert_eq!(Language::ALL.last(), Some(&Language::Ko));
    assert_eq!(Language::ALL[8], Language::Ja);
}

#[test]
fn turkish_capitals_keep_the_dotted_and_the_dotless_i_apart() {
    use crate::case::{lower_in, upper_in};
    assert_eq!(upper_in(Language::Tr, "Diğer gruplar"), "DİĞER GRUPLAR");
    assert_eq!(upper_in(Language::Tr, "ışık ve iz"), "IŞIK VE İZ");
    assert_eq!(lower_in(Language::Tr, "IŞIK VE İZ"), "ışık ve iz");
    // Every other language keeps Unicode's own mappings.
    assert_eq!(upper_in(Language::En, "more groups"), "MORE GROUPS");
    assert_eq!(upper_in(Language::De, "straße"), "STRASSE");
    assert_eq!(lower_in(Language::En, "IN"), "in");
    with_language(Language::Tr, || {
        assert_eq!(crate::upper("Bölgeler"), "BÖLGELER");
        assert_eq!(crate::upper_first("istek reddedildi"), "İstek reddedildi");
        assert_eq!(crate::lower_first("Işık yok"), "ışık yok");
        assert_eq!(crate::lower_first("İstek"), "istek");
        assert_eq!(crate::upper_first(""), "");
    });
    with_language(Language::En, || {
        assert_eq!(crate::upper_first("it failed"), "It failed");
        assert_eq!(crate::lower_first("It failed"), "it failed");
    });
    // Finding words takes the dotted and the dotless i alike, whatever the language shown.
    for text in ["İSTANBUL", "Istanbul", "istanbul", "ıstanbul"] {
        assert_eq!(crate::caseless(text), "istanbul", "{text}");
    }
    assert_eq!(crate::caseless("İngilizce Yorum"), "ingilizce yorum");
}

/// Every catalog's words by their whole key.
fn words_of(language: &str) -> std::collections::HashMap<String, String> {
    let mut words = std::collections::HashMap::new();
    for (code, area, json) in CATALOGS {
        if *code == language {
            let value: Value = serde_json::from_str(json).unwrap_or_else(|e| panic!("locales/{code}/{area}.json: {e}"));
            assert!(value.is_object(), "locales/{code}/{area}.json is an object");
            crate::flatten(area, &value, &mut words);
        }
    }
    words
}

/// A key's base, and its plural form when it has one: `a.b_one` → (`a.b`, Some("one")).
fn split_plural(key: &str) -> (&str, Option<&str>) {
    for form in ["zero", "one", "two", "few", "many", "other"] {
        if let Some(base) = key.strip_suffix(&format!("_{form}")) {
            return (base, Some(form));
        }
    }
    (key, None)
}

/// The names of a text's `{{…}}`, sorted.
fn names(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(open) = rest.find("{{") {
        let Some(close) = rest[open + 2..].find("}}") else { break };
        out.insert(rest[open + 2..open + 2 + close].split(',').next().unwrap().trim().to_string());
        rest = &rest[open + 2 + close + 2..];
    }
    out
}

#[test]
fn every_language_has_every_word_with_the_same_values() {
    let english = words_of("en");
    assert!(!english.is_empty());
    let areas = |code: &str| -> BTreeSet<&str> { CATALOGS.iter().filter(|c| c.0 == code).map(|c| c.1).collect() };
    for language in Language::ALL.into_iter().filter(|l| *l != Language::En) {
        let code = language.code();
        assert_eq!(areas(code), areas("en"), "{code} has the same areas as English");
        let words = words_of(code);
        // Counted keys: each language's own forms.
        let counted: BTreeSet<&str> =
            english.keys().filter_map(|k| split_plural(k).1.map(|_| split_plural(k).0)).collect();
        for base in &counted {
            let english_names: BTreeSet<String> =
                plural_forms(Language::En).iter().flat_map(|f| names(&english[&format!("{base}_{f}")])).collect();
            for form in plural_forms(language) {
                let key = format!("{base}_{form}");
                let text = words.get(&key).unwrap_or_else(|| panic!("{code} has no {key}"));
                let own = names(text);
                assert!(own.is_subset(&english_names), "{code} {key}: {own:?} against {english_names:?}");
                // Every form but "one" writes the number; "one" may say it in words.
                if *form != "one" {
                    assert_eq!(own, names(&english[&format!("{base}_other")]), "{code} {key}");
                }
            }
        }
        for (key, english_text) in &english {
            if split_plural(key).1.is_some() {
                continue;
            }
            let text = words.get(key).unwrap_or_else(|| panic!("{code} has no {key}"));
            assert_eq!(names(text), names(english_text), "{code} {key}");
        }
        for key in words.keys() {
            let base = split_plural(key).0;
            assert!(english.contains_key(key) || counted.contains(base), "{code} has {key}, which English hasn't");
        }
    }
}

/// Pley for Xbox's own words are for words the interface has, with the same values.
#[test]
fn xbox_has_its_own_words_for_the_interfaces() {
    // Whether some language says it another way there: "the Xbox" is feminine in German, so a
    // word English says alike needs one of its own.
    let mut differs = BTreeMap::<String, bool>::new();
    for language in Language::ALL {
        let words = crate::read(language);
        for (key, text) in words.iter().filter_map(|(k, t)| Some((k.strip_prefix("xbox.")?, t))) {
            let shared = words.get(key).unwrap_or_else(|| panic!("{} has xbox.{key}, but no {key}", language.code()));
            assert_eq!(names(text), names(shared), "{} {key}", language.code());
            *differs.entry(key.to_owned()).or_default() |= text != shared;
        }
    }
    assert!(!differs.is_empty());
    for (key, differs) in &differs {
        assert!(differs, "every language says {key} alike everywhere");
    }
    assert_eq!(t!("signin.servers.forgetHint"), "Hold OK on a saved server to forget it.");
    with_product(Product::Xbox, || {
        assert_eq!(t!("signin.servers.forgetHint"), "Hold A on a saved server to forget it.");
        assert_eq!(t!("signin.servers.title"), "Choose your server");
        assert_eq!(crate::lookup("xbox.signin.servers.forgetHint"), None);
    });
}

#[test]
fn french_spanish_polish_german_and_turkish_are_punctuated_as_they_write() {
    for language in ["fr", "es", "pl", "de", "tr"] {
        for (key, text) in &words_of(language) {
            assert!(!text.contains('\''), "{language} {key} uses a straight apostrophe: {text}");
            assert!(!text.contains("..."), "{language} {key} writes three points rather than …: {text}");
        }
    }
    // French sets its double punctuation apart with a no-break space, never one a line could
    // break at.
    for (key, text) in &words_of("fr") {
        for mark in [" ?", " !", " :", " ;", "« ", " »"] {
            assert!(!text.contains(mark), "fr {key}: a breaking space in \"{mark}\": {text}");
        }
    }
    // Polish quotes „so”, with «so» inside, and sets no space before its double punctuation.
    for (key, text) in &words_of("pl") {
        assert!(!text.contains(['"', '“']), "pl {key} quotes as English does: {text}");
        assert_eq!(text.matches('„').count(), text.matches('”').count(), "pl {key}: {text}");
        for mark in [" ?", " !", " :", " ;"] {
            assert!(!text.contains(mark), "pl {key}: a space before \"{}\": {text}", mark.trim());
        }
    }
    // German quotes „so“ and sets no space before its double punctuation either.
    for (key, text) in &words_of("de") {
        assert!(!text.contains(['"', '”']), "de {key} quotes as English or Polish does: {text}");
        assert_eq!(text.matches('„').count(), text.matches('“').count(), "de {key}: {text}");
        for mark in [" ?", " !", " :", " ;"] {
            assert!(!text.contains(mark), "de {key}: a space before \"{}\": {text}", mark.trim());
        }
    }
    // Turkish quotes “so”, as English does, and sets no space before its double punctuation. Its
    // suffixes never hang on a value that goes in ("{{name}}’in"): the value's last vowel picks
    // the suffix, which the words can't know.
    for (key, text) in &words_of("tr") {
        assert!(!text.contains(['"', '„']), "tr {key} quotes as Polish or German does: {text}");
        assert_eq!(text.matches('“').count(), text.matches('”').count(), "tr {key}: {text}");
        for mark in [" ?", " !", " :", " ;"] {
            assert!(!text.contains(mark), "tr {key}: a space before \"{}\": {text}", mark.trim());
        }
        assert!(!text.contains("}}’") && !text.contains("”’"), "tr {key}: a suffix on a value: {text}");
    }
}

#[test]
fn japanese_is_punctuated_as_it_writes() {
    // Japanese quotes 「so」, writes … rather than three points, and has no apostrophe.
    for (key, text) in &words_of("ja") {
        assert!(!text.contains(['"', '“', '”', '\'']), "ja {key} quotes as English does: {text}");
        assert!(!text.contains("..."), "ja {key} writes three points rather than …: {text}");
        assert_eq!(text.matches('「').count(), text.matches('」').count(), "ja {key}: {text}");
    }
}

#[test]
fn korean_is_punctuated_as_it_writes() {
    // Korean quotes “so”, writes … for three points, and hangs no particle on a value that goes in
    // ("{{name}}을"), nor "to be" ("{{name}}이라는", 라는, 이고, 이나, 이에요, 예요): whether the
    // value ends in a vowel or a consonant picks them, which the words can't know.
    for (key, text) in &words_of("ko") {
        assert!(!text.contains(['"', '\'', '„']), "ko {key} quotes as another language does: {text}");
        assert_eq!(text.matches('“').count(), text.matches('”').count(), "ko {key}: {text}");
        assert!(!text.contains("..."), "ko {key} writes three points rather than …: {text}");
        assert!(!particle_on_value(text), "ko {key}: a particle on a value: {text}");
    }
}

/// Whether a Korean text has a particle right after a value, as every app's check has it:
/// `\}\}[”’]?(?:이|라는|라고|예요|(?:은|는|가|을|를|과|와|으로|로)(?![가-힣]))`.
fn particle_on_value(text: &str) -> bool {
    let syllable = |c: Option<char>| c.is_some_and(|c| ('가'..='힣').contains(&c));
    text.match_indices("}}").any(|(at, end)| {
        let after = &text[at + end.len()..];
        let after = after.strip_prefix(['”', '’']).unwrap_or(after);
        ["이", "라는", "라고", "예요"].iter().any(|form| after.starts_with(form))
            || ["은", "는", "가", "을", "를", "과", "와", "으로", "로"]
                .iter()
                .any(|particle| after.strip_prefix(*particle).is_some_and(|rest| !syllable(rest.chars().next())))
    })
}

#[test]
fn a_particle_on_a_value_is_found() {
    for text in [
        "{{name}}을 재생",
        "“{{name}}”은",
        "{{name}}이라는",
        "{{name}}라는",
        "{{n}}이고",
        "{{n}}이나",
        "{{name}}이에요",
    ] {
        assert!(particle_on_value(text), "{text}");
    }
    for text in ["{{n}}가지", "{{count}}개", "{{name}} 재생", "로그인됨: {{name}}", "{{n}}로그"] {
        assert!(!particle_on_value(text), "{text}");
    }
}

#[test]
fn plural_forms_follow_cldr() {
    assert_eq!(plural(Language::En, 0), "other");
    assert_eq!(plural(Language::En, 1), "one");
    assert_eq!(plural(Language::En, 2), "other");
    assert_eq!(plural(Language::En, 1_000_000), "other");
    assert_eq!(plural(Language::Fr, 0), "one");
    assert_eq!(plural(Language::Fr, 1), "one");
    assert_eq!(plural(Language::Fr, 2), "other");
    assert_eq!(plural(Language::Fr, 1_000_000), "many");
    assert_eq!(plural(Language::Fr, 2_000_000), "many");
    assert_eq!(plural(Language::Fr, 1_000_001), "other");
    assert_eq!(plural(Language::Es, 0), "other");
    assert_eq!(plural(Language::Es, 1), "one");
    assert_eq!(plural(Language::Es, 3_000_000), "many");
    assert_eq!(plural(Language::ZhCn, 0), "other");
    assert_eq!(plural(Language::ZhCn, 1), "other");
    assert_eq!(plural(Language::ZhCn, 2), "other");
    assert_eq!(plural(Language::ZhCn, 1_000_000), "other");
    assert_eq!(plural(Language::ZhTw, 0), "other");
    assert_eq!(plural(Language::ZhTw, 3_000_000), "other");
    assert_eq!(plural_forms(Language::ZhCn), &["other"]);
    assert_eq!(plural_forms(Language::ZhTw), &["other"]);
    // Japanese counts as Chinese does.
    for n in [0, 1, 2, 1_000_000, -1] {
        assert_eq!(plural(Language::Ja, n), "other", "{n}");
    }
    assert_eq!(plural_forms(Language::Ja), &["other"]);
    // Polish: 1 film, 2–4 filmy (and 22–24, 102–104…), 0 and 5–21 filmów (12–14 too), as CLDR has it.
    for (n, form) in [
        (0, "many"),
        (1, "one"),
        (2, "few"),
        (4, "few"),
        (5, "many"),
        (11, "many"),
        (12, "many"),
        (14, "many"),
        (21, "many"),
        (22, "few"),
        (24, "few"),
        (25, "many"),
        (101, "many"),
        (102, "few"),
        (112, "many"),
        (1_000_000, "many"),
        (1_000_003, "few"),
        (-3, "few"),
    ] {
        assert_eq!(plural(Language::Pl, n), form, "{n}");
    }
    assert_eq!(plural_forms(Language::Pl), &["one", "few", "many", "other"]);
    // German counts as English does.
    for (n, form) in [(0, "other"), (1, "one"), (2, "other"), (1_000_000, "other"), (-1, "one")] {
        assert_eq!(plural(Language::De, n), form, "{n}");
    }
    assert_eq!(plural_forms(Language::De), &["one", "other"]);
    // Turkish too, though its noun stays singular after a number: "1 film", "3 film".
    for (n, form) in [(0, "other"), (1, "one"), (2, "other"), (1_000_000, "other"), (-1, "one")] {
        assert_eq!(plural(Language::Tr, n), form, "{n}");
    }
    assert_eq!(plural_forms(Language::Tr), &["one", "other"]);
    // Korean has one form, as Chinese has.
    for n in [0, 1, 2, 5, 21, 1_000_000, -1] {
        assert_eq!(plural(Language::Ko, n), "other", "{n}");
    }
    assert_eq!(plural_forms(Language::Ko), &["other"]);
}

#[test]
fn numbers_are_grouped_as_each_language_writes_them() {
    assert_eq!(group(Language::En, 12345), "12,345");
    assert_eq!(group(Language::En, 1234), "1,234");
    assert_eq!(group(Language::En, -1234567), "-1,234,567");
    assert_eq!(group(Language::En, 999), "999");
    assert_eq!(group(Language::Fr, 1234), "1\u{A0}234");
    assert_eq!(group(Language::Es, 1234), "1234");
    assert_eq!(group(Language::Es, 12345), "12.345");
    assert_eq!(write_decimal(Language::En, 1.25, 1), "1.3");
    assert_eq!(write_decimal(Language::Fr, 1.5, 1), "1,5");
    assert_eq!(write_decimal(Language::Es, 12345.5, 1), "12.345,5");
    assert_eq!(write_decimal(Language::En, -0.04, 1), "0.0");
    assert_eq!(write_decimal(Language::En, 3.0, 0), "3");
    assert_eq!(group(Language::ZhCn, 12345), "12,345");
    assert_eq!(group(Language::ZhCn, 999), "999");
    assert_eq!(group(Language::ZhTw, -1234567), "-1,234,567");
    assert_eq!(write_decimal(Language::ZhCn, 12345.5, 1), "12,345.5");
    assert_eq!(write_decimal(Language::ZhTw, 1.5, 1), "1.5");
    // Japanese as English does.
    assert_eq!(group(Language::Ja, 999), "999");
    assert_eq!(group(Language::Ja, 1234), "1,234");
    assert_eq!(group(Language::Ja, -1234567), "-1,234,567");
    assert_eq!(write_decimal(Language::Ja, 12345.5, 1), "12,345.5");
    // Polish groups from five digits on, with a no-break space, and writes a decimal comma.
    assert_eq!(group(Language::Pl, 1234), "1234");
    assert_eq!(group(Language::Pl, 12345), "12\u{A0}345");
    assert_eq!(group(Language::Pl, -1234567), "-1\u{A0}234\u{A0}567");
    assert_eq!(write_decimal(Language::Pl, 7.4, 1), "7,4");
    assert_eq!(write_decimal(Language::Pl, 12345.5, 1), "12\u{A0}345,5");
    // German groups from four digits on, with a point, and writes a decimal comma.
    assert_eq!(group(Language::De, 999), "999");
    assert_eq!(group(Language::De, 1234), "1.234");
    assert_eq!(group(Language::De, -1234567), "-1.234.567");
    assert_eq!(write_decimal(Language::De, 7.4, 1), "7,4");
    assert_eq!(write_decimal(Language::De, 12345.5, 1), "12.345,5");
    // Turkish as German does.
    assert_eq!(group(Language::Tr, 999), "999");
    assert_eq!(group(Language::Tr, 1234), "1.234");
    assert_eq!(group(Language::Tr, -1234567), "-1.234.567");
    assert_eq!(write_decimal(Language::Tr, 7.4, 1), "7,4");
    assert_eq!(write_decimal(Language::Tr, 1234.5, 1), "1.234,5");
    // Korean as English does.
    assert_eq!(group(Language::Ko, 999), "999");
    assert_eq!(group(Language::Ko, 1234), "1,234");
    assert_eq!(group(Language::Ko, -1234567), "-1,234,567");
    assert_eq!(write_decimal(Language::Ko, 7.4, 1), "7.4");
    assert_eq!(write_decimal(Language::Ko, 12345.5, 1), "12,345.5");
}

#[test]
fn korean_counts_take_their_counter_and_times_say_the_half_of_the_day_first() {
    with_language(Language::Ko, || {
        let movies = |n: i64| t!("library.count.movies", count = n);
        assert_eq!(movies(1), "영화 1편");
        assert_eq!(movies(12_345), "영화 12,345편");
        assert_eq!(t!("music.count.tracks", count = 3), "3곡");
        assert_eq!(t!("history.time.agoMinute", count = 5), "5분 전");
        assert_eq!(t!("settings.language.automatic", language = "English"), "자동(English)");
        assert_eq!(crate::time_of_day(21, 5, false), "오후 9:05");
        assert_eq!(crate::time_of_day(0, 30, false), "오전 12:30");
        assert_eq!(crate::time_of_day(21, 5, true), "21:05");
    });
    // Every other language writes the half of the day after the time.
    assert_eq!(with_language(Language::En, || crate::time_of_day(21, 5, false)), "9:05 PM");
}

#[test]
fn turkish_counts_keep_the_noun_singular_and_the_percent_first() {
    with_language(Language::Tr, || {
        let movies = |n: i64| t!("library.count.movies", count = n);
        assert_eq!(movies(1), "1 film");
        assert_eq!(movies(3), "3 film");
        assert_eq!(movies(12_345), "12.345 film");
        assert_eq!(t!("history.time.agoMinute", count = 5), "5 dakika önce");
        assert_eq!(t!("requests.download.progress", percent = 42), "İndiriliyor: %42");
    });
}

#[test]
fn japanese_counts_take_their_counter_after_the_number() {
    with_language(Language::Ja, || {
        let movies = |n: i64| t!("library.count.movies", count = n);
        assert_eq!(movies(1), "1本の映画");
        assert_eq!(movies(12_345), "12,345本の映画");
        assert_eq!(t!("format.counts.episodes", count = 3), "3話");
        assert_eq!(t!("history.time.agoMinute", count = 5), "5分前");
        assert_eq!(t!("settings.language.automatic", language = "日本語"), "自動（日本語）");
    });
}

#[test]
fn words_fill_in_their_values_and_counts() {
    assert_eq!(fill("Forget {{name}}?", &[("name", &"Den")]), "Forget Den?");
    assert_eq!(fill("{{a}} and {{b}}", &[("a", &1)]), "1 and {{b}}");
    assert_eq!(fill("{{n, number}} songs", &[("n", &12345)]), "12,345 songs");
    with_language(Language::Fr, || assert_eq!(fill("{{n, number}}", &[("n", &12345)]), "12\u{A0}345"));
    // A counted key the catalogs have, through t!.
    let language = t!("settings.language.automatic", language = "Français");
    assert_eq!(language, "Automatic (Français)");
    with_language(Language::Fr, || {
        assert_eq!(t!("settings.language.automatic", language = "Français"), "Automatique (Français)");
        assert_eq!(t!("settings.language.label"), "Langue");
    });
    assert_eq!(count("nothing.here", 2, &[]), "nothing.here");
}

#[test]
fn polish_counts_take_their_four_forms() {
    with_language(Language::Pl, || {
        let movies = |n: i64| t!("library.count.movies", count = n);
        assert_eq!(movies(1), "1 film");
        assert_eq!(movies(2), "2 filmy");
        assert_eq!(movies(5), "5 filmów");
        assert_eq!(movies(12), "12 filmów");
        assert_eq!(movies(22), "22 filmy");
        assert_eq!(movies(0), "0 filmów");
        assert_eq!(movies(12_345), "12\u{A0}345 filmów");
        assert_eq!(t!("history.time.agoMinute", count = 1), "1 minutę temu");
        assert_eq!(t!("history.time.inHour", count = 3), "za 3 godziny");
        assert_eq!(t!("livetv.player.people", count = 2), "2 osoby");
        assert_eq!(t!("livetv.player.people", count = 5), "5 osób");
    });
}

#[test]
fn a_thread_shows_its_own_language_until_the_interfaces_is_shared() {
    // Not the interface's thread: setting a language shows it here alone.
    let other = std::thread::spawn(|| {
        crate::set_language(Language::Es);
        crate::language()
    })
    .join()
    .unwrap();
    assert_eq!(other, Language::Es);
    assert_eq!(crate::language(), Language::En);
    assert_eq!(catalog(Language::En).get("settings.language.label").map(String::as_str), Some("Language"));
}

/// Settings' Date format and Time format (packages/tv/test/fixtures/date-format.json), which every
/// app's tests read.
const DATES: &str = include_str!("../../../../../packages/tv/test/fixtures/date-format.json");

/// A fixture's "2026-12-05" as year, month and day.
fn ymd(v: &Value) -> (i64, u32, u32) {
    let s = v.as_str().unwrap();
    (s[0..4].parse().unwrap(), s[5..7].parse().unwrap(), s[8..10].parse().unwrap())
}

const FORMS: [(&str, crate::DateForm); 4] = [
    ("full", crate::DateForm::Full),
    ("long", crate::DateForm::Long),
    ("short", crate::DateForm::Short),
    ("weekday", crate::DateForm::Weekday),
];

#[test]
fn the_formats_are_offered_in_the_shared_order() {
    use crate::{DateFormat, TimeFormat};
    let fixture: Value = serde_json::from_str(DATES).unwrap();
    let ids = |key: &str| -> Vec<String> {
        fixture[key].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
    };
    assert_eq!(DateFormat::ALL.map(|f| f.id().to_string()).to_vec(), ids("dateFormats"));
    assert_eq!(TimeFormat::ALL.map(|f| f.id().to_string()).to_vec(), ids("timeFormats"));
    for f in DateFormat::ALL {
        assert_eq!(DateFormat::from_id(f.id()), Some(f));
    }
    for f in TimeFormat::ALL {
        assert_eq!(TimeFormat::from_id(f.id()), Some(f));
    }
    assert_eq!(DateFormat::from_id("dd.mm"), None);
}

#[test]
fn automatic_takes_the_servers_default_by_the_shared_rule() {
    use crate::{DateFormat, TimeFormat};
    let fixture: Value = serde_json::from_str(DATES).unwrap();
    let cases = fixture["serverDefault"].as_array().unwrap();
    assert!(!cases.is_empty());
    for c in cases {
        let (device, server, out) = (c["device"].as_str().unwrap(), c["server"].as_str(), c["out"].as_str().unwrap());
        let used = match c["kind"].as_str().unwrap() {
            "date" => DateFormat::from_id(device).unwrap().or_servers(DateFormat::of_server(server)).id(),
            "time" => TimeFormat::from_id(device).unwrap().or_servers(TimeFormat::of_server(server)).id(),
            kind => panic!("a kind the test doesn't know: {kind}"),
        };
        assert_eq!(used, out, "{c}");
    }
}

#[test]
fn regions_and_englishs_order_follow_the_shared_rule() {
    let fixture: Value = serde_json::from_str(DATES).unwrap();
    for c in fixture["regionOf"].as_array().unwrap() {
        assert_eq!(crate::region_of(c["tag"].as_str()).as_deref(), c["out"].as_str(), "{c}");
    }
    for c in fixture["englishOrder"].as_array().unwrap() {
        assert_eq!(crate::english_order(c["region"].as_str()).id(), c["out"].as_str().unwrap(), "{c}");
    }
}

#[test]
fn dates_are_written_as_the_shared_rule_writes_them() {
    let fixture: Value = serde_json::from_str(DATES).unwrap();
    let cases = fixture["dates"].as_array().unwrap();
    assert!(!cases.is_empty());
    for c in cases {
        let language = supported(c["language"].as_str()).unwrap();
        let format = crate::DateFormat::from_id(c["format"].as_str().unwrap()).unwrap();
        let (y, m, d) = ymd(&c["date"]);
        for (key, form) in FORMS {
            let Some(want) = c[key].as_str() else { continue };
            let out = with_language(language, || crate::date_in(format, y, m, d, form));
            assert_eq!(out, want, "{key} of {c}");
            // The format picked writes the same.
            let picked = with_language(language, || crate::with_dates(format, None, || crate::date(y, m, d, form)));
            assert_eq!(picked, want, "{key} of {c}, picked");
        }
    }
    for c in fixture["automaticEnglish"].as_array().unwrap() {
        let (y, m, d) = ymd(&c["date"]);
        for (key, form) in FORMS {
            let out = with_language(Language::En, || {
                crate::with_dates(crate::DateFormat::Auto, c["region"].as_str(), || crate::date(y, m, d, form))
            });
            assert_eq!(out, c[key].as_str().unwrap(), "{key} of {c}");
        }
    }
    for c in fixture["automaticJapanese"].as_array().unwrap() {
        let (y, m, d) = ymd(&c["date"]);
        for (key, form) in FORMS {
            let out = with_language(Language::Ja, || {
                crate::with_dates(crate::DateFormat::Auto, None, || crate::date(y, m, d, form))
            });
            assert_eq!(out, c[key].as_str().unwrap(), "{key} of {c}");
        }
    }
}

#[test]
fn a_twelve_hour_time_in_chinese_and_japanese_has_its_own_words_first() {
    let fixture: Value = serde_json::from_str(DATES).unwrap();
    for c in fixture["twelveHourWords"].as_array().unwrap() {
        let language = supported(c["language"].as_str()).unwrap();
        let (h, m) = c["time"].as_str().unwrap().split_once(':').unwrap();
        let out = with_language(language, || crate::time_of_day(h.parse().unwrap(), m.parse().unwrap(), false));
        assert_eq!(out, c["out"].as_str().unwrap(), "{c}");
    }
}

#[test]
fn times_are_written_as_the_shared_rule_writes_them() {
    let fixture: Value = serde_json::from_str(DATES).unwrap();
    let cases = fixture["times"].as_array().unwrap();
    assert!(!cases.is_empty());
    for c in cases {
        // A time with no language is English's.
        let language = supported(Some(c["language"].as_str().unwrap_or("en"))).unwrap();
        let format = crate::TimeFormat::from_id(c["format"].as_str().unwrap()).unwrap();
        let (h, m) = c["time"].as_str().unwrap().split_once(':').unwrap();
        let hours24 = format.hours24(c["device24"].as_bool().unwrap());
        let out = with_language(language, || crate::time_of_day(h.parse().unwrap(), m.parse().unwrap(), hours24));
        assert_eq!(out, c["out"].as_str().unwrap(), "{c}");
    }
}

#[test]
fn other_languages_write_their_own_names_in_the_named_formats() {
    use crate::{DateForm, DateFormat, date_in};
    let at = |language: Language, format: DateFormat, form: DateForm| {
        with_language(language, || date_in(format, 2026, 12, 5, form))
    };
    // Polish names the month as a date says it; Spanish without its "de"; Chinese by its number.
    assert_eq!(at(Language::Pl, DateFormat::Dmy, DateForm::Long), "5 grudnia 2026");
    assert_eq!(at(Language::Es, DateFormat::Dmy, DateForm::Long), "5 diciembre 2026");
    assert_eq!(at(Language::Es, DateFormat::Mdy, DateForm::Full), "dic 5, 2026");
    assert_eq!(at(Language::ZhCn, DateFormat::Dmy, DateForm::Long), "5 12月 2026");
    assert_eq!(at(Language::Fr, DateFormat::Dmy, DateForm::Weekday), "sam. 5 déc.");
    assert_eq!(at(Language::Fr, DateFormat::DmyDots, DateForm::Weekday), "sam. 05.12.");
    assert_eq!(at(Language::De, DateFormat::Dmy, DateForm::Full), "5 Dez. 2026");
    assert_eq!(at(Language::De, DateFormat::Mdy, DateForm::Full), "Dez. 5, 2026");
    // Automatic is each language's own way.
    assert_eq!(at(Language::Fr, DateFormat::Auto, DateForm::Full), "5 déc. 2026");
    assert_eq!(at(Language::Es, DateFormat::Auto, DateForm::Long), "5 de diciembre de 2026");
    assert_eq!(at(Language::ZhTw, DateFormat::Auto, DateForm::Full), "2026年12月5日");
    assert_eq!(at(Language::ZhCn, DateFormat::Auto, DateForm::Weekday), "12月5日 周六");
    assert_eq!(at(Language::Pl, DateFormat::Auto, DateForm::Weekday), "sob., 5 gru");
    assert_eq!(at(Language::De, DateFormat::Auto, DateForm::Full), "5. Dez. 2026");
    assert_eq!(at(Language::De, DateFormat::Auto, DateForm::Long), "5. Dezember 2026");
    assert_eq!(at(Language::De, DateFormat::Auto, DateForm::Short), "5. Dez.");
    assert_eq!(at(Language::De, DateFormat::Auto, DateForm::Weekday), "Sa., 5. Dez.");
    assert_eq!(at(Language::Tr, DateFormat::Auto, DateForm::Full), "5 Ara 2026");
    assert_eq!(at(Language::Tr, DateFormat::Auto, DateForm::Long), "5 Aralık 2026");
    assert_eq!(at(Language::Tr, DateFormat::Auto, DateForm::Short), "5 Ara");
    assert_eq!(at(Language::Tr, DateFormat::Auto, DateForm::Weekday), "5 Ara Cmt");
    assert_eq!(at(Language::Tr, DateFormat::DmyDots, DateForm::Full), "05.12.2026");
    assert_eq!(at(Language::Ja, DateFormat::Auto, DateForm::Full), "2026年12月5日");
    assert_eq!(at(Language::Ja, DateFormat::Auto, DateForm::Long), "2026年12月5日");
    assert_eq!(at(Language::Ja, DateFormat::Auto, DateForm::Short), "12月5日");
    assert_eq!(at(Language::Ja, DateFormat::Auto, DateForm::Weekday), "12月5日(土)");
    assert_eq!(at(Language::Ja, DateFormat::Dmy, DateForm::Long), "5 12月 2026");
    assert_eq!(at(Language::Ja, DateFormat::Ymd, DateForm::Weekday), "土 12-05");
    assert_eq!(at(Language::Ko, DateFormat::Auto, DateForm::Full), "2026년 12월 5일");
    assert_eq!(at(Language::Ko, DateFormat::Auto, DateForm::Long), "2026년 12월 5일");
    assert_eq!(at(Language::Ko, DateFormat::Auto, DateForm::Short), "12월 5일");
    assert_eq!(at(Language::Ko, DateFormat::Auto, DateForm::Weekday), "12월 5일 (토)");
    assert_eq!(at(Language::Ko, DateFormat::Ymd, DateForm::Weekday), "토 12-05");
    // And English's region doesn't change theirs.
    let french = with_language(Language::Fr, || {
        crate::with_dates(DateFormat::Auto, Some("US"), || crate::date(2026, 12, 5, DateForm::Short))
    });
    assert_eq!(french, "5 déc.");
}

#[test]
fn japanese_sets_the_half_of_the_day_before_the_time() {
    let clock = |h, m, hours24| with_language(Language::Ja, || crate::time_of_day(h, m, hours24));
    assert_eq!(clock(21, 5, false), "午後9:05");
    assert_eq!(clock(9, 5, false), "午前9:05");
    assert_eq!(clock(12, 0, false), "午後0:00");
    assert_eq!(clock(21, 5, true), "21:05");
    assert_eq!(with_language(Language::En, || crate::time_of_day(21, 5, false)), "9:05 PM");
}

#[test]
fn a_thread_writes_its_own_date_format_until_the_interfaces_is_shared() {
    let other = std::thread::spawn(|| {
        crate::set_dates(crate::DateFormat::Ymd, None);
        crate::date(2026, 3, 9, crate::DateForm::Full)
    })
    .join()
    .unwrap();
    assert_eq!(other, "2026-03-09");
    assert_eq!(crate::date_format(), crate::DateFormat::Auto);
}
