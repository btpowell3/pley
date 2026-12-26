//! Live TV (`/api/live`): channels, the guide and watching for everyone
//! Live TV is open to; sources, channels and connections for administrators.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::auth::{AdminUser, AuthUser, CurrentToken};
use crate::error::{ApiResult, AppError};
use crate::livetv::recordings::{RecordInput, RecordingOut, RuleInput, RuleOut, RulePatch};
use crate::livetv::tuner::{SessionPlan, Tune, TunerStatus, ViewerKind, WatchAs, Watching};
use crate::livetv::{
    AdminChannel, AdminGroup, AdminPage, Category, Channel, ChannelPage, ChannelPatch, Groups, Guide, LineupFilter,
    LiveSettings, Source, SourceInput, SourceTest,
};
use crate::playback::{Controls, DeviceKind};
use crate::state::AppState;
use crate::util::now;

/// What the apps need to know to show Live TV at all.
#[derive(Serialize)]
pub struct Summary {
    /// Live TV is open to this account and has channels.
    available: bool,
    /// Open to this account (it may have no channels yet).
    allowed: bool,
    channels: usize,
    /// Sources set up (administrators: whether to show where to add one).
    sources: usize,
    /// The channels watched last, newest first.
    recent: Vec<i64>,
    /// Recording is on, and this account may record.
    can_record: bool,
    /// This account has recordings to list (anyone's, for administrators),
    /// whether or not it may record now.
    has_recordings: bool,
    /// Why it can't record, when it could be told: `off` (administrators:
    /// recording is turned off) or `not_allowed` (recording isn't open to
    /// this account). None while it can, or, for others, while recording is
    /// off.
    why_not_record: Option<&'static str>,
}

pub async fn summary(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Summary>> {
    let allowed = state.live.may_watch(&user).await;
    let channels = if allowed { state.live.channel_count().await? } else { 0 };
    let sources = if user.is_admin { state.live.source_count().await? } else { 0 };
    let recent = if allowed { state.live.recent(&user, 12).await? } else { Vec::new() };
    let may_record = state.live.may_record(&user).await;
    let can_record = allowed && state.live.settings().recording_enabled && may_record;
    let has_recordings = allowed && state.live.has_recordings(&user).await;
    let settings = state.live.settings();
    let why_not_record = if can_record || !allowed || !(settings.recording_enabled || user.is_admin) {
        None
    } else if !settings.recording_enabled {
        Some("off")
    } else {
        Some("not_allowed")
    };
    Ok(Json(Summary {
        available: allowed && channels > 0,
        allowed,
        channels,
        sources,
        recent,
        can_record,
        has_recordings,
        why_not_record,
    }))
}

pub async fn channels(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<Channel>>> {
    state.live.check_access(&user).await?;
    Ok(Json(state.live.channels(&user).await?))
}

pub async fn groups(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Groups>> {
    state.live.check_access(&user).await?;
    Ok(Json(state.live.groups(&user).await?))
}

#[derive(Deserialize)]
pub struct BrowseQuery {
    /// `all` (the default), `favorites`, `recent` or `group`.
    #[serde(default)]
    category: Option<String>,
    /// The group, for `category=group`.
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
    /// A channel whose page is wanted (the offset is then its page's).
    #[serde(default)]
    around: Option<i64>,
}

/// A page of a category's channels, with what's on now and next.
pub async fn browse(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<BrowseQuery>,
) -> ApiResult<Json<ChannelPage>> {
    state.live.check_access(&user).await?;
    let category = match query.category.as_deref().unwrap_or("all") {
        "all" => Category::All,
        "favorites" => Category::Favorites,
        "recent" => Category::Recent,
        "group" => Category::Group(query.group.ok_or_else(|| AppError::bad_request("`group` names the group"))?),
        other => return Err(AppError::bad_request(format!("no category `{other}`"))),
    };
    let page = state
        .live
        .browse(
            &user,
            &category,
            query.q.as_deref().unwrap_or(""),
            query.offset.unwrap_or(0),
            query.limit.unwrap_or(100),
            query.around,
        )
        .await?;
    Ok(Json(page))
}

pub async fn channel(State(state): State<AppState>, user: AuthUser, Path(id): Path<i64>) -> ApiResult<Json<Channel>> {
    state.live.check_access(&user).await?;
    Ok(Json(state.live.channel(&user, id).await?))
}

pub async fn favorite(State(state): State<AppState>, user: AuthUser, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    state.live.check_access(&user).await?;
    state.live.set_favorite(&user, id, true).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn unfavorite(State(state): State<AppState>, user: AuthUser, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    state.live.check_access(&user).await?;
    state.live.set_favorite(&user, id, false).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct GuideQuery {
    from: Option<i64>,
    to: Option<i64>,
    /// The channels wanted, by id with commas between (all when not given).
    #[serde(default)]
    ids: Option<String>,
}

/// The guide from `from` (default: half an hour ago) to `to` (default: six
/// hours after `from`), two days at most.
pub async fn guide(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<GuideQuery>,
) -> ApiResult<Json<Guide>> {
    state.live.check_access(&user).await?;
    let from = query.from.unwrap_or_else(|| now() - 1800);
    let to = query.to.unwrap_or(from + 6 * 3600);
    let ids = query
        .ids
        .map(|ids| {
            ids.split(',')
                .filter(|s| !s.is_empty())
                .map(|s| s.trim().parse::<i64>().map_err(|_| AppError::bad_request("`ids` are channel ids")))
                .collect::<Result<HashSet<i64>, _>>()
        })
        .transpose()?;
    Ok(Json(state.live.guide(&user, from, to, ids.as_ref()).await?))
}

async fn picture(
    state: &AppState,
    path: std::path::PathBuf,
    query: &HashMap<String, String>,
    headers: &HeaderMap,
) -> ApiResult<Response> {
    let width = query.get("w").and_then(|w| w.parse::<u32>().ok()).filter(|w| *w > 0);
    let image = state.images.load(&path, width).await?;
    if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(image.etag.as_str()) {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    let mut out = HeaderMap::new();
    out.insert(header::CONTENT_TYPE, HeaderValue::from_static(image.content_type));
    out.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    if let Ok(etag) = HeaderValue::from_str(&image.etag) {
        out.insert(header::ETAG, etag);
    }
    Ok((out, image.bytes).into_response())
}

pub async fn logo(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    state.live.check_access(&user).await?;
    let path = state.live.logo(id).await?;
    picture(&state, path, &query, &headers).await
}

pub async fn program_image(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, start)): Path<(i64, i64)>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    state.live.check_access(&user).await?;
    let path = state.live.program_image(id, start).await?;
    picture(&state, path, &query, &headers).await
}

#[derive(Deserialize, Default)]
pub struct WatchRequest {
    /// The device watching: what it watched before ends.
    #[serde(default)]
    client_id: Option<String>,
    /// The player can't send the Authorization header (a TV's own player):
    /// the playlist's address carries a key instead.
    #[serde(default)]
    keyed_urls: bool,
    /// Every connection being in use, the channel whose connection to take
    /// (one the `409` said may be).
    #[serde(default)]
    take_over: Option<i64>,
    /// The commands this player obeys from a remote, as for a title's play
    /// request ([`crate::playback::PlaybackRequest::controls`]).
    #[serde(default, deserialize_with = "crate::playback::known_controls")]
    controls: Controls,
    /// What the player calls its device, as for a title's play request.
    #[serde(default)]
    device_name: Option<String>,
    /// What kind of device it is, as for a title's play request.
    #[serde(default, deserialize_with = "crate::playback::known_device_kind")]
    device_kind: Option<DeviceKind>,
}

#[derive(Serialize)]
pub struct WatchInfo {
    #[serde(flatten)]
    watching: Watching,
    channel: Channel,
}

/// Starts `user` watching channel `id` as `how` asks; whether the account
/// is an administrator's and who is in the home are read here.
pub(crate) async fn start_watching(
    state: &AppState,
    user: &AuthUser,
    id: i64,
    mut how: WatchAs,
) -> ApiResult<(Watching, Channel)> {
    state.live.check_access(user).await?;
    // An app acts as a viewer, but whose connections it may take over goes by the account.
    how.admin = user.is_admin || state.live.account_is_admin(user.id).await;
    // Read as the take-over is asked for: who is in the home then is told who took their connection.
    how.home = if how.take_over.is_some() { state.live.home_now(user.id).await } else { None };
    let channel = state.live.channel(user, id).await?;
    let row = state.live.channel_row(id).await?;
    // The channel itself first, then its copies on other sources: whichever
    // has the channel pulled already, or a connection free, plays it.
    let twins = state.live.twins(&row).await?;
    let mut tunes = Vec::with_capacity(1 + twins.len());
    for channel in std::iter::once(&row).chain(&twins) {
        let source = match state.live.source_of(channel).await {
            Ok(source) => source,
            // A copy whose source was deleted since the lineup was read isn't one.
            Err(AppError::NotFound(_)) if channel.id != row.id => continue,
            Err(err) => return Err(err),
        };
        tunes.push(Tune {
            channel,
            source_name: source.name,
            max_connections: source.max_connections,
            user_agent: source.user_agent,
            device: source.device,
        });
    }
    let watching = state.live.tuners.watch(user, &tunes, how).await?;
    if watching.kind == ViewerKind::Stream {
        // Nothing waits between a stream reader counted and its response
        // made, which ends it when dropped: a request dropped while this
        // waited would leave it counted for good.
        let live = state.live.clone();
        let user_id = user.id;
        tokio::spawn(async move {
            live.end_if_revoked(user_id).await;
            live.watched(user_id, id).await;
        });
    } else {
        // Taken from the account since it was asked, before this counted as
        // watching.
        state.live.end_if_revoked(user.id).await;
        state.live.watched(user.id, id).await;
    }
    Ok((watching, channel))
}

/// The language `user`'s player is told in, as every answer to it is.
async fn language_of(state: &AppState, user: &AuthUser, headers: &HeaderMap) -> ApiResult<&'static str> {
    crate::i18n::for_user(&state.db, user.id, &state.settings.get().language, headers).await
}

/// Starts watching a channel: its live HLS playlist's address.
pub async fn watch(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i64>,
    headers: HeaderMap,
    CurrentToken(token): CurrentToken,
    body: Option<Json<WatchRequest>>,
) -> ApiResult<Json<WatchInfo>> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let how = WatchAs {
        client_id: body.client_id,
        kind: ViewerKind::Hls,
        keyed: body.keyed_urls,
        admin: false,
        take_over: body.take_over,
        home: None,
        controls: body.controls,
        device: super::remote::device_name(body.device_name.as_deref(), &headers),
        device_id: super::remote::device_id_of(&user, token.as_deref()),
        device_kind: super::remote::device_kind_of(body.device_kind, &user, super::remote::user_agent(&headers)),
        language: language_of(&state, &user, &headers).await?,
    };
    let (watching, channel) = start_watching(&state, &user, id, how).await?;
    Ok(Json(WatchInfo { watching, channel }))
}

/// The channel's MPEG-TS as the provider sends it, for as long as it is
/// read: for players that read MPEG-TS themselves (VLC, Kodi, TVs).
pub async fn stream(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
    CurrentToken(token): CurrentToken,
    parts: axum::http::request::Parts,
) -> ApiResult<Response> {
    let client_id = query.get("client_id").cloned();
    let device_kind = query.get("device_kind").and_then(|kind| DeviceKind::from_name(kind));
    // Taking another channel's connection ends what others watch: not for a
    // GET the browser's cookie signs in, which over plain HTTP may be
    // another site's link or picture (pley's own page asks with POST …/watch).
    let take_over =
        query.get("take_over").and_then(|t| t.parse().ok()).filter(|_| !crate::auth::signed_in_by_cookie(&parts));
    // Players that read the stream themselves (VLC, Kodi) take no commands:
    // their device is named from the User-Agent, and is the kind the query
    // says or the app is.
    let how = WatchAs {
        client_id,
        kind: ViewerKind::Stream,
        keyed: false,
        admin: false,
        take_over,
        home: None,
        controls: Controls::new(),
        device: super::remote::device_name(None, &parts.headers),
        device_id: super::remote::device_id_of(&user, token.as_deref()),
        device_kind: super::remote::device_kind_of(device_kind, &user, super::remote::user_agent(&parts.headers)),
        language: language_of(&state, &user, &parts.headers).await?,
    };
    let (watching, _) = start_watching(&state, &user, id, how).await?;
    let body = state.live.tuners.stream(&watching.session_id, &user)?;
    // Checked in a task of its own, not by the body: a player that stands
    // still (paused, its network gone) leaves the body waiting wherever it
    // is, and a check waiting there keeps a database connection from
    // everyone for as long.
    let ended = CancellationToken::new();
    tokio::spawn({
        let ended = ended.clone();
        async move {
            // However the check ends, the stream does.
            let _ends = ended.clone().drop_guard();
            tokio::select! {
                () = no_longer_allowed(state, user, token) => {}
                () = ended.cancelled() => {}
            }
        }
    });
    // Dropped with the body (nobody reads it any more): the check stops.
    let gone = ended.clone().drop_guard();
    let body = futures::StreamExt::map(body, move |chunk| {
        let _reading = &gone;
        chunk
    });
    let body = futures::StreamExt::take_until(body, ended.cancelled_owned());
    Response::builder()
        .header(header::CONTENT_TYPE, "video/mp2t")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(body))
        .map_err(|e| AppError::Internal(e.into()))
}

/// Waits until who reads a channel's stream may no longer: signed out, or
/// Live TV taken from the account. One answer lasts for hours, where every
/// playlist and segment is asked for anew. A database that can't say ends
/// nobody's.
async fn no_longer_allowed(state: AppState, user: AuthUser, token: Option<String>) {
    let grant = user.app.as_ref().map(|app| app.grant_id);
    loop {
        tokio::time::sleep(state.config.event_recheck).await;
        let now = match (grant, &token) {
            // An app's token lasts an hour, its sign-in longer.
            (Some(_), _) => signed_in(&state, user.id, grant).await,
            (None, Some(token)) => state.auth.session_user(token).await.map_err(AppError::from),
            (None, None) => Ok(None),
        };
        match now {
            Ok(Some(user)) if !matches!(state.live.allowed(&user).await, Ok(false)) => {}
            Ok(_) => return,
            Err(err) => tracing::warn!("whether account {} may still watch Live TV isn't known: {err}", user.id),
        }
    }
}

/// Account `user_id` as it is now, as the app of `grant` acts for it; `None`
/// once either is signed out.
async fn signed_in(state: &AppState, user_id: i64, grant: Option<i64>) -> ApiResult<Option<AuthUser>> {
    let Some(mut user) = AuthUser::load(&state.db, user_id).await? else { return Ok(None) };
    if let Some(grant) = grant {
        // Signed out since: the key goes with the token.
        let Some(access) = crate::auth::grants::access_of(&state.db, grant).await? else { return Ok(None) };
        user.is_admin = false;
        user.app = Some(std::sync::Arc::new(access));
    }
    // Signed out since because the server requires two-step sign-in.
    for id in std::iter::once(user.id).chain(user.app.as_ref().map(|app| app.approved_by)) {
        if state.auth.lacks_two_step(id).await? {
            return Ok(None);
        }
    }
    Ok(Some(user))
}

/// A watching session's live playlist or segment.
pub async fn session_file(
    State(state): State<AppState>,
    user: AuthUser,
    Path((session, file)): Path<(String, String)>,
) -> ApiResult<Response> {
    session_media(&state, &user, &session, &file).await
}

/// `GET /api/live/media/{key}/{file}`: a watching session's playlist or
/// segment for a player that can't send the Authorization header, a TV's own
/// player (docs/API.md, "Keyed URLs"). The key `watch` gave for
/// `keyed_urls` stands in for the token, for that session alone; it ends
/// with the session, the account and the app's sign-in.
pub async fn keyed_file(
    State(state): State<AppState>,
    Path((key, file)): Path<(String, String)>,
    slot: Option<axum::Extension<std::sync::Arc<crate::traffic::Slot>>>,
) -> ApiResult<Response> {
    let gone = || AppError::SessionStopped(Some("this channel isn't being watched any more".into()));
    let Some((session, user_id, grant, device)) = state.live.tuners.by_media_key(&key) else {
        // Taken over or stopped: why, as the session's own address says.
        return Err(state.live.tuners.ended_by_key(&key).map_or_else(gone, AppError::SessionStopped));
    };
    let user = signed_in(&state, user_id, grant).await?.ok_or_else(gone)?;
    if let Some(axum::Extension(slot)) = slot {
        slot.name(&user.username, || device.unwrap_or_default());
    }
    session_media(&state, &user, &session, &file).await
}

async fn session_media(state: &AppState, user: &AuthUser, session: &str, file: &str) -> ApiResult<Response> {
    if file == "index.m3u8" {
        let settings = state.live.settings();
        let hwaccel = state.settings.get().hwaccel;
        let text = state.live.tuners.playlist(session, user, &settings, hwaccel).await?;
        return Ok((
            [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl"), (header::CACHE_CONTROL, "no-cache")],
            text,
        )
            .into_response());
    }
    let upstream = state.live.tuners.segment(session, user, file).await?;
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, "video/mp2t")
        .header(header::CACHE_CONTROL, "private, max-age=60");
    if let Some(len) = upstream.content_length() {
        response = response.header(header::CONTENT_LENGTH, len);
    }
    response.body(Body::from_stream(upstream.bytes_stream())).map_err(|e| AppError::Internal(e.into()))
}

/// What the channel a session watches is made into (`null` when not known
/// within a few seconds): a player that reads MPEG-TS plays a copied channel,
/// or one it decodes, from `stream.ts` instead of waiting for its first
/// segments.
pub async fn session_plan(
    State(state): State<AppState>,
    user: AuthUser,
    Path(session): Path<String>,
) -> ApiResult<Json<Option<SessionPlan>>> {
    let settings = state.live.settings();
    let hwaccel = state.settings.get().hwaccel;
    let plan = state.live.tuners.plan(&session, &user, &settings, hwaccel, Duration::from_secs(3)).await?;
    Ok(Json(plan))
}

/// The session's player couldn't show the channel's picture as big as it
/// is made: `{ smaller: true }` when it gets a smaller one from now (its
/// playlist read again), `false` when there is none smaller to give.
pub async fn session_smaller(
    State(state): State<AppState>,
    user: AuthUser,
    Path(session): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let smaller = state.live.tuners.smaller(&session, &user)?;
    Ok(Json(serde_json::json!({ "smaller": smaller })))
}

/// Stops watching: the connection is let go once nobody else watches.
pub async fn leave(State(state): State<AppState>, user: AuthUser, Path(session): Path<String>) -> StatusCode {
    if state.live.tuners.leave(&session, &user) { StatusCode::NO_CONTENT } else { StatusCode::NOT_FOUND }
}

// ------------------------------------------------------------ administrators

pub async fn get_settings(State(state): State<AppState>, _admin: AdminUser) -> Json<LiveSettings> {
    Json((*state.live.settings()).clone())
}

pub async fn put_settings(
    State(state): State<AppState>,
    _admin: AdminUser,
    Json(settings): Json<LiveSettings>,
) -> ApiResult<Json<LiveSettings>> {
    let saved = state.live.save_settings(settings).await?;
    Ok(Json((*saved).clone()))
}

pub async fn sources(State(state): State<AppState>, _admin: AdminUser) -> ApiResult<Json<Vec<Source>>> {
    Ok(Json(state.live.sources().await?))
}

pub async fn add_source(
    State(state): State<AppState>,
    _admin: AdminUser,
    Json(input): Json<SourceInput>,
) -> ApiResult<(StatusCode, Json<Source>)> {
    Ok((StatusCode::CREATED, Json(state.live.add_source(input).await?)))
}

pub async fn update_source(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i64>,
    Json(input): Json<SourceInput>,
) -> ApiResult<Json<Source>> {
    Ok(Json(state.live.update_source(id, input).await?))
}

pub async fn delete_source(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    state.live.delete_source(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Reads a source's channels and guide again, now.
pub async fn refresh_source(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    state.live.source(id).await?;
    state.live.refresh_soon(id);
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
pub struct TestRequest {
    #[serde(flatten)]
    input: SourceInput,
    /// The saved source being changed: its password, when none is given.
    #[serde(default)]
    source_id: Option<i64>,
}

/// Reads what a source's details give without saving them.
pub async fn test_source(
    State(state): State<AppState>,
    _admin: AdminUser,
    Json(req): Json<TestRequest>,
) -> ApiResult<Json<SourceTest>> {
    Ok(Json(state.live.test_source(req.input, req.source_id).await?))
}

#[derive(Deserialize)]
pub struct ChannelsQuery {
    source_id: Option<i64>,
}

pub async fn admin_channels(
    State(state): State<AppState>,
    _admin: AdminUser,
    Query(query): Query<ChannelsQuery>,
) -> ApiResult<Json<Vec<AdminChannel>>> {
    Ok(Json(state.live.admin_channels(query.source_id).await?))
}

/// The filter's fields side by side, not flattened: a query string's
/// values are text, and a flattened `source_id` isn't read as a number.
#[derive(Deserialize)]
pub struct LineupPageQuery {
    #[serde(default)]
    source_id: Option<i64>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    state: crate::livetv::LineupState,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
}

/// A page of the lineup as administrators see it, filtered.
pub async fn admin_page(
    State(state): State<AppState>,
    _admin: AdminUser,
    Query(query): Query<LineupPageQuery>,
) -> ApiResult<Json<AdminPage>> {
    let filter = LineupFilter { source_id: query.source_id, group: query.group, state: query.state, q: query.q };
    Ok(Json(state.live.admin_page(&filter, query.offset.unwrap_or(0), query.limit.unwrap_or(100)).await?))
}

pub async fn admin_groups(State(state): State<AppState>, _admin: AdminUser) -> ApiResult<Json<Vec<AdminGroup>>> {
    Ok(Json(state.live.admin_groups().await?))
}

#[derive(Deserialize)]
pub struct ChannelsPatch {
    #[serde(default)]
    ids: Vec<i64>,
    /// Every channel of these groups, as well as `ids`.
    #[serde(default)]
    groups: Vec<String>,
    /// Every channel this filter keeps, as well.
    #[serde(default)]
    filter: Option<LineupFilter>,
    #[serde(flatten)]
    patch: ChannelPatch,
}

/// Hides, shows, renames or renumbers channels (`ids`, and those of
/// `groups`), or gives them a guide channel of their own.
pub async fn patch_channels(
    State(state): State<AppState>,
    _admin: AdminUser,
    Json(req): Json<ChannelsPatch>,
) -> ApiResult<StatusCode> {
    if req.ids.len() > 20_000 || req.groups.len() > 5_000 {
        return Err(AppError::bad_request("too many channels at once"));
    }
    if let Some(guide) = req.patch.guide_id.as_deref().map(str::trim) {
        if guide.len() > 2048 {
            return Err(AppError::bad_request("the guide channel is longer than 2,048 characters"));
        }
        // A guide of its own is read from the web only, never a file here.
        let looks_like_address = guide.contains("://") || guide.starts_with('/');
        if looks_like_address && !crate::livetv::is_guide_address(guide) {
            return Err(AppError::bad_request("a channel's own guide is an http:// or https:// address"));
        }
    }
    let mut ids = req.ids;
    if !req.groups.is_empty() {
        ids.extend(state.live.group_channels(&req.groups).await?);
    }
    if let Some(filter) = &req.filter {
        ids.extend(state.live.admin_ids(filter).await?);
    }
    state.live.patch_channels(&ids, &req.patch).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn tuners(State(state): State<AppState>, _admin: AdminUser) -> Json<Vec<TunerStatus>> {
    Json(state.live.tuners.status().await)
}

/// Stops a channel being pulled, everyone watching it, and its recordings
/// (those waiting to hold it again too).
pub async fn stop_tuner(State(state): State<AppState>, _admin: AdminUser, Path(id): Path<i64>) -> StatusCode {
    state.live.stop_recordings_of(Some(id), None);
    state.live.tuners.stop_channel(id).await;
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
pub struct RecordingsQuery {
    #[serde(default)]
    state: Option<String>,
}

/// The asker's recordings (everyone's for administrators).
pub async fn recordings(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<RecordingsQuery>,
) -> ApiResult<Json<Vec<RecordingOut>>> {
    state.live.check_access(&user).await?;
    Ok(Json(state.live.recordings(&user, query.state.as_deref()).await?))
}

pub async fn record(
    State(state): State<AppState>,
    user: AuthUser,
    Json(input): Json<RecordInput>,
) -> ApiResult<(StatusCode, Json<RecordingOut>)> {
    state.live.check_record(&user).await?;
    Ok((StatusCode::CREATED, Json(state.live.record_program(&user, input).await?)))
}

/// `DELETE /api/live/recordings/{id}`: lets go of a recording, only while it
/// is in the state `?state=` names: one asked to stop that is done meanwhile
/// isn't deleted.
pub async fn delete_recording(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i64>,
    Query(query): Query<RecordingsQuery>,
) -> ApiResult<StatusCode> {
    state.live.check_access(&user).await?;
    state.live.delete_recording(&user, id, query.state.as_deref()).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct KeepRecording {
    keep: bool,
}

/// `PUT /api/live/recordings/{id}`: keeps a recording, or lets it go.
pub async fn keep_recording(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i64>,
    Json(body): Json<KeepRecording>,
) -> ApiResult<Json<crate::livetv::recordings::RecordingOut>> {
    state.live.check_access(&user).await?;
    Ok(Json(state.live.keep_recording(&user, id, body.keep).await?))
}

/// `GET /api/live/recordings/space`: what recordings take and have.
pub async fn recordings_space(
    State(state): State<AppState>,
    _admin: AdminUser,
) -> ApiResult<Json<crate::livetv::recordings::SpaceOut>> {
    Ok(Json(state.live.recordings_space().await?))
}

/// The asker's series.
pub async fn rules(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<RuleOut>>> {
    state.live.check_access(&user).await?;
    Ok(Json(state.live.rules(&user).await?))
}

pub async fn add_rule(
    State(state): State<AppState>,
    user: AuthUser,
    Json(input): Json<RuleInput>,
) -> ApiResult<(StatusCode, Json<RuleOut>)> {
    state.live.check_record(&user).await?;
    Ok((StatusCode::CREATED, Json(state.live.add_rule(&user, input).await?)))
}

pub async fn update_rule(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i64>,
    Json(patch): Json<RulePatch>,
) -> ApiResult<Json<RuleOut>> {
    state.live.check_record(&user).await?;
    Ok(Json(state.live.update_rule(&user, id, patch).await?))
}

pub async fn delete_rule(State(state): State<AppState>, user: AuthUser, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    state.live.check_access(&user).await?;
    state.live.delete_rule(&user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct FolderQuery {
    /// The folder to check; empty: Pley's own recordings folder.
    #[serde(default)]
    path: Option<String>,
}

/// `POST /api/live/settings/recordings/check`: whether recordings can be
/// written in a folder, and the space there (Pley's own folder when none is
/// given, its path in the answer). A POST, as `/api/fs` is: it touches the
/// server's disks.
pub async fn check_recordings_folder(
    State(state): State<AppState>,
    _admin: AdminUser,
    Json(query): Json<FolderQuery>,
) -> ApiResult<Json<crate::livetv::folder::FolderCheck>> {
    let path = query.path.unwrap_or_default();
    if path.len() > 4096 {
        return Err(AppError::bad_request("path is too long"));
    }
    Ok(Json(state.live.check_folder(&path).await))
}
