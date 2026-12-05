//! File names that survive a filesystem with Windows naming rules.
//!
//! macOS, Linux and most of their filesystems accept any byte except `/` and NUL in a
//! name. NTFS and exFAT refuse `" * : < > ? \ |` and the control characters, and Windows
//! strips a trailing space or period. A backup of `notes: draft?.txt` to such a drive
//! would fail, and a restore of it to Windows would too.
//!
//! The fix is the table Microsoft's Services for Macintosh introduced ("SFM"): each
//! refused character becomes one code point in the Unicode private use area. macOS
//! applies the same table on exFAT and SMB, and Samba's `catia` module does too, so a
//! drive written here shows the right names when it is plugged into a Mac. The other
//! common choice, fullwidth look-alikes (`：`), collides with real Chinese and Japanese
//! punctuation, so a restore could not tell the two apart.
//!
//! Windows also refuses the device names `CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9` and
//! `LPT1`–`LPT9`, with any extension. Such a name gets an underscore after its base
//! (`nul.txt` becomes `nul_.txt`), the choice that keeps the data and leaves a file
//! Explorer can open. That step is one way: the catalog and the sidecar keep the real
//! name, and a restore to macOS or Linux uses it.
//!
//! Only valid UTF-8 names are mapped. A name that is not UTF-8 cannot be written to
//! NTFS or exFAT in any form, and leaving it alone keeps its bytes for the error report.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

/// First code point of the SFM range: U+F001 stands for byte 0x01.
const SFM_BASE: u32 = 0xF000;

/// The printable characters SFM maps, in table order from U+F020.
const SFM_PUNCTUATION: [char; 8] = ['"', '*', ':', '<', '>', '?', '\\', '|'];

/// Stands for a space at the end of a name.
const SFM_TRAILING_SPACE: char = '\u{F028}';
/// Stands for a period at the end of a name.
const SFM_TRAILING_PERIOD: char = '\u{F029}';

fn to_sfm(c: char) -> Option<char> {
    let code = u32::from(c);
    if (0x01..=0x1F).contains(&code) {
        return char::from_u32(SFM_BASE + code);
    }
    let index = SFM_PUNCTUATION.iter().position(|&p| p == c)?;
    char::from_u32(0xF020 + u32::try_from(index).ok()?)
}

fn from_sfm(c: char) -> Option<char> {
    let code = u32::from(c);
    match code {
        0xF001..=0xF01F => char::from_u32(code - SFM_BASE),
        0xF020..=0xF027 => SFM_PUNCTUATION
            .get(usize::try_from(code - 0xF020).ok()?)
            .copied(),
        _ if c == SFM_TRAILING_SPACE => Some(' '),
        _ if c == SFM_TRAILING_PERIOD => Some('.'),
        _ => None,
    }
}

/// The device names Windows reserves, matched against the part before the first `.`.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// The length of `name`'s base if that base is a reserved device name.
fn reserved_base_len(name: &str) -> Option<usize> {
    let base = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    RESERVED
        .iter()
        .any(|r| r.eq_ignore_ascii_case(base))
        .then_some(base.len())
}

/// `name` with every character NTFS and exFAT refuse replaced by its SFM code point, and
/// a reserved device name given an underscore after its base.
#[must_use]
pub fn encode_name(name: &str) -> Cow<'_, str> {
    let needs_trailing = name.ends_with(' ') || name.ends_with('.');
    let reserved = reserved_base_len(name);
    if !needs_trailing && reserved.is_none() && !name.chars().any(|c| to_sfm(c).is_some()) {
        return Cow::Borrowed(name);
    }
    let mut out: String = name.chars().map(|c| to_sfm(c).unwrap_or(c)).collect();
    if let Some(len) = reserved {
        // The base is ASCII, so `len` is a char boundary in `out` too.
        out.insert(len, '_');
    }
    if needs_trailing {
        let last = out.pop();
        out.push(match last {
            Some(' ') => SFM_TRAILING_SPACE,
            _ => SFM_TRAILING_PERIOD,
        });
    }
    Cow::Owned(out)
}

/// The original name of a name [`encode_name`] produced.
#[must_use]
pub fn decode_name(name: &str) -> Cow<'_, str> {
    if !name.chars().any(|c| from_sfm(c).is_some()) {
        return Cow::Borrowed(name);
    }
    Cow::Owned(name.chars().map(|c| from_sfm(c).unwrap_or(c)).collect())
}

/// Applies `map` to every normal component of `path` that is valid UTF-8.
fn map_components(path: &Path, map: fn(&str) -> Cow<'_, str>) -> Cow<'_, Path> {
    let changes = path.components().any(|c| match c {
        Component::Normal(part) => part
            .to_str()
            .is_some_and(|s| matches!(map(s), Cow::Owned(_))),
        _ => false,
    });
    if !changes {
        return Cow::Borrowed(path);
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => match part.to_str() {
                Some(s) => out.push(map(s).as_ref()),
                None => out.push(part),
            },
            other => out.push(other.as_os_str()),
        }
    }
    Cow::Owned(out)
}

/// `rel_path` as it is stored on a filesystem with Windows naming rules.
#[must_use]
pub fn encode_path(rel_path: &Path) -> Cow<'_, Path> {
    map_components(rel_path, encode_name)
}

/// The original relative path of one [`encode_path`] produced.
#[must_use]
pub fn decode_path(rel_path: &Path) -> Cow<'_, Path> {
    map_components(rel_path, decode_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_refused_character_round_trips() {
        let mut refused: Vec<char> = (1u8..=0x1F).map(char::from).collect();
        refused.extend(SFM_PUNCTUATION);
        for c in refused {
            let name = format!("a{c}b");
            let encoded = encode_name(&name);
            assert!(!encoded.contains(c), "{c:?} was left in {encoded:?}");
            assert_eq!(decode_name(&encoded), name, "{c:?}");
        }
    }

    #[test]
    fn the_table_matches_sfm() {
        assert_eq!(encode_name("a:b"), "a\u{F022}b");
        assert_eq!(encode_name("?"), "\u{F025}");
        assert_eq!(encode_name("\\"), "\u{F026}");
        assert_eq!(encode_name("\u{1}"), "\u{F001}");
    }

    #[test]
    fn only_the_last_space_or_period_is_mapped() {
        assert_eq!(encode_name("a b "), "a b\u{F028}");
        assert_eq!(encode_name("v1.."), "v1.\u{F029}");
        assert_eq!(decode_name("v1.\u{F029}"), "v1..");
        assert_eq!(decode_name("a b\u{F028}"), "a b ");
    }

    #[test]
    fn a_plain_name_is_borrowed_unchanged() {
        assert!(matches!(encode_name("photo 1.jpg"), Cow::Borrowed(_)));
        assert!(matches!(decode_name("photo 1.jpg"), Cow::Borrowed(_)));
        assert!(matches!(
            encode_path(Path::new("a/b.txt")),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn a_path_maps_each_component() {
        // `q:` leads with a plain folder: on Windows a leading `q:` is a drive prefix.
        let encoded = encode_path(Path::new("dir/q: one/two?/x."));
        assert_eq!(
            encoded,
            Path::new("dir")
                .join("q\u{F022} one")
                .join("two\u{F025}")
                .join("x\u{F029}")
        );
    }

    // Unix only: Windows reads a `q:` component as a drive, so the decoded path cannot
    // be built there. Windows never holds such a name in the first place.
    #[test]
    #[cfg(all(test, unix))]
    fn a_mapped_path_decodes_to_the_original() {
        let encoded = encode_path(Path::new("dir/q: one/two?/x."));
        assert_eq!(decode_path(&encoded), Path::new("dir/q: one/two?/x."));
    }

    #[test]
    fn a_reserved_device_name_gets_an_underscore_after_its_base() {
        assert_eq!(encode_name("CON"), "CON_");
        assert_eq!(encode_name("nul.txt"), "nul_.txt");
        assert_eq!(encode_name("Com1.tar.gz"), "Com1_.tar.gz");
        assert_eq!(encode_name("CONSOLE.txt"), "CONSOLE.txt");
        assert_eq!(encode_name("COM10"), "COM10");
        assert_eq!(encode_name("aux:1"), "aux:1".replace(':', "\u{F022}"));
    }
}
