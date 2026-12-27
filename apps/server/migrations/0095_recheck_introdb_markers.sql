-- TheIntroDB's credits may begin before an episode is over, and an intro of its
-- or of the chapters' may stop before the opening does, or be the scene before
-- it: Pley checks them now. The unchecked credits go, and the seasons that have
-- any of these are analyzed again, from TheIntroDB's answers and what was read
-- before, which Pley keeps. The others stay as they are.
UPDATE marker_analysis SET version = 0
WHERE file_id IN (SELECT file_id FROM markers WHERE source = 'introdb' OR (kind = 'intro' AND source = 'chapter'));
DELETE FROM markers WHERE kind = 'credits' AND source = 'introdb';
