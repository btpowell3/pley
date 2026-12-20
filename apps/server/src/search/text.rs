//! Text as search compares it: folded, split into words, and how close two
//! strings are.

use unicode_normalization::UnicodeNormalization;

/// Most words of a query that count; the rest are left out.
pub const MAX_WORDS: usize = 8;

/// Most characters of a search that count, and of a word: a search is
/// typed, and the work done for a word grows with its length squared.
pub const MAX_CHARS: usize = 200;
pub const MAX_WORD_CHARS: usize = 40;

/// The beginning of `input` search looks at (see [`MAX_CHARS`]).
pub fn bounded(input: &str) -> &str {
    input.char_indices().nth(MAX_CHARS).map_or(input, |(at, _)| &input[..at])
}

fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '`')
}

/// `s` as search compares it: lower case, without accents, apostrophes
/// left out ("king's" is "kings"), other punctuation a space, compatibility
/// forms plain ("ᴴᴰ" is "hd"), letters written two ways spelled one way
/// ("cœur" is "coeur", see [`plain`]), spaces single.
pub fn fold(s: &str) -> String {
    fold_with(s, true)
}

fn fold_with(s: &str, drop_apostrophes: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = true;
    for c in s.nfkd() {
        if unicode_normalization::char::is_combining_mark(c) || (drop_apostrophes && is_apostrophe(c)) {
            continue;
        }
        if let Some(plain) = plain(c) {
            out.push_str(plain);
            space = false;
        } else if c == 'ς' {
            // Lower case letter by letter makes "Σ" "σ" even at a word's end, where it's written "ς".
            out.push('σ');
            space = false;
        } else if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// The words of `s`, folded.
pub fn words(s: &str) -> Vec<String> {
    split(&fold(s))
}

/// A letter the indexes' tokenizer keeps as it is, which people write
/// another way too ("cœur" as "coeur", "Straße" as "Strasse", "kadın" as
/// "kadin"), as search spells it. Folded so in what search compares, and
/// in the summaries' index (migration 0074); the titles' index keeps such
/// letters, so its words are read both ways (see
/// [`super::fuzzy::Words::spelled`]).
pub fn plain(c: char) -> Option<&'static str> {
    Some(match c {
        'œ' | 'Œ' => "oe",
        'æ' | 'Æ' => "ae",
        'ß' | 'ẞ' => "ss",
        'ł' | 'Ł' => "l",
        'ø' | 'Ø' => "o",
        'đ' | 'Đ' => "d",
        'ı' => "i",
        _ => return None,
    })
}

/// The words of `s` as the full-text indexes have them, and a search's
/// words are: split where their tokenizer splits (unicode61,
/// `remove_diacritics 2`), at anything but letters and numbers ("o'brien"
/// is "o" and "brien"), marks too, but for the accents it drops from a
/// word ("замо́к" is "замок"); and folded as it folds them (see
/// [`index_fold`]), compatibility forms plain ("ＣＩＡ" is "cia").
pub fn index_words(s: &str) -> Vec<String> {
    index_words_of(s.nfkc())
}

/// [`index_words`] without making compatibility forms plain: the words of
/// a text written in them ("第２次", "ｶﾀｶﾅ"), as the indexes keep them.
fn written_words(s: &str) -> Vec<String> {
    index_words_of(s.nfc())
}

fn index_words_of(chars: impl Iterator<Item = char>) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    for c in chars {
        if is_dropped_accent(c) {
            continue;
        }
        if is_index_letter(c) {
            index_fold(c, &mut word);
        } else if !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// Whether the indexes' tokenizer keeps `c` in a word: a letter or a
/// number, but for marks (some newer than its tables it keeps), letters in
/// circles and squares (symbols to it) and a few vowel signs it takes for
/// punctuation.
fn is_index_letter(c: char) -> bool {
    c.is_alphanumeric()
        && !unicode_normalization::char::is_combining_mark(c)
        && !matches!(c,
            '\u{24B6}'..='\u{24E9}' | '\u{1F130}'..='\u{1F189}' | '\u{19B0}'..='\u{19C0}' | '\u{19C8}' | '\u{19C9}'
            | '\u{1CF2}' | '\u{1CF3}'
        )
}

/// Whether the indexes' tokenizer drops `c` from a word rather than
/// splitting the word there: the accents a letter can have that NFC leaves
/// apart where no letter has them composed (Yoruba's "ọ̀", a Russian stress
/// mark).
fn is_dropped_accent(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{0304}' | '\u{0306}'..='\u{030C}' | '\u{030F}' | '\u{0311}' | '\u{031B}'
        | '\u{0323}'..='\u{0328}' | '\u{032D}' | '\u{032E}' | '\u{0330}' | '\u{0331}'
    )
}

/// Adds `c` to `out` as the indexes' tokenizer folds it, then spelled
/// plain (see [`plain`]): in lower case, as its tables have it, and without
/// the accents of Latin letters ("É" is "e"), which alone it takes off:
/// "ё", "ά", "가" and "ガ" stay as they are, unlike in [`fold`].
fn index_fold(c: char, out: &mut String) {
    if c.is_ascii() {
        out.push(c.to_ascii_lowercase());
        return;
    }
    let folded = match c {
        // Its tables fold these as their letters, and leave these two whole.
        'µ' => 'μ',
        'ſ' | 'ẛ' => 's',
        'ς' => 'σ',
        'ϐ' => 'β',
        'ϑ' => 'θ',
        'ϕ' => 'φ',
        'ϖ' => 'π',
        'ϰ' => 'κ',
        'ϱ' => 'ρ',
        'ϵ' => 'ε',
        '\u{1FBE}' => 'ι',
        'Ǡ' | 'ǡ' => 'ǡ',
        c if is_uncased(c) => c,
        c => {
            let lower: String = c.to_lowercase().collect();
            let mut parts = lower.nfd();
            let base = parts.next().unwrap_or(c);
            if base.is_ascii_alphabetic() && parts.all(unicode_normalization::char::is_combining_mark) {
                base
            } else if lower.chars().nth(1).is_some() {
                // "İ" is "i" and a dot above.
                out.extend(lower.nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)));
                return;
            } else {
                lower.chars().next().unwrap_or(c)
            }
        }
    };
    match plain(folded) {
        Some(plain) => out.push_str(plain),
        None => out.push(folded),
    }
}

/// Letters the indexes' tokenizer leaves in the case they're written in:
/// those its tables are older than (Cherokee, Osage, Adlam…).
fn is_uncased(c: char) -> bool {
    matches!(c,
        '\u{37F}' | '\u{A7DD}'..='\u{A7E2}' | '\u{AB6C}' | '\u{AB6D}' | '\u{1DF40}'..='\u{1DF7E}'
        | '\u{528}'..='\u{52E}' | '\u{13A0}'..='\u{13F5}' | '\u{1C89}' | '\u{1C90}'..='\u{1CBA}'
        | '\u{1CBD}'..='\u{1CBF}' | '\u{2C2F}' | '\u{A698}'..='\u{A69A}' | '\u{A796}'..='\u{A79E}'
        | '\u{A7AB}'..='\u{A7DC}' | '\u{A7F5}' | '\u{104B0}'..='\u{104D3}' | '\u{10570}'..='\u{10595}'
        | '\u{10C80}'..='\u{10CB2}' | '\u{10D50}'..='\u{10D65}' | '\u{118A0}'..='\u{118BF}'
        | '\u{16E40}'..='\u{16E5F}' | '\u{16EA0}'..='\u{16EB8}' | '\u{1E900}'..='\u{1E921}'
    )
}

fn split(folded: &str) -> Vec<String> {
    folded.split(' ').filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

/// A search as typed: its words, and a year it ends with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// As the full-text indexes have them (see [`index_words`]): split at
    /// apostrophes too ("o'brien" is "o" and "brien"), as their tokenizer
    /// splits names.
    pub words: Vec<String>,
    /// Each word as written, where it's written in compatibility forms
    /// ("ＣＩＡ", "２"), which the indexes keep as they are: found that way
    /// too. In step with `words`.
    pub written: Vec<Option<String>>,
    /// "alien 1979": the year narrows the titles found (a year either side
    /// too, as release dates differ), unless no title of those years has
    /// the other words, when it counts as a word.
    pub year: Option<i64>,
    /// The search folded (see [`fold`]), without the year.
    text: String,
    /// Whether words past [`MAX_WORDS`] were left out: the last kept was
    /// typed whole, as the search went on past it.
    pub cut: bool,
}

impl Query {
    pub fn parse(input: &str) -> Self {
        let input = bounded(input);
        let mut words = index_words(input);
        // Only when written as as many words, so each pairs with its own: "ﾌﾟ" isn't split as "プ" is.
        let as_written = written_words(input);
        let paired = as_written.len() == words.len();
        let cut = words.len() > MAX_WORDS;
        words.truncate(MAX_WORDS);
        let mut written: Vec<Option<String>> = if paired {
            words.iter().zip(as_written).map(|(w, as_written)| (*w != as_written).then_some(as_written)).collect()
        } else {
            vec![None; words.len()]
        };
        let year: Option<i64> = match words.as_slice() {
            [.., _, last] if is_year(last) => last.parse().ok(),
            _ => None,
        };
        let mut text = fold(input);
        if let Some(year) = year {
            words.pop();
            written.pop();
            text = text.strip_suffix(&year.to_string()).unwrap_or(&text).trim_end().to_owned();
        }
        Query { words, written, year, text, cut }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The words, a year as a word too.
    pub fn all_words(&self) -> Vec<String> {
        let mut words = self.words.clone();
        words.extend(self.year.map(|y| y.to_string()));
        words
    }

    /// [`Query::written`] for [`Query::all_words`].
    pub fn all_written(&self) -> Vec<Option<String>> {
        let mut written = self.written.clone();
        written.extend(self.year.map(|_| None));
        written
    }

    /// The search folded, as names are compared with it, without the year.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The search folded, a year too.
    pub fn all_text(&self) -> String {
        match self.year {
            Some(year) => format!("{} {year}", self.text),
            None => self.text.clone(),
        }
    }
}

fn is_year(word: &str) -> bool {
    word.len() == 4 && (word.starts_with("19") || word.starts_with("20")) && word.bytes().all(|b| b.is_ascii_digit())
}

/// A search as names are found by it as typed: when they have it in them,
/// or every word of it begins one of theirs, in any order.
pub struct Finder {
    folded: String,
    words: Vec<String>,
}

impl Finder {
    pub fn new(search: &str) -> Self {
        let folded = fold(bounded(search));
        let words = split(&folded);
        Finder { folded, words }
    }

    /// Whether `name` is found ("lakeside games" finds "Winter Games - Lakeside
    /// 2020"); nothing is found by an empty search.
    pub fn finds(&self, name: &str) -> bool {
        self.finds_folded(&fold(name))
    }

    /// [`Finder::finds`] for a name folded already (see [`fold`]).
    pub fn finds_folded(&self, name: &str) -> bool {
        if self.words.is_empty() {
            return false;
        }
        name.contains(&self.folded) || self.words.iter().all(|w| name.split(' ').any(|n| n.starts_with(w.as_str())))
    }
}

/// How closely `name` answers a search for `input`, best first: 0 the whole
/// name, 1 its beginning, 2 a word of it onwards, 3 its words in any order.
/// Case, accents and punctuation don't count ("spider-man" is "Spider Man",
/// "captains log" is "Captain's Log").
pub fn match_rank(input: &str, name: &str) -> u8 {
    let (query, name) = (fold(input), fold(name));
    if query.is_empty() {
        3
    } else if name == query {
        0
    } else if name.starts_with(&query) {
        1
    } else if name.contains(&format!(" {query}")) {
        2
    } else {
        3
    }
}

/// How alike `a` and `b` are, from 0 (nothing in common) to 1 (the same):
/// twice the letters they share in order over the letters of both, so a
/// slip or two in a long name keeps it close and a short name with one
/// word in common stays far.
pub fn similarity(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    // The longest common subsequence, one row at a time.
    let mut row = vec![0u16; b.len() + 1];
    for &ca in &a {
        let mut diagonal = 0;
        for (j, &cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if ca == cb { diagonal + 1 } else { above.max(row[j]) };
            diagonal = above;
        }
    }
    2.0 * f32::from(row[b.len()]) / (a.len() + b.len()) as f32
}

/// [`similarity`] in steps of 5%, higher first when sorted: names this
/// close are equals, and other things decide between them.
pub fn closeness(a: &str, b: &str) -> std::cmp::Reverse<u8> {
    std::cmp::Reverse((similarity(a, b) * 20.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_leaves_case_accents_apostrophes_and_punctuation_out() {
        assert_eq!(fold("The Captain's Log"), "the captains log");
        assert_eq!(fold("  Élodie — l’été  "), "elodie lete");
        assert_eq!(fold("Spider-Man: Far From Home"), "spider man far from home");
        assert_eq!(fold("UK| ARENA SPORTS ᴴᴰ"), "uk arena sports hd");
        assert_eq!(fold("НОВОЕ КИНО"), "новое кино");
        assert_eq!(fold("ΟΔΥΣΣΕΑΣ"), fold("Οδυσσέας"));
        assert_eq!(words("Unit 4.0"), ["unit", "4", "0"]);
    }

    #[test]
    fn a_year_at_the_end_is_kept_apart_unless_it_is_all_there_is() {
        let q = Query::parse("Alien 1979");
        assert_eq!((q.words.as_slice(), q.year), (&["alien".to_owned()][..], Some(1979)));
        assert_eq!(q.all_words(), ["alien", "1979"]);
        assert_eq!(Query::parse("1917").year, None, "a title that is a year");
        assert_eq!(Query::parse("blade runner 2049 x").year, None, "only at the end");
        assert_eq!(Query::parse("room 1408").year, None, "not a year");
        assert!(Query::parse(" - ").is_empty());
        assert_eq!(Query::parse("a b c d e f g h i j").words.len(), MAX_WORDS);
        assert_eq!((q.text(), q.all_text().as_str()), ("alien", "alien 1979"));
    }

    #[test]
    fn query_words_are_split_at_apostrophes_as_the_index_splits_them() {
        let q = Query::parse("O'Brien");
        assert_eq!((q.words.as_slice(), q.text()), (&["o".to_owned(), "brien".to_owned()][..], "obrien"));
        assert_eq!(Query::parse("l’été").words, ["l", "ete"]);
    }

    #[test]
    fn index_words_are_split_and_folded_as_the_indexes_have_them() {
        // Latin letters lose their accents; those of other scripts, and Korean syllables, stay.
        assert_eq!(index_words("가족 ゴジラ Чёрный Amélie Ἀθῆναι"), ["가족", "ゴジラ", "чёрный", "amelie", "ἀθῆναι"]);
        // Decomposed input comes back composed ("ガ" typed as "カ" and its mark).
        assert_eq!(index_words("\u{30AB}\u{3099}\u{30F3}\u{30C0}\u{30E0}"), ["ガンダム"]);
        // Split where the tokenizer splits: apostrophes, punctuation, a mark of its own.
        assert_eq!(index_words("Ocean's 11, l’été"), ["ocean", "s", "11", "l", "ete"]);
        assert_eq!(index_words("हिन्दी"), ["ह", "न", "द"]);
        // The accents it drops from a word stay in it: a stress mark, Yoruba's tones.
        assert_eq!(index_words("замо\u{301}к o\u{323}\u{300}re\u{323}\u{301}"), ["замок", "ore"]);
        assert_eq!(index_words("a\u{1F170}b"), ["a", "b"], "a letter in a square is a symbol");
        assert_eq!(index_words("İstanbul ẞ"), ["istanbul", "ss"]);
    }

    #[tokio::test]
    async fn letters_written_two_ways_are_spelled_one_way() {
        assert_eq!(
            index_words("Cœur ÆON Straße Miłość Ødegaard Đorđe kadın"),
            ["coeur", "aeon", "strasse", "milosc", "odegaard", "dorde", "kadin"]
        );
        assert_eq!(fold("Cœur Straße kadın"), "coeur strasse kadin");
        // The summaries' index spells them so too, as its view is now, whichever migration made it.
        let dir = crate::testing::tempdir();
        let db = crate::db::Db::open(&dir.path().join("pley.db")).await.unwrap();
        let view: String = sqlx::query_scalar("SELECT sql FROM sqlite_master WHERE name = 'items_summary_words'")
            .fetch_one(&db.read)
            .await
            .unwrap();
        for c in "œŒæÆßẞłŁøØđĐı".chars() {
            let replaced = format!("'{c}', '{}'", plain(c).unwrap());
            assert_eq!(view.matches(&replaced).count(), 4, "{replaced}");
        }
    }

    #[test]
    fn words_written_in_compatibility_forms_are_kept_as_written_too() {
        let q = Query::parse("ＣＩＡ 第２次 x");
        assert_eq!(q.words, ["cia", "第2次", "x"]);
        assert_eq!(q.written, [Some("ｃｉａ".to_owned()), Some("第２次".to_owned()), None]);
        assert_eq!(Query::parse("heat").written, [None]);
        let q = Query::parse("Stormy island １９８４");
        assert_eq!((q.words.as_slice(), q.year), (&["stormy".to_owned(), "island".to_owned()][..], Some(1984)));
        assert_eq!(q.all_written(), [None, None, None]);
        // A mark alone is a word only as written: no word is paired with another's written form.
        let q = Query::parse("x ﾞ ｙ");
        assert_eq!(q.words, ["x", "y"]);
        assert_eq!(q.written, [None, None]);
    }

    /// Every letter and number folded as the bundled SQLite's tokenizer
    /// folds it: search looks words up among the index's own, so the two
    /// must agree. Marks aside: search splits words at those it doesn't drop,
    /// as it does but for marks newer than its tables.
    #[tokio::test]
    async fn index_words_agree_with_the_indexes_tokenizer() {
        use sqlx::Connection;
        let mut db = sqlx::SqliteConnection::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE VIRTUAL TABLE t USING fts5(x, tokenize = 'unicode61 remove_diacritics 2')")
            .execute(&mut db)
            .await
            .unwrap();
        sqlx::query("CREATE VIRTUAL TABLE v USING fts5vocab(t, 'instance')").execute(&mut db).await.unwrap();
        let letters: Vec<char> = ('\u{80}'..='\u{3FFFF}')
            .filter(|&c| c.is_alphanumeric() && !unicode_normalization::char::is_combining_mark(c))
            .collect();
        for chunk in letters.chunks(5_000) {
            let mut tx = db.begin().await.unwrap();
            for &c in chunk {
                sqlx::query("INSERT INTO t(rowid, x) VALUES (?, ?)")
                    .bind(i64::from(u32::from(c)))
                    .bind(format!("a{c}a"))
                    .execute(&mut *tx)
                    .await
                    .unwrap();
            }
            tx.commit().await.unwrap();
        }
        let terms: Vec<(i64, String)> =
            sqlx::query_as("SELECT doc, term FROM v ORDER BY doc, offset").fetch_all(&mut db).await.unwrap();
        let mut by_letter: std::collections::HashMap<i64, Vec<String>> = std::collections::HashMap::new();
        for (doc, term) in terms {
            by_letter.entry(doc).or_default().push(term);
        }
        let mut differ = Vec::new();
        for c in letters {
            let theirs: Vec<String> = by_letter
                .remove(&i64::from(u32::from(c)))
                .unwrap_or_default()
                .into_iter()
                .map(|t| t.chars().map(|c| plain(c).map_or(c.to_string(), str::to_owned)).collect())
                .collect();
            let ours = index_words_of(format!("a{c}a").chars());
            if theirs != ours {
                differ.push(format!("U+{:04X} {c}: {theirs:?} vs {ours:?}", u32::from(c)));
            }
        }
        assert!(differ.is_empty(), "{} letters differ:\n{}", differ.len(), differ.join("\n"));
    }

    #[test]
    fn long_searches_are_cut() {
        let long = "x".repeat(10_000);
        assert_eq!(bounded(&long).len(), MAX_CHARS);
        assert_eq!(bounded("é".repeat(300).as_str()).chars().count(), MAX_CHARS);
        assert_eq!(Query::parse(&long).words[0].len(), MAX_CHARS);
    }

    #[test]
    fn names_are_found_by_the_search_in_them_or_its_words() {
        let games = Finder::new("winter games lakeside 2020");
        assert!(games.finds("Winter Games - Lakeside 2020"));
        assert!(Finder::new("lakeside winter").finds("Winter Games - Lakeside 2020"), "any order");
        assert!(Finder::new("nuit montreal").finds("Une nuit à Montréal"));
        assert!(Finder::new("ames - lake").finds("Winter Games - Lakeside 2020"), "in it as typed");
        assert!(!Finder::new("lakeside 2021").finds("Winter Games - Lakeside 2020"));
        assert!(!Finder::new(" - ").finds("Winter Games - Lakeside 2020"));
    }

    #[test]
    fn whole_names_rank_before_beginnings_and_words() {
        assert_eq!(match_rank("the matrix", "The Matrix"), 0);
        assert_eq!(match_rank("captains log", "The Captain's Log"), 2);
        assert_eq!(match_rank("the captains log", "The Captain's Log"), 0);
        assert_eq!(match_rank("matr", "The Matrix"), 2);
        assert_eq!(match_rank("the mat", "The Matrix Reloaded"), 1);
        assert_eq!(match_rank("reloaded matrix", "The Matrix Reloaded"), 3);
        assert_eq!(match_rank("", "x"), 3);
    }

    #[test]
    fn similarity_counts_letters_in_order() {
        assert_eq!(similarity("matrix", "matrix"), 1.0);
        assert!(similarity("the matirx", "the matrix") > 0.85);
        assert!(similarity("chaptre", "chapter") > 0.8);
        assert!(similarity("heat", "alien") < 0.5);
        assert_eq!(similarity("", ""), 1.0);
        assert_eq!(similarity("abc", ""), 0.0);
        assert!(closeness("the matrix", "the matrix") < closeness("the matirx", "the matrix"));
    }
}
