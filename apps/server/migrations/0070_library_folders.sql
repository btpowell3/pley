-- Which folder each library folder was when a scan last found media in it:
-- its device and inode. One that is empty later but the same folder was
-- emptied, and its titles go; a drive that isn't mounted leaves another,
-- empty folder where it was, and its titles stay. See the scanner.
CREATE TABLE library_folders (
    library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    path       TEXT    NOT NULL,
    device     INTEGER NOT NULL,
    inode      INTEGER NOT NULL,
    PRIMARY KEY (library_id, path)
) WITHOUT ROWID;
