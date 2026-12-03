-- The Windows attributes READONLY, HIDDEN, SYSTEM and ARCHIVE, as their
-- FILE_ATTRIBUTE_* bits (see nodh_core::Meta::win_attrs).
--
-- A column of its own rather than a reuse of bsd_flags: 0x2 is UF_NODUMP on macOS and
-- HIDDEN on Windows, so one shared column would set the wrong flag on a restore to the
-- other OS.
--
-- Additive and nullable. NULL on every row written before this column existed and on
-- every row from macOS or Linux, which have no such attributes.

ALTER TABLE files ADD COLUMN win_attrs INTEGER;
