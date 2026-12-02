//! The long runs in flight, so a new run can wait for a cancelled one to stop.
//!
//! A cancelled backup keeps its flow lock until the engine reaches a safe point and
//! returns. A client that cancels a run and starts another one at once would get
//! "already being backed up" without this wait.
//!
//! The server marks a request as cancelled before it reads the next request, so a new
//! run always sees an earlier cancellation. A run that is not cancelled does not make
//! a new run wait: two runs on the same flow still get the lock error, as before.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::watch;

/// The longest time a new run waits for cancelled runs to stop. The engine stops at
/// the next file boundary, so this is long only for one very large file.
pub(crate) const STOP_WAIT: Duration = Duration::from_secs(30);

/// Tells whether the client cancelled a run.
pub(crate) type IsCancelled = Box<dyn Fn() -> bool + Send + Sync>;

type Entries = Vec<(u64, IsCancelled)>;

/// The runs in flight on one server.
#[derive(Clone)]
pub(crate) struct Runs {
    entries: Arc<watch::Sender<Entries>>,
    next_id: Arc<AtomicU64>,
}

impl Default for Runs {
    fn default() -> Self {
        Self {
            entries: Arc::new(watch::Sender::new(Vec::new())),
            next_id: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl Runs {
    /// Waits until no cancelled run is still in flight, for at most `limit`. Returns
    /// `false` if the time ran out.
    pub async fn wait_for_cancelled(&self, limit: Duration) -> bool {
        let mut rx = self.entries.subscribe();
        let stopped = rx.wait_for(|runs| !runs.iter().any(|(_, is_cancelled)| is_cancelled()));
        matches!(tokio::time::timeout(limit, stopped).await, Ok(Ok(_)))
    }

    /// Records a run as in flight until the returned guard is dropped.
    pub fn register(&self, is_cancelled: IsCancelled) -> RunGuard {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.entries
            .send_modify(|runs| runs.push((id, is_cancelled)));
        RunGuard {
            entries: Arc::clone(&self.entries),
            id,
        }
    }
}

/// Removes its run from [`Runs`] when dropped, which wakes any run that waits.
pub(crate) struct RunGuard {
    entries: Arc<watch::Sender<Entries>>,
    id: u64,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.entries
            .send_modify(|runs| runs.retain(|(id, _)| *id != self.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn flag(value: bool) -> (Arc<AtomicBool>, IsCancelled) {
        let flag = Arc::new(AtomicBool::new(value));
        let read = Arc::clone(&flag);
        (flag, Box::new(move || read.load(Ordering::SeqCst)))
    }

    #[tokio::test]
    async fn a_new_run_does_not_wait_when_nothing_is_cancelled() {
        let runs = Runs::default();
        let (_flag, is_cancelled) = flag(false);
        let _active = runs.register(is_cancelled);
        assert!(runs.wait_for_cancelled(Duration::from_millis(50)).await);
    }

    #[tokio::test]
    async fn a_new_run_waits_until_the_cancelled_run_stops() {
        let runs = Runs::default();
        let (_flag, is_cancelled) = flag(true);
        let stopping = runs.register(is_cancelled);

        assert!(!runs.wait_for_cancelled(Duration::from_millis(50)).await);

        let drop_later = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            drop(stopping);
        });
        assert!(runs.wait_for_cancelled(Duration::from_secs(5)).await);
        drop_later.await.unwrap();
    }

    #[tokio::test]
    async fn a_cancellation_after_registering_is_seen() {
        let runs = Runs::default();
        let (flag, is_cancelled) = flag(false);
        let _run = runs.register(is_cancelled);
        flag.store(true, Ordering::SeqCst);
        assert!(!runs.wait_for_cancelled(Duration::from_millis(50)).await);
    }
}
