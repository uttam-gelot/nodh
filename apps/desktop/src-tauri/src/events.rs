/// Names for events emitted by the native application.
pub mod names {
    /// Event emitted when a long-running operation reports progress.
    pub const OPERATION_PROGRESS: &str = "operation-progress";
    /// Event emitted when closing would interrupt active work.
    pub const CLOSE_REQUESTED: &str = "lifecycle-close-requested";
}

/// Shared event data for a future operation progress stream.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OperationProgress {
    /// Stable operation identifier.
    pub operation_id: String,
    /// Stable Flow id associated with this operation.
    pub flow_id: i64,
    /// Human-readable phase name.
    pub phase: String,
    /// Files handled so far.
    pub files_done: u64,
    /// Files discovered so far.
    pub files_known: u64,
    /// Bytes durable at the destination so far.
    pub bytes_done: u64,
    /// Bytes discovered as needing copy so far.
    pub bytes_known: u64,
    /// Whether discovered byte and file counts are final totals.
    pub total_known: bool,
    /// Optional completed percentage.
    pub percent: Option<u8>,
    /// Optional current path or latest path worth naming.
    pub current_path: Option<String>,
}

/// Payload for the close confirmation event.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CloseRequested {
    /// Number of active operations that could be interrupted.
    pub active_operations: usize,
}
