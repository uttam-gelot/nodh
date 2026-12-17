//! `nodh reindex <flow>` — rebuilds a flow's `files` rows from what is actually on the
//! destination, for when the local catalog is lost or no longer trusted.
//!
//! Two evidentiary tiers, because the destination alone cannot answer everything a
//! `files` row claims:
//!
//! - **The destination's own end-of-run snapshot** (`index.sqlite`, or `index.sqlite.bak`
//!   one generation behind) is trusted verbatim where it covers a path still present at
//!   the destination — it is itself a filtered, tested export of a real run, not a guess.
//! - **Everything else is reconstructed** by walking the destination and re-hashing its
//!   bytes. Doing that alone is not enough to earn the same trust a real backup or
//!   `nodh verify` gives a row: the destination's own `ctime`/inode describe *when this
//!   copy was written*, not the source's original identity, and are never a stand-in for
//!   it. When the flow's source is still reachable, re-`stat`ing it directly supplies the
//!   real identity and the row earns [`FileState::Verified`] — genuinely equivalent
//!   evidence to what `nodh verify` produces. When it is not, and the operator has passed
//!   [`Options::allow_unreachable_source`], the row is reconstructed from the
//!   destination's own metadata (native filesystems) or a `.nodhmeta` sidecar (lossy ones)
//!   with sentinel identity fields and lands at [`FileState::Copied`] — never `Verified`,
//!   because nothing here was cross-confirmed against what it claims to describe, which
//!   is exactly the bar `--delete-source` requires before it will touch a source file.

use crate::{backend, flows, host, runlock};
use nodh_core::sidecar::{self, SidecarEntry};
use nodh_core::{
    Cancel, EntryKind, FileState, LocationCaps, LocationKind, Meta, NodhError, Result, Sidecar,
    Source,
};
use nodh_index::store::files::FileWrite;
use nodh_index::store::{Batch, files};
use nodh_index::{Connection, location_file, snapshot};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// A read is made and hashed in chunks this large — matches [`crate::verify`]'s.
const BUFFER_BYTES: usize = 1024 * 1024;

/// How a reindex should behave.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Reconstruct a row from destination + sidecar evidence alone when the source
    /// cannot be re-read for it, instead of refusing that path.
    pub allow_unreachable_source: bool,
    /// Report what would happen without discarding or rewriting any row.
    pub dry_run: bool,
}

/// What a reindex did.
#[derive(Debug, Clone, Default)]
pub struct Summary {
    /// The flow that was reindexed.
    pub flow: String,
    /// Rows trusted verbatim from the destination's own snapshot.
    pub seeded_from_snapshot: u64,
    /// Rows rebuilt by walking the destination and re-hashing its bytes.
    pub reconstructed: u64,
    /// Of `reconstructed`, how many had a live source re-stat backing them up —
    /// these landed at [`FileState::Verified`].
    pub source_confirmed: u64,
    /// Of `reconstructed`, how many used destination-only evidence — these landed at
    /// [`FileState::Copied`], never `Verified`.
    pub degraded: u64,
    /// Entries at the destination that could not be reconstructed at all: the
    /// source was unreachable and [`Options::allow_unreachable_source`] was not set.
    pub failed: u64,
    /// A `Fifo`/`Socket`/`Device` found sitting at the destination. Backup never
    /// records a row for these, so reindex never can either.
    pub skipped_foreign: u64,
    /// Bytes read and hashed while reconstructing file content.
    pub bytes_hashed: u64,
    /// Whether the pass was stopped before it reached every entry.
    pub interrupted: bool,
}

impl Summary {
    /// How many entries were actually attempted.
    fn considered(&self) -> u64 {
        self.seeded_from_snapshot + self.reconstructed + self.failed
    }

    /// The error a caller should report when some entries could not be reconstructed.
    ///
    /// Reuses [`NodhError::PartialRun`] — the shape (some failed, some attempted) is the
    /// one `nodh verify` and `nodh restore` already report for the same reason.
    #[must_use]
    pub fn partial_failure(&self) -> Option<NodhError> {
        if self.failed == 0 {
            return None;
        }
        Some(NodhError::PartialRun {
            failed: usize::try_from(self.failed).unwrap_or(usize::MAX),
            total: usize::try_from(self.considered()).unwrap_or(usize::MAX),
        })
    }

    /// The error a caller should report when the pass stopped before it finished.
    #[must_use]
    pub fn interruption(&self) -> Option<NodhError> {
        if !self.interrupted {
            return None;
        }
        Some(NodhError::Interrupted {
            files_copied: self.seeded_from_snapshot + self.reconstructed,
            bytes_copied: self.bytes_hashed,
        })
    }
}

/// One thing worth telling a caller about, as a reindex happens.
pub enum Event<'a> {
    /// The flow resolved; this is how many rows it currently has, about to be
    /// discarded and rebuilt.
    Started {
        /// The flow's name.
        flow: &'a str,
        /// Rows the flow had before this pass.
        existing_rows: usize,
    },
    /// A row was seeded verbatim from the destination's own snapshot.
    SeededFromSnapshot {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
    },
    /// A row was rebuilt by walking the destination.
    Reconstructed {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
        /// Whether a live source re-stat backed it — `Verified` if so, `Copied` if not.
        confirmed: bool,
    },
    /// A `Fifo`/`Socket`/`Device` at the destination, skipped rather than recorded.
    SkippedForeign {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
    },
    /// An entry could not be reconstructed.
    Failed {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
        /// Why.
        reason: &'a str,
    },
    /// Something worth saying that is not about a specific entry.
    Warn(&'a str),
    /// The pass is over, however it ended.
    Ended {
        /// What the pass did.
        summary: &'a Summary,
    },
}

/// Told what a reindex is doing, as it happens.
pub trait Observer {
    /// Handles one event. Must not block for long: this is called on the hashing path.
    fn on(&mut self, event: &Event<'_>);
}

/// Rebuilds `flow_name`'s `files` rows from what is on the destination.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the flow is unknown, [`NodhError::FlowBusy`] if a
/// run of it holds the lock, or [`NodhError::Catalog`] if the index cannot be written.
pub fn run(
    conn: &Connection,
    flow_name: &str,
    opts: Options,
    cancel: &Cancel,
    observer: &mut dyn Observer,
) -> Result<Summary> {
    let detail = flows::get(conn, flow_name)?;
    let lock = runlock::acquire(conn, &detail.dst, &detail.flow, &host::name())?;
    if matches!(lock, runlock::LockGuard::Unsupported) {
        observer.on(&Event::Warn(
            "S3 provider does not support conditional writes needed for locking; proceeding without a per-flow lock",
        ));
    }

    // Under the lock, so any row still `running` belongs to a process that died.
    crate::stale_runs::reclaim(conn, detail.id)?;

    let existing_rows = files::counts_by_state(conn, detail.id)?.total();
    observer.on(&Event::Started {
        flow: &detail.flow.name,
        existing_rows: usize::try_from(existing_rows).unwrap_or(usize::MAX),
    });

    let mut summary = Summary {
        flow: detail.flow.name.clone(),
        ..Summary::default()
    };

    // Ground truth first, before touching the catalog: what is on the destination
    // right now is what the rebuilt rows have to describe.
    let dest_root = detail.dest_root();
    let dest_source = backend::open_source(&detail.dst)?;
    if detail.dst.kind == LocationKind::Local {
        // The walk reports a folder it cannot open as one bad entry. For the root that means
        // a drive that is not there, and every row would be discarded to match it.
        std::fs::read_dir(&dest_root).map_err(|e| NodhError::destination_io(&dest_root, e))?;
    }
    let mut walked: HashMap<PathBuf, nodh_core::Entry> = HashMap::new();
    for walked_entry in dest_source.walk(&dest_root, &nodh_core::ScanCfg::default()) {
        let mut entry = match walked_entry {
            Ok(entry) => entry,
            // A bucket listing ends at its first error. Rows for the files it did not reach
            // must not be discarded.
            Err(NodhError::Source { path, source }) if detail.dst.kind == LocationKind::S3 => {
                return Err(NodhError::destination_io(path, source));
            }
            Err(e) => {
                summary.failed += 1;
                observer.on(&Event::Warn(&format!("could not read an entry: {e}")));
                continue;
            }
        };
        if entry.rel_path.file_name() == Some(std::ffi::OsStr::new(sidecar::SIDECAR_FILE)) {
            continue;
        }
        if matches!(
            entry.kind,
            EntryKind::Fifo | EntryKind::Socket | EntryKind::Device
        ) {
            summary.skipped_foreign += 1;
            observer.on(&Event::SkippedForeign {
                rel_path: &entry.rel_path,
            });
            continue;
        }
        // The catalog holds the original names. On a drive that needed the SFM mapping,
        // the walk sees the mapped ones.
        entry.rel_path = detail.dst.caps.from_disk(&entry.rel_path).into_owned();
        walked.insert(entry.rel_path.clone(), entry);
    }

    if opts.dry_run {
        observer.on(&Event::Warn(&format!(
            "{} entries found at the destination; {existing_rows} existing rows would be \
             discarded and rebuilt",
            walked.len()
        )));
        observer.on(&Event::Ended { summary: &summary });
        return Ok(summary);
    }

    files::delete_for_flow(conn, detail.id)?;

    if backend::keeps_index_files(&detail.dst) {
        summary.seeded_from_snapshot = seed_from_snapshot(
            conn,
            &detail.dst.path,
            &detail.flow.uuid,
            detail.id,
            observer,
        );
    }

    // Reconcile the seeded rows against the walk: a seeded row for a path the
    // destination no longer has is stale evidence from a snapshot older than the
    // drive's current state.
    let mut covered: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut stale: Vec<(i64, PathBuf)> = Vec::new();
    files::for_each(conn, detail.id, &mut |row| {
        if walked.contains_key(&row.rel_path) {
            covered.insert(row.rel_path.clone());
        } else {
            stale.push((row.id, row.rel_path.clone()));
        }
    })?;
    for (id, rel_path) in stale {
        files::delete_row(conn, id)?;
        observer.on(&Event::Warn(&format!(
            "{} was in the destination's snapshot but is no longer there",
            rel_path.display()
        )));
    }

    reconstruct_remaining(
        conn,
        &detail,
        &walked,
        &covered,
        opts,
        cancel,
        observer,
        &mut summary,
    )?;

    relink_hardlinks(conn, detail.id, &walked)?;

    observer.on(&Event::Ended { summary: &summary });
    Ok(summary)
}

/// Tries the destination's live snapshot, then its one-generation-old backup, and
/// seeds `flow_id`'s rows from whichever first has something for this flow.
///
/// A snapshot that exists but cannot be read is warned about, not propagated as an
/// error: the fallback (full reconstruction) is exactly the path a missing snapshot
/// already takes, so a corrupt one degrades to the same place rather than failing the
/// whole pass.
fn seed_from_snapshot(
    conn: &Connection,
    dst_path: &Path,
    flow_uuid: &str,
    flow_id: i64,
    observer: &mut dyn Observer,
) -> u64 {
    for candidate in [
        location_file::snapshot_path(dst_path),
        location_file::snapshot_backup_path(dst_path),
    ] {
        if !candidate.is_file() {
            continue;
        }
        match snapshot::import_flow(conn, &candidate, flow_uuid, flow_id) {
            Ok(Some(n)) => return n,
            Ok(None) => {}
            Err(e) => {
                observer.on(&Event::Warn(&format!(
                    "could not read {}: {e}",
                    candidate.display()
                )));
            }
        }
    }
    0
}

/// Resolves `rel_path`'s `Meta` for reconstruction: a live source re-stat if
/// possible, otherwise — only when `allow_unreachable_source` is set — a degraded
/// reconstruction from the destination and its `.nodhmeta` sidecar. `Ok(None)` means
/// this `rel_path` could not be resolved at all; a [`Event::Failed`] has already been
/// emitted for it.
#[allow(clippy::too_many_arguments)]
fn resolve_meta(
    source: &dyn Source,
    dest_source: &dyn Source,
    src_root: &Path,
    dest_root: &Path,
    dest_caps: &LocationCaps,
    allow_unreachable_source: bool,
    rel_path: &Path,
    entry: &nodh_core::Entry,
    sidecar_cache: &mut HashMap<PathBuf, Option<Sidecar>>,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) -> Result<Option<(Meta, bool)>> {
    let source_path = src_root.join(rel_path);
    match source.read_meta(&source_path) {
        Ok(meta) => Ok(Some((meta, true))),
        Err(_) if !allow_unreachable_source => {
            summary.failed += 1;
            observer.on(&Event::Failed {
                rel_path,
                reason: "source unreachable; pass --allow-unreachable-source to \
                         reconstruct from the destination only",
            });
            Ok(None)
        }
        Err(_) => {
            let base = entry.meta.clone();
            let augmented = if destination_is_native(dest_caps) {
                base
            } else {
                match sidecar_entry_for(dest_source, dest_root, dest_caps, rel_path, sidecar_cache)
                {
                    Ok(Some(sc)) => apply_sidecar(base, &sc)?,
                    Ok(None) => base,
                    Err(e) => {
                        summary.failed += 1;
                        let reason = e.to_string();
                        observer.on(&Event::Failed {
                            rel_path,
                            reason: &reason,
                        });
                        return Ok(None);
                    }
                }
            };
            Ok(Some((degrade_identity(augmented), false)))
        }
    }
}

/// Rebuilds a row for every walked entry the snapshot seed did not already cover.
#[allow(clippy::too_many_arguments)]
fn reconstruct_remaining(
    conn: &Connection,
    detail: &flows::FlowDetail,
    walked: &HashMap<PathBuf, nodh_core::Entry>,
    covered: &std::collections::HashSet<PathBuf>,
    opts: Options,
    cancel: &Cancel,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) -> Result<()> {
    let source = backend::open_source(&detail.src)?;
    let dest_source = backend::open_source(&detail.dst)?;
    let dest_root = detail.dest_root();
    let mut sidecar_cache: HashMap<PathBuf, Option<Sidecar>> = HashMap::new();

    let mut batch = Batch::new(conn);
    for (rel_path, entry) in walked {
        if covered.contains(rel_path) {
            continue;
        }
        if cancel.is_urgent() {
            summary.interrupted = true;
            break;
        }

        let Some((meta, confirmed)) = resolve_meta(
            source.as_ref(),
            dest_source.as_ref(),
            &detail.src.path,
            &dest_root,
            &detail.dst.caps,
            opts.allow_unreachable_source,
            rel_path,
            entry,
            &mut sidecar_cache,
            observer,
            summary,
        )?
        else {
            continue;
        };

        let content_hash = if entry.kind == EntryKind::File {
            let abs = dest_root.join(detail.dst.caps.to_disk(rel_path));
            match hash_dest_file(dest_source.as_ref(), &abs, cancel) {
                Ok((hash, bytes)) => {
                    summary.bytes_hashed += bytes;
                    Some(hash)
                }
                Err(NodhError::Interrupted { .. }) => {
                    summary.interrupted = true;
                    break;
                }
                Err(e) => {
                    summary.failed += 1;
                    let reason = e.to_string();
                    observer.on(&Event::Failed {
                        rel_path,
                        reason: &reason,
                    });
                    continue;
                }
            }
        } else {
            None
        };

        let state = if confirmed {
            FileState::Verified
        } else {
            FileState::Copied
        };
        files::upsert(
            batch.begin()?,
            &FileWrite {
                flow_id: detail.id,
                rel_path,
                kind: entry.kind,
                meta: &meta,
                state,
                run_id: None,
                link_target: entry.link_target.as_deref(),
                hardlink_of: None,
                meta_offloaded: !destination_is_native(&detail.dst.caps),
                content_hash: content_hash.as_ref().map(<[u8; 32]>::as_slice),
                error: None,
                bytes_done: 0,
                staged_name: None,
            },
        )?;
        batch.done()?;

        summary.reconstructed += 1;
        if confirmed {
            summary.source_confirmed += 1;
        } else {
            summary.degraded += 1;
        }
        observer.on(&Event::Reconstructed {
            rel_path,
            confirmed,
        });
    }
    batch.flush()?;
    Ok(())
}

/// Whether this destination stores everything a `files` row tracks natively, so a
/// degraded reconstruction can read it straight off the destination file rather than
/// needing a `.nodhmeta` sidecar.
fn destination_is_native(caps: &LocationCaps) -> bool {
    caps.xattrs && caps.posix_mode && caps.ownership
}

/// Applies `entry`'s offloaded fields onto `base` — the fields a `.nodhmeta` sidecar can
/// answer for. Everything else (size, dev, ino, nlink) stays whatever `base` already
/// held from the destination stat.
fn apply_sidecar(mut base: Meta, entry: &SidecarEntry) -> Result<Meta> {
    let bad_ns = |field: &str| NodhError::Validation {
        message: format!("{} has a non-numeric {field}", sidecar::SIDECAR_FILE),
    };
    base.mode = entry.mode;
    base.uid = entry.uid;
    base.gid = entry.gid;
    base.flags = entry.flags;
    base.mtime_ns = entry.mtime_ns.parse().map_err(|_| bad_ns("mtime_ns"))?;
    base.btime_ns = entry
        .btime_ns
        .as_ref()
        .map(|s| s.parse())
        .transpose()
        .map_err(|_| bad_ns("btime_ns"))?;
    base.xattrs = entry.decoded_xattrs()?;
    base.acl.clone_from(&entry.acl);
    base.win_attrs = entry.win_attrs;
    Ok(base)
}

/// Finds `rel_path`'s entry in its directory's `.nodhmeta`, if the directory has one and
/// the entry is listed in it. Sidecars are cached per directory, since a directory
/// with many offloaded entries would otherwise be re-read and re-parsed once per file.
fn sidecar_entry_for(
    dest_source: &dyn Source,
    dest_root: &Path,
    dest_caps: &LocationCaps,
    rel_path: &Path,
    cache: &mut HashMap<PathBuf, Option<Sidecar>>,
) -> Result<Option<SidecarEntry>> {
    let dir_rel = rel_path
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .to_path_buf();

    if !cache.contains_key(&dir_rel) {
        let sidecar_path = dest_root
            .join(dest_caps.to_disk(&dir_rel))
            .join(sidecar::SIDECAR_FILE);
        let loaded = read_if_present(dest_source, &sidecar_path)?
            .map(|bytes| sidecar::decode(&bytes))
            .transpose()?;
        cache.insert(dir_rel.clone(), loaded);
    }

    let Some(name) = rel_path.file_name() else {
        return Ok(None);
    };
    let Some(Some(sc)) = cache.get(&dir_rel) else {
        return Ok(None);
    };
    for candidate in &sc.entries {
        if candidate.names(name)? {
            return Ok(Some(candidate.clone()));
        }
    }
    Ok(None)
}

/// The whole of the destination file at `abs`, or `None` if there is no such file. A bucket
/// reports that at the first read and a drive at the open, so both are checked.
fn read_if_present(source: &dyn Source, abs: &Path) -> Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    let read = source.open(abs).and_then(|mut reader| {
        reader
            .read_to_end(&mut bytes)
            .map_err(|e| NodhError::source_io(abs, e))
    });
    match read {
        Ok(_) => Ok(Some(bytes)),
        Err(NodhError::Source { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Ok(None)
        }
        Err(NodhError::Source { path, source }) => Err(NodhError::destination_io(path, source)),
        Err(e) => Err(e),
    }
}

/// Overwrites the fields nothing but a live source can answer for, once reconstruction
/// has decided it cannot ask the source: the destination's own `ctime`/dev/ino describe
/// this copy, not the source's original identity, and must not be mistaken for it by a
/// future backup's change detection. `mtime_ns` is left as the best available proxy for
/// `ctime_ns` — never a real value, so it must not silently read as `0`, which the rest
/// of this codebase treats as "no evidence".
fn degrade_identity(mut meta: Meta) -> Meta {
    meta.ctime_ns = meta.mtime_ns;
    meta.dev = 0;
    meta.ino = 0;
    meta.nlink = 1;
    meta
}

/// Reads the destination file at `abs`, hashing its bytes as they go.
fn hash_dest_file(source: &dyn Source, abs: &Path, cancel: &Cancel) -> Result<([u8; 32], u64)> {
    let mut reader = source.open(abs)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; BUFFER_BYTES];
    let mut total = 0u64;
    loop {
        if cancel.is_urgent() {
            return Err(NodhError::Interrupted {
                files_copied: 0,
                bytes_copied: 0,
            });
        }
        let read = reader
            .read(&mut buffer)
            .map_err(|e| NodhError::destination_io(abs, e))?;
        if read == 0 {
            return Ok((*hasher.finalize().as_bytes(), total));
        }
        hasher.update(&buffer[..read]);
        total += read as u64;
    }
}

/// Rebuilds hard-link relationships from the destination's own inode sharing, for
/// every walked `File` entry with more than one link — regardless of whether its row
/// was seeded from a snapshot or reconstructed. The destination's current inode
/// layout is ground truth for this; a snapshot's own `hardlink_of` links, if any
/// differed, would be describing a state the drive has since moved past.
fn relink_hardlinks(
    conn: &Connection,
    flow_id: i64,
    walked: &HashMap<PathBuf, nodh_core::Entry>,
) -> Result<()> {
    let mut groups: HashMap<(u64, u64), Vec<PathBuf>> = HashMap::new();
    for (rel_path, entry) in walked {
        if entry.kind == EntryKind::File && entry.meta.nlink > 1 {
            groups
                .entry((entry.meta.dev, entry.meta.ino))
                .or_default()
                .push(rel_path.clone());
        }
    }

    for mut members in groups.into_values() {
        if members.len() < 2 {
            continue;
        }
        members.sort();
        let Some(primary) = files::get_by_rel_path(conn, flow_id, &members[0])? else {
            continue;
        };
        for child_rel in &members[1..] {
            if let Some(child) = files::get_by_rel_path(conn, flow_id, child_rel)? {
                files::set_hardlink_of(conn, child.id, Some(primary.id))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flows::{self, AddRequest, FlowDetail};
    use crate::locations::tests::{TempDir, db, request};
    use nodh_index::store::locations;
    use std::ffi::OsStr;
    use std::io::Write as _;

    struct NullObserver;
    impl Observer for NullObserver {
        fn on(&mut self, _event: &Event<'_>) {}
    }

    struct Fixture {
        dir: TempDir,
        conn: Connection,
        detail: FlowDetail,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let dir = TempDir::new(tag);
            let conn = db();
            let src = dir.sub("src");
            let dst = dir.sub("dst");
            crate::locations::add(&conn, &request(&src, Some(&format!("{tag}-src")))).unwrap();
            crate::locations::add(&conn, &request(&dst, Some(&format!("{tag}-dst")))).unwrap();

            let detail = flows::add(
                &conn,
                &AddRequest {
                    from: format!("{tag}-src"),
                    to: format!("{tag}-dst"),
                    name: Some(format!("{tag}-flow")),
                    prefix: None,
                    excludes: Vec::new(),
                },
            )
            .unwrap();

            Self { dir, conn, detail }
        }

        fn meta(&self, size: u64) -> Meta {
            use nodh_os::Platform as _;
            let md = std::fs::metadata(&self.dir.0).unwrap();
            let owned = nodh_os::Current::entry_stat(&self.dir.0, &md).unwrap();
            Meta {
                size,
                mtime_ns: 1_650_000_000_123_456_789,
                ctime_ns: 1_650_000_000_123_456_789,
                btime_ns: None,
                atime_ns: 1_650_000_000_000_000_000,
                mode: 0o100_640,
                uid: owned.uid,
                gid: owned.gid,
                flags: 0,
                dev: 1,
                ino: 2,
                nlink: 1,
                xattrs: Vec::new(),
                acl: None,
                win_attrs: None,
            }
        }

        /// Writes a real file at both the source and the destination, and records a
        /// `Verified` row for it — the state a normal backup + verify would reach.
        fn seed_real(&self, rel: &str, body: &[u8]) {
            let src_path = self.detail.src.path.join(rel);
            if let Some(parent) = src_path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&src_path, body).unwrap();

            let sink = backend::open_sink_at(
                &self.detail.dst,
                &self.detail.flow.dest_prefix,
                &self.detail.flow.uuid,
            )
            .unwrap();
            let meta = self.meta(body.len() as u64);
            let mut staged = sink.begin(Path::new(rel)).unwrap();
            staged.write_all(body).unwrap();
            let handle = staged.finish().unwrap();
            sink.commit(handle, Path::new(rel), &meta).unwrap();

            let hash = blake3::hash(body);
            files::upsert(
                &self.conn,
                &FileWrite {
                    flow_id: self.detail.id,
                    rel_path: Path::new(rel),
                    kind: EntryKind::File,
                    meta: &meta,
                    state: FileState::Verified,
                    run_id: Some(1),
                    link_target: None,
                    hardlink_of: None,
                    meta_offloaded: false,
                    content_hash: Some(hash.as_bytes()),
                    error: None,
                    bytes_done: 0,
                    staged_name: None,
                },
            )
            .unwrap();
        }

        /// Writes a file straight to the destination with no source counterpart and no
        /// catalog row — the "index is gone, drive is not" shape `nodh reindex` exists for.
        fn write_dest_only(&self, rel: &str, body: &[u8]) {
            let path = self.detail.dest_root().join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&path, body).unwrap();
        }

        fn row(&self, rel: &str) -> Option<nodh_index::FileRow> {
            files::get_by_rel_path(&self.conn, self.detail.id, Path::new(rel)).unwrap()
        }

        fn reindex(&self, opts: Options) -> Summary {
            run(
                &self.conn,
                &self.detail.flow.name,
                opts,
                &Cancel::new(),
                &mut NullObserver,
            )
            .unwrap()
        }
    }

    #[test]
    fn a_row_missing_entirely_is_reconstructed_and_verified_when_the_source_is_reachable() {
        let fx = Fixture::new("reachable");
        fx.seed_real("a.txt", b"hello");
        // Simulate a lost catalog: drop the row, leave the source and destination alone.
        files::delete_for_flow(&fx.conn, fx.detail.id).unwrap();

        let summary = fx.reindex(Options::default());
        assert_eq!(summary.reconstructed, 1);
        assert_eq!(summary.source_confirmed, 1);
        assert_eq!(summary.degraded, 0);

        let row = fx.row("a.txt").unwrap();
        assert_eq!(row.state, FileState::Verified);
        assert!(row.content_hash.is_some());
    }

    // Unix only: the source needs a name with `:` and `?`, which Windows cannot store.
    #[test]
    #[cfg(all(test, unix))]
    fn names_mapped_on_the_destination_are_cataloged_as_the_originals() {
        let mut fx = Fixture::new("mapped-names");
        let mut caps = fx.detail.dst.caps.clone();
        caps.needs_name_mapping = true;
        locations::update_caps(
            &fx.conn,
            fx.detail.flow.dst_id,
            &caps,
            "2026-12-03T00:00:00Z",
        )
        .unwrap();
        fx.detail = flows::get(&fx.conn, &fx.detail.flow.name).unwrap();

        fx.seed_real("q: why?/a.txt", b"hello");
        assert!(
            fx.detail
                .dest_root()
                .join("q\u{F022} why\u{F025}/a.txt")
                .is_file()
        );
        files::delete_for_flow(&fx.conn, fx.detail.id).unwrap();

        let summary = fx.reindex(Options::default());
        // The folder and the file.
        assert_eq!(summary.reconstructed, 2, "{summary:?}");
        assert_eq!(summary.source_confirmed, 2);
        assert!(fx.row("q: why?").is_some());
        assert_eq!(fx.row("q: why?/a.txt").unwrap().state, FileState::Verified);
    }

    #[test]
    fn source_unreachable_without_the_flag_is_a_partial_run() {
        let fx = Fixture::new("unreachable-refused");
        fx.write_dest_only("orphan.txt", b"hello");

        let summary = fx.reindex(Options::default());
        assert_eq!(summary.failed, 1);
        assert_eq!(summary.reconstructed, 0);
        assert!(fx.row("orphan.txt").is_none());
        assert!(summary.partial_failure().is_some());
    }

    #[test]
    fn source_unreachable_with_the_flag_yields_copied_with_sentinel_identity() {
        let fx = Fixture::new("unreachable-allowed");
        fx.write_dest_only("orphan.txt", b"hello");

        let summary = fx.reindex(Options {
            allow_unreachable_source: true,
            dry_run: false,
        });
        assert_eq!(summary.reconstructed, 1);
        assert_eq!(summary.degraded, 1);
        assert_eq!(summary.source_confirmed, 0);

        let row = fx.row("orphan.txt").unwrap();
        assert_eq!(row.state, FileState::Copied);
        assert_eq!(
            row.meta.dev, 0,
            "sentinel identity, not the destination's own"
        );
        assert_eq!(row.meta.ino, 0);
        assert_eq!(row.meta.ctime_ns, row.meta.mtime_ns);
    }

    #[test]
    fn reindex_with_source_reachable_then_a_real_backup_copies_nothing() {
        let fx = Fixture::new("zero-byte-incremental");
        fx.seed_real("a.txt", b"hello");
        files::delete_for_flow(&fx.conn, fx.detail.id).unwrap();

        fx.reindex(Options::default());

        let summary = crate::backup::run(
            &fx.conn,
            &fx.detail.flow.name,
            &crate::backup::Options::default(),
            &Cancel::new(),
            &mut crate::backup::Silent,
        )
        .unwrap();
        assert_eq!(
            summary.files_copied, 0,
            "a reindexed row must diff as unchanged"
        );
    }

    #[test]
    fn a_stray_destination_file_not_in_any_snapshot_is_reconstructed() {
        let fx = Fixture::new("stray");
        fx.seed_real("a.txt", b"hello");
        fx.write_dest_only("stray.txt", b"world");
        files::delete_for_flow(&fx.conn, fx.detail.id).unwrap();
        // No snapshot exists in this fixture at all, so both rows come from the walk.

        let summary = fx.reindex(Options::default());
        assert_eq!(
            summary.reconstructed, 1,
            "only a.txt has a source to confirm against"
        );
        assert_eq!(summary.failed, 1, "stray.txt has no source counterpart");
    }

    // Unix only: Windows has no FIFOs.
    #[test]
    #[cfg(all(test, unix))]
    fn a_foreign_fifo_at_the_destination_is_skipped_not_turned_into_a_row() {
        let fx = Fixture::new("fifo");
        let path = fx.detail.dest_root().join("pipe");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // `/usr/bin/mkfifo` rather than the syscall: this crate carries
        // `#![forbid(unsafe_code)]`, and a test fixture is a fine place to spawn one.
        let made = std::process::Command::new("/usr/bin/mkfifo")
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success());
        assert!(made, "mkfifo failed to set up the fixture");

        let summary = fx.reindex(Options::default());
        assert_eq!(summary.skipped_foreign, 1);
        assert!(fx.row("pipe").is_none());
    }

    #[test]
    fn a_row_seeded_from_the_drives_snapshot_is_not_rehashed() {
        let fx = Fixture::new("snapshot-seed");
        fx.seed_real("a.txt", b"hello");
        // A real end-of-run snapshot, exactly like a normal backup would leave.
        crate::snapshot::write(&fx.conn, &fx.detail).unwrap();
        files::delete_for_flow(&fx.conn, fx.detail.id).unwrap();

        let summary = fx.reindex(Options::default());
        assert_eq!(summary.seeded_from_snapshot, 1);
        assert_eq!(summary.reconstructed, 0);
        assert_eq!(
            summary.bytes_hashed, 0,
            "a row trusted from the snapshot must not be re-read and re-hashed"
        );

        let row = fx.row("a.txt").unwrap();
        assert_eq!(
            row.state,
            FileState::Verified,
            "the snapshot's own state carries over verbatim"
        );
    }

    #[test]
    fn a_snapshot_row_for_a_file_since_deleted_from_the_destination_is_dropped() {
        let fx = Fixture::new("snapshot-stale");
        fx.seed_real("a.txt", b"hello");
        fx.seed_real("b.txt", b"world");
        crate::snapshot::write(&fx.conn, &fx.detail).unwrap();

        // The snapshot still claims b.txt, but the file underneath it is gone —
        // stale evidence from before this deletion happened.
        std::fs::remove_file(fx.detail.dest_root().join("b.txt")).unwrap();
        files::delete_for_flow(&fx.conn, fx.detail.id).unwrap();

        fx.reindex(Options::default());

        assert!(fx.row("a.txt").is_some());
        assert!(
            fx.row("b.txt").is_none(),
            "a snapshot row for a file no longer at the destination must be dropped, not kept"
        );
    }

    #[test]
    fn a_lossy_destination_pulls_offloaded_fields_from_its_nodhmeta_sidecar() {
        let fx = Fixture::new("nodhmeta");
        fx.write_dest_only("orphan.txt", b"hello");

        // Force the exFAT-shaped branch without needing a real exFAT image: a
        // destination that cannot hold modes, ownership or xattrs natively.
        locations::update_caps(
            &fx.conn,
            fx.detail.flow.dst_id,
            &LocationCaps::default(),
            "2026-01-01T00:00:00Z",
        )
        .unwrap();

        let offloaded = Meta {
            size: 5,
            mtime_ns: 1_700_000_000_000_000_000,
            ctime_ns: 1_700_000_000_000_000_000,
            btime_ns: None,
            atime_ns: 1_700_000_000_000_000_000,
            mode: 0o100_640,
            uid: 4242,
            gid: 4343,
            flags: 0,
            dev: 0,
            ino: 0,
            nlink: 1,
            xattrs: vec![("com.apple.test".to_owned(), vec![1, 2, 3])],
            acl: Some("!#acl 1\ngroup:everyone:deny:write".to_owned()),
            win_attrs: None,
        };
        let entry = SidecarEntry::new(OsStr::new("orphan.txt"), &offloaded);
        let bytes = sidecar::encode(&[entry]);
        std::fs::write(fx.detail.dest_root().join(sidecar::SIDECAR_FILE), bytes).unwrap();

        let summary = fx.reindex(Options {
            allow_unreachable_source: true,
            dry_run: false,
        });
        assert_eq!(summary.degraded, 1);

        let row = fx.row("orphan.txt").unwrap();
        assert_eq!(
            row.meta.mode, 0o100_640,
            "the sidecar's mode must win over the destination file's own umask-shaped one"
        );
        assert_eq!(row.meta.uid, 4242);
        assert_eq!(row.meta.gid, 4343);
        assert_eq!(row.meta.acl.as_deref(), offloaded.acl.as_deref());
        assert_eq!(row.meta.xattrs, offloaded.xattrs);
    }

    #[test]
    fn hardlinks_rebuild_from_destination_inode_sharing_even_when_the_source_is_unreachable() {
        let fx = Fixture::new("hardlink-orphan");
        let dest_root = fx.detail.dest_root();
        std::fs::create_dir_all(&dest_root).unwrap();
        let path_a = dest_root.join("a.txt");
        let path_b = dest_root.join("b.txt");
        std::fs::write(&path_a, b"shared").unwrap();
        std::fs::hard_link(&path_a, &path_b).unwrap();

        let summary = fx.reindex(Options {
            allow_unreachable_source: true,
            dry_run: false,
        });
        assert_eq!(summary.degraded, 2);

        let a = fx.row("a.txt").unwrap();
        let b = fx.row("b.txt").unwrap();
        assert_eq!(
            a.hardlink_of, None,
            "the alphabetically-first path is the primary"
        );
        assert_eq!(
            b.hardlink_of,
            Some(a.id),
            "b.txt shares a.txt's destination inode and must reference its row"
        );
    }

    #[test]
    fn reindexing_one_flow_leaves_a_second_flow_on_the_same_drive_untouched() {
        let dir = TempDir::new("multi-flow");
        let conn = db();
        let src_a = dir.sub("src-a");
        let src_b = dir.sub("src-b");
        let dst = dir.sub("dst");
        crate::locations::add(&conn, &request(&src_a, Some("src-a"))).unwrap();
        crate::locations::add(&conn, &request(&src_b, Some("src-b"))).unwrap();
        crate::locations::add(&conn, &request(&dst, Some("dst"))).unwrap();

        let flow_a = flows::add(
            &conn,
            &AddRequest {
                from: "src-a".to_owned(),
                to: "dst".to_owned(),
                name: Some("flow-a".to_owned()),
                prefix: None,
                excludes: Vec::new(),
            },
        )
        .unwrap();
        let flow_b = flows::add(
            &conn,
            &AddRequest {
                from: "src-b".to_owned(),
                to: "dst".to_owned(),
                name: Some("flow-b".to_owned()),
                prefix: None,
                excludes: Vec::new(),
            },
        )
        .unwrap();

        for detail in [&flow_a, &flow_b] {
            std::fs::write(detail.src.path.join("f.txt"), b"payload").unwrap();
            crate::backup::run(
                &conn,
                &detail.flow.name,
                &crate::backup::Options::default(),
                &Cancel::new(),
                &mut crate::backup::Silent,
            )
            .unwrap();
        }

        // Lose flow-a's catalog only, and rebuild just that one.
        files::delete_for_flow(&conn, flow_a.id).unwrap();
        run(
            &conn,
            "flow-a",
            Options::default(),
            &Cancel::new(),
            &mut NullObserver,
        )
        .unwrap();

        assert!(
            files::get_by_rel_path(&conn, flow_a.id, Path::new("f.txt"))
                .unwrap()
                .is_some(),
            "flow-a's row must be rebuilt"
        );
        let b_row = files::get_by_rel_path(&conn, flow_b.id, Path::new("f.txt"))
            .unwrap()
            .unwrap();
        assert_eq!(
            b_row.state,
            FileState::Copied,
            "flow-b's row must be untouched by flow-a's reindex"
        );
    }

    #[test]
    fn cancelling_mid_pass_stops_before_the_next_entry() {
        let fx = Fixture::new("cancel");
        fx.seed_real("a.txt", b"hello");
        fx.seed_real("b.txt", b"world");
        files::delete_for_flow(&fx.conn, fx.detail.id).unwrap();

        let cancel = Cancel::new();
        cancel.request();
        cancel.request();

        let summary = run(
            &fx.conn,
            &fx.detail.flow.name,
            Options::default(),
            &cancel,
            &mut NullObserver,
        )
        .unwrap();
        assert!(summary.interrupted);
    }
}
