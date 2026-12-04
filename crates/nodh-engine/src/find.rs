//! What `nodh find` reads.
//!
//! `nodh-index` handles every filter that can be expressed in SQL (flow, kind, size,
//! sort, limit). This module adds what can't: resolving a flow name to an id (and,
//! when searching every flow, resolving every result's id back to a name), free-text
//! search against a `BLOB` path that SQL can't safely `LIKE`, and unioning that
//! against tag and note matches so one query word finds a file whichever of the three
//! it actually lives in.

use crate::flows;
use nodh_core::Result;
use nodh_core::meta::EntryKind;
use nodh_index::store::files::{self, SortField};
use nodh_index::store::{notes, tags};
use nodh_index::{Connection, FileRow};
use std::collections::HashMap;

/// One matched entry, with the flow it belongs to attached — `nodh ls` doesn't need
/// this because it's already scoped to one flow, but a cross-flow result is
/// meaningless without it.
#[derive(Debug, Clone)]
pub struct FindHit {
    /// The flow this entry was tracked under.
    pub flow_name: String,
    /// Name of the flow's destination Location: the drive or bucket the copy is on.
    /// The catalog knows it, so a search answers "which drive?" with the drive unplugged.
    pub destination: String,
    /// The entry itself.
    pub row: FileRow,
}

/// What `nodh find` was asked for.
#[derive(Debug)]
pub struct FindOptions<'a> {
    /// `None` searches every flow.
    pub flow: Option<&'a str>,
    /// Case-insensitive substring match against the path, a tag, or the note.
    /// `None` matches everything. This is the *free-text* search — `--tag`/
    /// `--note-contains` below are precise filters an entry must satisfy exactly,
    /// this is "does anything about it mention that word".
    pub query: Option<&'a str>,
    /// Empty means no kind filter.
    pub kinds: Vec<EntryKind>,
    /// Only entries at least this many bytes.
    pub min_size: Option<u64>,
    /// Only entries at most this many bytes.
    pub max_size: Option<u64>,
    /// Which column to order by.
    pub sort: SortField,
    /// Reverses the order given by `sort`.
    pub descending: bool,
    /// Caps the number of hits returned.
    pub limit: Option<i64>,
    /// Only entries carrying every one of these tags, exactly. Empty means no tag
    /// filter. Unlike `query`, this is an exact/AND match — `--tag` narrows, it does
    /// not widen the way a query word does.
    pub tags: Vec<String>,
    /// Only entries whose note contains this text, case-insensitive. `None` matches
    /// everything. Same precise-filter relationship to `query` as `tags` above.
    pub note_contains: Option<&'a str>,
}

/// Searches tracked entries, across every flow unless `opts.flow` scopes it to one.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if `opts.flow` names an unknown flow, or
/// [`nodh_core::NodhError::Catalog`] if a query fails.
pub fn search(conn: &Connection, opts: &FindOptions<'_>) -> Result<Vec<FindHit>> {
    // Flow and destination names, known up front when scoped to one flow; resolved
    // per-row from `flows::list` otherwise, since a global search can return rows from
    // any of them.
    let mut names: HashMap<i64, (String, String)> = HashMap::new();
    let flow_id = if let Some(name) = opts.flow {
        let detail = flows::get(conn, name)?;
        names.insert(detail.id, (detail.flow.name, detail.dst.name));
        Some(detail.id)
    } else {
        for detail in flows::list(conn)? {
            names.insert(detail.id, (detail.flow.name, detail.dst.name));
        }
        None
    };

    // A query narrows what SQL already returned, so pushing `limit` into SQL here
    // would cut rows before the text pass sees them. Fetch everything SQL can filter,
    // then trim to `limit` after matching the query — the SQL `ORDER BY` still holds,
    // so trimming after is just taking the first `limit` of it.
    let sql_limit = if opts.query.is_some() || !opts.tags.is_empty() || opts.note_contains.is_some()
    {
        None
    } else {
        opts.limit
    };

    // Tag and note matches can't be expressed against `files` alone — same reasoning
    // as `query` above, but computed as an id set up front rather than a per-row
    // closure, since both come from a join `nodh-index` keeps out of the `files` table.
    let tag_ids = if opts.tags.is_empty() {
        None
    } else {
        Some(tags::find_file_ids(conn, &opts.tags)?)
    };
    let note_ids = match opts.note_contains {
        Some(substr) => Some(notes::find_file_ids_containing(conn, substr)?),
        None => None,
    };

    // The bare query is free text: it should find a file by path, by tag, or by note,
    // not force the caller to know which one the word they remember lives in. So
    // unlike `tag_ids`/`note_ids` above — precise filters a row must satisfy — these
    // widen the query into an OR across all three, computed once rather than per row.
    let (query_tag_ids, query_note_ids) = match opts.query {
        Some(q) => (
            Some(tags::find_file_ids_containing(conn, q)?),
            Some(notes::find_file_ids_containing(conn, q)?),
        ),
        None => (None, None),
    };

    let rows = files::find(
        conn,
        &files::FindFilter {
            flow_id,
            kinds: opts.kinds.clone(),
            min_size: opts.min_size,
            max_size: opts.max_size,
            sort: opts.sort,
            descending: opts.descending,
            limit: sql_limit,
        },
    )?;

    let mut hits = Vec::new();
    for row in rows {
        if opts.query.is_some_and(|query| {
            !matches(&row, query)
                && query_tag_ids
                    .as_ref()
                    .is_some_and(|ids| !ids.contains(&row.id))
                && query_note_ids
                    .as_ref()
                    .is_some_and(|ids| !ids.contains(&row.id))
        }) {
            continue;
        }
        if tag_ids.as_ref().is_some_and(|ids| !ids.contains(&row.id)) {
            continue;
        }
        if note_ids.as_ref().is_some_and(|ids| !ids.contains(&row.id)) {
            continue;
        }
        // Every row's `flow_id` came from `files`, whose foreign key cascades on
        // flow deletion — the flow it names is always one `names` was built from. A
        // miss here means the index holds a row `nodh-engine` never resolved a flow
        // for, which is a catalog inconsistency, not an input error.
        let Some((flow_name, destination)) = names.get(&row.flow_id).cloned() else {
            return Err(nodh_core::NodhError::Catalog {
                op: "find_resolve_flow_name",
                source: format!("files.flow_id {} names no known flow", row.flow_id).into(),
            });
        };
        hits.push(FindHit {
            flow_name,
            destination,
            row,
        });
        let seen = i64::try_from(hits.len()).unwrap_or(i64::MAX);
        if opts.limit.is_some_and(|limit| seen >= limit) {
            break;
        }
    }
    Ok(hits)
}

/// Case-insensitive substring match against the path's lossy string form.
///
/// Lossy, not exact: a non-UTF8 name can't be matched against a UTF8 query string
/// exactly, and refusing to search it at all would be worse than an approximate match.
fn matches(row: &FileRow, query: &str) -> bool {
    row.rel_path
        .to_string_lossy()
        .to_lowercase()
        .contains(&query.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locations::tests::{TempDir, db, request};
    use nodh_core::meta::FileState;
    use nodh_index::store::files::FileWrite;
    use std::path::Path;

    fn meta() -> nodh_core::meta::Meta {
        nodh_core::meta::Meta {
            size: 4096,
            mtime_ns: 1_700_000_000_000_000_000,
            ctime_ns: 1_700_000_000_000_000_001,
            btime_ns: Some(1_600_000_000_000_000_000),
            atime_ns: 1_700_000_000_000_000_002,
            mode: 0o100_644,
            uid: 501,
            gid: 20,
            flags: 0,
            dev: 16_777_233,
            ino: 12_345_678,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        }
    }

    /// A connection with one flow, ready for files to be upserted into it.
    fn seeded() -> (Connection, TempDir, i64) {
        let dir = TempDir::new("find-tags");
        let conn = db();
        crate::locations::add(&conn, &request(&dir.sub("docs"), Some("docs"))).unwrap();
        crate::locations::add(&conn, &request(&dir.sub("hdd"), Some("hdd"))).unwrap();
        let flow = crate::flows::add(
            &conn,
            &crate::flows::AddRequest {
                from: "docs".to_owned(),
                to: "hdd".to_owned(),
                name: Some("nightly".to_owned()),
                prefix: None,
                excludes: Vec::new(),
            },
        )
        .unwrap();
        (conn, dir, flow.id)
    }

    fn put(conn: &Connection, flow_id: i64, rel: &str) -> i64 {
        let m = meta();
        files::upsert(
            conn,
            &FileWrite {
                flow_id,
                rel_path: Path::new(rel),
                kind: EntryKind::File,
                meta: &m,
                state: FileState::Copied,
                run_id: None,
                link_target: None,
                hardlink_of: None,
                meta_offloaded: false,
                content_hash: None,
                error: None,
                bytes_done: 0,
                staged_name: None,
            },
        )
        .unwrap()
    }

    fn opts() -> FindOptions<'static> {
        FindOptions {
            flow: None,
            query: None,
            kinds: Vec::new(),
            min_size: None,
            max_size: None,
            sort: SortField::Name,
            descending: false,
            limit: None,
            tags: Vec::new(),
            note_contains: None,
        }
    }

    #[test]
    fn each_hit_names_the_destination_its_copy_is_on() {
        let (conn, _dir, flow_id) = seeded();
        put(&conn, flow_id, "trip/img.raw");

        let all = search(&conn, &opts()).unwrap();
        let scoped = search(
            &conn,
            &FindOptions {
                flow: Some("nightly"),
                ..opts()
            },
        )
        .unwrap();

        for hits in [all, scoped] {
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].flow_name, "nightly");
            assert_eq!(hits[0].destination, "hdd");
        }
    }

    #[test]
    fn tag_filter_matches_only_entries_with_every_tag_given() {
        let (conn, _dir, flow_id) = seeded();
        let a = put(&conn, flow_id, "a.txt");
        let b = put(&conn, flow_id, "b.txt");
        tags::add(&conn, a, "favorite").unwrap();
        tags::add(&conn, a, "raw").unwrap();
        tags::add(&conn, b, "favorite").unwrap();

        let hits = search(
            &conn,
            &FindOptions {
                tags: vec!["favorite".to_owned(), "raw".to_owned()],
                ..opts()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].row.id, a);
    }

    #[test]
    fn note_filter_matches_a_case_insensitive_substring() {
        let (conn, _dir, flow_id) = seeded();
        let a = put(&conn, flow_id, "a.txt");
        put(&conn, flow_id, "b.txt");
        notes::set(&conn, a, "Blurry, reshoot").unwrap();

        let hits = search(
            &conn,
            &FindOptions {
                note_contains: Some("blurry"),
                ..opts()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].row.id, a);
    }

    #[test]
    fn a_bare_query_matches_a_tag_even_though_the_path_does_not() {
        let (conn, _dir, flow_id) = seeded();
        let a = put(&conn, flow_id, "a.txt");
        put(&conn, flow_id, "b.txt");
        tags::add(&conn, a, "favorite").unwrap();

        let hits = search(
            &conn,
            &FindOptions {
                query: Some("favorite"),
                ..opts()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].row.id, a);
    }

    #[test]
    fn a_bare_query_matches_a_note_even_though_the_path_does_not() {
        let (conn, _dir, flow_id) = seeded();
        let a = put(&conn, flow_id, "a.txt");
        put(&conn, flow_id, "b.txt");
        notes::set(&conn, a, "Blurry, reshoot").unwrap();

        let hits = search(
            &conn,
            &FindOptions {
                query: Some("blurry"),
                ..opts()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].row.id, a);
    }

    #[test]
    fn a_bare_query_still_matches_the_path_when_no_tag_or_note_does() {
        let (conn, _dir, flow_id) = seeded();
        put(&conn, flow_id, "report.txt");
        put(&conn, flow_id, "other.txt");

        let hits = search(
            &conn,
            &FindOptions {
                query: Some("report"),
                ..opts()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].row.rel_path, Path::new("report.txt"));
    }
}
