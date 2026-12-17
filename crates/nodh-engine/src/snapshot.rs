//! Leaving a copy of the index on the destination at the end of a run.
//!
//! The export itself is `nodh_index::snapshot`. What lives here is the ordering, because
//! the write lands in three places — the drive's database, the drive's `location.json`,
//! and the local catalog — and the order they are written in decides what a crash
//! between any two of them means.

use crate::{backend, flows, host};
use nodh_core::Result;
use nodh_index::store::locations;
use nodh_index::{Connection, location_file, snapshot};
use uuid::Uuid;

/// Writes the destination snapshot and advances the generation on both sides.
///
/// Returns the number of rows exported.
///
/// The drive is written before the laptop, deliberately. A crash between the two leaves
/// the drive's generation one ahead of the local one over byte-identical content, and
/// the reconcile protocol's rule for a drive that is ahead is to adopt it — which, when
/// the contents match, costs nothing. The other order would leave the local count ahead,
/// which the same protocol reads as "the last run died before it snapshotted" and would
/// answer by re-exporting for no reason.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::Destination`] if the drive cannot be written,
/// [`nodh_core::NodhError::Validation`] if its `location.json` is unreadable, or
/// [`nodh_core::NodhError::Catalog`] if the export or the local bookkeeping fails. Callers
/// treat all of these as a warning: the files are already copied and the local index is
/// already correct, so a snapshot that could not be written is not a failed backup.
pub fn write(conn: &Connection, detail: &flows::FlowDetail) -> Result<u64> {
    let dest = &detail.dst.path;

    // The drive's own count, not the local one. They agree in the ordinary case, and
    // when they do not it is because the drive is ahead — bumping from the local number
    // would then hand out a generation the drive has already used.
    //
    // Known gap: two flows finishing on this drive at the same instant both read `n` and
    // both write `n + 1`, so one bump is lost. Closing it needs a lock scoped to the
    // location rather than to the flow, which is a change to `runlock` and a milestone of
    // its own. The cost today is that a concurrent pair can leave the two sides looking
    // level when the drive is one snapshot further on — which reconcile reads as "in
    // sync" over content that is a superset, not a conflict.
    let manifest = location_file::read(dest)?;
    let stamp = snapshot::Stamp {
        generation: manifest.generation.saturating_add(1),
        // Fresh every time, and never derived from the generation: the whole purpose is
        // to be different from the id another machine minted at the same count.
        id: Uuid::new_v4().to_string(),
    };

    // Keyed on the destination, not on the flow that happens to be running. There is one
    // snapshot per drive, and two flows writing to the same drive must each leave it
    // describing both of them rather than overwriting each other.
    let rows = snapshot::publish(conn, detail.flow.dst_id, &stamp, dest)?;

    let mut manifest = manifest;
    manifest.generation = stamp.generation;
    manifest.last_writer_host = host::name();
    location_file::write(dest, &manifest)?;

    locations::set_snapshot(
        conn,
        detail.flow.dst_id,
        stamp.generation,
        Some(stamp.id.as_str()),
    )?;

    Ok(rows)
}

/// Whether this run has anything worth snapshotting.
///
/// The index for a million files is a few hundred megabytes, and a nightly run that
/// finds nothing changed should not spend that on a spinning disk to say so.
///
/// Every counter that means "a row moved" is in the sum, `dirs` included — it counts
/// only the directories the diff called work, not the ones re-walked and left alone, so
/// a run that added nothing but an empty directory still changed the index and still
/// earns a snapshot. `skipped` and `special` are the ones left out: nothing was written
/// for either.
#[must_use]
pub fn is_worthwhile(summary: &crate::backup::Summary, detail: &flows::FlowDetail) -> bool {
    // Nowhere to put it. The attempt would fail and be warned about, which tells the
    // operator nothing they were not already told when the drive went away.
    if summary.destination_gone || !backend::keeps_index_files(&detail.dst) {
        return false;
    }

    let changed = summary.files_copied
        + summary.dirs
        + summary.symlinks
        + summary.hardlinks
        + summary.meta_only
        + summary.deleted;

    // The first run of a flow that copied nothing still gets one, so that a destination
    // which has been backed up to is never one without a snapshot.
    changed > 0 || !location_file::snapshot_path(&detail.dst.path).is_file()
}
