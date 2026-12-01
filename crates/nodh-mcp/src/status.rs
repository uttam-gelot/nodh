//! The `status` tool: each flow's last run, what is left, and whether it is stale.
//!
//! These types are the tool's public contract. Their JSON Schema is the tool's
//! `outputSchema`, so a field rename here is a breaking change for every client
//! prompt that reads it. They are kept apart from the engine's [`Status`] so an
//! engine refactor does not change what an AI client sees.

use nodh_engine::status::Status;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

/// Arguments for the `status` tool.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct StatusArgs {
    /// Name of one flow. Leave it out to get every flow.
    #[serde(default)]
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
