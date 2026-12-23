//! The report of Settings → Troubleshooting: this server in a page of
//! Markdown, to give someone who can help.
//!
//! It is built from what is known to be safe to share (versions, settings
//! by name, counts, codes), never from an error's own words, which name
//! files and addresses. No title, account or device is named. Log lines go
//! in only when asked for, through [`super::scrub`]: the one part that can
//! have something private left in it.

use std::fmt::Write;

use pley_transcoder_api::TranscoderStatus;
use serde_json::Value;

use super::scrub::{Known, Scrubber};
use super::{Check, Findings, Status};
use crate::logging::read::{self, Entry, Level};
use crate::network::Kind;
use crate::plays::Play;
use crate::settings::Settings;
use crate::state::AppState;

/// The longest report, in characters: GitHub takes 65,536 in an issue, and
/// the page adds a few lines.
const MAX_REPORT: usize = 60_000;
/// The most of it log lines take.
const MAX_LOG: usize = 30_000;
/// The lines kept of a log entry, how many more of an error's causes, and
/// how much of each.
const ENTRY_LINES: usize = 3;
const CAUSE_LINES: usize = 5;
const ENTRY_LINE: usize = 400;

/// The settings named in the report: none that holds a key, a name, an
/// address or a folder.
const SETTINGS: [&str; 24] = [
    "hwaccel",
    "hardware_decoding",
    "tonemapping",
    "transcode_video",
    "max_transcodes",
    "max_video_transcodes",
    "transcode_preset",
    "throttle_transcodes",
    "transcode_in_memory",
    "scan_interval_minutes",
    "watch_libraries",
    "detect_markers",
    "introdb",
    "seek_previews",
    "previews_in_background",
    "library_work",
    "library_work_max_cpu",
    "read_nfo",
    "strm_files",
    "strm_probe",
    "tv_metadata",
    "third_party_apps",
    "cast_devices",
    "requests",
];
const LOG: &str = "Log: warnings and errors";
/// The values of a check named in the report.
const VALUES: [&str; 8] = ["place", "free", "total", "percent", "count", "version", "server", "name"];

/// The report's text. With `log`, the log's last warnings and errors too.
pub async fn text(state: &AppState, findings: &Findings, log: bool) -> String {
    let settings = state.settings.get();
    let known = known(state, &settings).await;
    let scrubber = known.and_then(|known| Ok(Scrubber::new(&known)?));
    // What can't be told private stays out, with the words it may be in.
    let all_known = scrubber.is_ok();
    let mut scrubber = scrubber.unwrap_or_else(|err| {
        tracing::warn!("a report leaves out what may name someone, as that couldn't be looked up: {err:#}");
        Scrubber::default()
    });
    let status = tokio::time::timeout(std::time::Duration::from_secs(3), state.transcoder.status()).await;
    let status = status.ok().and_then(Result::ok);

    let mut out = String::new();
    server(&mut out, findings);
    health(&mut out, &findings.checks);
    settings_used(&mut out, &settings);
    hardware(&mut out, state);
    libraries(&mut out, state).await;
    network(&mut out, state, &settings, &mut scrubber);
    usage(&mut out, state, status.as_ref());
    let mut last = state.plays.list(status.as_ref().map_or(&[], |status| &status.jobs));
    if !all_known {
        for play in &mut last {
            play.reasons.clear();
            play.player_error = None;
        }
    }
    plays(&mut out, &last, &mut scrubber);
    if log && !all_known {
        heading(&mut out, LOG);
        out.push_str("left out: the names and passwords to take out of it couldn't be read from the database\n");
    } else if log {
        let path = state.config.log_file();
        let query = read::Query { level: Some(Level::Warn), limit: read::MAX_ENTRIES, ..Default::default() };
        let page = crate::util::blocking(move || Ok(read::page(&path, &query)?)).await;
        let entries = page.map(|page| page.entries).unwrap_or_default();
        log_lines(&mut out, &entries, &mut scrubber);
    }
    if let Some((at, _)) = out.char_indices().nth(MAX_REPORT) {
        out.truncate(at);
    }
    out
}

/// Everything private this server knows of itself.
async fn known(state: &AppState, settings: &Settings) -> anyhow::Result<Known> {
    let mut known = Known::default();
    known.secrets.extend(
        [
            &settings.tmdb_api_key,
            &settings.tvdb_api_key,
            &settings.tvdb_pin,
            &settings.fanart_api_key,
            &settings.introdb_api_key,
            &settings.opensubtitles_api_key,
            &settings.opensubtitles_username,
            &settings.opensubtitles_password,
            &settings.radarr_api_key,
            &settings.sonarr_api_key,
        ]
        .into_iter()
        .cloned(),
    );
    known.secrets.extend(state.config.transcoder_token.clone());
    known.secrets.push(state.server_id());
    let addresses = settings.proxy_addresses.iter().chain([&settings.radarr_url, &settings.sonarr_url]);
    for address in addresses.chain(state.config.transcoder_url.as_ref()).filter(|address| !address.is_empty()) {
        known.address(address);
    }
    known.names.push(settings.server_name.clone());
    let db = &state.db.read;
    let sources: Vec<(String, String, String, String, String)> =
        sqlx::query_as("SELECT name, url, username, password, guide_url FROM live_sources").fetch_all(db).await?;
    for (name, url, username, password, guide_url) in sources {
        known.names.push(name);
        known.secrets.extend([username, password]);
        known.address(&url);
        known.address(&guide_url);
    }
    let codes: Vec<String> = sqlx::query_scalar("SELECT code FROM invites").fetch_all(db).await?;
    known.secrets.extend(codes);
    let accounts: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT username, display_name FROM users").fetch_all(db).await?;
    for (username, display_name) in accounts {
        known.names.extend(display_name);
        known.names.push(username);
    }
    Ok(known)
}

fn heading(out: &mut String, title: &str) {
    let _ = writeln!(out, "\n**{title}**\n");
}

fn server(out: &mut String, findings: &Findings) {
    let server = &findings.server;
    let _ = writeln!(
        out,
        "- Pley {} ({}) on {} {}{}, up {}",
        server.version,
        server.commit,
        server.os,
        server.arch,
        if server.container { ", in a container" } else { "" },
        lasted(server.uptime_secs)
    );
    let _ = writeln!(
        out,
        "- Transcoder {}{}, FFmpeg {}",
        server.transcoder_version.as_deref().unwrap_or("not running"),
        if server.transcoder_managed { "" } else { ", started apart from Pley" },
        server.ffmpeg_version.as_deref().unwrap_or("not found")
    );
}

fn health(out: &mut String, checks: &[Check]) {
    heading(out, "Health");
    for check in checks {
        let status = match check.status {
            Status::Error => "error",
            Status::Warning => "warning",
            Status::Note => "note",
            Status::Unknown => "unknown",
            Status::Ok => "ok",
        };
        let values: Vec<String> = VALUES
            .iter()
            .filter_map(|name| {
                let value = check.values.get(*name)?;
                Some(match (*name, value.as_u64(), value) {
                    ("free" | "total", Some(bytes), _) => format!("{name} {}", size(bytes)),
                    (_, _, Value::String(text)) => format!("{name} {text}"),
                    _ => format!("{name} {value}"),
                })
            })
            .collect();
        let values = if values.is_empty() { String::new() } else { format!(" ({})", values.join(", ")) };
        let _ = writeln!(out, "- {status}: {} {}{values}", check.id, check.reason);
    }
}

fn settings_used(out: &mut String, settings: &Settings) {
    heading(out, "Settings");
    let all = serde_json::to_value(settings).unwrap_or_default();
    let used: Vec<String> = SETTINGS
        .iter()
        .filter_map(|name| {
            let value = all.get(name)?;
            Some(format!("{name} {}", value.as_str().map_or_else(|| value.to_string(), str::to_owned)))
        })
        .collect();
    let _ = writeln!(out, "{}", used.join(", "));
}

fn hardware(out: &mut String, state: &AppState) {
    let Some(info) = state.transcoder.info() else { return };
    heading(out, "Transcoder");
    let caps = &info.capabilities;
    let list = |names: Vec<&str>| if names.is_empty() { "none".to_owned() } else { names.join(", ") };
    let _ = writeln!(out, "- Encoders: {}", list(caps.encoders.iter().map(|e| e.name.as_str()).collect()));
    let _ = writeln!(out, "- Decoding: {}", list(caps.hwaccels.iter().map(String::as_str).collect()));
    let _ = writeln!(out, "- Tone mapping: {}", list(caps.tonemappers.iter().map(|t| t.as_str()).collect()));
    let _ = writeln!(out, "- Dolby Vision: {}, HDR kept: {}", yes(caps.dolby_vision), yes(caps.hdr_transcode));
}

async fn libraries(out: &mut String, state: &AppState) {
    let db = &state.db.read;
    let files: Vec<(String, i64)> = sqlx::query_as(
        "SELECT l.kind, (SELECT COUNT(*) FROM media_files f WHERE f.library_id = l.id) FROM libraries l
         WHERE l.kind <> 'recordings' ORDER BY l.position, l.id",
    )
    .fetch_all(db)
    .await
    .unwrap_or_default();
    if files.is_empty() {
        return;
    }
    heading(out, "Libraries");
    let sizes: Vec<String> = files.iter().map(|(kind, files)| format!("{kind} ({} files)", about(*files))).collect();
    let _ = writeln!(out, "{}", sizes.join(", "));
}

fn network(out: &mut String, state: &AppState, settings: &Settings, scrubber: &mut Scrubber) {
    heading(out, "Network");
    for listener in state.network.listeners() {
        let kind = match listener.kind {
            Kind::Web => "Pley",
            Kind::Plex => "Plex-compatible API",
            Kind::Jellyfin => "Jellyfin-compatible API",
            Kind::Discovery => "discovery",
        };
        let failed = if listener.error.is_some() { ", not listening" } else { "" };
        let _ =
            writeln!(out, "- {kind}: {} port {}{failed}", scrubber.ip(listener.address.ip()), listener.address.port());
    }
    let proxies: Vec<String> = settings
        .proxy_addresses
        .iter()
        .filter_map(|address| url::Url::parse(address).ok())
        .map(|url| format!("{} port {}", url.scheme(), url.port_or_known_default().unwrap_or_default()))
        .collect();
    let _ = writeln!(out, "- Proxy addresses: {}", if proxies.is_empty() { "none".into() } else { proxies.join(", ") });
}

fn usage(out: &mut String, state: &AppState, status: Option<&TranscoderStatus>) {
    heading(out, "Now");
    if let Some(used) = state.resources.memory_used(std::time::Duration::from_secs(60)) {
        let _ = writeln!(out, "- Memory in use: {used:.0} %");
    }
    let _ = writeln!(out, "- Playing: {}", state.sessions.list().len());
    let Some(status) = status else { return };
    let _ = writeln!(
        out,
        "- FFmpeg running: {} of {}, {} on the GPU; failures since it started: {} of {}",
        status.running_processes,
        status.max_jobs,
        status.hw_processes,
        status.counters.process_failures,
        status.counters.processes_started
    );
}

fn plays(out: &mut String, plays: &[Play], scrubber: &mut Scrubber) {
    if plays.is_empty() {
        return;
    }
    heading(out, "Recent plays (newest first, UTC)");
    for play in plays {
        let kind = play.device_kind.and_then(|kind| serde_json::to_value(kind).ok());
        let kind = kind.as_ref().and_then(Value::as_str).unwrap_or("other");
        let _ = write!(out, "- {} {kind}, {} app", minute(play.at), play.api);
        if let Some(media) = &play.media {
            let _ = write!(out, ": {media}");
        }
        match (play.method, &play.failure) {
            (Some(method), _) => {
                let _ = write!(out, " → {}", format!("{method:?}").to_lowercase());
            }
            (None, Some(failure)) => {
                let _ = write!(out, " → failed ({})", failure.code);
            }
            (None, None) => {}
        }
        if let Some(encoder) = &play.encoder {
            let _ = write!(out, " with {encoder}");
        }
        if let Some(speed) = play.speed {
            let _ = write!(out, " at {speed:.1}×");
        }
        if play.transcode_error.is_some() {
            let _ = write!(out, ", which failed");
        }
        if let Some(kbps) = play.max_bitrate {
            let _ = write!(out, ", up to {kbps} kbps");
        }
        if !play.reasons.is_empty() {
            let _ = write!(out, ". {}", scrubber.clean(&play.reasons.join(" ")));
        }
        if play.after.is_some() || play.player_error.is_some() {
            let after = [play.after, play.player_error.as_deref()].into_iter().flatten().collect::<Vec<_>>();
            let _ = write!(out, " Asked again after: {}.", after.join(", "));
        }
        out.push('\n');
    }
}

/// The lines of an entry that say what happened: where a panic was, not its
/// backtrace, and an error down to its first cause, the last in the list.
fn gist(message: &str) -> impl Iterator<Item = &str> {
    let lines = || message.lines().filter(|line| !line.trim().is_empty());
    let at = lines().position(|line| line.trim() == "Caused by:");
    let head = lines().take(at.map_or(ENTRY_LINES, |at| at.min(ENTRY_LINES)));
    let trace = |line: &&str| !line.trim_start().starts_with("Stack backtrace:");
    let causes: Vec<&str> = at.map(|at| lines().skip(at + 1).take_while(trace).collect()).unwrap_or_default();
    let first = causes.len().saturating_sub(CAUSE_LINES);
    head.chain(at.map(|_| "Caused by:")).chain(causes.into_iter().skip(first))
}

/// The log's last warnings and errors, `entries` being the newest first:
/// the oldest are left out where there are too many, and an entry that
/// comes again and again is there once.
fn log_lines(out: &mut String, entries: &[Entry], scrubber: &mut Scrubber) {
    let mut lines: Vec<(String, &Entry, usize)> = Vec::new();
    for entry in entries {
        // Cut once cleaned: half a password isn't known for one.
        let kept = gist(&entry.message).map(|line| scrubber.clean(line).chars().take(ENTRY_LINE).collect::<String>());
        let text = kept.collect::<Vec<_>>().join("\n");
        match lines.iter_mut().find(|(seen, first, _)| *seen == text && first.level == entry.level) {
            Some((.., times)) => *times += 1,
            None => lines.push((text, entry, 1)),
        }
    }
    let mut room = MAX_LOG;
    let mut shown: Vec<String> = Vec::new();
    for (text, entry, times) in lines {
        let again = if times > 1 { format!(" (×{times})") } else { String::new() };
        let line = format!("{} {} {text}{again}", entry.at.get(..19).unwrap_or_default(), entry.level.name());
        let Some(left) = room.checked_sub(line.chars().count() + 1) else { break };
        room = left;
        shown.push(line);
    }
    shown.reverse();
    heading(out, LOG);
    if shown.is_empty() {
        out.push_str("none\n");
        return;
    }
    let text = shown.join("\n");
    // Longer than any in the text, or the text could end it.
    let ticks = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(ticks.max(2) + 1);
    let _ = writeln!(out, "{fence}text\n{text}\n{fence}");
}

fn yes(yes: bool) -> &'static str {
    if yes { "yes" } else { "no" }
}

/// `2026-12-21 10:20`.
fn minute(secs: i64) -> String {
    let [year, month, day, hour, minute, _] = crate::util::utc(secs);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

fn lasted(secs: u64) -> String {
    match secs {
        0..3600 => format!("{} min", secs / 60),
        3600..172_800 => format!("{} h", secs / 3600),
        _ => format!("{} days", secs / 86_400),
    }
}

fn size(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / f64::from(1 << 30))
}

/// A count, no closer than helps: how many files someone has is theirs.
fn about(count: i64) -> String {
    match count {
        ..=0 => "0".into(),
        1..100 => "under 100".into(),
        100..1000 => "hundreds of".into(),
        1000..10_000 => "thousands of".into(),
        10_000..100_000 => "tens of thousands of".into(),
        _ => "over 100,000".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: usize, message: &str) -> Entry {
        Entry { at: format!("2026-12-21T10:00:{:02}.000001Z", n % 60), level: Level::Warn, message: message.into() }
    }

    #[test]
    fn an_error_keeps_its_causes() {
        let kept = |message: &str| gist(message).map(str::trim).collect::<Vec<_>>().join("|");
        assert_eq!(
            kept("internal error error=saving the poster\n\nCaused by:\n    No space left on device (os error 28)"),
            "internal error error=saving the poster|Caused by:|No space left on device (os error 28)"
        );
        assert_eq!(
            kept("a\nb\nc\nd\n\nCaused by:\n    0: one\n    1: two\n\nStack backtrace:\n   0: main"),
            "a|b|c|Caused by:|0: one|1: two"
        );
        let deep = (0..9).fold("a\n\nCaused by:".to_owned(), |all, n| format!("{all}\n    {n}: why"));
        assert_eq!(kept(&deep), "a|Caused by:|4: why|5: why|6: why|7: why|8: why");
        assert_eq!(kept("panicked\nat a\n\nb\nc"), "panicked|at a|b");
    }

    /// Half a password isn't known for one: a line is cut once it is clean.
    #[test]
    fn a_line_is_cut_after_it_is_clean() {
        let known = Known { secrets: vec!["hunter22abc".into()], ..Known::default() };
        let mut scrubber = Scrubber::new(&known).unwrap();
        for before in ENTRY_LINE - 11..ENTRY_LINE {
            let mut out = String::new();
            log_lines(&mut out, &[entry(0, &format!("{} hunter22abc", "a ".repeat(before / 2)))], &mut scrubber);
            assert!(!out.contains("hun"), "{out}");
        }
    }

    #[test]
    fn the_log_is_short_and_in_order() {
        let mut scrubber = Scrubber::default();
        let mut out = String::new();
        let entries = [
            entry(4, "slow ```` disk"),
            entry(3, "again /mnt/a"),
            entry(2, "panicked\nat a\nb\nc\nd"),
            entry(1, "again /mnt/b"),
        ];
        log_lines(&mut out, &entries, &mut scrubber);
        assert_eq!(
            out,
            "\n**Log: warnings and errors**\n\n`````text\n2026-12-21T10:00:02 WARN panicked\nat a\nb\n\
             2026-12-21T10:00:03 WARN again <path> (×2)\n2026-12-21T10:00:04 WARN slow ```` disk\n`````\n"
        );
        // The oldest go where there is no room for all.
        let many: Vec<Entry> = (0..200).map(|n| entry(n, &format!("{n} {}", "é ".repeat(200)))).collect();
        let mut out = String::new();
        log_lines(&mut out, &many, &mut scrubber);
        assert!(out.contains("WARN 0 é") && !out.contains("WARN 199 é"));
        assert!((MAX_LOG - 500..MAX_LOG + 100).contains(&out.chars().count()), "{}", out.chars().count());
    }
}
