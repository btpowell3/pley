-- What library pages read of every file and episode, in the indexes they
-- find them by. A file's row carries its media_info, a few KB of JSON that
-- SQLite reads through to reach a column added after it (dynamic_range), and
-- a show's page reads the rows of all its episodes' files.

-- The resolution, size, bitrate and range of each title of a listing.
DROP INDEX media_files_item;
CREATE INDEX media_files_item ON media_files(item_id, bitrate, size, width, height, video_codec, dynamic_range);

-- The resolutions and ranges a library can be filtered by.
DROP INDEX media_files_library;
CREATE INDEX media_files_library ON media_files(library_id, item_id, width, height, dynamic_range);

-- A show's newest episode, and how many of its episodes were watched.
DROP INDEX items_grandparent;
CREATE INDEX items_grandparent ON items(grandparent_id, kind, added_at);
