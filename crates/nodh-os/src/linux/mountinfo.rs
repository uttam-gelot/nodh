//! `/proc/self/mountinfo`: the kernel's list of mounts, read without a subprocess.
//!
//! The filesystem type, the volume list and the backing device all come from here.
//! `statfs` on Linux gives only a magic number for the type, and `ntfs3`, `fuseblk` and
//! `exfat` need the name.

use std::path::{Path, PathBuf};

const MOUNTINFO: &str = "/proc/self/mountinfo";

/// One line of `mountinfo`, reduced to the fields `nodh` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    /// Device number of the filesystem, as `st_dev` reports it.
    pub major: u32,
    /// See [`Mount::major`].
    pub minor: u32,
    /// Where the filesystem is mounted: the mount point.
    pub target: PathBuf,
    /// The filesystem type, such as `ext4` or `exfat`.
    pub fs_type: String,
    /// What was mounted: a device path such as `/dev/sdb1`, or a name such as `tmpfs`.
    pub source: String,
}

/// Reads and parses the mount list.
pub fn read() -> std::io::Result<Vec<Mount>> {
    Ok(parse(&std::fs::read_to_string(MOUNTINFO)?))
}

/// The path of the mount list, for error messages.
pub fn path() -> &'static Path {
    Path::new(MOUNTINFO)
}

/// Parses `mountinfo` text. A line that does not parse is skipped, not fatal: a mount
/// list with one odd entry still answers for the rest.
pub fn parse(text: &str) -> Vec<Mount> {
    text.lines().filter_map(parse_line).collect()
}

/// `36 35 98:0 /mnt1 /mnt/parent rw,noatime master:1 - ext3 /dev/root rw`
///
/// The optional fields before ` - ` vary in number, so the type and source are read
/// from after that separator.
fn parse_line(line: &str) -> Option<Mount> {
    let (head, tail) = line.split_once(" - ")?;
    let mut head = head.split(' ');
    let _id = head.next()?;
    let _parent = head.next()?;
    let (major, minor) = head.next()?.split_once(':')?;
    let _root = head.next()?;
    let target = unescape(head.next()?);
    let mut tail = tail.split(' ');
    let fs_type = tail.next()?.to_owned();
    let source = unescape(tail.next()?);
    Some(Mount {
        major: major.parse().ok()?,
        minor: minor.parse().ok()?,
        target: PathBuf::from(target),
        fs_type,
        source,
    })
}

/// Reverses the kernel's octal escapes: `\040` space, `\011` tab, `\012` newline,
/// `\134` backslash. A volume label with a space shows up as `/media/me/My\040Drive`.
fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        if byte == b'\\'
            && let Some(value) = bytes.get(i + 1..i + 4).and_then(octal)
        {
            out.push(value);
            i += 4;
            continue;
        }
        out.push(byte);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Three octal digits as one byte, or `None` if they are not that.
fn octal(digits: &[u8]) -> Option<u8> {
    digits.iter().try_fold(0u8, |acc, &d| {
        (b'0'..=b'7')
            .contains(&d)
            .then(|| acc.checked_mul(8)?.checked_add(d - b'0'))
            .flatten()
    })
}

/// The mount that holds `path`: the one with the longest mount point `path` starts with.
/// `path` must be absolute and should be canonical, or a symlink can point the match at
/// the wrong mount.
pub fn containing<'a>(mounts: &'a [Mount], path: &Path) -> Option<&'a Mount> {
    mounts
        .iter()
        .filter(|m| path.starts_with(&m.target))
        .max_by_key(|m| m.target.as_os_str().len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
22 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
25 22 0:22 / /proc rw,nosuid shared:12 - proc proc rw
90 22 8:17 / /media/me/My\\040Drive rw,nosuid,nodev,relatime shared:50 - exfat /dev/sdb1 rw
91 22 8:33 / /run/media/me/BACKUP rw shared:51 master:2 - ext4 /dev/sdc1 rw
garbage line
";

    #[test]
    fn parses_fields_around_the_optional_ones() {
        let mounts = parse(SAMPLE);
        assert_eq!(mounts.len(), 4);
        assert_eq!(mounts[3].fs_type, "ext4");
        assert_eq!(mounts[3].source, "/dev/sdc1");
        assert_eq!((mounts[3].major, mounts[3].minor), (8, 33));
    }

    #[test]
    fn an_escaped_space_in_a_label_comes_back_as_a_space() {
        let mounts = parse(SAMPLE);
        assert_eq!(mounts[2].target, Path::new("/media/me/My Drive"));
    }

    #[test]
    fn a_backslash_not_followed_by_octal_digits_is_kept() {
        assert_eq!(unescape("a\\9zz"), "a\\9zz");
        assert_eq!(unescape("end\\"), "end\\");
        assert_eq!(unescape("x\\134y"), "x\\y");
    }

    #[test]
    fn the_longest_matching_mount_point_wins() {
        let mounts = parse(SAMPLE);
        let m = containing(&mounts, Path::new("/media/me/My Drive/backups")).unwrap();
        assert_eq!(m.fs_type, "exfat");
        let root = containing(&mounts, Path::new("/home/me")).unwrap();
        assert_eq!(root.fs_type, "ext4");
    }

    #[test]
    fn a_sibling_with_a_longer_name_does_not_match() {
        let mounts = parse(SAMPLE);
        let m = containing(&mounts, Path::new("/media/me/My DriveX")).unwrap();
        assert_eq!(m.target, Path::new("/"));
    }
}
