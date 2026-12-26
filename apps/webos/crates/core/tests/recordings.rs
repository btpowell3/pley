//! Live TV's Recordings view against packages/tv/test/fixtures/recordings.json, which the Samsung
//! apps' tests read too: its rows, where each recording starts, and when Live TV shows.

use pley_core::model::{LiveGuide, LiveRecording, LiveSummary, RecordingState, ServerEvent};
use pley_core::recordings::{LiveOpens, RECENT_LIMIT, RecordingRows, live_views, start_ms};
use serde_json::Value;

const SHARED: &str = include_str!("../../../../../packages/tv/test/fixtures/recordings.json");

fn fixture() -> Value {
    serde_json::from_str(SHARED).unwrap()
}

fn ids(list: &[LiveRecording]) -> Vec<i64> {
    list.iter().map(|r| r.id).collect()
}

fn want_ids(v: &Value) -> Vec<i64> {
    v.as_array().unwrap().iter().map(|id| id.as_i64().unwrap()).collect()
}

#[test]
fn the_rows_follow_the_shared_fixture() {
    let fixture = fixture();
    assert_eq!(fixture["recent_limit"].as_u64(), Some(RECENT_LIMIT as u64));
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let recordings: Vec<LiveRecording> = serde_json::from_value(case["recordings"].clone()).unwrap();
        let out = &case["out"];
        let rows = RecordingRows::of(&recordings);
        assert_eq!(ids(&rows.recent), want_ids(&out["recent"]), "{name}: recent");
        assert_eq!(ids(&rows.films), want_ids(&out["films"]), "{name}: films");
        let shows = out["shows"].as_array().unwrap();
        assert_eq!(rows.shows.len(), shows.len(), "{name}: shows");
        for (got, want) in rows.shows.iter().zip(shows) {
            assert_eq!(got.group, want["group"].as_str().unwrap(), "{name}");
            assert_eq!(got.title, want["title"].as_str().unwrap(), "{name}");
            assert_eq!(got.count() as u64, want["count"].as_u64().unwrap(), "{name}: {}", got.group);
            assert_eq!(got.unwatched as u64, want["unwatched"].as_u64().unwrap(), "{name}: {}", got.group);
            assert_eq!(got.latest().map(|r| r.id), want["latest"].as_i64(), "{name}: {}", got.group);
            assert_eq!(ids(&got.episodes), want_ids(&want["episodes"]), "{name}: {}", got.group);
            assert_eq!(rows.show(&got.group), Some(got));
        }
        assert_eq!(rows.is_empty(), out["empty"].as_bool().unwrap(), "{name}: empty");
        // Where each one that plays starts, and only those.
        let starts = out["start_ms"].as_object().unwrap();
        let playing: Vec<&LiveRecording> = recordings.iter().filter(|r| pley_core::recordings::plays(r)).collect();
        assert_eq!(playing.len(), starts.len(), "{name}: what plays");
        for r in playing {
            assert_eq!(Some(start_ms(r)), starts[&r.id.to_string()].as_u64(), "{name}: {}", r.id);
        }
    }
}

#[test]
fn live_tv_shows_and_opens_as_the_shared_fixture_says() {
    let fixture = fixture();
    let cases = fixture["live"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let (available, has_recordings) =
            (case["available"].as_bool().unwrap(), case["has_recordings"].as_bool().unwrap());
        let views = live_views(available, has_recordings);
        let out = &case["out"];
        assert_eq!(views.shown, out["shown"].as_bool().unwrap(), "{name}");
        let mut got = Vec::new();
        if views.channels {
            got.extend(["guide", "channels"]);
        }
        if views.recordings {
            got.push("recordings");
        }
        let want: Vec<&str> = out["views"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(got, want, "{name}");
        let opens = views.opens().map(|o| match o {
            LiveOpens::Kept => "kept",
            LiveOpens::Recordings => "recordings",
        });
        assert_eq!(opens, out["opens"].as_str(), "{name}");
        // The summary says the same.
        let summary = LiveSummary { available, allowed: true, has_recordings, ..LiveSummary::default() };
        assert_eq!((summary.shown(), summary.views()), (views.shown, views), "{name}");
    }
}

#[test]
fn the_summary_reads_has_recordings_and_an_older_server_without_it() {
    let summary: LiveSummary = serde_json::from_str(
        r#"{"available":false,"allowed":true,"channels":0,"sources":0,"recent":[],"can_record":true,
            "has_recordings":true,"why_not_record":null}"#,
    )
    .unwrap();
    assert!(summary.has_recordings && !summary.available);
    assert!(summary.shown());
    let older: LiveSummary = serde_json::from_str(r#"{"available":true,"allowed":true,"channels":3}"#).unwrap();
    assert!(!older.has_recordings);
    assert!(older.shown());
    let null: LiveSummary = serde_json::from_str(r#"{"available":false,"has_recordings":null}"#).unwrap();
    assert!(!null.shown());
}

#[test]
fn a_recording_reads_leniently() {
    // As the server sends one, with fields the app doesn't use and a state it doesn't know.
    let list: Vec<LiveRecording> = serde_json::from_str(
        r#"[{"id":7,"channel_id":null,"channel_name":"Pley One","title":"Quiz Night","subtitle":null,
            "description":"A quiz.","categories":["Game show"],"season":2,"episode":5,"start":1000,"stop":2800,
            "padding_before":60,"padding_after":300,"state":"done","reason":"stopped","conflict":false,
            "waiting":false,"bytes":123,"item_id":42,"position_ms":5000,"watched":false,"duration_ms":1800000,
            "mine":true,"series":true,"keep":false,"expires_at":null,"film":false,"group":"quiznight",
            "owners":[{"user_id":1,"username":"admin","series":false,"keep":true}]},
           {"id":8,"state":"archived","title":"Later"}]"#,
    )
    .unwrap();
    let r = &list[0];
    assert_eq!((r.id, r.item_id, r.state), (7, Some(42), RecordingState::Done));
    assert_eq!((r.season, r.episode, r.start), (Some(2), Some(5), 1000));
    assert_eq!((r.channel_name.as_str(), r.group.as_str()), ("Pley One", "quiznight"));
    assert_eq!((r.position_ms, r.watched, r.duration_ms), (5000, false, Some(1_800_000)));
    assert_eq!(list[1].state, RecordingState::Unknown);
    assert_eq!(list[1].item_id, None);
    assert!(RecordingRows::of(&list[1..]).is_empty(), "an unknown state doesn't play");
}

#[test]
fn a_programs_recording_mark_never_stops_the_guide() {
    // The app shows no marks in the guide; whatever the server says of one, the program reads.
    for mark in ["null", r#""scheduled""#, r#""recording""#, r#""conflict""#, r#""waiting""#, r#""later""#] {
        let json = format!(
            r#"{{"from":0,"to":9,"programs":{{"1":[{{"channel_id":1,"start":1,"stop":2,"title":"News","recording":{mark}}}]}}}}"#
        );
        let guide: LiveGuide = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{mark}: {e}"));
        assert_eq!(guide.programs[&1][0].title, "News", "{mark}");
    }
}

#[test]
fn the_recordings_event_reads() {
    let e: ServerEvent = serde_json::from_str(r#"{"type":"live_recordings_changed"}"#).unwrap();
    assert_eq!(e, ServerEvent::LiveRecordingsChanged);
    assert_eq!(e.kind(), "live_recordings_changed");
}
