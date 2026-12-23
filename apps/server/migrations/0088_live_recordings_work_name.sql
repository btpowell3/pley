-- Live TV recordings (src/livetv/recordings.rs): the name its work file has
-- besides its id, made when it starts. Two servers writing in one folder,
-- or a copy restored from a backup that gives ids again, never write in,
-- move or delete each other's work files. None: named by its id alone, as
-- recordings were before.
ALTER TABLE live_recordings ADD COLUMN work_name TEXT;
