-- no-transaction
-- Live TV sources of kind 'hdhomerun': an HDHomeRun tuner on the network.
--
-- The sources' kinds were checked by the table itself, so the table is made
-- again, as 0055_audiobooks.sql does for libraries, now without that check
-- (the server checks kinds, and a kind to come needs no table made again): with
-- foreign keys off for the while, so that dropping the old table doesn't
-- delete every source's channels, and in one transaction. A crash before
-- sqlx records it runs it again, which makes the table again and nothing
-- else.
PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE live_sources_new (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    name            TEXT    NOT NULL,
    kind            TEXT    NOT NULL,
    url             TEXT    NOT NULL,
    username        TEXT    NOT NULL DEFAULT '',
    password        TEXT    NOT NULL DEFAULT '',
    guide_url       TEXT    NOT NULL DEFAULT '',
    user_agent      TEXT    NOT NULL DEFAULT '',
    max_connections INTEGER NOT NULL DEFAULT 1,
    enabled         INTEGER NOT NULL DEFAULT 1,
    created_at      INTEGER NOT NULL,
    channels_at     INTEGER,
    channels_error  TEXT,
    guide_at        INTEGER,
    guide_error     TEXT,
    account         TEXT,
    uid             TEXT    NOT NULL DEFAULT '',
    sort_groups     INTEGER NOT NULL DEFAULT 0,
    failover        INTEGER NOT NULL DEFAULT 0,
    -- When the guide is read next, for a source whose guide asks to be read
    -- at a time of its own (an HDHomeRun's, from SiliconDust, once a day at
    -- a random time); NULL: as Live TV's settings say.
    guide_next      INTEGER
);
INSERT INTO live_sources_new (id, name, kind, url, username, password, guide_url, user_agent, max_connections,
    enabled, created_at, channels_at, channels_error, guide_at, guide_error, account, uid, sort_groups, failover)
    SELECT id, name, kind, url, username, password, guide_url, user_agent, max_connections,
        enabled, created_at, channels_at, channels_error, guide_at, guide_error, account, uid, sort_groups, failover
    FROM live_sources;
-- Ids aren't given again: the new table counts on from the old one's last
-- (the old one counted ids of sources since deleted too).
INSERT INTO sqlite_sequence (name, seq)
    SELECT 'live_sources_new', seq FROM sqlite_sequence WHERE name = 'live_sources'
    AND NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'live_sources_new');
UPDATE sqlite_sequence SET seq = MAX(seq, (SELECT seq FROM sqlite_sequence WHERE name = 'live_sources'))
    WHERE name = 'live_sources_new' AND EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'live_sources');
DROP TABLE live_sources;
ALTER TABLE live_sources_new RENAME TO live_sources;
CREATE UNIQUE INDEX live_sources_uid ON live_sources (uid) WHERE uid != '';

COMMIT;
PRAGMA foreign_keys = ON;
