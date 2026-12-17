//! The words Pley's server writes for people (Home's rows, the tray, why a
//! request couldn't be sent), in the languages its apps are in.
//!
//! The catalogs are `locales/<language>.json`, in the format of the web
//! app's (i18next's): nested keys, `{{name}}` for what goes in, and
//! `_one`/`_other` after a key whose words depend on a count, with `_few`
//! and `_many` as well in Polish, which has four forms. They are built into
//! the binary. A word missing from one falls back to English.
//!
//! The language a request is answered in is the account's own choice, else
//! the first one the device asks for (`Accept-Language`) that Pley has,
//! else the server language (Settings → General), which is English until an
//! administrator picks another.

use std::collections::HashMap;
use std::sync::LazyLock;

use axum::http::{HeaderMap, header};

use crate::db::Db;
use crate::error::AppError;

/// The languages Pley is in; English first, the fallback. Chinese has a
/// region in each code so a device asking for `zh-TW` gets traditional words.
pub const LANGUAGES: [&str; 10] = ["en", "fr", "es", "de", "pl", "tr", "zh-CN", "zh-TW", "ja", "ko"];

type Catalog = HashMap<String, String>;

static CATALOGS: LazyLock<HashMap<&'static str, Catalog>> = LazyLock::new(|| {
    let sources = [
        ("en", include_str!("../locales/en.json")),
        ("fr", include_str!("../locales/fr.json")),
        ("es", include_str!("../locales/es.json")),
        ("de", include_str!("../locales/de.json")),
        ("pl", include_str!("../locales/pl.json")),
        ("tr", include_str!("../locales/tr.json")),
        ("zh-CN", include_str!("../locales/zh-CN.json")),
        ("zh-TW", include_str!("../locales/zh-TW.json")),
        ("ja", include_str!("../locales/ja.json")),
        ("ko", include_str!("../locales/ko.json")),
    ];
    sources
        .into_iter()
        .map(|(language, json)| {
            let value: serde_json::Value = serde_json::from_str(json).expect("a catalog is valid JSON");
            let mut catalog = Catalog::new();
            flatten("", &value, &mut catalog);
            (language, catalog)
        })
        .collect()
});

/// `{"a": {"b": "x"}}` → `"a.b" = "x"`.
fn flatten(prefix: &str, value: &serde_json::Value, into: &mut Catalog) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                let key = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
                flatten(&key, value, into);
            }
        }
        serde_json::Value::String(text) => {
            into.insert(prefix.to_owned(), text.clone());
        }
        _ => {}
    }
}

/// The language Pley has for `code` ("fr-CA" → "fr", "de_AT" → "de", "zh-Hant" → "zh-TW"), if any.
pub fn supported(code: &str) -> Option<&'static str> {
    let code = code.trim().to_ascii_lowercase();
    let mut parts = code.split(['-', '_']);
    match parts.next()? {
        // Chinese is two languages: Traditional by its script or a region that writes it.
        "zh" if parts.any(|part| ["hant", "tw", "hk", "mo"].contains(&part)) => Some("zh-TW"),
        "zh" => Some("zh-CN"),
        base => LANGUAGES.into_iter().find(|language| *language == base),
    }
}

/// The first language of an `Accept-Language` header, by weight, that Pley has.
pub fn from_accept_language(value: &str) -> Option<&'static str> {
    let mut asked: Vec<(f32, usize, &str)> = value
        .split(',')
        .take(32)
        .enumerate()
        .filter_map(|(i, part)| {
            let mut pieces = part.split(';');
            let tag = pieces.next()?.trim();
            let weight =
                pieces.find_map(|p| p.trim().strip_prefix("q=")).map_or(Some(1.0), |q| q.trim().parse::<f32>().ok())?;
            (weight > 0.0).then_some((weight, i, tag))
        })
        .collect();
    // Heaviest first; the order given among equals.
    asked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    asked.into_iter().find_map(|(_, _, tag)| supported(tag))
}

/// The server language: the administrator's choice, English until there
/// is one.
pub fn server_language(setting: &str) -> &'static str {
    supported(setting).unwrap_or("en")
}

/// The language for a request whose account hasn't chosen one: the
/// device's (`Accept-Language`) where Pley has it, else the server language.
pub fn fallback(server: &str, headers: Option<&HeaderMap>) -> &'static str {
    headers
        .and_then(|headers| headers.get(header::ACCEPT_LANGUAGE)?.to_str().ok())
        .and_then(from_accept_language)
        .unwrap_or_else(|| server_language(server))
}

/// The language of an account whose own choice is `own` (`users.language`),
/// asking from a device that sends `headers` (see the module's doc).
pub fn of_account(own: Option<&str>, server: &str, headers: Option<&HeaderMap>) -> &'static str {
    own.and_then(supported).unwrap_or_else(|| fallback(server, headers))
}

/// The language to answer `user_id`'s request in (see the module's doc).
pub async fn for_user(db: &Db, user_id: i64, server: &str, headers: &HeaderMap) -> Result<&'static str, AppError> {
    let own: Option<String> = sqlx::query_scalar("SELECT language FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(&db.read)
        .await?
        .flatten();
    Ok(of_account(own.as_deref(), server, Some(headers)))
}

/// The words for `key` in `language`, English's where it has none, or the
/// key itself where neither has it.
pub fn t(language: &str, key: &str) -> String {
    lookup(language, key).unwrap_or(key).to_owned()
}

/// [`t`], with each `{{name}}` replaced by its value.
pub fn t_with(language: &str, key: &str, values: &[(&str, &str)]) -> String {
    let mut text = t(language, key);
    for (name, value) in values {
        text = text.replace(&format!("{{{{{name}}}}}"), value);
    }
    text
}

/// [`t_with`] for words that depend on `count` (`{{count}}` in them):
/// `key_one` or `key_other`, or in Polish `key_one`, `key_few` or
/// `key_many`, as the language counts.
pub fn t_count(language: &str, key: &str, count: u64, values: &[(&str, &str)]) -> String {
    let key = format!("{key}_{}", plural(language, count));
    let count = count.to_string();
    let mut all = vec![("count", count.as_str())];
    all.extend_from_slice(values);
    t_with(language, &key, &all)
}

/// The plural form `count` takes in `language`, named as CLDR and i18next
/// name it: `one` or `other`, and in Polish `one`, `few` or `many`.
fn plural(language: &str, count: u64) -> &'static str {
    match language {
        // French counts 0 as one ("0 lecture"); English, Spanish, German and
        // Turkish don't.
        "fr" if count <= 1 => "one",
        // Chinese, Japanese and Korean have one form for every count.
        "zh-CN" | "zh-TW" | "ja" | "ko" => "other",
        // Polish: 1; then 2–4, 22–24, 32–34… but not 12–14 ("2 strumienie");
        // then every other whole number: 0, 5–21, 25–31… ("5 strumieni").
        // Its `other` is for a fraction, which a count never is.
        "pl" if count == 1 => "one",
        "pl" if (2..=4).contains(&(count % 10)) && !(12..=14).contains(&(count % 100)) => "few",
        "pl" => "many",
        _ if count == 1 => "one",
        _ => "other",
    }
}

fn lookup(language: &str, key: &str) -> Option<&'static str> {
    let catalogs = &*CATALOGS;
    catalogs
        .get(language)
        .and_then(|catalog| catalog.get(key))
        .or_else(|| catalogs.get("en")?.get(key))
        .map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The forms a language's catalog has for a counted key: English's
    /// `_one` and `_other`, and in Polish `_few` and `_many` too.
    fn forms(language: &str) -> &'static [&'static str] {
        match language {
            "pl" => &["one", "few", "many", "other"],
            _ => &["one", "other"],
        }
    }

    #[test]
    fn every_language_has_every_key_with_the_same_values_in_it() {
        let english = &CATALOGS["en"];
        let names = |text: &str| {
            let mut names: Vec<String> =
                text.split("{{").skip(1).filter_map(|rest| rest.split_once("}}")).map(|(n, _)| n.to_owned()).collect();
            names.sort();
            names
        };
        for language in LANGUAGES {
            let catalog = &CATALOGS[language];
            // English's keys, a counted one in each of the language's forms,
            // with the English words whose values it takes: those of `_other`
            // for every form but one.
            let mut wanted: HashMap<String, &String> = HashMap::new();
            for (key, text) in english {
                match key.strip_suffix("_other") {
                    Some(base) => {
                        for form in forms(language).iter().filter(|form| **form != "one") {
                            wanted.insert(format!("{base}_{form}"), text);
                        }
                    }
                    None => {
                        wanted.insert(key.clone(), text);
                    }
                }
            }
            let mut missing: Vec<&String> = wanted.keys().filter(|key| !catalog.contains_key(*key)).collect();
            let mut extra: Vec<&String> = catalog.keys().filter(|key| !wanted.contains_key(*key)).collect();
            missing.sort();
            extra.sort();
            assert!(missing.is_empty(), "{language} lacks {missing:?}");
            assert!(extra.is_empty(), "{language} has keys English hasn't, or forms it doesn't count in: {extra:?}");
            for (key, text) in &wanted {
                assert_eq!(names(&catalog[key]), names(text), "{language}'s {key} takes other values");
            }
        }
    }

    #[test]
    fn every_count_has_its_form_in_the_catalogs() {
        for language in LANGUAGES {
            for count in 0..=1000 {
                let form = plural(language, count);
                assert!(forms(language).contains(&form), "{language} counts {count} as {form}, a form it hasn't");
            }
        }
    }

    #[test]
    fn languages_match_by_their_base() {
        assert_eq!(supported("fr-CA"), Some("fr"));
        assert_eq!(supported("ES_mx"), Some("es"));
        assert_eq!(supported("zh-CN"), Some("zh-CN"));
        assert_eq!(supported("zh-TW"), Some("zh-TW"));
        assert_eq!(supported("zh-Hans"), Some("zh-CN"));
        assert_eq!(supported("zh_Hant"), Some("zh-TW"));
        assert_eq!(supported("zh"), Some("zh-CN"));
        assert_eq!(supported("pl"), Some("pl"));
        assert_eq!(supported("pl-PL"), Some("pl"));
        assert_eq!(supported("pl_PL"), Some("pl"));
        assert_eq!(supported("de"), Some("de"));
        assert_eq!(supported("de-DE"), Some("de"));
        assert_eq!(supported("de_AT"), Some("de"));
        assert_eq!(supported("tr"), Some("tr"));
        assert_eq!(supported("tr-TR"), Some("tr"));
        assert_eq!(supported("TR_cy"), Some("tr"));
        assert_eq!(supported("ja"), Some("ja"));
        assert_eq!(supported("ja-JP"), Some("ja"));
        assert_eq!(supported("JA_jp"), Some("ja"));
        assert_eq!(supported("ko"), Some("ko"));
        assert_eq!(supported("ko-KR"), Some("ko"));
        assert_eq!(supported("KO_kr"), Some("ko"));
        assert_eq!(supported("en"), Some("en"));
        assert_eq!(supported("it-IT"), None);
        assert_eq!(supported(""), None);
    }

    #[test]
    fn accept_language_goes_by_weight_then_order() {
        assert_eq!(from_accept_language("it-IT,it;q=0.9,fr;q=0.8,en;q=0.7"), Some("fr"));
        assert_eq!(from_accept_language("de-CH,de;q=0.9,en;q=0.8"), Some("de"));
        assert_eq!(from_accept_language("en;q=0.5, es"), Some("es"));
        assert_eq!(from_accept_language("pl-PL,pl;q=0.9,en-US;q=0.8"), Some("pl"));
        assert_eq!(from_accept_language("tr-TR,tr;q=0.9,en;q=0.8"), Some("tr"));
        assert_eq!(from_accept_language("ja-JP,ja;q=0.9,en-US;q=0.8"), Some("ja"));
        assert_eq!(from_accept_language("ko-KR,ko;q=0.9,en-US;q=0.8"), Some("ko"));
        assert_eq!(from_accept_language("es;q=0, it"), None);
        assert_eq!(from_accept_language("*"), None);
        assert_eq!(from_accept_language(""), None);
    }

    #[test]
    fn the_device_comes_before_the_server_language() {
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT_LANGUAGE, "es-ES,es;q=0.9".parse().unwrap());
        assert_eq!(fallback("fr", Some(&headers)), "es");
        let mut italian = HeaderMap::new();
        italian.insert(header::ACCEPT_LANGUAGE, "it-IT".parse().unwrap());
        assert_eq!(fallback("fr", Some(&italian)), "fr");
        assert_eq!(fallback("fr", None), "fr");
        assert_eq!(fallback("", None), "en");
    }

    #[test]
    fn words_fill_in_and_count() {
        assert_eq!(t_with("fr", "hubs.recentlyAddedIn", &[("library", "Films")]), "Ajouts récents dans Films");
        assert_eq!(t_count("en", "tray.status.streams", 1, &[]), "1 stream");
        assert_eq!(t_count("en", "tray.status.streams", 0, &[]), "0 streams");
        assert_eq!(t_count("fr", "tray.status.streams", 0, &[]), "0 lecture");
        assert_eq!(t_count("es", "tray.status.streams", 3, &[]), "3 reproducciones");
        assert_eq!(t_with("de", "hubs.recentlyAddedIn", &[("library", "Filme")]), "Zuletzt hinzugefügt in Filme");
        assert_eq!(t_with("pl", "hubs.recentlyAddedIn", &[("library", "Filmy")]), "Ostatnio dodane: Filmy");
        assert_eq!(t_count("zh-CN", "tray.status.streams", 1, &[]), "1 个播放");
        assert_eq!(t_count("zh-TW", "tray.status.streams", 3, &[]), "3 個播放");
        assert_eq!(t_count("de", "tray.status.streams", 1, &[]), "1 Stream");
        assert_eq!(t_count("de", "tray.status.streams", 0, &[]), "0 Streams");
        // Turkish keeps the noun singular after a number.
        assert_eq!(t_with("tr", "hubs.recentlyAddedIn", &[("library", "Filmler")]), "Son eklenenler: Filmler");
        assert_eq!(t_count("tr", "tray.status.streams", 1, &[]), "1 akış");
        assert_eq!(t_count("tr", "tray.status.streams", 0, &[]), "0 akış");
        assert_eq!(plural("tr", 0), "other");
        // Japanese counts every number the same way.
        assert_eq!(t_with("ja", "hubs.recentlyAddedIn", &[("library", "映画")]), "最近追加：映画");
        assert_eq!(t_count("ja", "tray.status.streams", 1, &[]), "1件のストリーム");
        assert_eq!(t_count("ja", "tray.status.streams", 3, &[]), "3件のストリーム");
        assert_eq!(plural("ja", 1), "other");
        // Korean counts every number the same way, the counter after it.
        assert_eq!(t_with("ko", "hubs.recentlyAddedIn", &[("library", "영화")]), "최근 추가된 영화");
        assert_eq!(t_count("ko", "tray.status.streams", 1, &[]), "스트림 1개");
        assert_eq!(t_count("ko", "tray.status.streams", 3, &[]), "스트림 3개");
        assert_eq!(plural("ko", 1), "other");
        assert_eq!(t("it", "hubs.myList"), "My List");
        assert_eq!(t("en", "no.such.key"), "no.such.key");
    }

    #[test]
    fn polish_counts_whole_numbers_in_three_forms() {
        let streams = |count| t_count("pl", "tray.status.streams", count, &[]);
        assert_eq!(streams(1), "1 strumień");
        assert_eq!(streams(2), "2 strumienie");
        assert_eq!(streams(4), "4 strumienie");
        assert_eq!(streams(22), "22 strumienie");
        // 12–14 end in 2–4, but take the form of 5 and up, as 0 and 101 do.
        for count in [0, 5, 12, 14, 25, 101, 112] {
            assert_eq!(streams(count), format!("{count} strumieni"));
        }
        let forms: Vec<&str> = [1, 2, 4, 5, 12, 14, 22, 25, 101, 112].into_iter().map(|n| plural("pl", n)).collect();
        assert_eq!(forms, ["one", "few", "few", "many", "many", "many", "few", "many", "many", "many"]);
    }
}
