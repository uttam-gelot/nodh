//! When a flow backs up on its own: the value of the `backup_schedule` setting.
//!
//! The stored text is short so that a person can type it with `nodh settings set`:
//!
//! | Text                   | Meaning                                                  |
//! |------------------------|----------------------------------------------------------|
//! | `off`                  | No scheduled backups.                                    |
//! | `every:6`              | Every 6 hours.                                           |
//! | `daily:21`             | Every day at 21:00, local time.                          |
//! | `weekly:mon,thu:9`     | Mondays and Thursdays at 09:00, local time.              |
//! | `connect:24`           | When the destination drive is connected, at most once in 24 hours. |
//!
//! Times are whole hours. The job the operating system starts runs at the start of each
//! hour, so a time with minutes could not be kept more closely than that anyway.

use crate::error::{NodhError, Result};
use std::fmt;

/// The longest gap between two scheduled backups, in hours: one leap year.
pub const MAX_HOURS: u32 = 24 * 366;

/// The weekday names `weekly:` accepts, Monday first.
const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// A set of weekdays. Bit 0 is Monday, bit 6 is Sunday.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Weekdays(u8);

impl Weekdays {
    /// Whether the set holds the day `monday_offset` days after Monday (0 to 6).
    #[must_use]
    pub fn contains(self, monday_offset: u8) -> bool {
        monday_offset < 7 && self.0 & (1 << monday_offset) != 0
    }

    /// The days in the set, Monday first, as offsets from Monday.
    pub fn iter(self) -> impl Iterator<Item = u8> {
        (0..7).filter(move |day| self.contains(*day))
    }
}

/// When a flow backs up on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackupSchedule {
    /// Every `hours` hours, counted from the start of the last backup.
    Every {
        /// 1 to [`MAX_HOURS`].
        hours: u32,
    },
    /// Every day at `hour`:00, local time.
    Daily {
        /// 0 to 23.
        hour: u8,
    },
    /// On each day in `days` at `hour`:00, local time.
    Weekly {
        /// Never empty.
        days: Weekdays,
        /// 0 to 23.
        hour: u8,
    },
    /// When the destination is connected, at most once in `min_gap_hours`.
    ///
    /// A drive that stays connected backs up again each time the gap has passed, so a
    /// drive that is never unplugged still gets backups.
    OnConnect {
        /// 1 to [`MAX_HOURS`].
        min_gap_hours: u32,
    },
}

/// The text that turns scheduled backups off.
pub const OFF: &str = "off";

impl fmt::Display for BackupSchedule {
    /// The canonical stored text, which [`parse`] reads back to the same value.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Every { hours } => write!(f, "every:{hours}"),
            Self::Daily { hour } => write!(f, "daily:{hour}"),
            Self::Weekly { days, hour } => {
                let names: Vec<&str> = days.iter().map(|d| DAY_NAMES[usize::from(d)]).collect();
                write!(f, "weekly:{}:{hour}", names.join(","))
            }
            Self::OnConnect { min_gap_hours } => write!(f, "connect:{min_gap_hours}"),
        }
    }
}

/// Parses a `backup_schedule` value. Returns `None` for [`OFF`].
///
/// # Errors
///
/// Returns [`NodhError::Validation`] that names the accepted forms for anything else.
pub fn parse(raw: &str) -> Result<Option<BackupSchedule>> {
    if raw == OFF {
        return Ok(None);
    }
    parse_on(raw)
        .map(Some)
        .ok_or_else(|| NodhError::Validation {
            message: format!(
                "{} must be \"off\", \"every:<hours>\", \"daily:<hour>\", \
             \"weekly:<days>:<hour>\" or \"connect:<hours>\", got {raw:?}. Hours are 1 to \
             {MAX_HOURS}, an hour of the day is 0 to 23, and days are mon,tue,wed,thu,fri,\
             sat,sun",
                crate::settings::KEY_BACKUP_SCHEDULE
            ),
        })
}

fn parse_on(raw: &str) -> Option<BackupSchedule> {
    let (kind, rest) = raw.split_once(':')?;
    match kind {
        "every" => Some(BackupSchedule::Every {
            hours: parse_hours(rest)?,
        }),
        "daily" => Some(BackupSchedule::Daily {
            hour: parse_hour(rest)?,
        }),
        "weekly" => {
            let (days, hour) = rest.split_once(':')?;
            Some(BackupSchedule::Weekly {
                days: parse_days(days)?,
                hour: parse_hour(hour)?,
            })
        }
        "connect" => Some(BackupSchedule::OnConnect {
            min_gap_hours: parse_hours(rest)?,
        }),
        _ => None,
    }
}

fn parse_hours(text: &str) -> Option<u32> {
    text.parse::<u32>()
        .ok()
        .filter(|hours| (1..=MAX_HOURS).contains(hours))
}

fn parse_hour(text: &str) -> Option<u8> {
    text.parse::<u8>().ok().filter(|hour| *hour < 24)
}

fn parse_days(text: &str) -> Option<Weekdays> {
    let mut bits = 0_u8;
    for name in text.split(',') {
        let day = DAY_NAMES.iter().position(|known| *known == name)?;
        bits |= 1 << day;
    }
    (bits != 0).then_some(Weekdays(bits))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn each_form_parses_and_prints_back_the_same() {
        for text in [
            "every:6",
            "daily:0",
            "daily:23",
            "weekly:mon,thu:9",
            "weekly:mon,tue,wed,thu,fri,sat,sun:21",
            "connect:24",
        ] {
            let schedule = parse(text).unwrap().unwrap();
            assert_eq!(schedule.to_string(), text);
        }
        assert_eq!(parse(OFF).unwrap(), None);
    }

    #[test]
    fn weekdays_print_monday_first_whatever_order_they_were_typed() {
        let schedule = parse("weekly:sun,mon,sun:7").unwrap().unwrap();
        assert_eq!(schedule.to_string(), "weekly:mon,sun:7");
        let BackupSchedule::Weekly { days, .. } = schedule else {
            panic!("not weekly");
        };
        assert!(days.contains(0) && days.contains(6) && !days.contains(3));
    }

    #[test]
    fn bad_values_are_rejected_with_exit_code_2() {
        for bad in [
            "",
            "6",
            "Off",
            "every:0",
            "every:8785",
            "daily:24",
            "daily:9:30",
            "weekly::9",
            "weekly:monday:9",
            "weekly:mon",
            "connect:",
            "hourly:1",
        ] {
            let err = parse(bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }
}
