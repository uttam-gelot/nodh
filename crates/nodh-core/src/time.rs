//! RFC 3339 timestamps, hand-rolled.
//!
//! Every `created_at`, `probed_at` and `started_at` in the workspace is a string in
//! this format, and log lines are prefixed with one. `nodh status` also has to say how
//! long ago the last run was, which means reading one back — but only ever a string
//! this module itself wrote, in a fixed 20-character shape with no time zones and no
//! fractional seconds. That is still not enough to justify `chrono` or `time`, both of
//! which are large dependencies for a tool whose binary is meant to be one static file.
//!
//! The civil-date conversions below are Howard Hinnant's, and are exact for every date
//! after 1970.

/// Current UTC time as `YYYY-MM-DDTHH:MM:SSZ`.
///
/// A clock that is somehow before the epoch yields the epoch rather than failing: a
/// timestamp is metadata about a backup, and refusing to run because the system clock
/// is wrong would be a worse outcome than a wrong `created_at`.
#[must_use]
pub fn now_rfc3339() -> String {
    format_rfc3339(now_secs())
}

/// Seconds since the unix epoch, or zero if the clock is before it.
#[must_use]
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Formats seconds-since-epoch as `YYYY-MM-DDTHH:MM:SSZ`.
#[must_use]
pub fn format_rfc3339(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (hour, minute, second) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Reads back a timestamp written by [`format_rfc3339`], as seconds since the epoch.
///
/// Deliberately strict: exactly `YYYY-MM-DDTHH:MM:SSZ`, no offsets, no fractional
/// seconds, no lower-case `t`/`z`. The only strings this parses are ones `nodh` wrote,
/// and a lenient parser here would quietly accept a corrupted column and report a
/// plausible-looking wrong date — worse than reporting that the value is unreadable.
///
/// Returns `None` for anything else, including a date before 1970.
#[must_use]
pub fn parse_rfc3339(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    if bytes.len() != 20 {
        return None;
    }
    for (i, expected) in [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')] {
        if bytes[i] != expected {
            return None;
        }
    }
    if bytes[19] != b'Z' {
        return None;
    }

    let field = |from: usize, to: usize| text.get(from..to)?.parse::<u64>().ok();
    let year = field(0, 4)?;
    let month = field(5, 7)?;
    let day = field(8, 10)?;
    let hour = field(11, 13)?;
    let minute = field(14, 16)?;
    let second = field(17, 19)?;

    if year < 1970 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }

    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
}

/// Converts a civil `(year, month, day)` to days since the unix epoch.
///
/// The inverse of [`civil_from_days`], from the same source, and valid only for dates
/// at or after 1970 — which [`parse_rfc3339`] enforces before calling it, so the
/// unsigned arithmetic below cannot underflow.
fn days_from_civil(year: u64, month: u64, day: u64) -> u64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Converts days since the unix epoch to a civil `(year, month, day)`.
///
/// Howard Hinnant's `civil_from_days`, shifted to an era starting 1 March 0000 so
/// that the leap day falls at the end of the era and needs no special case.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_rfc3339_utc() {
        // Fixed instant: 2026-08-07T12:34:56Z.
        assert_eq!(format_rfc3339(1_786_106_096), "2026-08-07T12:34:56Z");
        assert_eq!(format_rfc3339(0), "1970-01-01T00:00:00Z");
        // A leap day, which is where hand-rolled date maths usually goes wrong.
        assert_eq!(format_rfc3339(1_709_164_800), "2024-02-29T00:00:00Z");
        assert_eq!(format_rfc3339(1_709_251_200), "2024-03-01T00:00:00Z");
    }

    #[test]
    fn parsing_is_the_exact_inverse_of_formatting() {
        // Every value `nodh status` reads was written by `format_rfc3339`, so this is the
        // only property that matters. The samples cover a leap day, the day after one,
        // and the epoch itself.
        for secs in [
            0,
            1_786_106_096,
            1_709_164_800,
            1_709_251_200,
            2_000_000_000,
        ] {
            assert_eq!(parse_rfc3339(&format_rfc3339(secs)), Some(secs));
        }
    }

    #[test]
    fn a_malformed_timestamp_is_none_not_a_plausible_wrong_date() {
        // A lenient parser would let a corrupted column report a date that looks fine,
        // and `nodh status` would say the backup is current when it cannot know.
        for bad in [
            "",
            "2026-08-07",
            "2026-08-07T12:34:56",       // no zone
            "2026-08-07T12:34:56+01:00", // an offset nodh never writes
            "2026-08-07t12:34:56z",      // lower case
            "2026-08-07T12:34:56.123Z",  // fractional seconds
            "1969-12-31T23:59:59Z",      // before the epoch
            "2026-13-07T12:34:56Z",      // month 13
            "2026-08-00T12:34:56Z",      // day zero
            "2026-08-07T24:00:00Z",      // hour 24
            "202X-08-07T12:34:56Z",      // not a number
        ] {
            assert_eq!(parse_rfc3339(bad), None, "accepted {bad:?}");
        }
    }

    #[test]
    fn a_live_timestamp_has_the_right_shape() {
        let ts = now_rfc3339();
        assert_eq!(ts.len(), 20, "{ts}");
        assert!(ts.ends_with('Z'), "{ts}");
        assert!(ts.starts_with("20"), "{ts}");
    }
}
