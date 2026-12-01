//! `nodh ls` — what a flow has backed up.
//!
//! Reads the index, not the destination, so it answers with the drive unplugged and
//! without walking a million files to tell you about one directory.

use crate::cli::{GlobalArgs, LsArgs, OutputFormat};
use crate::config::Config;
use crate::output::{
    format_for, human_bytes, json_path, json_string, kind_label, state_label, write_table,
};
use nodh_core::Result;
use nodh_core::meta::EntryKind;
use nodh_index::FileRow;
use nodh_index::store::tags;
use std::collections::HashMap;
use std::io::Write;

/// Lists a flow's tracked entries.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if the flow is unknown, or
/// [`nodh_core::NodhError::Catalog`] if the query fails.
pub fn run(args: &LsArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let rows = nodh_engine::ls::list(&conn, &args.flow, args.prefix.as_deref(), None)?;

    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let tag_map = tags::list_for_files(&conn, &ids)?;

    let mut out = std::io::stdout().lock();
    match format_for(global.json, args.format) {
        OutputFormat::Human => write_human(&mut out, &rows, &tag_map),
        OutputFormat::Json => write_json(&mut out, &rows, &tag_map),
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
fn write_human(out: &mut impl Write, rows: &[FileRow], tag_map: &HashMap<i64, Vec<String>>) {
    if rows.is_empty() {
        writeln!(out, "Nothing tracked here yet.").ok();
        return;
    }

    let table: Vec<[String; 5]> = rows
        .iter()
        .map(|row| {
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
                row.rel_path.display().to_string(),
                tags_cell(tag_map, row.id),
            ]
        })
        .collect();

    write_table(out, &["KIND", "SIZE", "STATE", "PATH", "TAGS"], &table);
}

/// One object per line, for `jq`.
fn write_json(out: &mut impl Write, rows: &[FileRow], tag_map: &HashMap<i64, Vec<String>>) {
    for row in rows {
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
            r#"{{"path":{},"kind":{},"size":{},"state":{},"offloaded":{},"link_target":{},"tags":[{}]}}"#,
            json_path(&row.rel_path),
            json_string(kind_label(row.kind)),
            row.meta.size,
            json_string(state_label(row.state)),
            row.meta_offloaded,
            row.link_target
                .as_deref()
                .map_or_else(|| "null".to_owned(), json_path),
            tags,
        )
        .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodh_core::meta::FileState;

    #[test]
    fn labels_are_exhaustive_and_stable() {
        // Scripts grep for these, so a rename is a breaking change and a new variant
        // must not silently render as something else.
        for kind in [
            EntryKind::File,
            EntryKind::Dir,
            EntryKind::Symlink,
            EntryKind::Fifo,
            EntryKind::Socket,
            EntryKind::Device,
        ] {
            assert!(!kind_label(kind).is_empty());
        }
        assert_eq!(kind_label(EntryKind::Symlink), "link");
        assert_eq!(state_label(FileState::DeletedFromSource), "gone");
    }
}
