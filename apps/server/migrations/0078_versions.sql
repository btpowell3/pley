-- Which version of a title plays when none is named (src/versions.rs): the
-- one an administrator made a movie's default, and the one each user last
-- picked. Each names its file, and its edition and height for when the file
-- is replaced (a better copy downloaded under another name): the file isn't
-- a foreign key, so a choice outlives it.
CREATE TABLE version_defaults (
    item_id    INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
    file_id    INTEGER NOT NULL,
    edition    TEXT,
    height     INTEGER,
    updated_at INTEGER NOT NULL
);

CREATE TABLE version_picks (
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id    INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    file_id    INTEGER NOT NULL,
    edition    TEXT,
    height     INTEGER,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, item_id)
) WITHOUT ROWID;
