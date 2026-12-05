use nodh_core::Cancel;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::{Mutex, MutexGuard};

/// Native application state managed by Tauri.
#[derive(Default)]
pub struct AppState {
    operations: Mutex<OperationRegistry>,
    catalog_stats: Mutex<Option<(String, nodh_engine::stats::CatalogStats)>>,
}

impl AppState {
    /// The cached catalog stats, if they were computed when the catalog's change marker
    /// was `marker`. A different marker means a run or a Flow changed them.
    pub fn cached_catalog_stats(&self, marker: &str) -> Option<nodh_engine::stats::CatalogStats> {
        lock(&self.catalog_stats)
            .as_ref()
            .filter(|(cached, _)| cached == marker)
            .map(|(_, stats)| stats.clone())
    }

    /// Keeps `stats` until the catalog's change marker moves from `marker`.
    pub fn cache_catalog_stats(&self, marker: String, stats: nodh_engine::stats::CatalogStats) {
        *lock(&self.catalog_stats) = Some((marker, stats));
    }

    /// Starts tracking an operation so lifecycle controls can protect it.
    pub fn start_operation(&self, operation_id: impl Into<String>) {
        lock(&self.operations).active.insert(operation_id.into());
    }

    /// Starts tracking a cancellable native operation.
    pub fn start_cancellable_operation(
        &self,
        operation_id: impl Into<String>,
    ) -> Result<Arc<Cancel>, String> {
        let operation_id = operation_id.into();
        let mut state = lock(&self.operations);
        if state.cancellations.contains_key(&operation_id) {
            return Err(format!("operation {operation_id} is already running"));
        }

        let cancel = Arc::new(Cancel::new());
        state.active.insert(operation_id.clone());
        state
            .cancellations
            .insert(operation_id, Arc::clone(&cancel));
        Ok(cancel)
    }

    /// Stops tracking an operation after it reaches a terminal state.
    pub fn finish_operation(&self, operation_id: &str) {
        let mut state = lock(&self.operations);
        state.active.remove(operation_id);
        state.cancellations.remove(operation_id);
        if state.active.is_empty() {
            state.stop_requested = false;
        }
    }

    /// Returns whether closing the window could interrupt active work.
    pub fn has_active_operations(&self) -> bool {
        self.active_operation_count() > 0
    }

    /// Returns the number of active operations for lifecycle copy and telemetry.
    pub fn active_operation_count(&self) -> usize {
        lock(&self.operations).active.len()
    }

    /// Returns whether one named operation is currently tracked.
    pub fn is_operation_active(&self, operation_id: &str) -> bool {
        lock(&self.operations).active.contains(operation_id)
    }

    /// Allows one close request after the user confirms the close dialog.
    pub fn allow_next_close(&self) {
        lock(&self.operations).allow_next_close = true;
    }

    /// Requests that active operations stop after their current file.
    pub fn request_stop(&self) {
        let mut state = lock(&self.operations);
        state.stop_requested = true;
        for cancel in state.cancellations.values() {
            cancel.request();
        }
    }

    /// Requests that one operation stop after its current file.
    pub fn request_stop_for_operation(&self, operation_id: &str) -> bool {
        let mut state = lock(&self.operations);
        let Some(cancel) = state.cancellations.get(operation_id).cloned() else {
            return false;
        };
        state.stop_requested = true;
        cancel.request();
        true
    }

    /// Returns whether active operations should stop at their next safe boundary.
    pub fn should_stop_after_current_file(&self) -> bool {
        lock(&self.operations).stop_requested
    }

    /// Consumes the one-shot close allowance, if present.
    pub fn consume_close_allowance(&self) -> bool {
        let mut state = lock(&self.operations);
        let allowed = state.allow_next_close;
        state.allow_next_close = false;
        allowed
    }
}

#[derive(Default)]
struct OperationRegistry {
    active: HashSet<String>,
    cancellations: HashMap<String, Arc<Cancel>>,
    allow_next_close: bool,
    stop_requested: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::AppState;

    #[test]
    fn tracks_active_operations() {
        let state = AppState::default();
        assert!(!state.has_active_operations());

        state.start_operation("backup-1");
        assert!(state.has_active_operations());

        state.finish_operation("backup-1");
        assert!(!state.has_active_operations());
    }

    #[test]
    fn close_allowance_is_consumed_once() {
        let state = AppState::default();
        state.allow_next_close();

        assert!(state.consume_close_allowance());
        assert!(!state.consume_close_allowance());
    }

    #[test]
    fn stop_request_is_cleared_after_the_last_operation_finishes() {
        let state = AppState::default();
        state.start_operation("backup-1");
        state.request_stop();

        assert!(state.should_stop_after_current_file());
        state.finish_operation("backup-1");
        assert!(!state.should_stop_after_current_file());
    }

    #[test]
    fn cancellable_operations_receive_stop_requests() {
        let state = AppState::default();
        let cancel = state.start_cancellable_operation("backup-1").unwrap();

        assert!(state.request_stop_for_operation("backup-1"));
        assert!(cancel.is_requested());

        state.finish_operation("backup-1");
        assert!(!state.should_stop_after_current_file());
    }
}
