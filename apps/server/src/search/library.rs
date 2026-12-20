//! Titles and people: found through the full-text indexes of the database
//! (`items_fts`, `people_fts`, and `items_summary_fts` for movies' and
//! shows' taglines and summaries), with the words
//! of the first two and the pieces of every title and name kept in memory
//! (an [`Index`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::fuzzy::{self, Reading, Words};
use super::text::{Finder, Query, closeness, index_words, match_rank};
use super::trigram::Trigrams;
use crate::catalog::{self, ItemRow, ME_CTE, VISIBLE};
use crate::db::Db;
use crate::people::{PersonSummary, photo_url};

/// What a search looks at before choosing what to show, at most.
const CANDIDATES: i64 = 300;

/// Kinds of items search never finds: extras, and audiobooks' parts, which
/// are their book's files ("Chapter 1", "01", or the book's own title for a
/// book in one file) and would crowd out what the [`CANDIDATES`] are for.
const UNSEARCHED: &str = "('extra', 'part')";

/// How alike a title or name must be to the search to be found when its
/// words find nothing (see [`super::text::similarity`]).
const NEAR: f32 = 0.8;

/// The fewest letters a word of a search needs for summaries to be
/// searched ("neo", "fbi"): words shorter still are in most of them, or
/// mean too little alone.
const SUMMARY_WORD: usize = 3;

/// The fewest letters the last word of a search needs to be completed in
/// summaries ("mart" to "martin", see [`completions`]): fewer begin too many
/// words to say which is meant.
const BEGUN_WORD: usize = 4;

/// The most words a word half typed is completed to: the likeliest, those
/// the most summaries have.
const COMPLETIONS: usize = 8;

/// How many of a word's likeliest completions are looked at for the
/// [`COMPLETIONS`] that summaries a profile may see have.
const LOOKED_AT: usize = 4 * COMPLETIONS;

/// How many times rarer than its likeliest completion a word some summaries
/// have whole is taken as half typed all the same (see [`completions`]).
const RARER: i64 = 10;

/// The most movies and shows a word half typed finds by their summary: they
/// are guesses at what's being typed, after what the search names.
const BEGUN: usize = 10;

/// How many summaries a word of a search may be in and still tell them
/// apart, at least (see [`too_common`]).
const COMMON: i64 = 100;

/// How many summaries the index needs before a word in most of them counts
/// as too common: in fewer, most may share a word that still tells them
/// from the rest.
const FEW: i64 = 20;

/// The rating a movie or show found by its summary counts as when it has
/// none, or one on too few votes: about the middle of those people give, so
/// an unrated title doesn't fall below every poorly rated one.
const UNRATED: f64 = 6.0;

/// How often the index is checked against the library (a cheap query).
const CHECKED: Duration = Duration::from_secs(5);

/// How often it is read again at most: a scan changes the library many
/// times a second, and words half a minute old still read slips well.
const READ: Duration = Duration::from_secs(30);

/// The words of the library's titles and people's names, and their pieces,
/// read from the database when first searched and again after the library
/// changes. Only in memory: nothing of it is written anywhere.
#[derive(Default)]
pub struct Index {
    held: Mutex<Option<Holding>>,
    /// One reading at a time; searches meanwhile use what's held.
    reading: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
struct Holding {
    held: Arc<Held>,
    read_at: Instant,
    checked_at: Instant,
}

#[derive(Default)]
struct Held {
    /// What the library was when read (see [`changes`]).
    changes: Changes,
    titles: Words,
    names: Words,
    title_pieces: Trigrams,
    name_pieces: Trigrams,
    /// How many movies and shows `items_summary_fts` holds, unless it
    /// couldn't be counted.
    summaries: Option<i64>,
}

impl std::fmt::Debug for Index {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("search::Index")
    }
}

impl Index {
    /// What the index holds, read again when the library changed. When it
    /// can't be read, search goes on with what it held (or nothing: words are
    /// then found as typed only) and reads it again later.
    async fn get(&self, db: &Db) -> Arc<Held> {
        let holding = self.held.lock().unwrap().clone();
        if let Some(h) = &holding
            && h.checked_at.elapsed() < CHECKED
        {
            return h.held.clone();
        }
        let _reading = match (self.reading.try_lock(), &holding) {
            (Ok(guard), _) => guard,
            (Err(_), Some(h)) => return h.held.clone(),
            (Err(_), None) => self.reading.lock().await,
        };
        // Checked by another search while this one waited.
        let holding = self.held.lock().unwrap().clone();
        if let Some(h) = &holding
            && h.checked_at.elapsed() < CHECKED
        {
            return h.held.clone();
        }
        let checked = Instant::now();
        let fresh = match (changes(db).await, holding) {
            (Ok(now), Some(h)) if h.held.changes == now || h.read_at.elapsed() < READ => {
                Holding { checked_at: checked, ..h }
            }
            (Ok(now), holding) => match read(db, now).await {
                Ok(held) => Holding { held: Arc::new(held), read_at: checked, checked_at: checked },
                Err(e) => {
                    tracing::warn!("search: the library's words weren't read: {e}");
                    keep(holding, checked)
                }
            },
            (Err(e), holding) => {
                tracing::warn!("search: the library's changes weren't read: {e}");
                keep(holding, checked)
            }
        };
        let held = fresh.held.clone();
        *self.held.lock().unwrap() = Some(fresh);
        held
    }
}

/// What was held, or nothing, until the next try.
fn keep(holding: Option<Holding>, checked: Instant) -> Holding {
    holding.map(|h| Holding { checked_at: checked, ..h }).unwrap_or_else(|| Holding {
        held: Arc::default(),
        read_at: checked,
        checked_at: checked,
    })
}

/// What changes with the titles and names: the libraries' listing versions
/// (bumped by every change to an item), the people (renamed ones by their
/// `updated_at`) and their credits.
type Changes = (i64, i64, i64, i64);

async fn changes(db: &Db) -> sqlx::Result<Changes> {
    sqlx::query_as(
        "SELECT (SELECT COALESCE(SUM(version), 0) FROM listing_versions WHERE scope = 'library'),
                (SELECT COUNT(*) FROM people), (SELECT COALESCE(MAX(updated_at), 0) FROM people),
                (SELECT COUNT(*) FROM item_people)",
    )
    .fetch_one(&db.read)
    .await
}

async fn read(db: &Db, changes: Changes) -> sqlx::Result<Held> {
    let mut conn = db.read.acquire().await?;
    // The indexes' words, through tables of the connection's own (temp)
    // schema: nothing is added to the database.
    for (table, index) in [("search_title_words", "items_fts"), ("search_name_words", "people_fts")] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE VIRTUAL TABLE IF NOT EXISTS temp.{table} USING fts5vocab(main, {index}, row)"
        )))
        .execute(&mut *conn)
        .await?;
    }
    let title_words: Vec<(String, i64)> =
        sqlx::query_as("SELECT term, doc FROM temp.search_title_words").fetch_all(&mut *conn).await?;
    let name_words: Vec<(String, i64)> =
        sqlx::query_as("SELECT term, doc FROM temp.search_name_words").fetch_all(&mut *conn).await?;
    let titles: Vec<(i64, String, Option<String>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT id, title, original_title FROM items WHERE kind NOT IN {UNSEARCHED}"
    )))
    .fetch_all(&mut *conn)
    .await?;
    let names: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, name FROM people WHERE EXISTS (SELECT 1 FROM item_people c WHERE c.person_id = people.id)",
    )
    .fetch_all(&mut *conn)
    .await?;
    // One row for each item the index holds. Summaries never fail a search,
    // nor keep titles from being read again.
    let summaries: Option<i64> = sqlx::query_scalar("SELECT COUNT(*) FROM items_summary_fts_docsize")
        .fetch_one(&mut *conn)
        .await
        .inspect_err(|e| tracing::warn!("search: the summaries' index wasn't counted: {e}"))
        .ok();
    drop(conn);
    let held = tokio::task::spawn_blocking(move || {
        let count = |words: Vec<(String, i64)>| Words::new(words.into_iter().map(|(w, n)| (w, n as u32)));
        let title_names = titles.into_iter().flat_map(|(id, title, original)| {
            let original = original.filter(|o| *o != title);
            std::iter::once((id, title)).chain(original.map(|o| (id, o)))
        });
        Held {
            changes,
            titles: count(title_words),
            names: count(name_words),
            title_pieces: Trigrams::new(title_names),
            name_pieces: Trigrams::new(names),
            summaries,
        }
    })
    .await
    .map_err(|e| sqlx::Error::Protocol(format!("reading the search index: {e}")))?;
    tracing::debug!(
        titles = held.title_pieces.len(),
        names = held.name_pieces.len(),
        words = held.titles.len() + held.names.len(),
        "search index read"
    );
    Ok(held)
}

/// What `pieces` of the index finds alike to `query`: on a thread of its
/// own, as the first search to need them works the pieces out.
async fn alike(index: &Arc<Held>, pieces: fn(&Held) -> &Trigrams, query: String) -> sqlx::Result<Vec<i64>> {
    let index = index.clone();
    tokio::task::spawn_blocking(move || pieces(&index).near(&query, NEAR))
        .await
        .map_err(|e| sqlx::Error::Protocol(format!("searching: {e}")))
}

/// A query FTS5 can't read finds nothing (the words are quoted, so this is
/// for what quoting misses).
fn unless_unreadable<T: Default>(result: sqlx::Result<T>) -> sqlx::Result<T> {
    match result {
        Err(sqlx::Error::Database(e)) if e.message().contains("fts5") => Ok(T::default()),
        other => other,
    }
}

/// Titles `user_id` may see that `input` finds, at most `limit`: by kind
/// (movies, shows, seasons, episodes, then music, then audiobooks), the
/// closest matches first in each.
///
/// Every word of `input` begins a word of the title (or of its original
/// title); a year at the end narrows them to that year's; a word the
/// library doesn't have is read as the closest it has (see
/// [`fuzzy::read`]). When that finds nothing, titles alike enough are found.
/// Movies and shows whose tagline, summary and title have the words between
/// them come too, in the room the titles leave (see [`matching_summaries`]),
/// as [`arrange`] orders them. Summaries never fail a search: when they
/// can't be read, the titles come alone.
pub async fn items(db: &Db, user_id: i64, input: &str, limit: i64) -> sqlx::Result<Vec<ItemRow>> {
    items_kept(db, user_id, input, limit, &|_| true).await
}

/// What [`items`] finds, but only the titles `keep` keeps, before any is
/// cut for the `limit`: the other apps' APIs ask for a kind or a library
/// ("only music"), which titles found by their summary mustn't crowd out.
pub async fn items_kept(
    db: &Db,
    user_id: i64,
    input: &str,
    limit: i64,
    keep: &(dyn Fn(&ItemRow) -> bool + Send + Sync),
) -> sqlx::Result<Vec<ItemRow>> {
    let query = Query::parse(input);
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let limit = limit.max(0) as usize;
    let found = titles(db, user_id, &query, limit as i64, keep).await?;
    let mut summaries = Vec::new();
    if found.rows.len() < limit {
        // The year does to summaries what it did to titles.
        let readings = match found.year {
            Year::Absent => vec![(query.words.clone(), query.written.clone(), None)],
            Year::Narrows(year) => vec![(query.words.clone(), query.written.clone(), Some(year))],
            Year::Word => vec![(query.all_words(), query.all_written(), None)],
            Year::Unknown => vec![
                (query.words.clone(), query.written.clone(), query.year),
                (query.all_words(), query.all_written(), None),
            ],
        };
        // A reading that finds only guesses at a word half typed gives way to one that finds the words as typed.
        let mut guesses = Vec::new();
        for (words, written, year) in readings {
            let reading = (&words[..], &written[..], !query.cut);
            match matching_summaries(db, user_id, &found, reading, year, limit as i64).await {
                Ok(found) if found.iter().all(|r| matches!(r.1, Fit::Begun | Fit::BegunApart)) => {
                    if guesses.is_empty() {
                        guesses = found;
                    }
                }
                Ok(found) => {
                    summaries = found;
                    break;
                }
                Err(e) => tracing::warn!("search: summaries weren't searched: {e}"),
            }
        }
        if summaries.is_empty() {
            summaries = guesses;
        }
    }
    let ids: Vec<i64> = summaries.iter().map(|&(id, _)| id).collect();
    let mut rows = catalog::items_by_ids(db, user_id, &ids).await.unwrap_or_else(|e| {
        tracing::warn!("search: titles found by their summary weren't read: {e}");
        Vec::new()
    });
    rows.retain(|r| keep(r));
    let fit: HashMap<i64, Fit> = summaries.into_iter().collect();
    // A title guessed that a summary finds comes as the summary does, but for one a word half typed finds: both
    // are guesses, and the title's the better.
    let guessed_ids: std::collections::HashSet<i64> = found.guessed.iter().map(|r| r.id).collect();
    rows.retain(|r| !matches!(fit.get(&r.id), Some(Fit::Begun | Fit::BegunApart)) || !guessed_ids.contains(&r.id));
    let read: std::collections::HashSet<i64> = rows.iter().map(|r| r.id).collect();
    let mut guessed = found.guessed;
    guessed.retain(|r| !read.contains(&r.id));
    let (mut close, mut begun, mut scattered) = (Vec::new(), Vec::new(), Vec::new());
    for row in rows {
        match fit.get(&row.id) {
            Some(Fit::Close) => close.push(row),
            Some(Fit::Begun) => begun.push(row),
            _ => scattered.push(row),
        }
    }
    // Only now, of those `keep` keeps: guesses another kind or library would take every place of.
    begun.truncate(BEGUN);
    Ok(arrange(found.rows, Found { close, guessed, begun, scattered }, limit))
}

/// What a search found besides the titles it names, each the best first.
struct Found {
    /// Movies and shows whose summary has the words (see [`Fit::Close`]).
    close: Vec<ItemRow>,
    /// Titles found only by reading a word as another.
    guessed: Vec<ItemRow>,
    /// Summaries with the last word half typed (see [`Fit::Begun`]).
    begun: Vec<ItemRow>,
    /// Summaries with the words apart.
    scattered: Vec<ItemRow>,
}

/// The `limit` best of what a search found, in the order search shows it:
/// titles with the words as typed, or alike to the whole search (`titles`),
/// then movies and shows whose summary has the words, then the titles found
/// only by reading a word as another, then summaries with the last word half
/// typed, then summaries with the words apart (see [`Found`]), each by
/// kind, the best first in each, so a title named comes before any summary
/// whatever its kind. A word in a summary was meant as typed, and the
/// titles read from it as another word are guesses ("heist" read as
/// "hoist"); a slip is seldom a word of any summary ("matirx"), so titles
/// read from slips keep their place. A word half typed is a guess too, and
/// a slip may begin some word of a summary: it comes after them.
fn arrange(titles: Vec<ItemRow>, found: Found, limit: usize) -> Vec<ItemRow> {
    // Stable: the best first in each kind. Titles come by kind already.
    let by_kind = |mut rows: Vec<ItemRow>| {
        rows.sort_by_key(|r| search_order(&r.kind));
        rows
    };
    let Found { close, guessed, begun, scattered } = found;
    titles
        .into_iter()
        .chain(by_kind(close))
        .chain(guessed)
        .chain(by_kind(begun))
        .chain(by_kind(scattered))
        .take(limit)
        .collect()
}

/// What a search found by titles.
struct Titles {
    /// The best of those with the words as typed, or alike to the whole
    /// search when none has them, ranked (see [`rank_items`]).
    rows: Vec<ItemRow>,
    /// The best of those found only by reading a word as another, ranked.
    guessed: Vec<ItemRow>,
    /// Every title of `rows`, the best or not: no
    /// summary brings them again. As many as a search reads, more than it
    /// shows, so those it doesn't read leave it no room for summaries.
    typed: std::collections::HashSet<i64>,
    year: Year,
    /// How many movies and shows the summaries' index held, if counted.
    summaries: Option<i64>,
}

/// What a search's year did to the titles found.
enum Year {
    /// It has none.
    Absent,
    /// It narrowed them to the titles of its years.
    Narrows(i64),
    /// It was a word of their titles ("Blade Runner 2049").
    Word,
    /// Neither found a title.
    Unknown,
}

async fn titles(
    db: &Db,
    user_id: i64,
    query: &Query,
    limit: i64,
    keep: &(dyn Fn(&ItemRow) -> bool + Send + Sync),
) -> sqlx::Result<Titles> {
    let index = db.search.get(db).await;
    let mut reading = fuzzy::read(&query.words, &index.titles).or_written(&query.words, &query.written);
    let mut ids = matching_items(db, user_id, &reading, query.year).await?;
    let mut year = match query.year {
        None => Year::Absent,
        Some(year) if !ids.is_empty() => Year::Narrows(year),
        Some(_) => Year::Unknown,
    };
    if ids.is_empty() && query.year.is_some() {
        // No title of that year: the year is part of the title ("2001: …", "Blade Runner 2049").
        let words = query.all_words();
        reading = fuzzy::read(&words, &index.titles).or_written(&words, &query.all_written());
        ids = matching_items(db, user_id, &reading, None).await?;
        if !ids.is_empty() {
            year = Year::Word;
        }
    }
    let mut rows = catalog::items_by_ids(db, user_id, &ids).await?;
    rows.retain(|r| keep(r));
    let mut found_alike = false;
    if rows.is_empty() {
        let near = alike(&index, |held| &held.title_pieces, query.all_text()).await?;
        rows = catalog::items_by_ids(db, user_id, &near[..near.len().min(CANDIDATES as usize)]).await?;
        rows.retain(|r| keep(r));
        found_alike = true;
    }
    let originals = original_titles(db, rows.iter()).await?;
    // Those found only by words read as others are guesses; titles alike to
    // the whole search are the closest it has, as titles with the words are.
    let (mut rows, mut guessed): (Vec<ItemRow>, Vec<ItemRow>) = if reading.corrected && !found_alike {
        let (words, year) = match year {
            Year::Word => (query.all_words(), None),
            Year::Narrows(year) => (query.words.clone(), Some(year)),
            _ => (query.words.clone(), None),
        };
        let typed = matching_items(db, user_id, &Reading::as_typed(&words), year).await?;
        // A title typed but for its punctuation ("oceans eleven" for "Ocean's Eleven") is typed too: the
        // index splits it into words the search doesn't begin.
        let finder = Finder::new(&query.all_text());
        let named = |r: &ItemRow| {
            [Some(&r.title), Some(&r.sort_title), originals.get(&r.id)].into_iter().flatten().any(|n| finder.finds(n))
        };
        rows.into_iter().partition(|r| typed.contains(&r.id) || named(r))
    } else {
        (rows, Vec::new())
    };
    let typed = rows.iter().map(|r| r.id).collect();
    let limit = limit.max(0) as usize;
    rank_items(&mut rows, query.text(), &originals, found_alike, limit);
    rank_items(&mut guessed, query.text(), &originals, true, limit.saturating_sub(rows.len()));
    Ok(Titles { rows, guessed, typed, year, summaries: index.summaries })
}

/// The original titles of `rows` that have one ("ゴジラ" for The Return of
/// Godzilla), which the titles found don't carry: a search may have typed
/// one whole.
async fn original_titles(db: &Db, rows: impl Iterator<Item = &ItemRow>) -> sqlx::Result<HashMap<i64, String>> {
    let ids = serde_json::to_string(&rows.map(|r| r.id).collect::<Vec<_>>()).unwrap_or_else(|_| "[]".into());
    let found: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, original_title FROM items
         WHERE id IN (SELECT value FROM json_each(?)) AND original_title IS NOT NULL",
    )
    .bind(ids)
    .fetch_all(&db.read)
    .await?;
    Ok(found.into_iter().collect())
}

async fn matching_items(db: &Db, user_id: i64, reading: &Reading, year: Option<i64>) -> sqlx::Result<Vec<i64>> {
    let Some(fts) = reading.fts() else { return Ok(Vec::new()) };
    let years = if year.is_some() { "AND i.year BETWEEN ? AND ?" } else { "" };
    let sql = format!(
        "{ME_CTE} SELECT i.id FROM items_fts f JOIN items i ON i.id = f.rowid
             LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items gp ON gp.id = i.grandparent_id
         WHERE items_fts MATCH ? AND i.kind NOT IN {UNSEARCHED} AND {VISIBLE} {years}
         ORDER BY f.rank LIMIT ?"
    );
    let mut q = sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(user_id).bind(fts);
    if let Some(year) = year {
        q = q.bind(year - 1).bind(year + 1);
    }
    unless_unreadable(q.bind(CANDIDATES).fetch_all(&db.read).await)
}

/// The ids of the movies and shows whose tagline, summary and title have
/// every one of `words` between them (`items_summary_fts`), the closest
/// first, with how closely each fits (see [`rank_summaries`]), but for
/// those the search finds with the words as typed in their title
/// (`titles`). A word is found whole, or as its plural or singular
/// ("dinosaur" finds "dinosaurs") unless that is another, common word
/// ("news" isn't "new"). The last word may be still being typed: when it
/// is half typed ("mart"), the words it begins are found too ("martin", see
/// [`completions`]), after the rest ([`Fit::Begun`]). Any other word is
/// found whole only: it was typed whole, as the search went on past it.
///
/// Only for a search with a word of [`SUMMARY_WORD`] letters or more (two in
/// Chinese, Japanese and Korean, whose words are short), not a number, in
/// few enough of them to tell them apart (see [`too_common`]), or, when
/// each word is common, whose words together are in few ("world war ii").
/// `words` are folded as the index folded the summaries (see
/// [`Query::words`]), with each as `written` where that's another way; words
/// read as others are the titles' own.
async fn matching_summaries(
    db: &Db,
    user_id: i64,
    titles: &Titles,
    (words, written, may_begin): (&[String], &[Option<String>], bool),
    year: Option<i64>,
    limit: i64,
) -> sqlx::Result<Vec<(i64, Fit)>> {
    if !words.iter().any(|w| is_long(w, i64::MAX)) {
        return Ok(Vec::new());
    }
    let mut conn = db.read.acquire().await?;
    // Counted again when the index's count failed, rather than taken as none.
    let summaries = match titles.summaries {
        Some(summaries) => summaries,
        None => sqlx::query_scalar("SELECT COUNT(*) FROM items_summary_fts_docsize").fetch_one(&mut *conn).await?,
    };
    // A plural or singular in too many summaries, while the word typed isn't, is another word ("new" for
    // "news", "doe" for "does"): the word is found only as typed.
    let mut others = Vec::new();
    for word in words {
        let more: Vec<String> = forms(word).into_iter().skip(1).collect();
        if more.is_empty() || is_common(&mut conn, &quoted(word, false), summaries).await? {
            continue;
        }
        for form in more {
            if is_common(&mut conn, &quoted(&form, false), summaries).await? {
                others.push(form);
            }
        }
    }
    let search = SummarySearch {
        user_id,
        words,
        terms: summary_terms(words, written, &others),
        others,
        may_begin,
        year,
        summaries,
        limit: limit.clamp(0, CANDIDATES),
    };
    let mut found = whole_summaries(&mut conn, &search, titles).await?;
    // Words apart in a summary seldom say what it's about ("time" and "travel"): only when nothing closer is found.
    if !titles.rows.is_empty() || found.iter().any(|r| r.1 == Fit::Close) {
        found.retain(|r| r.1 == Fit::Close);
    }
    // What the whole words found stands when the last can't be completed.
    match begun_summaries(&mut conn, &search, titles, &found).await {
        Ok(begun) => found.extend(begun),
        Err(e) => tracing::warn!("search: a word half typed wasn't completed: {e}"),
    }
    Ok(found)
}

/// What [`matching_summaries`] looks for.
struct SummarySearch<'a> {
    user_id: i64,
    words: &'a [String],
    /// Each word as `items_summary_fts` matches it (see [`summary_terms`]).
    terms: Vec<String>,
    /// Plurals and singulars that are other words.
    others: Vec<String>,
    /// Whether the last word may be half typed: not when words were left
    /// out after it (see [`Query::cut`]).
    may_begin: bool,
    year: Option<i64>,
    /// How many movies and shows the index holds.
    summaries: i64,
    limit: i64,
}

/// The summaries with every word of the search whole (see
/// [`matching_summaries`]), ranked.
async fn whole_summaries(
    conn: &mut sqlx::SqliteConnection,
    search: &SummarySearch<'_>,
    titles: &Titles,
) -> sqlx::Result<Vec<(i64, Fit)>> {
    let (words, terms) = (search.words, &search.terms);
    if typed_in_none(conn, words, terms).await? {
        return Ok(Vec::new());
    }
    let mut telling = Vec::new();
    for (word, term) in words.iter().zip(terms).filter(|(w, _)| is_long(w, search.summaries)) {
        if !is_common(conn, term, search.summaries).await? {
            telling.push(word.as_str());
        }
    }
    let fts = terms.join(" AND ");
    if telling.is_empty() && (words.len() < 2 || is_common(conn, &fts, search.summaries).await?) {
        return Ok(Vec::new());
    }
    let in_title = if telling.is_empty() { words.iter().map(String::as_str).collect() } else { telling };
    let found = described(conn, search, &fts, titles.typed.iter().copied(), &in_title).await?;
    Ok(rank_summaries(found, words, &in_title, &search.others, false))
}

/// Whether a word of `words`, looked for in other forms too (`terms`), is in
/// no summary as typed: it's taken as half typed ("inters"), and isn't
/// looked for as its plural or singular.
async fn typed_in_none(conn: &mut sqlx::SqliteConnection, words: &[String], terms: &[String]) -> sqlx::Result<bool> {
    for (word, term) in words.iter().zip(terms) {
        if *term != quoted(word, false) && !term.contains('*') && !is_in_any(conn, &quoted(word, false)).await? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Those of `words`, in order, that a summary `user_id` may see has: the
/// index counts every library's.
async fn seen(conn: &mut sqlx::SqliteConnection, user_id: i64, words: &[String]) -> sqlx::Result<Vec<String>> {
    let terms = serde_json::to_string(&words.iter().map(|w| quoted(w, false)).collect::<Vec<_>>())
        .unwrap_or_else(|_| "[]".into());
    let found: sqlx::Result<Vec<i64>> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "{ME_CTE} SELECT w.key FROM json_each(?) w
         WHERE EXISTS (
             SELECT 1 FROM items_summary_fts f JOIN items i ON i.id = f.rowid
                 LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items gp ON gp.id = i.grandparent_id
             WHERE items_summary_fts MATCH w.value AND {VISIBLE})
         ORDER BY w.key"
    )))
    .bind(user_id)
    .bind(terms)
    .fetch_all(conn)
    .await;
    Ok(unless_unreadable(found)?.into_iter().filter_map(|n| words.get(n as usize).cloned()).collect())
}

/// The summaries [`whole_summaries`] didn't find (`whole`) with the last
/// word of the search completed (see [`completions`]), and the others whole:
/// those with the words side by side ("lighthouse keep" in "a lighthouse
/// keeper"), or the one word, or, when nothing closer is found, apart,
/// ranked: [`items_kept`] shows the best [`BEGUN`] of those its search
/// keeps. None when the last word isn't half typed.
async fn begun_summaries(
    conn: &mut sqlx::SqliteConnection,
    search: &SummarySearch<'_>,
    titles: &Titles,
    whole: &[(i64, Fit)],
) -> sqlx::Result<Vec<(i64, Fit)>> {
    let words = search.words;
    let Some((last, before)) = words.split_last() else { return Ok(Vec::new()) };
    if !search.may_begin || !may_be_begun(last, words) || typed_in_none(conn, before, &search.terms).await? {
        return Ok(Vec::new());
    }
    let likeliest = completions(last, &words_beginning(conn, last).await?, search.summaries);
    // Those the profile may see, the likeliest first: a few at a time, as most profiles see them all.
    let mut completed = Vec::new();
    for some in likeliest.chunks(COMPLETIONS).take(LOOKED_AT / COMPLETIONS) {
        completed.extend(seen(conn, search.user_id, some).await?);
        if completed.len() >= COMPLETIONS {
            break;
        }
    }
    completed.truncate(COMPLETIONS);
    if completed.is_empty() {
        return Ok(Vec::new());
    }
    let mut terms = search.terms.clone();
    let group = completed.iter().map(|c| quoted(c, false)).collect::<Vec<_>>().join(" OR ");
    *terms.last_mut().expect("a word") = format!("({group})");
    // The words before it tell summaries apart as they do whole; the completions each do (see `completions`).
    let mut in_title = Vec::new();
    for (word, term) in before.iter().zip(&terms).filter(|(w, _)| is_long(w, search.summaries)) {
        if !is_common(conn, term, search.summaries).await? {
            in_title.push(word.as_str());
        }
    }
    in_title.push(last);
    let except = titles.typed.iter().copied().chain(whole.iter().map(|&(id, _)| id));
    let found = described(conn, search, &terms.join(" AND "), except, &in_title).await?;
    let mut ranked = rank_summaries(found, words, &in_title, &search.others, true);
    // As with whole words, words apart only when nothing closer is found.
    let close = |found: &[(i64, Fit)]| found.iter().any(|r| r.1 == Fit::Close);
    if !titles.rows.is_empty() || close(whole) || close(&ranked) {
        ranked.retain(|r| r.1 == Fit::Close);
    }
    let begun = |fit| if fit == Fit::Close { Fit::Begun } else { Fit::BegunApart };
    Ok(ranked.into_iter().map(|(id, fit)| (id, begun(fit))).collect())
}

/// The movies and shows `search.user_id` may see whose summaries' index
/// matches `fts`, but for `except`, at most `search.limit`, as
/// [`rank_summaries`] reads them: those with a word of `in_title` in their
/// title, then those with the search's words side by side, come first, so
/// the cut keeps them, then the best rated.
async fn described(
    conn: &mut sqlx::SqliteConnection,
    search: &SummarySearch<'_>,
    fts: &str,
    except: impl Iterator<Item = i64>,
    in_title: &[&str],
) -> sqlx::Result<Vec<Described>> {
    let except = serde_json::to_string(&except.collect::<Vec<_>>()).unwrap_or_else(|_| "[]".into());
    // Only roughly: LIKE folds no accents. rank_summaries tells them apart.
    let some_in_title = in_title.iter().map(|w| quoted(w, true)).collect::<Vec<_>>().join(" OR ");
    let side_by_side = format!("%{}%", search.words.join(" "));
    let years = if search.year.is_some() { "AND i.year BETWEEN ? AND ?" } else { "" };
    // A rating on too few votes means nothing: one voter's 10 isn't above thousands' 8.
    let min_votes = crate::discover::MIN_VOTES;
    let sql = format!(
        "{ME_CTE} SELECT i.id, i.title, i.original_title, i.tagline, i.summary
         FROM items_summary_fts f JOIN items i ON i.id = f.rowid
             LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items gp ON gp.id = i.grandparent_id
         WHERE items_summary_fts MATCH ? AND {VISIBLE} {years}
             AND i.id NOT IN (SELECT value FROM json_each(?))
         ORDER BY i.id IN (SELECT rowid FROM items_fts WHERE items_fts MATCH ?) DESC,
             coalesce(i.tagline, '') || ' ' || coalesce(i.summary, '') LIKE ? DESC,
             coalesce(CASE WHEN i.rating_votes < {min_votes} THEN NULL ELSE i.rating END, {UNRATED:.1}) DESC,
             i.sort_title
         LIMIT ?"
    );
    let mut q = sqlx::query_as::<_, Described>(sqlx::AssertSqlSafe(sql)).bind(search.user_id).bind(fts);
    if let Some(year) = search.year {
        q = q.bind(year - 1).bind(year + 1);
    }
    let q = q.bind(except).bind(some_in_title).bind(side_by_side).bind(search.limit);
    unless_unreadable(q.fetch_all(conn).await)
}

/// Whether the last word of a search, `word`, may be half typed: of
/// [`BEGUN_WORD`] letters or more and not a number. Words of Chinese,
/// Japanese or Korean, and those beside them, are found by their beginning
/// already (see [`summary_terms`]).
fn may_be_begun(word: &str, words: &[String]) -> bool {
    word.chars().count() >= BEGUN_WORD
        && !word.chars().all(char::is_numeric)
        && !word.chars().any(is_cjk)
        && !beside_cjk(words).any(|w| w == word)
}

/// The words of the summaries' index that begin with `word`, and `word`
/// and its other forms ("river" for "rivers") when it has them, with how
/// many summaries have each: through a table of the connection's own
/// (temp) schema, as [`read`] reads the titles' words.
async fn words_beginning(conn: &mut sqlx::SqliteConnection, word: &str) -> sqlx::Result<Vec<(String, i64)>> {
    sqlx::query(
        "CREATE VIRTUAL TABLE IF NOT EXISTS temp.search_summary_words USING fts5vocab(main, items_summary_fts, row)",
    )
    .execute(&mut *conn)
    .await?;
    // fts5vocab reads only the words between the bounds for >= and <= (not <).
    let found = sqlx::query_as("SELECT term, doc FROM temp.search_summary_words WHERE term >= ? AND term <= ?")
        .bind(word)
        .bind(format!("{word}\u{10FFFF}"))
        .fetch_all(&mut *conn)
        .await;
    let mut found: Vec<(String, i64)> = unless_unreadable(found)?;
    for form in forms(word).into_iter().filter(|f| f.as_str() < word) {
        let docs = sqlx::query_scalar("SELECT doc FROM temp.search_summary_words WHERE term = ?")
            .bind(&form)
            .fetch_optional(&mut *conn)
            .await;
        if let Some(docs) = unless_unreadable(docs)? {
            found.push((form, docs));
        }
    }
    Ok(found)
}

/// What the last word of a search, `word`, may be completed to in
/// summaries, the likeliest first (those in the most summaries), from the
/// words of the index that begin with it and its forms (`found`, with how
/// many summaries have each, see [`words_beginning`]), or nothing when it
/// isn't half typed. It is when no summary has it whole, nor as its plural
/// or singular, or when it's [`RARER`] times rarer than its likeliest
/// completion ("mart" in a few summaries, "martin" in hundreds); "star"
/// isn't, beside "starring". Completions in too many summaries to tell
/// them apart are left out ("ther" isn't completed to "there"), and its
/// plural, which it finds whole, unless no summary has the word as typed:
/// it's half typed then, as [`whole_summaries`] takes it ("keeper" to
/// "keepers").
fn completions(word: &str, found: &[(String, i64)], summaries: i64) -> Vec<String> {
    let typed = found.iter().any(|(w, docs)| w == word && *docs > 0);
    let forms = if typed { forms(word) } else { Vec::new() };
    let whole: i64 = found.iter().filter(|(w, _)| forms.contains(w)).map(|(_, docs)| docs).sum();
    let mut begun: Vec<&(String, i64)> = found
        .iter()
        .filter(|(w, docs)| w.starts_with(word) && !forms.contains(w) && !too_common(*docs, summaries))
        .collect();
    begun.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    match begun.first() {
        Some((_, likeliest)) if whole == 0 || whole.saturating_mul(RARER) < *likeliest => {
            begun.into_iter().map(|(w, _)| w.clone()).collect()
        }
        _ => Vec::new(),
    }
}

/// Whether `term` is in too many of the index's `summaries` to tell them
/// apart (see [`too_common`]). The index counts it as a search matches it,
/// its tokenizer folding it, and stops counting past what's too many.
async fn is_common(conn: &mut sqlx::SqliteConnection, term: &str, summaries: i64) -> sqlx::Result<bool> {
    let most = most_summaries(summaries);
    let docs: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM (SELECT 1 FROM items_summary_fts WHERE items_summary_fts MATCH ? LIMIT ?)",
    )
    .bind(term)
    .bind(most + 1)
    .fetch_one(conn)
    .await?;
    Ok(too_common(docs, summaries))
}

/// Whether `term` is in any summary.
async fn is_in_any(conn: &mut sqlx::SqliteConnection, term: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM items_summary_fts WHERE items_summary_fts MATCH ?)")
        .bind(term)
        .fetch_one(conn)
        .await
}

/// The words of a search in Chinese, Japanese or Korean that aren't, of
/// three letters or more or two digits ("CIA", "007"): their text puts no
/// space between such a word and what follows ("CIA는", "2049年"), so they
/// are found by their beginning. Single letters aren't, as those would
/// make the index read most of itself.
fn beside_cjk(words: &[String]) -> impl Iterator<Item = &str> {
    let cjk = words.iter().any(|w| w.chars().all(is_cjk));
    words.iter().map(String::as_str).filter(move |w| {
        let letters = w.chars().count();
        cjk && !w.chars().all(is_cjk) && (letters >= 3 || (letters >= 2 && w.chars().all(char::is_numeric)))
    })
}

/// Whether a word of a search tells the index's `summaries` apart by its
/// length (see [`matching_summaries`]); a number never does. One of
/// [`SUMMARY_WORD`] letters only does among [`FEW`] summaries or more,
/// where a common one ("the", "his") shows as such.
fn is_long(word: &str, summaries: i64) -> bool {
    let letters = word.chars().count();
    let fewest = if summaries >= FEW { SUMMARY_WORD } else { SUMMARY_WORD + 1 };
    !word.chars().all(char::is_numeric) && (letters >= fewest || (letters >= 2 && word.chars().all(is_cjk)))
}

/// Whether a word in `docs` of the index's `summaries` is too common to tell
/// them apart ("with", "from", "dans", "nicht"): in more than a hundredth of
/// them and more than [`COMMON`], so a small library's words count, or in
/// more than half of [`FEW`] or more, so even a small library's "the"
/// doesn't.
fn too_common(docs: i64, summaries: i64) -> bool {
    docs > most_summaries(summaries)
}

/// The most summaries a word may be in and tell them apart (see [`too_common`]).
fn most_summaries(summaries: i64) -> i64 {
    let most = COMMON.max(summaries / 100);
    if summaries >= FEW { most.min(summaries / 2) } else { most }
}

/// Each of `words` as `items_summary_fts` matches it: whole, or as its
/// plural or singular (see [`forms`]) but for those in `others`. Words with
/// Chinese, Japanese or Korean in them, and words beside them (see
/// [`beside_cjk`]), are found by their beginning instead: the tokenizer
/// keeps a run of them as one word, so a word of them is found where a run
/// begins.
fn summary_terms(words: &[String], written: &[Option<String>], others: &[String]) -> Vec<String> {
    let beside: Vec<&str> = beside_cjk(words).collect();
    let written = written.iter().chain(std::iter::repeat(&None));
    words
        .iter()
        .zip(written)
        .map(|(w, written)| {
            let mut terms: Vec<String> = if w.chars().any(is_cjk) || beside.contains(&w.as_str()) {
                vec![quoted(w, true)]
            } else {
                forms(w).iter().filter(|f| !others.contains(f)).map(|f| quoted(f, false)).collect()
            };
            // Written in compatibility forms ("第２次"): found as written too.
            if let Some(written) = written {
                terms.push(quoted(written, w.chars().any(is_cjk) || beside.contains(&w.as_str())));
            }
            if terms.len() == 1 { terms.remove(0) } else { format!("({})", terms.join(" OR ")) }
        })
        .collect()
}

/// `word`, and its plural or singular in English, which most summaries are
/// written in ("dinosaur" and "dinosaurs", "city" and "cities", "movies"
/// and "movie"): only for words of plain letters, three or more, and the
/// forms left with as many.
fn forms(word: &str) -> Vec<String> {
    let mut forms = vec![word.to_owned()];
    if word.len() < 3 || !word.bytes().all(|b| b.is_ascii_lowercase()) {
        return forms;
    }
    let plural = word.ends_with('s') && !word.ends_with("ss");
    if !plural {
        let after_vowel = |stem: &str| stem.ends_with(['a', 'e', 'i', 'o', 'u']);
        forms.push(match word.strip_suffix('y') {
            Some(stem) if !after_vowel(stem) => format!("{stem}ies"),
            _ if word.ends_with(['s', 'x', 'z']) || word.ends_with("ch") || word.ends_with("sh") => format!("{word}es"),
            _ => format!("{word}s"),
        });
    } else {
        if let Some(stem) = word.strip_suffix("ies") {
            forms.push(format!("{stem}y"));
        }
        let es = ["sses", "xes", "zes", "ches", "shes"].iter().any(|end| word.ends_with(end));
        forms.push(word[..word.len() - if es { 2 } else { 1 }].to_owned());
    }
    forms.retain(|f| f.len() >= 3);
    forms
}

/// `word` quoted for FTS5, as a word's beginning when `begins`.
fn quoted(word: &str, begins: bool) -> String {
    format!("\"{}\"{}", word.replace('"', "\"\""), if begins { "*" } else { "" })
}

/// An item found by its summary: id, title, original title, tagline, summary.
type Described = (i64, String, Option<String>, Option<String>, Option<String>);

/// How closely a summary fits a search of several words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// The words side by side, in the order typed ("time travel"), or some
    /// in the title and the rest so in the summary ("matrix neo"); every
    /// summary found for a search of one word.
    Close,
    /// As close, with the last word half typed (see [`completions`]).
    Begun,
    /// As scattered, with the last word half typed.
    BegunApart,
    /// The words apart ("time" here, "travel" there).
    Scattered,
}

/// `found` (the best rated first), the closest to `words` first, with how
/// closely each fits: the words side by side in the title, tagline or
/// summary ("walter white"); then some of them beginning words of the title
/// and the rest side by side in the tagline or summary, the more in the
/// title the closer ("matrix neo" finds The Matrix before a film about it);
/// then the rest, scattered. `in_title` are the words counted in a title
/// (those that tell summaries apart): "the" in one says little, nor is it
/// needed side by side with the others at either end of the search. Words
/// fit as their plural or singular too, but for those in `others`, and the
/// last by its beginning when it is `begun` (half typed).
fn rank_summaries(
    found: Vec<Described>,
    words: &[String],
    in_title: &[&str],
    others: &[String],
    begun: bool,
) -> Vec<(i64, Fit)> {
    let cjk = words.iter().any(|w| w.chars().any(is_cjk));
    let words: Vec<String> = words.iter().flat_map(|w| index_words(w)).collect();
    let forms: Vec<Vec<String>> =
        words.iter().map(|w| forms(w).into_iter().filter(|f| f == w || !others.contains(f)).collect()).collect();
    // Beside Chinese, Japanese and Korean a word may begin a run of them, as it was found.
    let fits = |token: &str, n: usize| {
        if cjk || (begun && n + 1 == words.len()) {
            token.starts_with(words[n].as_str())
        } else {
            forms[n].iter().any(|f| f == token)
        }
    };
    let side_by_side = |text: &[String], wanted: &[usize]| {
        !wanted.is_empty()
            && text.windows(wanted.len()).any(|run| run.iter().zip(wanted).all(|(token, &n)| fits(token, n)))
    };
    let in_title: Vec<String> = in_title.iter().flat_map(|w| index_words(w)).collect();
    // From the first word that tells summaries apart to the last: "the lighthouse" is side by side wherever
    // "lighthouse" is, "lord of the rings" only where all four are.
    let telling = |n: &usize| in_title.contains(&words[*n]);
    let all: Vec<usize> = (0..words.len()).collect();
    let first = all.iter().position(telling).unwrap_or(0);
    let last = all.iter().rposition(telling).unwrap_or(all.len().saturating_sub(1));
    let phrase = &all[first..=last.max(first).min(all.len().saturating_sub(1))];
    let mut ranked: Vec<(u8, std::cmp::Reverse<usize>, i64)> = found
        .into_iter()
        .map(|(id, title, original, tagline, summary)| {
            let titled: Vec<String> = [Some(title), original].iter().flatten().flat_map(|t| index_words(t)).collect();
            let texts: Vec<Vec<String>> = [tagline, summary].iter().flatten().map(|t| index_words(t)).collect();
            let begins_title = |n: &usize| titled.iter().any(|t| t.starts_with(words[*n].as_str()));
            let counted = all.iter().filter(|&n| begins_title(n) && telling(n)).count();
            let rest: Vec<usize> = phrase.iter().copied().filter(|n| !begins_title(n)).collect();
            let fit = if phrase.len() <= 1
                || side_by_side(&titled, phrase)
                || texts.iter().any(|t| side_by_side(t, phrase))
            {
                (0, counted)
            } else if counted > 0 && (rest.is_empty() || texts.iter().any(|t| side_by_side(t, &rest))) {
                (1, counted)
            } else {
                (2, 0)
            };
            (fit.0, std::cmp::Reverse(fit.1), id)
        })
        .collect();
    // Stable: the best rated first among equals.
    ranked.sort_by_key(|&(fit, counted, _)| (fit, counted));
    ranked.into_iter().map(|(fit, _, id)| (id, if fit < 2 { Fit::Close } else { Fit::Scattered })).collect()
}

/// Whether `c` is a letter of Chinese, Japanese or Korean.
fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11FF}' // Hangul Jamo
        | '\u{3005}'..='\u{3007}' // 々, 〆, 〇
        | '\u{3040}'..='\u{30FF}' // Hiragana, Katakana
        | '\u{3130}'..='\u{318F}' // Hangul compatibility Jamo
        | '\u{3400}'..='\u{4DBF}' // CJK Extension A
        | '\u{4E00}'..='\u{9FFF}' // CJK Unified Ideographs
        | '\u{AC00}'..='\u{D7AF}' // Hangul syllables
        | '\u{F900}'..='\u{FAFF}' // CJK compatibility ideographs
        | '\u{20000}'..='\u{323AF}' // CJK Extensions B to H
    )
}

/// Where a kind of item comes in search results: movies, shows, seasons
/// and episodes, then music, then audiobooks.
fn search_order(kind: &str) -> u8 {
    match kind {
        "movie" => 0,
        "show" => 1,
        "season" => 2,
        "episode" => 3,
        "artist" => 4,
        "album" => 5,
        "track" => 6,
        "audiobook" => 7,
        _ => 8,
    }
}

/// Keeps the `limit` best of `rows` (in the index's order of relevance) for
/// `text`, the search folded, and puts them in the order search shows them.
/// The best: whole titles, then their beginnings, then a word onwards (a
/// sort title without its "The" counts too, as does an original title in
/// `originals`), top-level items before seasons, albums, episodes and
/// tracks that match as well, so a large library's episodes don't crowd
/// out the movie whose name was typed. When words were read as others
/// (`near`), the titles closest to what was typed come first among equals.
fn rank_items(rows: &mut Vec<ItemRow>, text: &str, originals: &HashMap<i64, String>, near: bool, limit: usize) {
    let depth = |kind: &str| match kind {
        "movie" | "show" | "artist" | "audiobook" => 0,
        "album" | "season" => 1,
        _ => 2,
    };
    rows.sort_by_cached_key(|r| {
        let names = [Some(&r.title), Some(&r.sort_title), originals.get(&r.id)];
        let names = names.iter().flatten();
        let rank = names.clone().map(|name| match_rank(text, name)).min().unwrap_or(u8::MAX);
        let close = if near {
            names.map(|name| closeness(&super::text::fold(name), text)).min().unwrap_or(std::cmp::Reverse(0))
        } else {
            std::cmp::Reverse(0)
        };
        (rank, close, depth(&r.kind))
    });
    rows.truncate(limit);
    rows.sort_by_key(|r| search_order(&r.kind));
}

/// People whose name `input` finds (as titles are found, see [`items`]),
/// among those credited in items `user_id` may see: the closest names
/// first (the whole name, then its beginning, …), the most credited first
/// among them.
pub async fn people(db: &Db, user_id: i64, input: &str, limit: i64) -> sqlx::Result<Vec<PersonSummary>> {
    let query = Query::parse(input);
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let index = db.search.get(db).await;
    // Names have no years: a year is a word.
    let words = query.all_words();
    let reading = fuzzy::read(&words, &index.names).or_written(&words, &query.all_written());
    let mut rows = match reading.fts() {
        Some(fts) => unless_unreadable(credited(db, user_id, Candidates::Matching(&fts), limit).await)?,
        None => Vec::new(),
    };
    let mut near = reading.corrected;
    if rows.is_empty() {
        let found = alike(&index, |held| &held.name_pieces, query.all_text()).await?;
        let found = serde_json::to_string(&found[..found.len().min(CANDIDATES as usize)]).unwrap_or_default();
        rows = credited(db, user_id, Candidates::Ids(&found), limit).await?;
        near = true;
    }
    let text = query.all_text();
    rows.sort_by_cached_key(|(_, name, _)| {
        let close = if near { closeness(&super::text::fold(name), &text) } else { std::cmp::Reverse(0) };
        (match_rank(&text, name), close)
    });
    rows.truncate(limit.max(0) as usize);
    Ok(rows
        .into_iter()
        .map(|(id, name, photo)| PersonSummary { id, photo_url: photo_url(id, photo.as_deref()), name })
        .collect())
}

/// The people a search looks at.
enum Candidates<'a> {
    /// Those whose name matches an FTS5 query.
    Matching(&'a str),
    /// These, a JSON array of their ids.
    Ids(&'a str),
}

/// Of `candidates`, those credited in items `user_id` may see, most
/// credited first: more than `limit`, for a name typed in full whose person
/// has few credits. Someone with access limits gets the 200 best ranked by
/// the credits they can see.
async fn credited(
    db: &Db,
    user_id: i64,
    candidates: Candidates<'_>,
    limit: i64,
) -> sqlx::Result<Vec<(i64, String, Option<String>)>> {
    let shown = limit.max(100);
    let (from, arg) = match candidates {
        Candidates::Matching(fts) => ("people_fts f JOIN people pe ON pe.id = f.rowid WHERE people_fts MATCH ?", fts),
        Candidates::Ids(ids) => ("people pe WHERE pe.id IN (SELECT value FROM json_each(?))", ids),
    };
    // Labels a profile never sees hide titles from it without an age limit.
    let unrestricted: bool = sqlx::query_scalar(
        "SELECT is_admin OR (all_libraries AND max_age IS NULL
                             AND NOT EXISTS (SELECT 1 FROM user_label_rules r WHERE r.user_id = users.id AND r.kind = 'hide'))
         FROM users WHERE id = ?",
    )
    .bind(user_id)
    .fetch_optional(&db.read)
    .await?
    .unwrap_or(false);
    if unrestricted {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT pe.id, pe.name, pe.photo_url FROM {from}
               AND EXISTS (SELECT 1 FROM item_people c WHERE c.person_id = pe.id)
             ORDER BY (SELECT COUNT(*) FROM item_people c WHERE c.person_id = pe.id) DESC, pe.name LIMIT ?"
        )))
        .bind(arg)
        .bind(shown)
        .fetch_all(&db.read)
        .await
    } else {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{ME_CTE}, candidates AS (
                 SELECT pe.id, pe.name, pe.photo_url FROM {from}
                 ORDER BY (SELECT COUNT(*) FROM item_people c WHERE c.person_id = pe.id) DESC, pe.name LIMIT 200),
             counted AS (
                 SELECT c.id, c.name, c.photo_url,
                        (SELECT COUNT(*) FROM item_people ip JOIN items i ON i.id = ip.item_id
                             LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items gp ON gp.id = i.grandparent_id
                         WHERE ip.person_id = c.id AND {VISIBLE}) AS visible
                 FROM candidates c)
             SELECT id, name, photo_url FROM counted WHERE visible > 0 ORDER BY visible DESC, name LIMIT ?"
        )))
        .bind(user_id)
        .bind(arg)
        .bind(shown)
        .fetch_all(&db.read)
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_by_kind_closest_first() {
        let row = |id, kind, title: &str| ItemRow::test_row(id, kind, title);
        let heat = Query::parse("heat");
        // In the index's order: an episode, a longer movie title, an album,
        // the movie of that name, a show beginning with it.
        let mut rows = vec![
            row(1, "episode", "Heat"),
            row(2, "movie", "Heat Wave"),
            row(3, "album", "Heat"),
            row(4, "movie", "Heat"),
            row(5, "show", "Heatwave"),
        ];
        rank_items(&mut rows, heat.text(), &HashMap::new(), false, 10);
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, [4, 2, 5, 1, 3]);

        // Fewer than found: whole titles stay, the movie and then the album
        // before the episode of the same name.
        let mut rows = vec![
            row(1, "episode", "Heat"),
            row(2, "movie", "Heat Wave"),
            row(3, "album", "Heat"),
            row(4, "movie", "Heat"),
        ];
        rank_items(&mut rows, heat.text(), &HashMap::new(), false, 2);
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, [4, 3]);

        // A sort title counts: "Office" is the whole of "The Office".
        let office_query = Query::parse("office");
        let mut office = row(1, "show", "The Office");
        office.sort_title = "Office".into();
        let mut rows = vec![row(2, "movie", "Office Space"), office];
        rank_items(&mut rows, office_query.text(), &HashMap::new(), false, 10);
        assert_eq!(rows[1].id, 1);
        rank_items(&mut rows, office_query.text(), &HashMap::new(), false, 1);
        assert_eq!(rows[0].id, 1);
    }

    #[test]
    fn an_original_title_typed_whole_is_a_whole_title() {
        let row = |id, kind, title: &str| ItemRow::test_row(id, kind, title);
        let mut rows = vec![row(1, "movie", "Shin Godzilla"), row(2, "movie", "The Return of Godzilla")];
        let originals = HashMap::from([(1, "シン・ゴジラ".to_owned()), (2, "ゴジラ".to_owned())]);
        rank_items(&mut rows, Query::parse("ゴジラ").text(), &originals, false, 10);
        assert_eq!(rows[0].id, 2);
    }

    #[test]
    fn summaries_with_the_words_side_by_side_or_in_their_title_come_first() {
        let found = |id, title: &str, summary: &str| (id, title.to_owned(), None, None, Some(summary.to_owned()));
        let words = |q: &str| Query::parse(q).words;
        let ranked = |found, q: &str, in_title: &[&str]| rank_summaries(found, &words(q), in_title, &[], false);
        // As found, the best rated first.
        let white = vec![
            found(1, "The Woman in White", "Walter Hartright meets a woman."),
            found(2, "Breaking Bad", "Walter White, a chemistry teacher, turns to crime."),
            found(3, "Holiday Inn", "Walter sings while Ted White dances."),
        ];
        let close = |ids: &[i64]| ids.iter().map(|&id| (id, Fit::Close)).collect::<Vec<_>>();
        let mut expected = close(&[2, 1]);
        expected.push((3, Fit::Scattered));
        assert_eq!(ranked(white, "walter white", &["walter", "white"]), expected, "side by side, then in the title");
        let matrix = vec![
            found(4, "Making the Future", "How The Matrix and its hero Neo changed action films."),
            found(5, "The Matrix", "A hacker named Neo learns the world is a simulation."),
        ];
        let expected = vec![(5, Fit::Close), (4, Fit::Scattered)];
        assert_eq!(ranked(matrix, "matrix neo", &["matrix", "neo"]), expected, "in the title, then apart");
        // Plurals fit as the word does; one word always fits.
        let dinosaurs = vec![found(6, "Jurassic Park", "Dinosaurs escape."), found(7, "Dino Dan", "A dinosaur fan.")];
        assert_eq!(ranked(dinosaurs, "dinosaur", &["dinosaur"]), close(&[6, 7]), "as found");
        let travel = vec![
            found(8, "Twelve Monkeys", "A convict sent back by time-travel."),
            found(9, "Dead", "Over time they travel."),
        ];
        assert_eq!(ranked(travel, "time travel", &["time", "travel"])[0], (8, Fit::Close), "split as the index splits");
        // Words of the title are compared folded: "Amélie" has "amelie".
        let amelie =
            vec![found(10, "Harbor", "Amélie keeps a lighthouse."), found(11, "Amélie", "A waitress in Paris.")];
        assert_eq!(ranked(amelie, "AMELIE", &["amelie"]), close(&[11, 10]));
        // Words that don't tell summaries apart aren't needed beside the others at either end.
        let keeper = vec![found(12, "Coast", "A lighthouse keeper."), found(13, "Rings", "The lord of all rings.")];
        assert_eq!(ranked(keeper.clone(), "the lighthouse", &["lighthouse"])[0], (12, Fit::Close));
        assert_eq!(ranked(keeper, "lord of the rings", &["lord", "rings"])[1], (13, Fit::Scattered), "but between");
    }

    #[test]
    fn summaries_are_searched_for_words_that_tell_them_apart() {
        let long = |w| is_long(w, 1_000);
        assert!(long("neo") && long("heist") && long("宇宙") && long("가족") && long("人々"));
        assert!(!long("ii") && !long("宇") && !long("2049") && !long("١٢٣٤"), "short, or a number");
        assert!(!is_long("the", 19) && is_long("heist", 19), "too few summaries to tell common words");
        // A small library's words count but for those in most of them; a large one's common words don't.
        assert!(!too_common(40, 90) && !too_common(100, 500) && too_common(50, 90) && !too_common(3, 5));
        assert!(too_common(101, 500) && too_common(2_501, 250_040));
        assert!(!too_common(2_500, 250_040));
    }

    #[test]
    fn summaries_find_words_whole_or_as_plurals_and_chinese_where_a_run_begins() {
        let words = |q: &str| Query::parse(q).words;
        let fts = |q: &str| summary_terms(&words(q), &Query::parse(q).written, &[]).join(" AND ");
        assert_eq!(fts("a star is born"), r#""a" AND ("star" OR "stars") AND "is" AND ("born" OR "borns")"#);
        assert_eq!(fts("dinosaurs"), r#"("dinosaurs" OR "dinosaur")"#);
        let news = summary_terms(&words("news"), &[None], &["new".into()]);
        assert_eq!(news, [r#""news""#], "but for another word");
        assert_eq!(fts("city boxes"), r#"("city" OR "cities") AND ("boxes" OR "box")"#);
        assert_eq!(forms("movies"), ["movies", "movy", "movie"]);
        assert_eq!(forms("day"), ["day", "days"]);
        assert_eq!(fts("東京 night"), r#""東京"* AND "night"*"#, "beside them, begun");
        assert_eq!(fts("가족 night"), r#""가족"* AND "night"*"#);
        assert_eq!(fts("Ocean's"), r#"("ocean" OR "oceans") AND "s""#, "split as the index splits");
        assert_eq!(fts("第２次 Cœur"), r#"("第2次"* OR "第２次"*) AND ("coeur" OR "coeurs")"#, "as written too");
        // Beside Chinese, Japanese or Korean, Latin words and numbers are begun too, but for single letters.
        assert_eq!(fts("CIA 요원 007"), r#""cia"* AND "요원"* AND "007"*"#);
        assert_eq!(forms("glass"), ["glass", "glasses"], "not made singular");
    }

    #[test]
    fn a_word_half_typed_is_completed_to_the_likeliest_words_it_begins() {
        let found = |words: &[(&str, i64)]| words.iter().map(|&(w, n)| (w.to_owned(), n)).collect::<Vec<_>>();
        // In no summary whole: the words it begins, those in the most summaries first.
        let mart = found(&[("martha", 3), ("martial", 40), ("martin", 400)]);
        assert_eq!(completions("mart", &mart, 50_000), ["martin", "martial", "martha"]);
        // Whole in a few, against hundreds it begins: still half typed.
        let mart = found(&[("mart", 3), ("martial", 40), ("martin", 400)]);
        assert_eq!(completions("mart", &mart, 50_000), ["martin", "martial"]);
        // Whole about as often as the words it begins: meant as typed.
        let star = found(&[("star", 900), ("starring", 1_200), ("stars", 300), ("start", 2_000)]);
        assert_eq!(completions("star", &star, 250_000), none(), "star isn't starring");
        // Its plural and singular count as the word whole, and aren't completions: they're found whole already.
        let keeper = found(&[("keeper", 30), ("keepers", 3), ("keepersake", 40)]);
        assert_eq!(completions("keepers", &keeper, 50_000), none(), "keeper, before it, counts");
        assert_eq!(completions("keeper", &keeper, 50_000), none());
        // Unless no summary has the word as typed: it's half typed, and its plural the likeliest completion.
        let keepers = found(&[("keepers", 30), ("keepersake", 1)]);
        assert_eq!(completions("keeper", &keepers, 50_000), ["keepers", "keepersake"]);
        // Too common to tell summaries apart: left out, and the next in line kept.
        let ther = found(&[("therapist", 20), ("there", 9_000), ("these", 4_000)]);
        assert_eq!(completions("ther", &ther, 50_000), ["therapist"]);
        assert_eq!(completions("ther", &found(&[("there", 9_000)]), 50_000), none());
        // Ties in order; nothing that doesn't begin with it ("marts" isn't for "marti").
        let many: Vec<(String, i64)> = (0..12).map(|i| (format!("marti{i:02}"), 5)).collect();
        assert_eq!(completions("marti", &many, 50_000)[..2], ["marti00", "marti01"]);
        assert_eq!(completions("marti", &found(&[("martz", 9)]), 50_000), none());

        fn none() -> Vec<String> {
            Vec::new()
        }
    }

    #[test]
    fn only_a_last_word_of_four_letters_or_more_may_be_half_typed() {
        let begun = |q: &str| {
            let words = Query::parse(q).words;
            may_be_begun(words.last().unwrap(), &words)
        };
        assert!(begun("mart") && begun("radioactive spid") && begun("чёрн") && begun("przyjac"));
        assert!(!begun("mar") && !begun("2049"), "short, or a number");
        // A year read as a word of the title ("Blade Runner 2049") is last then.
        let year_as_word = Query::parse("blade runner 2049").all_words();
        assert!(!may_be_begun("2049", &year_as_word));
        assert!(!begun("東京タワー") && !begun("東京 night"), "found by their beginning already");
    }

    #[test]
    fn a_word_half_typed_fits_by_its_beginning() {
        let found = |id, summary: &str| (id, "Coast".to_owned(), None, None, Some(summary.to_owned()));
        let words = Query::parse("lighthouse keep").words;
        let coast = || vec![found(1, "A lighthouse keeper on the coast."), found(2, "A keeper of the lighthouse.")];
        let begun = rank_summaries(coast(), &words, &["lighthouse", "keep"], &[], true);
        assert_eq!(begun, [(1, Fit::Close), (2, Fit::Scattered)], "side by side, then apart");
        let whole = rank_summaries(coast(), &words, &["lighthouse", "keep"], &[], false);
        assert_eq!(whole, [(1, Fit::Scattered), (2, Fit::Scattered)], "whole, keep isn't keeper");
    }

    #[test]
    fn titles_then_close_summaries_then_guesses_then_words_half_typed_then_words_apart() {
        let row = |id, kind, title: &str| ItemRow::test_row(id, kind, title);
        let found = Found {
            close: vec![row(2, "show", "Coast"), row(3, "movie", "Harbor")],
            guessed: vec![row(4, "movie", "Hoist")],
            begun: vec![row(5, "show", "Tides"), row(6, "movie", "Storm")],
            scattered: vec![row(7, "movie", "Gale")],
        };
        let ids = |rows: Vec<ItemRow>| rows.into_iter().map(|r| r.id).collect::<Vec<_>>();
        let titles = vec![row(1, "movie", "Lighthouse")];
        assert_eq!(ids(arrange(titles.clone(), found, 10)), [1, 3, 2, 4, 6, 5, 7], "each group by kind");
        let found = Found { close: vec![], guessed: vec![], begun: vec![row(6, "movie", "Storm")], scattered: vec![] };
        assert_eq!(ids(arrange(titles, found, 1)), [1], "the limit cuts the last first");
    }

    #[test]
    fn titles_read_from_slips_come_closest_first() {
        let row = |id, kind, title: &str| ItemRow::test_row(id, kind, title);
        let mut rows =
            vec![row(1, "movie", "The Mother"), row(2, "movie", "The Matrix Reloaded"), row(3, "movie", "The Matrix")];
        rank_items(&mut rows, Query::parse("the matirx").text(), &HashMap::new(), true, 1);
        assert_eq!(rows[0].id, 3);
    }
}
