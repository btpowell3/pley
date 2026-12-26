-- The guide's picture of a recording's program, kept from when it was
-- scheduled: the program may have left the guide by the time it's done,
-- when the picture is stored as its item's.
ALTER TABLE live_recordings ADD COLUMN image TEXT;
