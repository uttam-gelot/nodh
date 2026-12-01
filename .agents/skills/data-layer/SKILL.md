---
name: "data-layer"
description: "Modeling schemas, writing queries/migrations, and naming, using the chosen database/ORM safely."
metadata:
  generator: payo
  payo-version: "2.3.3"
---

# Data Layer — SQLite + rusqlite

This CLI records backup runs, file inventories, and checksums in a local SQLite
database. All persistence goes through `rusqlite`. There is **no ORM crate** in
this stack: the "ORM-managed migrations" choice is satisfied by a small
in-repo migration runner (`crates/nodh-index/src/migrations.rs`) that owns schema
history in code. Never hand-edit a live schema outside that runner.

## Safety rules (non-negotiable)

- **Never run destructive SQL or a migration without explicit user confirmation.**
  Destructive = `DROP`, `TRUNCATE`, `DELETE` without a `WHERE`, `ALTER TABLE …
  DROP COLUMN`, `UPDATE` without a `WHERE`, `VACUUM INTO` over an existing file,
  or any `migrate` invocation against a real database file. Ask, wait, then act.
- Never open, read, or point the app at the real `.env`. Read variable *names*
  from `.env.example`; the DB directory comes from an env var (`NODH_INDEX_DIR`)
  validated at startup before any connection is opened.
- Never log SQL parameter values that may contain user paths beyond what the log
  level warrants, and never log connection strings or secrets. Log through the
  central logger module only — no `println!`/`eprintln!` in data-layer code.

## Module layout

```
crates/nodh-index/
  migrations/       # numbered .sql files
  src/
    lib.rs          # pub open(), migrate(), store re-exports
    connection.rs   # open + PRAGMAs + startup checks
    migrations.rs   # ordered migration list + runner
    models.rs       # row structs (LocationRow, FlowRow, FileRow, Run)
    store/          # one module per table/aggregate: files.rs, runs.rs, flows.rs, ...
```

SoC: repos own SQL, models own row mapping, CLI command handlers (clap) never
contain SQL strings. DRY: one `map_row` per model, reused by every query.

## Connection setup

Open once per process, apply PRAGMAs immediately, in this order:

```rust
let conn = Connection::open(&path)?;
conn.pragma_update(None, "journal_mode", "WAL")?; // required by project config
conn.pragma_update(None, "foreign_keys", "ON")?;  // rusqlite defaults to OFF
conn.pragma_update(None, "synchronous", "NORMAL")?;
conn.busy_timeout(Duration::from_secs(5))?;
```

`journal_mode=WAL` is persistent in the file but re-assert it on open so a
freshly created DB is correct. `foreign_keys` is per-connection — forgetting it
silently disables every FK constraint below.

WAL implications: the DB is three files (`*.db`, `*.db-wal`, `*.db-shm`). When
the CLI backs up or copies its own database, use `VACUUM INTO 'dest'` or the
backup API — never copy `*.db` alone.

## Naming conventions (snake_case everywhere)

| Object | Rule | Example |
| --- | --- | --- |
| Table | `snake_case`, **plural** noun | `runs`, `files`, `file_tags` |
| Column | `snake_case` | `source_path`, `created_at` |
| Primary key | `id` (`INTEGER PRIMARY KEY`) | `id` |
| Foreign key column | `<singular_entity>_id` | `flow_id` |
| FK constraint | `fk_<table>__<column>` | `fk_files__flow_id` |
| Index | `ix_<table>__<col>[_<col>]` | `ix_files__flow_id` |
| Unique index | `ux_<table>__<cols>` | `ux_file_tags__file_id_tag` |
| Check constraint | `ck_<table>__<rule>` | `ck_runs__status` |
| Boolean column | `is_`/`has_` prefix, `INTEGER NOT NULL` 0/1 | `is_encrypted` |
| Timestamp column | `_at` suffix, UTC RFC3339 `TEXT` | `finished_at` |
| Byte counts | `_bytes` suffix, `INTEGER` | `total_bytes` |

Rust struct fields mirror column names exactly; row structs are named after the
singular entity (`files` → `FileRow`, `runs` → `Run`).

## Schema modeling

- Every table: `id INTEGER PRIMARY KEY`, `created_at TEXT NOT NULL`.
- Declare `NOT NULL` by default; nullable only when "unknown" is a real state
  (`finished_at` is NULL while a run is in flight).
- Enum-ish columns are `TEXT` + `CHECK`, mapped to a Rust enum with `FromSql`/
  `ToSql`, not free-form strings:
  `status TEXT NOT NULL CHECK (status IN ('pending','running','ok','failed'))`.
- Store paths as `TEXT` (UTF-8, absolute, normalized before insert); store
  checksums as lowercase hex `TEXT` with a fixed length check.
- Every FK spells out its behavior; child rows of a snapshot cascade:
  `FOREIGN KEY (snapshot_id) REFERENCES snapshot(id) ON DELETE CASCADE`.
- SQLite does **not** index FK columns automatically — add
  `ix_<child>__<fk_col>` for every FK you join or cascade on.
- Index for the queries you actually run (lookups by job + time, dedupe by
  checksum). Do not add speculative indexes; each one slows the insert-heavy
  file-scan path.

Reference shape (illustrative; the real schema is
`crates/nodh-index/migrations/0001_init.sql` onward):

```sql
CREATE TABLE snapshot (
    id           INTEGER PRIMARY KEY,
    job_id       INTEGER NOT NULL,
    status       TEXT    NOT NULL CHECK (status IN ('pending','running','ok','failed')),
    total_bytes  INTEGER NOT NULL DEFAULT 0,
    started_at   TEXT    NOT NULL,
    finished_at  TEXT,
    created_at   TEXT    NOT NULL,
    CONSTRAINT fk_snapshot__job_id
        FOREIGN KEY (job_id) REFERENCES backup_job(id) ON DELETE CASCADE
);
CREATE INDEX ix_snapshot__job_id ON snapshot (job_id);
CREATE UNIQUE INDEX ux_snapshot__job_id_started_at ON snapshot (job_id, started_at);
```

## Migrations

- Migrations are **append-only, forward-only, numbered**. Never edit or renumber
  a migration that has shipped; fix mistakes with a new one.
- Files: `migrations/0001_create_backup_job.sql`, `0002_add_snapshot.sql`, …
  Embed with `include_str!` in `migrations.rs` so a single binary carries them.
- Version tracking uses `PRAGMA user_version`. The runner compares
  `user_version` to the migration count, applies each pending migration inside
  one transaction, and bumps `user_version` in the same transaction.

```rust
const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_create_backup_job", include_str!("../../migrations/0001_create_backup_job.sql")),
    ("0002_add_snapshot",      include_str!("../../migrations/0002_add_snapshot.sql")),
];

/// Applies pending migrations. Each migration runs in its own transaction so a
/// failure leaves the database at the last fully-applied version.
pub fn migrate(conn: &mut Connection) -> Result<(), DbError> { /* … */ }
```

- One logical schema change per migration file; matches the small-atomic-commit
  rule.
- `nodh-cli`'s `Config::open_db` runs `migrate()` on every catalog open, so a
  fresh machine needs no setup step. That is safe only because migrations are
  additive. A migration that drops or rewrites data needs explicit user
  confirmation before it is written or shipped.
- SQLite `ALTER TABLE` supports only add-column / rename. Anything else uses the
  12-step rebuild (create new table → copy → drop old → rename), which is
  destructive — **confirm with the user before writing or running it**, and
  wrap it with `PRAGMA foreign_keys=OFF` inside the transaction, restoring `ON`
  after.
- Document each migration's intent in a leading SQL comment (why, not what).

## Writing queries

- **Always bind parameters.** No `format!`ing values into SQL — ever.
  Named params for 3+ bindings:

```rust
let mut stmt = conn.prepare_cached(
    "SELECT id, job_id, status, total_bytes, started_at, finished_at, created_at
       FROM snapshot
      WHERE job_id = :job_id AND status = :status
      ORDER BY started_at DESC
      LIMIT :limit",
)?;
let rows = stmt.query_map(
    named_params! { ":job_id": job_id, ":status": Status::Ok, ":limit": limit },
    Snapshot::from_row,
)?;
```

- List columns explicitly; never `SELECT *` (column order changes break
  positional `row.get(i)`). One exception: the `INSERT … SELECT *` copies in
  `snapshot.rs`, where both sides come from the same migrations.
- `prepare_cached` for statements in loops (the per-file insert path).
- One `from_row` per model, used by every query:

```rust
impl Snapshot {
    /// Maps a row selected with the canonical column list in `SNAPSHOT_COLUMNS`.
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> { … }
}
```

- Single row: `query_row` + handle `rusqlite::Error::QueryReturnedNoRows` as a
  domain `DbError::NotFound`, not a panic. `optional()` when absence is normal.
- Batch writes go in one transaction; a file-scan run must not commit per file:

```rust
let tx = conn.transaction()?;
{ let mut stmt = tx.prepare_cached("INSERT INTO file_entry (…) VALUES (…)")?; … }
tx.commit()?;
```

- Use `INSERT … ON CONFLICT(...) DO UPDATE` (upsert) against a named unique
  index rather than select-then-insert.
- `RETURNING id` instead of a second round trip; `last_insert_rowid()` only
  inside the same transaction.
- Deletes are scoped: always a `WHERE` with a primary key or an explicit filter,
  and prune operations (retention policy) require user confirmation.

## Errors and validation

- Wrap every `rusqlite::Error` as `NodhError::Catalog` with the operation name
  (`NodhError::catalog("insert_run", e)`); use `NodhError::NotFound` for
  missing rows. Store functions return `nodh_core::Result<T>`; `main` maps to
  exit codes. Never `unwrap()`/`expect()` on a query in library code, and
  never swallow an error — propagate with `?`.
- Validate inputs with `validator` on the command/DTO structs **before** they
  reach a repo. The DB `CHECK` constraints are the second line of defense, not
  the first.

## Testing

- Integration tests in `tests/` open a temp-file DB (not `:memory:`, so WAL and
  multi-connection behavior are exercised), run `migrate()`, then assert.
- Fixtures/factories in `tests/fixtures/` build valid `BackupJob`/`Snapshot`
  rows with overridable fields; no test writes raw SQL for setup.
- Every migration gets a test that it applies cleanly on an empty DB and that
  `user_version` lands on the expected value.
- Unit-test `from_row` mapping and query builders; `cargo test` runs both suites.
- Tests never touch the real `NODH_INDEX_DIR`; they use their own temp dir.
