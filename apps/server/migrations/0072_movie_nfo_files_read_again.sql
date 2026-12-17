-- A movie's NFO file written as an episode's (`<episodedetails>`) describes
-- the movie now. Earlier scans read such a file as saying nothing, and a
-- scan skips a file that hasn't changed: a size no file has makes the next
-- scan read every movie's NFO file again (one that hasn't changed changes
-- nothing).
UPDATE item_nfo SET size = -1 WHERE item_id IN (SELECT id FROM items WHERE kind = 'movie');
