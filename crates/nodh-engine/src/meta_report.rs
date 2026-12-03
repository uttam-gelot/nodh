//! Counts the metadata a restore could not put back, and words the one warning about it.
//!
//! A backup made on one OS can carry metadata another OS has no place for: a macOS ACL
//! or BSD flag on Linux, Windows attributes on macOS, any extended attribute on exFAT.
//! Restore applies what the target accepts and must say what it left off, instead of
//! dropping it silently. The full record stays in the catalog and the sidecars.

use nodh_core::MetaLoss;

/// Kinds left out of the warning, because nearly every restore loses them and a
/// warning on every restore stops being read.
///
/// - Owners: only root can give a file to another user, so a normal restore keeps
///   the restoring user as the owner. `tar` and `cp -p` do the same.
/// - Creation times: Linux has no call that sets one, so every restore on Linux
///   would warn. The README lists this per OS.
const NOT_REPORTED: MetaLoss = MetaLoss::OWNER.union(MetaLoss::CREATED_TIME);

/// How many restored entries lost each kind of metadata.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LostMeta {
    counts: [u64; MetaLoss::KINDS.len()],
}

impl LostMeta {
    /// Adds one entry's loss to the counts.
    pub fn record(&mut self, lost: MetaLoss) {
        for (count, kind) in self.counts.iter_mut().zip(MetaLoss::KINDS) {
            if lost.contains(kind) {
                *count += 1;
            }
        }
    }

    /// How many entries lost `kind`, which must be a single kind.
    #[must_use]
    pub fn count(&self, kind: MetaLoss) -> u64 {
        MetaLoss::KINDS
            .iter()
            .position(|k| *k == kind)
            .map_or(0, |i| self.counts[i])
    }

    /// The warning for the user, or `None` when nothing worth reporting was lost.
    ///
    /// For example: `this system or drive could not keep some metadata: ACLs (12),
    /// file flags (3). The catalog still holds it.`
    #[must_use]
    pub fn warning(&self) -> Option<String> {
        let parts: Vec<String> = MetaLoss::KINDS
            .iter()
            .zip(self.counts)
            .filter(|(kind, count)| *count > 0 && !NOT_REPORTED.contains(**kind))
            .filter_map(|(kind, count)| kind.label().map(|label| format!("{label} ({count})")))
            .collect();
        if parts.is_empty() {
            return None;
        }
        Some(format!(
            "this system or drive could not keep some metadata: {}. The catalog still holds it.",
            parts.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_lost_means_no_warning() {
        let mut lost = LostMeta::default();
        lost.record(MetaLoss::NONE);
        assert_eq!(lost.warning(), None);
    }

    #[test]
    fn owners_and_creation_times_alone_do_not_warn() {
        let mut lost = LostMeta::default();
        lost.record(MetaLoss::OWNER | MetaLoss::CREATED_TIME);
        assert_eq!(lost.warning(), None);
        assert_eq!(lost.count(MetaLoss::OWNER), 1);
    }

    #[test]
    fn the_warning_counts_entries_per_kind() {
        let mut lost = LostMeta::default();
        lost.record(MetaLoss::ACL | MetaLoss::FLAGS);
        lost.record(MetaLoss::ACL | MetaLoss::OWNER);
        assert_eq!(
            lost.warning().as_deref(),
            Some(
                "this system or drive could not keep some metadata: ACLs (2), file flags (1). \
                 The catalog still holds it."
            )
        );
    }
}
