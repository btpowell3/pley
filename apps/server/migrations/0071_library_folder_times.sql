-- When each library folder was made, where its file system says: another
-- drive mounted where one was has a first folder with the same device and
-- inode, made at another time. A folder recorded before has none until the
-- next full scan that finds media in it, all on the folder's own drive.
-- See `library::walk::FolderId`.
ALTER TABLE library_folders ADD COLUMN created INTEGER;
