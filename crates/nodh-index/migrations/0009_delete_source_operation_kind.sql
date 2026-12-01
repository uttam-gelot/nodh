-- Widen the runs.kind CHECK constraint to accept 'delete_source'.
--
-- SQLite cannot alter an existing CHECK constraint in place, so this rebuilds the
-- table: rename the old one aside, recreate it with the wider constraint, copy every
-- row across, drop the old one, then recreate the indexes 0008 (and 0001) put on it.
-- `runs` has only an outgoing foreign key (to flows) and nothing references it, so
-- there is no cascade to worry about.

ALTER TABLE runs RENAME TO runs_old;

CREATE TABLE runs (
    id           INTEGER PRIMARY KEY,
    flow_id      INTEGER NOT NULL,
    started_at   TEXT NOT NULL,
    finished_at  TEXT,
    status       TEXT NOT NULL CHECK (status IN ('running', 'complete', 'interrupted', 'failed')),
    host         TEXT NOT NULL,
    files_copied INTEGER NOT NULL DEFAULT 0,
    bytes_copied INTEGER NOT NULL DEFAULT 0,
    created_at   TEXT NOT NULL,
    kind         TEXT NOT NULL DEFAULT 'backup'
        CHECK (kind IN ('backup', 'verify', 'restore', 'prune', 'reindex', 'delete_source')),
    summary_json TEXT,

    CONSTRAINT fk_runs__flow_id
        FOREIGN KEY (flow_id) REFERENCES flows (id) ON DELETE CASCADE
);

INSERT INTO runs (
    id, flow_id, started_at, finished_at, status, host, files_copied, bytes_copied,
    created_at, kind, summary_json
)
SELECT
    id, flow_id, started_at, finished_at, status, host, files_copied, bytes_copied,
    created_at, kind, summary_json
FROM runs_old;

DROP TABLE runs_old;

CREATE INDEX ix_runs__flow_id_status ON runs (flow_id, status);
CREATE INDEX ix_runs__flow_id_kind_started_at ON runs (flow_id, kind, started_at DESC);
