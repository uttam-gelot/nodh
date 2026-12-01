-- Layered configuration: a value set at global, location, or flow scope.
--
-- One row's scope is which of `location_id`/`flow_id` is non-NULL — both NULL means
-- global, mirroring how `snapshot_id` (0003) uses NULL for "not this" rather than a
-- sentinel value. The CHECK rules out a row claiming both scopes at once, which would
-- otherwise have no defined priority against a `resolve` that only ever expects one.
--
-- Three partial unique indexes, not one `UNIQUE (location_id, flow_id, key)`: NULL is
-- never equal to NULL in a SQLite unique index, so a single index over nullable
-- columns would let `prune_days` be set at the *global* scope more than once. Each
-- partial index enforces uniqueness within exactly the scope it covers, the same
-- pattern `ix_files__flow_id_state` (0001) already uses to index one case of a column
-- rather than all of them.

CREATE TABLE settings (
    id          INTEGER PRIMARY KEY,
    location_id INTEGER,
    flow_id     INTEGER,
    key         TEXT NOT NULL,
    value       TEXT NOT NULL,
    created_at  TEXT NOT NULL,

    CONSTRAINT fk_settings__location_id
        FOREIGN KEY (location_id) REFERENCES locations (id) ON DELETE CASCADE,
    CONSTRAINT fk_settings__flow_id
        FOREIGN KEY (flow_id) REFERENCES flows (id) ON DELETE CASCADE,
    CONSTRAINT ck_settings__one_scope CHECK (location_id IS NULL OR flow_id IS NULL)
);

CREATE UNIQUE INDEX ux_settings__global
    ON settings (key) WHERE location_id IS NULL AND flow_id IS NULL;
CREATE UNIQUE INDEX ux_settings__location
    ON settings (location_id, key) WHERE location_id IS NOT NULL;
CREATE UNIQUE INDEX ux_settings__flow
    ON settings (flow_id, key) WHERE flow_id IS NOT NULL;
