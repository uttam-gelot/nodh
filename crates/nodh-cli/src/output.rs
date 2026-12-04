//! Formatting shared by the command modules.
//!
//! Results go to **stdout**; diagnostics go to stderr through [`crate::logger`]. That
//! split is what makes `nodh location ls | grep exfat` and `nodh flow ls --format json |
//! jq` work, and it is why nothing here writes a log line.
//!
//! Write failures are dropped throughout. A closed stdout (`nodh ls | head`) must not
//! turn a successful command into a failed one.

use crate::cli::OutputFormat;
use nodh_core::LocationCaps;
use nodh_core::meta::{EntryKind, FileState};
use nodh_os::{Current, Platform as _};
use std::fmt::Write as _;
use std::io::Write;
use std::path::Path;

/// Writes the plain-language capability report.
///
/// This is user-facing on purpose, not a footnote: which metadata survives is a real
/// property of the backup, and the moment a location is registered is when the user
/// can still do something about it.
pub fn write_caps(out: &mut impl Write, caps: &LocationCaps) {
    writeln!(out, "What this filesystem can store:").ok();
    for line in caps.report(Current::NATIVE_FS) {
        writeln!(out, "  {line}").ok();
    }
}

/// Writes rows under a header, padded so the columns line up.
///
/// Column widths come from the data, so a long path does not push every other column
/// out of alignment on the rows that do not have one. The last column is never padded,
/// which keeps trailing whitespace out of piped output.
pub fn write_table<const N: usize>(out: &mut impl Write, header: &[&str; N], rows: &[[String; N]]) {
    let mut widths = header.map(str::len);
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }

    write_row(out, &header.map(ToOwned::to_owned), &widths);
    for row in rows {
        write_row(out, row, &widths);
    }
}

/// Writes one padded row.
fn write_row<const N: usize>(out: &mut impl Write, row: &[String; N], widths: &[usize; N]) {
    let mut line = String::new();
    for (i, cell) in row.iter().enumerate() {
        if i + 1 == N {
            line.push_str(cell);
        } else {
            line.push_str(cell);
            let pad = widths[i].saturating_sub(cell.chars().count()) + 2;
            line.push_str(&" ".repeat(pad));
        }
    }
    writeln!(out, "{line}").ok();
}

/// Renders a byte count the way a person reads one.
///
/// Base 1000, not 1024, and labelled `kB`/`MB`/`GB` — which is what macOS itself
/// reports in Finder and in `df`, so a number from `nodh` and a number from the Finder
/// window next to it agree. A run summary reading `4100000000` is not a report.
#[must_use]
pub fn human_bytes(bytes: u64) -> String {
    // Up to exabytes: `u64::MAX` bytes is 18 EB, so nothing can overflow the list and
    // fall out of the loop still labelled with the previous unit.
    const UNITS: [&str; 6] = ["kB", "MB", "GB", "TB", "PB", "EB"];
    const STEP: f64 = 1000.0;

    if bytes < 1000 {
        return format!("{bytes} B");
    }

    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes as f64;
    let mut unit = UNITS[0];

    for next in UNITS {
        unit = next;
        value /= STEP;
        if value < STEP {
            break;
        }
    }

    // One decimal below 10, none above: `4.1 GB` is informative, `412.7 MB` is noise.
    if value < 10.0 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

/// Asks a yes/no question on stdout and reads the answer from stdin.
///
/// Anything other than a leading `y`/`yes` — including a read error or EOF, which is
/// what a non-interactive run with no `--yes` looks like — is "no". A destructive
/// prompt defaults safe, not permissive.
///
/// Deliberately not gated on `stdin.is_terminal()`: a cron/launchd job's stdin is
/// `/dev/null` by default, which already hits the EOF case above, and gating on it
/// would make this untestable from a piped-stdin integration test — the closest thing
/// to a real "someone answered the prompt" this can be driven with.
#[must_use]
pub fn confirm(prompt: &str) -> bool {
    let mut out = std::io::stdout().lock();
    write!(out, "{prompt}").ok();
    out.flush().ok();
    answered_yes(std::io::stdin().lock())
}

/// The testable half of [`confirm`] — reading a real stdin can't be driven from a
/// unit test, but this can.
fn answered_yes(mut reader: impl std::io::BufRead) -> bool {
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

/// The format a read command should actually use.
///
/// Global `--json` wins over a per-command `--format`, so `nodh --json <anything>` is
/// machine output whatever the subcommand is. Without this rule `nodh --json ls` prints a
/// table, which is the sort of thing a script finds out about in production.
///
/// It only ever forces JSON on: `--json --format human` is not a combination anyone
/// types deliberately, and the safe reading of it is the one a pipe survives.
#[must_use]
pub fn format_for(json: bool, requested: OutputFormat) -> OutputFormat {
    if json { OutputFormat::Json } else { requested }
}

/// The stable name for an entry kind. See [`EntryKind::label`].
#[must_use]
pub fn kind_label(kind: EntryKind) -> &'static str {
    kind.label()
}

/// The stable name for a tracked entry's state. See [`FileState::label`].
#[must_use]
pub fn state_label(state: FileState) -> &'static str {
    state.label()
}

/// Encodes a string as a JSON string literal, quotes included.
///
/// Hand-rolled so the JSON output does not force `serde` derives onto the storage
/// structs — the wire shape is a public interface and should be written out
/// deliberately, not inherited from whatever the database happens to hold.
#[must_use]
pub fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Control characters have no literal form and must be escaped, or the
            // output is not parseable JSON.
            c if (c as u32) < 0x20 => {
                write!(out, "\\u{:04x}", c as u32).ok();
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Encodes a path as a JSON string.
///
/// Paths are byte sequences and JSON is text, so a path that is not valid UTF-8 cannot
/// be represented exactly. `to_string_lossy` is the honest option for *display*; the
/// index keeps the real bytes, and nothing reads this output back.
#[must_use]
pub fn json_path(path: &Path) -> String {
    json_string(&path.to_string_lossy())
}

/// Renders a duration the way someone reads it aloud: `3 hours`, `1 day`.
#[must_use]
pub fn humanise(secs: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;

    match secs {
        s if s < MINUTE => "moments".to_owned(),
        s if s < HOUR => plural(s / MINUTE, "minute"),
        s if s < DAY => plural(s / HOUR, "hour"),
        s => plural(s / DAY, "day"),
    }
}

/// `1 day` but `2 days`.
fn plural(n: u64, unit: &str) -> String {
    if n == 1 {
        format!("1 {unit}")
    } else {
        format!("{n} {unit}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered<const N: usize>(header: &[&str; N], rows: &[[String; N]]) -> String {
        let mut buf = Vec::new();
        write_table(&mut buf, header, rows);
        String::from_utf8(buf).unwrap()
    }

    #[test]
    fn table_columns_line_up() {
        let out = rendered(
            &["NAME", "PATH"],
            &[
                ["a".to_owned(), "/one".to_owned()],
                ["longer-name".to_owned(), "/two".to_owned()],
            ],
        );
        let lines: Vec<_> = out.lines().collect();
        assert_eq!(lines[0], "NAME         PATH");
        assert_eq!(lines[1], "a            /one");
        assert_eq!(lines[2], "longer-name  /two");
    }

    #[test]
    fn the_last_column_is_never_padded() {
        // Trailing whitespace in piped output is noise that breaks naive comparisons.
        let out = rendered(&["A", "B"], &[["x".to_owned(), "y".to_owned()]]);
        for line in out.lines() {
            assert_eq!(line.trim_end(), line, "trailing space in {line:?}");
        }
    }

    #[test]
    fn a_table_with_no_rows_still_prints_its_header() {
        let out = rendered(&["NAME"], &[]);
        assert_eq!(out, "NAME\n");
    }

    #[test]
    fn byte_counts_read_the_way_finder_reports_them() {
        // Base 1000 and kB/MB/GB, so a number from nodh and the one in the Finder window
        // next to it agree rather than differing by 7% for no visible reason.
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(999), "999 B");
        assert_eq!(human_bytes(1_000), "1.0 kB");
        assert_eq!(human_bytes(1_500), "1.5 kB");
        assert_eq!(human_bytes(999_999), "1000 kB");
        assert_eq!(human_bytes(4_100_000_000), "4.1 GB");
        assert_eq!(human_bytes(412_700_000), "413 MB");
        assert_eq!(human_bytes(u64::MAX), "18 EB");
    }

    #[test]
    fn the_global_json_flag_overrides_a_per_command_format() {
        assert_eq!(format_for(true, OutputFormat::Human), OutputFormat::Json);
        assert_eq!(format_for(true, OutputFormat::Json), OutputFormat::Json);
        // And never the other way: without the flag the command's own choice stands.
        assert_eq!(format_for(false, OutputFormat::Human), OutputFormat::Human);
        assert_eq!(format_for(false, OutputFormat::Json), OutputFormat::Json);
    }

    #[test]
    fn json_strings_escape_what_would_break_a_parser() {
        assert_eq!(json_string("plain"), "\"plain\"");
        assert_eq!(json_string("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(json_string("back\\slash"), "\"back\\\\slash\"");
        assert_eq!(json_string("two\nlines"), "\"two\\nlines\"");
        assert_eq!(json_string("bell\u{7}"), "\"bell\\u0007\"");
    }

    #[test]
    fn a_filename_with_a_quote_in_it_survives_json_output() {
        // Legal on every filesystem nodh reads, and the case a naive format! breaks on.
        let out = json_path(Path::new("/Volumes/He said \"no\".txt"));
        assert_eq!(out, "\"/Volumes/He said \\\"no\\\".txt\"");
    }

    #[test]
    fn only_a_leading_y_or_yes_confirms() {
        assert!(answered_yes(std::io::Cursor::new(b"y\n" as &[u8])));
        assert!(answered_yes(std::io::Cursor::new(b"Yes\n" as &[u8])));
        assert!(!answered_yes(std::io::Cursor::new(b"n\n" as &[u8])));
        assert!(!answered_yes(std::io::Cursor::new(b"\n" as &[u8])));
        // EOF — a non-interactive run with no `--yes` — is "no", not a panic.
        assert!(!answered_yes(std::io::Cursor::new(b"" as &[u8])));
    }

    #[test]
    fn caps_reports_carry_the_warning_for_a_lossy_filesystem() {
        let caps = LocationCaps {
            fs_type: "exfat".to_owned(),
            ..LocationCaps::default()
        };
        let mut buf = Vec::new();
        write_caps(&mut buf, &caps);
        let out = String::from_utf8(buf).unwrap();
        assert!(out.contains("ownership"), "{out}");
        assert!(out.contains("requires this tool"), "{out}");
    }

    #[test]
    fn durations_read_the_way_someone_says_them() {
        assert_eq!(humanise(5), "moments");
        assert_eq!(humanise(60), "1 minute");
        assert_eq!(humanise(180), "3 minutes");
        assert_eq!(humanise(3_600), "1 hour");
        assert_eq!(humanise(7_200), "2 hours");
        assert_eq!(humanise(86_400), "1 day");
        assert_eq!(humanise(9 * 86_400), "9 days");
    }
}
