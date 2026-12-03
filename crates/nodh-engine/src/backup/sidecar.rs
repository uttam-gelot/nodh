//! Accumulating `.nodhmeta` sidecars, one directory at a time.
//!
//! A sidecar holds the metadata its directory's entries have that the destination
//! filesystem could not store. On APFS none is ever written; on exFAT almost every
//! entry needs one, and without them the modes, ownership, extended attributes and
//! ACLs would exist only in `nodh.sqlite` on the laptop — which would make the drive
//! alone insufficient to restore from.
//!
//! # Why this can stream
//!
//! The walk yields one directory's entries contiguously, so this only ever holds the
//! entries of the directory currently being written. When the parent changes, the
//! previous one is flushed and the buffer is cleared. A million-file run never holds
//! more than one directory's worth.
//!
//! Every directory the run touches is flushed, including the ones with nothing
//! offloaded — that is what removes a stale sidecar left by an earlier run against a
//! lossier destination.

use nodh_core::meta::Meta;
use nodh_core::sidecar::SidecarEntry;
use nodh_core::traits::Sink;
use nodh_core::{NodhError, Result};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Collects offloaded metadata per directory and writes it out as the walk moves on.
#[derive(Debug, Default)]
pub struct Sidecars {
    /// The directory currently being accumulated, relative to the flow's root.
    current: Option<PathBuf>,
    /// Its offloaded entries so far.
    entries: Vec<SidecarEntry>,
}

impl Sidecars {
    /// Starts with nothing accumulated.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one entry, flushing the previous directory if this one is elsewhere.
    ///
    /// `offloaded` false still registers the directory, so a directory whose entries
    /// all became storable gets its stale sidecar removed rather than left behind.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Destination`] if a sidecar cannot be written.
    pub fn note(
        &mut self,
        sink: &dyn Sink,
        rel_path: &Path,
        meta: &Meta,
        offloaded: bool,
    ) -> Result<()> {
        let parent = rel_path.parent().unwrap_or(Path::new("")).to_path_buf();

        if self.current.as_ref() != Some(&parent) {
            self.flush(sink)?;
            self.current = Some(parent);
        }

        if offloaded {
            let name = rel_path.file_name().unwrap_or(OsStr::new(""));
            self.entries.push(SidecarEntry::new(name, meta));
        }
        Ok(())
    }

    /// Writes out whatever is accumulated and clears it.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Destination`] if the sidecar cannot be written.
    pub fn flush(&mut self, sink: &dyn Sink) -> Result<()> {
        let Some(dir) = self.current.take() else {
            return Ok(());
        };
        let entries = std::mem::take(&mut self.entries);
        sink.write_sidecar(&dir, &entries)
    }

    /// Whether a filename would collide with the sidecar `nodh` writes.
    ///
    /// A source file genuinely called `.nodhmeta` cannot be mirrored: the destination
    /// path is already spoken for, and writing it there would produce a file that the
    /// next run reads back as metadata. Refusing one entry is better than either
    /// silently dropping it or corrupting a directory's metadata.
    #[must_use]
    pub fn collides(rel_path: &Path) -> bool {
        rel_path.file_name() == Some(OsStr::new(nodh_core::sidecar::SIDECAR_FILE))
    }

    /// The error reported for a colliding filename.
    #[must_use]
    pub fn collision_error(rel_path: &Path) -> NodhError {
        NodhError::Validation {
            message: format!(
                "{} has the same name as the metadata sidecar nodh writes, so it cannot be \
                 mirrored; exclude it or rename it",
                rel_path.display()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodh_core::sidecar::{self, SIDECAR_FILE};
    use nodh_fs_local::LocalSink;
    use std::path::PathBuf;

    struct Dest(PathBuf);

    impl Dest {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodh-sidecars-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            std::fs::remove_dir_all(&path).ok();
            std::fs::create_dir_all(path.join("data")).unwrap();
            Self(path)
        }

        fn sink(&self) -> LocalSink {
            let caps = nodh_fs_local::probe(&self.0).unwrap();
            LocalSink::new(&self.0, caps)
        }

        fn read(&self, dir: &str) -> Option<sidecar::Sidecar> {
            let path = self.0.join("data").join(dir).join(SIDECAR_FILE);
            std::fs::read(path)
                .ok()
                .map(|bytes| sidecar::decode(&bytes).unwrap())
        }
    }

    impl Drop for Dest {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    fn meta() -> Meta {
        Meta {
            size: 1,
            mtime_ns: 1,
            ctime_ns: 1,
            btime_ns: None,
            atime_ns: 1,
            mode: 0o100_640,
            uid: 501,
            gid: 20,
            flags: 0,
            dev: 1,
            ino: 1,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        }
    }

    #[test]
    fn moving_to_another_directory_flushes_the_previous_one() {
        // The property that bounds memory: only the current directory is held.
        let dest = Dest::new("flush");
        let sink = dest.sink();
        std::fs::create_dir_all(dest.0.join("data/a")).unwrap();
        std::fs::create_dir_all(dest.0.join("data/b")).unwrap();

        let mut sidecars = Sidecars::new();
        sidecars
            .note(&sink, Path::new("a/1.txt"), &meta(), true)
            .unwrap();
        sidecars
            .note(&sink, Path::new("a/2.txt"), &meta(), true)
            .unwrap();

        assert!(
            dest.read("a").is_none(),
            "flushed before the parent changed"
        );

        sidecars
            .note(&sink, Path::new("b/3.txt"), &meta(), true)
            .unwrap();

        let written = dest.read("a").expect("a/.nodhmeta was not written");
        assert_eq!(written.entries.len(), 2);
        assert_eq!(sidecars.entries.len(), 1, "b's entry is still buffered");

        sidecars.flush(&sink).unwrap();
        assert_eq!(dest.read("b").unwrap().entries.len(), 1);
    }

    #[test]
    fn a_directory_with_nothing_offloaded_gets_no_sidecar() {
        // The APFS case: every field is stored on the file itself, so there is nothing
        // for a sidecar to hold and none should appear.
        let dest = Dest::new("lossless");
        let sink = dest.sink();
        std::fs::create_dir_all(dest.0.join("data/a")).unwrap();

        let mut sidecars = Sidecars::new();
        sidecars
            .note(&sink, Path::new("a/1.txt"), &meta(), false)
            .unwrap();
        sidecars.flush(&sink).unwrap();

        assert!(dest.read("a").is_none());
    }

    #[test]
    fn a_directory_that_stops_needing_a_sidecar_loses_the_stale_one() {
        // Reformat the drive from exFAT to APFS and re-run: the old sidecar describes
        // metadata that now lives on the files themselves, and a restore that read it
        // would apply yesterday's permissions.
        let dest = Dest::new("stale");
        let sink = dest.sink();
        std::fs::create_dir_all(dest.0.join("data/a")).unwrap();

        let mut sidecars = Sidecars::new();
        sidecars
            .note(&sink, Path::new("a/1.txt"), &meta(), true)
            .unwrap();
        sidecars.flush(&sink).unwrap();
        assert!(dest.read("a").is_some());

        let mut second = Sidecars::new();
        second
            .note(&sink, Path::new("a/1.txt"), &meta(), false)
            .unwrap();
        second.flush(&sink).unwrap();
        assert!(dest.read("a").is_none(), "the stale sidecar survived");
    }

    #[test]
    fn entries_at_the_flow_root_go_into_the_roots_own_sidecar() {
        let dest = Dest::new("root");
        let sink = dest.sink();

        let mut sidecars = Sidecars::new();
        sidecars
            .note(&sink, Path::new("top.txt"), &meta(), true)
            .unwrap();
        sidecars.flush(&sink).unwrap();

        assert_eq!(dest.read("").unwrap().entries.len(), 1);
    }

    #[test]
    fn flushing_with_nothing_accumulated_is_a_no_op() {
        let dest = Dest::new("noop");
        Sidecars::new().flush(&dest.sink()).unwrap();
    }

    #[test]
    fn a_source_file_named_like_the_sidecar_is_refused() {
        assert!(Sidecars::collides(Path::new("docs/.nodhmeta")));
        assert!(Sidecars::collides(Path::new(".nodhmeta")));
        assert!(!Sidecars::collides(Path::new("docs/.nodhmeta.txt")));
        assert!(!Sidecars::collides(Path::new("nodhmeta")));

        let err = Sidecars::collision_error(Path::new("docs/.nodhmeta"));
        assert_eq!(err.exit_code(), 2);
        assert!(format!("{err}").contains("docs/.nodhmeta"), "{err}");
    }
}
