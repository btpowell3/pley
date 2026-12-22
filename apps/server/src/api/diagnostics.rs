//! Settings → Troubleshooting: what is wrong with the server, the last
//! plays, the log, and a report to give someone who can help. For
//! administrators in Pley's own web app: a log can name anything, so apps
//! never get these.

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, header};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;

use super::truthy;
use crate::auth::AdminUser;
use crate::diagnostics::{Findings, report};
use crate::error::{ApiResult, AppError};
use crate::logging::{self, read};
use crate::playback::transcode_info;
use crate::plays::Play;
use crate::state::AppState;

/// How long a read of the log waits for the one before it to end.
const LOG_WAIT: Duration = Duration::from_secs(10);
/// How long the transcoder has to say how the plays go.
const JOBS_WAIT: Duration = Duration::from_secs(3);

/// What is wrong with the server, as found within the last 30 seconds. No
/// library folder is touched.
pub async fn findings(State(state): State<AppState>, _admin: AdminUser) -> Json<Arc<Findings>> {
    Json(state.diagnostics.findings(&state, false).await)
}

/// The same, found now, with a look into each library folder.
pub async fn find_again(State(state): State<AppState>, _admin: AdminUser) -> Json<Arc<Findings>> {
    Json(state.diagnostics.findings(&state, true).await)
}

#[derive(Serialize)]
pub struct PlayDto {
    #[serde(flatten)]
    play: Play,
    /// While its transcode is there: how fast it goes, 1 being as fast as
    /// it plays, and what FFmpeg failed on.
    speed: Option<f64>,
    transcode_error: Option<String>,
}

/// The last plays asked for, newest first.
pub async fn plays(State(state): State<AppState>, _admin: AdminUser) -> Json<Vec<PlayDto>> {
    let plays = state.plays.list();
    let jobs = if plays.iter().any(|play| play.job.is_some()) && state.transcoder.is_available() {
        let status = tokio::time::timeout(JOBS_WAIT, state.transcoder.status()).await;
        status.ok().and_then(Result::ok).map(|status| status.jobs).unwrap_or_default()
    } else {
        Vec::new()
    };
    let list = plays.into_iter().map(|play| {
        let info = jobs.iter().find(|job| Some(&job.id) == play.job.as_ref()).map(transcode_info);
        let (speed, transcode_error) = info.map_or((None, None), |info| (info.speed, info.last_error));
        PlayDto { play, speed, transcode_error }
    });
    Json(list.collect())
}

#[derive(Deserialize)]
pub struct LogQuery {
    level: Option<read::Level>,
    q: Option<String>,
    before: Option<String>,
    limit: Option<usize>,
}

#[derive(Serialize)]
pub struct LogDto {
    #[serde(flatten)]
    page: read::Page,
    files: Vec<read::LogFileInfo>,
    debug: DebugDto,
}

#[derive(Serialize)]
pub struct DebugDto {
    /// Whether the debug log can be turned on.
    available: bool,
    /// Until when it is on, in Unix seconds; `null` while off.
    until: Option<i64>,
}

impl DebugDto {
    fn now() -> Self {
        Self { available: logging::debug_available(), until: logging::debug_until() }
    }
}

/// A page of the log, newest first: its files as one.
pub async fn log(
    State(state): State<AppState>,
    _admin: AdminUser,
    Query(query): Query<LogQuery>,
) -> ApiResult<Json<LogDto>> {
    let search = query.q.filter(|q| !q.trim().is_empty());
    if search.as_ref().is_some_and(|q| q.chars().count() > read::MAX_SEARCH) {
        return Err(AppError::bad_request(format!("search for {} characters at most", read::MAX_SEARCH)));
    }
    let query = read::Query {
        level: query.level,
        search,
        before: query.before.filter(|before| before.len() <= 64),
        limit: query.limit.unwrap_or(100),
    };
    let path = state.config.log_file();
    let reading = crate::util::bounded(state.diagnostics.log_reads.clone(), LOG_WAIT, move || {
        Ok::<_, std::io::Error>((read::page(&path, &query)?, read::files(&path)))
    });
    let reading = reading.await.ok_or_else(|| AppError::Unavailable("the log is being read: try again".into()))?;
    let (page, files) = reading.await.map_err(|err| AppError::Internal(err.into()))??;
    Ok(Json(LogDto { page, files, debug: DebugDto::now() }))
}

/// One of the log's files as it is: 0 the one written now, 1 the one
/// before it, and so on.
pub async fn log_file(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Path(index): Path<usize>,
) -> ApiResult<Response> {
    let gone = || AppError::not_found("the log has no such file");
    let path = read::file_path(&state.config.log_file(), index).ok_or_else(gone)?;
    let file = tokio::fs::File::open(&path).await.map_err(|_| gone())?;
    // What is there now: it goes on being written.
    let len = file.metadata().await.map_err(anyhow::Error::from)?.len();
    tracing::info!("the log was downloaded by {}", admin.username);
    let mut response =
        Response::new(Body::from_stream(tokio_util::io::ReaderStream::with_capacity(file.take(len), 64 * 1024)));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    let name = if index == 0 { "pley.log".to_owned() } else { format!("pley.{index}.log") };
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

#[derive(Deserialize)]
pub struct DebugBody {
    on: bool,
}

/// Turns the debug log on for 30 minutes, or off.
pub async fn debug_log(
    _: State<AppState>,
    AdminUser(admin): AdminUser,
    Json(body): Json<DebugBody>,
) -> ApiResult<Json<DebugDto>> {
    if !logging::set_debug(body.on) {
        return Err(AppError::Unavailable("this server has no log file to write more to".into()));
    }
    let how = if body.on { "on for 30 minutes" } else { "off" };
    tracing::info!("the debug log was turned {how} by {}", admin.username);
    Ok(Json(DebugDto::now()))
}

#[derive(Deserialize)]
pub struct ReportQuery {
    /// `1`: with the log's last warnings and errors.
    log: Option<String>,
}

#[derive(Serialize)]
pub struct ReportDto {
    text: String,
}

/// This server in a page of Markdown, for someone who can help.
pub async fn report(
    State(state): State<AppState>,
    _admin: AdminUser,
    Query(query): Query<ReportQuery>,
) -> Json<ReportDto> {
    let findings = state.diagnostics.findings(&state, false).await;
    Json(ReportDto { text: report::text(&state, &findings, query.log.as_deref().is_some_and(truthy)).await })
}
