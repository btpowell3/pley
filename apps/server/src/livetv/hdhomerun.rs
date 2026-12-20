//! HDHomeRun tuners on the network, through their HTTP API as SiliconDust
//! documents it (info.hdhomerun.com/info/http_api):
//!
//! - `discover.json` says what the device is: its name, model, id, how
//!   many tuners it has, and `DeviceAuth`, a key SiliconDust's guide is read
//!   with, which changes every day;
//! - `lineup.json` lists its channels, each with its number (`5.1`), name
//!   (a call sign) and the address it streams at (`:5004/auto/v5.1`), as
//!   MPEG-TS;
//! - a stream asked for while every tuner is in use answers `503`, with
//!   `X-HDHomeRun-Error: 805`.
//!
//! The guide, unless the source names one, is SiliconDust's XMLTV for the
//! device ([`GUIDE`]), read with the `DeviceAuth` the device gives just
//! then, which is never kept or written anywhere.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::m3u;

/// SiliconDust's XMLTV guide for third-party apps; `?DeviceAuth=` is added
/// as it is read.
pub const GUIDE: &str = "https://api.hdhomerun.com/api/xmltv";
/// The largest `discover.json` read.
pub const MAX_DISCOVER_BYTES: usize = 64 << 10;
/// The largest `lineup.json` read (a few hundred channels take tens of KB).
pub const MAX_LINEUP_BYTES: usize = 8 << 20;
/// The most tuners believed (models have 2 to 6).
const MAX_TUNERS: i64 = 16;
/// The most channels taken from a lineup.
const MAX_CHANNELS: usize = 5000;
/// The longest name or number kept.
const MAX_TEXT: usize = 200;
/// The longest `DeviceAuth` believed.
const MAX_AUTH: usize = 512;

/// What a device says of itself, as kept with its source and shown to
/// administrators (never its `DeviceAuth`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub model: String,
    pub tuners: i64,
}

/// `discover.json`, read.
#[derive(Debug, Clone, PartialEq)]
pub struct Discovered {
    pub device: Device,
    /// The path its `LineupURL` names, read at the address typed.
    pub lineup_path: Option<String>,
    /// The host it names itself by (`BaseURL`), which its lineup's
    /// addresses use: its IP address where it was typed by name.
    pub own_host: Option<String>,
    pub auth: Option<String>,
}

/// The device's address as it was typed (`192.168.1.20`, `hdhomerun.local`,
/// `http://192.168.1.20:80/discover.json`): `http://host[:port]/`, or
/// `None` when it isn't one. Devices speak plain HTTP.
pub fn base(typed: &str) -> Option<url::Url> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    let with_scheme = if typed.contains("://") { typed.to_owned() } else { format!("http://{typed}") };
    let mut url = url::Url::parse(&with_scheme).ok()?;
    if url.scheme() != "http" || url.host_str().is_none_or(str::is_empty) {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    url.set_path("/");
    url.set_query(None);
    url.set_fragment(None);
    Some(url)
}

/// A stream address from the lineup of the device at `base`, as Pley reads
/// it: on the device itself (named by the address typed, or by its own
/// name for itself, `own_host`), then always at the address typed, so that
/// nothing elsewhere is asked for; `None` for any other address. Devices
/// name their streams by IP address and port 5004, whatever they were
/// reached by.
pub fn on_device(url: &url::Url, base: &url::Url, own_host: Option<&str>) -> Option<url::Url> {
    if url.scheme() != "http" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let host = url.host_str()?;
    if Some(host) != base.host_str() && Some(host) != own_host {
        return None;
    }
    let mut url = url.clone();
    url.set_host(base.host_str()).ok()?;
    Some(url)
}

/// Reads `discover.json`.
pub fn discovered(json: &Value) -> Result<Discovered, String> {
    let text = |key: &str| json[key].as_str().map(|s| bounded(s, MAX_TEXT)).filter(|s| !s.is_empty());
    let id = text("DeviceID").ok_or_else(|| "the address doesn't answer as an HDHomeRun does".to_owned())?;
    let tuners = json["TunerCount"].as_i64().filter(|n| (1..=MAX_TUNERS).contains(n)).unwrap_or(1);
    let model = text("ModelNumber").unwrap_or_default();
    let name = text("FriendlyName").unwrap_or_else(|| model.clone());
    let parsed = |key: &str| json[key].as_str().and_then(|u| url::Url::parse(u).ok()).filter(|u| u.scheme() == "http");
    // Only its path is taken: the lineup is read at the address typed.
    let lineup_path = parsed("LineupURL").map(|u| u.path().to_owned()).filter(|p| p.len() <= MAX_TEXT);
    let own_host = parsed("BaseURL").and_then(|u| u.host_str().map(str::to_owned)).filter(|h| h.len() <= MAX_TEXT);
    let auth = json["DeviceAuth"].as_str().filter(|a| !a.is_empty() && a.len() <= MAX_AUTH).map(str::to_owned);
    Ok(Discovered { device: Device { id, name, model, tuners }, lineup_path, own_host, auth })
}

/// Where the lineup is read: the device's own `LineupURL`, at the address
/// typed, else `lineup.json` there.
pub fn lineup_address(found: &Discovered, base: &url::Url) -> url::Url {
    let path = found.lineup_path.clone().unwrap_or_else(|| "/lineup.json".to_owned());
    let mut url = base.clone();
    url.set_path(&path);
    url
}

/// Reads `lineup.json` into channels, leaving out those it can't play
/// (copy-protected) and any whose stream isn't on the device ([`on_device`]).
pub fn lineup(json: &Value, base: &url::Url, own_host: Option<&str>) -> Vec<m3u::Entry> {
    let mut entries = Vec::new();
    for channel in json.as_array().into_iter().flatten() {
        if entries.len() >= MAX_CHANNELS {
            break;
        }
        let tags = channel["Tags"].as_str().unwrap_or_default();
        // Copy-protected channels play only on SiliconDust's own apps. Older
        // devices say so with `"DRM": 1`.
        if tags.split(',').any(|t| t.trim().eq_ignore_ascii_case("drm")) || channel["DRM"].as_i64() == Some(1) {
            continue;
        }
        let Some(number) = channel["GuideNumber"].as_str().map(|n| bounded(n, MAX_TEXT)).filter(|n| !n.is_empty())
        else {
            continue;
        };
        let Some(url) =
            channel["URL"].as_str().and_then(|u| url::Url::parse(u).ok()).and_then(|u| on_device(&u, base, own_host))
        else {
            continue;
        };
        let name = channel["GuideName"]
            .as_str()
            .map(|n| bounded(n, MAX_TEXT))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| number.clone());
        entries.push(m3u::Entry {
            key: number.clone(),
            name,
            number: Some(number.clone()),
            group: String::new(),
            logo: String::new(),
            guide_id: number,
            url: url.to_string(),
            user_agent: None,
        });
    }
    entries
}

/// SiliconDust's guide at `guide` ([`GUIDE`]) for a device whose key is
/// `auth`.
pub fn guide_url(guide: &str, auth: &str) -> Option<String> {
    let mut url = url::Url::parse(guide).ok()?;
    url.query_pairs_mut().append_pair("DeviceAuth", auth);
    Some(url.into())
}

/// Seconds until SiliconDust's guide is read again after a read: a time
/// between 20 and 28 hours from now, not a fixed one, as SiliconDust asks
/// of apps (so that devices don't all ask at once).
pub fn next_guide_in() -> i64 {
    // A random UUID's bits: random enough to spread devices over the hours.
    let spread = (uuid::Uuid::new_v4().as_u128() % (8 * 3600)) as i64;
    20 * 3600 + spread
}

/// Why a stream wasn't given, from the `X-HDHomeRun-Error` it came with:
/// `Some` when the device has no tuner free (`803` busy scanning, `804` the
/// tuner asked for in use, `805` all in use), which trying again soon won't
/// change.
pub fn no_tuner(header: Option<&str>) -> Option<&'static str> {
    let code = header?.split_whitespace().next()?;
    match code {
        "805" | "804" => Some("every tuner of the HDHomeRun is in use"),
        "803" => Some("the HDHomeRun is busy scanning for channels"),
        _ => None,
    }
}

fn bounded(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn device() -> url::Url {
        base("192.168.1.20").unwrap()
    }

    #[test]
    fn an_address_is_taken_as_typed() {
        assert_eq!(base("192.168.1.20").unwrap().as_str(), "http://192.168.1.20/");
        assert_eq!(base(" hdhomerun.local ").unwrap().as_str(), "http://hdhomerun.local/");
        assert_eq!(base("http://192.168.1.20:8080/discover.json?x=1").unwrap().as_str(), "http://192.168.1.20:8080/");
        assert!(base("https://192.168.1.20").is_none());
        assert!(base("file:///etc/passwd").is_none());
        assert!(base("http://user:pass@192.168.1.20").is_none());
        assert!(base("").is_none());
    }

    #[test]
    fn discover_says_what_the_device_is() {
        let found = discovered(&json!({
            "FriendlyName": "HDHomeRun FLEX 4K", "ModelNumber": "HDFX-4K", "DeviceID": "10AFFFFF",
            "DeviceAuth": "abc", "LineupURL": "http://192.168.1.20/lineup.json", "TunerCount": 4
        }))
        .unwrap();
        assert_eq!(
            found.device,
            Device { id: "10AFFFFF".into(), name: "HDHomeRun FLEX 4K".into(), model: "HDFX-4K".into(), tuners: 4 }
        );
        assert_eq!(found.auth.as_deref(), Some("abc"));
        assert_eq!(lineup_address(&found, &device()).as_str(), "http://192.168.1.20/lineup.json");
        assert!(discovered(&json!({"hello": "world"})).is_err());
    }

    #[test]
    fn a_lineup_elsewhere_is_read_on_the_device() {
        let found = discovered(&json!({"DeviceID": "1", "LineupURL": "http://169.254.169.254/lineup.json"})).unwrap();
        assert_eq!(lineup_address(&found, &device()).as_str(), "http://192.168.1.20/lineup.json");
        let named = discovered(&json!({"DeviceID": "1", "LineupURL": "http://hdhr-1.local/lineup.json"})).unwrap();
        assert_eq!(lineup_address(&named, &device()).as_str(), "http://192.168.1.20/lineup.json");
        let moved =
            discovered(&json!({"DeviceID": "1", "LineupURL": "http://hdhr-1.local/v2/lineup.json?x=1"})).unwrap();
        assert_eq!(lineup_address(&moved, &device()).as_str(), "http://192.168.1.20/v2/lineup.json");
    }

    /// Typed by name, a device still lists its streams by IP address: they
    /// are read at the name typed.
    #[test]
    fn a_device_typed_by_name_keeps_its_channels() {
        let base = base("hdhomerun.local").unwrap();
        let found = discovered(&json!({"DeviceID": "1", "BaseURL": "http://192.168.1.20:80"})).unwrap();
        assert_eq!(found.own_host.as_deref(), Some("192.168.1.20"));
        let entries = lineup(
            &json!([
                {"GuideNumber": "5.1", "URL": "http://192.168.1.20:5004/auto/v5.1"},
                {"GuideNumber": "6.1", "URL": "http://hdhomerun.local:5004/auto/v6.1"},
                {"GuideNumber": "7.1", "URL": "http://192.168.1.21:5004/auto/v7.1"}
            ]),
            &base,
            found.own_host.as_deref(),
        );
        let urls: Vec<&str> = entries.iter().map(|e| e.url.as_str()).collect();
        assert_eq!(urls, ["http://hdhomerun.local:5004/auto/v5.1", "http://hdhomerun.local:5004/auto/v6.1"]);
    }

    #[test]
    fn tuners_are_bounded() {
        let count = |n: Value| discovered(&json!({"DeviceID": "1", "TunerCount": n})).unwrap().device.tuners;
        assert_eq!(count(json!(2)), 2);
        assert_eq!(count(json!(0)), 1);
        assert_eq!(count(json!(10_000)), 1);
        assert_eq!(count(json!("4")), 1);
    }

    #[test]
    fn the_lineup_leaves_out_what_cannot_play() {
        let entries = lineup(
            &json!([
                {"GuideNumber": "5.1", "GuideName": "WTST-DT", "URL": "http://192.168.1.20:5004/auto/v5.1"},
                {"GuideNumber": "7.1", "GuideName": "KFAK", "URL": "http://192.168.1.20:5004/auto/v7.1", "Tags": "favorite,drm"},
                {"GuideNumber": "8.1", "GuideName": "OLD", "URL": "http://192.168.1.20:5004/auto/v8.1", "DRM": 1},
                {"GuideNumber": "9.1", "GuideName": "EVIL", "URL": "http://169.254.169.254/latest/meta-data"},
                {"GuideNumber": "10.1", "GuideName": "TLS", "URL": "https://192.168.1.20/auto/v10.1"},
                {"GuideName": "NO NUMBER", "URL": "http://192.168.1.20:5004/auto/v0"},
                {"GuideNumber": "12.1", "URL": "http://192.168.1.20:5004/auto/v12.1"}
            ]),
            &device(),
            None,
        );
        let got: Vec<(&str, &str, &str)> =
            entries.iter().map(|e| (e.key.as_str(), e.name.as_str(), e.url.as_str())).collect();
        assert_eq!(
            got,
            [
                ("5.1", "WTST-DT", "http://192.168.1.20:5004/auto/v5.1"),
                ("12.1", "12.1", "http://192.168.1.20:5004/auto/v12.1")
            ]
        );
        assert_eq!(entries[0].guide_id, "5.1");
        assert_eq!(entries[0].number.as_deref(), Some("5.1"));
    }

    #[test]
    fn the_guide_is_read_with_the_devices_key() {
        assert_eq!(
            guide_url(GUIDE, "a b&c").as_deref(),
            Some("https://api.hdhomerun.com/api/xmltv?DeviceAuth=a+b%26c")
        );
        for _ in 0..100 {
            assert!((20 * 3600..28 * 3600).contains(&next_guide_in()));
        }
    }

    #[test]
    fn a_device_without_a_tuner_free_says_so() {
        assert!(no_tuner(Some("805 All Tuners In Use")).is_some());
        assert!(no_tuner(Some("804 Tuner In Use")).is_some());
        assert!(no_tuner(Some("803 System Busy")).is_some());
        assert!(no_tuner(Some("807 No Video Data")).is_none());
        assert!(no_tuner(None).is_none());
    }
}
