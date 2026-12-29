//! Which version (file) of a title plays when none is named.
//!
//! A movie's files are listed tallest first, then in the order they were
//! scanned. An administrator can make one of a movie's versions its default
//! (a director's cut over the theatrical one at the same height): it is then
//! listed first, for everyone, and plays where nothing else decides. Each
//! user's own pick of a version, of a movie or an episode, is remembered
//! too, as their audio and subtitle choices are, and the item's page starts
//! with it; picking the default again forgets it, so that they follow the
//! default from then on.
//!
//! Without a pick or a default (Automatic), each device plays the version
//! that plays best there ([`best_for_device`]).
//!
//! A choice names its file, and the file's edition and height: when the file
//! is replaced (a better copy downloaded under another name), the version of
//! the same edition and height takes its place, else the tallest of the same
//! edition.
//!
//! A version's edition is the one its name gives, unless an administrator
//! set another ([`set_edition`]), which every reader of editions sees
//! ([`FileRow::edition`]).

use crate::catalog::FileRow;
use crate::db::Db;
use crate::util::now;

/// A version as a choice remembers it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Choice {
    pub file_id: i64,
    pub edition: Option<String>,
    pub height: Option<i64>,
}

impl Choice {
    fn of(file: &FileRow, movie: bool) -> Self {
        Choice { file_id: file.id, edition: file.edition(movie), height: file.height }
    }

    /// The file of `files` (in their order) that this choice names now.
    pub fn find(&self, files: &[FileRow], movie: bool) -> Option<i64> {
        if let Some(file) = files.iter().find(|f| f.id == self.file_id) {
            return Some(file.id);
        }
        let same_edition = |f: &&FileRow| f.edition(movie) == self.edition;
        files
            .iter()
            .filter(same_edition)
            .find(|f| f.height == self.height)
            // An edition of its own is worth keeping at another height; an
            // untagged copy at another height may be any cut.
            // `files` may list the default first: the tallest is looked for.
            .or_else(|| {
                files
                    .iter()
                    .filter(same_edition)
                    .filter(|_| self.edition.is_some())
                    .min_by_key(|f| std::cmp::Reverse(f.height.unwrap_or(0)))
            })
            .map(|f| f.id)
    }
}

/// The most characters an edition set by hand has.
pub const EDITION_MAX: usize = 100;

/// An edition as an administrator typed it, made fit to keep: trimmed, with
/// one space between its words; empty for none. Refused, with why, when it
/// has control characters or characters that hide or turn text around it
/// (zero-width and bidirectional formatting), or more than [`EDITION_MAX`]
/// characters.
pub fn clean_edition(typed: &str) -> Result<String, String> {
    // Unicode's formatting characters, which show nothing: the soft hyphen,
    // zero-width ones, bidirectional marks, embeddings and isolates,
    // invisible operators, the byte order mark, annotations and tags.
    let hides = |c: char| {
        matches!(c, '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
    };
    if typed.chars().any(|c| c.is_control() || hides(c)) {
        return Err("an edition has no control characters, nor characters that hide or turn text".into());
    }
    let clean = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() > EDITION_MAX {
        return Err(format!("an edition is at most {EDITION_MAX} characters"));
    }
    Ok(clean)
}

/// An edition as two spellings of it compare: without case or spaces.
fn edition_key(edition: &str) -> String {
    edition.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// Sets the edition of the versions `file_ids` of the item `item_id`, a
/// `movie` or an episode, to `edition` ([`clean_edition`]'s): `None` gives
/// each the edition its name gives back, `Some("")` none. An edition typed
/// as another version's, but for case and spaces, takes its spelling, so
/// that the two are one cut ([`best_for_device`]). The defaults and picks
/// that name these files now, by their ids or, for a file replaced since
/// they were made, by its edition and height ([`Choice::find`]), name them
/// by id with the new edition, in the same write, so that they still name
/// them and a later replacement is found by it. `Ok(false)`, and nothing
/// written, when one of `file_ids` isn't the item's.
pub async fn set_edition(
    db: &Db,
    item_id: i64,
    file_ids: &[i64],
    edition: Option<&str>,
    movie: bool,
) -> sqlx::Result<bool> {
    let files = crate::catalog::files_for_item(db, item_id).await?;
    let edition = edition.map(|typed| {
        let key = edition_key(typed);
        files
            .iter()
            .filter(|f| !file_ids.contains(&f.id))
            .filter_map(|f| f.edition(movie))
            .find(|other| !typed.is_empty() && edition_key(other) == key)
            .unwrap_or_else(|| typed.to_owned())
    });
    let mut tx = db.write.begin().await?;
    for &file_id in file_ids {
        if !files.iter().any(|f| f.id == file_id) {
            return Ok(false);
        }
        let changed = sqlx::query("UPDATE media_files SET edition = ? WHERE id = ? AND item_id = ?")
            .bind(&edition)
            .bind(file_id)
            .bind(item_id)
            .execute(&mut *tx)
            .await?;
        if changed.rows_affected() == 0 {
            return Ok(false);
        }
    }
    // Each choice is found among the files as they were, before the edit
    // changes which edition finds them.
    for (table, user) in [("version_defaults", "NULL"), ("version_picks", "user_id")] {
        // The user, for a pick; the file, edition and height.
        type Stored = (Option<i64>, i64, Option<String>, Option<i64>);
        let rows: Vec<Stored> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {user}, file_id, edition, height FROM {table} WHERE item_id = ?"
        )))
        .bind(item_id)
        .fetch_all(&mut *tx)
        .await?;
        for (user_id, file_id, choice_edition, height) in rows {
            let choice = Choice { file_id, edition: choice_edition, height };
            let Some(file) = choice.find(&files, movie).and_then(|id| files.iter().find(|f| f.id == id)) else {
                continue;
            };
            if !file_ids.contains(&file.id) {
                continue;
            }
            let now_edition = match edition.as_deref() {
                None => file.parsed_edition(movie),
                Some("") => None,
                Some(set) => Some(set.to_owned()),
            };
            let mut update = sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE {table} SET file_id = ?, edition = ?, height = ? WHERE item_id = ?{}",
                if user_id.is_some() { " AND user_id = ?" } else { "" }
            )))
            .bind(file.id)
            .bind(now_edition)
            .bind(file.height)
            .bind(item_id);
            if let Some(user_id) = user_id {
                update = update.bind(user_id);
            }
            update.execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    Ok(true)
}

/// The movie's default version, as the administrator chose it.
pub async fn default_choice(db: &Db, item_id: i64) -> sqlx::Result<Option<Choice>> {
    sqlx::query_as("SELECT file_id, edition, height FROM version_defaults WHERE item_id = ?")
        .bind(item_id)
        .fetch_optional(&db.read)
        .await
}

/// The defaults of those of `ids` that have one.
pub async fn default_choices(db: &Db, ids: &[i64]) -> sqlx::Result<Vec<(i64, Choice)>> {
    choices(db, "version_defaults", None, ids).await
}

/// The choices of those of `ids` that have one in `table`, `user_id`'s
/// when it is a user's.
async fn choices(db: &Db, table: &str, user_id: Option<i64>, ids: &[i64]) -> sqlx::Result<Vec<(i64, Choice)>> {
    let mut out = Vec::new();
    for chunk in ids.chunks(500) {
        let sql = format!(
            "SELECT item_id, file_id, edition, height FROM {table} WHERE {}item_id IN ({})",
            if user_id.is_some() { "user_id = ? AND " } else { "" },
            vec!["?"; chunk.len()].join(",")
        );
        let mut query = sqlx::query_as::<_, (i64, i64, Option<String>, Option<i64>)>(sqlx::AssertSqlSafe(sql));
        if let Some(user_id) = user_id {
            query = query.bind(user_id);
        }
        for id in chunk {
            query = query.bind(id);
        }
        out.extend(
            query
                .fetch_all(&db.read)
                .await?
                .into_iter()
                .map(|(item, file_id, edition, height)| (item, Choice { file_id, edition, height })),
        );
    }
    Ok(out)
}

/// Make `file` the movie's default version, or (`None`) have none: each
/// device then plays the version that plays best there (Automatic).
pub async fn set_default(db: &Db, item_id: i64, file: Option<&FileRow>) -> sqlx::Result<()> {
    let Some(file) = file else {
        sqlx::query("DELETE FROM version_defaults WHERE item_id = ?").bind(item_id).execute(&db.write).await?;
        return Ok(());
    };
    let choice = Choice::of(file, true);
    sqlx::query(
        "INSERT INTO version_defaults (item_id, file_id, edition, height, updated_at) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(item_id) DO UPDATE SET file_id = excluded.file_id, edition = excluded.edition,
             height = excluded.height, updated_at = excluded.updated_at",
    )
    .bind(item_id)
    .bind(choice.file_id)
    .bind(&choice.edition)
    .bind(choice.height)
    .bind(now())
    .execute(&db.write)
    .await?;
    Ok(())
}

/// Puts the version `choice` names first among `files`, the rest in their
/// order: a movie's default (tallest first otherwise), or a user's pick.
pub fn put_first(files: &mut [FileRow], choice: Option<&Choice>, movie: bool) {
    if let Some(id) = choice.and_then(|c| c.find(files, movie))
        && let Some(at) = files.iter().position(|f| f.id == id)
    {
        files[..=at].rotate_right(1);
    }
}

/// The version `user_id` last picked of the item.
pub async fn picked(db: &Db, user_id: i64, item_id: i64) -> sqlx::Result<Option<Choice>> {
    sqlx::query_as("SELECT file_id, edition, height FROM version_picks WHERE user_id = ? AND item_id = ?")
        .bind(user_id)
        .bind(item_id)
        .fetch_optional(&db.read)
        .await
}

/// The versions `user_id` last picked of those of `ids` they picked one of.
pub async fn picks(db: &Db, user_id: i64, ids: &[i64]) -> sqlx::Result<Vec<(i64, Choice)>> {
    choices(db, "version_picks", Some(user_id), ids).await
}

/// Puts the version `user_id` picked last of the item first among its
/// `files` (in [`crate::catalog::files_for_item`]'s order, the default
/// first), for an API that names versions by their ids, as Jellyfin's does,
/// and whose players play the first. Plex's apps count versions by their
/// place (`mediaIndex`), so its API keeps the order everyone shares.
pub async fn put_pick_first(
    db: &Db,
    user_id: i64,
    item_id: i64,
    files: &mut [FileRow],
    movie: bool,
) -> sqlx::Result<()> {
    if files.len() > 1 {
        put_first(files, picked(db, user_id, item_id).await?.as_ref(), movie);
    }
    Ok(())
}

/// Remember that `user_id` picked `file` of the item's `files`. A movie's
/// default is a pick no more: the user follows the default again. So is
/// `None`. Without a default, any version picked is kept, the first too:
/// Automatic would let each device play another.
pub async fn pick(
    db: &Db,
    user_id: i64,
    item_id: i64,
    files: &[FileRow],
    file: Option<&FileRow>,
    movie: bool,
) -> sqlx::Result<()> {
    let default = match movie && file.is_some() {
        true => default_choice(db, item_id).await?.and_then(|d| d.find(files, movie)),
        false => None,
    };
    let Some(file) = file.filter(|f| default != Some(f.id)) else {
        sqlx::query("DELETE FROM version_picks WHERE user_id = ? AND item_id = ?")
            .bind(user_id)
            .bind(item_id)
            .execute(&db.write)
            .await?;
        return Ok(());
    };
    let choice = Choice::of(file, movie);
    sqlx::query(
        "INSERT INTO version_picks (user_id, item_id, file_id, edition, height, updated_at) VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(user_id, item_id) DO UPDATE SET file_id = excluded.file_id, edition = excluded.edition,
             height = excluded.height, updated_at = excluded.updated_at",
    )
    .bind(user_id)
    .bind(item_id)
    .bind(choice.file_id)
    .bind(&choice.edition)
    .bind(choice.height)
    .bind(now())
    .execute(&db.write)
    .await?;
    Ok(())
}

/// The version `user_id` prefers: the one they picked last, else the movie's
/// default; `None` when neither is set (Automatic).
pub async fn preferred(
    db: &Db,
    user_id: i64,
    item_id: i64,
    files: &[FileRow],
    movie: bool,
) -> sqlx::Result<Option<i64>> {
    if let Some(id) = picked(db, user_id, item_id).await?.and_then(|p| p.find(files, movie)) {
        return Ok(Some(id));
    }
    if !movie {
        return Ok(None);
    }
    Ok(default_choice(db, item_id).await?.and_then(|d| d.find(files, movie)))
}

/// The file that plays for `user_id` when none is named and nothing is known
/// of the device: their pick, else the first of `files` (the default).
pub async fn playing(db: &Db, user_id: i64, item_id: i64, files: &[FileRow], movie: bool) -> sqlx::Result<Option<i64>> {
    Ok(preferred(db, user_id, item_id, files, movie).await?.or_else(|| files.first().map(|f| f.id)))
}

/// How a version plays on a device, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Plays {
    /// The file as it is.
    AsItIs,
    /// Its video copied into a stream (another container, its sound converted).
    Copied,
    /// Its video converted.
    Converted,
}

/// The version of `files` that plays best on a device: the one that plays
/// as it is, then one no taller than its `screen` (in lines), then the
/// tallest, then the highest bitrate; of equals, the first listed.
///
/// With a `preferred` version (the user's pick, else the movie's default),
/// the preference picks the cut and the device the copy: it plays when it
/// plays as it is and fits the screen, else the best of the copies of its
/// edition, so a 4K default on a 1080p TV plays the 1080p copy of the same
/// cut, never another cut. The Samsung, LG, Android and Apple apps choose
/// so too (`bestFile` in `packages/tv`).
pub fn best_for_device(
    files: &[FileRow],
    preferred: Option<i64>,
    movie: bool,
    screen: Option<i64>,
    plays: impl Fn(&FileRow) -> Plays,
) -> Option<i64> {
    let fits = |f: &FileRow| screen.is_none_or(|lines| f.height.unwrap_or(0) <= lines);
    let preferred = preferred.and_then(|id| files.iter().find(|f| f.id == id));
    if let Some(file) = preferred
        && fits(file)
        && plays(file) == Plays::AsItIs
    {
        return Some(file.id);
    }
    // Files without an edition are a cut of their own.
    let edition = preferred.map(|p| p.edition(movie));
    files
        .iter()
        .filter(|f| edition.as_ref().is_none_or(|e| f.edition(movie) == *e))
        .map(|f| (f, plays(f)))
        .min_by_key(|(f, plays)| {
            (*plays, !fits(f), std::cmp::Reverse(f.height.unwrap_or(0)), std::cmp::Reverse(f.bitrate.unwrap_or(0)))
        })
        .map(|(f, _)| f.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: i64, path: &str, height: i64) -> FileRow {
        FileRow {
            id,
            item_id: 1,
            library_id: 1,
            path: path.into(),
            size: 0,
            mtime: 0,
            container: None,
            duration_ms: None,
            bitrate: None,
            width: None,
            height: Some(height),
            video_codec: None,
            audio_codec: None,
            media_info: None,
            external_subs: "[]".into(),
            fingerprint: None,
            added_subs: "[]".into(),
            edited_edition: None,
        }
    }

    fn cuts() -> Vec<FileRow> {
        vec![
            file(1, "/m/Blade Runner (1982)/Blade Runner (1982) {edition-Final Cut} - 2160p.mkv", 2160),
            file(2, "/m/Blade Runner (1982)/Blade Runner (1982) - 1080p.mkv", 1080),
            file(3, "/m/Blade Runner (1982)/Blade Runner (1982) {edition-Final Cut} - 1080p.mkv", 1080),
            file(4, "/m/Blade Runner (1982)/Blade Runner (1982) {edition-Workprint} - 1080p.mkv", 1080),
        ]
    }

    #[test]
    fn a_choice_finds_its_file_then_its_edition_and_height_then_its_edition() {
        let files = cuts();
        let workprint = Choice::of(&files[3], true);
        assert_eq!(workprint.edition.as_deref(), Some("Workprint"));
        assert_eq!(workprint.find(&files, true), Some(4));
        let replaced = Choice { file_id: 99, ..Choice::of(&files[2], true) };
        assert_eq!(replaced.find(&files, true), Some(3), "the Final Cut at 1080p");
        let upgraded = Choice { file_id: 99, height: Some(720), ..Choice::of(&files[2], true) };
        assert_eq!(upgraded.find(&files, true), Some(1), "the tallest Final Cut");
        let mut default_first = cuts();
        put_first(&mut default_first, Some(&Choice::of(&files[2], true)), true);
        assert_eq!(upgraded.find(&default_first, true), Some(1), "the tallest, not the first listed");
        let untagged = Choice { file_id: 99, height: Some(720), ..Choice::of(&files[1], true) };
        assert_eq!(untagged.find(&files, true), None, "an untagged copy at another height may be any cut");
        let gone = Choice { file_id: 99, edition: Some("Director's Cut".into()), height: Some(1080) };
        assert_eq!(gone.find(&files, true), None);
    }

    #[test]
    fn each_device_plays_its_best_version_of_the_preferred_cut() {
        let files = cuts();
        let all_play = |_: &FileRow| Plays::AsItIs;
        let no_4k = |f: &FileRow| if f.height == Some(2160) { Plays::Converted } else { Plays::AsItIs };
        let best = |preferred, screen, plays: &dyn Fn(&FileRow) -> Plays| {
            best_for_device(&files, preferred, true, screen, plays)
        };
        // Automatic: the tallest that fits the screen and plays as it is; of
        // equals, the first listed.
        assert_eq!(best(None, Some(2160), &all_play), Some(1));
        assert_eq!(best(None, Some(1080), &all_play), Some(2));
        assert_eq!(best(None, Some(2160), &no_4k), Some(2));
        assert_eq!(best(None, None, &all_play), Some(1));
        // A preferred cut plays as the device best plays it.
        assert_eq!(best(Some(1), Some(2160), &all_play), Some(1));
        assert_eq!(best(Some(1), Some(1080), &all_play), Some(3));
        assert_eq!(best(Some(1), Some(2160), &no_4k), Some(3));
        assert_eq!(best(Some(4), Some(2160), &all_play), Some(4));
        // An untagged copy is a cut of its own: no other replaces it.
        assert_eq!(best(Some(2), Some(720), &all_play), Some(2));
        // Converted, the tallest still beats a copy converted too.
        assert_eq!(best(None, Some(2160), &|_: &FileRow| Plays::Converted), Some(1));
    }

    #[test]
    fn an_edition_set_by_hand_is_the_files_and_is_kept_clean() {
        let mut files = cuts();
        files[1].edited_edition = Some("Final Cut".into());
        files[0].edited_edition = Some(String::new());
        assert_eq!((files[0].edition(true), files[0].parsed_edition(true).as_deref()), (None, Some("Final Cut")));
        assert_eq!(files[1].edition(true).as_deref(), Some("Final Cut"));
        // An edited edition is the cut a choice finds and a device keeps to.
        let replaced = Choice { file_id: 99, edition: Some("Final Cut".into()), height: Some(1080) };
        assert_eq!(replaced.find(&files, true), Some(2));
        assert_eq!(best_for_device(&files, Some(2), true, Some(720), |_| Plays::AsItIs), Some(2));

        assert_eq!(clean_edition("  Director's   Cut ").as_deref(), Ok("Director's Cut"));
        assert_eq!(clean_edition("   ").as_deref(), Ok(""));
        assert_eq!(clean_edition(&"é".repeat(EDITION_MAX)).map(|e| e.chars().count()), Ok(EDITION_MAX));
        assert!(clean_edition(&"é".repeat(EDITION_MAX + 1)).is_err());
        for hidden in
            ["a\u{0}b", "a\tb", "a\u{7F}", "\u{200B}", "\u{200D}", "\u{202E}cut", "\u{2067}", "\u{FEFF}", "\u{E0041}"]
        {
            assert!(clean_edition(hidden).is_err(), "{hidden:?}");
        }
        assert_eq!(
            clean_edition("Noir: 4K / B&W").as_deref(),
            Ok("Noir: 4K / B&W"),
            "names are made safe where files are"
        );
        assert_eq!(edition_key(" Final  CUT"), edition_key("final cut"));
    }

    #[test]
    fn the_default_goes_first_and_the_rest_keep_their_order() {
        let mut files = cuts();
        put_first(&mut files, Some(&Choice::of(&cuts()[2], true)), true);
        assert_eq!(files.iter().map(|f| f.id).collect::<Vec<_>>(), [3, 1, 2, 4]);
        let mut files = cuts();
        put_first(&mut files, None, true);
        put_first(&mut files, Some(&Choice { file_id: 99, edition: None, height: Some(480) }), true);
        assert_eq!(files.iter().map(|f| f.id).collect::<Vec<_>>(), [1, 2, 3, 4]);
    }

    #[tokio::test]
    async fn picks_are_remembered_until_the_default_is_picked_again() {
        let dir = crate::testing::tempdir();
        let db = Db::open(&dir.path().join("pley.db")).await.unwrap();
        for sql in [
            "INSERT INTO users (id, username, password_hash, created_at) VALUES (1, 'ann', 'x', 0), (2, 'bo', 'x', 0)",
            "INSERT INTO libraries (id, name, kind, paths, created_at) VALUES (1, 'Movies', 'movies', '[]', 0)",
            "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
             VALUES (1, 1, 'movie', 'movie-1', 'Blade Runner', 'Blade Runner', 0, 0)",
        ] {
            sqlx::query(sql).execute(&db.write).await.unwrap();
        }
        let files = cuts();
        assert_eq!(playing(&db, 1, 1, &files, true).await.unwrap(), Some(1));
        pick(&db, 1, 1, &files, Some(&files[3]), true).await.unwrap();
        assert_eq!(playing(&db, 1, 1, &files, true).await.unwrap(), Some(4));
        assert_eq!(playing(&db, 2, 1, &files, true).await.unwrap(), Some(1), "another user's isn't");
        assert_eq!(picks(&db, 1, &[1, 2]).await.unwrap(), [(1, Choice::of(&files[3], true))]);
        assert!(picks(&db, 2, &[1]).await.unwrap().is_empty());
        let mut shown = files.clone();
        put_pick_first(&db, 1, 1, &mut shown, true).await.unwrap();
        assert_eq!(shown.iter().map(|f| f.id).collect::<Vec<_>>(), [4, 1, 2, 3]);
        // Without a default, the first is a pick like any other: Automatic
        // may play another version.
        pick(&db, 1, 1, &files, Some(&files[0]), true).await.unwrap();
        assert_eq!(picked(&db, 1, 1).await.unwrap(), Some(Choice::of(&files[0], true)));
        set_default(&db, 1, Some(&files[2])).await.unwrap();
        pick(&db, 1, 1, &files, Some(&files[2]), true).await.unwrap();
        assert_eq!(picked(&db, 1, 1).await.unwrap(), None, "the default, picked again, is followed");
    }
}
