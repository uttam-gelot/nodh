//! The `verify` tool: read the destination back and check it against the index.

use crate::progress::{Reporter, Tick};
use crate::server::{NodhServer, validated};
use crate::tools::problems::{Problem, Problems};
use nodh_core::{Cancel, Result as NodhResult};
use nodh_engine::verify::{self, Event, Observer, Options};
use nodh_index::Connection;
use rmcp::RoleServer;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::RequestContext;
use rmcp::{tool, tool_router};
use serde::{Deserialize, Serialize};
use validator::Validate;

/// Arguments for the `verify` tool.
#[derive(Debug, Deserialize, JsonSchema, Validate)]
pub struct VerifyArgs {
    /// Name of the flow.
    #[validate(length(min = 1, max = 255))]
    pub flow: String,
    /// Check every backed-up file again, also files that an earlier verify passed.
    /// Without it, the tool checks only files copied since the last verify.
    #[serde(default)]
    pub all: bool,
}

/// Result of a verify pass.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VerifyReport {
    /// The flow that was checked.
    pub flow: String,
    /// Files whose destination copy matches the index.
    pub verified: u64,
    /// Files whose destination copy changed. The next backup copies them again.
    pub mismatched: u64,
    /// Files with no copy at the destination. The next backup copies them again.
    pub missing: u64,
    /// Bytes read from the destination.
    pub bytes_read: u64,
    /// True if the pass stopped before it checked every file.
    pub interrupted: bool,
    /// Files that did not pass, up to 50.
    pub problems: Vec<Problem>,
}

/// Forwards verify events as progress and collects the problem paths.
struct Watch {
    reporter: Reporter,
    problems: Problems,
}

impl Observer for Watch {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Mismatched { rel_path } => self.problems.push(rel_path, "mismatched".into()),
            Event::Missing { rel_path } => self.problems.push(rel_path, "missing".into()),
            Event::Progress {
                files_done,
                files_known,
                bytes_done,
                bytes_known,
            } => self.reporter.report(
                Tick {
                    done: *bytes_done,
                    total: Some(*bytes_known),
                    message: format!("Checked {files_done} of {files_known} files"),
                },
                files_done == files_known,
            ),
            _ => {}
        }
    }
}

/// Runs one verify pass of `flow` and builds its report.
///
/// # Errors
///
/// Returns whatever [`verify::run`] returns, for example
/// [`nodh_core::NodhError::NotFound`] for an unknown flow.
pub(crate) fn run_verify(
    conn: &Connection,
    flow: &str,
    all: bool,
    cancel: &Cancel,
    reporter: Reporter,
) -> NodhResult<VerifyReport> {
    let mut watch = Watch {
        reporter,
        problems: Problems::default(),
    };
    let summary = verify::run(conn, flow, Options { all }, cancel, &mut watch)?;
    Ok(VerifyReport {
        flow: summary.flow,
        verified: summary.files_verified,
        mismatched: summary.mismatched,
        missing: summary.missing,
        bytes_read: summary.bytes_hashed,
        interrupted: summary.interrupted,
        problems: watch.problems.0,
    })
}

#[tool_router(router = verify_router, vis = "pub(crate)")]
impl NodhServer {
    /// Reads the destination back and checks each copy against the index.
    #[tool(
        description = "Read the backed-up files at the destination and check each one \
against the hash in the index. The destination drive must be connected. A file that \
changed or is missing is marked failed, and the next backup copies it again. This tool \
can take a long time. It sends progress, and the client can cancel it.",
        annotations(
            title = "Verify backup",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn verify(
        &self,
        Parameters(args): Parameters<VerifyArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<Json<VerifyReport>, CallToolResult> {
        let args = validated(args)?;
        let report = self
            .run_long(&ctx, move |conn, cancel, reporter| {
                run_verify(conn, &args.flow, args.all, cancel, reporter)
            })
            .await?;
        Ok(Json(report))
    }
}
