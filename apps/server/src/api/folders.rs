//! Browse indexed videos only. Folder names come from files the viewer may
//! see, never from a directory listing or the server's absolute paths.

use std::path::{Component, MAIN_SEPARATOR, MAIN_SEPARATOR_STR, Path};

use axum::Json;
use axum::extract::{Path as Route, Query, State};
use serde::{Deserialize, Serialize};

use crate::auth::AuthUser;
use crate::catalog::{self, ItemSummary, ME_CTE, VISIBLE, VISIBLE_ITEMS};
use crate::error::{ApiResult, AppError};
use crate::state::AppState;
use crate::util::path_str;

#[derive(Deserialize)]
pub struct Location {
    #[serde(default)]
    folder: String,
    #[serde(default)]
    offset: u32,
}

#[derive(Serialize)]
pub struct Folder {
    name: String,
    key: String,
}

#[derive(Default, Serialize)]
pub struct Contents {
    folders: Vec<Folder>,
    items: Vec<ItemSummary>,
    more: bool,
    parent: Option<String>,
}

const PAGE: usize = 200;

/// The first component is the index of a configured root. The rest are
/// individual folder names, separated by / on every platform.
pub async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Route(id): Route<i64>,
    Query(location): Query<Location>,
) -> ApiResult<Json<Contents>> {
    let lib = super::libraries::visible_library(&state, &user, id).await?;
    let invalid = || AppError::bad_request("invalid library folder");
    if !lib.is_mixed() || location.folder.len() > 4096 {
        return Err(invalid());
    }
    let roots = lib.paths();
    let mut out = Contents::default();
    // Start with the files in the requested path range, even before
    // SQLite has statistics for a new library. A folder containing only
    // hidden titles must not give away even its name.
    let visible = format!(
        "FROM media_files f CROSS JOIN ({VISIBLE_ITEMS}) ON i.id = f.item_id
         WHERE f.path >= ? AND f.path < ? AND f.library_id = ? AND i.library_id = f.library_id
           AND i.kind IN ('movie','episode') AND {VISIBLE}"
    );
    if location.folder.is_empty() && roots.len() > 1 {
        let exists = format!("{ME_CTE} SELECT EXISTS(SELECT 1 {visible})");
        for (index, root) in roots.iter().enumerate() {
            let prefix = path_str(&root.join(""));
            let found: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(exists.as_str()))
                .bind(user.id)
                .bind(&prefix)
                .bind(format!("{prefix}{}", char::MAX))
                .bind(id)
                .fetch_one(&state.db.read)
                .await?;
            if found {
                let name =
                    root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| lib.name.clone());
                out.folders.push(Folder { name, key: index.to_string() });
            }
        }
        let offset = location.offset as usize;
        out.more = out.folders.len() > offset.saturating_add(PAGE);
        out.folders = out.folders.into_iter().skip(offset).take(PAGE).collect();
        return Ok(Json(out));
    }

    let key = if location.folder.is_empty() { "0" } else { &location.folder };
    if !location.folder.is_empty() {
        let parent = key.rsplit_once('/').map_or("", |(parent, _)| parent);
        out.parent = Some(if roots.len() == 1 && parent == "0" { String::new() } else { parent.to_owned() });
    }
    let mut parts = key.split('/');
    let index = parts.next().and_then(|p| p.parse::<usize>().ok()).ok_or_else(invalid)?;
    let mut dir = roots.get(index).ok_or_else(invalid)?.clone();
    for part in parts {
        if part.contains(['\0', MAIN_SEPARATOR])
            || !matches!(Path::new(part).components().next(), Some(Component::Normal(_)))
        {
            return Err(invalid());
        }
        dir.push(part);
    }
    let prefix = path_str(&dir.join(""));
    let sql = format!(
        "{ME_CTE}, files AS (SELECT i.id, i.sort_title, substr(f.path, ?) AS tail {visible}),
         children AS (SELECT id, sort_title, NULLIF(substr(tail, 1, instr(tail, ?) - 1), '') AS folder FROM files)
         SELECT DISTINCT folder, CASE WHEN folder IS NULL THEN id END AS item,
                CASE WHEN folder IS NULL THEN sort_title END AS title
         FROM children ORDER BY folder IS NULL, folder COLLATE NOCASE, folder, title, item LIMIT ? OFFSET ?"
    );
    let rows: Vec<(Option<String>, Option<i64>, Option<String>)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(user.id)
        .bind(prefix.chars().count() as i64 + 1)
        .bind(&prefix)
        .bind(format!("{prefix}{}", char::MAX))
        .bind(id)
        .bind(MAIN_SEPARATOR_STR)
        .bind(PAGE as i64 + 1)
        .bind(i64::from(location.offset))
        .fetch_all(&state.db.read)
        .await?;
    out.more = rows.len() > PAGE;
    let mut ids = Vec::new();
    for (folder, item, _) in rows.into_iter().take(PAGE) {
        if let Some(name) = folder {
            out.folders.push(Folder { key: format!("{key}/{name}"), name });
        } else if let Some(id) = item {
            ids.push(id);
        }
    }
    out.items = catalog::items_by_ids(&state.db, user.id, &ids).await?.iter().map(|i| i.to_summary()).collect();
    Ok(Json(out))
}
