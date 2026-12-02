//! `nodh devices` — list mounted volumes and show which hold a registered backup.

use crate::cli::{GlobalArgs, ListArgs, OutputFormat};
use crate::config::Config;
use crate::output::{self, format_for};
use nodh_core::Result;
use nodh_engine::devices::{self, DeviceReport, Marker};
use std::io::Write;

/// Lists every mounted volume and what `nodh` knows about it.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::Destination`] if the scan root cannot be listed, or
/// [`nodh_core::NodhError::Catalog`] if a catalog lookup fails partway through.
pub fn run(args: &ListArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let reports = devices::list(&conn, config.volumes_dir.as_deref())?;
    let mut out = std::io::stdout().lock();

    match format_for(global.json, args.format) {
        OutputFormat::Json => {
            for report in &reports {
                writeln!(out, "{}", to_json(report)).ok();
            }
        }
        OutputFormat::Human => {
            if reports.is_empty() {
                match &config.volumes_dir {
                    Some(dir) => writeln!(out, "No volumes mounted under {}.", dir.display()),
                    None => writeln!(out, "No volumes mounted."),
                }
                .ok();
                return Ok(());
            }
            let table: Vec<[String; 5]> = reports.iter().map(row).collect();
            output::write_table(
                &mut out,
                &["MOUNT", "STATE", "LOCATION", "GENERATION", "VOLUME ID"],
                &table,
            );
        }
    }
    Ok(())
}

/// What to call this report in the table/JSON `state` column.
fn state_label(report: &DeviceReport) -> &'static str {
    match (&report.marker, &report.registered) {
        (Marker::Absent, _) => "unmarked",
        (Marker::Unreadable(_), _) => "corrupt",
        (Marker::Present(_), None) => "orphaned",
        (Marker::Present(_), Some(_)) => "registered",
    }
}

/// Whether the catalog's recorded volume id agrees with what was just probed.
fn volume_id_label(report: &DeviceReport) -> &'static str {
    let Some(row) = &report.registered else {
        return "-";
    };
    match (&row.location.volume_id, &report.probed_volume_id) {
        (Some(_), Some(_)) if report.volume_id_mismatch() => "mismatch",
        (Some(_), Some(_)) => "match",
        _ => "unknown",
    }
}

fn row(report: &DeviceReport) -> [String; 5] {
    [
        report.mount_path.display().to_string(),
        state_label(report).to_owned(),
        report
            .registered
            .as_ref()
            .map_or_else(|| "-".to_owned(), |r| r.location.name.clone()),
        report
            .registered
            .as_ref()
            .map_or_else(|| "-".to_owned(), |r| r.generation.to_string()),
        volume_id_label(report).to_owned(),
    ]
}

/// Renders one device report as a single JSON object.
///
/// `location_uuid` prefers the catalog row's own uuid, falling back to the one an
/// *unmatched* marker claims — worth surfacing even with no catalog row, since "why
/// doesn't this match?" is the first question an orphaned drive raises.
fn to_json(report: &DeviceReport) -> String {
    let (location_uuid, location_name, generation, catalog_volume_id) = match &report.registered {
        Some(row) => (
            Some(row.location.uuid.clone()),
            Some(row.location.name.clone()),
            Some(row.generation),
            row.location.volume_id.clone(),
        ),
        None => (None, None, None, None),
    };
    let marker_uuid = match &report.marker {
        Marker::Present(manifest) => Some(manifest.location_uuid.clone()),
        Marker::Absent | Marker::Unreadable(_) => None,
    };

    format!(
        "{{\"mount_path\":{},\"state\":{},\"location_uuid\":{},\"location_name\":{},\
         \"generation\":{},\"catalog_volume_id\":{},\"probed_volume_id\":{},\
         \"volume_id_status\":{}}}",
        output::json_path(&report.mount_path),
        output::json_string(state_label(report)),
        location_uuid
            .or(marker_uuid)
            .as_deref()
            .map_or_else(|| "null".to_owned(), output::json_string),
        location_name
            .as_deref()
            .map_or_else(|| "null".to_owned(), output::json_string),
        generation.map_or_else(|| "null".to_owned(), |g| g.to_string()),
        catalog_volume_id
            .as_deref()
            .map_or_else(|| "null".to_owned(), output::json_string),
        report
            .probed_volume_id
            .as_deref()
            .map_or_else(|| "null".to_owned(), output::json_string),
        output::json_string(volume_id_label(report)),
    )
}
