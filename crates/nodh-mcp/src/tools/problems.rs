//! The capped list of problem paths that long-running tools return.

use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;
use std::path::Path;

/// Most problem paths a report lists. The counts always cover every entry.
pub(crate) const MAX_PROBLEMS: usize = 50;

/// One entry that did not come through cleanly.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Problem {
    /// Path relative to the flow's source root.
    pub path: String,
    /// `mismatched`, `missing`, or the reason the entry failed.
    pub problem: String,
}

/// Collects up to [`MAX_PROBLEMS`] problem paths.
#[derive(Default)]
pub(crate) struct Problems(pub Vec<Problem>);

impl Problems {
    /// Records one problem, if there is room.
    pub fn push(&mut self, path: &Path, problem: String) {
        if self.0.len() < MAX_PROBLEMS {
            self.0.push(Problem {
                path: path.display().to_string(),
                problem,
            });
        }
    }
}
