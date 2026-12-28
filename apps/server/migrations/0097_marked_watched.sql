-- Whether `last_played_at` is when a title was marked watched, by hand or by
-- a sync tool, and not a play: Plex's date is the better one then, when its
-- watch history is imported. Playing the title, or a date given for it,
-- clears it.
ALTER TABLE user_item_state ADD COLUMN marked INTEGER NOT NULL DEFAULT 0;
ALTER TABLE gone_item_state ADD COLUMN marked INTEGER NOT NULL DEFAULT 0;

-- Titles marked before are told by what marking left: the date the row was
-- written (another once unmarked or rated), and no play near it. A play's
-- history entry may be hours older than the date, which moves on through the
-- credits. A date from before the profile was made came with an import.
-- Some plays left no entry either (one an app reported late, or marked near
-- its end), and must keep their date: only ten titles or more within a minute
-- count, as a sync or a show marked leaves. (`+` has SQLite find plays by
-- their title, not go through all of a person's.)
UPDATE user_item_state SET marked = 1
WHERE position_ms = 0 AND play_count > 0
  AND (watched = 0 OR last_played_at = updated_at OR rated_at = updated_at)
  AND last_played_at >= (SELECT u.created_at FROM users u WHERE u.id = user_item_state.user_id)
  AND NOT EXISTS (SELECT 1 FROM play_history h
                  WHERE h.item_id = user_item_state.item_id AND +h.user_id = user_item_state.user_id
                    AND h.viewed_at > user_item_state.last_played_at - 43200)
  AND EXISTS (SELECT 1 FROM user_item_state near
              WHERE near.user_id = user_item_state.user_id
                AND near.last_played_at BETWEEN user_item_state.last_played_at - 60
                                            AND user_item_state.last_played_at + 60
              LIMIT 1 OFFSET 9);
