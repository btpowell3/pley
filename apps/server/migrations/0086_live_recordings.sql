-- Live TV recordings (src/livetv/recordings.rs): series to record, the
-- airings recorded or to be, and whose each is.

-- What the guide calls a program apart from its title and numbers (XMLTV's
-- dd_progid, from Schedules Direct and SiliconDust): repeats of an episode
-- share it, so a series records each episode once.
ALTER TABLE live_programs ADD COLUMN program_key TEXT;
-- The title folded as series match it (lower case, letters and digits), for
-- the recorder to read only the programs of the series it records. Programs
-- read before this have none until the server folds theirs.
ALTER TABLE live_programs ADD COLUMN title_key TEXT;
CREATE INDEX live_programs_title_key ON live_programs (title_key, stop);

-- A series to record: whose, its title as the guide writes it and folded
-- (lower case, letters and digits), on one channel or on any.
CREATE TABLE live_recording_rules (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id        INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    title          TEXT    NOT NULL,
    title_key      TEXT    NOT NULL,
    channel_id     INTEGER REFERENCES live_channels(id) ON DELETE CASCADE,
    -- Only airings the guide marks new.
    new_only       INTEGER NOT NULL DEFAULT 1,
    -- Seconds recorded before the airing starts and after it ends.
    padding_before INTEGER NOT NULL DEFAULT 60,
    padding_after  INTEGER NOT NULL DEFAULT 180,
    created_at     INTEGER NOT NULL
);
CREATE UNIQUE INDEX live_recording_rules_one ON live_recording_rules (user_id, title_key, IFNULL(channel_id, 0));

-- An airing recorded, being recorded or to be, once for the whole server
-- however many asked for it. What the guide said of it is copied: programs
-- are replaced at each read of the guide and have no lasting id.
CREATE TABLE live_recordings (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    channel_id     INTEGER REFERENCES live_channels(id) ON DELETE SET NULL,
    channel_name   TEXT    NOT NULL,
    title          TEXT    NOT NULL,
    title_key      TEXT    NOT NULL,
    subtitle       TEXT,
    description    TEXT,
    categories     TEXT,                         -- JSON array
    season         INTEGER,
    episode        INTEGER,
    program_key    TEXT,
    start          INTEGER NOT NULL,
    stop           INTEGER NOT NULL,
    padding_before INTEGER NOT NULL,
    padding_after  INTEGER NOT NULL,
    -- scheduled, recording, done, failed or canceled.
    state          TEXT    NOT NULL DEFAULT 'scheduled',
    -- Why it failed or was cut short: no_tuner, channel_gone, disk_full,
    -- no_library, write_failed, interrupted, stopped.
    reason         TEXT,
    -- Scheduled, but the tuners are taken at its time.
    conflict       INTEGER NOT NULL DEFAULT 0,
    -- Where it went once done.
    library_id     INTEGER REFERENCES libraries(id) ON DELETE SET NULL,
    path           TEXT,
    bytes          INTEGER NOT NULL DEFAULT 0,
    started_at     INTEGER,
    ended_at       INTEGER,
    created_at     INTEGER NOT NULL
);
CREATE UNIQUE INDEX live_recordings_airing ON live_recordings (channel_id, start);
CREATE INDEX live_recordings_state ON live_recordings (state, start);

-- Whose a recording is, and by which series (none: asked for alone). An
-- owner who canceled it before it was done stays, canceled, so that the
-- series doesn't schedule it again; a recording goes when its last owner
-- lets it go.
CREATE TABLE live_recording_owners (
    recording_id INTEGER NOT NULL REFERENCES live_recordings(id) ON DELETE CASCADE,
    user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    rule_id      INTEGER REFERENCES live_recording_rules(id) ON DELETE SET NULL,
    canceled     INTEGER NOT NULL DEFAULT 0,
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (recording_id, user_id)
) WITHOUT ROWID;
CREATE INDEX live_recording_owners_user ON live_recording_owners (user_id);
