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

/// What an address goes on with. An apostrophe can be in one, and one that
/// ends a quoted address has no letter after it.
const REST: &str = r#"(?:[^\s"'<>]|'[\w%/~&=+-]|<private>)"#;
/// An address with its scheme, to its end, also written within another
/// (`http%3A%2F%2F…`): its path can hold a name and a password that the
/// server doesn't know.
static URL: LazyLock<Regex> = LazyLock::new(|| regex(&format!("([a-z][a-z0-9+.-]*)(://|%3A%2F%2F){REST}+")));
/// One without a scheme, by the host in it that the server knew, with who
/// signs in there.
static KNOWN_HOST: LazyLock<Regex> =
    LazyLock::new(|| regex(&format!(r#"(?:[^\s"'<>]|<private>)+@<private>{REST}*|<private>[:/?#]{REST}+"#)));
/// A host by itself in quotes or brackets, as errors name the one that
/// can't be reached or whose certificate is another's.
static HOST: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(["'(\[])(?:\*\.)?(?:[a-z0-9_-]+\.)+[a-z][a-z0-9-]*\.?(:\d{1,5})?(["')\]])"#));
static EMAIL: LazyLock<Regex> = LazyLock::new(|| regex(r"[\w.+-]+@[\w-]+\.[\w.-]+"));
/// A path from its drive, its share (its backslashes doubled where it is
/// quoted) or the root on. `/api/…` is Pley's own
/// (and logged without its codes), and the folders a system comes with say
/// nothing of anyone.
static PATH: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(^|[\s"'`(\[{<=,;:|])((?:\\{2,4}\?\\{1,2})?[a-z]:[\\/]|\\{2,}[^\s\\]|/[^\s/])"#));
static PUBLIC_PATH: LazyLock<Regex> = LazyLock::new(|| regex(r"^/(?:api|dev|proc|sys|usr|lib|lib64)(?:/\S*|\b)"));
static MEDIA_FILE: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r"\.({EXTENSIONS})\b")));
static FILE_NAME: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r#"[^\s"'`/\\<>]+\.({EXTENSIONS})\b"#)));
static OS_ERROR: LazyLock<Regex> = LazyLock::new(|| regex(r"\(os error \d+\)"));
static IPV4: LazyLock<Regex> = LazyLock::new(|| regex(r"\b(?:\d{1,3}\.){3}\d{1,3}\b"));
static IPV6: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?:[0-9a-f]{0,4}:){2,7}(?:(?:\d{1,3}\.){3}\d{1,3}|[0-9a-f]{0,4})"));
/// Ids and keys: long, in one piece.
static TOKEN: LazyLock<Regex> = LazyLock::new(|| regex(r"[A-Za-z0-9_+=-]{24,}"));

/// Hosts named for what runs on them, as containers' are: they tell
/// nothing of anyone, and the log is full of these words.
const PLAIN_HOSTS: [&str; 5] = ["localhost", "transcoder", "radarr", "sonarr", "pley"];

fn regex(pattern: &str) -> Regex {
    RegexBuilder::new(pattern).case_insensitive(true).build().expect("a valid pattern")
}

/// What this server knows to be private.
#[derive(Default)]
pub struct Known {
    /// Keys, passwords and codes: taken out wherever they are.
    pub secrets: Vec<String>,
    /// The hosts of addresses: taken out as whole words, as one may be the
    /// start of another.
    pub hosts: Vec<String>,
    /// The names of accounts, of the server, of Live TV's sources: taken
    /// out as whole words, in any case.
    pub names: Vec<String>,
}

impl Known {
    /// The host of an address, which errors name alone, and who signs in
    /// there. An address goes whole, known or not.
    pub fn address(&mut self, address: &str) {
        if let Ok(url) = url::Url::parse(address) {
            self.hosts.extend(url.host_str().filter(|host| !PLAIN_HOSTS.contains(host)).map(str::to_owned));
            self.secrets.extend(url.password().map(str::to_owned));
            self.secrets.extend(Some(url.username().to_owned()));
            // What a playlist's address asks for by these names isn't private,
            // and says what kind of stream failed.
            let asked = url.query_pairs().filter(|(name, value)| {
                !matches!(&**name, "type" | "output" | "format") && !matches!(&**value, "true" | "false")
            });
            self.secrets.extend(asked.map(|(_, value)| value.into_owned()));
        }
        if !address.contains("://") {
            self.hosts.push(address.to_owned());
        }
    }
}

#[derive(Default)]
pub struct Scrubber {
    secrets: Option<Regex>,
    names: Option<Regex>,
    /// The addresses met, by the names they were given.
    addresses: HashMap<IpAddr, String>,
}

impl Scrubber {
    /// Takes out what is `known`; fails rather than leave some of it in.
    pub fn new(known: &Known) -> Result<Self, regex::Error> {
        // An address of this computer, or two letters, tell nothing.
        let told = |s: &str| s.chars().count() >= 4 && !matches!(s, "localhost" | "127.0.0.1" | "0.0.0.0");
        let mut forms: Vec<String> = known
            .secrets
            .iter()
            .map(|secret| secret.trim())
            .filter(|s| told(s))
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
        // `%2F` before it is a sign of its own, not two letters more.
        let form = |s: &String| match s.len() < 8 {
            true => format!(r"(?:%[0-9a-f]{{2}}|\b{{start-half}}){}\b{{end-half}}", regex::escape(s)),
            false => regex::escape(s),
        };
        let mut names: Vec<&str> = known.names.iter().map(|n| n.trim()).filter(|n| n.chars().count() >= 2).collect();
        names.sort_by_key(|name| std::cmp::Reverse(name.len()));
        let mut hosts: Vec<&str> = known.hosts.iter().map(|h| h.trim()).filter(|h| told(h)).collect();
        hosts.sort_by_key(|host| std::cmp::Reverse(host.len()));
        let whole = |s: &&str| format!(r"\b{{start-half}}{}\b{{end-half}}", regex::escape(s));
        Ok(Self {
            secrets: any_of(forms.iter().map(form).chain(hosts.iter().map(whole)).collect())?,
            names: any_of(names.iter().map(whole).collect())?,
            addresses: HashMap::new(),
        })
    }

    /// `text`, line by line, without what is private.
    pub fn clean(&mut self, text: &str) -> String {
        text.lines().map(|line| self.line(line)).collect::<Vec<_>>().join("\n")
    }

    fn line(&mut self, line: &str) -> String {
        // Addresses first, whole: a known word taken out of one could hide
        // where the rest of it ends.
        let mut line = URL
            .replace_all(line, |found: &Captures| match &found[1] {
                // A file's can have spaces, as any path.
                file if file.eq_ignore_ascii_case("file") => {
                    format!("file:/{}", found[0][file.len() + found[2].len()..].trim_start_matches('/'))
                }
                scheme => format!("{scheme}://<address>"),
            })
            .into_owned();
        if let Some(secrets) = &self.secrets {
            line = secrets.replace_all(&line, "<private>").into_owned();
        }
        line = KNOWN_HOST.replace_all(&line, "<address>").into_owned();
        line = EMAIL.replace_all(&line, "<email>").into_owned();
        line = without_paths(&line);
        line = FILE_NAME.replace_all(&line, "<file>.$1").into_owned();
        line = HOST.replace_all(&line, "$1<address>$2$3").into_owned();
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

fn any_of(patterns: Vec<String>) -> Result<Option<Regex>, regex::Error> {
    if patterns.is_empty() {
        return Ok(None);
    }
    RegexBuilder::new(&patterns.join("|")).case_insensitive(true).size_limit(64 << 20).build().map(Some)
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
            ..Known::default()
        };
        known.address("http://user:hunter22@tv.example.com:8080/get.php?username=user&password=hunter23");
        Scrubber::new(&known).unwrap()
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

    /// A provider's address can have a name and a password in its path, which
    /// the server doesn't know: nothing of an address stays.
    #[test]
    fn addresses_of_known_hosts_go_whole() {
        let mut known = Known::default();
        known.address("http://tv.example.com:8080");
        known.address("http://iptv.example.net/get.php?username=ann7&password=pw42&type=m3u_plus&output=mpegts");
        let mut s = Scrubber::new(&known).unwrap();
        for (text, clean) in [
            ("GET http://tv.example.com:8080/live/bob/hunter22/9.ts failed", "GET http://<address> failed"),
            ("GET http://iptv.example.net:80/live/bob/hunter22/9.ts failed", "GET http://<address> failed"),
            ("GET http://bob:hunter22@iptv.example.net/9.ts failed", "GET http://<address> failed"),
            ("iptv.example.net/live/bob/hunter22/9.ts failed", "<address> failed"),
            ("tcp connect to iptv.example.net:8080: refused", "tcp connect to <address> refused"),
            ("iptv.example.net: no route", "<private>: no route"),
            ("ann7 with pw42 isn't let in", "<private> with <private> isn't let in"),
            ("no stream of mpegts or m3u_plus", "no stream of mpegts or m3u_plus"),
        ] {
            assert_eq!(s.clean(text), clean);
        }
    }

    /// What the server knows of an address can be the start of another.
    #[test]
    fn an_address_goes_to_its_end() {
        let mut known = Known::default();
        for address in ["http://tv.example.com:8080/", "http://tv.example.com:80", "http://192.168.1.2", "10.0.0.1"] {
            known.address(address);
        }
        known.address("https://smith.family/list?user=ann7&hd=true");
        known.address("http://transcoder:7540");
        let mut s = Scrubber::new(&known).unwrap();
        for (text, clean) in [
            ("GET http://tv.example.com:8080/live/bob/secret77/9 failed", "GET http://<address> failed"),
            ("GET http://192.168.1.25:8080/live/bob/secret77/9 failed", "GET http://<address> failed"),
            ("192.168.1.25 and 10.0.0.12, not 10.0.0.1", "<private-1> and <private-2>, not <private>"),
            ("GET http://a.example/live/bob/it's77/9.ts failed", "GET http://<address> failed"),
            (
                "'http://a.example/x', 'b' and ('http://a.example/y')",
                "'http://<address>', 'b' and ('http://<address>')",
            ),
            (r#"{"url":"http://[2001:db8::1]:80/bob/x","n":1}"#, r#"{"url":"http://<address>","n":1}"#),
            ("to=http%3A%2F%2Fa.example%2Flive%2Fbob%2F9 failed", "to=http://<address> failed"),
            ("john@smith.family wrote", "<address> wrote"),
            ("as john:secret77@smith.family/x: no", "as <address> no"),
            ("path %2Fann7%2F9", "path <private>%2F9"),
            ("file:///mnt/media/Some Film (2001)/x.mkv: gone", "file:<path>.mkv"),
            ("[transcoder] it is true", "[transcoder] it is true"),
        ] {
            assert_eq!(s.clean(text), clean);
        }
    }

    /// A redirect's host or a channel's is one the server doesn't know.
    #[test]
    fn a_host_in_brackets_or_quotes_goes() {
        let mut s = Scrubber::default();
        for (text, clean) in [
            ("the provider can't be reached (line.my-tv.example)", "the provider can't be reached (<address>)"),
            (
                r#"not valid for name "a.example:443", only "*.b.example""#,
                r#"not valid for name "<address>:443", only "<address>""#,
            ),
            ("FFmpeg (7.1.1), (os error 5), [transcoder]", "FFmpeg (7.1.1), (os error 5), [transcoder]"),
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
            (r#"cannot read "\\\\nas\\media\\Some Film""#, r#"cannot read "<path>"#),
            (r#"cannot read "\\\\?\\D:\\Some Film""#, r#"cannot read "<path>"#),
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
