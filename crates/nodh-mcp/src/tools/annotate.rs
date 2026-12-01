//! Tags and notes on tracked entries.
//!
//! They live in the local index only. Nothing here reads or writes the source or the
//! destination.

use crate::server::{NodhServer, validated};
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use validator::Validate;

/// Arguments for tools that act on one tracked entry.
#[derive(Debug, Deserialize, JsonSchema, Validate)]
pub struct EntryArgs {
    /// Name of the flow that tracks the entry.
    #[validate(length(min = 1, max = 255))]
    pub flow: String,
    /// Path of the entry, relative to the flow's source root.
    #[validate(length(min = 1, max = 4096))]
    pub path: String,
}

/// Result of the `list_tags` tool.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TagList {
    /// Tags on the entry, sorted.
    pub tags: Vec<String>,
}

/// Result of the `show_note` tool.
#[derive(Debug, Serialize, JsonSchema)]
pub struct NoteInfo {
    /// The note. Null if the entry has none.
    pub note: Option<String>,
}

#[tool_router(router = annotate_router, vis = "pub(crate)")]
impl NodhServer {
    /// Lists the tags on one tracked entry.
    #[tool(
        description = "List the tags on one tracked file or folder.",
        annotations(
            title = "List tags",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_tags(
        &self,
        Parameters(args): Parameters<EntryArgs>,
    ) -> Result<Json<TagList>, CallToolResult> {
        let args = validated(args)?;
        let tags = self
            .with_db(move |conn| {
                nodh_engine::tags::list(conn, &args.flow, &PathBuf::from(&args.path))
            })
            .await?;
        Ok(Json(TagList { tags }))
    }

    /// Shows the note on one tracked entry.
    #[tool(
        description = "Show the note on one tracked file or folder. The note is null \
if there is none.",
        annotations(
            title = "Show note",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn show_note(
        &self,
        Parameters(args): Parameters<EntryArgs>,
    ) -> Result<Json<NoteInfo>, CallToolResult> {
        let args = validated(args)?;
        let note = self
            .with_db(move |conn| {
                nodh_engine::notes::show(conn, &args.flow, &PathBuf::from(&args.path))
            })
            .await?;
        Ok(Json(NoteInfo { note }))
    }
}
