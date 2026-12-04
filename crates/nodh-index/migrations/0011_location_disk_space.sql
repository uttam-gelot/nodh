-- The last measured size and free space of a Location's drive, and when it was
-- measured.
--
-- An unplugged drive cannot be measured, and "how full is my backup drive" is a
-- question people ask while it sits in a drawer. So the app saves each reading it
-- takes while the drive is connected, and shows the saved one while it is not.
--
-- Additive and nullable. NULL until the first reading, and always NULL for S3, which
-- has no fixed size.

ALTER TABLE locations ADD COLUMN space_total INTEGER;
ALTER TABLE locations ADD COLUMN space_free INTEGER;
ALTER TABLE locations ADD COLUMN space_seen_at TEXT;
