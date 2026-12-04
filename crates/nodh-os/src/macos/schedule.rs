//! The scheduled-backup job on macOS: a launchd agent in `~/Library/LaunchAgents`.
//!
//! launchd starts the job at login (`RunAtLoad`), at the start of each hour
//! (`StartCalendarInterval` with minute 0), and when a drive is mounted (`StartOnMount`),
//! so a backup that waits for its drive starts when the drive is plugged in. Hours that
//! pass while the Mac sleeps fire once on wake.

use crate::types::ScheduleJob;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The agent's launchd label, also the name of its plist file.
const LABEL: &str = "app.nodh.schedule";

/// `~/Library/LaunchAgents/app.nodh.schedule.plist`, or `None` without `HOME`.
fn plist_path(var: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    var("HOME").map(|home| {
        PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{LABEL}.plist"))
    })
}

/// The agent's plist. Errors go to `log` so a failed run leaves a trace.
fn plist_value(job: &ScheduleJob, log: &Path) -> plist::Value {
    let mut dict = plist::Dictionary::new();
    dict.insert("Label".into(), LABEL.into());
    dict.insert(
        "ProgramArguments".into(),
        plist::Value::Array(vec![
            job.exe.to_string_lossy().into_owned().into(),
            "schedule".into(),
            "run-due".into(),
        ]),
    );
    let mut on_the_hour = plist::Dictionary::new();
    on_the_hour.insert("Minute".into(), 0.into());
    dict.insert("StartCalendarInterval".into(), on_the_hour.into());
    dict.insert("StartOnMount".into(), true.into());
    dict.insert("RunAtLoad".into(), true.into());
    // A backup reads and writes a lot. Background priority keeps the Mac responsive.
    dict.insert("ProcessType".into(), "Background".into());
    dict.insert(
        "StandardErrorPath".into(),
        log.to_string_lossy().into_owned().into(),
    );
    if let Some(dir) = &job.index_dir {
        let mut env = plist::Dictionary::new();
        env.insert(
            "NODH_INDEX_DIR".into(),
            dir.to_string_lossy().into_owned().into(),
        );
        dict.insert("EnvironmentVariables".into(), env.into());
    }
    dict.into()
}

/// The launchd domain of the logged-in user: `gui/<uid>`.
fn domain() -> String {
    // SAFETY: getuid takes no arguments, touches no memory, and always succeeds.
    let uid = unsafe { libc::getuid() };
    format!("gui/{uid}")
}

fn no_home() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "HOME is not set, so nodh cannot find ~/Library/LaunchAgents",
    )
}

/// Writes the plist and loads it, unloading an earlier copy first.
pub fn install(job: &ScheduleJob, var: impl Fn(&str) -> Option<OsString>) -> std::io::Result<()> {
    let path = plist_path(&var).ok_or_else(no_home)?;
    let log = super::dirs::data_dir(&var).join("schedule.log");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if let Some(dir) = log.parent() {
        std::fs::create_dir_all(dir)?;
    }
    plist_value(job, &log)
        .to_file_xml(&path)
        .map_err(std::io::Error::other)?;
    unload();
    crate::unix::status_ok(
        "launchctl bootstrap",
        Command::new("launchctl")
            .arg("bootstrap")
            .arg(domain())
            .arg(&path)
            .status()?,
    )
}

/// Unloads the agent and deletes its plist.
pub fn remove(var: impl Fn(&str) -> Option<OsString>) -> std::io::Result<()> {
    let path = plist_path(&var).ok_or_else(no_home)?;
    unload();
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Whether the plist is in place.
pub fn installed(var: impl Fn(&str) -> Option<OsString>) -> bool {
    plist_path(&var).is_some_and(|path| path.is_file())
}

/// Whether `pmset -g ps` says the Mac draws from its battery. `false` if pmset fails.
pub fn on_battery() -> bool {
    Command::new("pmset")
        .args(["-g", "ps"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())
        .is_some_and(|out| draws_from_battery(&String::from_utf8_lossy(&out.stdout)))
}

/// Reads the first line of `pmset -g ps`: `Now drawing from 'Battery Power'`.
fn draws_from_battery(pmset: &str) -> bool {
    pmset
        .lines()
        .next()
        .is_some_and(|line| line.contains("'Battery Power'"))
}

/// Unloads the agent if launchd has it.
///
/// The result is not checked: launchctl fails when the agent is not loaded, which is
/// the usual case on a first install, and the bootstrap that follows reports any real
/// problem.
fn unload() {
    Command::new("launchctl")
        .arg("bootout")
        .arg(format!("{}/{LABEL}", domain()))
        .stderr(std::process::Stdio::null())
        .status()
        .ok();
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn xml(job: &ScheduleJob) -> String {
        let mut out = Vec::new();
        plist_value(
            job,
            Path::new("/Users/me/Library/Application Support/nodh/schedule.log"),
        )
        .to_writer_xml(&mut out)
        .unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn the_agent_runs_run_due_on_the_hour_at_login_and_on_mount() {
        let text = xml(&ScheduleJob {
            exe: PathBuf::from("/Applications/nodh.app/Contents/MacOS/nodh"),
            index_dir: None,
        });
        assert!(
            text.contains("<string>app.nodh.schedule</string>"),
            "{text}"
        );
        assert!(
            text.contains(
                "<string>/Applications/nodh.app/Contents/MacOS/nodh</string>\n\t\t\
                 <string>schedule</string>\n\t\t<string>run-due</string>"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "<key>StartCalendarInterval</key>\n\t<dict>\n\t\t<key>Minute</key>\n\t\t\
                 <integer>0</integer>"
            ),
            "{text}"
        );
        assert!(text.contains("<key>StartOnMount</key>\n\t<true/>"));
        assert!(text.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert!(!text.contains("NODH_INDEX_DIR"));
    }

    #[test]
    fn a_custom_catalog_folder_is_passed_on_and_escaped() {
        let text = xml(&ScheduleJob {
            exe: PathBuf::from("/usr/local/bin/nodh"),
            index_dir: Some(PathBuf::from("/Users/me/A & B")),
        });
        assert!(
            text.contains("<key>NODH_INDEX_DIR</key>\n\t\t<string>/Users/me/A &amp; B</string>"),
            "{text}"
        );
    }

    #[test]
    fn pmset_output_tells_battery_from_mains() {
        assert!(draws_from_battery(
            "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t80%; discharging"
        ));
        assert!(!draws_from_battery("Now drawing from 'AC Power'\n"));
        assert!(!draws_from_battery(""));
    }

    #[test]
    fn the_plist_goes_in_launch_agents() {
        let var = |name: &str| (name == "HOME").then(|| OsString::from("/Users/me"));
        assert_eq!(
            plist_path(&var).unwrap(),
            Path::new("/Users/me/Library/LaunchAgents/app.nodh.schedule.plist")
        );
        assert!(plist_path(&|_: &str| None).is_none());
    }
}
