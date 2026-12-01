//! The `backup` tool: copy what changed in a flow's source to its destination.
//!
//! Runs the same steps as `nodh backup <flow>`: the copy, then a full verify when
//! `verify_all_days` says one is due. It never removes source files. That is
//! `--delete-source`, which stays a CLI-only action.

use crate::progress::{Reporter, Tick};
use crate::server::{NodhServer, validated};
use crate::tools::problems::{Problem, Problems};
use crate::tools::verify::{VerifyReport, run_verify};
use nodh_engine::backup::{self, Event, Observer, Overrides};
use nodh_engine::{flows, verify};
use rmcp::RoleServer;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::RequestContext;
use rmcp::{tool, tool_router};
use serde::{Deserialize, Serialize};
use validator::Validate;

/// Arguments for the `backup` tool.
#[derive(Debug, Deserialize, JsonSchema, Validate)]
pub struct BackupArgs {
    /// Name of the flow.
    #[validate(length(min = 1, max = 255))]
    pub flow: String,
}

/// Result of the `backup` tool.
#[derive(Debug, Serialize, JsonSchema)]
pub struct BackupReport {
    /// The flow that ran.
    pub flow: String,
    /// Files whose content was copied.
    pub files_copied: u64,
    /// Bytes copied.
    pub bytes_copied: u64,
    /// Folders and links created or updated.
    pub dirs_and_links: u64,
    /// Entries where only permissions or attributes changed.
    pub metadata_only: u64,
    /// Entries that already matched the backup.
    pub unchanged: u64,
    /// Entries that could not be copied. The next backup tries them again.
    pub failed: u64,
    /// Entries removed from the source since the last run. Their copies stay at the
    /// destination until a prune.
    pub gone_from_source: u64,
    /// True if the run stopped before it finished. The next run continues from
    /// where this one stopped.
    pub interrupted: bool,
    /// Entries that failed, up to 50.
    pub problems: Vec<Problem>,
    /// The full verify that ran after the copy because one was due. Null if none ran.
    pub full_verify: Option<VerifyReport>,
}

/// Forwards backup events as progress and collects the failed paths.
struct Watch {
    reporter: Reporter,
    problems: Problems,
}

impl Observer for Watch {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Failed { rel_path, error } => {
                self.problems.push(rel_path, error.user_message());
            }
            Event::Progress(p) => self.reporter.report(
                Tick {
                    done: p.bytes_done,
                    // Before discovery ends, `bytes_known` is a floor. A total that
                    // grows would make the client's bar move backwards.
                    total: p.total_known.then_some(p.bytes_known),
                    message: format!("Processed {} of {} entries", p.files_done, p.files_known),
                },
                false,
            ),
            _ => {}
        }
    }
}

#[tool_router(router = backup_router, vis = "pub(crate)")]
impl NodhServer {
    /// Copies what changed in a flow's source to its destination.
    #[tool(
        description = "Back up one flow: copy new and changed files from the source to \
the destination. The destination drive must be connected. The tool never removes or \
overwrites a source file. When the verify_all_days setting says a full check is due, the \
tool also verifies the destination after the copy. This tool can take a long time. It \
sends progress, and the client can cancel it. A cancelled run is safe, and the next \
run continues from where it stopped.",
        annotations(
            title = "Run backup",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn backup(
        &self,
        Parameters(args): Parameters<BackupArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<Json<BackupReport>, CallToolResult> {
        let args = validated(args)?;
        let report = self
            .run_long(&ctx, move |conn, cancel, reporter| {
                let detail = flows::get(conn, &args.flow)?;
                let opts = backup::resolve_options(
                    conn,
                    detail.id,
                    detail.flow.dst_id,
                    &Overrides::default(),
                )?;
                let mut watch = Watch {
                    reporter,
                    problems: Problems::default(),
                };
                let s = backup::run(conn, &args.flow, &opts, cancel, &mut watch)?;
                let clean = !s.interrupted && s.failed == 0;
                // Only after a clean run, as in the CLI: a verify against a catalog
                // that a failed run just changed would report on a moving target.
                let due = if clean {
                    verify::scheduled_full_verify(conn, &args.flow, nodh_core::time::now_secs())?
                } else {
                    None
                };
                let full_verify = due
                    .map(|_| run_verify(conn, &args.flow, true, cancel, watch.reporter))
                    .transpose()?;
                Ok(BackupReport {
                    flow: s.flow,
                    files_copied: s.files_copied,
                    bytes_copied: s.bytes_copied,
                    dirs_and_links: s.dirs + s.symlinks + s.hardlinks,
                    metadata_only: s.meta_only,
                    unchanged: s.skipped,
                    failed: s.failed,
                    gone_from_source: s.deleted,
                    interrupted: s.interrupted,
                    problems: watch.problems.0,
                    full_verify,
                })
            })
            .await?;
        Ok(Json(report))
    }
}
