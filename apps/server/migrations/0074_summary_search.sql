-- Search finds movies and shows by the words of their tagline and summary,
-- after those it finds by their title (see search/library.rs). Their
-- titles are in the index too, so a search may have some words in the
-- title and the rest in the summary ("matrix neo").
--
-- The index keeps only which items have each word (detail = none): no
-- positions, so no phrase queries, which search doesn't ask of it, at a
-- fraction of a full index's size. It keeps no copy of the text either
-- (content = ''): the triggers below give it each item's words, and take
-- them away by rowid (contentless_delete). Only movies and shows with a
-- tagline or summary are in it: episodes' summaries are most of the text
-- and seldom what's searched for.
CREATE VIRTUAL TABLE items_summary_fts USING fts5(
    title, original_title, tagline, summary,
    content = '', contentless_delete = 1, detail = none,
    tokenize = 'unicode61 remove_diacritics 2'
);
-- The words as search spells them: letters the tokenizer keeps as they are,
-- which people write another way too ("cœur" as "coeur", "Straße" as
-- "Strasse"), written that way, as search writes them in what it looks for
-- (see `plain` in search/text.rs).
CREATE VIEW items_summary_words AS SELECT i.id, i.kind,
    replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(i.title, 'œ', 'oe'), 'Œ', 'oe'), 'æ', 'ae'), 'Æ', 'ae'), 'ß', 'ss'), 'ẞ', 'ss'), 'ł', 'l'), 'Ł', 'l'), 'ø', 'o'), 'Ø', 'o'), 'đ', 'd'), 'Đ', 'd'), 'ı', 'i') AS title,
    replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(i.original_title, 'œ', 'oe'), 'Œ', 'oe'), 'æ', 'ae'), 'Æ', 'ae'), 'ß', 'ss'), 'ẞ', 'ss'), 'ł', 'l'), 'Ł', 'l'), 'ø', 'o'), 'Ø', 'o'), 'đ', 'd'), 'Đ', 'd'), 'ı', 'i') AS original_title,
    replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(i.tagline, 'œ', 'oe'), 'Œ', 'oe'), 'æ', 'ae'), 'Æ', 'ae'), 'ß', 'ss'), 'ẞ', 'ss'), 'ł', 'l'), 'Ł', 'l'), 'ø', 'o'), 'Ø', 'o'), 'đ', 'd'), 'Đ', 'd'), 'ı', 'i') AS tagline,
    replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(i.summary, 'œ', 'oe'), 'Œ', 'oe'), 'æ', 'ae'), 'Æ', 'ae'), 'ß', 'ss'), 'ẞ', 'ss'), 'ł', 'l'), 'Ł', 'l'), 'ø', 'o'), 'Ø', 'o'), 'đ', 'd'), 'Đ', 'd'), 'ı', 'i') AS summary
FROM items i;
INSERT INTO items_summary_fts(rowid, title, original_title, tagline, summary)
    SELECT id, title, original_title, tagline, summary FROM items_summary_words
    WHERE kind IN ('movie', 'show') AND (tagline IS NOT NULL OR summary IS NOT NULL);

CREATE TRIGGER items_summary_fts_insert AFTER INSERT ON items
WHEN new.kind IN ('movie', 'show') AND (new.tagline IS NOT NULL OR new.summary IS NOT NULL)
BEGIN
    INSERT INTO items_summary_fts(rowid, title, original_title, tagline, summary)
        SELECT id, title, original_title, tagline, summary FROM items_summary_words WHERE id = new.id;
END;
CREATE TRIGGER items_summary_fts_delete AFTER DELETE ON items
WHEN old.kind IN ('movie', 'show')
BEGIN
    DELETE FROM items_summary_fts WHERE rowid = old.id;
END;
-- Only when the words change: metadata and the scanner write titles and
-- summaries again as they are.
CREATE TRIGGER items_summary_fts_update AFTER UPDATE OF kind, title, original_title, tagline, summary ON items
WHEN (old.kind IN ('movie', 'show') OR new.kind IN ('movie', 'show'))
    AND (old.kind IS NOT new.kind OR old.title IS NOT new.title OR old.original_title IS NOT new.original_title
         OR old.tagline IS NOT new.tagline OR old.summary IS NOT new.summary)
BEGIN
    DELETE FROM items_summary_fts WHERE rowid = old.id;
    INSERT INTO items_summary_fts(rowid, title, original_title, tagline, summary)
        SELECT id, title, original_title, tagline, summary FROM items_summary_words
        WHERE id = new.id AND new.kind IN ('movie', 'show') AND (new.tagline IS NOT NULL OR new.summary IS NOT NULL);
END;

-- How many votes an item's rating stands on, as TMDB counts them, so that
-- search can put a rating of 10 from one voter below one of 8 from
-- thousands (see search/library.rs). NULL when the rating's source counts
-- none (TVmaze, an NFO file) or the item hasn't been looked up
-- since: such ratings count as before. A metadata refresh fills it.
ALTER TABLE items ADD COLUMN rating_votes INTEGER;
