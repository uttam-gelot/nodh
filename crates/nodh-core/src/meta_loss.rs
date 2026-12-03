//! Which parts of an entry's [`Meta`](crate::Meta) a destination could not store.
//!
//! A backup only needs to know *whether* anything was lost: any loss means the entry
//! gets a `.nodhmeta` sidecar and `files.meta_offloaded`. A restore needs to know
//! *what* was lost, so it can tell the user which metadata this OS or drive cannot
//! keep instead of dropping it silently.

use std::ops::{BitOr, BitOrAssign};

/// A set of metadata kinds that did not go onto an entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct MetaLoss(u8);

impl MetaLoss {
    /// Nothing lost.
    pub const NONE: Self = Self(0);
    /// One or more extended attributes.
    pub const XATTRS: Self = Self(1);
    /// The owner and group.
    pub const OWNER: Self = Self(1 << 1);
    /// The permission bits.
    pub const PERMISSIONS: Self = Self(1 << 2);
    /// The macOS extended ACL.
    pub const ACL: Self = Self(1 << 3);
    /// The BSD file flags (hidden, locked, ...).
    pub const FLAGS: Self = Self(1 << 4);
    /// The Windows file attributes (hidden, read-only, ...).
    pub const WIN_ATTRS: Self = Self(1 << 5);
    /// The modification or access time.
    pub const MODIFIED_TIME: Self = Self(1 << 6);
    /// The creation (birth) time.
    pub const CREATED_TIME: Self = Self(1 << 7);
    /// Every kind. A destination that stores no metadata at all, such as S3.
    pub const ALL: Self = Self(u8::MAX);

    /// Every single kind, in the order a report lists them.
    pub const KINDS: [Self; 8] = [
        Self::PERMISSIONS,
        Self::OWNER,
        Self::MODIFIED_TIME,
        Self::CREATED_TIME,
        Self::XATTRS,
        Self::ACL,
        Self::FLAGS,
        Self::WIN_ATTRS,
    ];

    /// Whether nothing was lost.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every kind in `other` is in `self`.
    #[must_use]
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The kinds in either set. A `const fn`, so constant sets can be built from it.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// `self` without the kinds in `other`.
    #[must_use]
    pub fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// A short plural noun for one kind, for a report such as "file flags (4)".
    /// `None` for a set that is not exactly one kind.
    #[must_use]
    pub fn label(self) -> Option<&'static str> {
        Some(match self {
            Self::XATTRS => "extended attributes",
            Self::OWNER => "owners",
            Self::PERMISSIONS => "permissions",
            Self::ACL => "ACLs",
            Self::FLAGS => "file flags",
            Self::WIN_ATTRS => "Windows attributes",
            Self::MODIFIED_TIME => "modification times",
            Self::CREATED_TIME => "creation times",
            _ => return None,
        })
    }
}

impl BitOr for MetaLoss {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

impl BitOrAssign for MetaLoss {
    fn bitor_assign(&mut self, rhs: Self) {
        *self = self.union(rhs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_set_is_empty() {
        assert!(MetaLoss::default().is_empty());
        assert_eq!(MetaLoss::default(), MetaLoss::NONE);
    }

    #[test]
    fn a_union_contains_both_parts() {
        let lost = MetaLoss::ACL | MetaLoss::FLAGS;
        assert!(lost.contains(MetaLoss::ACL));
        assert!(lost.contains(MetaLoss::FLAGS));
        assert!(!lost.contains(MetaLoss::XATTRS));
        assert!(!lost.is_empty());
    }

    #[test]
    fn without_removes_only_the_given_kinds() {
        let lost = MetaLoss::OWNER | MetaLoss::ACL;
        assert_eq!(lost.without(MetaLoss::OWNER), MetaLoss::ACL);
        assert!(MetaLoss::OWNER.without(MetaLoss::OWNER).is_empty());
    }

    #[test]
    fn every_kind_has_a_label_and_all_kinds_make_all() {
        let mut union = MetaLoss::NONE;
        for kind in MetaLoss::KINDS {
            assert!(kind.label().is_some(), "{kind:?}");
            union |= kind;
        }
        assert_eq!(union, MetaLoss::ALL);
        assert_eq!((MetaLoss::ACL | MetaLoss::FLAGS).label(), None);
    }
}
