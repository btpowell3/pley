//! Subtitles added to a title, as Pley's own apps add them
//! (`api/subtitles.rs`): found on OpenSubtitles
//! (`/Items/{id}/RemoteSearch/Subtitles/…`) or uploaded
//! (`POST /Videos/{id}/Subtitles`), by anyone who sees it. They are deleted
//! in Pley: Jellyfin leaves that to administrators, which no token is here.

use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use base64::Engine;
use serde::Serialize;
use tokio::sync::Mutex;

use super::items::visible_item;
use super::playback::{files_for, pick};
use super::{Body, Jellyfin, JfError, JfResult, JfUser, Q};
use crate::api::subtitles::{add_found, explain, find_for, keep};
use crate::auth::AuthUser;
use crate::catalog::{FileRow, ItemRow};
use crate::providers::opensubtitles::{Found, Picked, SearchError, search_languages};
use crate::state::AppState;
use crate::subtitles::{self, NewSub};

pub fn routes() -> Router<AppState> {
    Router::new()
        // What follows is a language to look in, or the result to add.
        .route("/items/{id}/remotesearch/subtitles/{what}", get(search).post(add))
        .route("/videos/{id}/subtitles", post(upload).layer(DefaultBodyLimit::max(UPLOAD_BODY_MAX)))
}

/// The largest subtitle file Pley takes ([`subtitles::MAX_BYTES`]), as
/// base64 in JSON.
const UPLOAD_BODY_MAX: usize = 3 * 1024 * 1024;

/// Held while a result is added to a file, by the file's id: one picked twice
/// in a row is there the second time, not downloaded alongside the first.
static ADDING: [Mutex<()>; 16] = [const { Mutex::const_new(()) }; 16];

/// The title `id` names, as the caller may see it, and its file: the version
/// a media source's id names, else the one listed first (the version the
/// caller picked last, else the default). Only what has subtitles.
async fn video(state: &AppState, jellyfin: &Jellyfin, user: &AuthUser, id: &str) -> JfResult<(ItemRow, FileRow)> {
    let row = visible_item(state, jellyfin, user, id).await?;
    if !matches!(row.kind.as_str(), "movie" | "episode" | "extra") {
        return Err(JfError::NotFound);
    }
    let files = files_for(state, user.id, &row).await?;
    let file = pick(jellyfin, &files, &[Some(id)]).cloned().ok_or(JfError::NotFound)?;
    Ok((row, file))
}

fn language(code: &str) -> JfResult<String> {
    subtitles::language(code).ok_or_else(|| JfError::BadRequest(format!("{} isn't a language code", code.trim())))
}

/// A download that failed, as the app is told and the log: jellyfin-web says
/// nothing of it.
fn failure(err: SearchError) -> JfError {
    // ([`explain`] logs the others.)
    if !matches!(err, SearchError::Other(_)) {
        tracing::warn!("a subtitle a Jellyfin app asked for wasn't downloaded: {err}");
    }
    match err {
        SearchError::NotFound => JfError::NotFound,
        err => JfError::Unavailable(explain(&err)),
    }
}

/// Jellyfin's `RemoteSubtitleInfo`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct RemoteSubtitle {
    #[serde(rename = "ThreeLetterISOLanguageName")]
    language: String,
    id: String,
    provider_name: &'static str,
    name: String,
    format: String,
    /// Which Portuguese or Chinese it is in: both are looked for, and their
    /// language is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<&'static str>,
    download_count: i64,
    is_hash_match: bool,
    forced: bool,
    hearing_impaired: bool,
}

impl From<Found> for RemoteSubtitle {
    fn from(found: Found) -> Self {
        let comment = match found.language.to_ascii_lowercase().as_str() {
            "pt-br" => Some("Portuguese (Brazil)"),
            "pt-pt" => Some("Portuguese (Portugal)"),
            "zh-cn" => Some("Chinese (Simplified)"),
            "zh-tw" => Some("Chinese (Traditional)"),
            _ => None,
        };
        let known = crate::languages::language(&found.language).map(|(three_letter, ..)| three_letter.to_owned());
        RemoteSubtitle {
            language: known.unwrap_or(found.language),
            id: found.id,
            provider_name: "OpenSubtitles",
            name: found.name,
            format: found.format,
            comment,
            download_count: found.downloads,
            is_hash_match: found.matched == "hash",
            forced: found.forced,
            hearing_impaired: found.hearing_impaired,
        }
    }
}

/// `GET /Items/{id}/RemoteSearch/Subtitles/{language}`: OpenSubtitles'
/// subtitles for the title, those made for its very file first (alone, with
/// `isPerfectMatch=true`). None while the server has no OpenSubtitles API
/// key, or when OpenSubtitles fails (the log says why), as Jellyfin answers:
/// its apps are made for that, and jellyfin-web waits on an error for ever.
async fn search(
    State(state): State<AppState>,
    Extension(jellyfin): Extension<Arc<Jellyfin>>,
    JfUser { user, .. }: JfUser,
    Path((id, code)): Path<(String, String)>,
    q: Q,
) -> JfResult<Json<Vec<RemoteSubtitle>>> {
    let (row, file) = video(&state, &jellyfin, &user, &id).await?;
    language(&code)?;
    if !state.opensubtitles.is_set_up() {
        return Ok(Json(Vec::new()));
    }
    let found = find_for(&state, &row, &file, search_languages(&code)).await?.unwrap_or_else(|err| {
        tracing::warn!("a Jellyfin app's search for subtitles found none: {err:#}");
        Vec::new()
    });
    let perfect = q.flag("isPerfectMatch") == Some(true);
    Ok(Json(found.into_iter().map(RemoteSubtitle::from).filter(|s| s.is_hash_match || !perfect).collect()))
}

/// `POST /Items/{id}/RemoteSearch/Subtitles/{subtitleId}`: downloads a
/// search's result and adds it to the title. `204`, as Jellyfin answers; but
/// a download that fails says so, where Jellyfin only logs it and apps tell
/// their user it is on its way. One the title has already isn't added twice:
/// apps can't delete it, and don't show it as added until the title is
/// opened again.
async fn add(
    State(state): State<AppState>,
    Extension(jellyfin): Extension<Arc<Jellyfin>>,
    JfUser { user, .. }: JfUser,
    Path((id, result)): Path<(String, String)>,
) -> JfResult<StatusCode> {
    let (_, file) = video(&state, &jellyfin, &user, &id).await?;
    let picked = Picked::parse(&result).ok_or(JfError::NotFound)?;
    let _adding = ADDING[file.id.unsigned_abs() as usize % ADDING.len()].lock().await;
    if !subtitles::has(&state.db, file.id, &picked.source()).await? {
        add_found(&state, &user, &file, &picked).await?.map_err(failure)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /Videos/{id}/Subtitles` with an `UploadSubtitleDto` (`Language`,
/// `Format`, `IsForced`, `IsHearingImpaired`, and the file as base64 in
/// `Data`), which apps offer beside the search. `204`.
async fn upload(
    State(state): State<AppState>,
    Extension(jellyfin): Extension<Arc<Jellyfin>>,
    JfUser { user, .. }: JfUser,
    Path(id): Path<String>,
    body: Body,
) -> JfResult<StatusCode> {
    let (_, file) = video(&state, &jellyfin, &user, &id).await?;
    let language = language(body.str("Language").unwrap_or_default())?;
    // (Base64 may come in lines.)
    let data: String = body.str("Data").unwrap_or_default().split_ascii_whitespace().collect();
    let data = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| JfError::BadRequest("send the subtitle file as base64, in `Data`".into()))?;
    let name = format!("subtitles.{}", body.str("Format").unwrap_or_default().trim());
    let (format, text) = subtitles::read(&data, &name)?;
    let sdh = body.flag("IsHearingImpaired").unwrap_or(false);
    let sub = NewSub {
        format,
        text,
        language,
        // Apps don't send the file's name, and a track's title is what says
        // it is for the hearing impaired.
        title: sdh.then(|| "SDH".to_owned()),
        forced: body.flag("IsForced").unwrap_or(false),
        sdh,
        source: "upload".into(),
        added_by: user.id,
    };
    keep(&state, &user, &file, sub).await?;
    Ok(StatusCode::NO_CONTENT)
}
