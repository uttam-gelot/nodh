//! The `status` tool: each flow's last run, what is left, and whether it is stale.
//!
//! These types are the tool's public contract. Their JSON Schema is the tool's
//! `outputSchema`, so a field rename here is a breaking change for every client
//! prompt that reads it. They are kept apart from the engine's [`Status`] so an
//! engine refactor does not change what an AI client sees.

use crate::server::NodhServer;
use nodh_engine::status::{self, Status};
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::{Deserialize, Serialize};
use validator::Validate;

/// Arguments for the `status` tool.
#[derive(Debug, Default, Deserialize, JsonSchema, Validate)]
pub struct StatusArgs {
    /// Name of one flow. Leave it out to get every flow.
    #[serde(default)]
    #[validate(length(min = 1, max = 255))]
    pub flow: Option<String>,
}

/// Result of the `status` tool.
///
/// An object rather than a bare list: MCP `structuredContent` must be a JSON object.
#[derive(Debug, Serialize, JsonSchema)]
pub struct StatusReport {
    /// One entry per flow, in creation order. Empty when no flow exists.
    pub flows: Vec<FlowStatus>,
}

/// The state of one flow.
#[derive(Debug, Serialize, JsonSchema)]
pub struct FlowStatus {
    /// The flow's name.
    pub flow: String,
    /// Name of the source location.
    pub source: String,
    /// Name of the destination location.
    pub destination: String,
    /// When the last complete run finished, RFC 3339. Null if no run completed.
    pub last_complete: Option<String>,
    /// Seconds since the last complete run. Null if no run completed.
    pub age_secs: Option<u64>,
    /// True if no run completed in the last 7 days, or no run ever completed.
    pub stale: bool,
    /// True if the last run stopped before it finished, for example because its
    /// process was killed.
    pub interrupted: bool,
    /// Number of files and directories the flow tracks.
    pub files: i64,
    /// Number of tracked entries that are not yet copied.
    pub outstanding: i64,
    /// Number of tracked entries whose last copy failed.
    pub failed: i64,
    /// Number of tracked entries removed from the source after backup.
    pub deleted_from_source: i64,
    /// Total size in bytes of the tracked files that still exist at the source.
    pub bytes: i64,
}

impl From<&Status> for FlowStatus {
    fn from(s: &Status) -> Self {
        Self {
            flow: s.flow.clone(),
            source: s.src.clone(),
            destination: s.dst.clone(),
            last_complete: s.last_complete.clone(),
            age_secs: s.age_secs(),
            stale: s.is_stale(),
            interrupted: s.was_interrupted(),
            files: s.counts.total(),
            outstanding: s.counts.outstanding(),
            failed: s.counts.failed,
            deleted_from_source: s.counts.deleted_from_source,
            bytes: s.bytes,
        }
    }
}

#[tool_router(router = status_router, vis = "pub(crate)")]
impl NodhServer {
    /// Reports each flow's last complete run, what is left to copy, and whether it
    /// is stale.
    #[tool(
        description = "Get the backup status of one flow or of every flow. For each \
flow, the result gives the last complete run, the number of files not yet copied, \
the number of failed files, and whether the backup is stale (no complete run in 7 \
days). This tool reads the local index only. It does not need the destination drive.",
        annotations(
            title = "Backup status",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn status(
        &self,
        Parameters(args): Parameters<StatusArgs>,
    ) -> Result<Json<StatusReport>, CallToolResult> {
        let args = crate::server::validated(args)?;
        let report = self
            .with_db(move |conn| {
                let statuses = match &args.flow {
                    Some(name) => vec![status::of(conn, name)?],
                    None => status::all(conn)?,
                };
                Ok(StatusReport {
                    flows: statuses.iter().map(FlowStatus::from).collect(),
                })
            })
            .await?;
        Ok(Json(report))
    }
}
