//! Helpers that are the same on every OS. No OS code.

use nodh_core::{NodhError, Result};
use std::path::{Path, PathBuf};

/// The subdirectories of `root`, sorted.
///
/// How macOS lists `/Volumes`, and how a test or a sandboxed box points volume discovery
/// at a fixture folder through `NODH_VOLUMES_DIR`. Entries that vanish during the scan
/// are skipped. Sorted, so two runs, and test assertions, see the same order.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if `root` cannot be listed at all.
pub fn subdirs(root: &Path) -> Result<Vec<PathBuf>> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .map_err(|e| NodhError::destination_io(root, e))?
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    Ok(dirs)
}

/// The first `count` components of `path`, or `None` when it has fewer. Each OS uses it
/// to cut a path on a volume down to the volume's mount point.
pub fn leading_components(path: &Path, count: usize) -> Option<PathBuf> {
    let mut components = path.components();
    let prefix: PathBuf = components.by_ref().take(count).collect();
    (prefix.components().count() == count).then_some(prefix)
}

/// Moves a file into its volume's trash, so `--delete-source=trash` can be recovered
/// from rather than gone for good.
///
/// The trash is per volume, not one folder: macOS uses `~/.Trash` on the boot volume
/// and `.Trashes/<uid>` elsewhere, and the Recycle Bin is per drive too. A source is
/// often on another volume (an SD card, an external drive), so a hand-rolled `rename`
/// would fail with `EXDEV` or land in the wrong trash. The `trash` crate calls the real
/// platform API on every OS `nodh` builds for.
///
/// # Errors
///
/// Returns [`NodhError::DeleteSource`] if the move fails.
pub fn move_to_trash(path: &Path) -> Result<()> {
    trash::delete(path).map_err(|e| NodhError::delete_source_io(path, std::io::Error::other(e)))
}

/// 100 ns ticks between the FILETIME epoch (1601-01-01) and the Unix epoch.
#[cfg_attr(not(windows), allow(dead_code))]
const FILETIME_UNIX_OFFSET: i128 = 116_444_736_000_000_000;

/// A Windows FILETIME (100 ns ticks since 1601) as nanoseconds since the Unix epoch, the
/// unit every other field of the catalog uses.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn filetime_to_unix_ns(ticks: i64) -> i128 {
    (i128::from(ticks) - FILETIME_UNIX_OFFSET) * 100
}

/// The reverse of [`filetime_to_unix_ns`]. Rounds down to the 100 ns tick, and clamps to
/// the range a FILETIME can hold.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn unix_ns_to_filetime(ns: i128) -> i64 {
    let ticks = ns.div_euclid(100) + FILETIME_UNIX_OFFSET;
    i64::try_from(ticks.clamp(0, i128::from(i64::MAX))).unwrap_or(i64::MAX)
}

/// A POSIX `st_mode` for an OS that has none.
///
/// Windows stores a type and a read-only bit. Building a mode from them keeps every
/// shared caller (`kind_from_mode`, the restore rules) working unchanged: a directory is
/// `0o040755`, a link `0o120777`, a file `0o100644`, or `0o100444` when read-only.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn synthetic_mode(is_dir: bool, is_symlink: bool, read_only: bool) -> u32 {
    match (is_symlink, is_dir, read_only) {
        (true, _, _) => 0o120_777,
        (false, true, _) => 0o040_755,
        (false, false, true) => 0o100_444,
        (false, false, false) => 0o100_644,
    }
}

/// Decodes WTF-8, the form `OsStr::as_encoded_bytes` gives on Windows, into UTF-16 code
/// units. `None` if the bytes are not WTF-8.
///
/// WTF-8 is UTF-8 that also allows an unpaired surrogate, which is how Windows keeps a
/// file name that is not valid UTF-16. Decoding by hand and handing the units to
/// `OsString::from_wide` avoids `from_encoded_bytes_unchecked`, whose contract a
/// corrupt or foreign catalog could break.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn wtf8_to_wide(bytes: &[u8]) -> Option<Vec<u16>> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let lead = bytes[i];
        let (len, min, init) = match lead {
            0x00..=0x7F => (1, 0, u32::from(lead)),
            0xC2..=0xDF => (2, 0x80, u32::from(lead & 0x1F)),
            0xE0..=0xEF => (3, 0x800, u32::from(lead & 0x0F)),
            0xF0..=0xF4 => (4, 0x1_0000, u32::from(lead & 0x07)),
            _ => return None,
        };
        let tail = bytes.get(i + 1..i + len)?;
        let mut code = init;
        for &b in tail {
            if b & 0xC0 != 0x80 {
                return None;
            }
            code = (code << 6) | u32::from(b & 0x3F);
        }
        if code < min || code > 0x10_FFFF {
            return None;
        }
        if code >= 0x1_0000 {
            let v = code - 0x1_0000;
            out.push(u16::try_from(0xD800 + (v >> 10)).ok()?);
            out.push(u16::try_from(0xDC00 + (v & 0x3FF)).ok()?);
        } else {
            let unit = u16::try_from(code).ok()?;
            // WTF-8 never encodes a surrogate pair as two 3-byte sequences: a lead
            // surrogate followed by a trail one must have been written as 4 bytes.
            if (0xDC00..=0xDFFF).contains(&unit)
                && out
                    .last()
                    .is_some_and(|prev| (0xD800..=0xDBFF).contains(prev))
                && len == 3
                && i >= 3
                && bytes[i - 3] == 0xED
            {
                return None;
            }
            out.push(unit);
        }
        i += len;
    }
    Some(out)
}

/// The path separator of this OS, as a byte.
const NATIVE_SEPARATOR: u8 = std::path::MAIN_SEPARATOR as u8;

/// `bytes` with each native separator replaced by `/`. Borrowed, unchanged, where `/`
/// is already the separator.
pub(crate) fn to_stored_separators(bytes: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    swap_separator(bytes, NATIVE_SEPARATOR, b'/')
}

/// `bytes` with each `/` replaced by the native separator: the reverse of
/// [`to_stored_separators`].
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn from_stored_separators(bytes: Vec<u8>) -> Vec<u8> {
    match swap_separator(&bytes, b'/', NATIVE_SEPARATOR) {
        std::borrow::Cow::Borrowed(_) => bytes,
        std::borrow::Cow::Owned(swapped) => swapped,
    }
}

fn swap_separator(bytes: &[u8], from: u8, to: u8) -> std::borrow::Cow<'_, [u8]> {
    if from == to || !bytes.contains(&from) {
        return std::borrow::Cow::Borrowed(bytes);
    }
    std::borrow::Cow::Owned(
        bytes
            .iter()
            .map(|&b| if b == from { to } else { b })
            .collect(),
    )
}

/// The longest path the classic Windows API (and so Explorer) accepts without `\?\`.
const MAX_PATH: usize = 260;

/// `path` without the `\?\` prefix Windows' `canonicalize` adds, when the plain form
/// means the same file: `\?\C:\x` becomes `C:\x` and `\?\UNC\srv\share` becomes
/// `\srv\share`. The rule the `dunce` crate uses.
///
/// Kept verbatim when the plain form would be read differently: longer than
/// `MAX_PATH`, or a component the classic API would rewrite (a trailing space or
/// period, a reserved device name) or reject.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn strip_verbatim(path: &str) -> Option<String> {
    let (plain, rest) = if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        (format!(r"\\{rest}"), rest)
    } else {
        let rest = path.strip_prefix(r"\\?\")?;
        let drive = rest.as_bytes();
        if drive.len() < 2 || !drive[0].is_ascii_alphabetic() || drive[1] != b':' {
            return None;
        }
        (rest.to_owned(), rest)
    };
    if plain.len() >= MAX_PATH {
        return None;
    }
    let safe = rest.split('\\').skip(1).all(|part| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && !part.ends_with(' ')
            && !part.ends_with('.')
            && !part.contains('/')
            && nodh_core::portable_name::encode_name(part) == part
    });
    safe.then_some(plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn filetime_round_trips_through_unix_nanoseconds() {
        // 2020-01-01T00:00:00Z.
        let ticks = 132_223_104_000_000_000_i64;
        assert_eq!(filetime_to_unix_ns(ticks), 1_577_836_800_000_000_000);
        assert_eq!(unix_ns_to_filetime(1_577_836_800_000_000_099), ticks);
        assert_eq!(unix_ns_to_filetime(filetime_to_unix_ns(ticks)), ticks);
        assert_eq!(unix_ns_to_filetime(-200_000_000_000_000_000_000), 0);
    }

    #[test]
    fn a_synthetic_mode_classifies_like_a_real_one() {
        assert_eq!(synthetic_mode(false, false, false), 0o100_644);
        assert_eq!(synthetic_mode(false, false, true), 0o100_444);
        assert_eq!(synthetic_mode(true, false, true), 0o040_755);
        assert_eq!(synthetic_mode(true, true, false), 0o120_777);
    }

    #[test]
    fn wtf8_decodes_utf8_and_lone_surrogates() {
        assert_eq!(
            wtf8_to_wide("aé✓😀".as_bytes()).unwrap(),
            "aé✓😀".encode_utf16().collect::<Vec<_>>()
        );
        // A lone lead surrogate U+D800, as WTF-8 writes it.
        assert_eq!(
            wtf8_to_wide(&[0x61, 0xED, 0xA0, 0x80]).unwrap(),
            vec![0x61, 0xD800]
        );
    }

    #[test]
    fn wtf8_rejects_what_it_cannot_have_written() {
        assert!(wtf8_to_wide(&[0xFF]).is_none());
        assert!(wtf8_to_wide(&[0xC0, 0x80]).is_none(), "overlong NUL");
        assert!(wtf8_to_wide(&[0xE2, 0x9C]).is_none(), "truncated");
        // A surrogate pair split into two 3-byte sequences.
        assert!(wtf8_to_wide(&[0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80]).is_none());
    }

    #[test]
    fn subdirs_lists_only_directories_in_sorted_order() {
        let root = std::env::temp_dir().join(format!("nodh-os-subdirs-{}", std::process::id()));
        fs::create_dir_all(root.join("b")).unwrap();
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join("file.txt"), b"x").unwrap();

        let found = subdirs(&root).unwrap();
        assert_eq!(found, vec![root.join("a"), root.join("b")]);

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn leading_components_needs_the_full_count() {
        assert_eq!(
            leading_components(Path::new("/Volumes/HDD/backups"), 3),
            Some(PathBuf::from("/Volumes/HDD"))
        );
        assert_eq!(leading_components(Path::new("/Volumes"), 3), None);
    }

    #[test]
    fn subdirs_of_a_missing_root_is_a_destination_error() {
        let err = subdirs(Path::new("/definitely/not/here")).unwrap_err();
        assert!(matches!(err, NodhError::Destination { .. }), "{err}");
    }

    #[test]
    fn a_separator_swap_is_reversible_and_borrows_when_nothing_changes() {
        assert!(matches!(
            swap_separator(b"a/b", b'/', b'/'),
            std::borrow::Cow::Borrowed(_)
        ));
        assert!(matches!(
            swap_separator(b"ab", b'\\', b'/'),
            std::borrow::Cow::Borrowed(_)
        ));
        let stored = swap_separator(b"photos\\2024\\a.jpg", b'\\', b'/');
        assert_eq!(stored.as_ref(), b"photos/2024/a.jpg");
        assert_eq!(
            swap_separator(&stored, b'/', b'\\').as_ref(),
            b"photos\\2024\\a.jpg"
        );
    }

    #[test]
    fn a_verbatim_path_is_stripped_only_when_the_plain_form_means_the_same() {
        assert_eq!(
            strip_verbatim(r"\\?\C:\Users\a").as_deref(),
            Some(r"C:\Users\a")
        );
        assert_eq!(
            strip_verbatim(r"\\?\UNC\srv\share\x").as_deref(),
            Some(r"\\srv\share\x")
        );
        assert_eq!(strip_verbatim(r"\\?\C:\a\con.txt"), None);
        assert_eq!(strip_verbatim(r"\\?\C:\a\b."), None);
        assert_eq!(strip_verbatim(r"\\?\Volume{x}\a"), None);
        assert_eq!(strip_verbatim(r"C:\a"), None);
        let long = format!(r"\\?\C:\{}", "a".repeat(300));
        assert_eq!(strip_verbatim(&long), None);
    }
}
