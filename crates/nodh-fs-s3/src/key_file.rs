//! The private file that holds S3 keys, next to the catalog.
//!
//! It is a list of `NAME=value` lines under the names [`crate::credentials`] looks up. The
//! keys are plain text: the hourly job reads them with nobody there to unlock a keychain, so
//! the file's permissions are the protection. `nodh` refuses a file that others can read.
//!
//! `nodh` puts a comment above the lines it writes. That is how it knows later which keys it
//! may delete, and which ones a person wrote.

use crate::credentials::{Keys, SUFFIXES};
use nodh_core::{NodhError, Result};
use nodh_os::{Current, Platform as _};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{ErrorKind, Write as _};
use std::path::Path;
use std::time::Duration;

/// The file's name, in the catalog's folder.
pub const FILE_NAME: &str = "nodh_credentials";

/// How often to ask for the lock before giving up. The app and the command line hold it only
/// while they rewrite one small file.
const LOCK_ATTEMPTS: u32 = 100;
const LOCK_DELAY: Duration = Duration::from_millis(20);

/// Every `NAME=value` in the file; an absent file holds nothing.
pub(crate) fn read(path: &Path) -> Result<HashMap<String, String>> {
    parse(&read_text(path)?).map_err(|line| NodhError::Validation {
        // The line's number and not its text, which can hold a key.
        message: format!("line {line} of {} is not NAME=value", path.display()),
    })
}

/// Writes `keys` under `prefix`, in place of the lines the file has for it.
pub(crate) fn save(path: &Path, prefix: &str, keys: &Keys) -> Result<()> {
    rewrite(path, |text| {
        let mut text = without(text, prefix);
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        let values = [
            Some(&keys.access_key_id),
            Some(&keys.secret_access_key),
            keys.session_token.as_ref(),
        ];
        text.push_str(&marker(prefix));
        text.push('\n');
        for (suffix, value) in SUFFIXES.iter().zip(values) {
            if let Some(value) = value {
                // Always quoted, so a secret that has quotes of its own reads back whole.
                writeln!(text, "{prefix}_{suffix}=\"{value}\"").ok();
            }
        }
        Some(text)
    })
}

/// Deletes the lines [`save`] wrote for `prefix`, and leaves those a person wrote.
pub(crate) fn remove(path: &Path, prefix: &str) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    rewrite(path, |text| {
        let marker = marker(prefix);
        text.lines()
            .any(|line| line.trim() == marker)
            .then(|| without(text, prefix))
    })
}

/// The comment above the lines `nodh` wrote for `prefix`.
fn marker(prefix: &str) -> String {
    format!("# saved by nodh: {prefix}")
}

/// `text` without the lines of `prefix` and the marker above them.
fn without(text: &str, prefix: &str) -> String {
    let names = SUFFIXES.map(|suffix| format!("{prefix}_{suffix}"));
    let marker = marker(prefix);
    text.lines()
        .filter(|line| {
            line.trim() != marker
                && !matches!(parse_line(line), Ok(Some((name, _))) if names.iter().any(|n| n == name))
        })
        .fold(String::new(), |mut kept, line| {
            kept.push_str(line);
            kept.push('\n');
            kept
        })
}

/// Replaces the file with what `edit` makes of its text; `None` leaves it alone.
///
/// The lock keeps the app and a command from dropping each other's keys. The rename means
/// that a backup which reads the file meanwhile sees the old text or the new, never a part.
fn rewrite(path: &Path, edit: impl FnOnce(&str) -> Option<String>) -> Result<()> {
    let failed = |e| NodhError::destination_io(path, e);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    let _lock = lock(&path.with_extension("lock"))?;

    let Some(text) = edit(&read_text(path)?) else {
        return Ok(());
    };
    let staged = path.with_extension(format!("{}.tmp", crate::lock::unique_token()));
    let written = Current::create_private(&staged)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| Current::rename_replace(&staged, path));
    if written.is_err() {
        // It can hold keys. The write's own error is the one to report.
        Current::remove_file(&staged).ok();
    }
    written.map_err(failed)
}

/// Waits for the lock, which ends when the returned file is dropped.
fn lock(path: &Path) -> Result<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|e| NodhError::destination_io(path, e))?;
    for _ in 0..LOCK_ATTEMPTS {
        if Current::try_lock_exclusive(&file, path)? {
            return Ok(file);
        }
        std::thread::sleep(LOCK_DELAY);
    }
    Err(NodhError::Validation {
        message: "another nodh is changing the saved S3 keys. Try again".to_owned(),
    })
}

/// The file's text, empty when there is no file. Refuses one that others can read.
fn read_text(path: &Path) -> Result<String> {
    let unreadable = |e: &std::io::Error| NodhError::Validation {
        message: format!("could not read {}: {e}", path.display()),
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(unreadable(&e)),
    };
    if Current::open_to_others(path).map_err(|e| unreadable(&e))? {
        return Err(NodhError::Validation {
            message: format!(
                "other users of this computer can read {0}, which holds secret keys. Run: \
                 chmod 600 \"{0}\"",
                path.display()
            ),
        });
    }
    Ok(text)
}

/// Parses the whole text, or returns the number of the first line that is not understood.
fn parse(text: &str) -> std::result::Result<HashMap<String, String>, usize> {
    let mut values = HashMap::new();
    for (index, line) in text.lines().enumerate() {
        if let Some((name, value)) = parse_line(line).map_err(|()| index + 1)? {
            values.insert(name.to_owned(), value.to_owned());
        }
    }
    Ok(values)
}

/// Parses one `NAME=value` line. A blank line or a `#` comment is `None`. A leading `export`
/// and quotes around a value are accepted, so a block from a shell profile can be pasted in.
fn parse_line(line: &str) -> std::result::Result<Option<(&str, &str)>, ()> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (name, value) = line.split_once('=').ok_or(())?;
    Ok(Some((name.trim(), unquoted(value.trim()))))
}

fn unquoted(value: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(value)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A folder of one test's own, deleted when it ends.
    pub(crate) struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder() -> (Folder, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nodh-keys-{}", crate::lock::unique_token()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        (Folder(dir), path)
    }

    /// A key file with `text` in it.
    pub(crate) fn key_file(text: &str, mode: u32) -> (Folder, PathBuf) {
        let (dir, path) = folder();
        std::fs::write(&path, text).unwrap();
        Current::set_mode(&path, mode).unwrap();
        (dir, path)
    }

    fn keys(secret: &str, token: Option<&str>) -> Keys {
        Keys::new("AKIA", secret, token).unwrap()
    }

    #[test]
    fn saved_keys_read_back_whatever_characters_they_have() {
        for secret in [
            "a/b+c==",
            "\"quoted\"",
            "'x'",
            "with space # and hash",
            "\"",
        ] {
            let (_dir, path) = folder();
            save(&path, "P", &keys(secret, Some("t=k"))).unwrap();
            let values = read(&path).unwrap();
            assert_eq!(values["P_ACCESS_KEY_ID"], "AKIA");
            assert_eq!(values["P_SECRET_ACCESS_KEY"], secret);
            assert_eq!(values["P_SESSION_TOKEN"], "t=k");
        }
    }

    #[test]
    fn a_saved_file_is_closed_to_others_and_leaves_no_staged_copy() {
        let (dir, path) = folder();
        save(&path, "P", &keys("s", None)).unwrap();
        assert!(!Current::open_to_others(&path).unwrap());
        let staged = std::fs::read_dir(&dir.0)
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_string_lossy().ends_with(".tmp")
            })
            .count();
        assert_eq!(staged, 0);
    }

    #[test]
    fn replacing_keys_drops_the_old_token_and_keeps_every_other_line() {
        let (_dir, path) = key_file("# mine\nexport P_ACCESS_KEY_ID=old\nOTHER_X=1", 0o600);
        save(&path, "P", &keys("one", Some("token"))).unwrap();
        save(&path, "P", &keys("two", None)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# mine\nOTHER_X=1\n# saved by nodh: P\nP_ACCESS_KEY_ID=\"AKIA\"\n\
             P_SECRET_ACCESS_KEY=\"two\"\n"
        );
    }

    #[test]
    fn a_prefix_that_begins_like_another_is_left_alone() {
        let (_dir, path) = folder();
        save(&path, "P", &keys("one", None)).unwrap();
        save(&path, "P_2", &keys("two", None)).unwrap();
        remove(&path, "P").unwrap();
        let values = read(&path).unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!(values["P_2_SECRET_ACCESS_KEY"], "two");
    }

    #[test]
    fn removing_leaves_lines_that_a_person_wrote() {
        let text = "P_ACCESS_KEY_ID=mine\nP_SECRET_ACCESS_KEY=mine\n";
        let (_dir, path) = key_file(text, 0o600);
        remove(&path, "P").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn programs_that_save_at_the_same_time_lose_nothing() {
        let (_dir, path) = folder();
        std::thread::scope(|scope| {
            for n in 0..8 {
                let path = &path;
                scope.spawn(move || save(path, &format!("P{n}"), &keys("s", None)).unwrap());
            }
        });
        assert_eq!(read(&path).unwrap().len(), 16);
    }

    #[test]
    fn a_bad_line_is_named_by_number_and_not_quoted() {
        let (_dir, path) = key_file("A=b\nsupersecret\n", 0o600);
        let message = read(&path).unwrap_err().to_string();
        assert!(message.contains("line 2"), "{message}");
        assert!(!message.contains("supersecret"), "{message}");
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_file_that_others_can_read_is_refused() {
        let (_dir, path) = key_file("A=b", 0o644);
        let err = read(&path).unwrap_err();
        assert!(err.to_string().contains("chmod 600"), "{err}");
        assert!(save(&path, "P", &keys("s", None)).is_err());
    }
}
