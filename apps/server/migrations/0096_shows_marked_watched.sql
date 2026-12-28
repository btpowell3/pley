-- When a person marked a show watched, whole or a season of it: they are done
-- with it, so no episode seen before comes next until one is played after
-- that (docs/API.md, "Continue Watching"). The episodes' dates don't tell,
-- since those watched before keep theirs.
CREATE TABLE shows_marked_watched (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    marked_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, item_id)
) WITHOUT ROWID;
CREATE INDEX shows_marked_watched_item ON shows_marked_watched(item_id);

-- Marking gave every episode the same date until now. Where two share a
-- show's latest, that is what was done last.
INSERT INTO shows_marked_watched (user_id, item_id, marked_at)
SELECT user_id, show_id, latest
FROM (SELECT s.user_id, e.grandparent_id AS show_id, s.watched, s.last_played_at,
             MAX(s.last_played_at) OVER (PARTITION BY s.user_id, e.grandparent_id) AS latest
      FROM user_item_state s JOIN items e ON e.id = s.item_id
      WHERE e.kind = 'episode' AND e.grandparent_id IS NOT NULL AND s.last_played_at IS NOT NULL)
WHERE watched = 1 AND last_played_at = latest
GROUP BY user_id, show_id
HAVING COUNT(*) > 1;
