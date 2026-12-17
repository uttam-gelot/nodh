//! `nodh schedule` — show scheduled backups, run the ones that are due, and add or
//! remove the hourly job that runs them.
//!
//! Which flows are due is [`nodh_engine::schedule`]'s answer. Running them goes through
//! the same batch `nodh backup --auto` uses, so a scheduled backup and one started by
//! hand cannot differ in what they copy or verify.

use crate::cli::{GlobalArgs, OutputFormat, ScheduleCmd, ScheduleInstallArgs, ScheduleShowArgs};
use crate::commands::backup::{BatchKind, run_batch};
use crate::config::{Config, os_var};
use crate::logger;
use crate::output::{format_for, humanise, json_string, write_table};
use nodh_core::backup_schedule::BackupSchedule;
use nodh_core::{NodhError, Result, time};
use nodh_engine::schedule::{self, FlowSchedule};
use nodh_os::{Current, Platform, ScheduleJob};
use std::io::Write;

/// Dispatches a `nodh schedule` subcommand.
///
/// # Errors
///
/// As [`show`], [`run_due`], [`install`] or [`uninstall`].
pub fn run(cmd: &ScheduleCmd, global: &GlobalArgs, config: &Config) -> Result<()> {
    match cmd {
        ScheduleCmd::Show(args) => show(args, global, config),
        ScheduleCmd::RunDue => run_due(global, config),
        ScheduleCmd::Install(args) => install(args, config),
        ScheduleCmd::Uninstall => uninstall(),
    }
}

/// Adds the hourly job, replacing one an earlier install added.
///
/// The job gets this command's catalog folder, so it backs up the flows this command
/// sees even when `NODH_INDEX_DIR` points somewhere else.
///
/// # Errors
///
/// Returns [`NodhError::ScheduleJob`] if this program's path is unknown, or if the job
/// cannot be written or loaded.
fn install(args: &ScheduleInstallArgs, config: &Config) -> Result<()> {
    let job_error = |source| NodhError::ScheduleJob {
        op: "install",
        source,
    };
    let exe = match &args.exe {
        Some(exe) => exe.clone(),
        None => std::env::current_exe().map_err(job_error)?,
    };
    let job = ScheduleJob {
        exe,
        index_dir: Some(config.index_dir.clone()),
    };
    Current::install_schedule_job(&job, os_var).map_err(job_error)?;
    logger::info(&format!(
        "event=schedule_job_installed exe=\"{}\"",
        job.exe.display()
    ));
    writeln!(
        std::io::stdout().lock(),
        "Scheduled backups are on. Every hour, nodh backs up each flow that is due. \
         Set when with: nodh settings set backup_schedule <value> --flow <flow>. \
         See nodh schedule --help for the values."
    )
    .ok();
    warn_of_missing_keys(config)
}

/// Says which buckets the hourly job has no keys for. The job does not get the variables of
/// this shell, so a backup that works here would fail there every hour.
fn warn_of_missing_keys(config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    for row in nodh_engine::locations::list(&conn)? {
        let Some(s3) = &row.location.s3 else { continue };
        if let Err(e) = nodh_fs_s3::credentials::check_file(&s3.credential_env) {
            logger::warn(&format!(
                "event=schedule_no_credentials location=\"{}\" detail=\"a scheduled backup \
                 cannot use this bucket yet: the job does not see the variables of this shell. \
                 {}\"",
                row.location.name,
                e.user_message()
            ));
        }
    }
    Ok(())
}

/// Removes the hourly job. Flow schedules stay, so `install` turns them back on.
///
/// # Errors
///
/// Returns [`NodhError::ScheduleJob`] if the job cannot be removed.
fn uninstall() -> Result<()> {
    Current::remove_schedule_job(os_var).map_err(|source| NodhError::ScheduleJob {
        op: "remove",
        source,
    })?;
    logger::info("event=schedule_job_removed");
    writeln!(
        std::io::stdout().lock(),
        "Scheduled backups are off. Flow schedules are kept."
    )
    .ok();
    Ok(())
}

/// Prints every flow's schedule.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::Catalog`] if the catalog cannot be read, or
/// [`nodh_core::NodhError::Validation`] for a bad stored schedule setting.
fn show(args: &ScheduleShowArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let schedules = schedule::all(&conn)?;
    let now = time::now_secs();
    let mut out = std::io::stdout().lock();
    match format_for(global.json, args.format) {
        OutputFormat::Human => write_human(&mut out, &schedules, now),
        OutputFormat::Json => write_json(&mut out, &schedules, now),
    }
    Ok(())
}

/// Backs up every flow that is due now and whose locations are there.
///
/// Says nothing on stdout when nothing is due: the operating system runs this every
/// hour, and most of those runs have nothing to do.
///
/// # Errors
///
/// As [`show`], or [`nodh_core::NodhError::AutoRunPartial`] when some flows failed and
/// [`nodh_core::NodhError::Interrupted`] when the run was stopped.
fn run_due(global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let now = time::now_secs();
    let schedules = schedule::all(&conn)?;
    let on_battery = Current::on_battery();

    for absent in schedules.iter().filter(|s| !s.present && s.is_due(now)) {
        logger::info(&format!(
            "event=schedule_skip_absent flow=\"{}\" detail=\"the source or the \
             destination is not there now\"",
            absent.flow_name
        ));
    }

    for waiting in schedules
        .iter()
        .filter(|s| on_battery && s.skip_on_battery && s.present && s.is_due(now))
    {
        logger::info(&format!(
            "event=schedule_skip_battery flow=\"{}\" detail=\"the computer runs on \
             battery now\"",
            waiting.flow_name
        ));
    }

    let due: Vec<&str> = schedules
        .iter()
        .filter(|s| s.should_run(now, on_battery))
        .map(|s| s.flow_name.as_str())
        .collect();
    logger::info(&format!("event=schedule_check due={}", due.len()));
    if due.is_empty() {
        return Ok(());
    }
    let result = run_batch(&conn, &due, BatchKind::Schedule, global);
    if let Err(err) = &result
        && let Some(body) = failure_notice(err)
        && let Err(e) = Current::notify(NOTICE_TITLE, &body)
    {
        // The run's own error is what the job reports. A missing notification tool,
        // such as a Linux system without notify-send, must not hide it.
        logger::warn(&format!("event=schedule_notify_failed detail=\"{e}\""));
    }
    result
}

/// The title of every scheduled-backup notification.
const NOTICE_TITLE: &str = "nodh scheduled backup";

/// The notification text for a failed scheduled run, or `None` when the run was
/// stopped on purpose.
///
/// The job runs with no terminal, so a notification is the only way a person learns
/// that a backup failed. A run that succeeds says nothing: a notice every hour would
/// teach people to ignore them.
fn failure_notice(err: &NodhError) -> Option<String> {
    match err {
        NodhError::Interrupted { .. } => None,
        // Its usual message points at the log above, and a notification has none.
        NodhError::AutoRunPartial { failed, total } => Some(format!(
            "{failed} of {total} scheduled backups failed. Run nodh status to see which."
        )),
        _ => Some(err.user_message()),
    }
}

/// Writes the aligned table.
fn write_human(out: &mut impl Write, schedules: &[FlowSchedule], now: u64) {
    if schedules.is_empty() {
        writeln!(
            out,
            "No flows yet. Start with: nodh flow add --from <loc> --to <loc>"
        )
        .ok();
        return;
    }
    let rows: Vec<[String; 4]> = schedules
        .iter()
        .map(|s| {
            [
                s.flow_name.clone(),
                schedule_column(s.schedule.as_ref()),
                last_column(s.last_attempt_at.as_deref(), now),
                next_column(s, now),
            ]
        })
        .collect();
    write_table(out, &["FLOW", "SCHEDULE", "LAST BACKUP", "NEXT"], &rows);
}

/// One object per line, for `jq`.
fn write_json(out: &mut impl Write, schedules: &[FlowSchedule], now: u64) {
    for s in schedules {
        writeln!(
            out,
            r#"{{"flow":{},"schedule":{},"skip_on_battery":{},"last_attempt_at":{},"next_due_at":{},"due":{},"present":{}}}"#,
            json_string(&s.flow_name),
            s.schedule
                .map_or_else(|| "null".to_owned(), |v| json_string(&v.to_string())),
            s.skip_on_battery,
            s.last_attempt_at
                .as_deref()
                .map_or_else(|| "null".to_owned(), json_string),
            s.next_due_secs.map_or_else(
                || "null".to_owned(),
                |due| json_string(&time::format_rfc3339(due))
            ),
            s.is_due(now),
            s.present,
        )
        .ok();
    }
}

/// `off`, `every 6 hours`, `daily at 21:00`, `mon, thu at 09:00`,
/// `when connected, every 1 day at most`.
fn schedule_column(schedule: Option<&BackupSchedule>) -> String {
    let hours = |h: u32| humanise(u64::from(h) * 3_600);
    match schedule {
        None => "off".to_owned(),
        Some(BackupSchedule::Every { hours: h }) => format!("every {}", hours(*h)),
        Some(BackupSchedule::Daily { hour }) => format!("daily at {hour:02}:00"),
        Some(BackupSchedule::Weekly { days, hour }) => {
            let names: Vec<&str> = days.iter().map(|d| DAY_NAMES[usize::from(d)]).collect();
            format!("{} at {hour:02}:00", names.join(", "))
        }
        Some(BackupSchedule::OnConnect { min_gap_hours }) => {
            format!("when connected, every {} at most", hours(*min_gap_hours))
        }
    }
}

/// Short weekday names for [`schedule_column`], Monday first.
const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// `3 hours ago`, or `never`.
fn last_column(last_attempt_at: Option<&str>, now: u64) -> String {
    last_attempt_at.and_then(time::parse_rfc3339).map_or_else(
        || "never".to_owned(),
        |at| format!("{} ago", humanise(now.saturating_sub(at))),
    )
}

/// `in 5 hours`, `now`, `now, waits for its drive`, or `-` when off.
fn next_column(schedule: &FlowSchedule, now: u64) -> String {
    match schedule.next_due_secs {
        None => "-".to_owned(),
        Some(due) if due > now => format!("in {}", humanise(due - now)),
        Some(_) if schedule.present => "now".to_owned(),
        Some(_) => "now, waits for its drive".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn schedule(
        every_hours: Option<u32>,
        next_due_secs: Option<u64>,
        present: bool,
    ) -> FlowSchedule {
        FlowSchedule {
            flow_name: "nightly".to_owned(),
            schedule: every_hours.map(|hours| BackupSchedule::Every { hours }),
            skip_on_battery: false,
            last_attempt_at: None,
            next_due_secs,
            present,
        }
    }

    #[test]
    fn each_schedule_reads_as_a_short_phrase() {
        let col =
            |text: &str| schedule_column(nodh_core::backup_schedule::parse(text).unwrap().as_ref());
        assert_eq!(col("off"), "off");
        assert_eq!(col("every:6"), "every 6 hours");
        assert_eq!(col("every:24"), "every 1 day");
        assert_eq!(col("daily:9"), "daily at 09:00");
        assert_eq!(col("weekly:mon,thu:21"), "mon, thu at 21:00");
        assert_eq!(col("connect:24"), "when connected, every 1 day at most");
    }

    #[test]
    fn the_next_column_says_when_and_whether_a_drive_is_missing() {
        assert_eq!(next_column(&schedule(None, None, true), NOW), "-");
        assert_eq!(
            next_column(&schedule(Some(24), Some(NOW + 7_200), true), NOW),
            "in 2 hours"
        );
        assert_eq!(
            next_column(&schedule(Some(24), Some(NOW), true), NOW),
            "now"
        );
        assert_eq!(
            next_column(&schedule(Some(24), Some(0), false), NOW),
            "now, waits for its drive"
        );
    }

    #[test]
    fn a_failed_run_is_announced_and_a_stopped_run_is_not() {
        let failed = NodhError::AutoRunPartial {
            failed: 1,
            total: 3,
        };
        let body = failure_notice(&failed).expect("a failure needs a notice");
        assert_eq!(
            body,
            "1 of 3 scheduled backups failed. Run nodh status to see which."
        );

        let stopped = NodhError::Interrupted {
            files_copied: 2,
            bytes_copied: 10,
        };
        assert!(failure_notice(&stopped).is_none());
    }

    #[test]
    fn a_flow_that_never_ran_shows_never() {
        assert_eq!(last_column(None, NOW), "never");
        let at = time::format_rfc3339(NOW - 3 * 3_600);
        assert_eq!(last_column(Some(&at), NOW), "3 hours ago");
    }
}
