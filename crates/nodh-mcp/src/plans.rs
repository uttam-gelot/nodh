//! Plans that a destructive tool must name before it runs.
//!
//! `prune` and `restore` do not take a flow and a set of options. They take the id
//! of a plan that `prune_plan` or `restore_plan` made. The model must preview first,
//! and the client can show that preview to the operator. The destructive call then
//! runs exactly what was previewed, not a new set of arguments.
//!
//! A plan is single-use and expires after [`TTL`]. A stale preview is a poor basis
//! for deleting files, and an id that works only once cannot be replayed.

use nodh_core::{NodhError, Result as NodhResult};
use nodh_engine::{prune, restore};
use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a plan stays valid after the preview made it.
pub(crate) const TTL: Duration = Duration::from_secs(10 * 60);

/// A prune that `prune_plan` previewed.
#[derive(Debug, Clone)]
pub(crate) struct PrunePlan {
    pub flow: String,
    pub cutoff_days: u32,
    pub candidates: Vec<prune::Candidate>,
}

/// A restore that `restore_plan` previewed.
#[derive(Debug, Clone)]
pub(crate) struct RestorePlan {
    pub flow: String,
    pub into: PathBuf,
    pub options: restore::Options,
}

#[derive(Debug)]
enum Plan {
    Prune(PrunePlan),
    Restore(RestorePlan),
}

/// The plans this server made, keyed by id.
#[derive(Clone, Default)]
pub(crate) struct PlanStore(Arc<Mutex<HashMap<String, (Instant, Plan)>>>);

impl PlanStore {
    /// Stores a prune plan and returns its id.
    pub fn add_prune(&self, plan: PrunePlan) -> String {
        self.add(Plan::Prune(plan))
    }

    /// Stores a restore plan and returns its id.
    pub fn add_restore(&self, plan: RestorePlan) -> String {
        self.add(Plan::Restore(plan))
    }

    /// Removes and returns the prune plan `id`.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Validation`] if `id` is unknown, used, expired, or a
    /// restore plan.
    pub fn take_prune(&self, id: &str) -> NodhResult<PrunePlan> {
        match self.take(id, "prune")? {
            Plan::Prune(plan) => Ok(plan),
            Plan::Restore(_) => Err(wrong_kind(id, "prune")),
        }
    }

    /// Removes and returns the restore plan `id`.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Validation`] if `id` is unknown, used, expired, or a
    /// prune plan.
    pub fn take_restore(&self, id: &str) -> NodhResult<RestorePlan> {
        match self.take(id, "restore")? {
            Plan::Restore(plan) => Ok(plan),
            Plan::Prune(_) => Err(wrong_kind(id, "restore")),
        }
    }

    fn add(&self, plan: Plan) -> String {
        let id = new_id();
        let mut plans = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        plans.retain(|_, (made, _)| now.duration_since(*made) < TTL);
        plans.insert(id.clone(), (now, plan));
        id
    }

    /// Removes plan `id` if it is of kind `tool`. A plan of the wrong kind stays, so
    /// a call to the wrong tool does not use up a good plan.
    fn take(&self, id: &str, tool: &str) -> NodhResult<Plan> {
        let mut plans = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((made, plan)) = plans.get(id) else {
            return Err(NodhError::Validation {
                message: format!(
                    "plan_id \"{id}\" is not known. It was used already, or it expired. \
                     Make a new plan with {tool}_plan."
                ),
            });
        };
        if made.elapsed() >= TTL {
            plans.remove(id);
            return Err(NodhError::Validation {
                message: format!("plan_id \"{id}\" expired. Make a new plan with {tool}_plan."),
            });
        }
        let matches = matches!(
            (tool, plan),
            ("prune", Plan::Prune(_)) | ("restore", Plan::Restore(_))
        );
        if !matches {
            return Err(wrong_kind(id, tool));
        }
        plans
            .remove(id)
            .map(|(_, plan)| plan)
            .ok_or_else(|| wrong_kind(id, tool))
    }
}

fn wrong_kind(id: &str, tool: &str) -> NodhError {
    NodhError::Validation {
        message: format!("plan_id \"{id}\" is not a {tool} plan. Make one with {tool}_plan."),
    }
}

/// A 64-bit id from the standard library's per-process random hash keys. It needs to
/// be hard to guess by accident, not secret: the client that gets it already has
/// full access to this server.
fn new_id() -> String {
    format!("{:016x}", RandomState::new().hash_one(0_u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prune_plan() -> PrunePlan {
        PrunePlan {
            flow: "nightly".into(),
            cutoff_days: 30,
            candidates: Vec::new(),
        }
    }

    #[test]
    fn a_plan_can_be_taken_once() {
        let store = PlanStore::default();
        let id = store.add_prune(prune_plan());
        assert_eq!(store.take_prune(&id).unwrap().flow, "nightly");
        assert!(store.take_prune(&id).is_err());
    }

    #[test]
    fn a_plan_of_the_wrong_kind_is_refused_and_kept() {
        let store = PlanStore::default();
        let id = store.add_prune(prune_plan());
        assert!(store.take_restore(&id).is_err());
        assert!(store.take_prune(&id).is_ok());
    }

    #[test]
    fn ids_differ() {
        let store = PlanStore::default();
        assert_ne!(store.add_prune(prune_plan()), store.add_prune(prune_plan()));
    }
}
