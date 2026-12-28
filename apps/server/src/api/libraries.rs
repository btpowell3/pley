use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{truthy, wants_summaries};
use crate::access;
use crate::auth::{AdminUser, AuthUser};
use crate::catalog::{self, ItemSummary, LibraryQuery, ME_CTE, SortKey, VISIBLE, VISIBLE_ITEMS};
use crate::error::{ApiResult, AppError};
use crate::events::ServerEvent;
use crate::i18n;
use crate::library::scanner::Adding;
use crate::library::{FolderKind, LibraryKind, LibraryRow, drives, get_library, set_order};
use crate::library_cover;
use crate::state::AppState;
use crate::util::now;

/// How long the folder of a drive to forget has to answer.
const DRIVE_ANSWERS: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Serialize)]
pub struct LibraryDto {
    id: i64,
    name: String,
    kind: LibraryKind,
    paths: Vec<String>,
    mixed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder_kinds: Option<Vec<FolderKind>>,
    item_count: i64,
    created_at: i64,
    scanned_at: Option<i64>,
    scanning: bool,
    /// A Plex import is bringing Plex's labels to it: profiles with labels
    /// they never see don't see it until then.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    labels_pending: bool,
    /// Pley makes collections from TMDB in it (a movie library's).
    tmdb_collections: bool,
}

/// `lib` as `viewer` sees it: its count leaves out the titles their age
/// limit and label rules hide (administrators and profiles without either
/// see them all).
async fn to_dto(state: &AppState, lib: &LibraryRow, viewer: Option<&AuthUser>) -> ApiResult<LibraryDto> {
    let (predicate, kind) = catalog::kind_filter(lib.listed_kind());
    let limited = match viewer {
        Some(user) => crate::access::limited(&state.db, user).await?,
        None => false,
    };
    let count: i64 = match viewer {
        Some(user) if limited => {
            let sql = format!(
                "{ME_CTE} SELECT COUNT(*) FROM {VISIBLE_ITEMS} WHERE {VISIBLE} AND i.library_id = ? AND i.kind {predicate}"
            );
            sqlx::query_scalar(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(user.id)
                .bind(lib.id)
                .bind(kind)
                .fetch_one(&state.db.read)
                .await?
        }
        _ => {
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT COUNT(*) FROM items WHERE library_id = ? AND kind {predicate}"
            )))
            .bind(lib.id)
            .bind(kind)
            .fetch_one(&state.db.read)
            .await?
        }
    };
    Ok(LibraryDto {
        id: lib.id,
        name: lib.name.clone(),
        kind: lib.kind(),
        paths: lib.paths().iter().map(|p| p.to_string_lossy().into_owned()).collect(),
        mixed: lib.is_mixed(),
        folder_kinds: lib.mixed_folders().map(|v| v.into_iter().map(|(_, kind)| kind).collect()),
        item_count: count,
        created_at: lib.created_at,
        scanned_at: lib.scanned_at,
        scanning: state.scanner.is_scanning(lib.id),
        labels_pending: lib.labels_pending,
        tmdb_collections: lib.tmdb_collections,
    })
}

async fn library_or_404(state: &AppState, id: i64) -> ApiResult<LibraryRow> {
    get_library(&state.db, id).await?.ok_or_else(|| AppError::not_found(format!("library {id} not found")))
}

/// The library, if this user may open it (others look like they don't exist).
pub(crate) async fn visible_library(state: &AppState, user: &AuthUser, id: i64) -> ApiResult<LibraryRow> {
    if !access::can_open_library(&state.db, user, id).await? {
        return Err(AppError::not_found(format!("library {id} not found")));
    }
    library_or_404(state, id).await
}

#[derive(Deserialize, Default)]
pub struct ListQuery {
    order: Option<String>,
}

/// The libraries the user may open, in their own order; with
/// `order=shared`, in the order everyone sees them in (the one
/// administrators choose, in Settings).
pub async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Vec<LibraryDto>>> {
    let libraries = if query.order.as_deref() == Some("shared") {
        access::shared_order(&state.db, &user).await?
    } else {
        access::visible_libraries(&state.db, &user).await?
    };
    listed(&state, &user, libraries).await
}

/// `libraries` as `user` sees them.
async fn listed(state: &AppState, user: &AuthUser, libraries: Vec<LibraryRow>) -> ApiResult<Json<Vec<LibraryDto>>> {
    let mut out = Vec::new();
    for lib in libraries {
        out.push(for_user(user, to_dto(state, &lib, Some(user)).await?));
    }
    Ok(Json(out))
}

pub async fn get(State(state): State<AppState>, user: AuthUser, Path(id): Path<i64>) -> ApiResult<Json<LibraryDto>> {
    let lib = visible_library(&state, &user, id).await?;
    Ok(Json(for_user(&user, to_dto(&state, &lib, Some(&user)).await?)))
}

/// Apps and non-administrators aren't told where the server keeps its media,
/// except pley's own apps that manage the server, which change it.
fn for_user(user: &AuthUser, mut dto: LibraryDto) -> LibraryDto {
    if !user.administers() {
        dto.paths.clear();
        dto.folder_kinds = None;
    }
    dto
}

#[derive(Deserialize)]
pub struct CreateLibrary {
    name: String,
    kind: LibraryKind,
    paths: Vec<String>,
    folder_kinds: Option<Vec<String>>,
    #[serde(default = "yes")]
    tmdb_collections: bool,
}

fn yes() -> bool {
    true
}

/// Only a library that holds movies, a mixed one included, gets collections
/// from TMDB, so only one can go without them; the others keep the switch on.
fn check_tmdb_collections(movies: bool, on: Option<bool>) -> ApiResult<()> {
    if on == Some(false) && !movies {
        return Err(AppError::bad_request("only a movie or mixed library can turn off its collections from TMDB"));
    }
    Ok(())
}

/// Refuses a library's folders that hold Live TV's recordings folder, or
/// are in it: the library would show the recordings, which only Live TV
/// shows, to those who see them.
async fn refuse_recordings_folder(state: &AppState, paths: &[String]) -> ApiResult<()> {
    for path in paths {
        if state.live.holds_recordings(std::path::Path::new(path)).await {
            return Err(AppError::ConflictAs(
                "recordings_folder",
                format!("{path} holds Live TV's recordings, or is in their folder"),
            ));
        }
    }
    Ok(())
}

pub(crate) fn validate_paths(paths: &[String]) -> ApiResult<Vec<String>> {
    let mut out = Vec::new();
    for raw in paths {
        let p = raw.trim();
        if p.is_empty() {
            continue;
        }
        let path = PathBuf::from(p);
        if !path.is_absolute() {
            return Err(AppError::bad_request(format!("'{p}' is not an absolute path")));
        }
        if !path.is_dir() {
            return Err(AppError::bad_request(format!("folder '{p}' does not exist or is not accessible")));
        }
        let normalized = path.to_string_lossy().trim_end_matches(['/', '\\']).to_owned();
        let normalized = if normalized.ends_with(':') || normalized.is_empty() { p.to_owned() } else { normalized };
        if !out.contains(&normalized) {
            out.push(normalized);
        }
    }
    if out.is_empty() {
        return Err(AppError::bad_request("add at least one folder"));
    }
    Ok(out)
}

/// Keep each choice with its folder, even when the folders are reordered.
/// Normalization must not drop a duplicate and shift the following choices.
fn folder_config(kind: LibraryKind, paths: &[String], kinds: Option<&[String]>) -> ApiResult<(Vec<String>, String)> {
    let normalized = validate_paths(paths)?;
    let json = if let Some(kinds) = kinds {
        if kind.is_audio()
            || kinds.len() != paths.len()
            || kinds.len() != normalized.len()
            || kinds.iter().any(|k| !matches!(k.as_str(), "auto" | "movies" | "shows"))
        {
            return Err(AppError::bad_request("choose auto, movies or shows for each distinct video folder"));
        }
        let mut roots = Vec::new();
        for path in &normalized {
            let root = std::fs::canonicalize(path).map_err(|_| AppError::bad_request("inaccessible video folder"))?;
            if roots.iter().any(|p: &PathBuf| p.starts_with(&root) || root.starts_with(p)) {
                return Err(AppError::bad_request("mixed library folders must not overlap"));
            }
            roots.push(root);
        }
        serde_json::to_string(&normalized.iter().zip(kinds).collect::<Vec<_>>())
    } else {
        serde_json::to_string(&normalized)
    }
    .map_err(|e| AppError::Internal(e.into()))?;
    Ok((normalized, json))
}

pub async fn create(
    State(state): State<AppState>,
    _admin: AdminUser,
    Json(body): Json<CreateLibrary>,
) -> ApiResult<(StatusCode, Json<LibraryDto>)> {
    let movies = body.kind == LibraryKind::Movies || body.folder_kinds.is_some();
    check_tmdb_collections(movies, Some(body.tmdb_collections))?;
    let id =
        add(&state, &body.name, body.kind, &body.paths, body.folder_kinds.as_deref(), body.tmdb_collections).await?;
    let lib = library_or_404(&state, id).await?;
    Ok((StatusCode::CREATED, Json(to_dto(&state, &lib, None).await?)))
}

/// Adds a library and starts its first scan.
pub(crate) async fn add(
    state: &AppState,
    name: &str,
    kind: LibraryKind,
    paths: &[String],
    folder_kinds: Option<&[String]>,
    tmdb_collections: bool,
) -> ApiResult<i64> {
    let (id, adding) = insert(state, name, kind, paths, folder_kinds, false, tmdb_collections).await?;
    state.scanner.enqueue_new(id);
    drop(adding);
    announce(state).await;
    Ok(id)
}

/// Adds a library whose first scan finds its files only: the Plex import
/// asks for the metadata once Plex's matches are in. Plex's labels are on
/// their way to it from the start.
pub(crate) async fn add_files_first(
    state: &AppState,
    name: &str,
    kind: LibraryKind,
    paths: &[String],
) -> ApiResult<i64> {
    let (id, adding) = insert(state, name, kind, paths, None, true, true).await?;
    state.scanner.enqueue_files(id);
    drop(adding);
    announce(state).await;
    Ok(id)
}

async fn announce(state: &AppState) {
    state.watcher.reload().await;
    state.events.send(ServerEvent::LibrariesChanged);
}

/// A new library's id, and what keeps the periodic scan off it until its
/// first scan is queued.
async fn insert(
    state: &AppState,
    name: &str,
    kind: LibraryKind,
    paths: &[String],
    folder_kinds: Option<&[String]>,
    labels_pending: bool,
    tmdb_collections: bool,
) -> ApiResult<(i64, Adding)> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(AppError::bad_request("library name must be 1-100 characters"));
    }
    let (paths, json) = folder_config(kind, paths, folder_kinds)?;
    let _changing = state.live.changing_folders().await;
    refuse_recordings_folder(state, &paths).await?;
    let mut tx = state.db.write.begin().await?;
    // Listed last, with an id no library has had (migrations/0021).
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO libraries (id, name, kind, paths, created_at, position, labels_pending, tmdb_collections)
         VALUES ((SELECT last + 1 FROM library_ids), ?, ?, ?, ?, (SELECT COALESCE(MAX(position) + 1, 0) FROM libraries), ?,
            ?)
         RETURNING id",
    )
    .bind(name)
    .bind(kind.as_str())
    .bind(json)
    .bind(now())
    .bind(labels_pending)
    .bind(tmdb_collections)
    .fetch_one(&mut *tx)
    .await?;
    // Before the periodic scan can list it.
    let adding = state.scanner.adding(id);
    tx.commit().await?;
    // Its rows: a movie or TV library's collections Pley makes, or a music
    // or audiobook library's Recently Added, last on Home.
    if kind.is_audio() {
        let mut conn = state.db.write.acquire().await?;
        let position = crate::collections::next_home_position(&mut conn).await?;
        sqlx::query("UPDATE libraries SET home_position = ? WHERE id = ?")
            .bind(position)
            .bind(id)
            .execute(&mut *conn)
            .await?;
    } else {
        crate::collections::restore_defaults(&state.db, id).await?;
    }
    Ok((id, adding))
}

#[derive(Deserialize)]
pub struct UpdateLibrary {
    name: Option<String>,
    paths: Option<Vec<String>>,
    folder_kinds: Option<Vec<String>>,
    labels_pending: Option<bool>,
    tmdb_collections: Option<bool>,
}

pub async fn update(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i64>,
    Json(body): Json<UpdateLibrary>,
) -> ApiResult<Json<LibraryDto>> {
    let lib = library_or_404(&state, id).await?;
    let movies = lib.kind() == LibraryKind::Movies || lib.is_mixed() || body.folder_kinds.is_some();
    check_tmdb_collections(movies, body.tmdb_collections)?;
    let folders = match (&body.paths, &body.folder_kinds) {
        (None, Some(_)) => return Err(AppError::bad_request("folder kinds require paths")),
        (None, None) => None,
        // An app that knows nothing of the types: folders keep theirs, and
        // Pley tells what a new one holds.
        (Some(paths), None) if lib.is_mixed() => {
            let known: HashMap<PathBuf, FolderKind> = lib.mixed_folders().unwrap_or_default().into_iter().collect();
            let paths = validate_paths(paths)?;
            let kinds: Vec<String> = paths
                .iter()
                .map(|path| {
                    known.get(std::path::Path::new(path)).copied().unwrap_or(FolderKind::Auto).as_str().to_owned()
                })
                .collect();
            Some(folder_config(lib.kind(), &paths, Some(&kinds))?)
        }
        (Some(paths), kinds) => Some(folder_config(lib.kind(), paths, kinds.as_deref())?),
    };
    let name = body.name.as_deref().map(str::trim);
    if name.is_some_and(|name| name.is_empty() || name.chars().count() > 100) {
        return Err(AppError::bad_request("library name must be 1-100 characters"));
    }
    // Folders first: refused, they leave the library as it was.
    if let Some((paths, json)) = folders {
        let _changing = state.live.changing_folders().await;
        // Those it has already were taken when they were added.
        let before = lib.paths();
        let added: Vec<String> = paths.iter().filter(|p| !before.contains(&PathBuf::from(p))).cloned().collect();
        refuse_recordings_folder(&state, &added).await?;
        if json != lib.paths {
            sqlx::query("UPDATE libraries SET paths = ? WHERE id = ?")
                .bind(json)
                .bind(id)
                .execute(&state.db.write)
                .await?;
            if lib.kind() == LibraryKind::Movies && body.folder_kinds.is_some() && !lib.is_mixed() {
                crate::collections::became_mixed(&state.db, id).await?;
            }
            state.scanner.enqueue(id, false);
            state.watcher.reload().await;
        }
    }
    if let Some(name) = name {
        sqlx::query("UPDATE libraries SET name = ? WHERE id = ?").bind(name).bind(id).execute(&state.db.write).await?;
    }
    // Shown sooner than a Plex import would: the administrator's choice.
    if let Some(pending) = body.labels_pending {
        sqlx::query("UPDATE libraries SET labels_pending = ? WHERE id = ?")
            .bind(pending)
            .bind(id)
            .execute(&state.db.write)
            .await?;
    }
    if let Some(tmdb) = body.tmdb_collections.filter(|&on| on != lib.tmdb_collections) {
        sqlx::query("UPDATE libraries SET tmdb_collections = ? WHERE id = ?")
            .bind(tmdb)
            .bind(id)
            .execute(&state.db.write)
            .await?;
        if tmdb {
            // A film's TMDB collection comes with its metadata, which is
            // fetched again to make them.
            if movies {
                state.scanner.enqueue_refresh(id);
            }
        } else {
            crate::collections::drop_tmdb(&state.db, id).await?;
        }
    }
    state.events.send(ServerEvent::LibrariesChanged);
    let lib = library_or_404(&state, id).await?;
    Ok(Json(to_dto(&state, &lib, None).await?))
}

#[derive(Deserialize)]
pub struct LibraryOrder {
    ids: Vec<i64>,
}

impl LibraryOrder {
    /// `400` when an id is listed twice.
    fn check(&self) -> ApiResult<()> {
        let mut seen = HashSet::new();
        match self.ids.iter().find(|id| !seen.insert(**id)) {
            Some(id) => Err(AppError::bad_request(format!("library {id} is listed twice"))),
            None => Ok(()),
        }
    }
}

/// The order libraries are listed in, for everyone who hasn't chosen their
/// own: `ids` lists every library once, or every one the request gets (an
/// app's leaves out audiobook libraries, which keep their places). Answers
/// them in their new order.
pub async fn reorder(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Json(body): Json<LibraryOrder>,
) -> ApiResult<Json<Vec<LibraryDto>>> {
    body.check()?;
    // Checked again as it is written: a library may come or go meanwhile.
    let set = match access::whole_shared_order(&state.db, &admin, &body.ids).await? {
        Some(ids) => set_order(&state.db, &ids).await?,
        None => false,
    };
    if !set {
        return Err(AppError::conflict("the libraries have changed: the order must list each of them once"));
    }
    state.events.send(ServerEvent::LibrariesChanged);
    let libraries = access::shared_order(&state.db, &admin).await?;
    listed(&state, &admin, libraries).await
}

/// `PUT /api/me/libraries/order`: the order the user sees their libraries
/// in, theirs alone: `ids` lists each library they may open once (an app
/// those it gets). Answers them in it.
pub async fn set_my_order(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<LibraryOrder>,
) -> ApiResult<Json<Vec<LibraryDto>>> {
    body.check()?;
    if !access::set_own_order(&state.db, &user, &body.ids).await? {
        return Err(AppError::conflict("your libraries have changed: the order must list each of them once"));
    }
    state.events.send(ServerEvent::OwnLibrariesChanged { user_id: user.id });
    let libraries = access::visible_libraries(&state.db, &user).await?;
    listed(&state, &user, libraries).await
}

/// `DELETE /api/me/libraries/order`: the user sees their libraries in the
/// order everyone does again. Answers them in it.
pub async fn forget_my_order(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Vec<LibraryDto>>> {
    access::forget_own_order(&state.db, &user).await?;
    state.events.send(ServerEvent::OwnLibrariesChanged { user_id: user.id });
    let libraries = access::shared_order(&state.db, &user).await?;
    listed(&state, &user, libraries).await
}

pub async fn remove(State(state): State<AppState>, _admin: AdminUser, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    // Live TV's recordings are deleted one by one, not with the library
    // nothing lists that holds their items.
    let result = sqlx::query("DELETE FROM libraries WHERE id = ? AND kind <> 'recordings'")
        .bind(id)
        .execute(&state.db.write)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::not_found(format!("library {id} not found")));
    }
    state.watcher.reload().await;
    state.events.send(ServerEvent::LibrariesChanged);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
pub struct ScanBody {
    #[serde(default)]
    force: bool,
}

pub async fn scan(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i64>,
    body: Option<Json<ScanBody>>,
) -> ApiResult<StatusCode> {
    library_or_404(&state, id).await?;
    state.scanner.enqueue(id, body.map(|b| b.force).unwrap_or(false));
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
pub struct ForgetDriveBody {
    path: PathBuf,
}

/// `POST /api/libraries/{id}/drives/forget`: a drive in one of the library's
/// folders that won't come back goes, with its titles, which stay as long as
/// it is only away. Never one that is there.
pub async fn forget_drive(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<i64>,
    Json(ForgetDriveBody { path }): Json<ForgetDriveBody>,
) -> ApiResult<StatusCode> {
    let lib = library_or_404(&state, id).await?;
    // Only a path Pley recorded itself is looked at.
    let Some(drive) = drives::recorded(&state.db, &lib).await?.drives.remove(&path) else {
        return Err(AppError::not_found("the library has no such drive"));
    };
    let (folder, kind) = (path.clone(), lib.kind());
    let look = tokio::task::spawn_blocking(move || drives::is_gone(&folder, &drive, kind));
    match tokio::time::timeout(DRIVE_ANSWERS, look).await {
        Ok(Ok(true)) => {}
        Ok(Ok(false)) => return Err(AppError::conflict("the drive is there, or its folder can't be read")),
        Ok(Err(err)) => return Err(anyhow::Error::from(err).into()),
        Err(_) => return Err(AppError::conflict("the drive's folder doesn't answer")),
    }
    tracing::info!("library {id}: the drive at {} is forgotten; its titles go", path.display());
    state.scanner.forget_drive(&lib, &path).await?;
    state.diagnostics.outdate().await;
    Ok(StatusCode::ACCEPTED)
}

pub async fn scan_all(State(state): State<AppState>, _admin: AdminUser) -> ApiResult<StatusCode> {
    state.scanner.enqueue_all(false).await?;
    Ok(StatusCode::ACCEPTED)
}

/// A library's cover, as `GET /api/libraries/{id}/artwork/cover` and a
/// change to it answer.
#[derive(Serialize)]
pub struct LibraryCover {
    /// What it is: `custom` for an administrator's picture, `drawn` for one
    /// Pley drew from the library's titles, `none` for neither.
    kind: &'static str,
    /// The picture, at a version that changes with what it shows. Left out
    /// when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

/// Library `id`'s cover as `admin` sees it.
async fn cover_detail(state: &AppState, admin: &AuthUser, id: i64) -> ApiResult<Json<LibraryCover>> {
    let cover = library_cover::cover_of(state, admin, id).await?;
    Ok(Json(LibraryCover {
        kind: match &cover {
            Some(cover) if cover.uploaded() => "custom",
            Some(_) => "drawn",
            None => "none",
        },
        url: cover.map(|cover| format!("/api/libraries/{id}/images/cover?v={}", cover.version)),
    }))
}

/// `GET /api/libraries/{id}/artwork/cover`: what the library's cover is, and
/// where, for the administrator who sets it. Not part of a library as lists
/// carry it: Pley's own apps draw none.
pub async fn cover(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<LibraryCover>> {
    library_or_404(&state, id).await?;
    cover_detail(&state, &admin, id).await
}

/// `POST /api/libraries/{id}/artwork/cover/upload`: a picture (the raw body)
/// as the library's cover, cut to a cover's shape
/// ([`library_cover::store_upload`]).
pub async fn upload_cover(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Path(id): Path<i64>,
    body: Bytes,
) -> ApiResult<Json<LibraryCover>> {
    library_or_404(&state, id).await?;
    let blob = library_cover::store_upload(&state, body).await?;
    library_cover::set_custom(&state.db, id, Some(&blob)).await?;
    state.events.send(ServerEvent::LibraryChanged { library_id: id });
    cover_detail(&state, &admin, id).await
}

/// `DELETE /api/libraries/{id}/artwork/cover`: back to the drawn cover, from
/// an uploaded one.
pub async fn reset_cover(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<LibraryCover>> {
    library_or_404(&state, id).await?;
    library_cover::set_custom(&state.db, id, None).await?;
    state.events.send(ServerEvent::LibraryChanged { library_id: id });
    cover_detail(&state, &admin, id).await
}

/// Library artwork: `GET /api/libraries/{id}/images/cover`, its cover
/// ([`library_cover`]) as the one asking sees it, an administrator's picture
/// or one Pley drew from the titles they may see, resized to `w` when asked.
pub async fn image(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, kind)): Path<(i64, String)>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    if kind != "cover" {
        return Err(AppError::not_found("unknown image kind"));
    }
    let width = query.get("w").and_then(|w| w.parse::<u32>().ok()).filter(|w| *w > 0);
    let cover = library_cover::cover_of(&state, &user, id).await?.ok_or_else(|| AppError::not_found("no artwork"))?;
    let picture = library_cover::picture(&state, &cover).await?.ok_or_else(|| AppError::not_found("no artwork"))?;
    // Kept for good only at the address of the cover it is, whole: a drawn
    // one changes with the titles, and an older address answers with today's.
    let versioned = picture.whole && query.get("v") == Some(&cover.version);
    super::collections::serve_file(&state, &picture.path, width, versioned, &headers).await
}

#[derive(Serialize)]
pub struct ItemsPage {
    total: i64,
    items: Vec<ItemSummary>,
}

/// A tag for a library listing as `user` sees it, from what it depends on:
/// the versions of the library's items and of the user's watch state (bumped
/// by triggers on every change), the user's age limit, the query, and this
/// server process (a newer version may answer differently).
async fn listing_etag(state: &AppState, user: &AuthUser, library_id: i64, query: &str) -> ApiResult<String> {
    let versions: Vec<(String, i64)> = sqlx::query_as(
        "SELECT scope, version FROM listing_versions
         WHERE (scope = 'library' AND id = ?) OR (scope = 'user' AND id = ?) ORDER BY scope",
    )
    .bind(library_id)
    .bind(user.id)
    .fetch_all(&state.db.read)
    .await?;
    let mut hash = Sha256::new();
    hash.update(format!(
        "{}|{}|{library_id}|{query}|{versions:?}|{}|{:?}",
        env!("CARGO_PKG_VERSION"),
        crate::util::process_epoch(),
        user.id,
        (user.is_admin, user.max_age),
    ));
    Ok(format!("W/\"{}\"", hex::encode(&hash.finalize()[..12])))
}

pub async fn items(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
    uri: axum::http::Uri,
    headers: axum::http::HeaderMap,
) -> ApiResult<Response> {
    let lib = visible_library(&state, &user, id).await?;
    // Unchanged since the browser's copy: say so instead of sending it again
    // (a whole library is several MB of JSON).
    let etag = listing_etag(&state, &user, lib.id, uri.query().unwrap_or_default()).await?;
    let cache = [(header::ETAG, etag.clone()), (header::CACHE_CONTROL, "private, no-cache".to_owned())];
    let fresh = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|tags| tags.split(',').any(|tag| tag.trim() == etag));
    if fresh {
        return Ok((StatusCode::NOT_MODIFIED, cache).into_response());
    }
    let sort = query
        .get("sort")
        .map(|s| SortKey::parse(s).ok_or_else(|| AppError::bad_request(format!("unknown sort '{s}'"))))
        .transpose()?;
    let sort = sort.unwrap_or(SortKey::Title);
    let descending = match query.get("order").map(String::as_str) {
        Some("desc") => true,
        Some("asc") => false,
        _ => matches!(
            sort,
            SortKey::Added
                | SortKey::Rating
                | SortKey::Release
                | SortKey::LastPlayed
                | SortKey::UserRating
                | SortKey::Bitrate
        ),
    };
    let year = query.get("year").and_then(|y| y.parse().ok());
    // An unknown value is refused, not ignored: the listing would hold everything.
    let named = |key: &str, named: fn(&str) -> &'static [&'static str]| -> ApiResult<&'static [&'static str]> {
        match query.get(key).map(|v| v.trim()).filter(|v| !v.is_empty()) {
            None => Ok(&[]),
            Some(v) => match named(v) {
                [] => Err(AppError::bad_request(format!("unknown {key} '{v}'"))),
                found => Ok(found),
            },
        }
    };
    let resolutions = named("resolution", catalog::resolutions_named)?;
    let dynamic_ranges = named("dynamic_range", catalog::dynamic_ranges_named)?;
    let q = LibraryQuery {
        library_id: lib.id,
        kind: listed_kind(&lib, &query)?,
        sort,
        descending,
        genre: query.get("genre").map(String::as_str).filter(|g| !g.is_empty()),
        year,
        watched: query.get("watched").map(|w| truthy(w)),
        resolutions,
        dynamic_ranges,
        offset: query.get("offset").and_then(|o| o.parse().ok()).unwrap_or(0),
        limit: query.get("limit").and_then(|l| l.parse().ok()),
    };
    let (rows, total) = catalog::library_items(&state.db, user.id, &q).await?;
    // Library grids show posters: the other pictures are left out.
    let summaries = wants_summaries(&query);
    let mut items: Vec<ItemSummary> = rows
        .iter()
        .map(|r| catalog::ItemSummary { backdrop_url: None, thumb_url: None, ..r.to_summary_with(summaries) })
        .collect();
    // The posters say what the files are like.
    let mut media = catalog::media_summaries(&state.db, &items, q.files()).await?;
    for item in &mut items {
        item.media = media.remove(&item.id);
    }
    Ok((cache, Json(ItemsPage { total, items })).into_response())
}

/// The kind of item a listing of `lib` holds: its titles, or, in a music
/// library asked for `kind=album`, its albums. Any other kind is refused.
fn listed_kind(lib: &LibraryRow, query: &HashMap<String, String>) -> ApiResult<&'static str> {
    let top = lib.listed_kind();
    match query.get("kind").map(|k| k.trim()).filter(|k| !k.is_empty()) {
        None => Ok(top),
        Some(k) if k == top => Ok(top),
        Some("movie") if lib.is_mixed() => Ok("movie"),
        Some("show") if lib.is_mixed() => Ok("show"),
        Some("album") if lib.kind() == LibraryKind::Music => Ok("album"),
        Some(k) => Err(AppError::bad_request(format!("this library lists no '{k}'"))),
    }
}

pub async fn filters(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<Json<serde_json::Value>> {
    let lib = visible_library(&state, &user, id).await?;
    let kind = listed_kind(&lib, &query)?;
    let ((genres, years), media) = tokio::try_join!(
        catalog::library_filters(&state.db, user.id, lib.id, kind),
        catalog::media_filters(&state.db, user.id, lib.id, kind),
    )?;
    Ok(Json(serde_json::json!({
        "genres": genres,
        "years": years,
        "resolutions": media.resolutions,
        "dynamic_ranges": media.dynamic_ranges,
    })))
}

#[derive(Serialize)]
pub struct Hub {
    pub key: String,
    pub title: String,
    pub library_id: Option<i64>,
    /// The collections a row of collections shows (several when it's
    /// collections of one title from different libraries); empty for the
    /// others.
    pub collection_ids: Vec<i64>,
    pub items: Vec<ItemSummary>,
}

impl Hub {
    pub fn of_row(row: crate::rows::Row, summaries: bool) -> Hub {
        Hub {
            key: row.key,
            title: row.title,
            library_id: row.library_id,
            collection_ids: row.collection_ids,
            items: row.items.iter().map(|r| r.to_summary_with(summaries)).collect(),
        }
    }
}

#[derive(Serialize)]
pub struct Hubs {
    pub hubs: Vec<Hub>,
}

pub async fn hubs(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<Hubs>> {
    let lib = visible_library(&state, &user, id).await?;
    let language = i18n::for_user(&state.db, user.id, &state.settings.get().language, &headers).await?;
    let kind = lib.kind();
    let db = &state.db;
    let hub = |key: &str, title: &str, rows: Vec<catalog::ItemRow>| Hub {
        key: format!("{key}:{id}"),
        title: i18n::t(language, title),
        library_id: Some(id),
        collection_ids: Vec::new(),
        items: rows.iter().map(|r| r.to_summary()).collect(),
    };
    let mut hubs = match kind {
        // Music and audiobooks have no collections: their rows are
        // built in.
        LibraryKind::Music | LibraryKind::Audiobooks => {
            let (continuing, added) = tokio::try_join!(
                async {
                    match kind {
                        LibraryKind::Audiobooks => catalog::continue_listening(db, user.id, Some(lib.id), 20).await,
                        _ => Ok(Vec::new()),
                    }
                },
                catalog::recently_added(db, user.id, &lib, crate::rows::ROW_SIZE as i64),
            )?;
            let added_title =
                if kind == LibraryKind::Music { "hubs.recentlyAddedAlbums" } else { "hubs.recentlyAddedBooks" };
            vec![
                hub("continue_listening", "hubs.continueListening", continuing),
                hub("recently_added", added_title, added),
            ]
        }
        // Movies and TV: Continue Watching, then the collections that are
        // rows here.
        LibraryKind::Movies | LibraryKind::Shows => {
            let (continuing, rows) = tokio::try_join!(
                catalog::continue_watching(db, user.id, Some(lib.id), 20),
                crate::rows::recommended(db, &user, &lib, language),
            )?;
            let mut hubs = vec![hub("continue_watching", "hubs.continueWatching", continuing)];
            hubs.extend(rows.into_iter().map(|row| Hub::of_row(row, false)));
            hubs
        }
    };
    hubs.retain(|h| !h.items.is_empty());
    Ok(Json(Hubs { hubs }))
}

#[cfg(test)]
mod tests {
    use sqlx::Sqlite;
    use sqlx::pool::PoolConnection;
    use tokio::task::JoinHandle;

    use super::*;
    use crate::library::list_libraries;

    const INTERVAL: i64 = 3600;

    async fn server(dir: &std::path::Path) -> AppState {
        let mut config = crate::config::Config::for_data_dir(dir);
        config.transcoder_path = Some(dir.join("no-transcoder-in-tests"));
        AppState::init(config).await.unwrap()
    }

    /// Adds a movie library up to where it can be listed and its first scan
    /// isn't queued yet: the rest waits for the writer, which is the answer's.
    async fn half_added(state: &AppState, folder: String) -> (JoinHandle<ApiResult<i64>>, PoolConnection<Sqlite>) {
        let mut writer = state.db.write.acquire().await.unwrap();
        let adding = tokio::spawn({
            let state = state.clone();
            async move { add(&state, "Films", LibraryKind::Movies, &[folder], None, true).await }
        });
        // Its folder is looked at before it asks for the writer: until it
        // has, the writer comes back with nothing listed.
        for _ in 0..1000 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            // Next for the writer, after the library is in and before its
            // collections are.
            let next = tokio::spawn({
                let db = state.db.clone();
                async move { db.write.acquire().await.unwrap() }
            });
            tokio::task::yield_now().await;
            drop(writer);
            writer = next.await.unwrap();
            if !list_libraries(&state.db).await.unwrap().is_empty() {
                assert!(!adding.is_finished());
                return (adding, writer);
            }
        }
        panic!("the library wasn't added");
    }

    async fn scans_done(state: &AppState) {
        for _ in 0..400 {
            if state.scanner.statuses().is_empty() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        panic!("scan did not finish");
    }

    #[tokio::test]
    async fn a_library_is_scanned_once_whenever_the_periodic_scan_looks_as_it_is_added() {
        let (data, media) = (crate::testing::tempdir(), crate::testing::tempdir());
        let state = server(data.path()).await;
        let mut events = state.events.subscribe();
        let (adding, writer) = half_added(&state, media.path().to_string_lossy().into_owned()).await;

        // Before its first scan is queued.
        let listed = list_libraries(&state.db).await.unwrap();
        assert!(state.scanner.due(&listed[0], INTERVAL), "never scanned");
        state.watcher.scan_due(listed.clone(), INTERVAL).await;
        assert!(state.scanner.statuses().is_empty(), "whoever adds it queues its scan");
        // While it's queued.
        drop(writer);
        let id = adding.await.unwrap().unwrap();
        state.watcher.scan_due(listed.clone(), INTERVAL).await;
        // Listed before its scan, looked at after.
        scans_done(&state).await;
        state.watcher.scan_due(listed, INTERVAL).await;
        assert!(state.scanner.statuses().is_empty(), "just scanned");

        let mut scans = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let ServerEvent::ScanFinished { library_id, .. } = event {
                scans.push(library_id);
            }
        }
        assert_eq!(scans, [id]);
    }

    /// As when whoever adds it closes the connection meanwhile.
    #[tokio::test]
    async fn a_library_whose_adding_was_cut_short_is_left_to_the_periodic_scan() {
        let (data, media) = (crate::testing::tempdir(), crate::testing::tempdir());
        let state = server(data.path()).await;
        let (adding, writer) = half_added(&state, media.path().to_string_lossy().into_owned()).await;
        adding.abort();
        assert!(adding.await.unwrap_err().is_cancelled());
        drop(writer);

        state.watcher.scan_due(list_libraries(&state.db).await.unwrap(), INTERVAL).await;
        scans_done(&state).await;
        assert!(list_libraries(&state.db).await.unwrap()[0].walked_at.is_some());
    }
}
