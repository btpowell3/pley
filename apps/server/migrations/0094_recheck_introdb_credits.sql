-- Credits from TheIntroDB may begin before an episode is over, which Pley now
-- checks. The unchecked ones go, and the seasons that have some are analyzed
-- again, which gives the right ones back from the answers Pley keeps. The
-- others, and every library while TheIntroDB was never on, stay as they are.
UPDATE marker_analysis SET version = 0
WHERE file_id IN (SELECT file_id FROM markers WHERE kind = 'credits' AND source = 'introdb');
DELETE FROM markers WHERE kind = 'credits' AND source = 'introdb';
