//! How a playback is asked for (packages/tv/src/player/plan.ts, the Android
//! app's `PlaybackPlan`): which file, from where, with which tracks, and the
//! body of `POST /api/playback`. Track indexes go to the server only when it
//! has to act on them: `audio_index` for a track picked, else the server
//! chooses the one this TV plays best, again for each session (a stream has
//! the one it copies); `subtitle_index` only to burn pictures into HLS, and
//! never when the TV draws them from the server's `.mks`.

use pley_core::OwnPlayer;
use pley_core::caps::{CapsDecision, file_to_play, range_of, video_of};
use pley_core::model::{
    ClientCaps, DeviceKind, DolbyVisionDecoder, DynamicRange, ItemDetail, MediaFile, MediaStream, PlaybackInfo,
    PlaybackMethod, PlaybackMode, PlaybackRequest, StreamKind,
};

use crate::quality::Quality;

/// Dolby TrueHD, as the server names it.
const TRUEHD: &str = "truehd";

/// A playlist or collection played through, for Up Next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Queue {
    Playlist(i64),
    Collection(i64),
    /// Several libraries' same-titled collections as one (a Home row's merged page).
    Collections(Vec<i64>),
}

/// What starts a playback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayRequest {
    pub item_id: i64,
    pub file_id: Option<i64>,
    /// Where to start; none: the resume point (or the start when `from_start`).
    pub start_ms: Option<i64>,
    pub from_start: bool,
    pub audio_index: Option<i64>,
    pub subtitle_index: Option<i64>,
    pub queue: Option<Queue>,
}

impl PlayRequest {
    /// Plays `item_id` from where it was left.
    pub fn item(item_id: i64) -> PlayRequest {
        PlayRequest { item_id, ..PlayRequest::default() }
    }
}

/// A file's audio streams, in its order.
pub fn audio_streams(file: Option<&MediaFile>) -> Vec<&MediaStream> {
    file.map(|f| f.streams_of(StreamKind::Audio).collect()).unwrap_or_default()
}

/// A file's subtitle streams, in its order.
pub fn subtitle_streams(file: Option<&MediaFile>) -> Vec<&MediaStream> {
    file.map(|f| f.streams_of(StreamKind::Subtitle).collect()).unwrap_or_default()
}

/// The file to play: the one asked for, else the profile's preferred cut in the copy that plays
/// best here ([`file_to_play`]), else the first.
pub fn choose_file<'a>(
    item: &'a ItemDetail,
    requested: Option<i64>,
    caps: Option<&ClientCaps>,
) -> Option<&'a MediaFile> {
    if let Some(asked) = requested.and_then(|id| item.file(id)) {
        return Some(asked);
    }
    file_to_play(item, caps)
}

/// Where to start: as asked, else from the start when asked, else the resume point, watched or
/// not (a watched title's place is a rewatch stopped part way).
pub fn start_ms(item: &ItemDetail, req: &PlayRequest) -> i64 {
    if let Some(ms) = req.start_ms {
        return ms.max(0);
    }
    if req.from_start {
        return 0;
    }
    item.user_state.position_ms.max(0)
}

/// The audio to start with: the track asked for; else none, and the server
/// chooses, of the profile's language, the track this TV plays best, which
/// the session names ([`playing_audio`]).
pub fn initial_audio(file: Option<&MediaFile>, requested: Option<i64>) -> Option<MediaStream> {
    let requested = requested?;
    audio_streams(file).into_iter().find(|s| s.index == requested).cloned()
}

/// The audio a session plays: the server's `audio_index`, else the file's default, else the first.
pub fn playing_audio(file: Option<&MediaFile>, info: &PlaybackInfo) -> Option<MediaStream> {
    let audio = audio_streams(file);
    audio
        .iter()
        .find(|s| Some(s.index) == info.audio_index)
        .or_else(|| audio.iter().find(|s| s.default))
        .or(audio.first())
        .map(|s| (*s).clone())
}

/// The audio track a file starts with, before the player switches: its default, else its first.
pub fn starting_audio(file: Option<&MediaFile>) -> Option<MediaStream> {
    let audio = audio_streams(file);
    audio.iter().find(|s| s.default).or(audio.first()).map(|s| (*s).clone())
}

/// The subtitles to start with: as asked (-1: none, as the title's page or a cast asks), else the
/// profile's choice; none is off, whatever the file flags.
pub fn initial_subtitle(file: Option<&MediaFile>, requested: Option<i64>) -> Option<MediaStream> {
    if requested == Some(-1) {
        return None;
    }
    let subs = subtitle_streams(file);
    requested
        .and_then(|r| subs.iter().find(|s| s.index == r))
        .or_else(|| subs.iter().find(|s| Some(s.index) == file.and_then(|f| f.selected_subtitle)))
        .map(|s| (*s).clone())
}

/// `item` as the server answers once `audio` and `subtitle` (none: off) were
/// picked for its file `file_id`. `audio`: none leaves the audio as it was;
/// `Some(None)` is Automatic (no track picked).
pub fn with_tracks(item: &ItemDetail, file_id: i64, audio: Option<Option<i64>>, subtitle: Option<i64>) -> ItemDetail {
    let mut out = item.clone();
    for f in out.files.iter_mut().filter(|f| f.id == file_id) {
        if let Some(audio) = audio {
            f.selected_audio = audio;
            f.audio_picked = Some(audio.is_some());
        }
        f.selected_subtitle = subtitle;
    }
    out
}

/// Subtitles shown as pictures (PGS, VobSub, DVB): a stream burns them in unless the TV draws them.
pub fn is_picture(s: Option<&MediaStream>) -> bool {
    s.is_some_and(|s| s.text_based == Some(false))
}

/// The address of a picture track's `.mks`.
pub fn picture_path(file_id: i64, index: i64) -> String {
    format!("/api/files/{file_id}/subtitles/{index}.mks")
}

/// `url` (a picture track's `.mks`) asked for from where the player is, `at_ms` of the file, 0 at
/// the start too: a track the server hasn't read out of its file yet comes from there first, and
/// is answered with the pictures around there until it is whole.
pub fn picture_url_at(url: &str, at_ms: u64) -> String {
    let join = if url.contains('?') { '&' } else { '?' };
    format!("{url}{join}at={at_ms}")
}

/// The address of a text track's WebVTT when the session doesn't name one.
pub fn text_path(file_id: i64, index: i64) -> String {
    format!("/api/files/{file_id}/subtitles/{index}.vtt")
}

/// Whether this TV decodes `stream`'s audio or sends it as it is to the receiver.
pub fn audio_plays_here(stream: Option<&MediaStream>, caps: Option<&ClientCaps>) -> bool {
    match (stream, caps) {
        (Some(s), Some(c)) => c.plays_audio(&s.codec),
        _ => true,
    }
}

/// `caps` without the audio `codecs` (the server's names), decoded or sent
/// on: the TV failed to play them, so the server picks another track or
/// converts them.
pub fn without_audio(caps: Option<&ClientCaps>, codecs: &[String]) -> Option<ClientCaps> {
    let mut caps = caps?.clone();
    for list in [&mut caps.audio_codecs, &mut caps.audio_decode, &mut caps.audio_passthrough] {
        list.retain(|c| !codecs.iter().any(|r| r.eq_ignore_ascii_case(c)));
    }
    Some(caps)
}

/// `caps` with the audio the TV decodes itself alone, none sent on to a receiver.
pub fn without_passthrough(mut caps: ClientCaps) -> ClientCaps {
    caps.audio_passthrough.clear();
    caps.audio_codecs.retain(|c| caps.audio_decode.iter().any(|d| d.eq_ignore_ascii_case(c)));
    caps
}

/// Whether `stream`'s audio plays here only as a receiver decodes it.
pub fn only_passed_through(stream: Option<&MediaStream>, caps: Option<&ClientCaps>) -> bool {
    let (Some(stream), Some(caps)) = (stream, caps) else { return false };
    let has = |list: &[String]| list.iter().any(|c| c.eq_ignore_ascii_case(&stream.codec));
    has(&caps.audio_passthrough) && !has(&caps.audio_decode)
}

/// Whether this TV opens `file`'s container as it is.
pub fn container_plays_here(file: Option<&MediaFile>, caps: Option<&ClientCaps>) -> bool {
    let container = file.and_then(|f| f.container.as_deref()).unwrap_or("").to_ascii_lowercase();
    let Some(caps) = caps.filter(|_| !container.is_empty()) else { return true };
    let has = |name: &str| caps.containers.iter().any(|c| c.eq_ignore_ascii_case(name));
    has(&container) || (container == "mkv" && has("matroska")) || (container == "matroska" && has("mkv"))
}

/// Whether the session will surely stream (HLS), before asking.
pub fn will_stream(
    mode: PlaybackMode,
    decision: Option<&CapsDecision>,
    file: Option<&MediaFile>,
    audio: Option<&MediaStream>,
    caps: Option<&ClientCaps>,
) -> bool {
    matches!(mode, PlaybackMode::Remux | PlaybackMode::Transcode)
        || decision.is_some_and(|d| *d != CapsDecision::Direct)
        || !container_plays_here(file, caps)
        || !audio_plays_here(audio, caps)
}

/// What a session is asked with.
#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    pub file: MediaFile,
    pub start_ms: i64,
    pub audio: Option<MediaStream>,
    pub subtitle: Option<MediaStream>,
    pub quality: Quality,
    pub mode: PlaybackMode,
    /// The session will stream (HLS): the server needs the track indexes.
    pub streaming: bool,
    /// Pictures are drawn by the TV from the server's `.mks`: none to burn in.
    pub sideload: bool,
}

/// The body of `POST /api/playback` for `c`.
pub fn playback_request(
    item_id: i64,
    c: &Choices,
    client_id: &str,
    caps: Option<&ClientCaps>,
    keyed: bool,
) -> PlaybackRequest {
    PlaybackRequest {
        item_id,
        file_id: Some(c.file.id),
        audio_index: c.audio.as_ref().map(|a| a.index),
        subtitle_index: c
            .subtitle
            .as_ref()
            .filter(|s| c.streaming && is_picture(Some(s)) && !c.sideload)
            .map(|s| s.index),
        max_bitrate: c.quality.max_bitrate_kbps,
        max_height: c.quality.max_height,
        start_ms: Some(c.start_ms),
        mode: c.mode,
        client_id: Some(client_id.to_string()),
        keep_previous: false,
        ahead: false,
        keyed_urls: keyed,
        // What it obeys is the controller's to say; that it plays on a TV, always.
        controls: Vec::new(),
        device_kind: Some(DeviceKind::Tv),
        caps: caps.cloned().unwrap_or_else(ClientCaps::empty),
    }
}

/// Whether `info`'s session must be asked for again with the subtitle
/// index: it streams, though it wasn't expected to, and the subtitles
/// chosen are pictures to burn in.
pub fn needs_indexes(info: &PlaybackInfo, sent: &PlaybackRequest, c: &Choices) -> bool {
    info.hls && is_picture(c.subtitle.as_ref()) && sent.subtitle_index.is_none() && !c.sideload
}

/// The container's MIME type, for players that can't tell from the address.
pub fn mime_type_of(container: Option<&str>) -> Option<&'static str> {
    match container.unwrap_or("").to_ascii_lowercase().as_str() {
        "mkv" | "matroska" | "mka" => Some("video/x-matroska"),
        "mp4" | "m4v" | "mov" => Some("video/mp4"),
        "webm" => Some("video/webm"),
        "avi" => Some("video/x-msvideo"),
        "ts" | "m2ts" | "mpegts" => Some("video/mp2t"),
        "mpeg" | "mpg" => Some("video/mpeg"),
        _ => None,
    }
}

/// The Dolby Vision guards (the Android app's `DvGuards`): a session that
/// would show wrong colors is asked for again another way. A remux of
/// profile 5 loses its signaling in MPEG-TS on a TV that doesn't read the
/// master playlist's Dolby Vision codecs: transcode it. Direct play of
/// profile 7 on a TV that doesn't decode it: its HDR10 base layer.
pub fn dv_retry_mode(info: &PlaybackInfo, file: Option<&MediaFile>, caps: Option<&ClientCaps>) -> Option<PlaybackMode> {
    let video = file.and_then(video_of)?;
    if range_of(Some(video)) != DynamicRange::DolbyVision {
        return None;
    }
    match video.dv_profile {
        Some(5) => {
            let reads_master = caps.is_some_and(|c| c.hls.master_playlist && c.shows(DynamicRange::DolbyVision));
            (info.method == PlaybackMethod::Remux && !reads_master).then_some(PlaybackMode::Transcode)
        }
        Some(7) => {
            let decodes_p7 = caps.is_some_and(|c| c.dolby_vision_profiles.iter().any(|p| p.profile == 7));
            if info.method != PlaybackMethod::Direct || decodes_p7 {
                return None;
            }
            let hdr10 = caps.is_some_and(|c| c.shows(DynamicRange::Hdr10) || c.hdr);
            Some(if hdr10 { PlaybackMode::Remux } else { PlaybackMode::Transcode })
        }
        _ => None,
    }
}

/// A Dolby Vision file in a container the TV shows Dolby Vision only from
/// others (LG before webOS 25: not Matroska): played as it is, it would show
/// its base layer, so it is asked for as a remux, which keeps it.
pub fn dv_container_mode(
    file: Option<&MediaFile>,
    caps: Option<&ClientCaps>,
    dv_containers: Option<&[String]>,
) -> Option<PlaybackMode> {
    let (file, caps, dv_containers) = (file?, caps?, dv_containers?);
    let video = video_of(file)?;
    if range_of(Some(video)) != DynamicRange::DolbyVision || !caps.shows(DynamicRange::DolbyVision) {
        return None;
    }
    if !caps.dolby_vision_profiles.iter().any(|p| Some(p.profile) == video.dv_profile) {
        return None;
    }
    let lower = file.container.as_deref().unwrap_or("").to_ascii_lowercase().replacen("matroska", "mkv", 1);
    let container = lower.split(',').next().unwrap_or("");
    (!container.is_empty() && !dv_containers.iter().any(|c| c == container)).then_some(PlaybackMode::Remux)
}

/// `caps` for a session of `file`: a Dolby Vision file's stream asks for
/// fMP4 segments first where the TV takes them. A remux keeps Dolby Vision
/// in an fMP4 init's configuration record; in MPEG-TS only the master
/// playlist names it, which LG's pipeline doesn't read: a webOS 6 set shows
/// such a stream as HDR10.
pub fn caps_for(caps: Option<ClientCaps>, file: Option<&MediaFile>) -> Option<ClientCaps> {
    let mut caps = caps?;
    let dolby_vision = file.and_then(video_of).is_some_and(|v| range_of(Some(v)) == DynamicRange::DolbyVision)
        && caps.shows(DynamicRange::DolbyVision);
    let segments = &mut caps.hls.segments;
    if dolby_vision && let Some(i) = segments.iter().position(|s| s.eq_ignore_ascii_case("fmp4")) {
        let fmp4 = segments.remove(i);
        segments.insert(0, fmp4);
    }
    Some(caps)
}

/// `caps` for a session of `file` the app's own player is to play, whole: with what that player
/// adds. None when it adds nothing to this file with this `audio` (none: the server's choice), so
/// the TV's player plays it. Profile 7 without a full enhancement layer loses nothing as 8.1, which
/// the app's player makes of it too, so it takes that only for the sound.
pub fn own_player_caps(
    caps: &ClientCaps,
    file: &MediaFile,
    audio: Option<&MediaStream>,
    own: OwnPlayer,
) -> Option<ClientCaps> {
    let container = file.container.as_deref().unwrap_or("").to_ascii_lowercase();
    if !matches!(container.as_str(), "mkv" | "matroska") {
        return None;
    }
    let video = video_of(file)?;
    let hevc = video.codec.eq_ignore_ascii_case("hevc");
    let truehd = |s: &MediaStream| s.codec.eq_ignore_ascii_case(TRUEHD);
    let sound = own.truehd
        && (hevc || video.codec.eq_ignore_ascii_case("h264"))
        && audio.map_or_else(|| audio_streams(Some(file)).into_iter().any(truehd), truehd);
    let two_layers = hevc && video.dv_profile == Some(7) && caps.shows(DynamicRange::DolbyVision);
    let fel = own.fel && two_layers && video.dv_el.as_deref() == Some("fel");
    if !sound && !fel {
        return None;
    }
    let mut caps = caps.clone();
    if two_layers {
        caps.dolby_vision_profiles.push(DolbyVisionDecoder { profile: 7, max_level: None });
    }
    // It leaves HDR10+ out of Dolby Vision itself.
    caps.dolby_vision_hdr10plus = true;
    // Settings may have the TV's player pass TrueHD on: that says nothing of this one.
    for list in [&mut caps.audio_codecs, &mut caps.audio_passthrough] {
        list.retain(|c| !c.eq_ignore_ascii_case(TRUEHD));
        if sound {
            list.push(TRUEHD.into());
        }
    }
    Some(caps)
}

/// What the app's own player is to play of `file`, sent as it is for it with `audio`: none when
/// that is nothing the TV's doesn't (the server may have chosen another track), or when it can't
/// send that track on. The TV's plays it then.
pub fn for_own_player(file: Option<&MediaFile>, audio: Option<&MediaStream>, own: OwnPlayer) -> Option<OwnPlayer> {
    let video = file.and_then(video_of)?;
    let truehd = audio.is_some_and(|a| a.codec.eq_ignore_ascii_case(TRUEHD));
    if truehd && !own.truehd {
        return None;
    }
    let two_layers = video.dv_profile == Some(7);
    let fel = own.fel && two_layers && video.dv_el.as_deref() == Some("fel");
    (two_layers || truehd).then_some(OwnPlayer { fel, truehd })
}

/// The track to play for `audio`, a TrueHD one that can't be sent on: a Blu-ray has the same sound in
/// surround AC-3 or DTS too. None when `caps` plays no such track in its language.
pub fn beside_truehd(
    file: Option<&MediaFile>,
    audio: Option<&MediaStream>,
    caps: Option<&ClientCaps>,
) -> Option<MediaStream> {
    let audio = audio.filter(|a| a.codec.eq_ignore_ascii_case(TRUEHD))?;
    // A commentary has two channels.
    let same = |s: &MediaStream| s.language == audio.language && s.channels.is_some_and(|c| c > 2);
    let plays = |s: &MediaStream| !s.codec.eq_ignore_ascii_case(TRUEHD) && audio_plays_here(Some(s), caps);
    audio_streams(file).into_iter().find(|s| same(s) && plays(s)).cloned()
}

/// Keyed playback addresses live under `/api/media/` (docs/API.md, "Keyed URLs").
pub fn is_keyed(url: &str) -> bool {
    let path = match url.find("://") {
        Some(i) => url[i + 3..].find('/').map_or("", |p| &url[i + 3 + p..]),
        None => url,
    };
    path.strip_prefix("/api/media/").and_then(|rest| rest.find('/')).is_some_and(|slash| slash > 0)
}

/// An image address asked for at `width` pixels (the server buckets it).
pub fn with_width(url: &str, width: u32) -> String {
    format!("{url}{}w={width}", if url.contains('?') { "&" } else { "?" })
}

/// The video stream the session shows: the default one, else the first.
pub fn video_stream_of(file: Option<&MediaFile>) -> Option<&MediaStream> {
    let file = file?;
    file.streams_of(StreamKind::Video).find(|s| s.default).or_else(|| file.streams_of(StreamKind::Video).next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_track_is_asked_for_from_where_the_player_is() {
        assert_eq!(picture_url_at("/api/files/7/subtitles/3.mks", 0), "/api/files/7/subtitles/3.mks?at=0");
        assert_eq!(
            picture_url_at("/api/media/k/subtitles-3.mks?x=1", 90_000),
            "/api/media/k/subtitles-3.mks?x=1&at=90000"
        );
    }

    #[test]
    fn audio_refused_after_it_failed_leaves_the_caps_decoded_or_passed_through() {
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let caps = ClientCaps {
            audio_codecs: words(&["aac", "ac3", "eac3"]),
            audio_decode: words(&["aac", "AC3", "eac3"]),
            audio_passthrough: words(&["ac3", "eac3", "truehd"]),
            ..ClientCaps::default()
        };
        let refused = without_audio(Some(&caps), &words(&["ac3", "truehd"])).unwrap();
        assert_eq!(refused.audio_codecs, ["aac", "eac3"]);
        assert_eq!(refused.audio_decode, ["aac", "eac3"]);
        assert_eq!(refused.audio_passthrough, ["eac3"]);
        assert!(!refused.plays_audio("ac3"));
        assert_eq!(without_audio(Some(&caps), &[]), Some(caps));
        assert_eq!(without_audio(None, &words(&["ac3"])), None);
    }

    #[test]
    fn a_version_asked_for_plays_before_the_profiles_pick() {
        let file = |id| MediaFile { id, ..MediaFile::default() };
        let item = ItemDetail {
            files: vec![file(1), file(2), file(3)],
            default_file_id: Some(1),
            picked_file_id: Some(2),
            ..ItemDetail::default()
        };
        let chosen = |asked| choose_file(&item, asked, None).map(|f| f.id);
        assert_eq!(chosen(Some(3)), Some(3));
        assert_eq!(chosen(None), Some(2), "without a version asked for, the profile's pick");
        assert_eq!(chosen(Some(9)), Some(2), "a version that isn't the item's is no ask");
    }

    #[test]
    fn sound_only_a_receiver_decodes_is_left_out_of_the_caps_for_another_speed() {
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let caps = ClientCaps {
            audio_codecs: words(&["aac", "ac3", "truehd", "dts"]),
            audio_decode: words(&["aac", "AC3"]),
            audio_passthrough: words(&["ac3", "truehd", "dts"]),
            ..ClientCaps::default()
        };
        let track = |codec: &str| MediaStream { codec: codec.into(), ..MediaStream::default() };
        let passed = |codec: &str| only_passed_through(Some(&track(codec)), Some(&caps));
        assert_eq!(["truehd", "DTS", "ac3", "aac", "flac"].map(passed), [true, true, false, false, false]);
        assert!(!only_passed_through(None, Some(&caps)) && !only_passed_through(Some(&track("dts")), None));
        let decoded = without_passthrough(caps.clone());
        assert_eq!(decoded.audio_codecs, ["aac", "ac3"]);
        assert_eq!((decoded.audio_decode, decoded.audio_passthrough), (caps.audio_decode, vec![]));
    }

    #[test]
    fn play_resumes_a_rewatch_stopped_part_way() {
        let mut item = ItemDetail::default();
        item.summary.user_state.position_ms = 101_679;
        item.summary.user_state.watched = true;
        assert_eq!(start_ms(&item, &PlayRequest::item(1)), 101_679);
        assert_eq!(start_ms(&item, &PlayRequest { from_start: true, ..PlayRequest::item(1) }), 0);
        assert_eq!(start_ms(&item, &PlayRequest { start_ms: Some(5_000), ..PlayRequest::item(1) }), 5_000);
        item.summary.user_state.position_ms = 0;
        assert_eq!(start_ms(&item, &PlayRequest::item(1)), 0);
    }

    #[test]
    fn keyed_addresses() {
        assert!(is_keyed("/api/media/pley_mk_KEY/file.mkv"));
        assert!(is_keyed("http://nas:7539/api/media/pley_mk_KEY/master.m3u8"));
        assert!(!is_keyed("/api/files/7/stream"));
        assert!(!is_keyed("/api/media//x"));
    }

    #[test]
    fn mime_types() {
        assert_eq!(mime_type_of(Some("MKV")), Some("video/x-matroska"));
        assert_eq!(mime_type_of(Some("m2ts")), Some("video/mp2t"));
        assert_eq!(mime_type_of(Some("mpeg")), Some("video/mpeg"));
        assert_eq!(mime_type_of(Some("wmv")), None);
        assert_eq!(mime_type_of(None), None);
    }

    #[test]
    fn widths() {
        assert_eq!(with_width("/api/items/1/images/thumb", 480), "/api/items/1/images/thumb?w=480");
        assert_eq!(with_width("/api/items/1/images/thumb?v=2", 480), "/api/items/1/images/thumb?v=2&w=480");
    }
    #[test]
    fn a_dolby_vision_file_asks_for_fmp4_segments_first() {
        use pley_core::model::{HlsCaps, MediaStream, StreamKind};
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let caps = ClientCaps {
            hdr_types: vec![DynamicRange::Hdr10, DynamicRange::DolbyVision],
            hls: HlsCaps { master_playlist: true, segments: words(&["ts", "fmp4"]), variants: None },
            ..ClientCaps::default()
        };
        let file = |range: DynamicRange| MediaFile {
            streams: vec![MediaStream {
                kind: StreamKind::Video,
                codec: "hevc".into(),
                dynamic_range: Some(range),
                dv_profile: (range == DynamicRange::DolbyVision).then_some(8),
                ..MediaStream::default()
            }],
            ..MediaFile::default()
        };
        let segments = |caps: Option<ClientCaps>| caps.unwrap().hls.segments;
        let dv = file(DynamicRange::DolbyVision);
        assert_eq!(segments(caps_for(Some(caps.clone()), Some(&dv))), ["fmp4", "ts"]);
        assert_eq!(segments(caps_for(Some(caps.clone()), Some(&file(DynamicRange::Hdr10)))), ["ts", "fmp4"]);
        let no_dv = ClientCaps { hdr_types: vec![DynamicRange::Hdr10], ..caps.clone() };
        assert_eq!(segments(caps_for(Some(no_dv), Some(&dv))), ["ts", "fmp4"], "a screen without Dolby Vision");
        let webos_4 = ClientCaps { hls: HlsCaps { segments: words(&["ts"]), ..caps.hls.clone() }, ..caps };
        assert_eq!(segments(caps_for(Some(webos_4), Some(&dv))), ["ts"], "no fMP4 before webOS 5");
        assert_eq!(caps_for(None, Some(&dv)), None);
    }
}
