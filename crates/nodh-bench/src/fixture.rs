//! Building the torture-test tree.
//!
//! PLAN.md Part 7 lists what a fixture has to contain, and the list is not decoration:
//! every item on it is something that has broken a real backup tool. Non-UTF8 names,
//! NFC/NFD pairs, hardlink clusters, `uchg` files, sparse files and a directory with a
//! hundred thousand entries are the cases where "it worked on my Documents folder" stops
//! being evidence.
//!
//! The tree is **deterministic**. Two builds with the same shape produce the same bytes,
//! so a benchmark run today and one next month are comparing the same work.

use nodh_core::{NodhError, Result};
use nodh_os::{Current, Platform as _};
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// How much of the tree to build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Profile {
    /// Seconds on a laptop. The shape of the real thing, at a size that fits a test loop.
    Quick,
    /// PLAN.md Part 7 item 6: a million small files beside a large one.
    Scale,
}

/// The counts a [`Profile`] expands to.
///
/// Separate from the profile so the CLI can override one number without inventing a third
/// profile for it — "scale, but with a 40 GB file" is a question worth asking once.
#[derive(Debug, Clone, Copy)]
pub struct Shape {
    /// Small files spread over `many/`, in buckets of a thousand.
    pub small_files: usize,
    /// Bytes in each of them.
    pub small_bytes: usize,
    /// Entries in the single wide directory.
    pub wide_entries: usize,
    /// Nesting depth under `deep/`.
    pub depth: usize,
    /// Size of the one large file.
    pub large_bytes: u64,
    /// Apparent size of the sparse file, almost all of which is a hole.
    pub sparse_bytes: u64,
}

impl Shape {
    /// The defaults for a profile.
    #[must_use]
    pub fn for_profile(profile: Profile) -> Self {
        match profile {
            Profile::Quick => Self {
                small_files: 2_000,
                small_bytes: 4 * 1024,
                wide_entries: 1_000,
                depth: 64,
                large_bytes: 64 * 1024 * 1024,
                sparse_bytes: 64 * 1024 * 1024,
            },
            Profile::Scale => Self {
                small_files: 1_000_000,
                small_bytes: 4 * 1024,
                wide_entries: 100_000,
                // Not the ">1000 levels" PLAN.md asks for: `PATH_MAX` on macOS is 1024
                // bytes and every syscall here takes an absolute path, so anything past
                // roughly 300 two-character components cannot be named at all. Reaching
                // further needs a `chdir`-relative walk, which is a test of the walker
                // rather than of the copy engine, and belongs with M5's restore work.
                depth: 300,
                large_bytes: 8 * 1024 * 1024 * 1024,
                sparse_bytes: 8 * 1024 * 1024 * 1024,
            },
        }
    }
}

/// What a build produced.
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Regular files created.
    pub files: u64,
    /// Directories created.
    pub dirs: u64,
    /// Symlinks created.
    pub links: u64,
    /// FIFOs and sockets created.
    pub special: u64,
    /// Logical bytes written, holes included.
    pub bytes: u64,
    /// Cases that were asked for and that this filesystem refused.
    ///
    /// Not a failure: a fixture on exFAT has no ACLs and no hardlinks, and the honest
    /// report says so rather than pretending the tree is complete.
    pub skipped: Vec<String>,
}

impl Report {
    /// Records a case the filesystem would not take.
    fn skip(&mut self, what: &str) {
        self.skipped.push(what.to_owned());
    }
}

/// Builds the whole tree under `out`, which must not already exist.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the tree cannot be written.
pub fn build(out: &Path, shape: &Shape) -> Result<Report> {
    let mut report = Report::default();
    mkdir(out, &mut report)?;

    // The awkward cases are built in full at every profile. They are a few dozen files,
    // and a benchmark that skipped them would be timing a tree the tool never meets.
    awkward_names(&out.join("awkward"), &mut report)?;
    links(&out.join("links"), &mut report)?;
    special(&out.join("special"), &mut report)?;
    modes(&out.join("modes"), &mut report)?;
    sparse(&out.join("sparse"), shape.sparse_bytes, &mut report)?;
    bulk(out, shape, &mut report)?;
    big(&out.join("big.bin"), shape.large_bytes, &mut report)?;

    // Last, and deliberately: `uchg` on a file makes that file unwritable, and an ACL
    // denying delete makes it unremovable. Everything else has to be in place first, and
    // `clear` is what undoes it.
    attrs(&out.join("attrs"), &mut report)?;

    Ok(report)
}

/// Strips the flags and ACLs that stop a tree from being deleted.
///
/// `rm -rf` cannot remove a `uchg` file or one whose ACL denies delete, so a fixture
/// built once and left behind is a directory the operator has to fight. This is the
/// counterpart to the last step of [`build`].
///
/// Best-effort per entry: one path that will not unlock is not a reason to leave the
/// other ten thousand locked.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if `out` cannot be read at all.
pub fn clear(out: &Path) -> Result<u64> {
    let mut cleared = 0;
    let mut stack = vec![out.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| NodhError::destination_io(&dir, e))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if Current::set_flags(&path, 0).is_ok() {
                cleared += 1;
            }
            Current::clear_acl(&path).ok();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(path);
            }
        }
    }

    Current::set_flags(out, 0).ok();
    Ok(cleared)
}

/// Names a filesystem is allowed to hold and a tool is likely to mishandle.
///
/// Every one of these is written with [`try_write`], not [`write`]: which names a volume
/// accepts is exactly what varies between APFS, exFAT and SMB, and a fixture that aborts
/// on the first refusal can only ever be built on one filesystem.
fn awkward_names(dir: &Path, report: &mut Report) -> Result<()> {
    mkdir(dir, report)?;

    // Raw bytes that are not valid UTF-8. Legal on Linux filesystems and on the wire, and
    // *rejected by APFS*, which enforces UTF-8 in names — so on a Mac this is normally a
    // skip. It stays in the list because a source can still be an SMB or NFS mount that
    // holds one, and because that is precisely the name a tool storing paths as `String`
    // cannot represent.
    let raw = OsStr::from_bytes(b"non-utf8-\xff\xfe.bin");
    try_write(
        &dir.join(raw),
        b"invalid utf-8 in the name",
        "non-utf8 name",
        report,
    );

    try_write(
        &dir.join("emoji-\u{1f4be}\u{1f5c4}.bin"),
        b"emoji",
        "emoji name",
        report,
    );

    // The same word twice: composed, then decomposed. APFS is normalisation-insensitive
    // for lookups, so these may collapse into one file — which is itself the thing worth
    // seeing in a report rather than asserting about.
    try_write(&dir.join("caf\u{e9}-nfc.txt"), b"nfc", "nfc name", report);
    try_write(&dir.join("cafe\u{301}-nfd.txt"), b"nfd", "nfd name", report);

    let long = format!("{}.txt", "l".repeat(246));
    try_write(&dir.join(long), b"a 250-byte name", "250-byte name", report);

    try_write(
        &dir.join("with space and 'quote\".txt"),
        b"quoted",
        "quoted name",
        report,
    );
    write(&dir.join(".hidden-by-name"), b"dotfile", report)?;
    write(&dir.join("empty.bin"), b"", report)?;

    Ok(())
}

/// Symlinks of every shape, and a hardlink cluster.
fn links(dir: &Path, report: &mut Report) -> Result<()> {
    mkdir(dir, report)?;
    let target = write(&dir.join("target.txt"), b"the target", report)?;

    symlink(Path::new("target.txt"), &dir.join("rel-link"), report);
    symlink(&target, &dir.join("abs-link"), report);
    symlink(Path::new("nowhere.txt"), &dir.join("broken-link"), report);

    // A pair that resolves into each other. Following symlinks without loop detection
    // turns this into an unbounded walk, which is why `ScanCfg::follow_symlinks` is off.
    symlink(Path::new("loop-b"), &dir.join("loop-a"), report);
    symlink(Path::new("loop-a"), &dir.join("loop-b"), report);

    // Three paths, one inode. A tool that copies the bytes three times produces a restore
    // where editing one path leaves the other two stale.
    let first = write(&dir.join("cluster-1.bin"), b"shared inode", report)?;
    for n in 2..=3 {
        let path = dir.join(format!("cluster-{n}.bin"));
        if fs::hard_link(&first, &path).is_err() {
            report.skip("hardlinks");
            break;
        }
        report.files += 1;
    }

    Ok(())
}

/// A FIFO and a socket: present in a home directory, and not mirrorable.
fn special(dir: &Path, report: &mut Report) -> Result<()> {
    mkdir(dir, report)?;

    // `/usr/bin/mkfifo` rather than the syscall: this crate carries
    // `#![forbid(unsafe_code)]` like every other one outside `nodh-os`, and a
    // fixture build is the one context where spawning costs nothing — it holds no run
    // lock, which is the hazard PLAN.md Part 6 records against the run path.
    let made = std::process::Command::new("/usr/bin/mkfifo")
        .arg(dir.join("pipe"))
        .status()
        .is_ok_and(|s| s.success());
    if made {
        report.special += 1;
    } else {
        report.skip("fifo");
    }

    // `sun_path` is 104 bytes, so a fixture built under a long path gets no socket. That
    // is a limit on *binding* one, not on backing one up, and the skip says so.
    match std::os::unix::net::UnixListener::bind(dir.join("socket")) {
        Ok(listener) => {
            // Dropping the listener leaves the socket file on disk, which is the entry
            // the walk has to classify.
            drop(listener);
            report.special += 1;
        }
        Err(_) => report.skip("socket"),
    }

    Ok(())
}

/// Permission bits a copy has to reproduce exactly, including the ones it cannot read.
fn modes(dir: &Path, report: &mut Report) -> Result<()> {
    mkdir(dir, report)?;

    // `setgid.bin` usually comes back as plain 0755: the kernel strips `S_ISGID` when a
    // non-root process sets it on a file whose group it does not belong to, which is what
    // happens under `/tmp` (group `wheel`). Left in because on a source where it *does*
    // stick, dropping it on the way to the destination is a privilege change.
    for (name, mode) in [
        ("setuid.bin", 0o4755),
        ("setgid.bin", 0o2755),
        ("read-only.txt", 0o400),
        // Unreadable by its own owner. The entry still has to be walked, indexed and
        // reported as a failure rather than skipped in silence.
        ("no-access.txt", 0o000),
        ("executable.sh", 0o755),
    ] {
        let path = write(&dir.join(name), b"mode fixture", report)?;
        if fs::set_permissions(&path, fs::Permissions::from_mode(mode)).is_err() {
            report.skip(name);
        }
    }

    Ok(())
}

/// A file whose apparent size is mostly hole.
fn sparse(dir: &Path, bytes: u64, report: &mut Report) -> Result<()> {
    mkdir(dir, report)?;

    let path = dir.join("sparse.bin");
    let file = fs::File::create(&path).map_err(|e| NodhError::destination_io(&path, e))?;
    file.set_len(bytes)
        .map_err(|e| NodhError::destination_io(&path, e))?;

    // One real extent at the very end, so the file is not entirely a hole and the tail is
    // something a truncated copy would be caught by.
    let mut file = file;
    std::io::Seek::seek(&mut file, std::io::SeekFrom::End(-8))
        .map_err(|e| NodhError::destination_io(&path, e))?;
    file.write_all(b"sparsend")
        .map_err(|e| NodhError::destination_io(&path, e))?;

    report.files += 1;
    report.bytes += bytes;
    Ok(())
}

/// Extended attributes, an ACL, and the two flags that make a file hard to replace.
fn attrs(dir: &Path, report: &mut Report) -> Result<()> {
    mkdir(dir, report)?;

    let xattrs = write(&dir.join("with-xattrs.txt"), b"has attributes", report)?;
    for (name, value) in [
        ("com.apple.quarantine", &b"0081;00000000;nodh-bench;"[..]),
        ("user.nodh.bench", &b"fixture"[..]),
    ] {
        if xattr::set(&xattrs, name, value).is_err() {
            report.skip(name);
        }
    }

    let hidden = write(&dir.join("hidden.txt"), b"UF_HIDDEN", report)?;
    if Current::set_flags(&hidden, 0x0000_8000).is_err() {
        report.skip("UF_HIDDEN");
    }

    // `chmod +a` rather than a hand-written ACL: `acl_from_text` wants the UUID form that
    // `acl_to_text` emits, and `chmod` is the only thing that reliably produces one.
    // Spawning is fine here — a fixture build holds no run lock. See PLAN.md Part 6 on
    // why the run path itself must not spawn.
    let acl = write(&dir.join("deny-delete.txt"), b"protected", report)?;
    let applied = std::process::Command::new("/bin/chmod")
        .arg("+a")
        .arg("everyone deny delete")
        .arg(&acl)
        .status()
        .is_ok_and(|s| s.success());
    if !applied {
        report.skip("acl");
    }

    // Truly last. Everything after this would be writing into a locked tree.
    let immutable = write(&dir.join("immutable.txt"), b"chflags uchg", report)?;
    if Current::set_flags(&immutable, 0x0000_0002).is_err() {
        report.skip("UF_IMMUTABLE");
    }

    Ok(())
}

/// The bulk: many small files, one wide directory, one deep chain.
fn bulk(out: &Path, shape: &Shape, report: &mut Report) -> Result<()> {
    let many = out.join("many");
    mkdir(&many, report)?;
    let mut body = vec![0u8; shape.small_bytes];
    for i in 0..shape.small_files {
        // Buckets of a thousand: a single directory of a million entries is the `wide/`
        // case, and having the bulk share it would measure one pathology twice.
        if i % 1_000 == 0 {
            mkdir(&many.join(format!("{:05}", i / 1_000)), report)?;
        }
        fill(&mut body, u64::try_from(i).unwrap_or(0));
        let path = many
            .join(format!("{:05}", i / 1_000))
            .join(format!("f{i:07}.bin"));
        write(&path, &body, report)?;
    }

    let wide = out.join("wide");
    mkdir(&wide, report)?;
    for i in 0..shape.wide_entries {
        write(&wide.join(format!("w{i:07}.bin")), b"wide", report)?;
    }

    let mut deep = out.join("deep");
    mkdir(&deep, report)?;
    for _ in 0..shape.depth {
        deep = deep.join("d");
        mkdir(&deep, report)?;
    }
    write(&deep.join("leaf.txt"), b"the bottom", report)?;

    Ok(())
}

/// One large file, filled with bytes that do not compress.
fn big(path: &Path, bytes: u64, report: &mut Report) -> Result<()> {
    let mut file = fs::File::create(path).map_err(|e| NodhError::destination_io(path, e))?;
    let mut chunk = vec![0u8; 1024 * 1024];
    let mut written = 0u64;
    let mut seed = 0u64;

    while written < bytes {
        fill(&mut chunk, seed);
        seed += 1;
        let take = usize::try_from(bytes - written).unwrap_or(chunk.len());
        let take = take.min(chunk.len());
        file.write_all(&chunk[..take])
            .map_err(|e| NodhError::destination_io(path, e))?;
        written += u64::try_from(take).unwrap_or(0);
    }

    report.files += 1;
    report.bytes += bytes;
    Ok(())
}

/// Deterministic pseudo-random bytes.
///
/// An LCG rather than zeros or a repeating pattern: a destination filesystem with
/// compression or dedup would otherwise write almost nothing and report a throughput the
/// tool will never see again.
fn fill(buf: &mut [u8], seed: u64) {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for byte in buf.iter_mut() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        *byte = u8::try_from((state >> 33) & 0xFF).unwrap_or(0);
    }
}

/// Creates a directory and counts it.
fn mkdir(path: &Path, report: &mut Report) -> Result<()> {
    fs::create_dir_all(path).map_err(|e| NodhError::destination_io(path, e))?;
    report.dirs += 1;
    Ok(())
}

/// Writes a file and counts it, returning where it went.
fn write(path: &Path, body: &[u8], report: &mut Report) -> Result<PathBuf> {
    fs::write(path, body).map_err(|e| NodhError::destination_io(path, e))?;
    report.files += 1;
    report.bytes += u64::try_from(body.len()).unwrap_or(0);
    Ok(path.to_path_buf())
}

/// Writes a file whose *name* the volume is allowed to reject.
///
/// A refusal is recorded under `what` and the build carries on. The distinction from
/// [`write`] is deliberate: a volume that will not take an emoji is a fact about the
/// volume, while a volume that will not take `many/00000/f0000000.bin` is out of space.
fn try_write(path: &Path, body: &[u8], what: &str, report: &mut Report) {
    if write(path, body, report).is_err() {
        report.skip(what);
    }
}

/// Creates a symlink and counts it. A link that will not create is reported, not fatal.
fn symlink(target: &Path, link: &Path, report: &mut Report) {
    if std::os::unix::fs::symlink(target, link).is_ok() {
        report.links += 1;
    } else {
        report.skip("symlink");
    }
}
