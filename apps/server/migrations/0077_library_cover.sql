-- The cover an administrator uploaded for a library, a blob. Without one,
-- Pley draws a cover from the library's first titles (see
-- `src/library_cover.rs`).
ALTER TABLE libraries ADD COLUMN custom_cover TEXT;