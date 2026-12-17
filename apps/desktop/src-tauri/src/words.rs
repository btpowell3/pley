//! The system's notifications in the languages Pley is in. Their words are
//! the `notices` of the picker's catalogs (`src/locales/<language>.json`),
//! built in, so that each language's words are in one place, which
//! `src/i18n.test.ts` checks against English. They are the web app's words
//! for the same news (`requests` in its catalogs).

use std::sync::OnceLock;

use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    En,
    Fr,
    Es,
    De,
    Pl,
    Tr,
    ZhCn,
    ZhTw,
    Ja,
    Ko,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Fr => "fr",
            Self::Es => "es",
            Self::De => "de",
            Self::Pl => "pl",
            Self::Tr => "tr",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::Ja => "ja",
            Self::Ko => "ko",
        }
    }

    /// The language Pley has for a tag ("fr-CA" → French, "zh-Hant" → traditional Chinese), if any.
    pub fn of(tag: &str) -> Option<Self> {
        let tag = tag.trim().to_ascii_lowercase();
        let mut parts = tag.split(['-', '_']);
        match parts.next()? {
            "en" => Some(Self::En),
            "fr" => Some(Self::Fr),
            "es" => Some(Self::Es),
            // Chinese is two languages: Traditional by its script or a region that writes it.
            "zh" if parts.any(|part| ["hant", "tw", "hk", "mo"].contains(&part)) => Some(Self::ZhTw),
            "zh" => Some(Self::ZhCn),
            "pl" => Some(Self::Pl),
            "de" => Some(Self::De),
            "tr" => Some(Self::Tr),
            "ja" => Some(Self::Ja),
            "ko" => Some(Self::Ko),
            _ => None,
        }
    }

    /// The first of the computer's languages that Pley has.
    pub fn of_device(tags: &[String]) -> Option<Self> {
        tags.iter().find_map(|tag| Self::of(tag))
    }

    /// The language an account sees, as the web app picks it (docs/API.md
    /// "Language"): its own, else the computer's, else the server's, else
    /// English.
    pub fn pick(account: Option<&str>, device: &[String], server: Option<&str>) -> Self {
        account
            .and_then(Self::of)
            .or_else(|| Self::of_device(device))
            .or_else(|| server.and_then(Self::of))
            .unwrap_or(Self::En)
    }

    fn notices(self) -> &'static Map<String, Value> {
        static CATALOGS: OnceLock<[Map<String, Value>; 10]> = OnceLock::new();
        let catalogs = CATALOGS.get_or_init(|| {
            let notices = |json: &str| match serde_json::from_str::<Value>(json) {
                Ok(Value::Object(mut catalog)) => match catalog.remove("notices") {
                    Some(Value::Object(notices)) => notices,
                    _ => Map::new(),
                },
                _ => Map::new(),
            };
            [
                notices(include_str!("../../src/locales/en.json")),
                notices(include_str!("../../src/locales/fr.json")),
                notices(include_str!("../../src/locales/es.json")),
                notices(include_str!("../../src/locales/de.json")),
                notices(include_str!("../../src/locales/pl.json")),
                notices(include_str!("../../src/locales/tr.json")),
                notices(include_str!("../../src/locales/zh-CN.json")),
                notices(include_str!("../../src/locales/zh-TW.json")),
                notices(include_str!("../../src/locales/ja.json")),
                notices(include_str!("../../src/locales/ko.json")),
            ]
        });
        &catalogs[self as usize]
    }

    /// The words of `key`, English's when this language lacks them.
    fn words(self, key: &str) -> &'static str {
        [self, Self::En].into_iter().find_map(|language| language.notices().get(key)?.as_str()).unwrap_or_default()
    }

    /// `key` with its `{{values}}` filled in.
    pub fn say(self, key: &str, values: &[(&str, &str)]) -> String {
        fill(self.words(key), values)
    }

    /// `key` counted `count` times: its form for one, a few, many or others,
    /// as i18next picks it in the language (`_one`, `_few`, `_many`,
    /// `_other`), with `count` among its values.
    pub fn say_counted(self, key: &str, count: usize, values: &[(&str, &str)]) -> String {
        let count_text = count.to_string();
        let mut all = vec![("count", count_text.as_str())];
        all.extend_from_slice(values);
        let form = format!("{key}_{}", self.plural(count));
        let words =
            self.notices().get(&form).and_then(Value::as_str).unwrap_or_else(|| self.words(&format!("{key}_other")));
        fill(words, &all)
    }

    /// The plural form of `count`, as `Intl.PluralRules` says it for whole
    /// numbers: French counts 0 as one, French and Spanish have a form for
    /// millions, and Polish has three.
    fn plural(self, count: usize) -> &'static str {
        match self {
            // German and Turkish count as English does.
            Self::En | Self::De | Self::Tr => {
                if count == 1 {
                    "one"
                } else {
                    "other"
                }
            }
            Self::Fr | Self::Es => {
                if count == 1 || (self == Self::Fr && count == 0) {
                    "one"
                } else if count != 0 && count.is_multiple_of(1_000_000) {
                    "many"
                } else {
                    "other"
                }
            }
            // Chinese, Japanese and Korean have one form for every count.
            Self::ZhCn | Self::ZhTw | Self::Ja | Self::Ko => "other",
            // Polish: 1; then 2–4, 22–24, 32–34… but not 12–14; then every
            // other whole number: 0, 5–21, 25–31… Its `_other` is for a
            // fraction, which a count never is.
            Self::Pl => {
                if count == 1 {
                    "one"
                } else if (2..=4).contains(&(count % 10)) && !(12..=14).contains(&(count % 100)) {
                    "few"
                } else {
                    "many"
                }
            }
        }
    }
}

/// `words` with each `{{name}}` replaced by its value, in one pass: a value
/// with braces in it (a title) stays as it is.
fn fill(words: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(words.len());
    let mut rest = words;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = after[..end].trim();
        match values.iter().find(|(key, _)| *key == name) {
            Some((_, value)) => out.push_str(value),
            None => out.push_str(&rest[start..start + 2 + end + 2]),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_is_the_accounts_else_the_computers_else_the_servers() {
        let device = |tags: &[&str]| tags.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
        assert_eq!(Language::pick(Some("fr"), &device(&["es-MX"]), Some("en")), Language::Fr);
        assert_eq!(Language::pick(None, &device(&["it-IT", "es-MX"]), Some("fr")), Language::Es);
        assert_eq!(Language::pick(Some("it"), &device(&["it-IT"]), Some("fr")), Language::Fr);
        assert_eq!(Language::pick(None, &device(&["it-IT"]), None), Language::En);
        assert_eq!(Language::of("FR_ca"), Some(Language::Fr));
        assert_eq!(Language::of("zh-CN"), Some(Language::ZhCn));
        assert_eq!(Language::of("zh-TW"), Some(Language::ZhTw));
        assert_eq!(Language::of("zh-Hans"), Some(Language::ZhCn));
        assert_eq!(Language::of("zh_Hant"), Some(Language::ZhTw));
        assert_eq!(Language::of("zh"), Some(Language::ZhCn));
        assert_eq!(Language::of("pl"), Some(Language::Pl));
        assert_eq!(Language::of("pl-PL"), Some(Language::Pl));
        assert_eq!(Language::of("pl_PL"), Some(Language::Pl));
        assert_eq!(Language::pick(None, &device(&["pl-PL", "en-US"]), Some("fr")), Language::Pl);
        assert_eq!(Language::of("de"), Some(Language::De));
        assert_eq!(Language::of("de-AT"), Some(Language::De));
        assert_eq!(Language::of("de_CH"), Some(Language::De));
        assert_eq!(Language::pick(None, &device(&["de-DE", "en-US"]), Some("fr")), Language::De);
        assert_eq!(Language::of("tr"), Some(Language::Tr));
        assert_eq!(Language::of("tr-TR"), Some(Language::Tr));
        assert_eq!(Language::of("TR_cy"), Some(Language::Tr));
        assert_eq!(Language::pick(None, &device(&["tr-TR", "en-US"]), Some("fr")), Language::Tr);
        assert_eq!(Language::of("ja"), Some(Language::Ja));
        assert_eq!(Language::of("ja-JP"), Some(Language::Ja));
        assert_eq!(Language::of("JA_jp"), Some(Language::Ja));
        assert_eq!(Language::pick(None, &device(&["ja-JP", "en-US"]), Some("fr")), Language::Ja);
        assert_eq!(Language::of("ko"), Some(Language::Ko));
        assert_eq!(Language::of("ko-KR"), Some(Language::Ko));
        assert_eq!(Language::of("KO_kr"), Some(Language::Ko));
        assert_eq!(Language::pick(None, &device(&["ko-KR", "en-US"]), Some("fr")), Language::Ko);
        assert_eq!(Language::of(""), None);
    }

    #[test]
    fn each_language_has_its_words_and_english_fills_in() {
        for language in [
            Language::En,
            Language::Fr,
            Language::Es,
            Language::De,
            Language::Pl,
            Language::Tr,
            Language::ZhCn,
            Language::ZhTw,
            Language::Ja,
            Language::Ko,
        ] {
            for key in ["quoted", "andSpecials", "specials", "ready", "specialsReady", "approved", "declined"] {
                assert!(!language.notices().get(key).and_then(Value::as_str).unwrap_or_default().is_empty(), "{key}");
            }
        }
        assert_eq!(Language::Fr.say("ready", &[("title", "Heat")]), "Heat est prêt à regarder.");
        assert_eq!(Language::ZhCn.say("ready", &[("title", "Heat")]), "Heat 可以观看了。");
        assert_eq!(Language::Pl.say("quoted", &[("title", "Heat")]), "„Heat”");
        assert_eq!(Language::Pl.say("ready", &[("title", "„Heat”")]), "„Heat” można już oglądać.");
        assert_eq!(Language::De.say("quoted", &[("title", "Heat")]), "„Heat“");
        assert_eq!(Language::De.say("ready", &[("title", "„Heat“")]), "„Heat“ ist bereit zum Ansehen.");
        assert_eq!(Language::Tr.say("quoted", &[("title", "Heat")]), "“Heat”");
        assert_eq!(Language::Tr.say("ready", &[("title", "“Heat”")]), "“Heat” izlemeye hazır.");
        assert_eq!(Language::Ja.say("quoted", &[("title", "Heat")]), "「Heat」");
        assert_eq!(Language::Ja.say("ready", &[("title", "「Heat」")]), "「Heat」を視聴できるようになりました。");
        assert_eq!(Language::Ko.say("quoted", &[("title", "Heat")]), "“Heat”");
        assert_eq!(Language::Ko.say("ready", &[("title", "“Heat”")]), "“Heat” 시청 준비가 되었습니다.");
        assert_eq!(Language::Es.say("missing", &[]), "", "nothing for a key no language has");
    }

    #[test]
    fn counts_take_the_languages_forms() {
        assert_eq!(Language::En.say_counted("news", 3, &[]), "3 of your requests have news.");
        assert_eq!(Language::En.say_counted("news", 1, &[]), "1 of your requests has news.");
        assert_eq!(Language::Fr.say_counted("news", 0, &[]), "0 de vos demandes a du nouveau.");
        assert_eq!(Language::Es.say_counted("news", 2, &[]), "2 de tus solicitudes tienen novedades.");
        assert_eq!(Language::ZhCn.say_counted("news", 3, &[]), "你的 3 个请求有新动态。");
        assert_eq!(Language::ZhTw.say_counted("news", 3, &[]), "你的 3 個請求有新動態。");
        assert_eq!(Language::De.say_counted("news", 1, &[]), "1 deiner Anfragen hat Neuigkeiten.");
        assert_eq!(Language::De.say_counted("news", 0, &[]), "0 deiner Anfragen haben Neuigkeiten.");
        assert_eq!(Language::De.say_counted("seasonList", 3, &[("list", "1–3")]), "Staffeln 1–3");
        assert_eq!(Language::De.plural(1), "one");
        assert_eq!(Language::De.plural(2_000_000), "other");
        // Turkish keeps the noun singular after a number, in both forms.
        assert_eq!(Language::Tr.say_counted("news", 1, &[]), "1 isteğinizde yenilik var.");
        assert_eq!(Language::Tr.say_counted("news", 0, &[]), "0 isteğinizde yenilik var.");
        assert_eq!(Language::Tr.say_counted("seasonList", 3, &[("list", "1–3")]), "Sezon 1–3");
        assert_eq!(Language::Tr.plural(1), "one");
        assert_eq!(Language::Tr.plural(0), "other");
        assert_eq!(Language::ZhCn.plural(2_000_000), "other");
        // Japanese has one form, with a counter after the number.
        assert_eq!(Language::Ja.say_counted("news", 1, &[]), "1件のリクエストに新しい動きがあります。");
        assert_eq!(Language::Ja.say_counted("news", 3, &[]), "3件のリクエストに新しい動きがあります。");
        assert_eq!(Language::Ja.say_counted("seasonList", 3, &[("list", "1–3")]), "シーズン1–3");
        assert_eq!(Language::Ja.plural(1), "other");
        // Korean has one form, the counter after the number.
        assert_eq!(Language::Ko.say_counted("news", 1, &[]), "요청 1개에 새 소식이 있습니다.");
        assert_eq!(Language::Ko.say_counted("seasonList", 1, &[("list", "2")]), "시즌 2");
        assert_eq!(Language::Ko.plural(1), "other");
        assert_eq!(Language::Fr.plural(2_000_000), "many");
        assert_eq!(Language::En.plural(2_000_000), "other");
    }

    #[test]
    fn polish_counts_whole_numbers_in_three_forms() {
        let forms: Vec<&str> =
            [1, 2, 4, 5, 12, 14, 22, 25, 101, 112].into_iter().map(|n| Language::Pl.plural(n)).collect();
        assert_eq!(forms, ["one", "few", "few", "many", "many", "many", "few", "many", "many", "many"]);
        assert_eq!(Language::Pl.plural(0), "many");
        assert_eq!(Language::Pl.say_counted("seasonList", 1, &[("list", "2")]), "Sezon 2");
        assert_eq!(Language::Pl.say_counted("seasonList", 3, &[("list", "1–3")]), "Sezony 1–3");
        assert_eq!(Language::Pl.say_counted("seasonList", 12, &[("list", "1–12")]), "Sezony 1–12");
        assert_eq!(Language::Pl.say_counted("news", 5, &[]), "W 5 z twoich próśb jest coś nowego.");
        // Each form is in the catalog, not taken from English.
        for form in ["one", "few", "many", "other"] {
            assert!(Language::Pl.notices().contains_key(&format!("news_{form}")), "news_{form}");
        }
    }

    #[test]
    fn values_are_filled_in_once() {
        assert_eq!(fill("{{a}} and {{ b }}", &[("a", "{{b}}"), ("b", "x")]), "{{b}} and x");
        assert_eq!(fill("{{unknown}} {{", &[]), "{{unknown}} {{");
    }
}
