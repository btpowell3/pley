-- A version's edition as an administrator set it (src/versions.rs,
-- `set_edition`): NULL when not edited, the edition its name gives then
-- (src/library/parse.rs); '' for none. Scans leave it as it is.
ALTER TABLE media_files ADD COLUMN edition TEXT;
