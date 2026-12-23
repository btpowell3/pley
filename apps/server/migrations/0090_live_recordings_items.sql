-- A recording done is an item of the recordings library (0089): the item
-- its file is. Its path is kept relative to its folder (`root`, none for
-- the data folder's `recordings`), so moving the data folder moves them.
ALTER TABLE live_recordings ADD COLUMN item_id INTEGER REFERENCES items(id) ON DELETE SET NULL;
CREATE INDEX live_recordings_item ON live_recordings (item_id);

-- A series keeps its latest airings done, this many; none: all of them.
ALTER TABLE live_recording_rules ADD COLUMN keep_latest INTEGER;
