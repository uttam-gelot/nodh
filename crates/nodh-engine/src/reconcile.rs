//! Deciding, at the start of a run, whose picture of the drive is right.
//!
//! M2b gave every destination a `generation` in its `.nodh/location.json` and gave the
//! catalog a column to hold the same number. Nothing compared them. This is the code that
//! does, and it is what makes those two numbers worth writing.
//!
//! It runs before the walk, because the diff is only correct once the index is. It runs
//! under the run lock, because it writes the local catalog on behalf of a drive that a
//! second process must not be writing at the same moment. And it does not run on a dry
//! run, which returns before the lock is taken — `nodh diff` has to keep working against an
//! unplugged drive.
//!
//! # The table
//!
//! | State | Answer |
//! |---|---|
//! | no `location.json`, or no snapshot on the drive | nothing to compare |
//! | equal generation, matching snapshot ids | the fast path, and the normal case |
//! | equal generation, either id absent | a catalog written before the id existed |
//! | equal generation, different ids | **refuse** — the histories forked |
//! | the drive is behind | leave it; this run's own snapshot levels it |
//! | the drive is ahead | import the snapshot, replay the journal, adopt its numbers |
//!
//! The last two are asymmetric on purpose. A drive that is *behind* is the ordinary
//! aftermath of a run that died before it snapshotted, and the local index is a superset
//! of it — nothing to do but write a new snapshot at the end, which the run does anyway.
//! A drive that is *ahead* holds work this machine has no record of, and the only way to
//! keep it is to take it.

use crate::{backend, flows};
use nodh_core::{NodhError, Result};
use nodh_index::store::locations;
use nodh_index::{Connection, journal, location_file, snapshot};

/// What reconciling decided, for the observer to report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// There was nothing on the drive to compare against.
    ///
    /// A destination registered but never backed up to, or one written by a build from
    /// before the snapshot existed.
    Fresh,
    /// The drive and the catalog agree. The fast path, and the only one that costs
    /// nothing but a `stat` and one row read.
    InSync,
    /// The catalog is ahead of the drive: the last run died before it snapshotted.
    ///
    /// Nothing to do. The local index is a superset of the drive's picture, and this
    /// run's own end-of-run snapshot brings the drive level.
    LocalAhead {
        /// What the catalog believes.
        local: u64,
        /// What the drive says.
        drive: u64,
    },
    /// The drive was ahead, and was adopted.
    Adopted {
        /// The generation now recorded on both sides.
        generation: u64,
        /// File rows taken from the snapshot.
        rows: u64,
        /// Further rows taken from the journal, on top of the snapshot.
        replayed: u64,
        /// Flows the drive carries that this catalog has never heard of.
        skipped: Vec<String>,
    },
}

/// Brings the catalog's picture of this flow's destination in line with the drive's.
///
/// # Errors
///
/// Returns [`NodhError::IndexDiverged`] if the two sides claim the same generation over
/// different snapshots — the one case with no answer that does not throw work away.
/// Also [`NodhError::Destination`] if the drive cannot be read, [`NodhError::Validation`] if
/// its `location.json` or its journal is unreadable, or [`NodhError::Catalog`] if the
/// catalog cannot be written.
pub fn run(conn: &Connection, detail: &flows::FlowDetail) -> Result<Decision> {
    // A bucket carries no snapshot to compare with. Its path is a bucket name, and must not
    // be looked up as a folder on this computer.
    if !backend::keeps_index_files(&detail.dst) {
        return Ok(Decision::Fresh);
    }
    let dest = &detail.dst.path;
    let snapshot_path = location_file::snapshot_path(dest);
    if !location_file::exists(dest) || !snapshot_path.is_file() {
        return Ok(Decision::Fresh);
    }

    let manifest = location_file::read(dest)?;
    let row = locations::require_by_id(conn, detail.flow.dst_id)?;

    match manifest.generation.cmp(&row.generation) {
        std::cmp::Ordering::Less => Ok(Decision::LocalAhead {
            local: row.generation,
            drive: manifest.generation,
        }),
        std::cmp::Ordering::Equal => {
            if forked(&snapshot_path, row.snapshot_id.as_deref())? {
                Err(NodhError::IndexDiverged {
                    location: detail.dst.name.clone(),
                    generation: manifest.generation,
                })
            } else {
                Ok(Decision::InSync)
            }
        }
        std::cmp::Ordering::Greater => adopt(conn, detail, manifest.generation, &snapshot_path),
    }
}

/// Whether two snapshots at the same generation are actually two different snapshots.
///
/// An absent id on either side is *not* a fork. The drive may have been written by a
/// build from before the id existed, and the catalog's column is `NULL` for every
/// location that predates migration `0003`. Refusing a run over a schema upgrade would
/// be a worse failure than the one this guards against.
fn forked(snapshot_path: &std::path::Path, ours: Option<&str>) -> Result<bool> {
    let snap = snapshot::open(snapshot_path)?;
    let theirs = snapshot::meta(&snap, snapshot::META_SNAPSHOT_ID)?;
    match (ours, theirs.as_deref()) {
        (Some(ours), Some(theirs)) => Ok(ours != theirs),
        _ => Ok(false),
    }
}

/// Takes the drive's picture and the numbers that go with it.
fn adopt(
    conn: &Connection,
    detail: &flows::FlowDetail,
    generation: u64,
    snapshot_path: &std::path::Path,
) -> Result<Decision> {
    let imported = snapshot::import(conn, snapshot_path)?;

    // On top of the snapshot, not instead of it. The snapshot is the drive's picture as
    // of the last run that finished; the journal is what the run after that got through
    // before it died. Replaying an already-superseded journal is harmless — `upsert`
    // keys on `(flow_id, rel_path)`.
    let replayed = journal::replay(
        conn,
        detail.id,
        &location_file::journal_path(&detail.dst.path, &detail.flow.uuid),
    )?;

    // Last, and only once the rows are in. A crash before this leaves the catalog holding
    // the drive's rows at the old, lower generation — which is read next time as "the
    // drive is still ahead" and answered by importing them again. Idempotent, so the cost
    // of that is one repeated import, not a wrong picture.
    let snap = snapshot::open(snapshot_path)?;
    let id = snapshot::meta(&snap, snapshot::META_SNAPSHOT_ID)?;
    locations::set_snapshot(conn, detail.flow.dst_id, generation, id.as_deref())?;

    Ok(Decision::Adopted {
        generation,
        rows: imported.rows,
        replayed,
        skipped: imported.skipped,
    })
}
