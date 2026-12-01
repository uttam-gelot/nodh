//! Tags and notes on tracked entries.
//!
//! They live in the local index only. Nothing here reads or writes the source or the
//! destination, so the write tools are not destructive: a removed tag or note is
//! metadata the model can put back.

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

/// Arguments for `add_tag` and `remove_tag`.
#[derive(Debug, Deserialize, JsonSchema, Validate)]
pub struct TagArgs {
    /// Name of the flow that tracks the entry.
    #[validate(length(min = 1, max = 255))]
    pub flow: String,
    /// Path of the entry, relative to the flow's source root.
    #[validate(length(min = 1, max = 4096))]
    pub path: String,
    /// The tag.
    #[validate(length(min = 1, max = 255))]
    pub tag: String,
}

/// Arguments for `set_note`.
#[derive(Debug, Deserialize, JsonSchema, Validate)]
pub struct NoteArgs {
    /// Name of the flow that tracks the entry.
    #[validate(length(min = 1, max = 255))]
    pub flow: String,
    /// Path of the entry, relative to the flow's source root.
    #[validate(length(min = 1, max = 4096))]
    pub path: String,
    /// The note text. It replaces the current note.
    #[validate(length(min = 1, max = 65536))]
    pub note: String,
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

    /// Adds a tag to one tracked entry.
    #[tool(
        description = "Add a tag to one tracked file or folder. Adding a tag that the \
entry already has does nothing. Returns the tags on the entry after the change.",
        annotations(
            title = "Add tag",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn add_tag(
        &self,
        Parameters(args): Parameters<TagArgs>,
    ) -> Result<Json<TagList>, CallToolResult> {
        let args = validated(args)?;
        let tags = self
            .with_db(move |conn| {
                let path = PathBuf::from(&args.path);
                nodh_engine::tags::add(conn, &args.flow, &path, &args.tag)?;
                nodh_engine::tags::list(conn, &args.flow, &path)
            })
            .await?;
        Ok(Json(TagList { tags }))
    }

    /// Removes a tag from one tracked entry.
    #[tool(
        description = "Remove a tag from one tracked file or folder. Returns the tags \
on the entry after the change.",
        annotations(
            title = "Remove tag",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn remove_tag(
        &self,
        Parameters(args): Parameters<TagArgs>,
    ) -> Result<Json<TagList>, CallToolResult> {
        let args = validated(args)?;
        let tags = self
            .with_db(move |conn| {
                let path = PathBuf::from(&args.path);
                nodh_engine::tags::remove(conn, &args.flow, &path, &args.tag)?;
                nodh_engine::tags::list(conn, &args.flow, &path)
            })
            .await?;
        Ok(Json(TagList { tags }))
    }

    /// Sets the note on one tracked entry.
    #[tool(
        description = "Set the note on one tracked file or folder. The new text \
replaces the current note.",
        annotations(
            title = "Set note",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn set_note(
        &self,
        Parameters(args): Parameters<NoteArgs>,
    ) -> Result<Json<NoteInfo>, CallToolResult> {
        let args = validated(args)?;
        let note = self
            .with_db(move |conn| {
                let path = PathBuf::from(&args.path);
                nodh_engine::notes::set(conn, &args.flow, &path, &args.note)?;
                nodh_engine::notes::show(conn, &args.flow, &path)
            })
            .await?;
        Ok(Json(NoteInfo { note }))
    }

    /// Removes the note from one tracked entry.
    #[tool(
        description = "Remove the note from one tracked file or folder.",
        annotations(
            title = "Remove note",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn remove_note(
        &self,
        Parameters(args): Parameters<EntryArgs>,
    ) -> Result<Json<NoteInfo>, CallToolResult> {
        let args = validated(args)?;
        let note = self
            .with_db(move |conn| {
                let path = PathBuf::from(&args.path);
                nodh_engine::notes::unset(conn, &args.flow, &path)?;
                nodh_engine::notes::show(conn, &args.flow, &path)
            })
            .await?;
        Ok(Json(NoteInfo { note }))
    }
}
