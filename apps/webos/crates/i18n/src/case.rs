//! Capitals and small letters as the language shown writes them. Rust's own case mappings are
//! Unicode's defaults, right for every language Pley is in but Turkish, where the dotted and the
//! dotless i are two letters: "i" in capitals is "İ" and "I" in small letters is "ı" ("İzle",
//! "DİĞER GRUPLAR"). Ids, codes and file names keep Rust's mappings, the same in every language.

use crate::{Language, language};

/// `text` in capitals, as the language shown writes them: "Regions" → "REGIONS", Turkish
/// "Diğer gruplar" → "DİĞER GRUPLAR".
pub fn upper(text: &str) -> String {
    upper_in(language(), text)
}

/// `text` with its first letter a capital, as the language shown writes it.
pub fn upper_first(text: &str) -> String {
    first_in(text, upper)
}

/// `text` with its first letter a small one, as the language shown writes it: "Işık" → "ışık" in
/// Turkish.
pub fn lower_first(text: &str) -> String {
    first_in(text, |first| lower_in(language(), first))
}

/// `text` in small letters with the dotted and the dotless i alike, for finding words whatever
/// their case and the language they are in: "İSTANBUL", "Istanbul" and "istanbul" are all
/// "istanbul".
pub fn caseless(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'İ' | 'ı' => out.push('i'),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

pub(crate) fn upper_in(language: Language, text: &str) -> String {
    if language != Language::Tr {
        return text.to_uppercase();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'i' => out.push('İ'),
            c => out.extend(c.to_uppercase()),
        }
    }
    out
}

pub(crate) fn lower_in(language: Language, text: &str) -> String {
    if language != Language::Tr {
        return text.to_lowercase();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'I' => out.push('ı'),
            'İ' => out.push('i'),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// `text` with `f` applied to its first character.
fn first_in(text: &str, f: impl FnOnce(&str) -> String) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else { return String::new() };
    let mut out = f(first.encode_utf8(&mut [0; 4]));
    out.push_str(chars.as_str());
    out
}
