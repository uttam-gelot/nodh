-- Initial index schema.
--
-- One database per machine, at `~/Library/Application Support/nodh/nodh.sqlite`. It holds
-- the catalog — which places are registered, and which pairs of them are flows — and
-- the per-file state for every flow.
--
-- Why the index exists at all: the destination is a plain mirror tree, so the files
-- themselves are recoverable without it. What is *not* recoverable from the tree is
-- (a) which source metadata a lossy filesystem could not store, and (b) how far a
-- half-finished run got. Those are the two things this schema is for.

CREATE TABLE app_meta (
    key   TEXT PRIMARY KEY,
    value TEXT
);

-- A place nodh can read from or write to. Role-neutral on purpose: the same row is the
-- destination of one flow and the source of another, so nothing here records which.
CREATE TABLE locations (
    id         INTEGER PRIMARY KEY,

    -- Identity is this UUID, never the path. A drive that remounts at
    -- `/Volumes/MyHDD 1` because the first mount point was busy is the same drive and
    -- must not become a second location.
    uuid       TEXT NOT NULL UNIQUE,

    -- The handle the user types: `nodh backup nightly`, `flow=nightly` in the log.
    name       TEXT NOT NULL UNIQUE,

    kind       TEXT NOT NULL,       -- 'local' | future: 's3' | 'sftp'
    path       BLOB NOT NULL,       -- canonicalised, raw bytes; see files.rel_path
    volume_id  TEXT,                -- volume UUID where the platform reports one
    caps_json  TEXT NOT NULL,       -- serialized LocationCaps, from the probe
    probed_at  TEXT,                -- when caps_json was last measured
    created_at TEXT NOT NULL,

    -- One registration per place. Registering the same directory twice under two
    -- names would give it two sets of file state that neither knows about.
    UNIQUE (kind, path)
);

-- A directed source-to-destination pairing. This is the unit every command is
-- addressed by, because a pair of command-line paths is not something per-file state
-- can be keyed on.
CREATE TABLE flows (
    id          INTEGER PRIMARY KEY,
    uuid        TEXT NOT NULL UNIQUE,
    name        TEXT NOT NULL UNIQUE,
    src_id      INTEGER NOT NULL,
    dst_id      INTEGER NOT NULL,

    -- Subdirectory under the destination's `data/` that this flow owns. Two flows
    -- into one drive would otherwise interleave their trees and neither `nodh prune`
    -- nor `nodh restore` could tell whose file was whose.
    dest_prefix BLOB NOT NULL,

    excludes    TEXT NOT NULL DEFAULT '[]',  -- JSON array of glob patterns
    created_at  TEXT NOT NULL,

    -- RESTRICT, not CASCADE: removing a location out from under a live flow would
    -- silently orphan that flow's entire file history. The user is told to remove the
    -- flow first.
    CONSTRAINT fk_flows__src_id
        FOREIGN KEY (src_id) REFERENCES locations (id) ON DELETE RESTRICT,
    CONSTRAINT fk_flows__dst_id
        FOREIGN KEY (dst_id) REFERENCES locations (id) ON DELETE RESTRICT,

    -- Catches only the identical case. A destination *inside* the source, and a
    -- source inside the destination, are distinct locations with overlapping paths
    -- and are rejected in nodh-core's flow::validate_pair.
    CONSTRAINT ck_flows__not_self CHECK (src_id != dst_id),

    UNIQUE (src_id, dst_id, dest_prefix)
);

CREATE INDEX ix_flows__src_id ON flows (src_id);
CREATE INDEX ix_flows__dst_id ON flows (dst_id);

CREATE TABLE files (
    id      INTEGER PRIMARY KEY,
    flow_id INTEGER NOT NULL,

    -- BLOB, never TEXT. macOS filenames are arbitrary bytes, not valid UTF-8, and a
    -- backup tool that cannot round-trip b'\xff\xfe.jpg' can never find that file
    -- again. This is the single most common bug in homegrown backup tools.
    rel_path BLOB NOT NULL,
    kind     INTEGER NOT NULL,      -- 0 file 1 dir 2 symlink 3 fifo 4 socket 5 device

    -- Source identity, captured at copy time. Change detection compares against
    -- these, never against a stat() of the destination file: exFAT rounds mtime to
    -- two seconds and SMB rounds too, so a src<->dst comparison re-copies the whole
    -- drive on every run.
    size        INTEGER NOT NULL,
    mtime_ns    INTEGER NOT NULL,
    ctime_ns    INTEGER NOT NULL,   -- primary change key: not settable from userspace
    btime_ns    INTEGER,
    atime_ns    INTEGER NOT NULL,
    mode        INTEGER NOT NULL,
    uid         INTEGER NOT NULL,
    gid         INTEGER NOT NULL,
    bsd_flags   INTEGER NOT NULL,   -- st_flags: UF_HIDDEN, UF_IMMUTABLE, ...
    src_dev     INTEGER NOT NULL,
    src_ino     INTEGER NOT NULL,
    nlink       INTEGER NOT NULL,
    link_target BLOB,               -- symlink destination, raw bytes
    hardlink_of INTEGER,

    -- Metadata the destination filesystem could not hold natively. On exFAT this is
    -- the *only* copy of the modes, ownership, xattrs and ACLs, which is why the
    -- destination also gets .nodhmeta sidecars: the index's primary home is the laptop,
    -- and a backup that needs the laptop to restore is not a backup.
    xattrs         BLOB,            -- JSON map, NULL if none
    acl            TEXT,            -- textual ACL, NULL if none
    meta_offloaded INTEGER NOT NULL DEFAULT 0,

    content_hash BLOB,              -- blake3-256, NULL until hashed
    state        INTEGER NOT NULL,  -- 0 pending 1 copying 2 copied 3 verified 4 failed 5 deleted_from_source
    bytes_done   INTEGER NOT NULL DEFAULT 0,  -- resume offset for large files
    staged_name  TEXT,              -- tmp/<uuid> while a partial copy exists
    last_run_id  INTEGER,
    error        TEXT,

    UNIQUE (flow_id, rel_path),
    CONSTRAINT fk_files__flow_id
        FOREIGN KEY (flow_id) REFERENCES flows (id) ON DELETE CASCADE,
    CONSTRAINT fk_files__hardlink_of
        FOREIGN KEY (hardlink_of) REFERENCES files (id) ON DELETE SET NULL,
    CONSTRAINT ck_files__kind  CHECK (kind BETWEEN 0 AND 5),
    CONSTRAINT ck_files__state CHECK (state BETWEEN 0 AND 5)
);

-- Partial: "what is left to do" stays a tiny index even when 99% of files are done.
-- Leads with flow_id because one database now holds every flow's rows, so the
-- outstanding-work query is always scoped to one flow.
CREATE INDEX ix_files__flow_id_state
    ON files (flow_id, state) WHERE state != 3;

-- Partial: only hardlinked inodes are ever looked up this way, and they are a small
-- minority of any real tree.
CREATE INDEX ix_files__flow_id_src_dev_src_ino
    ON files (flow_id, src_dev, src_ino) WHERE nlink > 1;

-- SQLite does not index foreign keys automatically, and this one is cascaded on.
CREATE INDEX ix_files__flow_id ON files (flow_id);

CREATE TABLE runs (
    id           INTEGER PRIMARY KEY,
    flow_id      INTEGER NOT NULL,
    started_at   TEXT NOT NULL,
    finished_at  TEXT,              -- NULL while the run is in flight
    status       TEXT NOT NULL CHECK (status IN ('running', 'complete', 'interrupted', 'failed')),
    host         TEXT NOT NULL,
    files_copied INTEGER NOT NULL DEFAULT 0,
    bytes_copied INTEGER NOT NULL DEFAULT 0,
    created_at   TEXT NOT NULL,

    CONSTRAINT fk_runs__flow_id
        FOREIGN KEY (flow_id) REFERENCES flows (id) ON DELETE CASCADE
);

CREATE INDEX ix_runs__flow_id_status ON runs (flow_id, status);
