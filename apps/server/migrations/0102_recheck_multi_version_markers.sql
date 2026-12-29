-- An episode with several versions was compared with its own other ones, which
-- share all of its audio: everything read to look for credits (the last 35 %
-- of the file, at most 8 minutes) passed for them, and players offered the
-- next episode there. Of an episode under about 6 minutes, everything read to
-- look for an intro (its first half) passed for one too. Those markers go. So
-- do those of episodes whose other versions were deleted since, told by where
-- they begin or end: within seconds of what was read. All of these episodes
-- are analyzed again, mostly from what Pley kept, and their other markers stay
-- until then.
CREATE TEMP TABLE episode_files AS
    SELECT f.id AS file_id, f.duration_ms,
           EXISTS (SELECT 1 FROM media_files o WHERE o.item_id = f.item_id AND o.id <> f.id) AS versions
    FROM media_files f JOIN items e ON e.id = f.item_id
    WHERE e.kind = 'episode';
CREATE TEMP TABLE own_matches AS
    SELECT m.file_id, m.kind
    FROM markers m JOIN episode_files f ON f.file_id = m.file_id
    WHERE m.source = 'fingerprint'
      AND CASE m.kind
          WHEN 'credits' THEN f.versions
              OR m.start_ms < f.duration_ms - MIN(f.duration_ms * 35 / 100, 480000) + 10000
          ELSE m.start_ms = 0 AND m.end_ms > f.duration_ms / 2 - 10000 END;

UPDATE marker_analysis SET version = 0
WHERE file_id IN (SELECT file_id FROM episode_files WHERE versions UNION SELECT file_id FROM own_matches);
DELETE FROM markers WHERE (file_id, kind) IN (SELECT file_id, kind FROM own_matches);

DROP TABLE own_matches;
DROP TABLE episode_files;
