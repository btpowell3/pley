-- A file that couldn't be read when it was probed (its drive failed or slept,
-- its folder was closed to Pley) was taken for a broken one, and stayed
-- without its length and tracks for as long as it didn't change. A probe tells
-- the two apart now: the next scan probes the files without any once more.
-- (Not `.strm` files, whose media is looked at when they are opened.)
UPDATE media_files SET probed = 0 WHERE probed = 1 AND media_info IS NULL AND link_key IS NULL AND container IS NOT 'strm';
