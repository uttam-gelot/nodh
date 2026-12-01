-- The local half of the destination's generation counter.
--
-- `.nodh/location.json` on a destination carries a `generation` that is bumped every
-- time an index snapshot is written to it. A counter that exists only on the drive can
-- be read but not *compared*: the mount reconcile protocol has to ask "is this drive
-- ahead of me, behind me, or level with me", and that question needs both halves.
--
-- Zero is the honest default for every existing row. A location that has never been
-- snapshotted is at generation zero, and so is a drive whose `location.json` was
-- written before this column existed.

ALTER TABLE locations ADD COLUMN generation INTEGER NOT NULL DEFAULT 0;
