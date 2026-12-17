//! This machine's identity, for `last_writer_host`.

use nodh_os::{Current, Platform as _};

/// What [`name`] returns when the computer has no name. Two computers can share it, so it
/// identifies neither.
pub const UNKNOWN: &str = "unknown";

/// The hostname, or `"unknown"` if it cannot be determined.
///
/// Falls back rather than failing. Knowing which machine last wrote to a drive is
/// useful for the multi-machine reconcile protocol, but not knowing it is not a reason
/// to refuse to create a backup.
///
/// `$HOSTNAME` wins when it is set, so a test or a container can say who it is.
/// Otherwise this is `gethostname(2)` — deliberately a syscall and not `hostname(1)`,
/// because spawning a child process forks, and a fork duplicates every descriptor this
/// process holds, including the run lock. See [`nodh_os::Platform::hostname`].
#[must_use]
pub fn name() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
        .or_else(Current::hostname)
        .unwrap_or_else(|| UNKNOWN.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hostname_is_always_produced() {
        assert!(!name().is_empty());
    }

    #[test]
    fn the_answer_comes_from_a_syscall_not_a_subprocess() {
        // Structural, not behavioural: what matters is that this path never forks, and
        // the only way it could is through the fallback. Pinning that the syscall
        // answers is what keeps the fallback from becoming the normal case.
        assert!(
            Current::hostname().is_some(),
            "gethostname should answer on any machine nodh runs on"
        );
    }
}
