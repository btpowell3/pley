//! SQLite access. Writes go through a single-connection pool so they never
//! contend for the write lock; reads use a separate read-only pool (WAL mode
//! lets them run concurrently with the writer).
//!
//! Whoever holds the writer holds up every other write (progress reports,
//! logins, settings), and those fail after the 60 s acquire timeout: work out
//! what to write first (reading through `read`, computing in
//! `spawn_blocking`), then write it in short transactions, as the scanner
//! does.

use std::path::Path;
use std::str::FromStr;
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use anyhow::Context;
use sqlx::migrate::Migrator;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous};

/// The schema, brought up to date when the database is opened.
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

#[derive(Clone)]
pub struct Db {
    pub read: SqlitePool,
    pub write: SqlitePool,
    /// What search keeps in memory of the library (see [`crate::search`]).
    pub search: Arc<crate::search::Index>,
    /// When the query planner's statistics last changed (see [`Db::optimize`]).
    analyzed: Arc<Mutex<Instant>>,
}

impl Db {
    pub async fn open(path: &Path) -> anyhow::Result<Self> {
        count_no_memory();
        let base = SqliteConnectOptions::from_str("sqlite://")?
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(30))
            .foreign_keys(true)
            .pragma("cache_size", "-32768")
            .pragma("mmap_size", "268435456")
            .pragma("temp_store", "memory");

        let write = SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            .acquire_timeout(Duration::from_secs(60))
            .connect_with(base.clone())
            .await?;
        backup_before_upgrade(&write, path).await?;
        let left_out = fill_before_migrations(&write).await?;
        MIGRATOR.run(&write).await?;
        if let Some(filled) = left_out {
            fill_after_migrations(&write, filled).await;
        }
        // Before any reader opens, for the statistics it reads as it does.
        analyze(&write).await;

        let analyzed = Arc::new(Mutex::new(Instant::now()));
        let readers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(4, 16) as u32;
        let read = SqlitePoolOptions::new()
            .max_connections(readers)
            .acquire_timeout(Duration::from_secs(30))
            .before_acquire({
                let analyzed = analyzed.clone();
                // A connection reads the planner's statistics once, as it opens: one opened before they last
                // changed is closed, and another opened in its place. One connecting as they change may read
                // the old ones and be dated after: it keeps them until the pool retires it, as every reader
                // did before. Closing those too would close every reader opened for a while after.
                move |_, opened| {
                    let current = opened.age < analyzed.lock().unwrap().elapsed();
                    Box::pin(async move { Ok(current) })
                }
            })
            .connect_with(base.read_only(true))
            .await?;
        Ok(Self { read, write, search: Arc::default(), analyzed })
    }

    /// Refreshes the query planner's statistics where a table has grown or
    /// shrunk a lot (run as scans write, and after), and has the readers
    /// take them up. Without it a library scanned when nearly empty keeps
    /// the counts of then, and the planner reads every movie to search for
    /// a word.
    pub async fn optimize(&self) {
        let before = statistics(&self.write).await;
        analyze(&self.write).await;
        if statistics(&self.write).await != before {
            *self.analyzed.lock().unwrap() = Instant::now();
        }
    }

    pub async fn close(&self) {
        self.read.close().await;
        self.write.close().await;
    }
}

/// Has SQLite not count the memory it uses, which nothing here asks for. The
/// count has one lock for the whole process, which its connections take as
/// they allocate: with it, sixteen people opening a library at once are
/// answered more slowly than one after the other.
fn count_no_memory() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: this option takes an int. The server's first connection is
        // opened after this; where a test opened one itself, SQLite has
        // started and refuses the option.
        let answer = unsafe { libsqlite3_sys::sqlite3_config(libsqlite3_sys::SQLITE_CONFIG_MEMSTATUS, 0i32) };
        if answer != libsqlite3_sys::SQLITE_OK {
            tracing::warn!("SQLite still counts its memory, and is slower with many at once: error {answer}");
        }
    });
}

/// Analyzes the tables whose statistics are missing or far off, of every
/// table: plain `PRAGMA optimize` looks only at those the writer has read
/// from, and a scan mostly writes. A table is analyzed again only once its
/// rows have grown or shrunk tenfold, or an index of it has no statistics
/// (one a migration added), and then all of it is read (a few tenths of a
/// second for a million rows): seldom, as a library is first scanned.
/// SQLite's sample of it would be quicker, and may be far off.
async fn analyze(write: &SqlitePool) {
    if let Err(e) = sqlx::query("PRAGMA optimize = 0x10002").execute(write).await {
        tracing::warn!("the query planner's statistics weren't refreshed: {e}");
    }
}

/// The planner's statistics, unless there are none yet.
async fn statistics(write: &SqlitePool) -> Option<Vec<(String, Option<String>, Option<String>)>> {
    sqlx::query_as("SELECT tbl, idx, stat FROM sqlite_stat1 ORDER BY tbl, idx").fetch_all(write).await.ok()
}

/// The full-text indexes: made from `items` and `people` alone, so backups
/// leave them empty (see `backup.rs`).
pub(crate) const SEARCH_INDEXES: [&str; 3] = ["items_fts", "people_fts", "items_summary_fts"];

/// The `user_version` of a backup that left [`SEARCH_INDEXES`] empty, which
/// Pley fills when it opens it. Pley's schema goes by its migrations, and
/// leaves `user_version` at 0 otherwise.
pub(crate) const INDEXES_LEFT_OUT: i64 = 1;

/// Fills the indexes a restored backup left empty that `items` and `people`
/// keep up to date with "delete" commands, before migrations run: a
/// migration that changed or deleted a row would fail on an index without
/// it ("database disk image is malformed"). Their own `rebuild` fills them
/// from those tables, whatever their version. `None` when the database
/// isn't such a backup, else whether both were filled.
async fn fill_before_migrations(write: &SqlitePool) -> anyhow::Result<Option<bool>> {
    let version: i64 = sqlx::query_scalar("PRAGMA user_version").fetch_one(write).await?;
    if version != INDEXES_LEFT_OUT {
        return Ok(None);
    }
    let mut filled = true;
    for index in ["items_fts", "people_fts"] {
        filled &= fill(write, index, &[&format!("INSERT INTO {index}({index}) VALUES ('rebuild')")]).await;
    }
    Ok(Some(filled))
}

/// Fills the summaries' index of a restored backup once migrations have
/// run, as the latest one defines it (0074), and drops the backup's mark
/// when every index is filled (`filled`: the other two were). One that
/// can't be filled leaves the mark, so all are filled again at the next
/// start: Pley runs meanwhile, its search finding less. A few seconds for a
/// large library, once.
async fn fill_after_migrations(write: &SqlitePool, filled: bool) {
    // A migration may have added rows: the index is emptied first.
    let summaries = fill(
        write,
        "items_summary_fts",
        &[
            "INSERT INTO items_summary_fts(items_summary_fts) VALUES ('delete-all')",
            "INSERT INTO items_summary_fts(rowid, title, original_title, tagline, summary)
                 SELECT id, title, original_title, tagline, summary FROM items_summary_words
                 WHERE kind IN ('movie', 'show') AND (tagline IS NOT NULL OR summary IS NOT NULL)",
        ],
    )
    .await;
    if filled
        && summaries
        && let Err(e) = sqlx::query("PRAGMA user_version = 0").execute(write).await
    {
        tracing::error!("could not mark the search indexes as filled: {e}");
    }
}

/// Runs `statements` to fill `index`, in one transaction, and says how it
/// went in the log. Whether it was filled.
async fn fill(write: &SqlitePool, index: &str, statements: &[&str]) -> bool {
    let started = std::time::Instant::now();
    let filled = async {
        let mut tx = write.begin().await?;
        for statement in statements {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string())).execute(&mut *tx).await?;
        }
        tx.commit().await
    };
    match filled.await {
        Ok(()) => {
            tracing::info!("search index {index} rebuilt in {} ms", started.elapsed().as_millis());
            true
        }
        Err(e) => {
            tracing::error!("search index {index} wasn't rebuilt, search finds less: {e}");
            false
        }
    }
}

/// Copies an existing database to `backups/` before migrations change it:
/// nothing else could undo a migration that went wrong. pley doesn't upgrade
/// a database it could not copy.
async fn backup_before_upgrade(write: &SqlitePool, path: &Path) -> anyhow::Result<()> {
    let migrated: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(write)
    .await?;
    if !migrated {
        // A new database: nothing to keep.
        return Ok(());
    }
    let applied: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success").fetch_all(write).await?;
    let pending = MIGRATOR.iter().any(|m| m.migration_type.is_up_migration() && !applied.contains(&m.version));
    if applied.is_empty() || !pending {
        return Ok(());
    }
    let dir = path.parent().unwrap_or(Path::new("")).join("backups");
    // Logged by write_checked; the name says why it was made.
    crate::backup::write_checked(write, &dir, crate::backup::BEFORE_UPGRADE)
        .await
        .context("could not back up the database before upgrading it")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use sqlx::ConnectOptions;

    use super::*;

    async fn versions(path: &Path) -> Vec<i64> {
        let mut conn = SqliteConnectOptions::new().filename(path).read_only(true).connect().await.unwrap();
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version").fetch_all(&mut conn).await.unwrap()
    }

    /// Live TV's sources are rebuilt to take HDHomeRun tuners (0077): their
    /// channels, favorites and ids stay as they were.
    #[tokio::test]
    async fn live_sources_keep_their_channels_through_the_hdhomerun_upgrade() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let older = dir.path().join("older");
        std::fs::create_dir(&older).unwrap();
        for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/migrations")).unwrap().flatten() {
            if entry.file_name().to_string_lossy().as_ref() < "0077" {
                std::fs::copy(entry.path(), older.join(entry.file_name())).unwrap();
            }
        }
        let options = SqliteConnectOptions::new().filename(&path).create_if_missing(true).foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        Migrator::new(older.as_path()).await.unwrap().run(&pool).await.unwrap();
        // Source 3 was deleted: the next one made is 4 still, not 3 again.
        for (id, uid) in [(2, "aaaaaa"), (3, "bbbbbb")] {
            sqlx::query("INSERT INTO live_sources (id, name, kind, url, uid, created_at) VALUES (?, 'P', 'm3u', 'http://p.test/l.m3u', ?, 0)")
                .bind(id)
                .bind(uid)
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query("DELETE FROM live_sources WHERE id = 3").execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO live_channels (id, source_id, key, name, stream_url, position) VALUES (7, 2, 'one', 'One', 'http://p.test/1.ts', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        let channel: (i64, String) =
            sqlx::query_as("SELECT source_id, name FROM live_channels WHERE id = 7").fetch_one(&db.read).await.unwrap();
        assert_eq!(channel, (2, "One".to_owned()));
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO live_sources (name, kind, url, uid, created_at) VALUES ('T', 'hdhomerun', 'http://t.test/', 'cccccc', 0) RETURNING id",
        )
        .fetch_one(&db.write)
        .await
        .unwrap();
        assert_eq!(id, 4, "ids aren't given again");
        let taken = sqlx::query(
            "INSERT INTO live_sources (name, kind, url, uid, created_at) VALUES ('U', 'm3u', 'x', 'aaaaaa', 0)",
        )
        .execute(&db.write)
        .await;
        assert!(taken.is_err(), "uids stay unique");
        // Deleting a source still takes its channels with it.
        sqlx::query("DELETE FROM live_sources WHERE id = 2").execute(&db.write).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM live_channels").fetch_one(&db.read).await.unwrap();
        assert_eq!(left, 0);
        db.close().await;
    }

    /// Files are rebuilt to be each library's own (0098): every one stays as
    /// it was, with its id and what belongs to it.
    #[tokio::test]
    async fn files_stay_as_they_were_as_each_library_gets_its_own() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let older = dir.path().join("older");
        std::fs::create_dir(&older).unwrap();
        for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/migrations")).unwrap().flatten() {
            if entry.file_name().to_string_lossy().as_ref() < "0098" {
                std::fs::copy(entry.path(), older.join(entry.file_name())).unwrap();
            }
        }
        let options = SqliteConnectOptions::new().filename(&path).create_if_missing(true).foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        Migrator::new(older.as_path()).await.unwrap().run(&pool).await.unwrap();
        for sql in [
            "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0), (2, 'Kids', 'movies', 0)",
            "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
             VALUES (10, 1, 'movie', 'a', 'A', 'a', 0, 0), (20, 2, 'movie', 'a', 'A', 'a', 0, 0)",
            // Every column with a value of its own, then none that can be left out. File 9 was deleted: the
            // next one made is 10 still.
            "INSERT INTO media_files VALUES (3, 10, 1, '/m/a.mkv', 5, 6, 'mkv', 7, 8, 9, 10, 'hevc', 'aac', '{\"x\":1}',
                                             '[{\"path\":\"/m/a.srt\"}]', 1, 11, 12, 'print', 'hdr10', 13, 'key', 14)",
            "INSERT INTO media_files (id, item_id, library_id, path, size, mtime, added_at, updated_at)
             VALUES (4, 10, 1, '/m/b.mkv', 1, 2, 3, 4), (9, 10, 1, '/m/c.mkv', 1, 2, 3, 4)",
            "DELETE FROM media_files WHERE id = 9",
            "INSERT INTO markers (file_id, kind, start_ms, end_ms, source, created_at) VALUES (3, 'intro', 1, 2, 'chapter', 0)",
            "INSERT INTO marker_analysis (file_id, version, size, mtime, analyzed_at) VALUES (3, 1, 5, 6, 0)",
            "INSERT INTO added_subtitles (file_id, idx, codec, source, added_at) VALUES (3, 9000, 'subrip', 'upload', 0)",
            "INSERT INTO introdb_lookups (file_id, episode, fetched_at, status) VALUES (3, 'e', 0, 'none')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        // The first `limit` columns (-1: every one) of each row, as SQL writes it; those columns; the indexes and
        // triggers.
        async fn all(
            pool: &SqlitePool,
            limit: i64,
        ) -> (Vec<String>, Vec<(String, String, bool, Option<String>)>, Vec<(String, String)>) {
            let columns: Vec<(String, String, bool, Option<String>)> = sqlx::query_as(
                "SELECT name, type, \"notnull\", dflt_value FROM pragma_table_info('media_files')
                 ORDER BY cid LIMIT ?",
            )
            .bind(limit)
            .fetch_all(pool)
            .await
            .unwrap();
            let quoted: Vec<String> = columns.iter().map(|(name, ..)| format!("quote({name})")).collect();
            let sql = format!("SELECT {} FROM media_files ORDER BY id", quoted.join(" || ',' || "));
            let rows = sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).fetch_all(pool).await.unwrap();
            let made = sqlx::query_as(
                "SELECT name, sql FROM sqlite_master WHERE tbl_name = 'media_files' AND type <> 'table' AND sql IS NOT NULL
                 ORDER BY name",
            );
            (rows, columns, made.fetch_all(pool).await.unwrap())
        }
        let before = all(&pool, -1).await;
        assert_eq!((before.0.len(), before.2.len()), (2, 5), "{before:?}");
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        // Later migrations may add columns, after these, and indexes.
        let after = all(&db.write, before.1.len() as i64).await;
        assert_eq!((after.0, after.1), (before.0, before.1));
        for made in &before.2 {
            assert!(after.2.contains(made), "{made:?} is gone: {:?}", after.2);
        }
        let belongs = async || -> (i64, i64, i64, i64) {
            sqlx::query_as(
                "SELECT (SELECT COUNT(*) FROM markers), (SELECT COUNT(*) FROM marker_analysis),
                        (SELECT COUNT(*) FROM added_subtitles), (SELECT COUNT(*) FROM introdb_lookups)",
            )
            .fetch_one(&db.read)
            .await
            .unwrap()
        };
        assert_eq!(belongs().await, (1, 1, 1, 1));
        let broken = sqlx::query("PRAGMA foreign_key_check").fetch_all(&db.write).await.unwrap();
        assert!(broken.is_empty());

        // The other library may have the same file, once, under the next id never given.
        let add = async |item: i64, library: i64| {
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO media_files (id, item_id, library_id, path, size, mtime, added_at, updated_at)
                 VALUES ((SELECT last + 1 FROM file_ids), ?, ?, '/m/a.mkv', 5, 6, 0, 0) RETURNING id",
            )
            .bind(item)
            .bind(library)
            .fetch_one(&db.write)
            .await
        };
        assert_eq!(add(20, 2).await.unwrap(), 10);
        assert!(add(20, 2).await.is_err() && add(10, 1).await.is_err(), "once in each library");
        // A library's files still go with it, and what belongs to them.
        sqlx::query("DELETE FROM libraries WHERE id = 1").execute(&db.write).await.unwrap();
        let left: Vec<i64> = sqlx::query_scalar("SELECT id FROM media_files").fetch_all(&db.read).await.unwrap();
        assert_eq!((left, belongs().await), (vec![10], (0, 0, 0, 0)));
        db.close().await;
    }

    /// What an episode's versions got from being compared with each other goes
    /// (0102), and nothing else.
    #[tokio::test]
    async fn markers_of_versions_compared_with_each_other_go() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let older = dir.path().join("older");
        std::fs::create_dir(&older).unwrap();
        for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/migrations")).unwrap().flatten() {
            if entry.file_name().to_string_lossy().as_ref() < "0102" {
                std::fs::copy(entry.path(), older.join(entry.file_name())).unwrap();
            }
        }
        let options = SqliteConnectOptions::new().filename(&path).create_if_missing(true).foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        Migrator::new(older.as_path()).await.unwrap().run(&pool).await.unwrap();
        // Episodes 1 (two versions), 2 (one was deleted), 3 (never had two) and 4 (two of four minutes), and a movie.
        for sql in [
            "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'All', 'shows', 0)",
            "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
             VALUES (1, 1, 'episode', 'a', 'A', 'a', 0, 0), (2, 1, 'episode', 'b', 'B', 'b', 0, 0),
                    (3, 1, 'episode', 'c', 'C', 'c', 0, 0), (4, 1, 'episode', 'd', 'D', 'd', 0, 0),
                    (5, 1, 'movie', 'e', 'E', 'e', 0, 0)",
            "INSERT INTO media_files (id, item_id, library_id, path, size, mtime, duration_ms, added_at, updated_at)
             VALUES (10, 1, 1, 'a.mkv', 1, 1, 420000, 0, 0), (11, 1, 1, 'a.mp4', 1, 1, 420000, 0, 0),
                    (20, 2, 1, 'b.mkv', 1, 1, 3600000, 0, 0), (30, 3, 1, 'c.mkv', 1, 1, 420000, 0, 0),
                    (40, 4, 1, 'd.mkv', 1, 1, 240000, 0, 0), (41, 4, 1, 'd.mp4', 1, 1, 240000, 0, 0),
                    (50, 5, 1, 'e.mkv', 1, 1, 420000, 0, 0), (51, 5, 1, 'e.mp4', 1, 1, 420000, 0, 0)",
            "INSERT INTO marker_analysis (file_id, version, size, mtime, analyzed_at)
             SELECT id, 3, 1, 1, 0 FROM media_files",
            "INSERT INTO markers (file_id, kind, start_ms, end_ms, source, created_at)
             VALUES (10, 'intro', 5000, 35000, 'fingerprint', 0), (10, 'credits', 274000, 420000, 'fingerprint', 0),
                    (11, 'intro', 0, 30000, 'fingerprint', 0), (11, 'credits', 390000, 420000, 'chapter', 0),
                    (20, 'intro', 0, 90000, 'fingerprint', 0), (20, 'credits', 3121200, 3600000, 'fingerprint', 0),
                    (30, 'intro', 0, 30000, 'fingerprint', 0), (30, 'credits', 390000, 420000, 'fingerprint', 0),
                    (40, 'intro', 0, 120000, 'fingerprint', 0), (41, 'intro', 0, 20000, 'fingerprint', 0),
                    (50, 'credits', 274000, 420000, 'chapter', 0)",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        let left: Vec<(i64, String)> = sqlx::query_as("SELECT file_id, kind FROM markers ORDER BY file_id, kind DESC")
            .fetch_all(&db.read)
            .await
            .unwrap();
        let left: Vec<(i64, &str)> = left.iter().map(|(file, kind)| (*file, kind.as_str())).collect();
        assert_eq!(
            left,
            [
                (10, "intro"),
                (11, "intro"),
                (11, "credits"),
                (20, "intro"),
                (30, "intro"),
                (30, "credits"),
                (41, "intro"),
                (50, "credits")
            ]
        );
        let again: Vec<i64> =
            sqlx::query_scalar("SELECT file_id FROM marker_analysis WHERE version = 0 ORDER BY file_id")
                .fetch_all(&db.read)
                .await
                .unwrap();
        assert_eq!(again, [10, 11, 20, 40, 41]);
        db.close().await;
    }

    #[tokio::test]
    async fn databases_are_backed_up_before_an_upgrade_and_only_then() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let backups = dir.path().join("backups");
        // A database made by an older version: every migration but the last.
        let older = dir.path().join("older");
        std::fs::create_dir(&older).unwrap();
        let mut files: Vec<_> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/migrations"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        files.sort();
        for file in &files[..files.len() - 1] {
            std::fs::copy(file, older.join(file.file_name().unwrap())).unwrap();
        }
        let options = SqliteConnectOptions::new().filename(&path).create_if_missing(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        Migrator::new(older.as_path()).await.unwrap().run(&pool).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('probe', 'before')").execute(&pool).await.unwrap();
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        let latest: Vec<i64> = MIGRATOR.iter().map(|m| m.version).collect();
        assert_eq!(versions(&path).await, latest, "upgraded");
        let copies: Vec<_> = std::fs::read_dir(&backups).unwrap().flatten().map(|e| e.path()).collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert!(copies[0].to_string_lossy().ends_with("-before-upgrade.db"), "{copies:?}");
        assert_eq!(versions(&copies[0]).await, latest[..latest.len() - 1], "the copy is the old database");
        let mut copy = SqliteConnectOptions::new().filename(&copies[0]).read_only(true).connect().await.unwrap();
        let probe: String =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'probe'").fetch_one(&mut copy).await.unwrap();
        assert_eq!(probe, "before");
        db.close().await;

        // Up to date: no copy. A new database: none either.
        Db::open(&path).await.unwrap().close().await;
        Db::open(&dir.path().join("new.db")).await.unwrap().close().await;
        assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 1);
    }

    /// A database at `path` as an older version left it: only the
    /// migrations numbered below `version`.
    async fn database_before(version: i64, path: &Path) -> SqlitePool {
        let older = path.with_extension("migrations");
        std::fs::create_dir(&older).unwrap();
        for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/migrations")).unwrap().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let number: i64 = name.split('_').next().and_then(|n| n.parse().ok()).expect(&name);
            if number < version {
                std::fs::copy(file.path(), older.join(&name)).unwrap();
            }
        }
        let options = SqliteConnectOptions::new().filename(path).create_if_missing(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        Migrator::new(older.as_path()).await.unwrap().run(&pool).await.unwrap();
        pool
    }

    /// Shows marked watched before Pley kept which (0096) are those whose
    /// last date two episodes share, for each person.
    #[tokio::test]
    async fn shows_marked_watched_are_told_by_the_upgrade() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let pool = database_before(96, &path).await;
        for sql in [
            "INSERT INTO users (id, username, password_hash, is_admin, created_at)
             VALUES (1, 'ann', '!', 0, 0), (2, 'ben', '!', 0, 0)",
            "INSERT INTO libraries (id, name, kind, paths, created_at) VALUES (1, 'TV', 'shows', '[]', 0)",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        // The dates of each show's three episodes, for Ann.
        let shows = [
            ("marked", [500, 500, 500], true),
            ("one kept its date", [100, 500, 500], true),
            ("played", [500, 503, 506], false),
            ("marked, then played again", [900, 500, 500], false),
        ];
        for (n, (why, dates, _)) in (1i64..).zip(shows) {
            let show = n * 10;
            for (id, kind, parent, grandparent) in [(show, "show", None, None), (show + 1, "season", Some(show), None)]
                .into_iter()
                .chain((2..5).map(|e| (show + e, "episode", Some(show + 1), Some(show))))
            {
                sqlx::query(
                    "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at, parent_id,
                                        grandparent_id)
                     VALUES (?1, 1, ?2, ?3 || ?1, ?3, ?3, 0, 0, ?4, ?5)",
                )
                .bind(id)
                .bind(kind)
                .bind(why)
                .bind(parent)
                .bind(grandparent)
                .execute(&pool)
                .await
                .unwrap();
            }
            for (episode, at) in (show + 2..).zip(dates) {
                // Ben played them all, in order.
                for (user, at) in [(1, at), (2, episode)] {
                    sqlx::query(
                        "INSERT INTO user_item_state (user_id, item_id, watched, position_ms, play_count, last_played_at,
                                                      updated_at)
                         VALUES (?1, ?2, 1, 0, 1, ?3, ?3)",
                    )
                    .bind(user)
                    .bind(episode)
                    .bind(at)
                    .execute(&pool)
                    .await
                    .unwrap();
                }
            }
        }
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        let kept: Vec<(i64, i64, i64)> =
            sqlx::query_as("SELECT user_id, item_id, marked_at FROM shows_marked_watched ORDER BY user_id, item_id")
                .fetch_all(&db.read)
                .await
                .unwrap();
        let marked: Vec<(i64, i64, i64)> =
            (1i64..).zip(shows).filter(|(_, (.., marked))| *marked).map(|(n, _)| (1, n * 10, 500)).collect();
        assert_eq!(kept, marked);
        db.close().await;
    }

    /// Titles marked watched before Pley kept which are (0097) are told
    /// from those played, by each person.
    #[tokio::test]
    async fn titles_marked_watched_are_told_from_plays_by_the_upgrade() {
        const MADE: i64 = 1_600_000_000;
        const MARK: i64 = 1_700_000_000;
        const HOUR: i64 = 3600;
        const LATER: i64 = MARK + 24 * HOUR;
        const RATED: i64 = MARK + 48 * HOUR;
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let pool = database_before(97, &path).await;
        for sql in [
            "INSERT INTO users (id, username, password_hash, is_admin, created_at)
             VALUES (1, 'kid', '!', 0, 1600000000), (2, 'other', '!', 0, 0)",
            "INSERT INTO libraries (id, name, kind, paths, created_at) VALUES (1, 'Movies', 'movies', '[]', 0)",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        // (what it is, watched, position, plays, last play, row written, play in the history, marked)
        let mut cases = vec![
            ("marked", true, 0, 1, MARK, MARK, None, true),
            ("unmarked since", false, 0, 1, MARK, MARK + HOUR, None, true),
            ("played long before the mark", true, 0, 2, MARK, MARK, Some(MADE), true),
            ("played", true, 0, 1, MARK, MARK, Some(MARK), false),
            ("played, credits and all", true, 0, 1, MARK, MARK, Some(MARK - HOUR), false),
            ("played, then unmarked", false, 0, 1, MARK, MARK + HOUR, Some(MARK), false),
            ("a date a sync tool gave", true, 0, 1, MARK - HOUR, MARK, None, false),
            ("imported", true, 0, 1, MADE - HOUR, MADE - HOUR, None, false),
            ("part way through again", true, 60_000, 1, MARK, MARK, None, false),
            ("opened and left", false, 0, 0, MARK, MARK, None, false),
            ("marked, then rated", true, 0, 1, MARK + 60, RATED, None, true),
            ("played, then rated", true, 0, 1, MARK, RATED, Some(MARK), false),
        ];
        // Too few at once for a sync: plays apps reported late, say.
        cases.extend([("nine at once", true, 0, 2, LATER, LATER, None, false); 9]);
        for (id, (why, watched, position, plays, played, written, history, _)) in (1i64..).zip(cases.clone()) {
            sqlx::query(
                "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
                 VALUES (?1, 1, 'movie', ?2 || ?1, ?2, ?2, 0, 0)",
            )
            .bind(id)
            .bind(why)
            .execute(&pool)
            .await
            .unwrap();
            // What the other person has from then says nothing of this one's.
            sqlx::query(
                "INSERT INTO user_item_state (user_id, item_id, watched, position_ms, play_count, last_played_at, updated_at,
                                              rated_at)
                 VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, IIF(?6 = ?7, ?6, NULL)), (2, ?1, 1, 0, 1, ?8, 0, NULL)",
            )
            .bind(id)
            .bind(watched)
            .bind(position)
            .bind(plays)
            .bind(played)
            .bind(written)
            .bind(RATED)
            .bind(LATER)
            .execute(&pool)
            .await
            .unwrap();
            // Nor do their plays.
            for (user, at) in history.map(|at| (1, at)).into_iter().chain([(2, MARK)]) {
                sqlx::query("INSERT INTO play_history (user_id, item_id, viewed_at) VALUES (?, ?, ?)")
                    .bind(user)
                    .bind(id)
                    .bind(at)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
        }
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        for (id, (why, .., marked)) in (1i64..).zip(cases) {
            let kept: bool = sqlx::query_scalar("SELECT marked FROM user_item_state WHERE item_id = ? AND user_id = 1")
                .bind(id)
                .fetch_one(&db.read)
                .await
                .unwrap();
            assert_eq!(kept, marked, "{why}");
        }
        db.close().await;
    }

    /// Audiobook libraries come with a table of libraries made again: what
    /// every library holds stays, and so does a library's id after it is
    /// deleted (`library_ids`).
    #[tokio::test]
    async fn libraries_and_what_they_hold_stay_through_the_audiobooks_upgrade() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let pool = database_before(55, &path).await;
        sqlx::query("PRAGMA foreign_keys = ON").execute(&pool).await.unwrap();
        for sql in [
            "INSERT INTO libraries (id, name, kind, paths, created_at, scanned_at, position, labels_pending)
             VALUES (3, 'Music', 'music', '[\"/m\"]', 10, 20, 1, 0), (5, 'Films', 'movies', '[]', 11, NULL, 0, 1)",
            "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
             VALUES (7, 5, 'movie', 'movie:a film:2001', 'A Film', 'film', 0, 0)",
            "INSERT INTO media_files (id, item_id, library_id, path, size, mtime, added_at, updated_at)
             VALUES (9, 7, 5, '/films/A Film.mkv', 1, 0, 0, 0)",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&pool).await.unwrap();
        }
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        // A book's writers, narrators and series have their columns.
        sqlx::query("SELECT authors, narrators, series, series_index FROM items").fetch_all(&db.read).await.unwrap();
        type Library = (i64, String, String, String, i64, Option<i64>, i64, bool);
        let libraries: Vec<Library> = sqlx::query_as(
            "SELECT id, name, kind, paths, created_at, scanned_at, position, labels_pending FROM libraries ORDER BY id",
        )
        .fetch_all(&db.read)
        .await
        .unwrap();
        assert_eq!(
            libraries,
            [
                (3, "Music".into(), "music".into(), r#"["/m"]"#.into(), 10, Some(20), 1, false),
                (5, "Films".into(), "movies".into(), "[]".into(), 11, None, 0, true),
            ]
        );
        let held: (i64, i64) =
            sqlx::query_as("SELECT (SELECT COUNT(*) FROM items), (SELECT COUNT(*) FROM media_files)")
                .fetch_one(&db.read)
                .await
                .unwrap();
        assert_eq!(held, (1, 1), "nothing went with the old table");
        let broken: Vec<(String,)> = sqlx::query_as("PRAGMA foreign_key_check").fetch_all(&db.write).await.unwrap();
        assert!(broken.is_empty(), "{broken:?}");

        // The new kind is taken, an unknown one still isn't, and the
        // libraries' foreign keys still hold: a deleted library takes what
        // it held, and its id isn't given again.
        sqlx::query("INSERT INTO libraries (name, kind, created_at) VALUES ('Books', 'audiobooks', 0)")
            .execute(&db.write)
            .await
            .unwrap();
        assert!(
            sqlx::query("INSERT INTO libraries (name, kind, created_at) VALUES ('Pics', 'photos', 0)")
                .execute(&db.write)
                .await
                .is_err()
        );
        sqlx::query("DELETE FROM libraries WHERE id IN (5, 6)").execute(&db.write).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM items").fetch_one(&db.read).await.unwrap();
        assert_eq!(left, 0);
        let last: i64 = sqlx::query_scalar("SELECT last FROM library_ids").fetch_one(&db.read).await.unwrap();
        assert_eq!(last, 6);
        db.close().await;
    }

    /// Live TV's recordings come with a table of libraries made again, too:
    /// it has every column the old one had, with what was in it, such as an
    /// uploaded cover.
    #[tokio::test]
    async fn libraries_keep_every_column_through_the_recordings_upgrade() {
        const COLUMNS: &str = "SELECT name FROM pragma_table_info('libraries') ORDER BY name";
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let pool = database_before(82, &path).await;
        let before: Vec<String> = sqlx::query_scalar(COLUMNS).fetch_all(&pool).await.unwrap();
        for sql in [
            "INSERT INTO libraries (id, name, kind, created_at, home_position, tmdb_collections, walked_at, custom_cover)
             VALUES (5, 'Films', 'movies', 11, 2, 0, 12, 'blob:cover.jpg')",
            "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
             VALUES (7, 5, 'movie', 'movie:a film:2001', 'A Film', 'film', 0, 0)",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&pool).await.unwrap();
        }
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        let after: Vec<String> = sqlx::query_scalar(COLUMNS).fetch_all(&db.read).await.unwrap();
        assert_eq!(after, before);
        let library: (i64, bool, i64, String) = sqlx::query_as(
            "SELECT home_position, tmdb_collections, walked_at, custom_cover FROM libraries WHERE id = 5",
        )
        .fetch_one(&db.read)
        .await
        .unwrap();
        assert_eq!(library, (2, false, 12, "blob:cover.jpg".into()));
        let held: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM items").fetch_one(&db.read).await.unwrap();
        assert_eq!(held, 1, "nothing went with the old table");
        db.close().await;
    }

    /// The audiobooks migration runs outside sqlx's transaction, which
    /// records it only after it ran: a server stopped in between runs it
    /// again as it starts, and starts.
    #[tokio::test]
    async fn the_audiobooks_upgrade_runs_again_after_a_crash() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let pool = database_before(56, &path).await;
        sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 55").execute(&pool).await.unwrap();
        sqlx::query("PRAGMA foreign_keys = ON").execute(&pool).await.unwrap();
        for sql in [
            "INSERT INTO libraries (id, name, kind, created_at) VALUES (4, 'Books', 'audiobooks', 0)",
            "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
             VALUES (8, 4, 'audiobook', 'audiobook:a book', 'A Book', 'book', 0, 0)",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&pool).await.unwrap();
        }
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        let latest: Vec<i64> = MIGRATOR.iter().map(|m| m.version).collect();
        assert_eq!(versions(&path).await, latest);
        let held: (i64, i64) = sqlx::query_as("SELECT (SELECT COUNT(*) FROM libraries), (SELECT COUNT(*) FROM items)")
            .fetch_one(&db.read)
            .await
            .unwrap();
        assert_eq!(held, (1, 1));
        sqlx::query("UPDATE items SET authors = '[\"A Writer\"]' WHERE id = 8").execute(&db.write).await.unwrap();
        db.close().await;
    }

    async fn server_settings(db: &Db) -> String {
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'server'").fetch_one(&db.read).await.unwrap()
    }

    #[tokio::test]
    async fn single_sign_on_leaves_nothing_behind_after_an_upgrade() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        // A version with single sign-on: an account it made, linked to an
        // identity at the provider, and its settings with the client secret.
        let pool = database_before(22, &path).await;
        sqlx::query("INSERT INTO users (id, username, password_hash, created_at) VALUES (1, 'ann', '!sso', 0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO user_identities (issuer, subject, user_id, email, created_at)
             VALUES ('https://idp', 'ann-at-idp', 1, 'ann@example.com', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let settings = serde_json::json!({
            "server_name": "Attic",
            "public_url": "https://p",
            "sso_enabled": true,
            "sso_name": "Idp",
            "sso_issuer": "https://idp",
            "sso_client_id": "pley",
            "sso_client_secret": "s3cret",
            "sso_new_accounts": true,
            "sso_group": "pley-users",
        });
        sqlx::query("INSERT INTO settings (key, value) VALUES ('server', ?)")
            .bind(settings.to_string())
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        let left: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE name IN ('user_identities', 'user_identities_user')",
        )
        .fetch_all(&db.read)
        .await
        .unwrap();
        assert!(left.is_empty(), "{left:?}");
        let value = server_settings(&db).await;
        let kept: serde_json::Value = serde_json::from_str(&value).unwrap();
        assert_eq!(kept, serde_json::json!({"server_name": "Attic"}), "the other settings stay");
        assert!(!value.contains("s3cret"), "{value}");
        // The account stays, without a password until an administrator gives it one.
        let hash: String =
            sqlx::query_scalar("SELECT password_hash FROM users WHERE id = 1").fetch_one(&db.read).await.unwrap();
        assert_eq!(hash, "!sso");
        db.close().await;

        // Settings that aren't JSON don't stop the upgrade, and stay as they were.
        let path = dir.path().join("unreadable.db");
        let pool = database_before(22, &path).await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('server', 'not json')").execute(&pool).await.unwrap();
        pool.close().await;
        let db = Db::open(&path).await.unwrap();
        assert_eq!(server_settings(&db).await, "not json");
        db.close().await;
    }

    #[tokio::test]
    async fn the_apps_sign_ins_move_with_their_client_ids() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let pool = database_before(35, &path).await;
        sqlx::query("INSERT INTO users (id, username, password_hash, created_at) VALUES (1, 'ann', '!', 0)")
            .execute(&pool)
            .await
            .unwrap();
        for (id, client) in [
            (1, "https://hhaidar.github.io/pley/oauth/android.json"),
            (2, "https://hhaidar.github.io/pley/oauth/webos.json"),
            (3, "https://apps.example.com/pley.json"),
        ] {
            sqlx::query(
                "INSERT INTO app_grants (id, user_id, approved_by, client_id, scope, created_at, last_used_at,
                 expires_at) VALUES (?, 1, 1, ?, 'library', 0, 0, 0)",
            )
            .bind(id)
            .bind(client)
            .execute(&pool)
            .await
            .unwrap();
        }
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        let clients: Vec<String> =
            sqlx::query_scalar("SELECT client_id FROM app_grants ORDER BY id").fetch_all(&db.read).await.unwrap();
        assert_eq!(
            clients,
            [crate::oauth::clients::ANDROID_ID, crate::oauth::clients::WEBOS_ID, "https://apps.example.com/pley.json"]
        );
        db.close().await;
    }

    /// Probes now find Dolby Vision in the frames of 10-bit HEVC whose file
    /// doesn't name it: an upgrade has those files probed again, and only
    /// those.
    #[tokio::test]
    async fn hevc_that_may_hide_dolby_vision_is_probed_again() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let pool = database_before(44, &path).await;
        sqlx::query("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Movies', 'movies', 0)")
            .execute(&pool)
            .await
            .unwrap();
        let video = |codec: &str, range: Option<&str>, bits: Option<i64>| {
            serde_json::json!({"streams": [{"index": 0, "kind": "video", "codec": codec,
                "dynamic_range": range, "bit_depth": bits}]})
            .to_string()
        };
        let files = [
            ("hdr10", Some(video("hevc", Some("hdr10"), Some(10)))),
            ("hdr10plus", Some(video("hevc", Some("hdr10plus"), Some(10)))),
            ("hlg", Some(video("hevc", Some("hlg"), Some(10)))),
            ("sdr 10-bit", Some(video("hevc", Some("sdr"), Some(10)))),
            ("no range or depth", Some(video("hevc", None, None))),
            ("named", Some(video("hevc", Some("dolby_vision"), Some(10)))),
            ("8-bit", Some(video("hevc", Some("sdr"), Some(8)))),
            ("avc", Some(video("h264", Some("sdr"), Some(8)))),
            ("unreadable", None),
        ];
        for (id, (name, info)) in files.iter().enumerate() {
            sqlx::query(
                "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
                 VALUES (?, 1, 'movie', ?, ?, ?, 0, 0)",
            )
            .bind(id as i64)
            .bind(name)
            .bind(name)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO media_files (item_id, library_id, path, size, mtime, media_info, probed, added_at, updated_at)
                 VALUES (?, 1, ?, 1, 0, ?, 1, 0, 0)",
            )
            .bind(id as i64)
            .bind(format!("/m/{name}.mkv"))
            .bind(info)
            .execute(&pool)
            .await
            .unwrap();
        }
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        let again: Vec<String> = sqlx::query_scalar("SELECT path FROM media_files WHERE probed = 0 ORDER BY id")
            .fetch_all(&db.read)
            .await
            .unwrap();
        assert_eq!(
            again,
            [
                "/m/hdr10.mkv",
                "/m/hdr10plus.mkv",
                "/m/hlg.mkv",
                "/m/sdr 10-bit.mkv",
                "/m/no range or depth.mkv",
                // By a later migration: it may only have been out of reach.
                "/m/unreadable.mkv"
            ]
        );
        db.close().await;
    }

    /// Home's and Recommended's built-in rows become collections Pley makes
    /// in each movie and TV library, in the order Home showed the libraries;
    /// TMDB's collections are Box sets.
    #[tokio::test]
    async fn the_built_in_rows_become_collections() {
        let dir = crate::testing::tempdir();
        let path = dir.path().join("pley.db");
        let pool = database_before(57, &path).await;
        for sql in [
            "INSERT INTO libraries (id, name, kind, paths, created_at, position, labels_pending)
             VALUES (3, 'Music', 'music', '[]', 0, 0, 0), (5, 'Films', 'movies', '[]', 0, 1, 0),
                    (6, 'Shows', 'shows', '[]', 0, 1, 0)",
            "INSERT INTO collections (id, library_id, title, sort_title, tmdb_id, created_at, updated_at)
             VALUES (1, 5, 'Alien Collection', 'alien collection', 8091, 0, 0),
                    (2, 5, 'Mine', 'mine', NULL, 0, 0)",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&pool).await.unwrap();
        }
        pool.close().await;

        let db = Db::open(&path).await.unwrap();
        type Made = (i64, String, Option<String>, Option<String>, Option<i64>, Option<i64>);
        let made: Vec<Made> = sqlx::query_as(
            "SELECT c.library_id, c.title, c.builtin, k.key, c.home_position, c.recommended_position
             FROM collections c LEFT JOIN collection_categories k ON k.id = c.category_id
             ORDER BY c.library_id, c.recommended_position IS NULL, c.recommended_position, c.id",
        )
        .fetch_all(&db.read)
        .await
        .unwrap();
        let highlights = Some("highlights".to_owned());
        let row = |library: i64, title: &str, builtin: &str, home: Option<i64>, at: i64| {
            (library, title.to_owned(), Some(builtin.to_owned()), highlights.clone(), home, Some(at))
        };
        // Not a Recommended row: it would repeat Top Rated.
        let unwatched = |library: i64| {
            (library, "Top Unwatched".to_owned(), Some("top_unwatched".to_owned()), highlights.clone(), None, None)
        };
        assert_eq!(
            made,
            [
                row(5, "Recently Added", "recently_added", Some(1), 0),
                row(5, "Recently Released", "recently_released", None, 1),
                row(5, "Top Rated", "top_rated", None, 2),
                (5, "Alien Collection".into(), None, Some("box_sets".into()), None, None),
                (5, "Mine".into(), None, None, None, None),
                unwatched(5),
                row(6, "Recently Added Shows", "recently_added", Some(2), 0),
                row(6, "Recently Released", "recently_released", None, 1),
                row(6, "Top Rated", "top_rated", None, 2),
                unwatched(6),
            ]
        );
        let music: Option<i64> =
            sqlx::query_scalar("SELECT home_position FROM libraries WHERE id = 3").fetch_one(&db.read).await.unwrap();
        assert_eq!(music, Some(0));
        db.close().await;
    }

    #[tokio::test]
    async fn a_restored_backup_takes_migrations_that_change_its_library() {
        let dir = crate::testing::tempdir();
        let db = Db::open(&dir.path().join("pley.db")).await.unwrap();
        for sql in [
            "INSERT INTO libraries (id, name, kind, paths, created_at) VALUES (1, 'Movies', 'movies', '[]', 0)",
            "INSERT INTO items (library_id, kind, key, title, sort_title, summary, added_at, updated_at)
             VALUES (1, 'movie', 'a', 'Harbor', 'harbor', 'A quiet town by the sea.', 1, 1)",
            "INSERT INTO people (tmdb_id, name, updated_at) VALUES (1, 'Ann Actor', 0)",
        ] {
            sqlx::query(sql).execute(&db.write).await.unwrap();
        }
        let backup = crate::backup::Backups::new(db.clone(), dir.path()).create().await.unwrap();
        let restored = |name: &str| {
            let path = dir.path().join(name);
            std::fs::copy(&backup.path, &path).unwrap();
            SqlitePool::connect_with(SqliteConnectOptions::new().filename(path))
        };
        // What a later release's migration might do.
        let migration = ["UPDATE items SET title = 'Haven'", "DELETE FROM people"];

        // Run on the emptied indexes, it fails: why they are filled first.
        let pool = restored("first.db").await.unwrap();
        assert!(sqlx::query(migration[0]).execute(&pool).await.is_err());
        pool.close().await;

        let pool = restored("second.db").await.unwrap();
        let filled = fill_before_migrations(&pool).await.unwrap();
        assert_eq!(filled, Some(true));
        for sql in migration {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        fill_after_migrations(&pool, true).await;
        let mut found = Vec::new();
        for sql in [
            "SELECT count(*) FROM items_fts WHERE items_fts MATCH 'haven'",
            "SELECT count(*) FROM items_fts WHERE items_fts MATCH 'harbor'",
            "SELECT count(*) FROM people_fts WHERE people_fts MATCH 'ann'",
            "SELECT count(*) FROM items_summary_fts WHERE items_summary_fts MATCH 'haven quiet'",
            "PRAGMA user_version",
        ] {
            found.push(sqlx::query_scalar::<_, i64>(sql).fetch_one(&pool).await.unwrap());
        }
        assert_eq!(found, [1, 0, 0, 1, 0]);
        // Opened again, it is a database like any other.
        assert_eq!(fill_before_migrations(&pool).await.unwrap(), None);
    }

    /// SQLite reads the planner's statistics as a connection opens: a reader
    /// opened while the library was nearly empty would plan every search as
    /// if it still were, reading every movie to find a word. Readers opened
    /// before the statistics changed are replaced, and only then.
    #[tokio::test]
    async fn readers_take_up_the_statistics_a_scan_leaves() {
        let dir = crate::testing::tempdir();
        let db = Db::open(&dir.path().join("pley.db")).await.unwrap();
        // A table of the connection's own marks it.
        let mut reader = db.read.acquire().await.unwrap();
        sqlx::query("CREATE TEMP TABLE opened_before (x)").execute(&mut *reader).await.unwrap();
        drop(reader);
        let marked = async || {
            let mut reader = db.read.acquire().await.unwrap();
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM temp.sqlite_master WHERE name = 'opened_before')",
            )
            .fetch_one(&mut *reader)
            .await
            .unwrap()
        };

        db.optimize().await;
        assert!(marked().await, "nothing changed: the reader is kept");

        for statement in [
            "INSERT INTO libraries (id, name, kind, paths, created_at) VALUES (1, 'Movies', 'movies', '[]', 0)",
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
             INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at)
             SELECT 1, 'movie', 'movie:' || i, 'Movie', 'movie', i, i FROM n",
        ] {
            sqlx::query(statement).execute(&db.write).await.unwrap();
        }
        // As a scan ends.
        db.optimize().await;
        let analyzed: String = sqlx::query_scalar("SELECT stat FROM sqlite_stat1 WHERE idx = 'items_kind_added'")
            .fetch_one(&db.write)
            .await
            .expect("the movies are analyzed");
        assert!(analyzed.starts_with("1000 "), "{analyzed}");
        assert!(!marked().await, "the reader opened before is replaced");
    }
}
