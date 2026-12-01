-- Generalize runs from backup-only rows to operation history.
--
-- The desktop app needs one timeline for work users explicitly start on a Flow:
-- backup, verify, restore, prune, and reindex. Older rows are backup rows, so the new
-- kind column defaults to `backup`. Per-operation totals stay in summary_json because
-- verify, restore, and cleanup report different metrics.

ALTER TABLE runs
    ADD COLUMN kind TEXT NOT NULL DEFAULT 'backup'
    CHECK (kind IN ('backup', 'verify', 'restore', 'prune', 'reindex'));

ALTER TABLE runs
    ADD COLUMN summary_json TEXT;

CREATE INDEX ix_runs__flow_id_kind_started_at
    ON runs (flow_id, kind, started_at DESC);
