//! `prune` and `restore`: the tools that remove or overwrite files.
//!
//! The server lists them only when the operator starts `nodh mcp --allow-destructive`.
//! Each one takes a `plan_id` and nothing else, so it runs exactly what its preview
//! tool showed. See [`crate::plans`].

use crate::progress::{Reporter, Tick};
use crate::server::{NodhServer, tool_error, validated};
use crate::tools::problems::{Problem, Problems};
use crate::tools::restore::{Collect, RestoreReport, has_files, report};
use nodh_engine::{prune, restore};
use rmcp::RoleServer;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::RequestContext;
use rmcp::{tool, tool_router};
use serde::{Deserialize, Serialize};
use validator::Validate;

/// Arguments for `prune` and `restore`.
#[derive(Debug, Deserialize, JsonSchema, Validate)]
pub struct PlanArgs {
    /// The `plan_id` from `prune_plan` or `restore_plan`.
    #[validate(length(min = 1, max = 64))]
    pub plan_id: String,
}

/// Result of the `prune` tool.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PruneReport {
    /// The flow that was pruned.
    pub flow: String,
    /// Files removed from the destination.
    pub pruned: u64,
    /// Bytes freed.
    pub bytes_freed: u64,
    /// Files left in place because they changed since the plan, for example because
    /// they came back to the source.
    pub skipped_changed: u64,
    /// Files that could not be removed.
    pub failed: u64,
    /// True if the prune stopped before it finished.
    pub interrupted: bool,
    /// Files that could not be removed, up to 50.
    pub problems: Vec<Problem>,
}

/// Sends progress for a pass over a known number of entries.
struct Count {
    reporter: Reporter,
    done: u64,
    total: u64,
    verb: &'static str,
}

impl Count {
    fn step(&mut self) {
        self.done += 1;
        self.reporter.report(
            Tick {
                done: self.done,
                total: Some(self.total),
                message: format!("{} {} of {} entries", self.verb, self.done, self.total),
            },
            self.done == self.total,
        );
    }
}

struct PruneWatch {
    count: Count,
    problems: Problems,
}

impl prune::Observer for PruneWatch {
    fn on(&mut self, event: &prune::Event<'_>) {
        match event {
            prune::Event::Pruned { .. } | prune::Event::SkippedStale { .. } => self.count.step(),
            prune::Event::Failed { rel_path, reason } => {
                self.count.step();
                self.problems.push(rel_path, (*reason).into());
            }
            _ => {}
        }
    }
}

struct RestoreWatch {
    count: Count,
    collect: Collect,
}

impl restore::Observer for RestoreWatch {
    fn on(&mut self, event: &restore::Event<'_>) {
        match event {
            restore::Event::Started { candidates, .. } => self.count.total = *candidates as u64,
            restore::Event::Restored { .. }
            | restore::Event::Skipped { .. }
            | restore::Event::Mismatched { .. }
            | restore::Event::Failed { .. } => self.count.step(),
            _ => {}
        }
        self.collect.on(event);
    }
}

#[tool_router(router = destructive_router, vis = "pub(crate)")]
impl NodhServer {
    /// Removes the destination copies that a prune plan lists.
    #[tool(
        description = "Remove from the destination the files that a prune_plan listed. \
This deletes backup copies of files that are gone from the source, and you cannot undo \
it. Give the plan_id from prune_plan. Before you call this tool, show the plan to the \
user and get their approval. A plan_id works once and expires after 10 minutes. A file \
that came back to the source since the plan is not removed.",
        annotations(
            title = "Prune backup",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn prune(
        &self,
        Parameters(args): Parameters<PlanArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<Json<PruneReport>, CallToolResult> {
        let args = validated(args)?;
        let plan = self
            .plans
            .take_prune(&args.plan_id)
            .map_err(|e| tool_error(&e))?;
        let report = self
            .run_long(&ctx, move |conn, cancel, reporter| {
                let mut watch = PruneWatch {
                    count: Count {
                        reporter,
                        done: 0,
                        total: plan.candidates.len() as u64,
                        verb: "Pruned",
                    },
                    problems: Problems::default(),
                };
                let s = prune::execute(
                    conn,
                    &plan.flow,
                    &plan.candidates,
                    plan.cutoff_days,
                    cancel,
                    &mut watch,
                )?;
                Ok(PruneReport {
                    flow: s.flow,
                    pruned: s.pruned,
                    bytes_freed: s.bytes_freed,
                    skipped_changed: s.skipped_stale,
                    failed: s.failed,
                    interrupted: s.interrupted,
                    problems: watch.problems.0,
                })
            })
            .await?;
        Ok(Json(report))
    }

    /// Runs the restore that a restore plan previewed.
    #[tool(
        description = "Restore backed-up files as a restore_plan previewed. With \
overwrite in the plan, this replaces files in the target folder, and you cannot undo it. \
Give the plan_id from restore_plan. Before you call this tool, show the plan to the user \
and get their approval. A plan_id works once and expires after 10 minutes.",
        annotations(
            title = "Restore files",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn restore(
        &self,
        Parameters(args): Parameters<PlanArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<Json<RestoreReport>, CallToolResult> {
        let args = validated(args)?;
        let plan = self
            .plans
            .take_restore(&args.plan_id)
            .map_err(|e| tool_error(&e))?;
        let report = self
            .run_long(&ctx, move |conn, cancel, reporter| {
                let into_has_files = has_files(&plan.into);
                let mut watch = RestoreWatch {
                    count: Count {
                        reporter,
                        done: 0,
                        total: 0,
                        verb: "Restored",
                    },
                    collect: Collect::default(),
                };
                let summary = restore::run(
                    conn,
                    &plan.flow,
                    &plan.into,
                    &plan.options,
                    cancel,
                    &mut watch,
                )?;
                Ok(report(
                    summary,
                    &plan.options,
                    into_has_files,
                    watch.collect.problems.0,
                ))
            })
            .await?;
        Ok(Json(report))
    }
}
