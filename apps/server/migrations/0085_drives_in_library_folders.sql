-- library_folders also holds the drives within a library folder, beside
-- other media (`library::drives`): one mounted there, or one a link leads
-- to. `link`: the folder is a link. One that is gone was deleted, and its
-- titles go; a drive that isn't mounted may leave no folder at all, and its
-- titles stay.
ALTER TABLE library_folders ADD COLUMN link INTEGER NOT NULL DEFAULT 0;
