-- Which snapshot this machine last wrote to a location.
--
-- The generation added by 0002 answers "is the drive ahead of me, behind me, or level".
-- It cannot answer the fourth case: two machines backing up to one drive independently
-- both reach generation 5, over content that has nothing to do with each other. Equal
-- numbers there mean the histories forked, not that the pictures agree, and merging them
-- would quietly throw one away.
--
-- So every snapshot stamps a fresh identifier into its own `app_meta`, and this column
-- records the one this machine wrote. Same generation with a different id is a fork, and
-- `nodh` refuses rather than guessing which side is right.
--
-- Nullable, not defaulted. "This machine has never snapshotted that location" is a real
-- state, and there is no value an identifier can take that means it — unlike a counter,
-- where zero says exactly that.

ALTER TABLE locations ADD COLUMN snapshot_id TEXT;
