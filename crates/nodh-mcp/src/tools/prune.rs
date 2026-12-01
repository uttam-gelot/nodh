//! The `prune_plan` tool: which destination copies a prune would remove.

use crate::plans::PrunePlan;
use crate::server::{NodhServer, validated};
use nodh_core::{NodhError, Result as NodhResult};
use nodh_engine::prune;
use nodh_index::Connection;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::{Deserialize, Serialize};
use validator::Validate;

const DEFAULT_LIMIT: u32 = 100;

/// Arguments for the `prune_plan` tool.
#[derive(Debug, Deserialize, JsonSchema, Validate)]
pub struct PrunePlanArgs {
    /// Name of the flow.
    #[validate(length(min = 1, max = 255))]
    pub flow: String,
    /// A file must be gone from the source for at least this many days. Leave it out
    /// to use the `prune_days` setting.
    #[serde(default)]
    #[validate(range(min = 1, max = 36500))]
    pub older_than_days: Option<u32>,
    /// Maximum number of paths to list. The totals always cover every candidate.
    /// Default 100.
    #[serde(default)]
    #[validate(range(min = 1, max = 1000))]
    pub limit: Option<u32>,
}

/// Result of the `prune_plan` tool.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PrunePlanReport {
    /// The flow that was scanned.
    pub flow: String,
    /// The retention window that was applied, in days.
    pub cutoff_days: u32,
    /// Number of destination files a prune would remove.
    pub files: usize,
    /// Bytes a prune would free.
    pub bytes: u64,
    /// Paths of the files, relative to the source root, up to `limit`.
    pub paths: Vec<String>,
    /// True if there are more files than `paths` lists.
    pub truncated: bool,
    /// Give this id to the `prune` tool to remove exactly these files. It works once
    /// and expires after 10 minutes. Null when the server does not offer `prune`, or
    /// when there is nothing to prune.
    pub plan_id: Option<String>,
}

/// The retention window for `flow`: the argument if given, else the stored setting.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] when neither is set. There is no default, because
/// a default would delete data the operator never chose to delete.
pub(crate) fn cutoff_days(
    conn: &Connection,
    flow: &str,
    older_than_days: Option<u32>,
) -> NodhResult<u32> {
    if let Some(days) = older_than_days {
        return Ok(days);
    }
    prune::configured_cutoff_days(conn, flow)?.ok_or_else(|| NodhError::Validation {
        message: format!(
            "no prune_days is set for \"{flow}\": give older_than_days, or set prune_days \
             with `nodh settings set`"
        ),
    })
}

/// Builds the report for `plan`, listing at most `limit` paths.
pub(crate) fn report(plan: &prune::Plan, cutoff_days: u32, limit: usize) -> PrunePlanReport {
    PrunePlanReport {
        flow: plan.flow.clone(),
        cutoff_days,
        files: plan.candidates.len(),
        bytes: plan.total_bytes(),
        paths: plan
            .candidates
            .iter()
            .take(limit)
            .map(|c| c.rel_path.display().to_string())
            .collect(),
        truncated: plan.candidates.len() > limit,
        plan_id: None,
    }
}

#[tool_router(router = prune_plan_router, vis = "pub(crate)")]
impl NodhServer {
    /// Lists the destination copies a prune would remove.
    #[tool(
        description = "List the destination files that a prune of a flow would remove. \
A file is a candidate when it was removed from the source at least `older_than_days` \
days ago. This tool does not remove anything. When the server offers the prune \
tool, the result has a plan_id. Show the plan to the user before you give the plan_id to \
prune.",
        annotations(
            title = "Preview prune",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn prune_plan(
        &self,
        Parameters(args): Parameters<PrunePlanArgs>,
    ) -> Result<Json<PrunePlanReport>, CallToolResult> {
        let args = validated(args)?;
        let limit = args.limit.unwrap_or(DEFAULT_LIMIT) as usize;
        let (mut report, plan) = self
            .with_db(move |conn| {
                let days = cutoff_days(conn, &args.flow, args.older_than_days)?;
                let plan = prune::plan(conn, &args.flow, days)?;
                Ok((report(&plan, days, limit), plan))
            })
            .await?;
        if self.config.allow_destructive && !plan.candidates.is_empty() {
            report.plan_id = Some(self.plans.add_prune(PrunePlan {
                flow: plan.flow,
                cutoff_days: report.cutoff_days,
                candidates: plan.candidates,
            }));
        }
        Ok(Json(report))
    }
}
