-- Live TV recordings (src/livetv/recordings.rs): where the plan put each
-- recording, where its file was written, what tells its file from another,
-- and who keeps it.

-- The channel the plan records it from: its own, or a copy on another
-- source. The recorder asks for it first.
ALTER TABLE live_recordings ADD COLUMN tune_channel_id INTEGER;
-- When it records, as the plan made it fit: its padding trimmed where the
-- connections are needed by another recording. None: all of its padding.
ALTER TABLE live_recordings ADD COLUMN rec_start INTEGER;
ALTER TABLE live_recordings ADD COLUMN rec_stop INTEGER;
-- The folder it was written below (a library's, or the recordings folder's),
-- kept once it starts: its work file is there, and its file is deleted only
-- below it.
ALTER TABLE live_recordings ADD COLUMN root TEXT;
-- Its file once done: its size and fingerprint, which a file put in its
-- place doesn't have, so that only Pley's own recording is ever deleted.
ALTER TABLE live_recordings ADD COLUMN file_size INTEGER;
ALTER TABLE live_recordings ADD COLUMN file_print TEXT;

-- An owner who keeps a recording: it isn't deleted for its age or to make
-- room while one of its owners keeps it.
ALTER TABLE live_recording_owners ADD COLUMN keep INTEGER NOT NULL DEFAULT 0;
