//! The scheduled-backup job on Linux: a systemd user timer and the service it starts.
//!
//! The timer fires every hour (`OnCalendar=hourly`). `Persistent=true` runs a missed
//! hour once when the computer is back on, after sleep or a shutdown.

use crate::types::ScheduleJob;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The unit name, without its `.service` or `.timer` suffix.
const UNIT: &str = "nodh-schedule";

/// `$XDG_CONFIG_HOME/systemd/user`, else `~/.config/systemd/user`.
fn unit_dir(var: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    // The XDG spec says a relative value is invalid and must be ignored.
    let config = var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| var("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(config.join("systemd").join("user"))
}

/// Quotes one `ExecStart=` or `Environment=` word for systemd.
///
/// systemd reads `\` and `"` as escapes inside quotes, and `%` as the start of a
/// specifier such as `%h`, so each is doubled or escaped.
fn quote(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    format!("\"{escaped}\"")
}

/// The `.service` unit: one run of `nodh schedule run-due`.
fn service_text(job: &ScheduleJob) -> String {
    let mut text = format!(
        "[Unit]\nDescription=nodh scheduled backups\n\n[Service]\nType=oneshot\n\
         Nice=10\nIOSchedulingClass=idle\nExecStart={} schedule run-due\n",
        quote(&job.exe.to_string_lossy())
    );
    if let Some(dir) = &job.index_dir {
        text.push_str("Environment=");
        text.push_str(&quote(&format!("NODH_INDEX_DIR={}", dir.to_string_lossy())));
        text.push('\n');
    }
    text
}

/// The `.timer` unit: every hour, and once after a missed hour.
const TIMER_TEXT: &str = "[Unit]\nDescription=Run nodh scheduled backups every hour\n\n\
     [Timer]\nOnCalendar=hourly\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n";

fn no_home() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "HOME is not set, so nodh cannot find ~/.config/systemd/user",
    )
}

fn systemctl(args: &[&str]) -> std::io::Result<()> {
    crate::unix::status_ok(
        "systemctl --user",
        Command::new("systemctl")
            .arg("--user")
            .args(args)
            .status()?,
    )
}

fn unit_path(dir: &Path, suffix: &str) -> PathBuf {
    dir.join(format!("{UNIT}.{suffix}"))
}

/// Writes both units, then enables and starts the timer.
pub fn install(job: &ScheduleJob, var: impl Fn(&str) -> Option<OsString>) -> std::io::Result<()> {
    let dir = unit_dir(&var).ok_or_else(no_home)?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(unit_path(&dir, "service"), service_text(job))?;
    std::fs::write(unit_path(&dir, "timer"), TIMER_TEXT)?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", &format!("{UNIT}.timer")])
}

/// Stops and disables the timer, then deletes both units.
pub fn remove(var: impl Fn(&str) -> Option<OsString>) -> std::io::Result<()> {
    let dir = unit_dir(&var).ok_or_else(no_home)?;
    if !unit_path(&dir, "timer").is_file() {
        return Ok(());
    }
    systemctl(&["disable", "--now", &format!("{UNIT}.timer")])?;
    for suffix in ["timer", "service"] {
        match std::fs::remove_file(unit_path(&dir, suffix)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    systemctl(&["daemon-reload"])
}

/// Whether a battery in `/sys/class/power_supply` reports `Discharging`.
pub fn on_battery() -> bool {
    std::fs::read_dir("/sys/class/power_supply").is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let read = |name: &str| std::fs::read_to_string(entry.path().join(name));
            supply_discharging(
                read("type").as_deref().unwrap_or(""),
                read("status").as_deref().unwrap_or(""),
            )
        })
    })
}

/// Whether one power supply is a battery that powers the computer now.
fn supply_discharging(kind: &str, status: &str) -> bool {
    kind.trim() == "Battery" && status.trim() == "Discharging"
}

/// Whether the timer unit is in place.
pub fn installed(var: impl Fn(&str) -> Option<OsString>) -> bool {
    unit_dir(&var).is_some_and(|dir| unit_path(&dir, "timer").is_file())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_service_runs_run_due_with_the_full_path() {
        let text = service_text(&ScheduleJob {
            exe: PathBuf::from("/home/me/.local/bin/nodh"),
            index_dir: None,
        });
        assert!(
            text.contains("ExecStart=\"/home/me/.local/bin/nodh\" schedule run-due\n"),
            "{text}"
        );
        assert!(!text.contains("Environment="));
    }

    #[test]
    fn quotes_percent_and_backslashes_are_escaped() {
        let text = service_text(&ScheduleJob {
            exe: PathBuf::from("/opt/my \"nodh\"/nodh"),
            index_dir: Some(PathBuf::from("/data/100%\\x")),
        });
        assert!(
            text.contains("ExecStart=\"/opt/my \\\"nodh\\\"/nodh\" schedule run-due"),
            "{text}"
        );
        assert!(
            text.contains("Environment=\"NODH_INDEX_DIR=/data/100%%\\\\x\""),
            "{text}"
        );
    }

    #[test]
    fn the_units_go_in_the_xdg_config_folder() {
        let home = |name: &str| (name == "HOME").then(|| OsString::from("/home/me"));
        assert_eq!(
            unit_dir(&home).unwrap(),
            Path::new("/home/me/.config/systemd/user")
        );
        let xdg = |name: &str| match name {
            "XDG_CONFIG_HOME" => Some(OsString::from("/cfg")),
            "HOME" => Some(OsString::from("/home/me")),
            _ => None,
        };
        assert_eq!(unit_dir(&xdg).unwrap(), Path::new("/cfg/systemd/user"));
        let relative = |name: &str| match name {
            "XDG_CONFIG_HOME" => Some(OsString::from("cfg")),
            "HOME" => Some(OsString::from("/home/me")),
            _ => None,
        };
        assert_eq!(
            unit_dir(&relative).unwrap(),
            Path::new("/home/me/.config/systemd/user")
        );
    }

    #[test]
    fn only_a_discharging_battery_counts() {
        assert!(supply_discharging("Battery\n", "Discharging\n"));
        assert!(!supply_discharging("Battery\n", "Charging\n"));
        assert!(!supply_discharging("Mains\n", "Discharging\n"));
        assert!(!supply_discharging("", ""));
    }

    #[test]
    fn the_timer_fires_hourly_and_catches_up() {
        assert!(TIMER_TEXT.contains("OnCalendar=hourly\nPersistent=true\n"));
        assert!(TIMER_TEXT.contains("WantedBy=timers.target"));
    }
}
