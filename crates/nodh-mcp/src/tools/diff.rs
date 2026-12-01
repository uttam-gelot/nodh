//! The `diff` tool: what the next backup of a flow would copy.
//!
//! Runs the real backup in dry-run mode, like `nodh diff`. The two can only agree
//! about what a run would do if they are the same code.

use crate::server::{NodhServer, validated};
use nodh_engine::backup::{self, Action, Event, Observer, Overrides};
use nodh_engine::flows;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::{Deserialize, Serialize};
use validator::Validate;

const DEFAULT_LIMIT: u32 = 100;

/// Arguments for the `diff` tool.
#[derive(Debug, Deserialize, JsonSchema, Validate)]
pub struct DiffArgs {
    /// Name of the flow.
    #[validate(length(min = 1, max = 255))]
    pub flow: String,
    /// Maximum number of changed paths to list. The counts always cover every
    /// entry. Default 100.
    #[serde(default)]
    #[validate(range(min = 1, max = 1000))]
    pub limit: Option<u32>,
}

/// Result of the `diff` tool.
#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct DiffReport {
    /// The flow that was compared.
    pub flow: String,
    /// Entries the next run would copy: new, changed, replaced, or retried after a
    /// failure.
    pub to_copy: u64,
    /// Bytes the next run would copy.
    pub bytes_to_copy: u64,
    /// Entries whose content matches but whose permissions or attributes changed.
    pub metadata_only: u64,
    /// Entries that match the backup.
    pub unchanged: u64,
    /// Entries removed from the source since the last run.
    pub gone_from_source: u64,
    /// Entries the source could not read. The next run would fail on them too.
    pub unreadable: u64,
    /// Changed entries, up to `limit`.
    pub changes: Vec<Change>,
    /// True if more entries changed than `changes` lists.
    pub truncated: bool,
}

/// One entry that would change.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Change {
    /// Path relative to the flow's source root.
    pub path: String,
    /// `new`, `changed`, `replace` (now a different kind of entry), `meta`
    /// (metadata only), `retry` (failed last time), or `gone` (removed from the
    /// source).
    pub change: String,
}

/// Collects the changed paths of a dry run, up to a limit.
struct Collect {
    limit: usize,
    changes: Vec<Change>,
    truncated: bool,
    unreadable: u64,
}

impl Collect {
    fn push(&mut self, path: &std::path::Path, change: &str) {
        if self.changes.len() < self.limit {
            self.changes.push(Change {
                path: path.display().to_string(),
                change: change.to_owned(),
            });
        } else {
            self.truncated = true;
        }
    }
}

impl Observer for Collect {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Entry { action, entry } if *action != Action::Skip => {
                self.push(&entry.rel_path, action.label());
            }
            Event::Deleted { rel_path } => self.push(rel_path, "gone"),
            Event::Failed { .. } => self.unreadable += 1,
            _ => {}
        }
    }
}

#[tool_router(router = diff_router, vis = "pub(crate)")]
impl NodhServer {
    /// Shows what the next backup would copy, without copying anything.
    #[tool(
        description = "Show what the next backup of a flow would copy, without \
copying anything. The tool reads the source folder and compares it with the index, so \
it can take a while on a large source. It does not need the destination drive.",
        annotations(
            title = "Preview next backup",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn diff(
        &self,
        Parameters(args): Parameters<DiffArgs>,
    ) -> Result<Json<DiffReport>, CallToolResult> {
        let args = validated(args)?;
        let limit = args.limit.unwrap_or(DEFAULT_LIMIT) as usize;
        let report = self
            .with_db(move |conn| {
                let detail = flows::get(conn, &args.flow)?;
                let overrides = Overrides {
                    dry_run: true,
                    ..Overrides::default()
                };
                let opts =
                    backup::resolve_options(conn, detail.id, detail.flow.dst_id, &overrides)?;
                let mut collect = Collect {
                    limit,
                    changes: Vec::new(),
                    truncated: false,
                    unreadable: 0,
                };
                // Not cancellable: a dry run writes nothing, so stopping it early would
                // only give an answer that is quietly incomplete.
                let summary = backup::run(
                    conn,
                    &args.flow,
                    &opts,
                    &nodh_core::Cancel::new(),
                    &mut collect,
                )?;
                Ok(DiffReport {
                    flow: summary.flow.clone(),
                    to_copy: summary.files_copied + summary.dirs + summary.symlinks,
                    bytes_to_copy: summary.bytes_copied,
                    metadata_only: summary.meta_only,
                    unchanged: summary.skipped,
                    gone_from_source: summary.deleted,
                    unreadable: collect.unreadable,
                    changes: collect.changes,
                    truncated: collect.truncated,
                })
            })
            .await?;
        Ok(Json(report))
    }
}
