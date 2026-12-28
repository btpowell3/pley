-- no-transaction
-- Libraries may share folders, or have one inside another's: each has its own
-- row for a file. A path was unique, so the library scanned last took the
-- file from the others, whose titles were left with nothing to play. They
-- have theirs again from their next scan.
--
-- The table is made again, as 0055_audiobooks.sql does: with foreign keys
-- off for the while, so that dropping the old table doesn't delete what
-- belongs to its files (markers, added subtitles), and in one transaction.
-- Its indexes and its trigger go with it and are made again. Run twice (a
-- crash before sqlx records it), it makes the table again and nothing else.
PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE media_files_new (
    id            INTEGER PRIMARY KEY,
    item_id       INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    library_id    INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    path          TEXT    NOT NULL,
    size          INTEGER NOT NULL,
    mtime         INTEGER NOT NULL,
    container     TEXT,
    duration_ms   INTEGER,
    bitrate       INTEGER,
    width         INTEGER,
    height        INTEGER,
    video_codec   TEXT,
    audio_codec   TEXT,
    media_info    TEXT,                        -- JSON MediaInfo from the transcoder (streams, tags, chapters)
    external_subs TEXT    NOT NULL DEFAULT '[]', -- JSON [{path, language, forced, codec}]
    probed        INTEGER NOT NULL DEFAULT 0,
    added_at      INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    fingerprint   TEXT,
    dynamic_range TEXT,
    link_size     INTEGER,
    link_key      TEXT,
    moved_from    INTEGER,
    -- The path first: a library's rows are found by media_files_library.
    UNIQUE (path, library_id)
);
INSERT INTO media_files_new (id, item_id, library_id, path, size, mtime, container, duration_ms, bitrate, width, height,
                             video_codec, audio_codec, media_info, external_subs, probed, added_at, updated_at,
                             fingerprint, dynamic_range, link_size, link_key, moved_from)
    SELECT id, item_id, library_id, path, size, mtime, container, duration_ms, bitrate, width, height,
           video_codec, audio_codec, media_info, external_subs, probed, added_at, updated_at,
           fingerprint, dynamic_range, link_size, link_key, moved_from
    FROM media_files;
DROP TABLE media_files;
ALTER TABLE media_files_new RENAME TO media_files;

CREATE INDEX media_files_fingerprint ON media_files (fingerprint);
CREATE INDEX media_files_moved ON media_files(library_id) WHERE moved_from IS NOT NULL;
CREATE INDEX media_files_item ON media_files(item_id, bitrate, size, width, height, video_codec, dynamic_range);
CREATE INDEX media_files_library ON media_files(library_id, item_id, width, height, dynamic_range);

CREATE TRIGGER file_ids_given AFTER INSERT ON media_files BEGIN
    UPDATE file_ids SET last = MAX(last, NEW.id);
END;

COMMIT;
PRAGMA foreign_keys = ON;
