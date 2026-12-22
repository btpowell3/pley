//! Takes what is private out of text for the report: exactly what this
//! server knows to be (keys, passwords, addresses, accounts' names), and
//! whatever looks like an address, a key or a file's path. It can't know a
//! title or a name nobody told it, which is why the report has log lines
//! only when asked for, and the page asks to read it first.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;

use regex::{Captures, Regex, RegexBuilder};

/// The endings of files that are told apart in a path taken out: what
/// kind of file it was explains many a failure.
const EXTENSIONS: &str = "mkv|mp4|m4v|mov|avi|wmv|webm|mpe?g|m2ts|mts|ts|vob|iso|flv|strm|mp3|flac|m4a|m4b|aac|ac3|\
     eac3|dts|ogg|opus|wav|wma|srt|ass|ssa|sub|idx|sup|vtt|smi|nfo|jpe?g|png|webp|gif|db|toml|xml|m3u8?";

static URL: LazyLock<Regex> = LazyLock::new(|| regex(r#"\b([a-z][a-z0-9+.-]*)://[^\s"'<>]+"#));
static EMAIL: LazyLock<Regex> = LazyLock::new(|| regex(r"[\w.+-]+@[\w-]+\.[\w.-]+"));
/// A path from its drive, its share or the root on. `/api/…` is Pley's own
/// (and logged without its codes), and the folders a system comes with say
/// nothing of anyone.
static PATH: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(^|[\s"'`(\[{<=,;:|])((?:\\\\\?\\)?[a-z]:[\\/]|\\\\[^\s\\]|/[^\s/])"#));
static PUBLIC_PATH: LazyLock<Regex> = LazyLock::new(|| regex(r"^/(?:api|dev|proc|sys|usr|lib|lib64)(?:/\S*|\b)"));
static MEDIA_FILE: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r"\.({EXTENSIONS})\b")));
static FILE_NAME: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r#"[^\s"'`/\\<>]+\.({EXTENSIONS})\b"#)));
static OS_ERROR: LazyLock<Regex> = LazyLock::new(|| regex(r"\(os error \d+\)"));
static IPV4: LazyLock<Regex> = LazyLock::new(|| regex(r"\b(?:\d{1,3}\.){3}\d{1,3}\b"));
static IPV6: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?:[0-9a-f]{0,4}:){2,7}(?:(?:\d{1,3}\.){3}\d{1,3}|[0-9a-f]{0,4})"));
/// Ids and keys: long, in one piece.
static TOKEN: LazyLock<Regex> = LazyLock::new(|| regex(r"[A-Za-z0-9_+=-]{24,}"));

fn regex(pattern: &str) -> Regex {
    RegexBuilder::new(pattern).case_insensitive(true).build().expect("a valid pattern")
}

/// What this server knows to be private.
#[derive(Default)]
pub struct Known {
    /// Keys, passwords, codes and addresses: taken out wherever they are.
    pub secrets: Vec<String>,
    /// The names of accounts, of the server, of Live TV's sources: taken
    /// out as whole words, in any case.
    pub names: Vec<String>,
}

impl Known {
    /// An address, and its host by itself, which errors name alone.
    pub fn address(&mut self, address: &str) {
        if let Ok(url) = url::Url::parse(address) {
            self.secrets.extend(url.host_str().map(str::to_owned));
            self.secrets.extend(url.password().map(str::to_owned));
            self.secrets.extend(Some(url.username().to_owned()));
            self.secrets.extend(url.query_pairs().map(|(_, value)| value.into_owned()).filter(|v| v.len() >= 8));
        }
        self.secrets.push(address.to_owned());
    }
}

pub struct Scrubber {
    secrets: Option<Regex>,
    names: Option<Regex>,
    /// The addresses met, by the names they were given.
    addresses: HashMap<IpAddr, String>,
}

impl Scrubber {
    pub fn new(known: &Known) -> Self {
        let mut forms: Vec<String> = known
            .secrets
            .iter()
            .map(|secret| secret.trim())
            // An address of this computer, or two letters, tell nothing.
            .filter(|s| s.chars().count() >= 4 && !matches!(*s, "localhost" | "127.0.0.1" | "0.0.0.0"))
            .flat_map(|secret| {
                let encoded: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
                let json = serde_json::to_string(secret).unwrap_or_default();
                let json = json.strip_prefix('"').and_then(|json| json.strip_suffix('"')).unwrap_or(secret);
                [secret.to_owned(), encoded.replace('+', "%20"), encoded, json.to_owned()]
            })
            .collect();
        // The longest first: one may be the start of another.
        forms.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        forms.dedup();
        // A short one (a PIN) only by itself, not within a longer number.
        let form = |s: &String| match s.len() < 8 {
            true => format!(r"\b{{start-half}}{}\b{{end-half}}", regex::escape(s)),
            false => regex::escape(s),
        };
        let mut names: Vec<&str> = known.names.iter().map(|n| n.trim()).filter(|n| n.chars().count() >= 2).collect();
        names.sort_by_key(|name| std::cmp::Reverse(name.len()));
        let whole = |s: &&str| format!(r"\b{{start-half}}{}\b{{end-half}}", regex::escape(s));
        Self {
            secrets: any_of(forms.iter().map(form).collect()),
            names: any_of(names.iter().map(whole).collect()),
            addresses: HashMap::new(),
        }
    }

    /// `text`, line by line, without what is private.
    pub fn clean(&mut self, text: &str) -> String {
        text.lines().map(|line| self.line(line)).collect::<Vec<_>>().join("\n")
    }

    fn line(&mut self, line: &str) -> String {
        let mut line = line.to_owned();
        if let Some(secrets) = &self.secrets {
            line = secrets.replace_all(&line, "<private>").into_owned();
        }
        line = URL.replace_all(&line, "$1://<address>").into_owned();
        line = EMAIL.replace_all(&line, "<email>").into_owned();
        line = without_paths(&line);
        line = FILE_NAME.replace_all(&line, "<file>.$1").into_owned();
        line = IPV4.replace_all(&line, |found: &Captures| self.address(&found[0])).into_owned();
        line = IPV6
            .replace_all(&line, |found: &Captures| {
                let at = found.get(0).expect("the whole match");
                // `pley::api` has no address in it, nor does a time.
                let within = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
                if within(line[..at.start()].chars().next_back()) || within(line[at.end()..].chars().next()) {
                    return found[0].to_owned();
                }
                self.address(&found[0])
            })
            .into_owned();
        line = TOKEN.replace_all(&line, "<id>").into_owned();
        if let Some(names) = &self.names {
            line = names.replace_all(&line, "<name>").into_owned();
        }
        line
    }

    /// The name an address goes by in this report, the same each time.
    /// What isn't one stays, and so does this computer's own.
    fn address(&mut self, text: &str) -> String {
        let Ok(address) = text.parse::<IpAddr>() else { return text.to_owned() };
        self.ip(address)
    }

    pub fn ip(&mut self, address: IpAddr) -> String {
        if address.is_loopback() || address.is_unspecified() {
            return address.to_string();
        }
        let count = self.addresses.len() + 1;
        let kind = if private(address) { "private" } else { "public" };
        self.addresses.entry(address).or_insert_with(|| format!("<{kind}-{count}>")).clone()
    }
}

fn any_of(patterns: Vec<String>) -> Option<Regex> {
    if patterns.is_empty() {
        return None;
    }
    RegexBuilder::new(&patterns.join("|")).case_insensitive(true).size_limit(64 << 20).build().ok()
}

fn private(address: IpAddr) -> bool {
    let v4 = |ip: Ipv4Addr| {
        // Also carriers' and Tailscale's 100.64.0.0/10.
        ip.is_private() || ip.is_link_local() || (ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64)
    };
    let v6 = |ip: Ipv6Addr| ip.is_unique_local() || ip.is_unicast_link_local();
    match address {
        IpAddr::V4(ip) => v4(ip),
        IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or_else(|| v6(ip), v4),
    }
}

/// `line` with a path taken out from where it begins to the line's end: a
/// path can have spaces, so nothing tells where it ends. The kind of file
/// it was and the system's error number stay.
fn without_paths(line: &str) -> String {
    let mut from = 0;
    while let Some(found) = PATH.captures_at(line, from) {
        let start = found.get(2).expect("the path's start").start();
        let rest = &line[start..];
        let ending = MEDIA_FILE.captures_iter(rest).last();
        if ending.is_none()
            && let Some(public) = PUBLIC_PATH.find(rest)
        {
            from = start + public.end();
            continue;
        }
        let ending = ending.map(|m| format!(".{}", &m[1])).unwrap_or_default();
        let error = OS_ERROR.find(rest).map(|m| format!(" {}", m.as_str())).unwrap_or_default();
        return format!("{}<path>{ending}{error}", &line[..start]);
    }
    line.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scrubber() -> Scrubber {
        let mut known = Known {
            secrets: vec!["k3y+with/odd \"signs\"".into(), "4711".into(), "abc".into()],
            names: vec!["Zoë".into(), "Living Room".into(), "x".into()],
        };
        known.address("http://user:hunter22@tv.example.com:8080/get.php?username=user&password=hunter23");
        Scrubber::new(&known)
    }

    #[test]
    fn what_the_server_knows_goes_in_every_form() {
        let mut s = scrubber();
        for (text, clean) in [
            (r#"key k3y+with/odd "signs" sent"#, "key <private> sent"),
            ("key=k3y%2Bwith%2Fodd%20%22signs%22&a", "key=<private>&a"),
            ("key=k3y%2Bwith%2Fodd+%22signs%22&a", "key=<private>&a"),
            (r#"{"key":"k3y+with/odd \"signs\""}"#, r#"{"key":"<private>"}"#),
            ("no route to TV.example.com", "no route to <private>"),
            ("password hunter22, then hunter23", "password <private>, then <private>"),
            // A PIN isn't looked for within a number.
            ("PIN 4711 after 14711 ms", "PIN <private> after 14711 ms"),
            ("zoë and Zoës in the living room", "<name> and Zoës in the <name>"),
            // Too short to look for.
            ("abc x", "abc x"),
        ] {
            assert_eq!(s.clean(text), clean);
        }
    }

    #[test]
    fn addresses_get_a_name_each() {
        let mut s = scrubber();
        assert_eq!(
            s.clean("10.0.0.5:7539 to 8.8.8.8, again 10.0.0.5, [fd00::5]:80, 100.101.1.1"),
            "<private-1>:7539 to <public-2>, again <private-1>, [<private-4>]:80, <private-3>"
        );
        assert_eq!(s.ip("8.8.8.8".parse().unwrap()), "<public-2>");
        for kept in ["127.0.0.1:7539", "0.0.0.0", "[::]:7539", "pley::api::cafe", "at 10:20:30", "FFmpeg 7.1.1"] {
            assert_eq!(s.clean(kept), kept);
        }
        assert_eq!(s.clean("GET https://a.example/x?y=1: timed out"), "GET https://<address> timed out");
        assert_eq!(s.clean("sent to ann@example.org"), "sent to <email>");
        assert_eq!(s.clean("session 0123456789abcdef0123456789 ended"), "session <id> ended");
    }

    #[test]
    fn paths_go_to_the_end_of_the_line() {
        let mut s = scrubber();
        for (text, clean) in [
            ("no key frames for /mnt/a b/Some Film (2001).mkv: broken", "no key frames for <path>.mkv"),
            (r"cannot open D:\Films\Some Film.mp4: denied (os error 5)", "cannot open <path>.mp4 (os error 5)"),
            (r"cannot read \\nas\media\x", "cannot read <path>"),
            (r#"cannot read "\\?\D:\x""#, r#"cannot read "<path>"#),
            ("path=/config/pley.db", "path=<path>.db"),
            ("Some.Film.2001.mkv is broken", "<file>.mkv is broken"),
            ("cannot open /dev/dri/renderD128: denied", "cannot open /dev/dri/renderD128: denied"),
            ("GET /api/files/1 then /mnt/x", "GET /api/files/1 then <path>"),
            ("/usr/share/films/Some Film.mkv", "<path>.mkv"),
            ("and/or 5 / 10", "and/or 5 / 10"),
            ("one\ntwo /mnt/x y\nthree", "one\ntwo <path>\nthree"),
        ] {
            assert_eq!(s.clean(text), clean);
        }
    }
}
