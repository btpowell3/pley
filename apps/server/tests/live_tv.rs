//! Live TV (docs/API.md, "Live TV"): a source's channels and guide read from
//! a stand-in IPTV provider, favorites, who may watch, and the connections
//! to the provider: one per channel however many watch it, no more than the
//! source allows, and a device changing channels freeing its own.

use crate::common;

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Method, Request, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use futures::StreamExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use common::TestApp;

/// A 1×1 PNG.
pub(crate) const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49,
    0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00,
    0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

#[derive(Default)]
struct Provider {
    /// Streams open now, the most open at once, and opened in all.
    open: AtomicUsize,
    most: AtomicUsize,
    opened: AtomicUsize,
    /// Guides asked for, and while `held`, guides kept back until `released`.
    guides: AtomicUsize,
    held: AtomicBool,
    released: tokio::sync::Notify,
}

struct Open(Arc<Provider>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::SeqCst);
    }
}

fn guide_xml() -> Vec<u8> {
    let at = |offset: i64| {
        let t = chrono_like(pley::util::now() + offset);
        format!("{t} +0000")
    };
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<tv>
  <channel id="one.test"><display-name>One</display-name></channel>
  <channel id="two.test"><display-name>Two HD</display-name></channel>
  <channel id="quiz.test"><display-name>Quiz Time</display-name></channel>
  <programme start="{}" stop="{}" channel="one.test"><title>The News</title><desc>What happened.</desc><category>News</category></programme>
  <programme start="{}" stop="{}" channel="one.test"><title>The Film</title></programme>
  <programme start="{}" stop="{}" channel="two.test"><title>Football</title><live/></programme>
  <programme start="{}" stop="{}" channel="quiz.test"><title>The Quiz</title></programme>
</tv>"#,
        at(-600),
        at(1200),
        at(1200),
        at(7200),
        at(-60),
        at(5400),
        at(-300),
        at(3600)
    );
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(xml.as_bytes()).unwrap();
    gz.finish().unwrap()
}

/// A guide for a channel alone (`one.xml`), as epg.pw gives them, or with
/// others (`many.xml`); anything else isn't there.
fn own_guide(name: &str) -> axum::response::Response {
    let at = |offset: i64| format!("{} +0000", chrono_like(pley::util::now() + offset));
    let xml = match name {
        "one.xml" => format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<tv><channel id="465349"><display-name lang="US">Ten Extra</display-name></channel>
  <programme channel="465349" start="{}" stop="{}"><title>Ten's Own Show</title></programme></tv>"#,
            at(-300),
            at(3000)
        ),
        "many.xml" => format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<tv><channel id="a.test"><display-name>Another</display-name></channel>
  <channel id="b.test"><display-name>Two HD</display-name></channel>
  <programme channel="a.test" start="{0}" stop="{1}"><title>Not This</title></programme>
  <programme channel="b.test" start="{0}" stop="{1}"><title>Match of the Day</title></programme></tv>"#,
            at(-300),
            at(3000)
        ),
        // A provider's answer that ends, as a whole answer does, after its
        // channels and a program, with an error in place of the rest.
        "cut.xml" => format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<tv><channel id="one.test"><display-name>One</display-name></channel>
  <channel id="two.test"><display-name>Two HD</display-name></channel>
  <programme channel="one.test" start="{}" stop="{}"><title>Cut Short</title></programme>
  {{"error":"There is an Database Error","status":false}}"#,
            at(-300),
            at(3000)
        ),
        // A provider's error in place of its guide, as for a login it refuses.
        "refused.xml" => r#"{"user_info":{"auth":0}}"#.to_owned(),
        // Its channels, and not one program.
        "empty.xml" => r#"<?xml version="1.0" encoding="UTF-8"?>
<tv><channel id="one.test"><display-name>One</display-name></channel></tv>"#
            .to_owned(),
        // The provider's guide, gzipped, its answer ending two thirds in.
        "cut.xml.gz" => {
            let gz = guide_xml();
            let cut = gz[..gz.len() * 2 / 3].to_vec();
            return ([(header::CONTENT_TYPE, "application/gzip")], cut).into_response();
        }
        // A guide gone stale: whole, its programs long over.
        "stale.xml" => r#"<?xml version="1.0" encoding="UTF-8"?>
<tv><channel id="one.test"><display-name>One</display-name></channel>
  <programme channel="one.test" start="20200101000000 +0000" stop="20200101010000 +0000"><title>Long Gone</title></programme></tv>"#
            .to_owned(),
        // As providers list them: the id the playlist gives with nothing to
        // show, and the channel's programs under another, named as its
        // stream is; a feed of it an hour later beside it.
        "named.xml" => format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<tv><channel id="one.test"><display-name>One</display-name></channel>
  <programme channel="one.other" start="{0}" stop="{1}"><title>Under Another Id</title></programme>
  <programme channel="one.plus" start="{0}" stop="{1}"><title>An Hour Later</title></programme>
  <programme channel="one.test" start="{0}" stop="{1}"><title> </title></programme>
  <channel id="one.plus"><display-name>One (+1)</display-name></channel>
  <channel id="one.other"><display-name>ONE ᴴᴰ [backup]</display-name></channel></tv>"#,
            at(-300),
            at(3000)
        ),
        // Its beginning, then, once that's on its way, the connection breaks.
        "broken.xml" => {
            let start = futures::stream::once(async {
                Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"<?xml version=\"1.0\"?><tv><channel id=\"x\">"))
            });
            let cut = futures::stream::once(async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                Err(std::io::Error::other("cut"))
            });
            return ([(header::CONTENT_TYPE, "application/xml")], Body::from_stream(start.chain(cut))).into_response();
        }
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    ([(header::CONTENT_TYPE, "application/xml")], xml).into_response()
}

/// Unix seconds as XMLTV's `YYYYMMDDHHMMSS` (UTC).
fn chrono_like(t: i64) -> String {
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    // Civil date from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}{:02}{:02}{:02}", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// The stand-in provider: a playlist naming its guide, the guide, logos,
/// and channels that send MPEG-TS packets for as long as they are read.
async fn provider() -> (String, Arc<Provider>) {
    let counts = Arc::new(Provider::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let playlist = format!(
        "#EXTM3U url-tvg=\"{base}/guide.xml.gz\"\n\
         #EXTINF:-1 tvg-id=\"one.test\" tvg-chno=\"1\" tvg-logo=\"{base}/logo.png\" group-title=\"News\",One\n\
         {base}/live/1.ts\n\
         #EXTINF:-1 tvg-chno=\"2\" group-title=\"Sport\",Two HD\n\
         {base}/live/2.ts\n\
         #EXTINF:-1 tvg-id=\"ten.missing\" tvg-chno=\"10\" group-title=\"Sport\",Ten\n\
         {base}/live/10.ts\n\
         #EXTINF:-1 group-title=\"Films\",A film\n\
         {base}/movie/u/p/5.mkv\n"
    );
    // The same channels, with no guide named.
    let bare = playlist.replacen(&format!(" url-tvg=\"{base}/guide.xml.gz\""), "", 1);
    let app = Router::new()
        .route("/list.m3u", get(move || async move { playlist }))
        .route("/bare.m3u", get(move || async move { bare }))
        .route(
            "/guide.xml.gz",
            get(|State(counts): State<Arc<Provider>>| async move {
                counts.guides.fetch_add(1, Ordering::SeqCst);
                if counts.held.load(Ordering::SeqCst) {
                    counts.released.notified().await;
                }
                ([(header::CONTENT_TYPE, "application/gzip")], guide_xml())
            }),
        )
        .route("/logo.png", get(|| async { ([(header::CONTENT_TYPE, "image/png")], PNG) }))
        // Guides of a channel's own: one channel, or several to pick from.
        .route("/own/{name}", get(|Path(name): Path<String>| async move { own_guide(&name) }))
        .route(
            "/live/{n}",
            get(|State(counts): State<Arc<Provider>>, Path(n): Path<String>| async move {
                let open = counts.open.fetch_add(1, Ordering::SeqCst) + 1;
                counts.most.fetch_max(open, Ordering::SeqCst);
                counts.opened.fetch_add(1, Ordering::SeqCst);
                let guard = Open(counts.clone());
                let id = n.trim_end_matches(".ts").parse::<u8>().unwrap_or(0);
                let packets = futures::stream::unfold(guard, move |guard| async move {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    let mut chunk = vec![0u8; 188 * 10];
                    for packet in chunk.chunks_mut(188) {
                        packet[0] = 0x47;
                        packet[4] = id;
                    }
                    Some((Ok::<_, std::io::Error>(bytes::Bytes::from(chunk)), guard))
                });
                ([(header::CONTENT_TYPE, "video/mp2t")], Body::from_stream(packets)).into_response()
            }),
        )
        .with_state(counts.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, counts)
}

async fn wait_until_read(app: &TestApp, admin: &str) -> Value {
    for _ in 0..100 {
        let sources = app.get("/api/live/sources", admin).await.body;
        let s = &sources[0];
        if s["guide_at"].is_i64() && !s["refreshing"].as_bool().unwrap_or(true) {
            return s.clone();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the source wasn't read");
}

/// Starts reading a channel's MPEG-TS as `token`'s device `client`: the
/// status, and the body to read from.
async fn open_stream(app: &TestApp, token: &str, channel: i64, client: &str) -> (StatusCode, Body) {
    let req = Request::builder()
        .uri(format!("/api/live/channels/{channel}/stream.ts?client_id={client}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let resp = app.api.clone().oneshot(req).await.unwrap();
    (resp.status(), resp.into_body())
}

/// The first bytes of a stream (a few chunks' worth).
async fn first_bytes(body: Body) -> (Vec<u8>, impl futures::Stream) {
    let mut stream = body.into_data_stream();
    let mut got = Vec::new();
    while got.len() < 188 * 20 {
        let chunk = tokio::time::timeout(Duration::from_secs(5), stream.next()).await.unwrap().unwrap().unwrap();
        got.extend_from_slice(&chunk);
    }
    (got, stream)
}

#[tokio::test]
async fn channels_guide_favourites_and_connections() {
    let (base, provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (bob, _) = app.user(&admin, "bob", json!({})).await;

    // Nothing yet: the apps show no Live TV.
    let summary = app.get("/api/live", &bob).await.body;
    assert_eq!((summary["available"].as_bool(), summary["allowed"].as_bool()), (Some(false), Some(true)));

    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u"), "max_connections": 1}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let source = wait_until_read(&app, &admin).await;
    assert_eq!(source["channel_count"], 3, "{source}");
    assert_eq!(source["guide_url"], format!("{base}/guide.xml.gz"), "the playlist's own guide is taken");
    assert_eq!(source["guided_count"], 2, "Two HD is matched to the guide's Two by its name");
    assert!(source["channels_error"].is_null() && source["guide_error"].is_null(), "{source}");

    let channels = app.get("/api/live/channels", &bob).await.body;
    let names: Vec<&str> = channels.as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["One", "Two HD", "Ten"], "films are left out, channels go by number");
    let one = &channels[0];
    let (one_id, two_id) = (one["id"].as_i64().unwrap(), channels[1]["id"].as_i64().unwrap());
    assert_eq!(one["now"]["title"], "The News");
    assert_eq!(one["now"]["description"], "What happened.");
    assert_eq!(one["next"]["title"], "The Film");
    assert_eq!(channels[1]["now"]["title"], "Football");
    assert_eq!(channels[1]["now"]["is_live"], true);
    assert!(channels[2]["now"].is_null() && channels[2]["has_guide"] == false);

    // The logo comes through the server.
    let logo = app.get(one["logo"].as_str().unwrap(), &bob).await;
    assert_eq!(logo.status, StatusCode::OK);
    assert_eq!(logo.bytes, PNG);
    assert!(channels[1]["logo"].is_null());

    // Favorites are each user's own.
    assert_eq!(
        app.put(&format!("/api/live/channels/{two_id}/favorite"), &bob, json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    let bobs = app.get("/api/live/channels", &bob).await.body;
    assert_eq!(bobs[1]["favorite"], true);
    assert_eq!(app.get("/api/live/channels", &admin).await.body[1]["favorite"], false);

    let guide = app.get("/api/live/guide", &bob).await.body;
    assert_eq!(guide["programs"][one_id.to_string()].as_array().unwrap().len(), 2, "{guide}");

    // Two watch One: one connection to the provider.
    let (status, body) = open_stream(&app, &admin, one_id, "tv").await;
    assert_eq!(status, StatusCode::OK);
    let (first, admin_stream) = first_bytes(body).await;
    assert_eq!((first[0], first[4]), (0x47, 1), "the provider's packets come as they are");
    let (status, body) = open_stream(&app, &bob, one_id, "phone").await;
    assert_eq!(status, StatusCode::OK);
    let (_, bob_stream) = first_bytes(body).await;
    assert_eq!(provider.opened.load(Ordering::SeqCst), 1, "one connection for both");

    // The one connection is in use: Bob can't tune Two as well.
    let refused = app.post(&format!("/api/live/channels/{two_id}/watch"), &bob, json!({"client_id": "laptop"})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{:?}", refused.body);
    assert!(refused.body["message"].as_str().unwrap().contains("watching One"), "{:?}", refused.body);

    let tuners = app.get("/api/live/tuners", &admin).await.body;
    assert_eq!(tuners.as_array().unwrap().len(), 1);
    assert_eq!(tuners[0]["viewers"].as_array().unwrap().len(), 2, "{tuners}");

    // Bob stops; the TV changes to Two: its connection goes to Two.
    drop(bob_stream);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (status, body) = open_stream(&app, &admin, two_id, "tv").await;
    assert_eq!(status, StatusCode::OK);
    drop(admin_stream);
    let (first, _two) = first_bytes(body).await;
    assert_eq!(first[4], 2, "Two's packets");
    for _ in 0..50 {
        if provider.open.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(provider.open.load(Ordering::SeqCst), 1);
    assert_eq!(provider.most.load(Ordering::SeqCst), 1, "never more than the one connection at once");
    assert_eq!(provider.opened.load(Ordering::SeqCst), 2);

    // A stream reader's channel is noted as watched in the background.
    let mut summary = app.get("/api/live", &bob).await.body;
    for _ in 0..50 {
        if summary["recent"] != json!([]) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        summary = app.get("/api/live", &bob).await.body;
    }
    assert_eq!(summary["available"], true);
    assert_eq!(summary["recent"], json!([one_id]));

    // Hidden channels are nobody's but the administrators'.
    let hidden = app.patch("/api/live/lineup", &admin, json!({"ids": [two_id], "hidden": true})).await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT);
    assert_eq!(app.get("/api/live/channels", &bob).await.body.as_array().unwrap().len(), 2);
    assert_eq!(app.get(&format!("/api/live/channels/{two_id}"), &bob).await.status, StatusCode::NOT_FOUND);
    let lineup = app.get("/api/live/lineup", &admin).await.body;
    assert_eq!(lineup.as_array().unwrap().len(), 3);
    assert!(app.get("/api/live/tuners", &admin).await.body.as_array().unwrap().is_empty(), "hiding it stopped it");
    let counted = app.get("/api/live/sources", &admin).await.body[0].clone();
    assert_eq!(
        (&counted["channel_count"], &counted["hidden_count"], &counted["guided_count"]),
        (&json!(3), &json!(1), &json!(1)),
        "only the channels people see count as in the guide: {counted}"
    );

    // Renamed and renumbered, kept across a refresh.
    let renamed =
        app.patch("/api/live/lineup", &admin, json!({"ids": [one_id], "name": "One (UK)", "number": "50"})).await;
    assert_eq!(renamed.status, StatusCode::NO_CONTENT);
    let id = source["id"].as_i64().unwrap();
    assert_eq!(
        app.post(&format!("/api/live/sources/{id}/refresh"), &admin, json!({})).await.status,
        StatusCode::ACCEPTED
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    wait_until_read(&app, &admin).await;
    let names: Vec<String> = app
        .get("/api/live/channels", &bob)
        .await
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["Ten", "One (UK)"]);

    // Administrators only: Bob sees no Live TV.
    let settings = app.get("/api/live/settings", &admin).await.body;
    let mut admins_only = settings.clone();
    admins_only["access"] = json!("admins");
    assert_eq!(app.put("/api/live/settings", &admin, admins_only).await.status, StatusCode::OK);
    assert_eq!(app.get("/api/live/channels", &bob).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.get("/api/live", &bob).await.body["allowed"], false);
    assert_eq!(app.get("/api/live/sources", &bob).await.status, StatusCode::FORBIDDEN);
    let mut bad = settings;
    bad["timeshift_minutes"] = json!(0);
    assert_eq!(app.put("/api/live/settings", &admin, bad).await.status, StatusCode::BAD_REQUEST);
}

/// A guide channel set by hand that no channel wanted when the guide was
/// read has its programs at once: the guide is read again for it, and
/// only for it.
#[tokio::test]
async fn a_guide_channel_set_by_hand_has_its_programmes_at_once() {
    let (base, provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    wait_until_read(&app, &admin).await;
    assert_eq!(provider.guides.load(Ordering::SeqCst), 1);
    let channels = app.get("/api/live/channels", &admin).await.body;
    let ten = &channels[2];
    assert_eq!(ten["name"], "Ten");
    assert!(ten["now"].is_null() && ten["has_guide"] == false, "{ten}");
    let ten_id = ten["id"].as_i64().unwrap();

    // The guide lists Quiz Time, which no channel wanted when it was read.
    let set = app.patch("/api/live/lineup", &admin, json!({"ids": [ten_id], "guide_id": "quiz.test"})).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT);
    assert_eq!(on_now(&app, &admin, ten_id).await["title"], "The Quiz", "read again for it");
    wait_until_read(&app, &admin).await;
    assert_eq!(provider.guides.load(Ordering::SeqCst), 2);

    // One's guide channel has its programs already: no read for it.
    let set = app.patch("/api/live/lineup", &admin, json!({"ids": [ten_id], "guide_id": "one.test"})).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT);
    let ten = app.get(&format!("/api/live/channels/{ten_id}"), &admin).await.body;
    assert_eq!(ten["now"]["title"], "The News");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(provider.guides.load(Ordering::SeqCst), 2);
}

/// A channel the source's guide lacks takes a guide of its own by its
/// address, read with the source's: its only channel, or the one of its
/// name. One that can't be read says so in the source, and the rest of the
/// guide is read all the same. Only web addresses are taken.
#[tokio::test]
async fn a_channel_takes_a_guide_of_its_own_by_its_address() {
    let (base, _provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let source_id = added.body["id"].as_i64().unwrap();
    wait_until_read(&app, &admin).await;
    let channels = app.get("/api/live/channels", &admin).await.body;
    let id_of =
        |name: &str| channels.as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["id"].as_i64().unwrap();
    let (one, two, ten) = (id_of("One"), id_of("Two HD"), id_of("Ten"));
    let set = |id: i64, guide: String| {
        let app = &app;
        let admin = admin.clone();
        async move { app.patch("/api/live/lineup", &admin, json!({"ids": [id], "guide_id": guide})).await.status }
    };

    // A guide with the channel alone.
    assert_eq!(set(ten, format!("{base}/own/one.xml")).await, StatusCode::NO_CONTENT);
    assert_eq!(on_now(&app, &admin, ten).await["title"], "Ten's Own Show");
    assert_eq!(on_now(&app, &admin, one).await["title"], "The News", "the source's guide is read too");
    // One with others: the channel of its name.
    assert_eq!(set(two, format!("{base}/own/many.xml")).await, StatusCode::NO_CONTENT);
    for _ in 0..100 {
        if on_now(&app, &admin, two).await["title"] == "Match of the Day" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(on_now(&app, &admin, two).await["title"], "Match of the Day");

    // Read again on a refresh, from the same addresses.
    assert_eq!(
        app.post(&format!("/api/live/sources/{source_id}/refresh"), &admin, json!({})).await.status,
        StatusCode::ACCEPTED
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    wait_until_read(&app, &admin).await;
    assert_eq!(on_now(&app, &admin, ten).await["title"], "Ten's Own Show");

    // Two channels from one guide of many, each the one its address names
    // after `#` (as typed, or percent-encoded).
    assert_eq!(set(ten, format!("{base}/own/many.xml#a.test")).await, StatusCode::NO_CONTENT);
    assert_eq!(set(two, format!("{base}/own/many.xml#b%2Etest")).await, StatusCode::NO_CONTENT);
    for _ in 0..100 {
        if on_now(&app, &admin, ten).await["title"] == "Not This" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(on_now(&app, &admin, ten).await["title"], "Not This");
    assert_eq!(on_now(&app, &admin, two).await["title"], "Match of the Day");
    // A channel the guide doesn't have: the source says which.
    assert_eq!(set(ten, format!("{base}/own/many.xml#c.test")).await, StatusCode::NO_CONTENT);
    let mut error = Value::Null;
    for _ in 0..100 {
        error = app.get("/api/live/sources", &admin).await.body[0]["guide_error"].clone();
        if error.is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(error, json!("Ten: the guide has no channel c.test"));
    assert_eq!(on_now(&app, &admin, two).await["title"], "Match of the Day", "the guide is read for the rest");

    // One that isn't there: the source says so, and the rest stays.
    assert_eq!(set(ten, format!("{base}/own/gone.xml")).await, StatusCode::NO_CONTENT);
    let mut error = Value::Null;
    for _ in 0..100 {
        let sources = app.get("/api/live/sources", &admin).await.body;
        error = sources[0]["guide_error"].clone();
        if error.as_str().is_some_and(|e| e.contains("404")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let error = error.as_str().unwrap_or_default();
    assert!(error.starts_with("Ten: ") && error.contains("404"), "{error}");
    assert_eq!(on_now(&app, &admin, one).await["title"], "The News");
    assert_eq!(on_now(&app, &admin, two).await["title"], "Match of the Day");

    // An address is one whatever the case of its scheme.
    let upper = base.replacen("http://", "HTTP://", 1);
    assert_eq!(set(ten, format!("{upper}/own/one.xml")).await, StatusCode::NO_CONTENT);
    for _ in 0..100 {
        if on_now(&app, &admin, ten).await["title"] == "Ten's Own Show" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(on_now(&app, &admin, ten).await["title"], "Ten's Own Show");

    // Channels given one address are one channel: when they'd be different
    // ones of its guide, neither takes the other's, and the source says
    // to name each after #.
    let both = app
        .patch("/api/live/lineup", &admin, json!({"ids": [two, ten], "guide_id": format!("{base}/own/many.xml")}))
        .await;
    assert_eq!(both.status, StatusCode::NO_CONTENT);
    let mut error = Value::Null;
    for _ in 0..100 {
        error = app.get("/api/live/sources", &admin).await.body[0]["guide_error"].clone();
        if error.as_str().is_some_and(|e| e.contains("after #")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(error.as_str().is_some_and(|e| e.starts_with("Two HD: ") && e.contains("after #")), "{error}");
    let tens = app.get(&format!("/api/live/channels/{ten}"), &admin).await.body;
    assert_ne!(tens["now"]["title"], "Match of the Day", "{tens}");

    // A file here, or another kind of address, isn't a guide of its own.
    for guide in ["file:///etc/passwd", "FILE:///etc/passwd", "/etc/passwd", "ftp://example.com/guide.xml", "https://"]
    {
        assert_eq!(set(ten, guide.into()).await, StatusCode::BAD_REQUEST, "{guide}");
    }
    assert_eq!(set(ten, "x".repeat(2049)).await, StatusCode::BAD_REQUEST);
}

/// A source with no guide still reads the guides its channels were given.
#[tokio::test]
async fn a_source_without_a_guide_reads_its_channels_own() {
    let (base, provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/bare.m3u")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    // Its channels read: it has no guide to read.
    for _ in 0..100 {
        let s = app.get("/api/live/sources", &admin).await.body[0].clone();
        if s["channels_at"].is_i64() && !s["refreshing"].as_bool().unwrap_or(true) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let channels = app.get("/api/live/channels", &admin).await.body;
    let ten = channels.as_array().unwrap().iter().find(|c| c["name"] == "Ten").unwrap()["id"].as_i64().unwrap();
    let set =
        app.patch("/api/live/lineup", &admin, json!({"ids": [ten], "guide_id": format!("{base}/own/one.xml")})).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT);
    assert_eq!(on_now(&app, &admin, ten).await["title"], "Ten's Own Show");
    assert_eq!(provider.guides.load(Ordering::SeqCst), 0, "the provider's guide was never named");
}

/// Channel `id`'s program on now, once it has one (within 10 s).
async fn on_now(app: &TestApp, admin: &str, id: i64) -> Value {
    for _ in 0..100 {
        let now = app.get(&format!("/api/live/channels/{id}"), admin).await.body["now"].clone();
        if !now.is_null() {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Value::Null
}

/// A guide channel set while the guide downloads is seen by that read: no
/// second read for it. Refresh asked for during a read comes after it.
#[tokio::test]
async fn a_read_under_way_takes_the_channels_set_and_refresh_comes_after_it() {
    let (base, provider) = provider().await;
    provider.held.store(true, Ordering::SeqCst);
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let source_id = added.body["id"].as_i64().unwrap();
    guides_asked(&provider, 1).await;
    let lineup = app.get("/api/live/lineup", &admin).await.body;
    let ten_id = lineup.as_array().unwrap().iter().find(|c| c["name"] == "Ten").unwrap()["id"].as_i64().unwrap();

    // Set while the guide downloads, before the read lists the channels.
    let set = app.patch("/api/live/lineup", &admin, json!({"ids": [ten_id], "guide_id": "quiz.test"})).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT);
    tokio::time::sleep(Duration::from_millis(200)).await;
    provider.held.store(false, Ordering::SeqCst);
    provider.released.notify_one();
    assert_eq!(on_now(&app, &admin, ten_id).await["title"], "The Quiz");
    wait_until_read(&app, &admin).await;
    assert_eq!(provider.guides.load(Ordering::SeqCst), 1, "no second read");

    // Refresh during a read: read again after it, not left out.
    provider.held.store(true, Ordering::SeqCst);
    let refresh = format!("/api/live/sources/{source_id}/refresh");
    assert_eq!(app.post(&refresh, &admin, json!({})).await.status, StatusCode::ACCEPTED);
    guides_asked(&provider, 2).await;
    assert_eq!(app.post(&refresh, &admin, json!({})).await.status, StatusCode::ACCEPTED);
    tokio::time::sleep(Duration::from_millis(200)).await;
    provider.held.store(false, Ordering::SeqCst);
    provider.released.notify_one();
    guides_asked(&provider, 3).await;
    wait_until_read(&app, &admin).await;
    assert_eq!(provider.guides.load(Ordering::SeqCst), 3);
}

/// Waits until the provider has been asked for `n` guides (within 5 s).
async fn guides_asked(provider: &Provider, n: usize) {
    for _ in 0..100 {
        if provider.guides.load(Ordering::SeqCst) >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(provider.guides.load(Ordering::SeqCst), n);
}

/// A channel renamed to a name the guide knows is matched to it at once,
/// its playlist's guide channel being one the guide lacks.
#[tokio::test]
async fn a_channel_renamed_as_the_guide_names_it_has_its_programmes_at_once() {
    let (base, provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    wait_until_read(&app, &admin).await;
    let lineup = app.get("/api/live/lineup", &admin).await.body;
    let ten_id = lineup.as_array().unwrap().iter().find(|c| c["name"] == "Ten").unwrap()["id"].as_i64().unwrap();

    let renamed = app.patch("/api/live/lineup", &admin, json!({"ids": [ten_id], "name": "Quiz Time"})).await;
    assert_eq!(renamed.status, StatusCode::NO_CONTENT);
    assert_eq!(on_now(&app, &admin, ten_id).await["title"], "The Quiz");
    wait_until_read(&app, &admin).await;
    assert_eq!(provider.guides.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn changing_channels_frees_the_connection_the_old_stream_still_holds() {
    let (base, provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let source = json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u"), "max_connections": 1});
    assert_eq!(app.post("/api/live/sources", &admin, source).await.status, StatusCode::CREATED);
    wait_until_read(&app, &admin).await;
    let channels = app.get("/api/live/channels", &admin).await.body;
    let (one, two) = (channels[0]["id"].as_i64().unwrap(), channels[1]["id"].as_i64().unwrap());

    // As the apps watch: the session asked for as the device, its stream read as `<device>-stream`.
    let asked = app.post(&format!("/api/live/channels/{one}/watch"), &admin, json!({"client_id": "tv"})).await;
    assert!(asked.status.is_success(), "{:?}", asked.body);
    let (status, body) = open_stream(&app, &admin, one, "tv-stream").await;
    assert_eq!(status, StatusCode::OK);
    let (_, one_reader) = first_bytes(body).await;

    // Two is asked for before One's stream closed: One's connection is Two's all the same.
    let asked = app.post(&format!("/api/live/channels/{two}/watch"), &admin, json!({"client_id": "tv"})).await;
    assert!(asked.status.is_success(), "{:?}", asked.body);
    let (status, body) = open_stream(&app, &admin, two, "tv-stream").await;
    assert_eq!(status, StatusCode::OK);
    let (first, _two_reader) = first_bytes(body).await;
    assert_eq!(first[4], 2, "Two's packets");
    drop(one_reader);
    assert_eq!(provider.most.load(Ordering::SeqCst), 1, "never more than the one connection at once");
}

/// The stream readers of `channel` the administrators' view counts.
async fn stream_readers(app: &TestApp, admin: &str, channel: i64) -> usize {
    let tuners = app.get("/api/live/tuners", admin).await.body;
    let tuner = tuners.as_array().unwrap().iter().find(|t| t["channel_id"] == channel);
    tuner.map_or(0, |t| t["viewers"].as_array().unwrap().iter().filter(|v| v["kind"] == "stream").count())
}

#[tokio::test]
async fn a_stream_read_twice_under_one_id_stays_watched_while_either_is_read() {
    let (base, _provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let source = json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u"), "max_connections": 1});
    assert_eq!(app.post("/api/live/sources", &admin, source).await.status, StatusCode::CREATED);
    wait_until_read(&app, &admin).await;
    let one = app.get("/api/live/channels", &admin).await.body[0]["id"].as_i64().unwrap();

    // As an LG TV's player starts: the stream asked for twice, one read on,
    // the other let go after a few packets; either may be the one kept.
    for keep_first in [true, false] {
        let asked = app.post(&format!("/api/live/channels/{one}/watch"), &admin, json!({"client_id": "tv"})).await;
        assert!(asked.status.is_success(), "{:?}", asked.body);
        let (status, body) = open_stream(&app, &admin, one, "tv-stream").await;
        assert_eq!(status, StatusCode::OK);
        let (_, first) = first_bytes(body).await;
        let (status, body) = open_stream(&app, &admin, one, "tv-stream").await;
        assert_eq!(status, StatusCode::OK);
        let (_, second) = first_bytes(body).await;
        assert_eq!(stream_readers(&app, &admin, one).await, 2);
        let kept = if keep_first {
            drop(second);
            first
        } else {
            drop(first);
            second
        };
        for _ in 0..50 {
            if stream_readers(&app, &admin, one).await < 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // The stream still read is counted, which keeps the watch session it
        // reads for, and with it the channel's connection.
        assert_eq!(stream_readers(&app, &admin, one).await, 1, "keep_first: {keep_first}");
        let session = asked.body["session_id"].as_str().unwrap();
        let tuners = app.get("/api/live/tuners", &admin).await.body;
        assert!(tuners[0]["viewers"].as_array().unwrap().iter().any(|v| v["session_id"] == session));
        drop(kept);
        for _ in 0..50 {
            if stream_readers(&app, &admin, one).await == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[tokio::test]
async fn devices_change_channels_back_and_forth_on_one_connection() {
    let (base, provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let source = json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u"), "max_connections": 1});
    assert_eq!(app.post("/api/live/sources", &admin, source).await.status, StatusCode::CREATED);
    wait_until_read(&app, &admin).await;
    let channels = app.get("/api/live/channels", &admin).await.body;
    let (one, two) = (channels[0]["id"].as_i64().unwrap(), channels[1]["id"].as_i64().unwrap());

    // A TV changes channel and back, each stream asked for before the one
    // before it closed: each time, the new channel has the connection.
    let mut readers = Vec::new();
    for (channel, packet) in [(one, 1), (two, 2), (one, 1)] {
        let asked = app.post(&format!("/api/live/channels/{channel}/watch"), &admin, json!({"client_id": "tv"})).await;
        assert!(asked.status.is_success(), "{:?}", asked.body);
        let (status, body) = open_stream(&app, &admin, channel, "tv-stream").await;
        assert_eq!(status, StatusCode::OK);
        let (first, reader) = first_bytes(body).await;
        assert_eq!(first[4], packet);
        readers.push(reader);
        let other = if channel == one { two } else { one };
        assert_eq!(stream_readers(&app, &admin, channel).await, 1);
        assert_eq!(stream_readers(&app, &admin, other).await, 0);
    }

    // A second device of the same account reads the channel too, under its
    // own id, and the TV asking for it again doesn't end it.
    let (status, body) = open_stream(&app, &admin, one, "phone-stream").await;
    assert_eq!(status, StatusCode::OK);
    let (_, phone) = first_bytes(body).await;
    assert_eq!(stream_readers(&app, &admin, one).await, 2);
    let asked = app.post(&format!("/api/live/channels/{one}/watch"), &admin, json!({"client_id": "tv"})).await;
    assert!(asked.status.is_success(), "{:?}", asked.body);
    assert_eq!(stream_readers(&app, &admin, one).await, 2);
    assert_eq!(provider.most.load(Ordering::SeqCst), 1, "never more than the one connection at once");
    drop((readers, phone));
}

#[tokio::test]
async fn channels_by_group_a_page_at_a_time() {
    let (base, _) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (bob, _) = app.user(&admin, "bob", json!({})).await;
    let url = format!("{base}/list.m3u");
    app.post("/api/live/sources", &admin, json!({"name": "Provider", "kind": "m3u", "url": url})).await;
    wait_until_read(&app, &admin).await;
    let names = |page: &Value| -> Vec<String> {
        page["channels"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_owned()).collect()
    };

    let groups = app.get("/api/live/groups", &bob).await.body;
    assert_eq!((groups["total"].as_i64(), groups["favorites"].as_i64()), (Some(3), Some(0)));
    assert_eq!(
        groups["groups"],
        json!([
            {"name": "News", "region": null, "label": "News", "count": 1},
            {"name": "Sport", "region": null, "label": "Sport", "count": 2},
        ])
    );

    let sport = app.get("/api/live/browse?category=group&group=Sport", &bob).await.body;
    assert_eq!((sport["total"].as_i64(), sport["offset"].as_i64()), (Some(2), Some(0)));
    assert_eq!(names(&sport), ["Two HD", "Ten"]);
    assert_eq!(sport["channels"][0]["now"]["title"], "Football", "what's on comes with the page");
    // Channels name their source by its short id, which their addresses carry.
    let uid = sport["channels"][0]["source_uid"].as_str().unwrap().to_owned();
    assert_eq!(uid.len(), 6, "{uid}");
    assert_eq!(app.get("/api/live/sources", &admin).await.body[0]["uid"], uid);
    let page = app.get("/api/live/browse?offset=1&limit=1", &bob).await.body;
    assert_eq!((page["total"].as_i64(), names(&page)), (Some(3), vec!["Two HD".to_owned()]));
    let ten = sport["channels"][1]["id"].as_i64().unwrap();
    let around = app.get(&format!("/api/live/browse?limit=2&around={ten}"), &bob).await.body;
    assert_eq!((around["offset"].as_i64(), names(&around)), (Some(2), vec!["Ten".to_owned()]));

    // Found by name, by number, or by what's on.
    assert_eq!(names(&app.get("/api/live/browse?q=foot", &bob).await.body), ["Two HD"]);
    assert_eq!(names(&app.get("/api/live/browse?q=1", &bob).await.body), ["One", "Ten"]);
    assert_eq!(names(&app.get("/api/live/browse?q=ten", &bob).await.body), ["Ten"]);
    // A name's words in any order, and with a slip.
    assert_eq!(names(&app.get("/api/live/browse?q=hd%20two", &bob).await.body), ["Two HD"]);
    assert_eq!(names(&app.get("/api/live/browse?q=twoo", &bob).await.body), ["Two HD"]);
    assert_eq!(app.get("/api/live/browse?category=nope", &bob).await.status, StatusCode::BAD_REQUEST);
    // The app's search finds channels too.
    let found = app.get("/api/search?q=foot", &bob).await.body;
    let found: Vec<&str> = found["channels"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(found, ["Two HD"]);
    let first = app.get("/api/search?q=1&limit=1", &bob).await.body;
    assert_eq!(first["channels"].as_array().map(Vec::len), Some(1), "as many as titles: {first}");

    app.put(&format!("/api/live/channels/{ten}/favorite"), &bob, json!({})).await;
    assert_eq!(app.get("/api/live/groups", &bob).await.body["favorites"], 1);
    assert_eq!(names(&app.get("/api/live/browse?category=favorites", &bob).await.body), ["Ten"]);
    let removed = app.delete(&format!("/api/live/channels/{ten}/favorite"), &bob).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    assert_eq!(app.get("/api/live/groups", &bob).await.body["favorites"], 0);

    // The guide of a page of channels only.
    let all = app.get("/api/live/browse", &bob).await.body;
    assert_eq!(names(&all)[0], "One");
    let one_id = all["channels"][0]["id"].as_i64().unwrap();
    let guide = app.get(&format!("/api/live/guide?ids={one_id}"), &bob).await.body;
    let keys: Vec<&String> = guide["programs"].as_object().unwrap().keys().collect();
    assert_eq!(keys, [&one_id.to_string()]);
    assert_eq!(app.get("/api/live/guide?ids=x", &bob).await.status, StatusCode::BAD_REQUEST);

    // Administrators' lineup, a page at a time and filtered.
    let page = app.get("/api/live/lineup/page?group=Sport&limit=1", &admin).await.body;
    assert_eq!((page["total"].as_i64(), page["channels"].as_array().unwrap().len()), (Some(2), 1));
    assert_eq!(page["channels"][0]["name"], "Two HD");
    let page = app.get("/api/live/lineup/page?state=no-guide&q=ten", &admin).await.body;
    assert_eq!(page["total"], 1, "{page}");
    // A source's, as the web's source filter asks.
    let page = app.get("/api/live/lineup/page?source_id=1&group=Sport", &admin).await;
    assert_eq!((page.status, page.body["total"].as_i64()), (StatusCode::OK, Some(2)), "{:?}", page.body);
    let page = app.get("/api/live/lineup/page?source_id=2", &admin).await;
    assert_eq!((page.status, page.body["total"].as_i64()), (StatusCode::OK, Some(0)), "{:?}", page.body);
    assert_eq!(app.get("/api/live/lineup/page", &bob).await.status, StatusCode::FORBIDDEN);
    let hidden =
        app.patch("/api/live/lineup", &admin, json!({"filter": {"group": "Sport", "q": "two"}, "hidden": true})).await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT);
    assert_eq!(app.get("/api/live/lineup/page?state=hidden", &admin).await.body["total"], 1);
    app.patch("/api/live/lineup", &admin, json!({"filter": {"state": "hidden"}, "hidden": false})).await;

    // A whole group hidden, and shown again.
    let hidden = app.patch("/api/live/lineup", &admin, json!({"groups": ["Sport"], "hidden": true})).await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT);
    let groups = app.get("/api/live/groups", &bob).await.body;
    assert_eq!((groups["total"].as_i64(), groups["groups"].as_array().unwrap().len()), (Some(1), 1));
    assert_eq!(app.get("/api/live", &bob).await.body["channels"], 1, "the count follows at once");
    let admin_groups = app.get("/api/live/lineup/groups", &admin).await.body;
    assert_eq!(
        admin_groups[1],
        json!({"name": "Sport", "region": null, "label": "Sport", "count": 2, "hidden": 2, "offline": 0})
    );
    assert_eq!(app.get("/api/live/lineup/groups", &bob).await.status, StatusCode::FORBIDDEN);
    app.patch("/api/live/lineup", &admin, json!({"groups": ["Sport"], "hidden": false})).await;
    assert_eq!(app.get("/api/live/browse?category=group&group=Sport", &bob).await.body["total"], 2);
}

#[tokio::test]
async fn live_tv_is_open_to_the_household_or_to_people_by_name() {
    let (base, _) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (bob, bob_id) = app.user(&admin, "bob", json!({})).await;
    let (carol, carol_id) = app.user(&admin, "carol", json!({"home": false})).await;
    let url = format!("{base}/list.m3u");
    app.post("/api/live/sources", &admin, json!({"name": "P", "kind": "m3u", "url": url})).await;
    wait_until_read(&app, &admin).await;

    let mut settings = app.get("/api/live/settings", &admin).await.body;
    assert_eq!(settings["refresh_hours"], 24, "read again daily");
    settings["access"] = json!("home");
    assert_eq!(app.put("/api/live/settings", &admin, settings.clone()).await.status, StatusCode::OK);
    assert!(may_watch(&app, &bob).await, "the household");
    assert!(!may_watch(&app, &carol).await, "not a friend given access");

    // By name, whatever the rule says.
    settings["allowed_users"] = json!([carol_id]);
    settings["denied_users"] = json!([bob_id]);
    app.put("/api/live/settings", &admin, settings).await;
    assert!(may_watch(&app, &carol).await);
    assert!(!may_watch(&app, &bob).await);
    assert!(may_watch(&app, &admin).await, "administrators always");
}

#[tokio::test]
async fn losing_live_tv_ends_what_the_account_watches_and_nobody_elses() {
    let (base, _) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (bob, bob_id) = app.user(&admin, "bob", json!({})).await;
    let (carol, _) = app.user(&admin, "carol", json!({})).await;
    let url = format!("{base}/list.m3u");
    app.post("/api/live/sources", &admin, json!({"name": "P", "kind": "m3u", "url": url})).await;
    wait_until_read(&app, &admin).await;
    let mut settings = app.get("/api/live/settings", &admin).await.body;
    settings["access"] = json!("home");
    app.put("/api/live/settings", &admin, settings.clone()).await;
    let one = app.get("/api/live/channels", &admin).await.body[0]["id"].as_i64().unwrap();
    // On the same connection all along.
    let (_, hers) = first_bytes(open_stream(&app, &carol, one, "phone").await.1).await;
    let mut hers = std::pin::pin!(hers);

    let denied = {
        let mut denied = settings.clone();
        denied["denied_users"] = json!([bob_id]);
        denied
    };
    let (rules, account) = ("/api/live/settings".to_owned(), format!("/api/users/{bob_id}"));
    for (method, uri, taken, given) in [
        (Method::PUT, &rules, denied, settings),
        (Method::PATCH, &account, json!({"home": false}), json!({"home": true})),
        (Method::PATCH, &account, json!({"max_age": 12}), json!({"max_age": null})),
        (Method::PATCH, &account, json!({"disabled": true}), json!({"disabled": false})),
        (Method::DELETE, &account, Value::Null, Value::Null),
    ] {
        let change = |body: Value| app.call(method.clone(), uri, Some(&admin), Some(body), &[]);
        // An app's session, and the stream it reads.
        let watching = app.post(&format!("/api/live/channels/{one}/watch"), &bob, json!({"client_id": "tv"})).await;
        assert_eq!(watching.status, StatusCode::OK, "{:?}", watching.body);
        let session = watching.body["session_id"].as_str().unwrap().to_owned();
        let (_, his) = first_bytes(open_stream(&app, &bob, one, "tv-stream").await.1).await;
        let mut his = std::pin::pin!(his);
        // Past the check made as a stream starts.
        tokio::time::sleep(Duration::from_millis(300)).await;

        let mut events = app.state.events.subscribe();
        let done = change(taken.clone()).await;
        assert!(done.status.is_success(), "{taken}: {:?}", done.body);
        let ended = async { while his.next().await.is_some() {} };
        assert!(tokio::time::timeout(Duration::from_secs(5), ended).await.is_ok(), "{taken}: his stream goes on");
        let stopped = told(&mut events, "session_stopped");
        let ended = json!({"type": "session_stopped", "session_id": session, "message": null, "by_admin": true});
        assert_eq!(stopped, [ended], "{taken}: his session is told, once");
        assert!(tokio::time::timeout(Duration::from_secs(5), hers.next()).await.unwrap().is_some(), "hers goes on");

        // His session is over, whatever he may watch later.
        if !given.is_null() {
            assert!(change(given).await.status.is_success());
            let gone = app.get(&format!("/api/live/sessions/{session}/index.m3u8"), &bob).await;
            assert_eq!(gone.status, StatusCode::GONE, "{taken}: {:?}", gone.body);
        }
    }

    // The administrator gone before it was told: ended all the same.
    let (dave, dave_id) = app.user(&admin, "dave", json!({})).await;
    let (_, his) = first_bytes(open_stream(&app, &dave, one, "phone").await.1).await;
    let mut his = std::pin::pin!(his);
    tokio::time::sleep(Duration::from_millis(300)).await;
    sqlx::query("UPDATE users SET disabled = 1 WHERE id = ?").bind(dave_id).execute(&app.state.db.write).await.unwrap();
    {
        let mut request = std::pin::pin!(app.state.live.end_if_revoked(dave_id));
        assert!(futures::poll!(request.as_mut()).is_pending());
    }
    let ended = async { while his.next().await.is_some() {} };
    assert!(tokio::time::timeout(Duration::from_secs(5), ended).await.is_ok(), "his stream goes on");

    // Settings that take it from nobody end nobody.
    let mut settings = app.get("/api/live/settings", &admin).await.body;
    settings["access"] = json!("everyone");
    app.put("/api/live/settings", &admin, settings).await;
    assert_eq!(stream_readers(&app, &admin, one).await, 1);
    // Nor does a database that can't say who may watch.
    app.state.db.read.close().await;
    app.state.live.end_revoked().await;
    assert!(tokio::time::timeout(Duration::from_secs(5), hers.next()).await.unwrap().is_some(), "hers goes on");
}

#[tokio::test]
async fn a_stream_ends_once_its_reader_is_signed_out() {
    let (base, _) = provider().await;
    let app = TestApp::with_config(|config| config.event_recheck = Duration::from_millis(200)).await;
    let admin = app.setup_admin().await;
    let (bob, bob_id) = app.user(&admin, "bob", json!({})).await;
    let phone = app.login("bob", "test-pass-1").await;
    let (tv, _) = app.app_token(bob_id, "play").await;
    let (carol, carol_id) = app.user(&admin, "carol", json!({})).await;
    let url = format!("{base}/list.m3u");
    app.post("/api/live/sources", &admin, json!({"name": "P", "kind": "m3u", "url": url})).await;
    wait_until_read(&app, &admin).await;
    let one = app.get("/api/live/channels", &admin).await.body[0]["id"].as_i64().unwrap();
    let mut streams = Vec::new();
    for (token, client) in [(&bob, "web"), (&phone, "phone"), (&tv, "tv"), (&carol, "carol")] {
        streams.push(Box::pin(first_bytes(open_stream(&app, token, one, client).await.1).await.1));
    }
    let [web, phone_stream, tv_stream, hers] = &mut streams[..] else { unreachable!() };
    async fn ends(stream: &mut (impl futures::Stream + Unpin), within: Duration) -> bool {
        tokio::time::timeout(within, async { while stream.next().await.is_some() {} }).await.is_ok()
    }
    let (soon, checks) = (Duration::from_secs(5), Duration::from_millis(700));

    // An app's access token runs out every hour: its sign-in goes on.
    let write = &app.state.db.write;
    sqlx::query("UPDATE app_tokens SET expires_at = 1 WHERE kind = 'access'").execute(write).await.unwrap();
    app.state.auth.forget_user(bob_id);
    assert_eq!(app.get("/api/live/channels", &tv).await.status, StatusCode::UNAUTHORIZED);
    assert!(!ends(tv_stream, checks).await, "the app's stream goes on past its token");

    // One device signed out ends its own.
    assert!(app.call(Method::POST, "/api/auth/logout", Some(&phone), None, &[]).await.status.is_success());
    assert!(ends(phone_stream, soon).await, "the phone's stream goes on");
    assert!(!ends(web, checks).await, "the browser's goes on");
    assert!(app.state.auth.revoke_app_token(&tv).await);
    assert!(ends(tv_stream, soon).await, "the app's stream goes on");
    assert!(!ends(web, checks).await, "the browser's goes on");

    // A stream left, whose player reads on, counts as nobody's: taking Live
    // TV from the account ends it too.
    let sessions = app.get("/api/live/tuners", &admin).await.body[0]["viewers"].clone();
    let hers_id = sessions.as_array().unwrap().iter().find(|v| v["user_id"] == carol_id).unwrap()["session_id"].clone();
    let left = format!("/api/live/sessions/{}", hers_id.as_str().unwrap());
    assert!(app.call(Method::DELETE, &left, Some(&carol), None, &[]).await.status.is_success());
    assert!(!ends(hers, checks).await, "still read");
    let mut settings = app.get("/api/live/settings", &admin).await.body;
    settings["denied_users"] = json!([carol_id]);
    assert!(app.put("/api/live/settings", &admin, settings).await.status.is_success());
    assert!(ends(hers, soon).await, "hers goes on");

    // A database that can't say ends nobody's.
    app.state.auth.forget_user(bob_id);
    app.state.db.read.close().await;
    assert!(!ends(web, checks).await, "the browser's goes on");
}

/// A player that stands still (paused, its network gone) isn't waited for
/// by the check of its sign-in: that would keep a database connection.
#[tokio::test]
async fn a_stream_nobody_reads_keeps_no_database_connection() {
    let (base, _) = provider().await;
    let app = TestApp::with_config(|config| config.event_recheck = Duration::from_millis(50)).await;
    let admin = app.setup_admin().await;
    let (bob, _) = app.user(&admin, "bob", json!({})).await;
    let url = format!("{base}/list.m3u");
    app.post("/api/live/sources", &admin, json!({"name": "P", "kind": "m3u", "url": url})).await;
    wait_until_read(&app, &admin).await;
    let one = app.get("/api/live/channels", &admin).await.body[0]["id"].as_i64().unwrap();
    let mut stream = Box::pin(first_bytes(open_stream(&app, &bob, one, "phone").await.1).await.1);
    // Read now and then, until the check is left with the database's answer unread.
    let read = &app.state.db.read;
    for _ in 0..10 {
        let _ = futures::poll!(stream.next());
        tokio::time::sleep(Duration::from_millis(100)).await;
        if read.num_idle() < read.size() as usize {
            break;
        }
    }
    // Waits for every connection to be given back.
    assert!(tokio::time::timeout(Duration::from_secs(5), read.close()).await.is_ok(), "a connection is kept");
    drop(stream);
}

async fn may_watch(app: &TestApp, token: &str) -> bool {
    app.get("/api/live/channels", token).await.status == StatusCode::OK
}

#[tokio::test]
async fn a_connection_in_use_is_taken_over_by_its_watcher_or_an_administrator() {
    let (base, _) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (bob, _) = app.user(&admin, "bob", json!({})).await;
    let url = format!("{base}/list.m3u");
    app.post("/api/live/sources", &admin, json!({"name": "P", "kind": "m3u", "url": url, "max_connections": 1})).await;
    wait_until_read(&app, &admin).await;
    let channels = app.get("/api/live/channels", &bob).await.body;
    let (one, two) = (channels[0]["id"].as_i64().unwrap(), channels[1]["id"].as_i64().unwrap());

    // Bob watches One; the administrator wants Two and may take One's connection.
    // (as a TV's own player, with a keyed address)
    let bobs = app
        .post(&format!("/api/live/channels/{one}/watch"), &bob, json!({"client_id": "tv", "keyed_urls": true}))
        .await
        .body;
    let refused = app.post(&format!("/api/live/channels/{two}/watch"), &admin, json!({"client_id": "pc"})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    let held = &refused.body["connections"][0];
    assert_eq!((held["channel_id"].as_i64(), held["can_take_over"].as_bool()), (Some(one), Some(true)), "{held}");
    assert_eq!(held["watchers"], json!(["bob"]), "named to administrators");

    // Bob's player hears at once who took it, both being in the home; it's
    // nobody else's to hear.
    let mut events = app.state.events.subscribe();
    let taken = app
        .post(&format!("/api/live/channels/{two}/watch"), &admin, json!({"client_id": "pc", "take_over": one}))
        .await;
    assert_eq!(taken.status, StatusCode::OK, "{:?}", taken.body);
    let session = bobs["session_id"].as_str().unwrap();
    let told = taken_over(&mut events);
    let said = "admin is watching Two HD now, on the connection this channel used.";
    assert_eq!(told, [json!({"type": "live_taken_over", "session_id": session, "channel_id": one, "message": said})]);

    // Bob may not take the administrator's back.
    let refused = app.post(&format!("/api/live/channels/{one}/watch"), &bob, json!({"client_id": "tv"})).await;
    let held = &refused.body["connections"][0];
    assert_eq!((held["can_take_over"].as_bool(), held["watchers"].clone()), (Some(false), json!([])), "{held}");
    let not_his =
        app.post(&format!("/api/live/channels/{one}/watch"), &bob, json!({"client_id": "tv", "take_over": two})).await;
    assert_eq!(not_his.status, StatusCode::FORBIDDEN);

    // His session says so from then on, at its keyed address too.
    let gone = app.get(&format!("/api/live/sessions/{session}/index.m3u8"), &bob).await;
    assert_eq!(gone.status, StatusCode::GONE);
    assert_eq!(gone.body["message"], said, "{:?}", gone.body);
    let keyed = bobs["url"].as_str().unwrap();
    assert!(keyed.starts_with("/api/live/media/"), "{keyed}");
    let gone = app.call(Method::GET, keyed, None, None, &[]).await;
    assert_eq!((gone.status, gone.body["message"].as_str()), (StatusCode::GONE, Some(said)), "{:?}", gone.body);

    // Someone outside the home learns neither who took it nor for what.
    let (carol, _) = app.user(&admin, "carol", json!({"home": false})).await;
    app.delete(&format!("/api/live/sessions/{}", taken.body["session_id"].as_str().unwrap()), &admin).await;
    let carols = app.post(&format!("/api/live/channels/{one}/watch"), &carol, json!({"client_id": "phone"})).await;
    assert_eq!(carols.status, StatusCode::OK, "{:?}", carols.body);
    let mut events = app.state.events.subscribe();
    let taken = app
        .post(&format!("/api/live/channels/{two}/watch"), &admin, json!({"client_id": "pc", "take_over": one}))
        .await;
    assert_eq!(taken.status, StatusCode::OK, "{:?}", taken.body);
    let told = taken_over(&mut events);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["message"], "Someone else needed this channel's connection to watch another channel.");

    // Joining the channel someone watches ends nobody.
    let mut events = app.state.events.subscribe();
    let joined = app.post(&format!("/api/live/channels/{two}/watch"), &carol, json!({"client_id": "phone"})).await;
    assert_eq!(joined.status, StatusCode::OK, "{:?}", joined.body);
    assert!(taken_over(&mut events).is_empty());
    let admins = taken.body["session_id"].as_str().unwrap();
    assert_ne!(app.get(&format!("/api/live/sessions/{admins}/index.m3u8"), &admin).await.status, StatusCode::GONE);
}

/// Who is in the home counts as the connection is taken over, not as its
/// watcher started: someone taken out of the home since isn't told who.
#[tokio::test]
async fn the_home_counts_as_the_connection_is_taken_over() {
    let (base, _) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (bob, _) = app.user(&admin, "bob", json!({})).await;
    let url = format!("{base}/list.m3u");
    app.post("/api/live/sources", &admin, json!({"name": "P", "kind": "m3u", "url": url, "max_connections": 1})).await;
    wait_until_read(&app, &admin).await;
    let channels = app.get("/api/live/channels", &bob).await.body;
    let (one, two) = (channels[0]["id"].as_i64().unwrap(), channels[1]["id"].as_i64().unwrap());
    let bobs = app.post(&format!("/api/live/channels/{one}/watch"), &bob, json!({"client_id": "tv"})).await;
    assert_eq!(bobs.status, StatusCode::OK, "{:?}", bobs.body);

    // Bob, in the home as he started, is taken out of it while he watches.
    sqlx::query("UPDATE users SET home = 0 WHERE username = 'bob'").execute(&app.state.db.write).await.unwrap();
    let mut events = app.state.events.subscribe();
    let taken = app
        .post(&format!("/api/live/channels/{two}/watch"), &admin, json!({"client_id": "pc", "take_over": one}))
        .await;
    assert_eq!(taken.status, StatusCode::OK, "{:?}", taken.body);
    let told = taken_over(&mut events);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["message"], "Someone else needed this channel's connection to watch another channel.");
}

/// The `live_taken_over` events sent so far, as their streams see them.
fn taken_over(events: &mut tokio::sync::broadcast::Receiver<pley::events::ServerEvent>) -> Vec<Value> {
    told(events, "live_taken_over")
}

/// The events of type `kind` sent so far.
fn told(events: &mut tokio::sync::broadcast::Receiver<pley::events::ServerEvent>, kind: &str) -> Vec<Value> {
    let mut told = Vec::new();
    while let Ok(event) = events.try_recv() {
        let json = serde_json::to_value(&event).unwrap();
        if json["type"] == kind {
            told.push(json);
        }
    }
    told
}

#[tokio::test]
async fn a_link_signed_in_by_the_cookie_takes_no_connection_over() {
    let (base, _) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (bob, _) = app.user(&admin, "bob", json!({})).await;
    let url = format!("{base}/list.m3u");
    app.post("/api/live/sources", &admin, json!({"name": "P", "kind": "m3u", "url": url, "max_connections": 1})).await;
    wait_until_read(&app, &admin).await;
    let channels = app.get("/api/live/channels", &bob).await.body;
    let (one, two) = (channels[0]["id"].as_i64().unwrap(), channels[1]["id"].as_i64().unwrap());
    let bobs = app.post(&format!("/api/live/channels/{one}/watch"), &bob, json!({"client_id": "tv"})).await;
    assert_eq!(bobs.status, StatusCode::OK);

    // Over plain HTTP, another site's link to Two's stream asking for One's
    // connection is a GET like any: with the administrator's cookie, it
    // takes nothing.
    let stream = format!("/api/live/channels/{two}/stream.ts?client_id=pc&take_over={one}");
    let req = Request::builder()
        .uri(&stream)
        .header(header::COOKIE, format!("{}={admin}", pley::auth::COOKIE_NAME))
        .body(Body::empty())
        .unwrap();
    let resp = app.api.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT, "Bob keeps the connection");
    drop(resp);
    // A player sending its token asks on purpose.
    let req = Request::builder()
        .uri(&stream)
        .header(header::AUTHORIZATION, format!("Bearer {admin}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.api.clone().oneshot(req).await.unwrap().status(), StatusCode::OK);
}

#[tokio::test]
async fn a_source_can_list_its_groups_a_to_z() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    // A provider that gives its groups in no order.
    let playlist = ["US Sports", "Canada News", "US News", "Canada Sports"]
        .iter()
        .enumerate()
        .map(|(i, group)| {
            format!("#EXTINF:-1 tvg-chno=\"{i}\" group-title=\"{group}\",Channel {i}\n{base}/live/{i}.ts\n")
        })
        .fold(String::from("#EXTM3U\n"), |list, entry| list + &entry);
    let provider = Router::new().route("/list.m3u", get(move || async move { playlist }));
    tokio::spawn(async move { axum::serve(listener, provider).await.unwrap() });
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (bob, _) = app.user(&admin, "bob", json!({})).await;
    let input = json!({"name": "P", "kind": "m3u", "url": format!("{base}/list.m3u"), "max_connections": 0});
    let added = app.post("/api/live/sources", &admin, input.clone()).await;
    assert_eq!(added.body["sort_groups"], false, "the provider's order unless asked");
    let id = added.body["id"].as_i64().unwrap();
    // Its channels read: it has no guide to wait for.
    for _ in 0..100 {
        let source = &app.get("/api/live/sources", &admin).await.body[0];
        if source["channels_at"].is_i64() && source["refreshing"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let groups = |list: &Value| -> Vec<String> {
        list.as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(
        groups(&app.get("/api/live/groups", &bob).await.body["groups"]),
        ["US Sports", "Canada News", "US News", "Canada Sports"]
    );

    let mut sorted = input;
    sorted["sort_groups"] = json!(true);
    let saved = app.put(&format!("/api/live/sources/{id}"), &admin, sorted).await;
    assert_eq!((saved.status, &saved.body["sort_groups"]), (StatusCode::OK, &json!(true)), "{:?}", saved.body);
    let a_to_z = ["Canada News", "Canada Sports", "US News", "US Sports"];
    assert_eq!(groups(&app.get("/api/live/groups", &bob).await.body["groups"]), a_to_z, "at once, for everyone");
    assert_eq!(groups(&app.get("/api/live/lineup/groups", &admin).await.body), a_to_z, "the lineup's too");
}

#[tokio::test]
async fn channels_that_dont_play_and_divider_rows_are_left_out() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let playlist = format!(
        "#EXTM3U\n#EXTINF:-1 tvg-chno=\"1\" group-title=\"UK| News\",##### UK NEWS #####\n{base}/live/0.ts\n\
         #EXTINF:-1 tvg-chno=\"2\" group-title=\"UK| News\",Plays\n{base}/live/2.ts\n\
         #EXTINF:-1 tvg-chno=\"3\" group-title=\"UK| News\",Gone\n{base}/gone.ts\n"
    );
    let provider = Router::new().route("/list.m3u", get(move || async move { playlist })).route(
        "/live/{n}",
        get(|| async {
            let packets =
                futures::stream::repeat_with(|| Ok::<_, std::io::Error>(bytes::Bytes::from(vec![0x47u8; 188 * 10])));
            ([(header::CONTENT_TYPE, "video/mp2t")], Body::from_stream(packets.take(1000)))
        }),
    );
    tokio::spawn(async move { axum::serve(listener, provider).await.unwrap() });
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let url = format!("{base}/list.m3u");
    app.post("/api/live/sources", &admin, json!({"name": "P", "kind": "m3u", "url": url, "max_connections": 0})).await;
    for _ in 0..100 {
        let source = &app.get("/api/live/sources", &admin).await.body[0];
        if source["channels_at"].is_i64() && source["refreshing"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let names = |list: &Value| -> Vec<String> {
        list.as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_owned()).collect()
    };

    assert_eq!(
        names(&app.get("/api/live/channels", &admin).await.body),
        ["Plays", "Gone"],
        "the divider row isn't a channel"
    );
    let gone = app.get("/api/live/channels", &admin).await.body[1]["id"].as_i64().unwrap();
    let watched = app.post(&format!("/api/live/channels/{gone}/watch"), &admin, json!({"client_id": "tv"})).await;
    assert_eq!(watched.status, StatusCode::OK, "{:?}", watched.body);
    // The provider answers 404 however often it is asked: the channel goes.
    let mut left = Vec::new();
    for _ in 0..60 {
        left = names(&app.get("/api/live/channels", &admin).await.body);
        if left.len() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert_eq!(left, ["Plays"]);
    assert_eq!(app.get("/api/live", &admin).await.body["channels"], 1);
    let lineup = app.get("/api/live/lineup", &admin).await.body;
    let offline: Vec<(String, bool)> = lineup
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap().to_owned(), c["offline"] == true))
        .collect();
    assert!(
        offline.contains(&("Gone".to_owned(), true)) && offline.contains(&("Plays".to_owned(), false)),
        "{offline:?}"
    );
    assert_eq!(app.get("/api/live/lineup/groups", &admin).await.body[0]["offline"], 2);

    // Shown again when the administrators want to see them all.
    let mut settings = app.get("/api/live/settings", &admin).await.body;
    settings["hide_offline"] = json!(false);
    app.put("/api/live/settings", &admin, settings).await;
    assert_eq!(app.get("/api/live/channels", &admin).await.body.as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn sources_are_tested_and_their_errors_said() {
    let (base, _) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let test = app
        .post("/api/live/sources/test", &admin, json!({"name": "P", "kind": "m3u", "url": format!("{base}/list.m3u")}))
        .await;
    assert_eq!(test.status, StatusCode::OK, "{:?}", test.body);
    assert_eq!((test.body["channels"].as_i64(), test.body["groups"].as_i64()), (Some(3), Some(2)));
    assert_eq!(test.body["guide_url"], format!("{base}/guide.xml.gz"));
    let missing = app
        .post(
            "/api/live/sources/test",
            &admin,
            json!({"name": "P", "kind": "m3u", "url": format!("{base}/nothing.m3u")}),
        )
        .await;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST);
    assert!(missing.body["message"].as_str().unwrap().contains("404"), "{:?}", missing.body);
    let bad = app.post("/api/live/sources", &admin, json!({"name": "P", "kind": "m3u", "url": "ftp://x"})).await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let xtream = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "X", "kind": "xtream", "url": format!("{base}/"), "username": "", "password": "p"}),
        )
        .await;
    assert_eq!(xtream.status, StatusCode::BAD_REQUEST, "an Xtream account needs its user name");
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Broken", "kind": "m3u", "url": format!("{base}/nothing.m3u")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED);
    let mut error = Value::Null;
    for _ in 0..50 {
        error = app.get("/api/live/sources", &admin).await.body[0]["channels_error"].clone();
        if error.is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(error.as_str().is_some_and(|e| e.contains("404")), "{error}");
    let id = added.body["id"].as_i64().unwrap();
    assert_eq!(app.delete(&format!("/api/live/sources/{id}"), &admin).await.status, StatusCode::NO_CONTENT);
    assert!(app.get("/api/live/sources", &admin).await.body.as_array().unwrap().is_empty());
}

/// A TV's own player can't send the token: `keyed_urls` gives it an address
/// whose key opens that watching session's files, and nothing else.
#[tokio::test]
async fn keyed_addresses_open_their_session_alone() {
    let (base, _) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (_, bob) = app.user(&admin, "bob", json!({})).await;
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u"), "max_connections": 2}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    wait_until_read(&app, &admin).await;
    let one = app.get("/api/live/channels", &admin).await.body[0]["id"].as_i64().unwrap();

    let (tv, _) = app.app_token(bob, "library play").await;
    let watch = format!("/api/live/channels/{one}/watch");
    let watching = app.app_call(Method::POST, &watch, &tv, Some(json!({"client_id": "tv", "keyed_urls": true}))).await;
    assert_eq!(watching.status, StatusCode::OK, "{:?}", watching.body);
    let url = watching.body["url"].as_str().unwrap().to_owned();
    let session = watching.body["session_id"].as_str().unwrap().to_owned();
    assert!(url.starts_with("/api/live/media/pley_mk_") && url.ends_with("/index.m3u8"), "{url}");
    assert!(!url.contains(&session), "the address carries the key, not the session");

    // Without a token, the key opens the session's segments (none made yet: no transcoder here).
    let segment = url.replace("index.m3u8", "s0.ts");
    let keyed = app.call(Method::GET, &segment, None, None, &[]).await;
    assert_eq!(keyed.status, StatusCode::NOT_FOUND, "{:?}", keyed.body);
    assert_eq!(keyed.body["message"], "the channel is starting again");
    // Another key opens nothing, and the key is no token.
    let wrong = app.call(Method::GET, "/api/live/media/pley_mk_wrong/s0.ts", None, None, &[]).await;
    assert_eq!(wrong.status, StatusCode::GONE);
    let key = url.trim_start_matches("/api/live/media/").split('/').next().unwrap().to_owned();
    assert_eq!(app.get("/api/live/channels", &key).await.status, StatusCode::UNAUTHORIZED);

    // Asked for without keyed_urls, the address needs the token.
    let plain = app.post(&watch, &admin, json!({"client_id": "web"})).await;
    assert!(plain.body["url"].as_str().unwrap().starts_with("/api/live/sessions/"), "{:?}", plain.body);

    // Leaving ends the key.
    let left = app.app_call(Method::DELETE, &format!("/api/live/sessions/{session}"), &tv, None).await;
    assert_eq!(left.status, StatusCode::NO_CONTENT);
    assert_eq!(app.call(Method::GET, &segment, None, None, &[]).await.status, StatusCode::GONE);
}

/// Two accounts with the same channels and one connection each, both set to
/// share: a channel whose own account is busy plays on the other's copy, and
/// whoever asks for that channel next joins the copy instead of taking a
/// third. The viewer is the channel's they asked for, to their apps and
/// remotes, though the copy is hidden.
#[tokio::test]
async fn a_channel_plays_on_another_source_with_a_connection_free() {
    let (base, provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (bob, _) = app.user(&admin, "bob", json!({})).await;
    let (carol, _) = app.user(&admin, "carol", json!({})).await;
    let url = format!("{base}/list.m3u");
    // Its guide named, so that changing the setting reads nothing again.
    let guide = format!("{base}/guide.xml.gz");
    let source = |name: &str, failover: bool| {
        json!({
            "name": name, "kind": "m3u", "url": url, "guide_url": guide, "max_connections": 1, "failover": failover
        })
    };
    let mut ids = Vec::new();
    for name in ["A", "B"] {
        let made = app.post("/api/live/sources", &admin, source(name, false)).await;
        assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
        assert_eq!(made.body["failover"], false, "only when asked");
        ids.push(made.body["id"].as_i64().unwrap());
    }
    for _ in 0..100 {
        let sources = app.get("/api/live/sources", &admin).await.body;
        let read = |s: &Value| s["guide_at"].is_i64() && !s["refreshing"].as_bool().unwrap_or(true);
        if sources.as_array().unwrap().iter().all(read) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let channels = app.get("/api/live/channels", &admin).await.body;
    let on = |name: &str, source: i64| {
        channels.as_array().unwrap().iter().find(|c| c["name"] == name && c["source_id"] == source).unwrap()["id"]
            .as_i64()
            .unwrap()
    };
    let (one, ten, ones_copy, twos_copy) =
        (on("One", ids[0]), on("Ten", ids[0]), on("One", ids[1]), on("Two HD", ids[1]));
    // B's copies are hidden: each channel is listed once.
    let hidden = app.patch("/api/live/lineup", &admin, json!({"ids": [ones_copy], "hidden": true})).await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT);

    // The administrator takes A's one connection with Ten.
    let (status, body) = open_stream(&app, &admin, ten, "pc").await;
    assert_eq!(status, StatusCode::OK);
    let (_, _ten_reader) = first_bytes(body).await;

    // Unless both sources share, A is full.
    let refused = app.post(&format!("/api/live/channels/{one}/watch"), &bob, json!({"client_id": "tv"})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{:?}", refused.body);
    let shared = app.put(&format!("/api/live/sources/{}", ids[0]), &admin, source("A", true)).await;
    assert_eq!((shared.status, &shared.body["failover"]), (StatusCode::OK, &json!(true)), "{:?}", shared.body);
    let refused = app.post(&format!("/api/live/channels/{one}/watch"), &bob, json!({"client_id": "tv"})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "B doesn't share yet");
    assert_eq!(provider.opened.load(Ordering::SeqCst), 1);
    let shared = app.put(&format!("/api/live/sources/{}", ids[1]), &admin, source("B", true)).await;
    assert_eq!(shared.status, StatusCode::OK, "{:?}", shared.body);

    // Bob asks for One on A: it plays, on B's connection.
    let (status, body) = open_stream(&app, &bob, one, "tv").await;
    assert_eq!(status, StatusCode::OK, "A is busy, but B has One too");
    let (first, _bobs_reader) = first_bytes(body).await;
    assert_eq!(first[4], 1, "One's packets");
    assert_eq!(provider.open.load(Ordering::SeqCst), 2, "one connection on each account");
    // His remotes see him watching One, though B's copy is hidden.
    let sessions = app.get("/api/sessions", &bob).await.body;
    let watching: Vec<&Value> = sessions.as_array().unwrap().iter().map(|s| &s["channel"]["id"]).collect();
    assert_eq!(watching, [&json!(one)], "{sessions}");

    // Carol asks for One on A too: she joins B's tuner.
    let (status, body) = open_stream(&app, &carol, one, "phone").await;
    assert_eq!(status, StatusCode::OK);
    let (first, _carols_reader) = first_bytes(body).await;
    assert_eq!(first[4], 1);
    assert_eq!(provider.opened.load(Ordering::SeqCst), 2, "no third connection");

    // Hiding the copy, as it is, ends nobody watching One on it.
    let hidden = app.patch("/api/live/lineup", &admin, json!({"ids": [ones_copy], "hidden": true})).await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT);
    let sessions = app.get("/api/sessions", &bob).await.body;
    assert_eq!(sessions.as_array().map(Vec::len), Some(1), "{sessions}");

    // The administrator takes B's connection for Two: Bob's and Carol's
    // players hear it about the channel they asked for.
    let mut events = app.state.events.subscribe();
    let taken = app
        .post(
            &format!("/api/live/channels/{twos_copy}/watch"),
            &admin,
            json!({"client_id": "pc2", "take_over": ones_copy}),
        )
        .await;
    assert_eq!(taken.status, StatusCode::OK, "{:?}", taken.body);
    let told = taken_over(&mut events);
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told.iter().all(|t| t["channel_id"] == one), "{told:?}");

    // B's connection free again, Bob watches One on it; hiding One ends him.
    let left = app.delete(&format!("/api/live/sessions/{}", taken.body["session_id"].as_str().unwrap()), &admin).await;
    assert_eq!(left.status, StatusCode::NO_CONTENT);
    let watching = app.post(&format!("/api/live/channels/{one}/watch"), &bob, json!({"client_id": "tv2"})).await;
    assert_eq!(watching.status, StatusCode::OK, "{:?}", watching.body);
    assert_eq!(app.get("/api/sessions", &bob).await.body[0]["channel"]["id"], one);
    let hidden = app.patch("/api/live/lineup", &admin, json!({"ids": [one], "hidden": true})).await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT);
    let playlist = format!("/api/live/sessions/{}/index.m3u8", watching.body["session_id"].as_str().unwrap());
    assert_eq!(app.get(&playlist, &bob).await.status, StatusCode::GONE);
}

/// A source whose own guide can't be read still reads its channels' own
/// guides, and keeps the programs it had.
#[tokio::test]
async fn a_source_whose_guide_fails_still_reads_its_channels_own() {
    let (base, _provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let input =
        |guide: &str| json!({"name": "P", "kind": "m3u", "url": format!("{base}/list.m3u"), "guide_url": guide});
    let added = app.post("/api/live/sources", &admin, input("")).await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let source_id = added.body["id"].as_i64().unwrap();
    wait_until_read(&app, &admin).await;
    let channels = app.get("/api/live/channels", &admin).await.body;
    let id_of =
        |name: &str| channels.as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["id"].as_i64().unwrap();
    let (one, ten) = (id_of("One"), id_of("Ten"));
    assert_eq!(on_now(&app, &admin, one).await["title"], "The News");

    // Its guide goes away.
    let changed =
        app.put(&format!("/api/live/sources/{source_id}"), &admin, input(&format!("{base}/own/gone.xml"))).await;
    assert_eq!(changed.status, StatusCode::OK, "{:?}", changed.body);
    let failed = |s: &Value| s["guide_error"].as_str().is_some_and(|e| e.contains("404"));
    for _ in 0..100 {
        if failed(&app.get("/api/live/sources", &admin).await.body[0]) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(failed(&app.get("/api/live/sources", &admin).await.body[0]));

    // A channel given a guide of its own has it all the same.
    let set =
        app.patch("/api/live/lineup", &admin, json!({"ids": [ten], "guide_id": format!("{base}/own/one.xml")})).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT);
    assert_eq!(on_now(&app, &admin, ten).await["title"], "Ten's Own Show");
    assert_eq!(on_now(&app, &admin, one).await["title"], "The News", "the programs it had stay");
    let source = app.get("/api/live/sources", &admin).await.body[0].clone();
    assert!(failed(&source), "{source}");
}

/// A guide that ends before its `</tv>`, or lists channels and no programs,
/// says so in its source, and the programs it had stay: either would
/// otherwise leave all but a few channels without a guide, as a good read.
#[tokio::test]
async fn a_guide_that_ends_early_keeps_the_programs_it_had() {
    let (base, _provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let input =
        |guide: &str| json!({"name": "P", "kind": "m3u", "url": format!("{base}/list.m3u"), "guide_url": guide});
    let added = app.post("/api/live/sources", &admin, input("")).await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let source_id = added.body["id"].as_i64().unwrap();
    let read = wait_until_read(&app, &admin).await;
    let channels = app.get("/api/live/channels", &admin).await.body;
    let one = channels.as_array().unwrap().iter().find(|c| c["name"] == "One").unwrap()["id"].as_i64().unwrap();
    assert_eq!(on_now(&app, &admin, one).await["title"], "The News");

    for (guide, said) in [
        ("cut.xml", "the guide broke off before its end (channels: 2, programs: 1)"),
        ("empty.xml", "the guide lists no programs"),
        ("refused.xml", "the guide isn't XMLTV"),
    ] {
        let changed =
            app.put(&format!("/api/live/sources/{source_id}"), &admin, input(&format!("{base}/own/{guide}"))).await;
        assert_eq!(changed.status, StatusCode::OK, "{:?}", changed.body);
        let mut source = Value::Null;
        for _ in 0..100 {
            source = app.get("/api/live/sources", &admin).await.body[0].clone();
            if source["guide_error"] == said {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(source["guide_error"], said, "{source}");
        assert_eq!(source["guide_at"], read["guide_at"], "a guide that failed isn't a read: {source}");
        assert_eq!(on_now(&app, &admin, one).await["title"], "The News", "{guide}: the programs it had stay");
    }
}

/// A provider with no guide lists its channels and no programs: read as it
/// is, though a channel of it has a guide of its own with programs.
#[tokio::test]
async fn a_guide_of_channels_alone_is_read_beside_a_channels_own_guide() {
    let (base, _provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let input = json!({
        "name": "P", "kind": "m3u", "url": format!("{base}/list.m3u"), "guide_url": format!("{base}/own/empty.xml")
    });
    let added = app.post("/api/live/sources", &admin, input).await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let source_id = added.body["id"].as_i64().unwrap();
    let read = wait_until_read(&app, &admin).await;
    assert_eq!(read["guide_error"], Value::Null, "{read}");
    let channels = app.get("/api/live/channels", &admin).await.body;
    let ten = channels.as_array().unwrap().iter().find(|c| c["name"] == "Ten").unwrap()["id"].as_i64().unwrap();
    let set =
        app.patch("/api/live/lineup", &admin, json!({"ids": [ten], "guide_id": format!("{base}/own/one.xml")})).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT);
    assert_eq!(on_now(&app, &admin, ten).await["title"], "Ten's Own Show");

    // Read again, a second on, as a read's time is in seconds: the channel's
    // own programs aren't the source's guide's to lose.
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    let refresh = app.post(&format!("/api/live/sources/{source_id}/refresh"), &admin, json!({})).await;
    assert_eq!(refresh.status, StatusCode::ACCEPTED);
    let mut source = Value::Null;
    for _ in 0..100 {
        source = app.get("/api/live/sources", &admin).await.body[0].clone();
        if source["guide_at"] != read["guide_at"] && source["refreshing"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_ne!(source["guide_at"], read["guide_at"], "read again: {source}");
    assert_eq!(source["guide_error"], Value::Null, "{source}");
    assert_eq!(on_now(&app, &admin, ten).await["title"], "Ten's Own Show");
}

/// A gzipped guide whose answer stops short is told as one that broke off,
/// and the programs it had stay. A guide that is whole and stale is a read:
/// the error goes, and its channels have nothing on.
#[tokio::test]
async fn a_gzipped_guide_cut_short_keeps_the_programs_it_had() {
    let (base, _provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let input =
        |guide: &str| json!({"name": "P", "kind": "m3u", "url": format!("{base}/list.m3u"), "guide_url": guide});
    let added = app.post("/api/live/sources", &admin, input("")).await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let source_id = added.body["id"].as_i64().unwrap();
    let read = wait_until_read(&app, &admin).await;
    assert_eq!((&read["guide_error"], &read["guided_count"]), (&Value::Null, &json!(2)), "{read}");
    let channels = app.get("/api/live/channels", &admin).await.body;
    let one = channels.as_array().unwrap().iter().find(|c| c["name"] == "One").unwrap()["id"].as_i64().unwrap();
    assert_eq!(on_now(&app, &admin, one).await["title"], "The News");

    let cut =
        app.put(&format!("/api/live/sources/{source_id}"), &admin, input(&format!("{base}/own/cut.xml.gz"))).await;
    assert_eq!(cut.status, StatusCode::OK, "{:?}", cut.body);
    let mut source = Value::Null;
    for _ in 0..100 {
        source = app.get("/api/live/sources", &admin).await.body[0].clone();
        if source["guide_error"].is_string() && source["refreshing"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let said = source["guide_error"].as_str().unwrap_or_default();
    assert!(said.starts_with("the guide broke off before its end"), "{source}");
    assert_eq!(source["guide_at"], read["guide_at"], "a guide that failed isn't a read: {source}");
    assert_eq!(source["guided_count"], 2, "its channels are in the guide as they were: {source}");
    assert_eq!(on_now(&app, &admin, one).await["title"], "The News", "the programs it had stay");

    let stale =
        app.put(&format!("/api/live/sources/{source_id}"), &admin, input(&format!("{base}/own/stale.xml"))).await;
    assert_eq!(stale.status, StatusCode::OK, "{:?}", stale.body);
    for _ in 0..100 {
        source = app.get("/api/live/sources", &admin).await.body[0].clone();
        if source["guide_error"].is_null() && source["guided_count"] == 0 && source["refreshing"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!((&source["guide_error"], &source["guided_count"]), (&Value::Null, &json!(0)), "{source}");
    assert!(app.get(&format!("/api/live/channels/{one}"), &admin).await.body["now"].is_null());
}

/// A channel whose guide id has no program with a title takes the guide
/// channel named as it is, wherever the guide lists it, and not the feed an
/// hour later.
#[tokio::test]
async fn a_channel_whose_guide_id_has_nothing_on_takes_the_guide_channel_of_its_name() {
    let (base, _provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let input = json!({
        "name": "P", "kind": "m3u", "url": format!("{base}/list.m3u"), "guide_url": format!("{base}/own/named.xml")
    });
    let added = app.post("/api/live/sources", &admin, input).await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let read = wait_until_read(&app, &admin).await;
    assert_eq!(read["guide_error"], Value::Null, "{read}");
    let lineup = app.get("/api/live/lineup", &admin).await.body;
    let one = lineup.as_array().unwrap().iter().find(|c| c["name"] == "One").unwrap().clone();
    assert_eq!(
        (&one["source_guide_id"], &one["matched_guide_id"], &one["has_guide"]),
        (&json!("one.test"), &json!("one.other"), &json!(true)),
        "{one}"
    );
    assert_eq!(on_now(&app, &admin, one["id"].as_i64().unwrap()).await["title"], "Under Another Id");
    assert_eq!(read["guided_count"], 1, "{read}");
}

/// A guide whose download breaks off leaves no part of it behind.
#[tokio::test]
async fn a_guide_that_breaks_off_leaves_nothing_behind() {
    let (base, _provider) = provider().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let added = app
        .post("/api/live/sources", &admin, json!({"name": "P", "kind": "m3u", "url": format!("{base}/list.m3u")}))
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    wait_until_read(&app, &admin).await;
    let channels = app.get("/api/live/channels", &admin).await.body;
    let ten = channels.as_array().unwrap().iter().find(|c| c["name"] == "Ten").unwrap()["id"].as_i64().unwrap();
    let set = app
        .patch("/api/live/lineup", &admin, json!({"ids": [ten], "guide_id": format!("{base}/own/broken.xml")}))
        .await;
    assert_eq!(set.status, StatusCode::NO_CONTENT);
    let mut error = Value::Null;
    for _ in 0..100 {
        error = app.get("/api/live/sources", &admin).await.body[0]["guide_error"].clone();
        if error.is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // It broke off in its body, after its file was begun.
    assert!(error.as_str().is_some_and(|e| e.starts_with("Ten: ") && e.contains("body")), "{error}");
    let downloads = app.state.config.cache_dir().join("live").join("downloads");
    let left: Vec<_> = std::fs::read_dir(&downloads).unwrap().flatten().map(|e| e.path()).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A stand-in transcoder that makes live channels: what it was asked to
/// make, and whether a playlist was asked for. Its channels are HEVC, which
/// it would transcode.
#[derive(Clone, Default)]
struct LiveMaker {
    created: Arc<parking_lot::Mutex<Vec<Value>>>,
    playlists: Arc<AtomicUsize>,
    /// Its channels fail as one with no transcode slot free does.
    busy: Arc<AtomicBool>,
    /// The jobs that fail so, by id, while the others are made.
    failing: Arc<parking_lot::Mutex<Vec<String>>>,
    /// The jobs it no longer knows, as after a restart.
    gone: Arc<parking_lot::Mutex<Vec<String>>>,
}

impl LiveMaker {
    fn fails(&self, id: &str) -> bool {
        self.busy.load(Ordering::SeqCst) || self.failing.lock().iter().any(|f| f == id)
    }
}

async fn live_maker() -> (String, LiveMaker) {
    use axum::Json;
    use axum::routing::{post, put};
    use pley_transcoder_api::{Capabilities, LiveCreated, LivePlan, LiveState, LiveStatus, TranscoderInfo};

    let maker = LiveMaker::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
        .route(
            "/v1/info",
            get(|| async {
                Json(TranscoderInfo {
                    name: "pley-transcoder".into(),
                    api_version: pley_transcoder_api::API_VERSION,
                    capabilities: Capabilities { ffmpeg_available: true, live: true, ..Default::default() },
                    ..Default::default()
                })
            }),
        )
        .route(
            "/v1/live",
            post(|State(maker): State<LiveMaker>, Json(req): Json<Value>| async move {
                let mut created = maker.created.lock();
                created.push(req);
                (StatusCode::CREATED, Json(LiveCreated { id: format!("live{}", created.len()) }))
            }),
        )
        .route(
            "/v1/live/{id}/input",
            put(|body: Body| async move {
                let mut input = body.into_data_stream();
                while let Some(Ok(_)) = input.next().await {}
                StatusCode::NO_CONTENT
            }),
        )
        .route(
            "/v1/live/{id}",
            get(|State(maker): State<LiveMaker>, Path(id): Path<String>| async move {
                let busy = maker.fails(&id);
                // Made at most as tall as it was asked (`live<n>`: the n-th made).
                let n = id.strip_prefix("live").and_then(|n| n.parse::<usize>().ok()).unwrap_or(1);
                let asked = maker.created.lock().get(n - 1).and_then(|job| job["max_height"].as_i64());
                // No hardware session is free by the time it is made.
                let made = maker.playlists.load(Ordering::SeqCst) > 0;
                Json(LiveStatus {
                    id,
                    state: if busy { LiveState::Failed } else { LiveState::Waiting },
                    error: busy.then(|| "every transcode slot is taken".to_owned()),
                    plan: Some(LivePlan {
                        video_codec: Some("hevc".into()),
                        width: Some(3840),
                        height: Some(2160),
                        frame_rate: Some(50.0),
                        bit_depth: Some(10),
                        audio_codec: Some("eac3".into()),
                        audio_channels: Some(6),
                        video: if made { "libx264" } else { "h264_nvenc" }.into(),
                        audio: "aac".into(),
                        out_height: Some(asked.map_or(2160, |lines| lines.min(2160))),
                        video_kbps: Some(20000),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
            }),
        )
        .route(
            "/v1/live/{id}/{file}",
            get(|State(maker): State<LiveMaker>, Path((id, _)): Path<(String, String)>| async move {
                maker.playlists.fetch_add(1, Ordering::SeqCst);
                if maker.gone.lock().contains(&id) {
                    let why = json!({"code": "job_not_found", "message": "no such job"});
                    return (StatusCode::NOT_FOUND, Json(why)).into_response();
                }
                if maker.fails(&id) {
                    let why = json!({"code": "busy", "message": "every transcode slot is taken"});
                    return (StatusCode::SERVICE_UNAVAILABLE, Json(why)).into_response();
                }
                "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:1.0,\ns0.ts\n".into_response()
            }),
        )
        .with_state(maker.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, maker)
}

/// A channel's plan says what it is, and that players may play it as the
/// provider sends it, with the provider's bitrate for their details. The
/// transcoder is asked for a channel made on demand: one every player reads
/// from `stream.ts` takes no transcode. Asked again, the plan is the one
/// known, with no job of its own.
#[tokio::test]
async fn a_channel_plays_as_the_provider_sends_it_with_no_transcode_until_hls_is_asked() {
    let (base, _) = provider().await;
    let (maker_url, maker) = live_maker().await;
    let app = TestApp::with_config(|c| c.transcoder_url = Some(maker_url)).await;
    app.state.transcoder.start();
    assert!(app.state.transcoder.wait_ready(Duration::from_secs(10)).await, "the stand-in answers /v1/info");
    let admin = app.setup_admin().await;
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    wait_until_read(&app, &admin).await;
    let one = app.get("/api/live/channels", &admin).await.body[0]["id"].as_i64().unwrap();

    let watching = app.post(&format!("/api/live/channels/{one}/watch"), &admin, json!({"client_id": "tv"})).await;
    assert_eq!(watching.status, StatusCode::OK, "{:?}", watching.body);
    let session = watching.body["session_id"].as_str().unwrap().to_owned();
    let (status, body) = open_stream(&app, &admin, one, "tv-stream").await;
    assert_eq!(status, StatusCode::OK);
    let (_, _reading) = first_bytes(body).await;

    let plan = app.get(&format!("/api/live/sessions/{session}/plan"), &admin).await;
    assert_eq!(plan.status, StatusCode::OK, "{:?}", plan.body);
    assert_eq!(plan.body["video_codec"], "hevc");
    assert_eq!(plan.body["bit_depth"], 10);
    assert_eq!(plan.body["video_kbps"], 20000);
    assert_eq!(plan.body["deinterlace"], true, "the server's setting, on by default");
    assert!(plan.body["kbps"].is_u64(), "{:?}", plan.body);
    let created = maker.created.lock().clone();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0]["on_demand"], true, "made only once a player asks for its playlist");
    assert_eq!(maker.playlists.load(Ordering::SeqCst), 0);
    // Administrators see what it is, and that nothing transcodes it.
    let tuner = &app.get("/api/live/tuners", &admin).await.body[0];
    assert_eq!((tuner["plan"]["video_codec"].as_str(), tuner["transcoding"].as_bool()), (Some("hevc"), Some(false)));
    assert_eq!(tuner["plan"]["video"], "h264_nvenc");

    // Asked again (a player's details): the plan known, no other job.
    let mut settings = app.get("/api/live/settings", &admin).await.body;
    settings["deinterlace"] = json!(false);
    assert_eq!(app.put("/api/live/settings", &admin, settings).await.status, StatusCode::OK);
    let again = app.get(&format!("/api/live/sessions/{session}/plan"), &admin).await;
    assert_eq!(again.body["video_codec"], "hevc");
    assert_eq!(again.body["deinterlace"], false, "the setting as it is now");
    assert_eq!(maker.created.lock().len(), 1);

    // A player that can't play it reads the transcode's playlist, which starts it.
    let playlist = app.get(&format!("/api/live/sessions/{session}/index.m3u8"), &admin).await;
    assert_eq!(playlist.status, StatusCode::OK, "{:?}", playlist.body);
    assert_eq!(maker.playlists.load(Ordering::SeqCst), 1);
    assert_eq!(maker.created.lock().len(), 1);
    let tuner = &app.get("/api/live/tuners", &admin).await.body[0];
    assert_eq!(tuner["transcoding"], true);
    assert_eq!(tuner["plan"]["video"], "libx264", "what makes it, now that it is made");
}

/// A channel whose transcode can't be made (no slot free) tells an HLS
/// player why at once, while a player reading the provider's stream keeps
/// the channel, and isn't made again straight away.
#[tokio::test]
async fn an_hls_player_is_told_why_the_transcode_cant_be_made() {
    let (base, _) = provider().await;
    let (maker_url, maker) = live_maker().await;
    let app = TestApp::with_config(|c| c.transcoder_url = Some(maker_url)).await;
    app.state.transcoder.start();
    assert!(app.state.transcoder.wait_ready(Duration::from_secs(10)).await, "the stand-in answers /v1/info");
    let admin = app.setup_admin().await;
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    wait_until_read(&app, &admin).await;
    let one = app.get("/api/live/channels", &admin).await.body[0]["id"].as_i64().unwrap();
    let watching = app.post(&format!("/api/live/channels/{one}/watch"), &admin, json!({"client_id": "tv"})).await;
    let session = watching.body["session_id"].as_str().unwrap().to_owned();
    let (status, body) = open_stream(&app, &admin, one, "tv-stream").await;
    assert_eq!(status, StatusCode::OK);
    let (_, _reading) = first_bytes(body).await;
    assert_eq!(app.get(&format!("/api/live/sessions/{session}/plan"), &admin).await.status, StatusCode::OK);

    maker.busy.store(true, Ordering::SeqCst);
    let refused = app.get(&format!("/api/live/sessions/{session}/index.m3u8"), &admin).await;
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE, "{:?}", refused.body);
    let said = refused.body["message"].as_str().unwrap_or_default().to_owned();
    assert!(said.contains("every transcode slot is taken"), "{said}");
    // Asked again soon: the same answer, and no new job.
    let jobs = maker.created.lock().len();
    let again = app.get(&format!("/api/live/sessions/{session}/index.m3u8"), &admin).await;
    assert_eq!(again.status, StatusCode::SERVICE_UNAVAILABLE, "{:?}", again.body);
    assert_eq!(maker.created.lock().len(), jobs);
}

/// A player that can't show the picture as big as it is made (a browser and
/// 4K H.264) asks for a smaller one: it gets it once, from a job of its own,
/// while the channel's other players keep the channel's job.
#[tokio::test]
async fn a_player_asks_for_a_smaller_picture_once() {
    let (base, _) = provider().await;
    let (maker_url, maker) = live_maker().await;
    let app = TestApp::with_config(|c| c.transcoder_url = Some(maker_url)).await;
    app.state.transcoder.start();
    assert!(app.state.transcoder.wait_ready(Duration::from_secs(10)).await, "the stand-in answers /v1/info");
    let admin = app.setup_admin().await;
    let (bob, _) = app.user(&admin, "bob", json!({})).await;
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    wait_until_read(&app, &admin).await;
    let one = app.get("/api/live/channels", &admin).await.body[0]["id"].as_i64().unwrap();
    let watch = format!("/api/live/channels/{one}/watch");
    let web = app.post(&watch, &admin, json!({"client_id": "web"})).await.body["session_id"].clone();
    let tv = app.post(&watch, &admin, json!({"client_id": "tv"})).await.body["session_id"].clone();
    let (web, tv) = (web.as_str().unwrap(), tv.as_str().unwrap());
    let (status, body) = open_stream(&app, &admin, one, "tv-stream").await;
    assert_eq!(status, StatusCode::OK);
    let (_, _reading) = first_bytes(body).await;
    let smaller = format!("/api/live/sessions/{web}/smaller");

    // Not known yet to be taller than 1080 lines: nothing smaller to give.
    assert_eq!(app.post(&smaller, &admin, json!({})).await.body, json!({"smaller": false}));
    let plan = app.get(&format!("/api/live/sessions/{web}/plan"), &admin).await;
    assert_eq!(plan.body["height"], 2160, "{:?}", plan.body);

    // Someone else's session isn't theirs to change.
    assert_eq!(app.post(&smaller, &bob, json!({})).await.status, StatusCode::GONE);
    let asked = app.post(&smaller, &admin, json!({})).await;
    assert_eq!(asked.status, StatusCode::OK, "{:?}", asked.body);
    assert_eq!(asked.body, json!({"smaller": true}));
    // Smaller already: nothing smaller to give.
    assert_eq!(app.post(&smaller, &admin, json!({})).await.body, json!({"smaller": false}));

    // Its playlist comes from a 1080p job of its own, whose segments' addresses
    // name it (they'd be the channel's own job's in the browser's cache); the
    // TV's from the channel's.
    let playlist = |session: &str| format!("/api/live/sessions/{session}/index.m3u8");
    assert!(app.get(&playlist(web), &admin).await.text().contains("\ns0.ts?job=live2\n"));
    assert!(app.get(&playlist(tv), &admin).await.text().ends_with("\ns0.ts\n"));
    let segment = app.get(&format!("/api/live/sessions/{web}/s0.ts?job=live2"), &admin).await;
    assert_eq!(segment.status, StatusCode::OK);
    let heights: Vec<Value> = maker.created.lock().iter().map(|job| job["max_height"].clone()).collect();
    assert_eq!(heights, [Value::Null, json!(1080)]);
    // Each player's details say what its own job makes.
    let plan = |session: &str| format!("/api/live/sessions/{session}/plan");
    assert_eq!(app.get(&plan(web), &admin).await.body["out_height"], 1080);
    assert_eq!(app.get(&plan(tv), &admin).await.body["out_height"], 2160);

    // The setting changed while they watch: their jobs stay until the channel is tuned again.
    let mut settings = app.get("/api/live/settings", &admin).await.body;
    settings["max_height"] = json!(720);
    assert_eq!(app.put("/api/live/settings", &admin, settings).await.status, StatusCode::OK);
    assert_eq!(app.get(&playlist(tv), &admin).await.status, StatusCode::OK);
    assert_eq!(app.get(&playlist(web), &admin).await.status, StatusCode::OK);
    assert_eq!(maker.created.lock().len(), 2);
}

/// The smaller picture a player asked for failing (no transcode slot free
/// for a second job) is that player's alone: the channel's own job is made
/// again for its other players at once, not held back with it.
#[tokio::test]
async fn a_smaller_picture_that_fails_holds_back_only_its_player() {
    let (base, _) = provider().await;
    let (maker_url, maker) = live_maker().await;
    let app = TestApp::with_config(|c| c.transcoder_url = Some(maker_url)).await;
    app.state.transcoder.start();
    assert!(app.state.transcoder.wait_ready(Duration::from_secs(10)).await, "the stand-in answers /v1/info");
    let admin = app.setup_admin().await;
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Provider", "kind": "m3u", "url": format!("{base}/list.m3u")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    wait_until_read(&app, &admin).await;
    let one = app.get("/api/live/channels", &admin).await.body[0]["id"].as_i64().unwrap();
    let watch = format!("/api/live/channels/{one}/watch");
    let web = app.post(&watch, &admin, json!({"client_id": "web"})).await.body["session_id"].clone();
    let tv = app.post(&watch, &admin, json!({"client_id": "tv"})).await.body["session_id"].clone();
    let (web, tv) = (web.as_str().unwrap(), tv.as_str().unwrap());
    let (status, body) = open_stream(&app, &admin, one, "tv-stream").await;
    assert_eq!(status, StatusCode::OK);
    let (_, _reading) = first_bytes(body).await;
    let playlist = |session: &str| format!("/api/live/sessions/{session}/index.m3u8");
    assert_eq!(app.get(&format!("/api/live/sessions/{web}/plan"), &admin).await.status, StatusCode::OK);
    assert_eq!(app.get(&playlist(tv), &admin).await.status, StatusCode::OK);
    let asked = app.post(&format!("/api/live/sessions/{web}/smaller"), &admin, json!({})).await;
    assert_eq!(asked.body, json!({"smaller": true}), "{:?}", asked.body);

    // The 1080p job can't be made: its player is told why.
    maker.failing.lock().push("live2".into());
    let refused = app.get(&playlist(web), &admin).await;
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE, "{:?}", refused.body);
    assert!(refused.body["message"].as_str().unwrap_or_default().contains("every transcode slot is taken"));

    // The channel's own job gone (the transcoder restarted): made again for
    // the TV straight away.
    maker.gone.lock().push("live1".into());
    let again = app.get(&playlist(tv), &admin).await;
    assert_eq!(again.status, StatusCode::OK, "{:?}", again.body);
    assert_eq!(maker.created.lock().len(), 3);
    // Administrators see no failure of the channel's own.
    assert!(app.get("/api/live/tuners", &admin).await.body[0]["error"].is_null());
    // The player whose job failed isn't given another straight away.
    assert_eq!(app.get(&playlist(web), &admin).await.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(maker.created.lock().len(), 3);
}

/// A stand-in HDHomeRun's counts: streams asked for by channel number, and
/// whether every tuner is in use by something else.
#[derive(Default)]
struct Device {
    asked: std::sync::Mutex<Vec<String>>,
    busy: AtomicBool,
    /// Its tuner fails to tune (`806`), as with no signal.
    broken: AtomicBool,
    /// Requests that reached the host `moved` sends them to.
    elsewhere: AtomicUsize,
    /// A host that sends every request elsewhere, as no tuner does.
    moved: std::sync::OnceLock<String>,
    /// Guides asked of the stand-in SiliconDust (`/api/xmltv`), with the
    /// device's key.
    silicondust: AtomicUsize,
    /// Every request to the stand-in SiliconDust, answered or refused.
    silicondust_asked: AtomicUsize,
    /// The stand-in SiliconDust refuses the device (`403`), as it does a
    /// device it doesn't know.
    silicondust_refuses: AtomicBool,
}

/// A stand-in HDHomeRun with two tuners, as SiliconDust documents it:
/// `discover.json`, `lineup.json` (with a DRM channel and one whose address
/// isn't the device's), MPEG-TS at `/auto/v<number>`, and `503` with
/// `X-HDHomeRun-Error: 805` while its tuners are busy.
async fn hdhomerun() -> (String, Arc<Device>) {
    let device = Arc::new(Device::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let elsewhere = format!("http://{}", other.local_addr().unwrap());
    let counted = device.clone();
    let other_app = Router::new().fallback(move || {
        counted.elsewhere.fetch_add(1, Ordering::SeqCst);
        async { (StatusCode::OK, "{}") }
    });
    tokio::spawn(async move { axum::serve(other, other_app).await.unwrap() });
    let mover = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    device.moved.set(format!("http://{}", mover.local_addr().unwrap())).unwrap();
    let mover_app = Router::new().fallback(move |uri: axum::http::Uri| {
        let to = format!("{elsewhere}{uri}");
        async move { (StatusCode::FOUND, [(header::LOCATION, to)]).into_response() }
    });
    tokio::spawn(async move { axum::serve(mover, mover_app).await.unwrap() });
    let discover = json!({
        "FriendlyName": "HDHomeRun Test", "ModelNumber": "HDTC-2US", "DeviceID": "1234ABCD",
        "DeviceAuth": "device-auth-not-to-show", "BaseURL": base, "LineupURL": format!("{base}/lineup.json"),
        "TunerCount": 2,
    });
    let lineup = json!([
        {"GuideNumber": "5.1", "GuideName": "WTST", "URL": format!("{base}/auto/v5.1")},
        {"GuideNumber": "7.1", "GuideName": "KFAK", "URL": format!("{base}/auto/v7.1"), "Tags": "favorite"},
        {"GuideNumber": "9.1", "GuideName": "LOCKED", "URL": format!("{base}/auto/v9.1"), "DRM": 1},
        {"GuideNumber": "11.1", "GuideName": "AWAY", "URL": "http://169.254.169.254/auto/v11.1"},
        {"GuideNumber": "2.11", "URL": format!("{base}/auto/v2.11")},
    ]);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    // Guides name a tuner's channels by their number: 21.1 isn't 2.11.
    let guide = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<tv><channel id="w.test"><display-name>5.1</display-name></channel>
  <channel id="k.test"><display-name>KFAK Morning</display-name></channel>
  <channel id="x.test"><display-name>21.1</display-name></channel>
  <programme channel="w.test" start="{0} +0000" stop="{1} +0000"><title>Local News</title></programme>
  <programme channel="k.test" start="{0} +0000" stop="{1} +0000"><title>Morning Show</title></programme>
  <programme channel="x.test" start="{0} +0000" stop="{1} +0000"><title>Elsewhere</title></programme></tv>"#,
        chrono_like(now - 300),
        chrono_like(now + 3000)
    );
    let silicondust_guide = guide.clone();
    let app =
        Router::new()
            .route("/discover.json", get(move || async move { axum::Json(discover) }))
            .route("/lineup.json", get(move || async move { axum::Json(lineup) }))
            .route("/guide.xml", get(move || async move { ([(header::CONTENT_TYPE, "application/xml")], guide) }))
            .route(
                "/api/xmltv",
                get(
                    move |State(device): State<Arc<Device>>,
                          axum::extract::Query(query): axum::extract::Query<
                        std::collections::HashMap<String, String>,
                    >| {
                        let guide = silicondust_guide.clone();
                        async move {
                            device.silicondust_asked.fetch_add(1, Ordering::SeqCst);
                            if device.silicondust_refuses.load(Ordering::SeqCst)
                                || query.get("DeviceAuth").map(String::as_str) != Some("device-auth-not-to-show")
                            {
                                return StatusCode::FORBIDDEN.into_response();
                            }
                            device.silicondust.fetch_add(1, Ordering::SeqCst);
                            ([(header::CONTENT_TYPE, "application/xml")], guide).into_response()
                        }
                    },
                ),
            )
            .route(
                "/auto/{channel}",
                get(|State(device): State<Arc<Device>>, Path(channel): Path<String>| async move {
                    device.asked.lock().unwrap().push(channel);
                    if device.broken.load(Ordering::SeqCst) {
                        return (StatusCode::SERVICE_UNAVAILABLE, [("x-hdhomerun-error", "806 Tune Failed")])
                            .into_response();
                    }
                    if device.busy.load(Ordering::SeqCst) {
                        return (StatusCode::SERVICE_UNAVAILABLE, [("x-hdhomerun-error", "805 All Tuners In Use")])
                            .into_response();
                    }
                    let packets = futures::stream::repeat_with(|| {
                        Ok::<_, std::io::Error>(bytes::Bytes::from(vec![0x47u8; 188 * 10]))
                    })
                    .then(|chunk| async {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        chunk
                    });
                    ([(header::CONTENT_TYPE, "video/mp2t")], Body::from_stream(packets)).into_response()
                }),
            )
            .with_state(device.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, device)
}

/// An HDHomeRun is added by its address: its channels (not those with DRM
/// or elsewhere), as many connections as it has tuners, a guide matched by
/// channel number, its streams; a busy device is asked once, and its channel
/// isn't taken for offline. Its key for SiliconDust's guide is never shown.
#[tokio::test]
async fn an_hdhomerun_tuner_is_a_source() {
    let (base, device) = hdhomerun().await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let host = base.trim_start_matches("http://");
    let test = app.post("/api/live/sources/test", &admin, json!({"name": "T", "kind": "hdhomerun", "url": host})).await;
    assert_eq!(test.status, StatusCode::OK, "{:?}", test.body);
    assert_eq!(test.body["channels"], 3);
    assert_eq!(
        test.body["device"],
        json!({"id": "1234ABCD", "name": "HDHomeRun Test", "model": "HDTC-2US", "tuners": 2})
    );
    assert_eq!(test.body["guide_url"], "https://api.hdhomerun.com/api/xmltv", "{:?}", test.body);
    assert!(!test.body.to_string().contains("device-auth-not-to-show"));
    for bad in ["https://x.test", "http://u:p@x.test", "ftp://x.test", ""] {
        let refused =
            app.post("/api/live/sources/test", &admin, json!({"name": "T", "kind": "hdhomerun", "url": bad})).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    // A device that sends Pley elsewhere isn't followed.
    let moved = app
        .post(
            "/api/live/sources/test",
            &admin,
            json!({"name": "T", "kind": "hdhomerun", "url": device.moved.get().unwrap()}),
        )
        .await;
    assert_eq!(moved.status, StatusCode::BAD_REQUEST, "{:?}", moved.body);
    assert_eq!(device.elsewhere.load(Ordering::SeqCst), 0);

    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Tuner", "kind": "hdhomerun", "url": host, "guide_url": format!("{base}/guide.xml")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let source = wait_until_read(&app, &admin).await;
    assert_eq!(source["max_connections"], 2, "{source:?}");
    assert_eq!(source["device"]["tuners"], 2);
    assert_eq!(source["account"], Value::Null);
    let channels = app.get("/api/live/channels", &admin).await.body;
    let listed: Vec<(&str, &str)> = channels
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["number"].as_str().unwrap(), c["name"].as_str().unwrap()))
        .collect();
    assert_eq!(listed, [("2.11", "2.11"), ("5.1", "WTST"), ("7.1", "KFAK")]);
    let (two, five, seven) =
        (channels[0]["id"].as_i64().unwrap(), channels[1]["id"].as_i64().unwrap(), channels[2]["id"].as_i64().unwrap());
    assert_eq!(on_now(&app, &admin, five).await["title"], "Local News");
    assert_eq!(app.get(&format!("/api/live/channels/{two}"), &admin).await.body["now"], Value::Null, "2.11 isn't 21.1");

    let (status, body) = open_stream(&app, &admin, five, "tv").await;
    assert_eq!(status, StatusCode::OK);
    let (got, _playing) = first_bytes(body).await;
    assert_eq!(got[0], 0x47);

    // Another app has the other tuner: asked once, and the channel isn't offline.
    device.busy.store(true, Ordering::SeqCst);
    let (_, _busy) = open_stream(&app, &admin, seven, "phone").await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let asked = device.asked.lock().unwrap().iter().filter(|c| c.as_str() == "v7.1").count();
    assert_eq!(asked, 1, "a busy device isn't asked again and again");
    let tuners = app.get("/api/live/tuners", &admin).await.body;
    let error = tuners.as_array().unwrap().iter().find(|t| t["channel_id"] == seven).unwrap()["error"].clone();
    assert!(error.as_str().is_some_and(|e| e.contains("every tuner of the HDHomeRun is in use")), "{tuners:?}");
    let lineup = app.get("/api/live/lineup", &admin).await.body;
    assert!(lineup.as_array().unwrap().iter().all(|c| c["offline"] != true), "{lineup:?}");
    // A channel that doesn't tune (no signal now) is tried again, and isn't
    // taken for offline: nothing would try it again.
    device.busy.store(false, Ordering::SeqCst);
    device.broken.store(true, Ordering::SeqCst);
    let (_, _failing) = open_stream(&app, &admin, two, "radio").await;
    for _ in 0..200 {
        if device.asked.lock().unwrap().iter().filter(|c| c.as_str() == "v2.11").count() >= 5 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(device.asked.lock().unwrap().iter().filter(|c| c.as_str() == "v2.11").count(), 5);
    let lineup = app.get("/api/live/lineup", &admin).await.body;
    assert!(lineup.as_array().unwrap().iter().all(|c| c["offline"] != true), "{lineup:?}");
    assert!(!app.get("/api/live/sources", &admin).await.body.to_string().contains("device-auth-not-to-show"));
}

/// An HDHomeRun's guide comes from SiliconDust, asked with the device's key
/// once until it falls due again: a refresh or a channel set by hand reads
/// the copy kept. Typed by name, the device's channels (listed by IP
/// address) are kept and played at the name typed.
#[tokio::test]
async fn an_hdhomeruns_guide_comes_from_silicondust_once_a_day() {
    let (base, device) = hdhomerun().await;
    let guide = format!("{base}/api/xmltv");
    let app = TestApp::with_config(|c| c.silicondust = Some(guide)).await;
    let admin = app.setup_admin().await;
    let port = base.rsplit(':').next().unwrap();
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "Tuner", "kind": "hdhomerun", "url": format!("localhost:{port}")}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let id = added.body["id"].as_i64().unwrap();
    let source = wait_until_read(&app, &admin).await;
    assert_eq!(source["guide_error"], Value::Null, "{source:?}");
    assert_eq!(device.silicondust.load(Ordering::SeqCst), 1);
    let channels = app.get("/api/live/channels", &admin).await.body;
    let lineup = app.get("/api/live/lineup", &admin).await.body;
    assert_eq!(channels.as_array().unwrap().len(), 3, "{lineup:?}");
    let five = channels[1]["id"].as_i64().unwrap();
    let seven = channels[2]["id"].as_i64().unwrap();
    assert_eq!(on_now(&app, &admin, five).await["title"], "Local News");
    let (status, body) = open_stream(&app, &admin, five, "tv").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first_bytes(body).await.0[0], 0x47);

    // An administrator's refresh within the hour reads the copy kept.
    assert_eq!(
        app.post(&format!("/api/live/sources/{id}/refresh"), &admin, json!({})).await.status,
        StatusCode::ACCEPTED
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    wait_until_read(&app, &admin).await;
    assert_eq!(device.silicondust.load(Ordering::SeqCst), 1, "SiliconDust isn't asked again within the hour");
    // So does a channel given a guide channel by hand.
    let set = app.patch("/api/live/lineup", &admin, json!({"ids": [seven], "guide_id": "k.test"})).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT);
    assert_eq!(on_now(&app, &admin, seven).await["title"], "Morning Show");
    assert_eq!(device.silicondust.load(Ordering::SeqCst), 1);
    let sources = app.get("/api/live/sources", &admin).await.body.to_string();
    assert!(!sources.contains("device-auth-not-to-show"));
}

/// SiliconDust refusing an HDHomeRun's guide isn't asked again within the
/// hour, whatever asks: a refresh or a channel set by hand gives the same
/// error meanwhile.
#[tokio::test]
async fn silicondust_isnt_asked_again_within_the_hour_after_it_refused() {
    let (base, device) = hdhomerun().await;
    device.silicondust_refuses.store(true, Ordering::SeqCst);
    let guide = format!("{base}/api/xmltv");
    let app = TestApp::with_config(|c| c.silicondust = Some(guide)).await;
    let admin = app.setup_admin().await;
    let host = base.trim_start_matches("http://");
    let added = app.post("/api/live/sources", &admin, json!({"name": "Tuner", "kind": "hdhomerun", "url": host})).await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let id = added.body["id"].as_i64().unwrap();
    let failed = || async {
        for _ in 0..100 {
            let s = app.get("/api/live/sources", &admin).await.body[0].clone();
            if s["guide_error"].is_string() && !s["refreshing"].as_bool().unwrap_or(true) {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the guide's read didn't fail");
    };
    let source = failed().await;
    assert!(source["guide_error"].as_str().unwrap().contains("403"), "{source:?}");
    assert_eq!(device.silicondust_asked.load(Ordering::SeqCst), 1);

    assert_eq!(
        app.post(&format!("/api/live/sources/{id}/refresh"), &admin, json!({})).await.status,
        StatusCode::ACCEPTED
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    let source = failed().await;
    assert!(source["guide_error"].as_str().unwrap().contains("403"), "{source:?}");
    let seven = app.get("/api/live/channels", &admin).await.body[2]["id"].as_i64().unwrap();
    let set = app.patch("/api/live/lineup", &admin, json!({"ids": [seven], "guide_id": "k.test"})).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT);
    tokio::time::sleep(Duration::from_millis(300)).await;
    failed().await;
    assert_eq!(device.silicondust_asked.load(Ordering::SeqCst), 1, "SiliconDust isn't asked again within the hour");
    assert!(!app.get("/api/live/sources", &admin).await.body.to_string().contains("device-auth-not-to-show"));
}
