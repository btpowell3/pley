-- TheIntroDB's credits may begin before an episode is over, credits found in
-- the pictures up to two minutes after it is, and an intro from TheIntroDB or
-- a chapter may stop before the opening does, or be the scene before it. Pley
-- gets these right now, so the seasons that have any are analyzed again,
-- mostly from what Pley kept. Until then TheIntroDB's credits, which may be
-- early, go. The other seasons stay as they are.
UPDATE marker_analysis SET version = 0
WHERE file_id IN (SELECT file_id FROM markers
                  WHERE source IN ('introdb', 'frames') OR (kind = 'intro' AND source = 'chapter'));
DELETE FROM markers WHERE kind = 'credits' AND source = 'introdb';
