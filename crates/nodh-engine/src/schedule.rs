//! Which flows a scheduled backup should start now.
//!
//! The schedule is the `backup_every_hours` setting
//! ([`nodh_core::settings::KEY_BACKUP_EVERY_HOURS`]), read at flow scope, then the
//! destination location, then global. Nothing here starts a backup or talks to the
//! operating system: `nodh schedule run-due` asks [`all`] which flows are due and runs
//! them, and the job the operating system starts once an hour is that command.

use crate::flows::{self, FlowDetail};
use nodh_core::{Location, LocationKind, Result, time};
use nodh_index::Connection;
use nodh_index::location_file;
use nodh_index::store::{runs, settings};

/// Seconds in one hour of the `backup_every_hours` interval.
const HOUR_SECS: u64 = 3_600;

/// One flow's schedule, read at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowSchedule {
    /// The flow's name.
    pub flow_name: String,
    /// Hours between backups, or `None` when the schedule is off.
    pub every_hours: Option<u32>,
    /// When the last backup that ran to its end started (see
    /// [`runs::last_backup_attempt_at`]).
    pub last_attempt_at: Option<String>,
    /// When the next scheduled backup is due, in Unix seconds. `None` when the schedule
    /// is off. A time at or before now means the backup is due now.
    pub next_due_secs: Option<u64>,
    /// Whether the source and the destination can be read now.
    ///
    /// A drive that is not plugged in is the usual reason for `false`. A due flow that
    /// is not present is skipped, not run: the run could only fail.
    pub present: bool,
}

impl FlowSchedule {
    /// Whether a scheduled backup of this flow should start at `now_secs`.
    #[must_use]
    pub fn should_run(&self, now_secs: u64) -> bool {
        self.present && self.next_due_secs.is_some_and(|due| due <= now_secs)
    }
}

/// The `backup_every_hours` interval that applies to `detail`, or `None` when off.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::Catalog`] if the settings cannot be read, or
/// [`nodh_core::NodhError::Validation`] for a bad stored value.
pub fn every_hours(conn: &Connection, detail: &FlowDetail) -> Result<Option<u32>> {
    settings::resolve(
        conn,
        nodh_core::settings::KEY_BACKUP_EVERY_HOURS,
        Some(detail.id),
        Some(detail.flow.dst_id),
    )?
    .map_or(Ok(None), |raw| {
        nodh_core::settings::parse_backup_every_hours(&raw)
    })
}

/// The schedule of one flow, as the catalog and the disks show it now.
///
/// # Errors
///
/// As [`every_hours`], or [`nodh_core::NodhError::Catalog`] if the runs cannot be read.
pub fn of(conn: &Connection, detail: &FlowDetail) -> Result<FlowSchedule> {
    let every_hours = every_hours(conn, detail)?;
    let last_attempt_at = runs::last_backup_attempt_at(conn, detail.id)?;
    let next_due_secs = every_hours.map(|hours| {
        last_attempt_at
            .as_deref()
            .and_then(time::parse_rfc3339)
            .map_or(0, |last| last + u64::from(hours) * HOUR_SECS)
    });
    Ok(FlowSchedule {
        flow_name: detail.flow.name.clone(),
        every_hours,
        last_attempt_at,
        next_due_secs,
        present: is_present(&detail.src) && is_destination_present(&detail.dst),
    })
}

/// The schedule of every flow, in the order [`flows::list`] gives.
///
/// # Errors
///
/// As [`of`]. One flow with a bad stored value fails the whole list, the same as
/// `nodh settings` would report it.
pub fn all(conn: &Connection) -> Result<Vec<FlowSchedule>> {
    flows::list(conn)?
        .iter()
        .map(|detail| of(conn, detail))
        .collect()
}

/// Whether a source location can be read now.
///
/// An S3 location counts as present: a network check here would slow every hourly run,
/// and the backup reports an unreachable bucket itself.
fn is_present(location: &Location) -> bool {
    match location.kind {
        LocationKind::Local => location.path.is_dir(),
        LocationKind::S3 => true,
    }
}

/// Whether a destination location can be written now.
///
/// A local destination must still hold the `.nodh/location.json` its flow wrote. An empty
/// mount point, which a Linux system can leave when a drive is unplugged, is a folder
/// that exists, and a backup into it would fill the system disk.
fn is_destination_present(location: &Location) -> bool {
    match location.kind {
        LocationKind::Local => location_file::exists(&location.path),
        LocationKind::S3 => true,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::locations;
    use crate::locations::tests::TempDir;

    const NOW: u64 = 1_800_000_000;

    /// A catalog with one local flow, `nightly`, from `src` to `dst`.
    struct Fixture {
        dir: TempDir,
        conn: Connection,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let dir = TempDir::new(&format!("schedule-{tag}"));
            let mut conn = nodh_index::open(&dir.0.join("nodh.sqlite")).unwrap();
            nodh_index::migrate(&mut conn).unwrap();
            for name in ["src", "dst"] {
                locations::add(&conn, &locations::tests::request(&dir.sub(name), Some(name)))
                    .unwrap();
            }
            flows::add(
                &conn,
                &flows::AddRequest {
                    from: "src".to_owned(),
                    to: "dst".to_owned(),
                    name: Some("nightly".to_owned()),
                    prefix: None,
                    excludes: Vec::new(),
                },
            )
            .unwrap();
            Self { dir, conn }
        }

        fn detail(&self) -> FlowDetail {
            flows::get(&self.conn, "nightly").unwrap()
        }

        fn set(&self, location_id: Option<i64>, flow_id: Option<i64>, value: &str) {
            settings::set(
                &self.conn,
                location_id,
                flow_id,
                nodh_core::settings::KEY_BACKUP_EVERY_HOURS,
                value,
            )
            .unwrap();
        }

        fn backup(&self, status: &str, secs: u64) {
            let at = time::format_rfc3339(secs);
            let id = runs::start(&self.conn, self.detail().id, "host", &at).unwrap();
            runs::finish(&self.conn, id, status, &at, 0, 0).unwrap();
        }

        fn schedule(&self) -> FlowSchedule {
            of(&self.conn, &self.detail()).unwrap()
        }
    }

    #[test]
    fn with_no_setting_the_schedule_is_off() {
        let fx = Fixture::new("off");
        let schedule = fx.schedule();
        assert_eq!(schedule.every_hours, None);
        assert_eq!(schedule.next_due_secs, None);
        assert!(!schedule.should_run(NOW));
    }

    #[test]
    fn a_flow_that_never_ran_is_due_at_once() {
        let fx = Fixture::new("never");
        fx.set(None, None, "24");
        let schedule = fx.schedule();
        assert_eq!(schedule.every_hours, Some(24));
        assert!(schedule.should_run(NOW));
    }

    #[test]
    fn the_interval_counts_from_the_last_attempt_that_ran_to_its_end() {
        let fx = Fixture::new("interval");
        fx.set(None, None, "24");
        fx.backup(runs::STATUS_FAILED, NOW - 23 * HOUR_SECS);
        assert!(!fx.schedule().should_run(NOW));

        let fx = Fixture::new("interval-due");
        fx.set(None, None, "24");
        fx.backup(runs::STATUS_COMPLETE, NOW - 24 * HOUR_SECS);
        assert_eq!(fx.schedule().next_due_secs, Some(NOW));
        assert!(fx.schedule().should_run(NOW));
    }

    #[test]
    fn a_stopped_run_does_not_reset_the_interval() {
        let fx = Fixture::new("stopped");
        fx.set(None, None, "24");
        fx.backup(runs::STATUS_COMPLETE, NOW - 30 * HOUR_SECS);
        fx.backup(runs::STATUS_INTERRUPTED, NOW - HOUR_SECS);
        assert!(fx.schedule().should_run(NOW));
    }

    #[test]
    fn the_flow_scope_wins_over_the_destination_and_global() {
        let fx = Fixture::new("scopes");
        let detail = fx.detail();
        fx.set(None, None, "1");
        fx.set(Some(detail.flow.dst_id), None, "6");
        assert_eq!(fx.schedule().every_hours, Some(6));
        fx.set(None, Some(detail.id), "off");
        assert_eq!(fx.schedule().every_hours, None);
    }

    #[test]
    fn a_destination_without_its_nodh_folder_is_not_present() {
        let fx = Fixture::new("absent");
        fx.set(None, None, "1");
        assert!(fx.schedule().present);

        std::fs::remove_file(location_file::manifest_path(&fx.dir.0.join("dst"))).unwrap();
        let schedule = fx.schedule();
        assert!(!schedule.present);
        assert!(!schedule.should_run(NOW));
    }

    #[test]
    fn a_missing_source_folder_is_not_present() {
        let fx = Fixture::new("no-src");
        std::fs::remove_dir_all(fx.dir.0.join("src")).unwrap();
        assert!(!fx.schedule().present);
    }

    #[test]
    fn all_lists_every_flow() {
        let fx = Fixture::new("all");
        let list = all(&fx.conn).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].flow_name, "nightly");
    }
}
