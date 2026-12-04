//! `nodh find` — search tracked entries across every flow, with filters and sorting.
//!
//! Reads the index, same as `nodh ls`, but is not scoped to one flow and adds type,
//! size, and free-text filters plus a sort order.

use crate::cli::{FindArgs, GlobalArgs, OutputFormat};
use crate::config::Config;
use crate::output::{
    format_for, human_bytes, json_path, json_string, kind_label, state_label, write_table,
};
use nodh_core::Result;
use nodh_core::meta::EntryKind;
use nodh_engine::find::{FindHit, FindOptions};
use nodh_index::store::tags;
use std::collections::HashMap;
use std::io::Write;

/// Searches tracked entries.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if `--flow` names an unknown flow, or
/// [`nodh_core::NodhError::Catalog`] if the query fails.
pub fn run(args: &FindArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let opts = FindOptions {
        flow: args.flow.as_deref(),
        query: args.query.as_deref(),
        kinds: args.kinds.iter().map(|k| EntryKind::from(*k)).collect(),
        min_size: args.min_size,
        max_size: args.max_size,
        sort: args.sort.into(),
        descending: args.desc,
        limit: args.limit,
        tags: args.tags.clone(),
        note_contains: args.note_contains.as_deref(),
    };
    let hits = nodh_engine::find::search(&conn, &opts)?;

    let ids: Vec<i64> = hits.iter().map(|hit| hit.row.id).collect();
    let tag_map = tags::list_for_files(&conn, &ids)?;

    let mut out = std::io::stdout().lock();
    match format_for(global.json, args.format) {
        OutputFormat::Human => write_human(&mut out, &hits, &tag_map),
        OutputFormat::Json => write_json(&mut out, &hits, &tag_map),
    }
    Ok(())
}

/// Comma-joined tags for one row, or `"-"` when it has none — matching the `SIZE`
/// column's convention for "not applicable".
fn tags_cell(tag_map: &HashMap<i64, Vec<String>>, file_id: i64) -> String {
    match tag_map.get(&file_id) {
        Some(tags) if !tags.is_empty() => tags.join(","),
        _ => "-".to_owned(),
    }
}

/// Writes the aligned table.
fn write_human(out: &mut impl Write, hits: &[FindHit], tag_map: &HashMap<i64, Vec<String>>) {
    if hits.is_empty() {
        writeln!(out, "Nothing matched.").ok();
        return;
    }

    let table: Vec<[String; 7]> = hits
        .iter()
        .map(|hit| {
            let row = &hit.row;
            [
                kind_label(row.kind).to_owned(),
                // A directory's `size` is whatever the filesystem reports for the
                // directory itself, which is not something anyone backed up.
                if row.kind == EntryKind::File {
                    human_bytes(row.meta.size)
                } else {
                    "-".to_owned()
                },
                state_label(row.state).to_owned(),
                hit.flow_name.clone(),
                hit.destination.clone(),
                row.rel_path.display().to_string(),
                tags_cell(tag_map, row.id),
            ]
        })
        .collect();

    write_table(
        out,
        &[
            "KIND",
            "SIZE",
            "STATE",
            "FLOW",
            "DESTINATION",
            "PATH",
            "TAGS",
        ],
        &table,
    );
}

/// One object per line, for `jq`.
fn write_json(out: &mut impl Write, hits: &[FindHit], tag_map: &HashMap<i64, Vec<String>>) {
    for hit in hits {
        let row = &hit.row;
        let tags = tag_map
            .get(&row.id)
            .map(|tags| {
                tags.iter()
                    .map(|t| json_string(t))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        writeln!(
            out,
            r#"{{"flow":{},"destination":{},"path":{},"kind":{},"size":{},"state":{},"tags":[{}]}}"#,
            json_string(&hit.flow_name),
            json_string(&hit.destination),
            json_path(&row.rel_path),
            json_string(kind_label(row.kind)),
            row.meta.size,
            json_string(state_label(row.state)),
            tags,
        )
        .ok();
    }
}
