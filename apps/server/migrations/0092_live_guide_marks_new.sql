-- Whether the source's guide marks any program new, as last read (none: not
-- read yet). One that marks none, as many do, would have a series of new
-- episodes only record nothing: each episode is recorded once then
-- (src/livetv/recordings.rs).
ALTER TABLE live_sources ADD COLUMN guide_marks_new INTEGER;
UPDATE live_sources SET guide_marks_new =
    EXISTS (SELECT 1 FROM live_programs p WHERE p.source_id = live_sources.id AND p.is_new)
WHERE EXISTS (SELECT 1 FROM live_programs p WHERE p.source_id = live_sources.id);

-- Why a recording not yet moved into its folder was cut short, if it was,
-- to say so once it is moved: `reason` says `not_moved` meanwhile.
ALTER TABLE live_recordings ADD COLUMN cut_reason TEXT;
