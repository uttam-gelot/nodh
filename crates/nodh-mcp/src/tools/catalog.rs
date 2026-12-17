//! Tools that list what the catalog knows: flows, locations, and mounted volumes.

use crate::server::NodhServer;
use nodh_engine::devices::{self, DeviceReport, Marker};
use nodh_engine::flows::{self, FlowDetail};
use nodh_engine::locations;
use nodh_index::LocationRow;
use rmcp::handler::server::wrapper::Json;
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Serialize;

/// Result of the `list_flows` tool.
#[derive(Debug, Serialize, JsonSchema)]
pub struct FlowList {
    /// Every registered flow, in creation order.
    pub flows: Vec<FlowInfo>,
}

/// One source and destination pair.
#[derive(Debug, Serialize, JsonSchema)]
pub struct FlowInfo {
    /// The flow's name. Other tools take this as `flow`.
    pub name: String,
    /// Name of the source location.
    pub source: String,
    /// Path of the source location.
    pub source_path: String,
    /// Name of the destination location.
    pub destination: String,
    /// Path of the destination location, or the label its bucket was registered under.
    pub destination_path: String,
    /// Folder inside the destination that holds this flow's copy.
    pub destination_prefix: String,
    /// Glob patterns this flow never copies.
    pub excludes: Vec<String>,
}

impl From<&FlowDetail> for FlowInfo {
    fn from(d: &FlowDetail) -> Self {
        Self {
            name: d.flow.name.clone(),
            source: d.src.name.clone(),
            source_path: d.src.path.display().to_string(),
            destination: d.dst.name.clone(),
            destination_path: d.dst.path.display().to_string(),
            destination_prefix: d.flow.dest_prefix.display().to_string(),
            excludes: d.flow.excludes.clone(),
        }
    }
}

/// Result of the `list_locations` tool.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LocationList {
    /// Every registered location, in creation order.
    pub locations: Vec<LocationInfo>,
}

/// One place nodh can read from or write to.
///
/// Leaves out S3 settings. They name the environment variables that hold the keys,
/// and the model has no use for them.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LocationInfo {
    /// The location's name.
    pub name: String,
    /// `local` for a mounted folder, `s3` for a bucket.
    pub kind: String,
    /// Folder path, or the label a bucket was registered under.
    pub path: String,
    /// When nodh last measured what the filesystem can store. Null if never.
    pub probed_at: Option<String>,
}

impl From<&LocationRow> for LocationInfo {
    fn from(row: &LocationRow) -> Self {
        let loc = &row.location;
        Self {
            name: loc.name.clone(),
            kind: loc.kind.as_str().to_owned(),
            path: loc.path.display().to_string(),
            probed_at: loc.probed_at.clone(),
        }
    }
}

/// Result of the `devices` tool.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DeviceList {
    /// One entry per mounted volume.
    pub volumes: Vec<VolumeInfo>,
}

/// One mounted volume.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VolumeInfo {
    /// Where the volume is mounted.
    pub mount_path: String,
    /// `registered`: holds a backup this index knows. `orphaned`: holds a backup
    /// this index does not know. `unmarked`: holds no backup. `corrupt`: the backup
    /// marker cannot be read.
    pub state: String,
    /// Name of the registered location on this volume. Null if none.
    pub location: Option<String>,
    /// True if the volume's ID differs from the one recorded for its location. The
    /// drive may have been reformatted or replaced.
    pub volume_id_mismatch: bool,
}

impl From<&DeviceReport> for VolumeInfo {
    fn from(r: &DeviceReport) -> Self {
        let state = match (&r.marker, &r.registered) {
            (Marker::Absent, _) => "unmarked",
            (Marker::Unreadable(_), _) => "corrupt",
            (Marker::Present(_), None) => "orphaned",
            (Marker::Present(_), Some(_)) => "registered",
        };
        Self {
            mount_path: r.mount_path.display().to_string(),
            state: state.to_owned(),
            location: r.registered.as_ref().map(|row| row.location.name.clone()),
            volume_id_mismatch: r.volume_id_mismatch(),
        }
    }
}

#[tool_router(router = catalog_router, vis = "pub(crate)")]
impl NodhServer {
    /// Lists every flow with its source and destination.
    #[tool(
        description = "List every flow. A flow copies one source location to one \
destination location. The result gives the flow names that the other tools take as \
`flow`. This tool reads the local index only.",
        annotations(
            title = "List flows",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_flows(&self) -> Result<Json<FlowList>, CallToolResult> {
        let flows = self
            .with_db(|conn| Ok(flows::list(conn)?.iter().map(FlowInfo::from).collect()))
            .await?;
        Ok(Json(FlowList { flows }))
    }

    /// Lists every registered location.
    #[tool(
        description = "List every location. A location is a folder or an S3 bucket \
that nodh can copy from or to. This tool reads the local index only.",
        annotations(
            title = "List locations",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_locations(&self) -> Result<Json<LocationList>, CallToolResult> {
        let locations = self
            .with_db(|conn| {
                Ok(locations::list(conn)?
                    .iter()
                    .map(LocationInfo::from)
                    .collect())
            })
            .await?;
        Ok(Json(LocationList { locations }))
    }

    /// Lists mounted volumes and which of them hold a backup.
    #[tool(
        description = "List the volumes that are mounted now, and tell which of them \
hold a nodh backup. Use it to find out if a destination drive is plugged in before a \
backup or a verify.",
        annotations(
            title = "Mounted volumes",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn devices(&self) -> Result<Json<DeviceList>, CallToolResult> {
        let root = self.config.volumes_dir.clone();
        let volumes = self
            .with_db(move |conn| {
                Ok(devices::list(conn, root.as_deref())?
                    .iter()
                    .map(VolumeInfo::from)
                    .collect())
            })
            .await?;
        Ok(Json(DeviceList { volumes }))
    }
}
