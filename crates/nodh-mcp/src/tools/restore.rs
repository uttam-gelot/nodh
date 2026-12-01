//! The `restore_plan` tool: preview a restore, and make the plan `restore` runs.

use crate::plans::RestorePlan;
use crate::server::{NodhServer, validated};
use crate::tools::problems::{Problem, Problems};
use nodh_engine::restore::{self, ConflictPolicy, Event, Observer, Options};
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use validator::{Validate, ValidationError};

/// Arguments for the `restore_plan` tool.
#[derive(Debug, Deserialize, JsonSchema, Validate)]
pub struct RestorePlanArgs {
    /// Name of the flow.
    #[validate(length(min = 1, max = 255))]
    pub flow: String,
    /// Absolute path of the folder to restore into. Use a new or empty folder unless
    /// the user asked to replace files.
    #[validate(length(min = 1, max = 4096), custom(function = "absolute"))]
    pub into: String,
    /// Glob patterns that select what to restore, relative to the source root, for
    /// example `Documents/tax/**`. Leave it empty to restore every backed-up entry.
    #[serde(default)]
    #[validate(length(max = 1000))]
    pub paths: Vec<String>,
    /// Replace files that already exist in `into`. Without it, the restore leaves
    /// them and reports them as skipped.
    #[serde(default)]
    pub overwrite: bool,
}

fn absolute(path: &str) -> Result<(), ValidationError> {
    if Path::new(path).is_absolute() {
        Ok(())
    } else {
        Err(ValidationError::new("absolute").with_message("into must be an absolute path".into()))
    }
}

/// Result of `restore_plan` and `restore`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RestoreReport {
    /// The flow restored from.
    pub flow: String,
    /// The folder restored into.
    pub into: String,
    /// True for a preview. Nothing was written.
    pub preview: bool,
    /// True if `into` already has files in it.
    pub into_has_files: bool,
    /// What happens to a file that already exists in `into`: `skip` leaves it,
    /// `overwrite` replaces it.
    pub on_conflict: String,
    /// Entries restored, or that a restore would write.
    pub restored: u64,
    /// Bytes of file content restored, or that a restore would write.
    pub bytes_restored: u64,
    /// Entries left alone: not backed up, or already present without `overwrite`.
    pub skipped: u64,
    /// Destination copies that no longer match the index. They were not restored.
    pub mismatched: u64,
    /// Entries that could not be restored.
    pub failed: u64,
    /// True if the restore stopped before it finished.
    pub interrupted: bool,
    /// Entries that did not restore cleanly, up to 50.
    pub problems: Vec<Problem>,
    /// Give this id to the `restore` tool to run exactly this restore. It works once
    /// and expires after 10 minutes. Null when the server does not offer `restore`,
    /// or when there is nothing to restore.
    pub plan_id: Option<String>,
}

/// Collects the restore's problem paths.
#[derive(Default)]
pub(crate) struct Collect {
    pub problems: Problems,
}

impl Observer for Collect {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Mismatched { rel_path } => self.problems.push(rel_path, "mismatched".into()),
            Event::Failed { rel_path, reason } => self.problems.push(rel_path, (*reason).into()),
            _ => {}
        }
    }
}

/// True if `dir` exists and has at least one entry.
pub(crate) fn has_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
}

/// Builds a report from a restore summary.
pub(crate) fn report(
    summary: restore::Summary,
    options: &Options,
    into_has_files: bool,
    problems: Vec<Problem>,
) -> RestoreReport {
    RestoreReport {
        flow: summary.flow,
        into: summary.into.display().to_string(),
        preview: options.dry_run,
        into_has_files,
        on_conflict: match options.on_conflict {
            ConflictPolicy::Skip => "skip",
            ConflictPolicy::Overwrite => "overwrite",
        }
        .to_owned(),
        restored: summary.restored,
        bytes_restored: summary.bytes_restored,
        skipped: summary.skipped,
        mismatched: summary.mismatched,
        failed: summary.failed,
        interrupted: summary.interrupted,
        problems,
        plan_id: None,
    }
}

#[tool_router(router = restore_plan_router, vis = "pub(crate)")]
impl NodhServer {
    /// Previews a restore without writing anything.
    #[tool(
        description = "Preview a restore of backed-up files from a flow's destination \
into a folder. This tool writes nothing. When the server offers the restore tool, the \
result has a plan_id. Show the plan to the user before you give the plan_id to restore.",
        annotations(
            title = "Preview restore",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn restore_plan(
        &self,
        Parameters(args): Parameters<RestorePlanArgs>,
    ) -> Result<Json<RestoreReport>, CallToolResult> {
        let args = validated(args)?;
        let into = PathBuf::from(&args.into);
        let options = Options {
            paths: args.paths,
            dry_run: true,
            on_conflict: if args.overwrite {
                ConflictPolicy::Overwrite
            } else {
                ConflictPolicy::Skip
            },
        };
        let flow = args.flow;
        let (into, options, mut report) = self
            .with_db(move |conn| {
                let mut collect = Collect::default();
                let summary = restore::run(
                    conn,
                    &flow,
                    &into,
                    &options,
                    &nodh_core::Cancel::new(),
                    &mut collect,
                )?;
                let report = report(summary, &options, has_files(&into), collect.problems.0);
                Ok((into, options, report))
            })
            .await?;
        if self.config.allow_destructive && report.restored > 0 {
            report.plan_id = Some(self.plans.add_restore(RestorePlan {
                flow: report.flow.clone(),
                into,
                options: Options {
                    dry_run: false,
                    ..options
                },
            }));
        }
        Ok(Json(report))
    }
}
