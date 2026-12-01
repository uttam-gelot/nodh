-- User-attached tags and notes on a tracked file or directory entry.
--
-- Both key on `files.id`, which `files::upsert` keeps stable across rescans of the
-- same (flow_id, rel_path) via its `ON CONFLICT ... DO UPDATE`, so an annotation
-- survives future backup runs of the path it was put on. `ON DELETE CASCADE` mirrors
-- how `settings` (0005) cascades on flow/location removal: once the file row is gone,
-- there is nothing left for the annotation to be about.
--
-- Dirs are just `files` rows with `kind = Dir`, so this covers "file or folder" with
-- no separate table or column.

CREATE TABLE file_tags (
    id         INTEGER PRIMARY KEY,
    file_id    INTEGER NOT NULL,
    tag        TEXT NOT NULL,
    created_at TEXT NOT NULL,

    CONSTRAINT fk_file_tags__file_id
        FOREIGN KEY (file_id) REFERENCES files (id) ON DELETE CASCADE,
    CONSTRAINT ck_file_tags__tag_not_blank CHECK (tag <> '')
);

CREATE UNIQUE INDEX ux_file_tags__file_id_tag ON file_tags (file_id, tag);
CREATE INDEX ix_file_tags__tag ON file_tags (tag);

-- One row per file: `file_id` as the primary key both is the foreign key and enforces
-- "at most one note per file" without a separate unique index.
CREATE TABLE file_notes (
    file_id    INTEGER PRIMARY KEY,
    body       TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,

    CONSTRAINT fk_file_notes__file_id
        FOREIGN KEY (file_id) REFERENCES files (id) ON DELETE CASCADE
);
