//! As much XML as the tasks need: the elements of a file, with their attributes, in order.

use std::ops::Range;

/// An element's opening tag.
#[derive(Debug)]
pub struct Tag<'a> {
    /// Its name, with its prefix.
    pub name: &'a str,
    /// Its attributes' names, and where their values are in the text.
    attributes: Vec<(&'a str, Range<usize>)>,
    text: &'a str,
}

impl<'a> Tag<'a> {
    /// The attribute's value as it is written.
    pub fn get(&self, attribute: &str) -> Option<&'a str> {
        self.at(attribute).map(|range| &self.text[range])
    }

    /// Where the attribute's value is in the text.
    pub fn at(&self, attribute: &str) -> Option<Range<usize>> {
        self.attributes.iter().find(|(name, _)| *name == attribute).map(|(_, range)| range.clone())
    }
}

/// Every opening tag of `text`, a file that is well formed.
pub fn tags(text: &str) -> Vec<Tag<'_>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(open) = text[at..].find('<').map(|i| at + i) {
        let rest = &text[open..];
        if rest.starts_with("<!--") {
            at = rest.find("-->").map_or(text.len(), |i| open + i + 3);
            continue;
        }
        if rest[1..].starts_with(['?', '!', '/']) {
            at = rest.find('>').map_or(text.len(), |i| open + i + 1);
            continue;
        }
        let name_end = rest.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(rest.len());
        let mut tag = Tag { name: &rest[1..name_end], attributes: Vec::new(), text };
        at = open + name_end;
        // Attribute by attribute: a quoted value may hold a `>`.
        loop {
            at += text[at..].len() - text[at..].trim_start().len();
            let rest = &text[at..];
            let Some(equals) = rest.find('=').filter(|_| !rest.starts_with(['>', '/'])) else { break };
            let name = rest[..equals].trim_end();
            let after = &rest[equals + 1..];
            let quoted = after.trim_start();
            let Some(quote) = quoted.chars().next().filter(|c| matches!(c, '"' | '\'')) else { break };
            let from = at + equals + 1 + (after.len() - quoted.len()) + 1;
            let Some(len) = text[from..].find(quote) else { break };
            tag.attributes.push((name, from..from + len));
            at = from + len + 1;
        }
        found.push(tag);
    }
    found
}

/// `value` as an attribute holds it.
pub fn escape(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_element_and_its_attributes() {
        let text = "<?xml version=\"1.0\"?>\n<!-- <no a=\"1\"/> -->\n<a:one x=\"1\"\n   y = 'a > b'/><two>text</two><three z=\"\" />";
        let tags = tags(text);
        assert_eq!(tags.iter().map(|t| t.name).collect::<Vec<_>>(), ["a:one", "two", "three"]);
        assert_eq!(tags[0].get("x"), Some("1"));
        assert_eq!(tags[0].get("y"), Some("a > b"));
        assert_eq!(&text[tags[0].at("x").unwrap()], "1");
        assert_eq!(tags[0].get("version"), None);
        assert_eq!(tags[2].get("z"), Some(""));
    }

    #[test]
    fn a_value_is_escaped() {
        assert_eq!(escape("CN=\"A & B\""), "CN=&quot;A &amp; B&quot;");
    }
}
