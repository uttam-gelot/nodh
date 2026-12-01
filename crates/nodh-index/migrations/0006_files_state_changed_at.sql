-- When a tracked entry's `state` last changed.
--
-- Nothing previously recorded this. `last_run_id` only says when a row was last
-- touched by a full backup run, and the sweep that marks a file DeletedFromSource
-- (mark_missing) — like delete_source's own upsert — never creates a new run row at
-- all. `nodh prune` needs a real age to compare a retention window against, so this is
-- stamped by files::upsert (only when the write actually changes the state) and by
-- mark_missing, going forward.
--
-- NULL on every row written before this column existed, the same "never happened"
-- reading 0003's snapshot_id uses for NULL. A DeletedFromSource row with no recorded
-- transition time is one nodh prune cannot prove is old enough, so it is left alone
-- until the next write to that row gives it a real timestamp — never treated as
-- eligible by a missing comparison silently reading as "yes".

ALTER TABLE files ADD COLUMN state_changed_at TEXT;

-- Partial, scoped to state = 5 (DeletedFromSource): the only state nodh prune ever
-- queries an age against, the same reasoning ix_files__flow_id_state (0001) already
-- gives for indexing one case of this column rather than all of them.
CREATE INDEX ix_files__flow_id_state_changed_at
    ON files (flow_id, state, state_changed_at) WHERE state = 5;
