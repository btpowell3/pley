//! Every JSON fixture of the Android app's model tests
//! (apps/android/core/testing/src/main/resources/fixtures, copied here)
//! decodes into the model; request bodies write back what they read.

use std::path::Path;

use pley_core::model::*;
use serde::Serialize;
use serde::de::DeserializeOwned;

fn read(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn decode<T: DeserializeOwned>(name: &str) -> T {
    serde_json::from_slice(&read(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Decodes `name` as `T` and writes it back: the same JSON as the fixture.
fn round_trip<T: DeserializeOwned + Serialize>(name: &str) -> T {
    let value: T = decode(name);
    let original: serde_json::Value = serde_json::from_slice(&read(name)).unwrap();
    assert_eq!(serde_json::to_value(&value).unwrap(), original, "{name} doesn't write back as it was");
    value
}

#[test]
fn every_fixture_has_a_test() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut count = 0;
    for dir in std::fs::read_dir(&root).unwrap() {
        count += std::fs::read_dir(dir.unwrap().path()).unwrap().count();
    }
    // The fixtures named in the tests below; a new one needs a line here.
    assert_eq!(count, 74);
}

#[test]
fn audiobooks() {
    let library: Library =
        serde_json::from_str(r#"{ "id": 4, "name": "Books", "kind": "audiobooks", "item_count": 2 }"#).unwrap();
    assert!(library.kind == LibraryKind::Audiobooks && library.kind.audio());
    let book: ItemDetail = serde_json::from_str(
        r#"{ "id": 70, "library_id": 4, "kind": "audiobook", "title": "Low Water", "duration_ms": 9000000,
             "leaf_count": 3, "viewed_leaf_count": 1, "authors": ["A", "B"], "genres": ["Mystery"], "files": [],
             "book": { "authors": ["A", "B"], "narrators": null, "series": "Tides", "series_index": 2.5,
                       "asin": "X" } }"#,
    )
    .unwrap();
    assert_eq!((book.kind, book.authors.len(), book.leaf_count), (ItemKind::Audiobook, 2, Some(3)));
    let about = book.book.as_ref().unwrap();
    assert_eq!((about.authors.len(), about.narrators.len()), (2, 0));
    assert_eq!((about.series.as_deref(), about.series_index), (Some("Tides"), Some(2.5)));
    // A part has no writers of its own, and what isn't a book has no `book`.
    let part: ItemSummary =
        serde_json::from_str(r#"{ "id": 71, "kind": "part", "title": "Part 1", "index": 1, "parent_id": 70 }"#)
            .unwrap();
    assert!(part.kind == ItemKind::Part && part.kind.square() && part.authors.is_empty());
    let film: ItemDetail = serde_json::from_str(r#"{ "id": 1, "kind": "movie", "title": "Film" }"#).unwrap();
    assert_eq!(film.book, None);
    let saved = serde_json::to_value(&film).unwrap();
    assert!(saved.get("book").is_none() && saved.get("authors").is_none());
}

#[test]
fn a_mixed_library_is_its_own_category() {
    let category = |json: &str| serde_json::from_str::<Library>(json).unwrap().category();
    // Its kind is the one it was made as; what it is to people is `mixed`.
    assert_eq!(category(r#"{ "id": 5, "kind": "shows", "mixed": true }"#), LibraryCategory::Mixed);
    assert_eq!(category(r#"{ "id": 2, "kind": "shows", "mixed": false }"#), LibraryCategory::Shows);
    // A server from before mixed libraries, or a value that isn't one.
    assert_eq!(category(r#"{ "id": 1, "kind": "movies" }"#), LibraryCategory::Movies);
    assert_eq!(category(r#"{ "id": 1, "kind": "movies", "mixed": null }"#), LibraryCategory::Movies);
    assert_eq!(category(r#"{ "id": 3, "kind": "music" }"#), LibraryCategory::Music);
    assert_eq!(category(r#"{ "id": 9, "kind": "photos" }"#), LibraryCategory::Unknown);
}

#[test]
fn server_and_account() {
    let info: ServerInfo = decode("server/info.json");
    assert_eq!((info.name.as_str(), info.version.as_deref()), ("Living Room", Some("0.42.0")));
    // A Pley from before the default date and time formats names none: Automatic.
    assert_eq!((info.date_format.as_deref(), info.time_format.as_deref()), (None, None));
    let named = |body: &str| {
        let info: ServerInfo = serde_json::from_str(body).unwrap();
        (
            pley_i18n::DateFormat::of_server(info.date_format.as_deref()),
            pley_i18n::TimeFormat::of_server(info.time_format.as_deref()),
        )
    };
    use pley_i18n::{DateFormat, TimeFormat};
    assert_eq!(named(r#"{"version": "1", "date_format": "auto", "time_format": "auto"}"#), Default::default());
    assert_eq!(
        named(r#"{"version": "1", "date_format": "dmy-dots", "time_format": "24"}"#),
        (DateFormat::DmyDots, TimeFormat::Hours24)
    );
    // One this version doesn't know, however it is written, is Automatic and the server still Pley.
    assert_eq!(named(r#"{"version": "1", "date_format": "dd.mm.yyyy", "time_format": 24}"#), Default::default());
    assert_eq!(named(r#"{"version": "1", "date_format": null}"#), Default::default());
    assert_eq!(decode::<Health>("server/health.json").status, "ok");
    let me: Me = decode("me/app_token.json");
    assert!(me.id > 0 && !me.is_admin);
    assert!(me.allows("library"));
    let managed: Me = decode("me/managed_profile.json");
    assert!(managed.managed);
    let defaults: TrackDefaults = round_trip("me/track_defaults.json");
    assert_eq!(defaults.subtitle_mode, SubtitleMode::Always);
    let household: Vec<AppProfile> = decode("profiles/household.json");
    let needs: Vec<ProfileNeeds> = household.iter().map(|p| p.needs).collect();
    assert_eq!(
        needs,
        [ProfileNeeds::None, ProfileNeeds::Pin, ProfileNeeds::None, ProfileNeeds::Password, ProfileNeeds::Locked]
    );
    assert!(household[0].current);
}

#[test]
fn libraries_and_browsing() {
    let list: Vec<Library> = decode("libraries/list.json");
    assert!(!list.is_empty());
    assert!(decode::<Library>("libraries/library.json").id > 0);
    let page: ItemsPage = decode("libraries/items.json");
    assert!(page.total >= page.items.len() as i64);
    let by_bitrate: ItemsPage = decode("libraries/items_by_bitrate.json");
    assert!(by_bitrate.items.iter().any(|i| i.media.is_some()));
    let filters: LibraryFilters = decode("libraries/filters.json");
    assert!(!filters.genres.is_empty());
    assert_eq!(filters.resolutions, [ResolutionFilter::Uhd, ResolutionFilter::Fhd, ResolutionFilter::Sd]);
    assert_eq!(filters.dynamic_ranges, [RangeFilter::Hdr10, RangeFilter::DolbyVision, RangeFilter::Sdr]);
    let hubs: Hubs = decode("libraries/hubs.json");
    assert!(!hubs.hubs.is_empty());
    let home: Hubs = decode("hubs/home.json");
    assert!(home.hubs.iter().any(Hub::continue_watching));
    let collections: CollectionList = decode("libraries/collections.json");
    assert!(!collections.collections.is_empty());
    let detail: CollectionDetail = decode("collections/detail.json");
    assert!(!detail.items.is_empty());
    let smart: CollectionDetail = decode("collections/smart_detail.json");
    assert!(smart.smart_filter.is_some());
    let results: SearchResults = decode("search/results.json");
    assert!(!results.items.is_empty());
    let watchlist: ItemList = decode("watchlist/list.json");
    assert!(watchlist.items.iter().all(|i| i.kind.listable()));
    let history: HistoryPage = decode("history/page.json");
    assert!(!history.entries.is_empty());
    let person: PersonDetail = decode("people/detail.json");
    assert!(!person.credits.is_empty());
}

#[test]
fn items() {
    let movie: ItemDetail = decode("items/movie_detail.json");
    assert_eq!(movie.kind, ItemKind::Movie);
    let file = &movie.files[0];
    assert!(file.streams_of(StreamKind::Video).next().is_some());
    // A server without a default version or the profile's pick leaves them out.
    assert_eq!((movie.default_file_id, movie.picked_file_id), (None, None));
    let mut versions: serde_json::Value = serde_json::from_slice(&read("items/movie_detail.json")).unwrap();
    versions["default_file_id"] = 501.into();
    versions["picked_file_id"] = 502.into();
    let versions: ItemDetail = serde_json::from_value(versions).unwrap();
    assert_eq!((versions.default_file_id, versions.picked_file_id), (Some(501), Some(502)));
    for name in
        ["items/episode_detail.json", "items/show_detail.json", "items/track_detail.json", "items/minimal_detail.json"]
    {
        let _: ItemDetail = decode(name);
    }
    let extra: ItemDetail = decode("items/extra.json");
    assert_eq!((extra.kind, extra.extra_type), (ItemKind::Extra, Some(ExtraType::Trailer)));
    // Nulls read as defaults; names this app doesn't know read as their fallback.
    let nulls: ItemDetail = decode("items/explicit_nulls.json");
    assert_eq!((nulls.sort_title.as_str(), nulls.added_at, nulls.user_state.position_ms), ("", 0, 0));
    let unknown: ItemDetail = decode("items/unknown_fields.json");
    assert_eq!(unknown.kind, ItemKind::Unknown);
    assert_eq!(unknown.extra_type, Some(ExtraType::Unknown));
    assert_eq!(unknown.media.as_ref().and_then(|m| m.dynamic_range), Some(DynamicRange::Unknown));
    let seasons: ItemList = decode("items/children_seasons.json");
    assert!(seasons.items.iter().all(|i| i.kind == ItemKind::Season));
    let episodes: ItemList = decode("items/children_episodes.json");
    assert!(episodes.items.iter().all(|i| i.kind == ItemKind::Episode));
    assert!(decode::<MaybeItem>("items/on_deck.json").item.is_some());
    assert!(decode::<MaybeItem>("items/next_none.json").item.is_none());
    let related: ItemList = decode("items/related.json");
    assert!(!related.items.is_empty());
    let part_of: ItemCollections = decode("items/collections.json");
    assert!(!part_of.collections.is_empty());
}

#[test]
fn playlists() {
    let list: PlaylistList = decode("playlists/list.json");
    assert!(!list.playlists.is_empty());
    let detail: PlaylistDetail = decode("playlists/detail.json");
    assert!(!detail.smart() && !detail.entries.is_empty());
    let smart: PlaylistDetail = decode("playlists/smart_detail.json");
    assert!(smart.smart());
    assert_eq!(decode::<Added>("playlists/added.json").added, 9);
    round_trip::<ItemIds>("playlists/add_items_request.json");
    round_trip::<NewPlaylist>("playlists/create_request.json");
    round_trip::<NewPlaylist>("playlists/create_smart_request.json");
    round_trip::<EntryIds>("playlists/order_request.json");
    round_trip::<PlaylistPatch>("playlists/patch_request.json");
}

#[test]
fn playback() {
    let request: PlaybackRequest = round_trip("playback/request.json");
    assert!(!request.caps.is_v2());
    let direct: PlaybackInfo = decode("playback/info_direct.json");
    assert_eq!(direct.method, PlaybackMethod::Direct);
    let transcode: PlaybackInfo = decode("playback/info_transcode.json");
    assert_eq!(transcode.method, PlaybackMethod::Transcode);
    assert!(transcode.hls);
    let status: SessionStatus = decode("playback/status_transcode.json");
    let live = status.transcode.expect("a transcode's live numbers");
    assert_eq!((live.rendition, live.variants), (Some(1), Some(3)), "numbers, as the server sends them");
    let status: SessionStatus = decode("playback/status_direct.json");
    assert!(status.transcode.is_none());
    let progress: ProgressReport = round_trip("playback/progress_request.json");
    assert_eq!(progress.state, ProgressState::Buffering);
    round_trip::<RatingRequest>("playback/rating_request.json");
    let streams: StreamChoice = round_trip("playback/streams_request.json");
    assert_eq!(streams.audio, AudioChoice::Track(2));
    let trickplay: TrickplayInfo = decode("trickplay/info.json");
    assert!(trickplay.count > 0);
    let _: ConversionInfo = decode("conversions/direct.json");
    let _: ConversionInfo = decode("conversions/running.json");
}

#[test]
fn capability_reports() {
    let v1: ClientCaps = decode("caps/v1.json");
    assert!(!v1.is_v2());
    assert_eq!(
        serde_json::to_value(&v1).unwrap(),
        serde_json::from_slice::<serde_json::Value>(&read("caps/v1.json")).unwrap()
    );
    let v2: ClientCaps = decode("caps/v2.json");
    assert!(v2.is_v2());
    assert_eq!(v2.video.len(), 4);
    assert_eq!(v2.dolby_vision_profiles[1].max_level, Some(6));
    assert_eq!(v2.hls.variants, Some(false));
    assert!(v2.plays_container("Matroska"));
    assert!(v2.shows(DynamicRange::Hdr10Plus));
    // Written back, whole numbers lose their decimal point as JavaScript writes them.
    let written = serde_json::to_string(&v2).unwrap();
    assert!(written.contains(r#""max_fps":60,"#), "{written}");
    assert!(written.contains(r#""refresh_rates":[23.976,24,50,59.94,60]"#), "{written}");
}

#[test]
fn live_tv() {
    let summary: LiveSummary = decode("live/summary.json");
    assert!(summary.allowed);
    let groups: LiveGroups = decode("live/groups.json");
    assert!(!groups.groups.is_empty());
    let page: LiveChannelPage = decode("live/browse.json");
    assert!(!page.channels.is_empty());
    let channels: Vec<LiveChannel> = decode("live/channels.json");
    assert!(channels[0].now.is_some());
    let guide: LiveGuide = decode("live/guide.json");
    assert!(!guide.programs.is_empty());
    let watching: LiveWatching = decode("live/watching.json");
    assert!(!watching.url.is_empty());
    let plan: LivePlan = decode("live/plan.json");
    assert!(plan.direct());
    let busy: LiveBusy = decode("live/busy.json");
    assert!(busy.connections[0].can_take_over);
    round_trip::<WatchRequest>("live/watch_request.json");
}

#[test]
fn events_and_errors() {
    let e = |name: &str| decode::<ServerEvent>(&format!("events/{name}.json"));
    assert_eq!(e("libraries_changed"), ServerEvent::LibrariesChanged);
    assert_eq!(e("library_changed"), ServerEvent::LibraryChanged { library_id: 2 });
    assert_eq!(e("scan_finished"), ServerEvent::ScanFinished { library_id: 1, added: 3, updated: 1, removed: 0 });
    assert_eq!(
        e("scan_progress"),
        ServerEvent::ScanProgress { library_id: 1, phase: ScanPhase::Probing, processed: 118, total: 412 }
    );
    assert_eq!(e("scan_started"), ServerEvent::ScanStarted { library_id: 1 });
    assert_eq!(e("sessions_changed"), ServerEvent::SessionsChanged);
    assert_eq!(e("unknown_type"), ServerEvent::Other("transcoder_restarted".into()));
    let scope: ErrorBody = decode("errors/insufficient_scope.json");
    assert_eq!(scope.code, "insufficient_scope");
    let missing: ErrorBody = decode("errors/not_found.json");
    assert_eq!(missing.message, "item 42 not found");
}
