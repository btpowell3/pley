//! Libraries: folders of movies, shows, music or audiobooks that are scanned
//! into items.

pub mod drives;
pub mod gone;
pub mod merge;
mod mixed;
pub mod nfo;
pub mod parse;
pub mod scanner;
pub mod scope;
mod shows;
pub mod sidecar;
pub mod walk;
pub mod watcher;

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::db::Db;

/// The order an audiobook's parts play in, as SQL over `items`: by disc,
/// by number, then by their files' names with the numbers in them read as
/// numbers (`Part 2` before `Part 10`), which is a part's `sort_title`
/// (see [`parse::AudiobookName::part_sort`]).
macro_rules! part_order {
    () => {
        "disc, idx IS NULL, idx, sort_title"
    };
}
pub(crate) use part_order;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryKind {
    Movies,
    Shows,
    Music,
    /// Books read aloud: each a top-level `audiobook` with its files as
    /// `part`s.
    Audiobooks,
}

/// The rule for one folder of a mixed video library. Only the scanner
/// needs to resolve Auto. Items always have a concrete type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderKind {
    Auto,
    Movies,
    Shows,
}

impl FolderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FolderKind::Auto => "auto",
            FolderKind::Movies => "movies",
            FolderKind::Shows => "shows",
        }
    }
}

impl LibraryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LibraryKind::Movies => "movies",
            LibraryKind::Shows => "shows",
            LibraryKind::Music => "music",
            LibraryKind::Audiobooks => "audiobooks",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "movies" => Some(LibraryKind::Movies),
            "shows" => Some(LibraryKind::Shows),
            "music" => Some(LibraryKind::Music),
            "audiobooks" => Some(LibraryKind::Audiobooks),
            _ => None,
        }
    }

    /// Item kind listed at the top level of a library of this kind.
    pub fn top_level_kind(self) -> &'static str {
        match self {
            LibraryKind::Movies => "movie",
            LibraryKind::Shows => "show",
            LibraryKind::Music => "artist",
            LibraryKind::Audiobooks => "audiobook",
        }
    }

    /// Whether the library holds sound alone: music or audiobooks, whose
    /// files are audio, with no subtitles, samples or bonus material.
    pub fn is_audio(self) -> bool {
        matches!(self, LibraryKind::Music | LibraryKind::Audiobooks)
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct LibraryRow {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub paths: String,
    pub created_at: i64,
    /// When it was last scanned, whole or where it changed.
    pub scanned_at: Option<i64>,
    /// When it was last scanned whole, which the periodic scan goes by.
    pub walked_at: Option<i64>,
    /// A Plex import is bringing Plex's labels to its titles: a profile with
    /// labels it never sees doesn't see it until then (`crate::access`).
    pub labels_pending: bool,
    /// Pley makes collections from TMDB in it (a movie library's), unless an
    /// administrator turned that off for another tool to make them.
    pub tmdb_collections: bool,
    /// The cover an administrator uploaded for it, a blob; without one Pley
    /// draws a cover from its titles ([`crate::library_cover`]).
    pub custom_cover: Option<String>,
}

impl LibraryRow {
    pub fn kind(&self) -> LibraryKind {
        LibraryKind::parse(&self.kind).unwrap_or(LibraryKind::Movies)
    }

    /// Legacy clients still see a regular video library. Only mixed
    /// libraries store pairs of folder and kind in place of plain paths.
    pub fn mixed_folders(&self) -> Option<Vec<(PathBuf, FolderKind)>> {
        // Plain path lists are the common case. Avoid a failed parse for every listing.
        if !self.paths.starts_with("[[") {
            return None;
        }
        serde_json::from_str::<Vec<(PathBuf, FolderKind)>>(&self.paths).ok().filter(|v| !v.is_empty())
    }

    pub fn is_mixed(&self) -> bool {
        self.mixed_folders().is_some()
    }

    pub fn listed_kind(&self) -> &'static str {
        if self.is_mixed() { "video" } else { self.kind().top_level_kind() }
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        if let Some(folders) = self.mixed_folders() {
            return folders.into_iter().map(|(root, _)| root).collect();
        }
        serde_json::from_str::<Vec<String>>(&self.paths).unwrap_or_default().into_iter().map(PathBuf::from).collect()
    }

    /// Whether one of the library's folders holds `path`.
    pub fn holds(&self, path: &Path) -> bool {
        self.paths().iter().any(|root| path.starts_with(root))
    }
}

/// The longest path a tool names to have only that scanned again.
const MOST_NAMED_PATH: usize = 4096;

/// A path a tool names to have only that scanned again, as tools that put a
/// title in its folder name it through the compatibility APIs: `None` when
/// it is too long or goes up a folder with `..`, which a library's folders
/// can't be trusted to hold.
pub fn named_path(path: &str) -> Option<PathBuf> {
    let path = PathBuf::from(path);
    (!path.as_os_str().is_empty() && path.as_os_str().len() <= MOST_NAMED_PATH)
        .then_some(path)
        .filter(|path| !path.components().any(|part| part == Component::ParentDir))
}

/// The kind of Live TV's recordings library: kept apart from every list of
/// libraries, by-id route and scan (see [`recordings_library`]).
pub const RECORDINGS: &str = "recordings";

/// A library, unless it's the recordings library, which is Live TV's alone.
pub async fn get_library(db: &Db, id: i64) -> sqlx::Result<Option<LibraryRow>> {
    sqlx::query_as(
        "SELECT id, name, kind, paths, created_at, scanned_at, walked_at, labels_pending, tmdb_collections,
                custom_cover
         FROM libraries WHERE id = ? AND kind <> 'recordings'",
    )
    .bind(id)
    .fetch_optional(&db.read)
    .await
}

/// Music and audiobook libraries whose Recently Added is a row on Home,
/// with its place among Home's rows (see `crate::rows`).
pub async fn home_positions(db: &Db) -> sqlx::Result<Vec<(i64, i64)>> {
    sqlx::query_as("SELECT id, home_position FROM libraries WHERE home_position IS NOT NULL ORDER BY home_position, id")
        .fetch_all(&db.read)
        .await
}

/// Every library, in the order administrators chose (see [`set_order`]),
/// less the recordings library.
pub async fn list_libraries(db: &Db) -> sqlx::Result<Vec<LibraryRow>> {
    sqlx::query_as(
        "SELECT id, name, kind, paths, created_at, scanned_at, walked_at, labels_pending, tmdb_collections,
                custom_cover
         FROM libraries WHERE kind <> 'recordings' ORDER BY position, name COLLATE NOCASE, id",
    )
    .fetch_all(&db.read)
    .await
}

/// The id of the library Live TV's recordings are items of, made the first
/// time it's asked for: one per server, with no folders (nothing scans it;
/// the recorder adds each recording as it's done), never listed.
pub async fn recordings_library(db: &Db) -> sqlx::Result<i64> {
    if let Some(id) = sqlx::query_scalar("SELECT id FROM libraries WHERE kind = 'recordings' ORDER BY id LIMIT 1")
        .fetch_optional(&db.read)
        .await?
    {
        return Ok(id);
    }
    let mut tx = db.write.begin().await?;
    // Made under the one writer: two asking at once make one.
    if let Some(id) = sqlx::query_scalar("SELECT id FROM libraries WHERE kind = 'recordings' ORDER BY id LIMIT 1")
        .fetch_optional(&mut *tx)
        .await?
    {
        return Ok(id);
    }
    let id = sqlx::query_scalar(
        "INSERT INTO libraries (id, name, kind, paths, created_at, position, tmdb_collections)
         VALUES ((SELECT last + 1 FROM library_ids), 'Live TV recordings', 'recordings', '[]', ?, 0, 0) RETURNING id",
    )
    .bind(crate::util::now())
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id)
}

/// Lists the libraries in the order of `ids`, the same for every user.
/// `false`, and nothing changes, unless `ids` are the libraries there are,
/// each once.
pub async fn set_order(db: &Db, ids: &[i64]) -> sqlx::Result<bool> {
    // Checked and written under the one writer: no library comes or goes
    // in between.
    let mut tx = db.write.begin().await?;
    let mut current: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM libraries WHERE kind <> 'recordings'").fetch_all(&mut *tx).await?;
    let mut listed = ids.to_vec();
    current.sort_unstable();
    listed.sort_unstable();
    if listed != current {
        return Ok(false);
    }
    for (position, id) in ids.iter().enumerate() {
        sqlx::query("UPDATE libraries SET position = ? WHERE id = ?")
            .bind(position as i64)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use sqlx::migrate::Migrator;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePool};

    use super::*;

    fn names(libraries: Vec<LibraryRow>) -> Vec<String> {
        libraries.into_iter().map(|l| l.name).collect()
    }

    /// Libraries from before their order was stored keep the order they were
    /// listed in: by name.
    #[tokio::test]
    async fn libraries_keep_their_order_through_the_upgrade() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        // A database made by a version that listed libraries by name.
        let older = dir.path().join("older");
        std::fs::create_dir(&older).unwrap();
        for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/migrations")).unwrap().flatten() {
            if entry.file_name().to_string_lossy().as_ref() < "0020" {
                std::fs::copy(entry.path(), older.join(entry.file_name())).unwrap();
            }
        }
        let pool = SqlitePool::connect_with(SqliteConnectOptions::new().filename(&path).create_if_missing(true))
            .await
            .unwrap();
        Migrator::new(older.as_path()).await.unwrap().run(&pool).await.unwrap();
        for (id, name) in [(1, "TV"), (2, "movies"), (3, "Anime"), (4, "Music")] {
            sqlx::query("INSERT INTO libraries (id, name, kind, created_at) VALUES (?, ?, 'movies', 0)")
                .bind(id)
                .bind(name)
                .execute(&pool)
                .await
                .unwrap();
        }
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        assert_eq!(names(list_libraries(&db).await.unwrap()), ["Anime", "movies", "Music", "TV"]);
        // Kept as their places, not worked out from their names: a library
        // renamed afterwards stays where it was.
        sqlx::query("UPDATE libraries SET name = 'Zoo' WHERE id = 3").execute(&db.write).await.unwrap();
        assert_eq!(names(list_libraries(&db).await.unwrap()), ["Zoo", "movies", "Music", "TV"]);
        sqlx::query("UPDATE libraries SET name = 'Anime' WHERE id = 3").execute(&db.write).await.unwrap();
        assert!(set_order(&db, &[4, 3, 2, 1]).await.unwrap());
        assert_eq!(names(list_libraries(&db).await.unwrap()), ["Music", "Anime", "movies", "TV"]);
        assert!(!set_order(&db, &[4, 3, 2]).await.unwrap(), "every library");
        assert!(!set_order(&db, &[4, 3, 2, 1, 5]).await.unwrap(), "only libraries");
        assert_eq!(names(list_libraries(&db).await.unwrap()), ["Music", "Anime", "movies", "TV"]);
        db.close().await;
    }
}
