//! Which flows a scheduled backup should start now.
//!
//! The schedule is the `backup_schedule` setting
//! ([`nodh_core::settings::KEY_BACKUP_SCHEDULE`]), read at flow scope, then the
//! destination location, then global. Nothing here starts a backup or talks to the
//! operating system: `nodh schedule run-due` asks [`all`] which flows are due and runs
//! them, and the job the operating system starts each hour is that command.

use crate::flows::{self, FlowDetail};
use jiff::tz::TimeZone;
use nodh_core::backup_schedule::BackupSchedule;
use nodh_core::{Location, LocationKind, Result, time};
use nodh_index::Connection;
use nodh_index::location_file;
use nodh_index::store::{runs, settings};

/// Seconds in one hour.
const HOUR_SECS: u64 = 3_600;

/// One flow's schedule, read at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowSchedule {
    /// The flow's name.
    pub flow_name: String,
    /// When the flow backs up on its own, or `None` when the schedule is off.
    pub schedule: Option<BackupSchedule>,
    /// Whether a scheduled backup waits while the computer runs on battery.
    pub skip_on_battery: bool,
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
    /// Whether the backup is due at `now_secs`, present or not.
    #[must_use]
    pub fn is_due(&self, now_secs: u64) -> bool {
        self.next_due_secs.is_some_and(|due| due <= now_secs)
    }

    /// Whether a scheduled backup of this flow should start at `now_secs`.
    #[must_use]
    pub fn should_run(&self, now_secs: u64, on_battery: bool) -> bool {
        self.present && self.is_due(now_secs) && !(on_battery && self.skip_on_battery)
    }
}

/// The `backup_schedule` that applies to `detail`, or `None` when off.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::Catalog`] if the settings cannot be read, or
/// [`nodh_core::NodhError::Validation`] for a bad stored value.
pub fn backup_schedule(conn: &Connection, detail: &FlowDetail) -> Result<Option<BackupSchedule>> {
    resolve(conn, detail, nodh_core::settings::KEY_BACKUP_SCHEDULE)?.map_or(Ok(None), |raw| {
        nodh_core::settings::parse_backup_schedule(&raw)
    })
}

fn resolve(conn: &Connection, detail: &FlowDetail, key: &str) -> Result<Option<String>> {
    settings::resolve(conn, key, Some(detail.id), Some(detail.flow.dst_id))
}

fn resolve_bool(
    conn: &Connection,
    detail: &FlowDetail,
    key: &str,
    parse: fn(&str) -> Result<bool>,
    default: bool,
) -> Result<bool> {
    resolve(conn, detail, key)?.map_or(Ok(default), |raw| parse(&raw))
}

/// The schedule of one flow, as the catalog and the disks show it now.
///
/// # Errors
///
/// As [`backup_schedule`], or [`nodh_core::NodhError::Catalog`] if the runs cannot be
/// read.
pub fn of(conn: &Connection, detail: &FlowDetail) -> Result<FlowSchedule> {
    of_at(conn, detail, time::now_secs(), &TimeZone::system())
}

fn of_at(conn: &Connection, detail: &FlowDetail, now: u64, tz: &TimeZone) -> Result<FlowSchedule> {
    use nodh_core::settings as keys;
    let schedule = backup_schedule(conn, detail)?;
    let catch_up = resolve_bool(
        conn,
        detail,
        keys::KEY_SCHEDULE_CATCH_UP,
        keys::parse_schedule_catch_up,
        true,
    )?;
    let skip_on_battery = resolve_bool(
        conn,
        detail,
        keys::KEY_SCHEDULE_SKIP_ON_BATTERY,
        keys::parse_schedule_skip_on_battery,
        false,
    )?;
    let last_attempt_at = runs::last_backup_attempt_at(conn, detail.id)?;
    let last = last_attempt_at.as_deref().and_then(time::parse_rfc3339);
    Ok(FlowSchedule {
        flow_name: detail.flow.name.clone(),
        schedule,
        skip_on_battery,
        last_attempt_at,
        next_due_secs: schedule.map(|s| next_due(s, last, now, catch_up, tz)),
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
    let now = time::now_secs();
    let tz = TimeZone::system();
    flows::list(conn)?
        .iter()
        .map(|detail| of_at(conn, detail, now, &tz))
        .collect()
}

/// When `schedule` next wants a backup, in Unix seconds, given the last attempt.
///
/// For a daily or weekly schedule, a slot that passed without a backup is due at once
/// with `catch_up`. Without it, a missed slot is due only during its own hour, so a
/// computer that was off at 21:00 waits for the next slot.
fn next_due(
    schedule: BackupSchedule,
    last: Option<u64>,
    now: u64,
    catch_up: bool,
    tz: &TimeZone,
) -> u64 {
    let (on_day, hour): (Box<dyn Fn(u8) -> bool>, u8) = match schedule {
        BackupSchedule::Every { hours }
        | BackupSchedule::OnConnect {
            min_gap_hours: hours,
        } => return last.map_or(0, |at| at + u64::from(hours) * HOUR_SECS),
        BackupSchedule::Daily { hour } => (Box::new(|_| true), hour),
        BackupSchedule::Weekly { days, hour } => (Box::new(move |d| days.contains(d)), hour),
    };
    let slots = Slots {
        tz,
        on_day: &*on_day,
        hour,
    };
    match slots.at_or_before(now) {
        Some(prev) if last.is_none_or(|at| at < prev) && (catch_up || now < prev + HOUR_SECS) => {
            prev
        }
        _ => slots.after(now).unwrap_or(u64::MAX),
    }
}

/// The local times one daily or weekly schedule names.
struct Slots<'a> {
    tz: &'a TimeZone,
    on_day: &'a dyn Fn(u8) -> bool,
    hour: u8,
}

impl Slots<'_> {
    /// The slot on the local day `days` days from the day of `secs`, if that day is on.
    fn on(&self, secs: u64, days: i64) -> Option<u64> {
        let stamp = jiff::Timestamp::from_second(i64::try_from(secs).ok()?).ok()?;
        let date = stamp
            .to_zoned_datetime(self.tz.clone())
            .date()
            .checked_add(jiff::Span::new().days(days))
            .ok()?;
        let weekday = u8::try_from(date.weekday().to_monday_zero_offset()).ok()?;
        if !(self.on_day)(weekday) {
            return None;
        }
        // A time that a clock change skips moves forward into the next valid time.
        let slot = date
            .at(i8::try_from(self.hour).ok()?, 0, 0, 0)
            .to_zoned_datetime(self.tz.clone())
            .ok()?;
        u64::try_from(slot.timestamp().as_second()).ok()
    }

    /// The latest slot at or before `now`, looking back one week and a day.
    fn at_or_before(&self, now: u64) -> Option<u64> {
        (0..=8).find_map(|back| self.on(now, -back).filter(|slot| *slot <= now))
    }

    /// The first slot after `now`, looking ahead one week and a day.
    fn after(&self, now: u64) -> Option<u64> {
        (0..=8).find_map(|ahead| self.on(now, ahead).filter(|slot| *slot > now))
    }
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
                locations::add(
                    &conn,
                    &locations::tests::request(&dir.sub(name), Some(name)),
                )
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
                nodh_core::settings::KEY_BACKUP_SCHEDULE,
                value,
            )
            .unwrap();
        }

        fn set_key(&self, key: &str, value: &str) {
            settings::set(&self.conn, None, None, key, value).unwrap();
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
        assert_eq!(schedule.schedule, None);
        assert_eq!(schedule.next_due_secs, None);
        assert!(!schedule.should_run(NOW, false));
    }

    #[test]
    fn a_flow_that_never_ran_is_due_at_once() {
        let fx = Fixture::new("never");
        fx.set(None, None, "every:24");
        let schedule = fx.schedule();
        assert_eq!(schedule.schedule, Some(BackupSchedule::Every { hours: 24 }));
        assert!(schedule.should_run(NOW, false));
    }

    #[test]
    fn the_interval_counts_from_the_last_attempt_that_ran_to_its_end() {
        let fx = Fixture::new("interval");
        fx.set(None, None, "every:24");
        fx.backup(runs::STATUS_FAILED, NOW - 23 * HOUR_SECS);
        assert!(!fx.schedule().should_run(NOW, false));

        let fx = Fixture::new("interval-due");
        fx.set(None, None, "every:24");
        fx.backup(runs::STATUS_COMPLETE, NOW - 24 * HOUR_SECS);
        assert_eq!(fx.schedule().next_due_secs, Some(NOW));
        assert!(fx.schedule().should_run(NOW, false));
    }

    #[test]
    fn a_stopped_run_does_not_reset_the_interval() {
        let fx = Fixture::new("stopped");
        fx.set(None, None, "every:24");
        fx.backup(runs::STATUS_COMPLETE, NOW - 30 * HOUR_SECS);
        fx.backup(runs::STATUS_INTERRUPTED, NOW - HOUR_SECS);
        assert!(fx.schedule().should_run(NOW, false));
    }

    #[test]
    fn the_flow_scope_wins_over_the_destination_and_global() {
        let fx = Fixture::new("scopes");
        let detail = fx.detail();
        fx.set(None, None, "every:1");
        fx.set(Some(detail.flow.dst_id), None, "daily:21");
        assert_eq!(
            fx.schedule().schedule,
            Some(BackupSchedule::Daily { hour: 21 })
        );
        fx.set(None, Some(detail.id), "off");
        assert_eq!(fx.schedule().schedule, None);
    }

    #[test]
    fn a_flow_set_to_skip_on_battery_waits_for_power() {
        let fx = Fixture::new("battery");
        fx.set(None, None, "every:1");
        assert!(fx.schedule().should_run(NOW, true));
        fx.set_key(nodh_core::settings::KEY_SCHEDULE_SKIP_ON_BATTERY, "true");
        let schedule = fx.schedule();
        assert!(!schedule.should_run(NOW, true));
        assert!(schedule.should_run(NOW, false));
    }

    /// 2027-01-13 is a Wednesday.
    fn utc(day: i8, hour: i8, minute: i8) -> u64 {
        let stamp = jiff::civil::date(2027, 1, day)
            .at(hour, minute, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_second();
        u64::try_from(stamp).unwrap()
    }

    fn due(text: &str, last: Option<u64>, now: u64, catch_up: bool) -> u64 {
        let schedule = nodh_core::backup_schedule::parse(text).unwrap().unwrap();
        next_due(schedule, last, now, catch_up, &TimeZone::UTC)
    }

    #[test]
    fn daily_is_due_at_its_hour_and_then_waits_for_the_next_day() {
        let backed_up = Some(utc(12, 21, 5));
        assert_eq!(
            due("daily:21", backed_up, utc(13, 10, 0), true),
            utc(13, 21, 0)
        );
        assert_eq!(
            due("daily:21", backed_up, utc(13, 21, 0), true),
            utc(13, 21, 0)
        );
        let today = Some(utc(13, 21, 2));
        assert_eq!(due("daily:21", today, utc(13, 22, 0), true), utc(14, 21, 0));
    }

    #[test]
    fn a_missed_slot_runs_late_only_with_catch_up() {
        let backed_up = Some(utc(11, 21, 0));
        let next_morning = utc(13, 8, 0);
        assert_eq!(
            due("daily:21", backed_up, next_morning, true),
            utc(12, 21, 0)
        );
        assert_eq!(
            due("daily:21", backed_up, next_morning, false),
            utc(13, 21, 0)
        );
        // Inside the slot's own hour the run is on time, not caught up.
        assert_eq!(
            due("daily:21", backed_up, utc(12, 21, 40), false),
            utc(12, 21, 0)
        );
    }

    #[test]
    fn weekly_runs_only_on_its_days() {
        // Wednesday morning: the last slot was Monday, the next is Thursday.
        let monday = Some(utc(11, 9, 1));
        let wednesday = utc(13, 8, 0);
        assert_eq!(
            due("weekly:mon,thu:9", monday, wednesday, true),
            utc(14, 9, 0)
        );
        assert_eq!(
            due("weekly:mon,thu:9", None, wednesday, false),
            utc(14, 9, 0)
        );
        assert_eq!(
            due("weekly:mon,thu:9", None, wednesday, true),
            utc(11, 9, 0)
        );
    }

    #[test]
    fn on_connect_waits_out_its_gap() {
        assert_eq!(due("connect:24", None, NOW, true), 0);
        assert_eq!(
            due("connect:24", Some(NOW), NOW, true),
            NOW + 24 * HOUR_SECS
        );
    }

    #[test]
    fn a_destination_without_its_nodh_folder_is_not_present() {
        let fx = Fixture::new("absent");
        fx.set(None, None, "every:1");
        assert!(fx.schedule().present);

        std::fs::remove_file(location_file::manifest_path(&fx.dir.0.join("dst"))).unwrap();
        let schedule = fx.schedule();
        assert!(!schedule.present);
        assert!(!schedule.should_run(NOW, false));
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
