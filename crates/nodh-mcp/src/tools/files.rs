//! Tools that read the entries a flow tracks: `ls` and `find`.
//!
//! Results are capped. A flow can track millions of entries, and a reply that size
//! would fill the model's context. Each list says when it was cut short, so the model
//! can narrow the query instead of assuming it saw everything.

use crate::server::{NodhServer, validated};
use nodh_core::Result as NodhResult;
use nodh_core::meta::EntryKind;
use nodh_engine::find::{FindHit, FindOptions};
use nodh_index::store::files::SortField;
use nodh_index::store::tags;
use nodh_index::{Connection, FileRow};
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use validator::Validate;

const LS_DEFAULT_LIMIT: u32 = 200;
const FIND_DEFAULT_LIMIT: u32 = 50;

/// Arguments for the `ls` tool.
#[derive(Debug, Deserialize, JsonSchema, Validate)]
pub struct LsArgs {
    /// Name of the flow.
    #[validate(length(min = 1, max = 255))]
    pub flow: String,
    /// Folder inside the source, relative to the source root, for example
    /// `Documents/tax`. Leave it out to list from the root.
    #[serde(default)]
    #[validate(length(max = 4096))]
    pub prefix: Option<String>,
    /// Maximum number of entries to return. Default 200.
    #[serde(default)]
    #[validate(range(min = 1, max = 1000))]
    pub limit: Option<u32>,
}

/// The kinds of entry a flow tracks.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum KindArg {
    /// A regular file.
    File,
    /// A directory.
    Dir,
    /// A symbolic link.
    Link,
    /// A named pipe.
    Fifo,
    /// A unix domain socket.
    Socket,
    /// A device node.
    Device,
}

impl From<KindArg> for EntryKind {
    fn from(kind: KindArg) -> Self {
        match kind {
            KindArg::File => Self::File,
            KindArg::Dir => Self::Dir,
            KindArg::Link => Self::Symlink,
            KindArg::Fifo => Self::Fifo,
            KindArg::Socket => Self::Socket,
            KindArg::Device => Self::Device,
        }
    }
}

/// How `find` orders its results.
#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SortArg {
    /// By path.
    #[default]
    Name,
    /// By size in bytes.
    Size,
    /// By modification time.
    Mtime,
    /// By entry kind.
    Kind,
    /// By backup state.
    State,
}

impl From<SortArg> for SortField {
    fn from(sort: SortArg) -> Self {
        match sort {
            SortArg::Name => Self::Name,
            SortArg::Size => Self::Size,
            SortArg::Mtime => Self::Mtime,
            SortArg::Kind => Self::Kind,
            SortArg::State => Self::State,
        }
    }
}

/// Arguments for the `find` tool. Every filter is optional, and all given filters
/// must match.
#[derive(Debug, Default, Deserialize, JsonSchema, Validate)]
pub struct FindArgs {
    /// Text the path must contain, ignoring case.
    #[serde(default)]
    #[validate(length(min = 1, max = 4096))]
    pub query: Option<String>,
    /// Search one flow only. Leave it out to search every flow.
    #[serde(default)]
    #[validate(length(min = 1, max = 255))]
    pub flow: Option<String>,
    /// Entry kinds to include. Leave it out to include every kind.
    #[serde(default)]
    pub kinds: Vec<KindArg>,
    /// Smallest size in bytes.
    #[serde(default)]
    pub min_size: Option<u64>,
    /// Largest size in bytes.
    #[serde(default)]
    pub max_size: Option<u64>,
    /// Tags the entry must have, all of them.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Text the entry's note must contain.
    #[serde(default)]
    #[validate(length(min = 1, max = 4096))]
    pub note_contains: Option<String>,
    /// Sort order. Default `name`.
    #[serde(default)]
    pub sort: SortArg,
    /// Sort from largest to smallest.
    #[serde(default)]
    pub descending: bool,
    /// Maximum number of entries to return. Default 50.
    #[serde(default)]
    #[validate(range(min = 1, max = 500))]
    pub limit: Option<u32>,
}

/// A list of tracked entries.
#[derive(Debug, Serialize, JsonSchema)]
pub struct EntryList {
    /// The entries, in the order asked for.
    pub entries: Vec<EntryInfo>,
    /// True if more entries matched than `limit` allowed. Narrow the query, or ask
    /// for a larger limit, to see the rest.
    pub truncated: bool,
}

/// One tracked file or directory.
#[derive(Debug, Serialize, JsonSchema)]
pub struct EntryInfo {
    /// Name of the flow that tracks it.
    pub flow: String,
    /// Name of the flow's destination Location: the drive or bucket the copy is on.
    pub destination: String,
    /// Path relative to the flow's source root.
    pub path: String,
    /// `file`, `dir`, `link`, `fifo`, `socket` or `device`.
    pub kind: String,
    /// Size in bytes. Null for anything but a file.
    pub size: Option<u64>,
    /// `pending`, `copying`, `copied`, `verified`, `failed`, or `gone` (removed from
    /// the source after backup).
    pub state: String,
    /// Tags on the entry.
    pub tags: Vec<String>,
}

/// Builds entries for `rows`, with their tags, keeping at most `limit`.
fn entries<'a>(
    conn: &Connection,
    rows: impl IntoIterator<Item = (&'a str, &'a str, &'a FileRow)>,
    limit: u32,
) -> NodhResult<EntryList> {
    let rows: Vec<_> = rows.into_iter().collect();
    let truncated = rows.len() > limit as usize;
    let rows = &rows[..rows.len().min(limit as usize)];
    let ids: Vec<i64> = rows.iter().map(|(_, _, row)| row.id).collect();
    let mut tag_map = tags::list_for_files(conn, &ids)?;
    let entries = rows
        .iter()
        .map(|(flow, destination, row)| EntryInfo {
            flow: (*flow).to_owned(),
            destination: (*destination).to_owned(),
            path: row.rel_path.display().to_string(),
            kind: row.kind.label().to_owned(),
            size: (row.kind == EntryKind::File).then_some(row.meta.size),
            state: row.state.label().to_owned(),
            tags: tag_map.remove(&row.id).unwrap_or_default(),
        })
        .collect();
    Ok(EntryList { entries, truncated })
}

#[tool_router(router = files_router, vis = "pub(crate)")]
impl NodhServer {
    /// Lists what a flow tracks under a folder.
    #[tool(
        description = "List the files and folders a flow tracks, with the backup state \
of each. Give `prefix` to list one folder. This tool reads the local index only. It \
does not need the destination drive.",
        annotations(
            title = "List tracked files",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn ls(
        &self,
        Parameters(args): Parameters<LsArgs>,
    ) -> Result<Json<EntryList>, CallToolResult> {
        let args = validated(args)?;
        let limit = args.limit.unwrap_or(LS_DEFAULT_LIMIT);
        let list = self
            .with_db(move |conn| {
                let prefix = args.prefix.as_deref().map(PathBuf::from);
                let destination = nodh_engine::flows::get(conn, &args.flow)?.dst.name;
                let rows = nodh_engine::ls::list(
                    conn,
                    &args.flow,
                    prefix.as_deref(),
                    Some(i64::from(limit) + 1),
                )?;
                entries(
                    conn,
                    rows.iter()
                        .map(|row| (args.flow.as_str(), destination.as_str(), row)),
                    limit,
                )
            })
            .await?;
        Ok(Json(list))
    }

    /// Searches tracked entries across flows.
    #[tool(
        description = "Search the files and folders that nodh tracks, in one flow or \
in every flow. Filter by text in the path, kind, size, tags, or note text, and sort the \
result. This tool reads the local index only.",
        annotations(
            title = "Find tracked files",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn find(
        &self,
        Parameters(args): Parameters<FindArgs>,
    ) -> Result<Json<EntryList>, CallToolResult> {
        let args = validated(args)?;
        let limit = args.limit.unwrap_or(FIND_DEFAULT_LIMIT);
        let list = self
            .with_db(move |conn| {
                let opts = FindOptions {
                    flow: args.flow.as_deref(),
                    query: args.query.as_deref(),
                    kinds: args.kinds.iter().map(|k| EntryKind::from(*k)).collect(),
                    min_size: args.min_size,
                    max_size: args.max_size,
                    sort: args.sort.into(),
                    descending: args.descending,
                    limit: Some(i64::from(limit) + 1),
                    tags: args.tags.clone(),
                    note_contains: args.note_contains.as_deref(),
                };
                let hits: Vec<FindHit> = nodh_engine::find::search(conn, &opts)?;
                entries(
                    conn,
                    hits.iter()
                        .map(|hit| (hit.flow_name.as_str(), hit.destination.as_str(), &hit.row)),
                    limit,
                )
            })
            .await?;
        Ok(Json(list))
    }
}
