-- no-transaction
-- Live TV's recordings are kept in a library of their own, of kind
-- 'recordings', which no list shows: only Live TV opens what's in it, to
-- whom it may (see `catalog::VISIBLE` and `LiveTv::may_open_recording`).
--
-- The libraries' kinds are checked by the table itself, so the table is made
-- again with the new kind, as 0055_audiobooks.sql does: with foreign keys
-- off for the while, so that dropping the old table doesn't delete every
-- library's items, and in one transaction. The trigger on the old table goes
-- with it and is made again. Run twice (a crash before sqlx records it), it
-- makes the table again and nothing else.
PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE libraries_new (
    id               INTEGER PRIMARY KEY,
    name             TEXT    NOT NULL,
    kind             TEXT    NOT NULL CHECK (kind IN ('movies', 'shows', 'music', 'audiobooks', 'recordings')),
    paths            TEXT    NOT NULL DEFAULT '[]',
    created_at       INTEGER NOT NULL,
    scanned_at       INTEGER,
    position         INTEGER NOT NULL DEFAULT 0,
    labels_pending   INTEGER NOT NULL DEFAULT 0,
    home_position    INTEGER,
    tmdb_collections INTEGER NOT NULL DEFAULT 1,
    walked_at        INTEGER,
    custom_cover     TEXT
);
INSERT INTO libraries_new (id, name, kind, paths, created_at, scanned_at, position, labels_pending, home_position,
                           tmdb_collections, walked_at, custom_cover)
    SELECT id, name, kind, paths, created_at, scanned_at, position, labels_pending, home_position, tmdb_collections,
           walked_at, custom_cover
    FROM libraries;
DROP TABLE libraries;
ALTER TABLE libraries_new RENAME TO libraries;

CREATE TRIGGER library_ids_given AFTER INSERT ON libraries BEGIN
    UPDATE library_ids SET last = MAX(last, NEW.id);
END;

COMMIT;
PRAGMA foreign_keys = ON;
