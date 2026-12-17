//! A locking substitute for S3 destinations (`s3_support_rnd.md` §5.3).
//!
//! `nodh-engine/src/runlock.rs`'s per-flow lock is `flock(2)` on a file under
//! `.nodh/locks/<flow.uuid>.lock` — released by the kernel the instant its holder's
//! process dies, crashes, or is killed, which is why `nodh` has no `--force-unlock` flag
//! anywhere: there is no such thing as a lock left behind by a dead process.
//!
//! S3 has no equivalent guarantee. A crashed process leaves whatever lock object it
//! claimed sitting there forever, with nothing to release it. This module's answer is a
//! fixed TTL, checked only at acquire time (no heartbeat/lease renewal — a legitimately
//! long-running backup past the TTL risks preemption, a known v1 limitation, not
//! something this module hides): a lock claim records when it was made, and an acquire
//! attempt that finds an existing, contested claim reclaims it if it's older than
//! [`LOCK_TTL_SECS`], via an atomic compare-and-swap so two processes racing to reclaim
//! the same stale lock can't both win.
//!
//! A claim left by this computer need not wait that long. The engine holds a kernel lock on
//! this computer for as long as a run holds its claim, so a caller that has the kernel lock
//! knows that no other run here is alive, and passes [`Claimant::alone_on_host`] to take
//! over a claim that carries its own host name.
//!
//! Each claim carries a token that no other claim has. A reply can be lost after the
//! provider has stored the claim, and the retry then finds the key taken; the token is what
//! tells a claim this process made from one that belongs to someone else.
//!
//! `nodh-engine/src/runlock.rs` calls [`acquire`] for every flow whose destination is S3.

use crate::store::ObjectStore;
use crate::{client, failure};
use nodh_core::slash_path::to_slash_lossy;
use nodh_core::{Flow, Location, NodhError, Result, time};
use s3::bucket::Bucket;
use s3::error::S3Error;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// Where lock objects live, relative to a flow's prefix.
pub(crate) const LOCK_DIR: &str = ".nodh/locks";

/// How long an unreclaimed lock claim is trusted before a new acquire attempt treats
/// it as abandoned. Deliberately conservative: too short risks preempting a
/// legitimately long-running backup (unsafe — two writers at once is exactly what
/// locking exists to prevent); too long only delays recovery from a real crash
/// (inconvenient, not unsafe).
const LOCK_TTL_SECS: u64 = 6 * 60 * 60;

/// What a lock claim's body holds. Unlike `runlock.rs`'s `host=... pid=...` line —
/// explicitly non-authoritative, written only for a human to read — this one *is*
/// read back and trusted, to decide whether the claim has gone stale.
#[derive(Debug, Serialize, Deserialize)]
struct LockClaim {
    host: String,
    pid: u32,
    /// RFC 3339 UTC, `nodh_core::time::now_rfc3339`'s shape.
    claimed_at: String,
    /// Identifies this one claim. Empty in a claim written by version 0.2.2 or older.
    #[serde(default)]
    token: String,
}

/// A value no other claim has: not from this process (the counter), not from another run
/// of it or another computer (the start time, to the nanosecond, and the process id).
pub(crate) fn unique_token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    format!(
        "{}-{nanos}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Who asks for a lock.
#[derive(Debug, Clone, Copy)]
pub struct Claimant<'a> {
    /// The name of this computer, recorded in the claim.
    pub host: &'a str,
    /// The caller has proof, such as a kernel lock, that no other run of this flow is alive
    /// on this computer. A claim with the same host name was then left by a run that died or
    /// lost its connection before it could delete the claim.
    pub alone_on_host: bool,
}

impl Claimant<'_> {
    /// Whether `bytes` is a claim that a dead run on this computer left behind.
    fn left_behind(&self, bytes: &[u8]) -> bool {
        self.alone_on_host
            && serde_json::from_slice::<LockClaim>(bytes).is_ok_and(|claim| claim.host == self.host)
    }
}

/// The result of attempting to acquire a lock: either a real claim, or a definitive
/// signal that this provider doesn't support the conditional-write mechanism the claim
/// depends on. Distinct from an `Err` — the caller (a later PR's `nodh-engine` wiring)
/// decides what "proceed without a lock" means at the orchestration layer; this module
/// only reports what happened, it doesn't log or fall back on its own.
pub enum LockOutcome {
    /// The lock was claimed (or a stale claim was reclaimed) cleanly.
    Acquired(S3Lock),
    /// The provider rejected the conditional-write syntax this claim depends on —
    /// distinct from contention (`Err(NodhError::FlowBusy)`), which means it works but
    /// someone else currently holds it.
    Unsupported,
}

/// An exclusive claim on one flow's S3 destination, released when this is dropped.
pub struct S3Lock {
    store: Arc<dyn ObjectStore>,
    key: String,
    token: String,
}

impl Drop for S3Lock {
    fn drop(&mut self) {
        // Not an unconditional delete. Without heartbeat renewal, a "zombie" — a
        // process stalled past the TTL but not actually dead — can finish after
        // someone else has already reclaimed this key; deleting unconditionally would
        // destroy that new holder's claim, which is exactly the double-writer outcome
        // locking exists to prevent. Best-effort either way: `Drop` can't propagate an
        // error, and a delete that silently fails just outlives its TTL and gets
        // reclaimed by the next run — an acceptable, not a silently-unsafe, outcome.
        if let Ok((current, _)) = self.store.get_object(&self.key)
            && is_ours(&current, &self.token)
        {
            let _ = self.store.delete_object(&self.key);
        }
    }
}

/// Key for `flow`'s lock object — deliberately mirrors `runlock.rs`'s local path shape
/// (`.nodh/locks/<uuid>.lock`, keyed on the flow's UUID so a rename can't let a
/// pre-rename and post-rename run proceed concurrently) without sharing code with it:
/// `nodh-index::location_file`'s path constants stay catalog-scoped, and this crate isn't
/// a natural dependent of `nodh-index` just to reuse a handful of string literals.
fn lock_key(flow: &Flow) -> String {
    let prefix = to_slash_lossy(&flow.dest_prefix);
    if prefix.is_empty() {
        format!("{LOCK_DIR}/{}.lock", flow.uuid)
    } else {
        format!("{prefix}/{LOCK_DIR}/{}.lock", flow.uuid)
    }
}

fn claim_bytes(host: &str, token: &str) -> Vec<u8> {
    let claim = LockClaim {
        host: host.to_owned(),
        pid: std::process::id(),
        claimed_at: time::now_rfc3339(),
        token: token.to_owned(),
    };
    // `LockClaim` is a fixed, all-`String`/`u32` shape — serialization cannot fail in
    // practice, but `unwrap`/`expect` are denied outside tests regardless.
    serde_json::to_vec(&claim).unwrap_or_default()
}

fn is_ours(bytes: &[u8], token: &str) -> bool {
    serde_json::from_slice::<LockClaim>(bytes).is_ok_and(|claim| claim.token == token)
}

fn is_stale(bytes: &[u8]) -> bool {
    let Ok(claim) = serde_json::from_slice::<LockClaim>(bytes) else {
        // An unparseable claim is itself a signal something is wrong with it —
        // treated as reclaimable rather than blocking every future run forever on
        // data that will never become valid on its own.
        return true;
    };
    let Some(claimed_at) = time::parse_rfc3339(&claim.claimed_at) else {
        return true;
    };
    time::now_secs().saturating_sub(claimed_at) > LOCK_TTL_SECS
}

/// Attempts to claim `flow`'s lock on `location`.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `location.s3` is `None` — should never happen
/// for [`nodh_core::LocationKind::S3`], but this crate doesn't trust that invariant
/// blindly. Returns [`NodhError::FlowBusy`] if another process holds a claim that isn't
/// yet stale, or [`NodhError::Destination`] if the attempt fails for a reason other than
/// contention or provider unsupport (network failure, permission denied, ...).
pub fn acquire(location: &Location, flow: &Flow, claimant: Claimant<'_>) -> Result<LockOutcome> {
    let config = location.s3.as_ref().ok_or_else(|| NodhError::Validation {
        message: format!("location {:?} has kind S3 but no s3 config", location.name),
    })?;
    let store: Arc<Bucket> = Arc::from(client::bucket(config)?);
    acquire_with(store, flow, claimant)
}

fn acquire_with(
    store: Arc<dyn ObjectStore>,
    flow: &Flow,
    claimant: Claimant<'_>,
) -> Result<LockOutcome> {
    let attempt = Attempt {
        store,
        key: lock_key(flow),
        token: unique_token(),
        flow,
        claimant,
    };
    attempt.claim()
}

/// One try at a flow's lock, carrying what every step of it needs.
struct Attempt<'a> {
    store: Arc<dyn ObjectStore>,
    key: String,
    token: String,
    flow: &'a Flow,
    claimant: Claimant<'a>,
}

impl Attempt<'_> {
    fn claim(self) -> Result<LockOutcome> {
        let body = claim_bytes(self.claimant.host, &self.token);
        match self.store.put_if_absent(&self.key, &body) {
            Ok(_) => return Ok(self.acquired()),
            Err(e) if is_contested(&e) => {}
            Err(e) if is_unsupported(&e) => return Ok(LockOutcome::Unsupported),
            Err(e) => return Err(failure::destination(&self.key, &e)),
        }

        let (existing, etag) = match self.store.get_object(&self.key) {
            Ok(found) => found,
            // The contested claim vanished between the failed write and this read —
            // someone released it. Safe to retry the claim once.
            Err(e) if failure::is_missing_object(&e) => {
                return match self.store.put_if_absent(&self.key, &body) {
                    Ok(_) => Ok(self.acquired()),
                    Err(e) => self.settle(&e),
                };
            }
            Err(e) => return Err(failure::destination(&self.key, &e)),
        };
        if is_ours(&existing, &self.token) {
            return Ok(self.acquired());
        }
        // Without an ETag there is nothing to compare-and-swap against.
        let (true, Some(etag)) = (
            is_stale(&existing) || self.claimant.left_behind(&existing),
            etag,
        ) else {
            return busy(self.flow);
        };

        match self.store.put_if_match(&self.key, &etag, &body) {
            Ok(_) => Ok(self.acquired()),
            Err(e) => self.settle(&e),
        }
    }

    /// What a refused conditional write means: this claim after all (its reply was lost and
    /// the retry found it), another run's claim, or a failure that says nothing about who
    /// holds the lock.
    fn settle(self, error: &S3Error) -> Result<LockOutcome> {
        if !is_contested(error) && !failure::is_missing_object(error) {
            return Err(failure::destination(&self.key, error));
        }
        match self.store.get_object(&self.key) {
            Ok((current, _)) if is_ours(&current, &self.token) => Ok(self.acquired()),
            _ => busy(self.flow),
        }
    }

    fn acquired(self) -> LockOutcome {
        LockOutcome::Acquired(S3Lock {
            store: self.store,
            key: self.key,
            token: self.token,
        })
    }
}

/// `412`: the condition did not hold. `409`: another conditional write to the same key was
/// in flight.
fn is_contested(error: &S3Error) -> bool {
    matches!(failure::status(error), Some(409 | 412))
}

/// The answers providers without conditional writes give to one. They differ: some reject
/// the header as a bad request, others say that it is not implemented.
fn is_unsupported(error: &S3Error) -> bool {
    matches!(failure::status(error), Some(400 | 405 | 501))
}

fn busy(flow: &Flow) -> Result<LockOutcome> {
    Err(NodhError::FlowBusy {
        flow: flow.name.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Mutex;

    const HOST_A: Claimant<'static> = Claimant {
        host: "host-a",
        alone_on_host: false,
    };

    #[derive(Default)]
    struct FakeState {
        objects: HashMap<String, (Vec<u8>, String)>,
        next_etag: u32,
        force_error: Option<S3Error>,
        /// Stores the next claim, then reports it as refused: what a retry sees when the
        /// reply to the first try was lost.
        lose_next_reply: bool,
    }

    struct FakeStore(Mutex<FakeState>);

    impl FakeStore {
        fn new() -> Arc<Self> {
            Arc::new(Self(Mutex::new(FakeState::default())))
        }

        /// Seeds an object directly, bypassing `put_if_absent`'s existence check — used
        /// to plant a claim with an arbitrary (e.g. stale) `claimed_at`.
        fn seed(&self, key: &str, bytes: Vec<u8>) -> String {
            let mut state = self.0.lock().unwrap();
            state.next_etag += 1;
            let etag = format!("etag-{}", state.next_etag);
            state.objects.insert(key.to_owned(), (bytes, etag.clone()));
            etag
        }

        fn force_next_error(&self, err: S3Error) {
            self.0.lock().unwrap().force_error = Some(err);
        }

        fn exists(&self, key: &str) -> bool {
            self.0.lock().unwrap().objects.contains_key(key)
        }
    }

    impl ObjectStore for FakeStore {
        fn list_page(
            &self,
            _prefix: &str,
            _continuation_token: Option<&str>,
        ) -> std::result::Result<s3::serde_types::ListBucketResult, S3Error> {
            Err(S3Error::HttpFailWithBody(501, "not exercised".into()))
        }

        fn get_range(
            &self,
            _key: &str,
            _start: u64,
            _end: u64,
        ) -> std::result::Result<Vec<u8>, S3Error> {
            Err(S3Error::HttpFailWithBody(501, "not exercised".into()))
        }

        fn put_if_absent(&self, key: &str, bytes: &[u8]) -> std::result::Result<String, S3Error> {
            let mut state = self.0.lock().unwrap();
            if let Some(err) = state.force_error.take() {
                return Err(err);
            }
            if state.objects.contains_key(key) {
                return Err(S3Error::HttpFailWithBody(412, "already exists".into()));
            }
            state.next_etag += 1;
            let etag = format!("etag-{}", state.next_etag);
            state
                .objects
                .insert(key.to_owned(), (bytes.to_vec(), etag.clone()));
            if std::mem::take(&mut state.lose_next_reply) {
                return Err(S3Error::HttpFailWithBody(412, "already exists".into()));
            }
            Ok(etag)
        }

        fn put_if_match(
            &self,
            key: &str,
            etag: &str,
            bytes: &[u8],
        ) -> std::result::Result<String, S3Error> {
            let mut state = self.0.lock().unwrap();
            match state.objects.get(key) {
                Some((_, current)) if current == etag => {
                    state.next_etag += 1;
                    let new_etag = format!("etag-{}", state.next_etag);
                    state
                        .objects
                        .insert(key.to_owned(), (bytes.to_vec(), new_etag.clone()));
                    Ok(new_etag)
                }
                _ => Err(S3Error::HttpFailWithBody(412, "etag mismatch".into())),
            }
        }

        fn get_object(&self, key: &str) -> std::result::Result<(Vec<u8>, Option<String>), S3Error> {
            let state = self.0.lock().unwrap();
            match state.objects.get(key) {
                Some((bytes, etag)) => Ok((bytes.clone(), Some(etag.clone()))),
                None => Err(S3Error::HttpFailWithBody(404, "not found".into())),
            }
        }

        fn delete_object(&self, key: &str) -> std::result::Result<(), S3Error> {
            self.0.lock().unwrap().objects.remove(key);
            Ok(())
        }
    }

    fn flow() -> Flow {
        Flow {
            uuid: "flow-uuid-1".to_owned(),
            name: "nightly".to_owned(),
            src_id: 1,
            dst_id: 2,
            dest_prefix: PathBuf::from("flow-a"),
            excludes: Vec::new(),
            created_at: "2026-01-01T00:00:00Z".to_owned(),
        }
    }

    fn stale_claim_bytes() -> Vec<u8> {
        let claim = LockClaim {
            host: "dead-host".to_owned(),
            pid: 1,
            claimed_at: time::format_rfc3339(time::now_secs() - LOCK_TTL_SECS - 60),
            token: String::new(),
        };
        serde_json::to_vec(&claim).unwrap()
    }

    #[test]
    fn a_clean_acquire_claims_the_lock() {
        let store = FakeStore::new();
        let f = flow();
        let outcome = acquire_with(Arc::clone(&store) as Arc<dyn ObjectStore>, &f, HOST_A).unwrap();
        assert!(matches!(outcome, LockOutcome::Acquired(_)));
        assert!(store.exists(&lock_key(&f)));
    }

    #[test]
    fn a_fresh_contested_lock_is_flow_busy() {
        let store = FakeStore::new();
        let f = flow();
        let key = lock_key(&f);
        store.seed(&key, claim_bytes("other-host", "other"));

        let Err(err) = acquire_with(store as Arc<dyn ObjectStore>, &f, HOST_A) else {
            panic!("expected FlowBusy");
        };
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("nightly"), "{err}");
    }

    #[test]
    fn a_fresh_claim_is_taken_over_only_by_the_only_run_on_the_same_host() {
        let claim_by = |host: &str, alone_on_host: bool| {
            let store = FakeStore::new();
            store.seed(&lock_key(&flow()), claim_bytes("host-a", "dead run"));
            let claimant = Claimant {
                host,
                alone_on_host,
            };
            acquire_with(store as Arc<dyn ObjectStore>, &flow(), claimant).is_ok()
        };

        assert!(claim_by("host-a", true));
        assert!(!claim_by("host-a", false), "the other run may be alive");
        assert!(!claim_by("host-b", true), "another computer's run");
    }

    #[test]
    fn a_stale_contested_lock_is_reclaimed() {
        let store = FakeStore::new();
        let f = flow();
        let key = lock_key(&f);
        store.seed(&key, stale_claim_bytes());

        let outcome = acquire_with(Arc::clone(&store) as Arc<dyn ObjectStore>, &f, HOST_A).unwrap();
        assert!(matches!(outcome, LockOutcome::Acquired(_)));
    }

    #[test]
    fn only_one_of_two_racers_can_reclaim_the_same_stale_lock() {
        // Both racers would have read the same stale claim and its ETag before either
        // writes — modeled directly at the compare-and-swap level, since that's the
        // primitive the safety property actually rests on.
        let store = FakeStore::new();
        let key = "flow-a/.nodh/locks/x.lock";
        let stale_etag = store.seed(key, stale_claim_bytes());

        let first = store.put_if_match(key, &stale_etag, b"racer-1");
        let second = store.put_if_match(key, &stale_etag, b"racer-2");

        assert!(first.is_ok());
        assert!(matches!(second, Err(S3Error::HttpFailWithBody(412, _))));
    }

    #[test]
    fn every_answer_for_a_missing_feature_means_unsupported() {
        for status in [400, 405, 501] {
            let store = FakeStore::new();
            store.force_next_error(S3Error::HttpFailWithBody(status, "no".into()));
            let outcome = acquire_with(store as Arc<dyn ObjectStore>, &flow(), HOST_A).unwrap();
            assert!(matches!(outcome, LockOutcome::Unsupported), "{status}");
        }
    }

    #[test]
    fn a_claim_whose_reply_was_lost_is_still_ours() {
        let store = FakeStore::new();
        store.0.lock().unwrap().lose_next_reply = true;
        let f = flow();
        let outcome = acquire_with(Arc::clone(&store) as Arc<dyn ObjectStore>, &f, HOST_A).unwrap();
        assert!(matches!(outcome, LockOutcome::Acquired(_)));
        drop(outcome);
        assert!(!store.exists(&lock_key(&f)));
    }

    #[test]
    fn an_unrelated_failure_is_a_destination_error_not_a_silent_fallback() {
        let store = FakeStore::new();
        store.force_next_error(S3Error::HttpFailWithBody(500, "server error".into()));
        let Err(err) = acquire_with(store as Arc<dyn ObjectStore>, &flow(), HOST_A) else {
            panic!("expected a Destination error");
        };
        assert_eq!(err.exit_code(), 4);
    }

    #[test]
    fn drop_releases_the_lock_it_still_owns() {
        let store = FakeStore::new();
        let f = flow();
        let key = lock_key(&f);
        let outcome = acquire_with(Arc::clone(&store) as Arc<dyn ObjectStore>, &f, HOST_A).unwrap();
        drop(outcome);
        assert!(!store.exists(&key), "the lock should be released on drop");
    }

    #[test]
    fn drop_does_not_release_a_lock_someone_else_has_since_reclaimed() {
        // The zombie case: this S3Lock's own claim went stale and was reclaimed by
        // someone else before this handle was dropped. Dropping it must not destroy
        // the new legitimate holder's claim.
        let store = FakeStore::new();
        let key = "flow-a/.nodh/locks/zombie.lock".to_owned();
        store.seed(&key, claim_bytes("zombie-host", "zombie"));
        let zombie = S3Lock {
            store: Arc::clone(&store) as Arc<dyn ObjectStore>,
            key: key.clone(),
            token: "zombie".to_owned(),
        };

        // Someone else reclaims it in the meantime.
        store.seed(&key, claim_bytes("new-host", "new"));

        drop(zombie);
        assert!(
            store.exists(&key),
            "a since-reclaimed lock must survive the old holder's drop"
        );
    }
}
