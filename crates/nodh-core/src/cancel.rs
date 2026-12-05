//! The stop request shared between a signal handler and the run loop.
//!
//! `nodh-core` knows nothing about signals — installing a handler is `nodh-cli`'s job, and
//! a library that reaches for `SIGINT` on its caller's behalf is a library that cannot
//! be embedded. What lives here is the one thing both sides have to agree on: a flag
//! the handler sets and the loop reads.
//!
//! Two levels, not one. A backup that stops the instant Ctrl-C is pressed throws away
//! whatever file was in flight; a backup that always finishes the current file appears
//! hung for minutes when that file is 40 GB. Pressing Ctrl-C twice is how the operator
//! says which one they meant.

use std::sync::atomic::{AtomicU8, Ordering};

/// Nothing has been asked for.
const RUNNING: u8 = 0;
/// Stop after the current file.
const REQUESTED: u8 = 1;
/// Stop now, discarding the file in flight.
const URGENT: u8 = 2;

/// A request to stop, set from a signal handler and read by the run loop.
///
/// One `AtomicU8` rather than two `AtomicBool`s, so "urgent but not requested" is not a
/// state that can exist. [`Cancel::request`] is the only mutator and does nothing but a
/// relaxed atomic store, which is all a signal handler is allowed to do.
#[derive(Debug, Default)]
pub struct Cancel {
    level: AtomicU8,
}

impl Cancel {
    /// A token nobody has asked to stop.
    #[must_use]
    pub fn new() -> Self {
        Self {
            level: AtomicU8::new(RUNNING),
        }
    }

    /// Escalates one level: running to requested, requested to urgent.
    ///
    /// Saturates at urgent, so a leaned-on Ctrl-C key does not wrap around to running.
    /// Safe to call from a signal handler.
    pub fn request(&self) {
        // A compare-exchange loop rather than `fetch_add` for the saturation, and
        // `Relaxed` because the only thing ordered against this is the flag itself.
        // (`fetch_update` is deprecated on new toolchains, and its replacement
        // `try_update` is newer than the MSRV.)
        let mut current = self.level.load(Ordering::Relaxed);
        loop {
            let next = current.saturating_add(1).min(URGENT);
            match self.level.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => current = actual,
            }
        }
    }

    /// Whether the run should stop once the current file is published.
    #[must_use]
    pub fn is_requested(&self) -> bool {
        self.level.load(Ordering::Relaxed) >= REQUESTED
    }

    /// Whether the run should abandon the file it is copying right now.
    #[must_use]
    pub fn is_urgent(&self) -> bool {
        self.level.load(Ordering::Relaxed) >= URGENT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_token_asks_for_nothing() {
        let cancel = Cancel::new();
        assert!(!cancel.is_requested());
        assert!(!cancel.is_urgent());
    }

    #[test]
    fn the_first_request_is_polite_and_the_second_is_not() {
        let cancel = Cancel::new();

        cancel.request();
        assert!(cancel.is_requested(), "one press must stop the walk");
        assert!(!cancel.is_urgent(), "one press must not abandon the file");

        cancel.request();
        assert!(cancel.is_urgent(), "two presses must abandon the file");
    }

    #[test]
    fn leaning_on_the_key_does_not_wrap_back_to_running() {
        // `fetch_add` without the clamp would return to 0 after 256 presses, and the
        // run would quietly carry on after the operator asked it to stop.
        let cancel = Cancel::new();
        for _ in 0..1000 {
            cancel.request();
        }
        assert!(cancel.is_requested());
        assert!(cancel.is_urgent());
        assert_eq!(cancel.level.load(Ordering::Relaxed), URGENT);
    }

    #[test]
    fn a_token_is_shareable_across_threads() {
        // The whole point: a handler on one thread, the run loop on another.
        let cancel = std::sync::Arc::new(Cancel::new());
        let setter = std::sync::Arc::clone(&cancel);
        let handle = std::thread::spawn(move || setter.request());
        handle.join().ok();
        assert!(cancel.is_requested());
    }

    #[test]
    fn running_is_the_default() {
        assert!(!Cancel::default().is_requested());
    }
}
