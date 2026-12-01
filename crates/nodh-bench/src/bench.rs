//! Timing a run, and timing `rsync -aX` over the same tree.
//!
//! PLAN.md Part 7 item 6 sets the bar: within 1.5× of `rsync -aX` on a first run, and
//! dramatically faster on an incremental one, because rsync re-walks and re-stats
//! everything while the index does not. Those are the two numbers this produces.
//!
//! `nodh` is driven **in-process** through [`nodh_engine::backup::run`] rather than by
//! spawning the binary. Two reasons: the [`Summary`] comes back, so the file and byte
//! counts are the engine's own rather than something scraped from stdout; and PLAN.md
//! Part 6 records that a `fork` inherits the run lock's `flock`, so the run path avoids
//! spawning. `rsync` is spawned, but only in its own phase, with no run in flight.

use nodh_core::{Cancel, LocationKind, NodhError, Result};
use nodh_engine::backup::{self, Options, Summary};
use nodh_engine::{flows, locations};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The flow every benchmark run uses.
const FLOW: &str = "bench";

/// What one timed phase cost.
#[derive(Debug, Clone)]
pub struct Phase {
    /// Row label.
    pub name: &'static str,
    /// Wall time.
    pub elapsed: Duration,
    /// Files the phase reported copying, when it reports one.
    pub files: Option<u64>,
    /// Bytes the phase reported copying, when it reports one.
    pub bytes: Option<u64>,
}

/// Everything a benchmark invocation measured.
#[derive(Debug, Default)]
pub struct Measured {
    /// The phases, in the order they ran.
    pub phases: Vec<Phase>,
    /// The flags `rsync` was actually invoked with, when it ran.
    ///
    /// Reported rather than assumed: see [`RSYNC_FLAGS`] for why the requested flags and
    /// the accepted ones are not the same thing on macOS.
    pub rsync_flags: Option<String>,
    /// Why the comparison is missing, when it is.
    pub rsync_error: Option<String>,
}

impl Measured {
    /// Looks a phase up by label.
    fn get(&self, name: &str) -> Option<&Phase> {
        self.phases.iter().find(|p| p.name == name)
    }
}

/// What to measure.
#[derive(Debug)]
pub struct Plan {
    /// The tree to back up.
    pub src: PathBuf,
    /// Destination root for `nodh`.
    pub dst: PathBuf,
    /// Destination root for `rsync`, when it is being compared.
    pub rsync_dst: Option<PathBuf>,
    /// Where the throwaway catalog goes.
    pub catalog: PathBuf,
    /// The `rsync` to compare against.
    ///
    /// Overridable because the one macOS ships is `openrsync`, which cannot copy the
    /// fixture at all; a Homebrew rsync 3.x can.
    pub bin: String,
    /// Whether the same-volume clone path is allowed to fire.
    ///
    /// The reason the flag exists at all: the only way to say what a fast path bought is
    /// to measure the same tree with it and without it.
    pub clone_files: bool,
    /// Copier pool size. `None` auto-tunes from the destination's rotational-ness, same
    /// as `nodh backup` — overridable so a benchmark can compare `--writers 1` against the
    /// auto-tuned default on one fixture, which is the only way to say what the pool
    /// bought over the single-threaded walk.
    pub writers: Option<usize>,
}

/// Runs every phase and returns what each cost.
///
/// # Errors
///
/// Returns whatever the engine returns, or [`NodhError::Destination`] if the catalog or a
/// destination cannot be prepared.
pub fn measure(plan: &Plan) -> Result<Measured> {
    let mut measured = Measured::default();

    reset(plan);
    let conn = catalog(plan)?;

    let opts = Options {
        clone_files: plan.clone_files,
        writers: plan.writers,
        ..Options::default()
    };

    // First run: an empty destination and a catalog that has never seen this tree. This
    // is the number PLAN.md compares against rsync.
    let (summary, elapsed) = timed_run(&conn, &opts)?;
    measured.phases.push(Phase {
        name: "nodh first",
        elapsed,
        files: Some(summary.files_copied),
        bytes: Some(summary.bytes_copied),
    });

    // Second run over an unchanged tree. Every entry should come back SKIP, and the cost
    // should be the walk and the diff and nothing else.
    let (summary, elapsed) = timed_run(&conn, &opts)?;
    measured.phases.push(Phase {
        name: "nodh incremental",
        elapsed,
        files: Some(summary.files_copied),
        bytes: Some(summary.bytes_copied),
    });

    if let Some(rsync_dst) = &plan.rsync_dst {
        compare(plan, rsync_dst, &mut measured)?;
    }

    Ok(measured)
}

/// Removes both destinations and the catalog.
///
/// Called at the top of every [`measure`], which is what makes `--repeat` mean anything:
/// a second pass into a destination that already holds the tree would be timing an
/// incremental run and labelling it a first one.
pub fn reset(plan: &Plan) {
    for tree in [Some(&plan.dst), plan.rsync_dst.as_ref()]
        .into_iter()
        .flatten()
    {
        // Unlock first. A destination holding a copy of the fixture holds a copy of its
        // `uchg` file and its deny-delete ACL too — faithfully, which is the point — and
        // `remove_dir_all` cannot delete either. Without this the second `--repeat` pass
        // measures a partly-populated destination.
        crate::fixture::clear(tree).ok();
        std::fs::remove_dir_all(tree).ok();
    }
    std::fs::remove_file(&plan.catalog).ok();
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = plan.catalog.as_os_str().to_owned();
        sidecar.push(suffix);
        std::fs::remove_file(PathBuf::from(sidecar)).ok();
    }
}

/// Keeps whichever of two measurements was faster, phase by phase.
///
/// Best-of rather than a mean: the slow passes are the ones that also picked up a
/// Spotlight index or a background flush, and averaging them in measures the machine
/// rather than the tool. Two runs of the same fixture here differed by 6×.
#[must_use]
pub fn best(a: Measured, b: Measured) -> Measured {
    let mut out = a;
    for phase in b.phases {
        match out.phases.iter_mut().find(|p| p.name == phase.name) {
            Some(existing) if phase.elapsed < existing.elapsed => *existing = phase,
            Some(_) => {}
            None => out.phases.push(phase),
        }
    }
    out.rsync_flags = out.rsync_flags.or(b.rsync_flags);
    out.rsync_error = out.rsync_error.or(b.rsync_error);
    out
}

/// Adds the two `rsync` phases, or records why they are missing.
///
/// A comparator that cannot copy the tree is a **finding**, not a crash: it does not
/// invalidate the numbers `nodh` already produced, and refusing to print them would throw
/// away the run. macOS's bundled `openrsync` does exactly this on the fixture — see
/// [`RSYNC_FLAGS`] — so the failure path here is the common one, not the exotic one.
fn compare(plan: &Plan, rsync_dst: &Path, measured: &mut Measured) -> Result<()> {
    let mut last: Option<String> = None;

    // Downgrade on a *runtime* failure, not only on a rejected flag. A dry run proves the
    // binary parses `--extended-attributes`; it does not prove the binary survives writing
    // the AppleDouble files that flag produces, and on the fixture it does not — the `._`
    // prefix pushes the 250-byte name past `NAME_MAX`.
    for flags in RSYNC_FLAGS {
        if !accepts(&plan.bin, &plan.src, flags)? {
            continue;
        }

        // A previous attempt may have left a half-copied tree, and timing a "first run"
        // into it would be timing an incremental one.
        std::fs::remove_dir_all(rsync_dst).ok();
        std::fs::create_dir_all(rsync_dst).map_err(|e| NodhError::destination_io(rsync_dst, e))?;

        match rsync(&plan.bin, &plan.src, rsync_dst, flags) {
            Ok(elapsed) => {
                measured.rsync_flags = Some(flags.join(" "));
                measured.phases.push(Phase {
                    name: "rsync first",
                    elapsed,
                    // rsync's own counts come from `--stats`, in a format that changes
                    // between versions. The tree is the one `nodh first` reported, and
                    // reprinting its numbers here would suggest rsync had confirmed them.
                    files: None,
                    bytes: None,
                });
                break;
            }
            Err(e) => last = Some(e.to_string()),
        }
    }

    let Some(flags) = measured.rsync_flags.clone() else {
        measured.rsync_error =
            Some(last.unwrap_or_else(|| format!("no flag set {} accepts", plan.bin)));
        return Ok(());
    };

    let flags: Vec<&str> = flags.split(' ').collect();
    match rsync(&plan.bin, &plan.src, rsync_dst, &flags) {
        Ok(elapsed) => measured.phases.push(Phase {
            name: "rsync incremental",
            elapsed,
            files: None,
            bytes: None,
        }),
        Err(e) => measured.rsync_error = Some(e.to_string()),
    }

    Ok(())
}

/// Opens a fresh catalog and registers the source, the destination and a flow.
fn catalog(plan: &Plan) -> Result<nodh_index::Connection> {
    if let Some(parent) = plan.catalog.parent() {
        std::fs::create_dir_all(parent).map_err(|e| NodhError::destination_io(parent, e))?;
    }
    std::fs::create_dir_all(&plan.dst).map_err(|e| NodhError::destination_io(&plan.dst, e))?;

    let mut conn = nodh_index::open(&plan.catalog)?;
    nodh_index::migrate(&mut conn)?;

    locations::add(
        &conn,
        &locations::AddRequest {
            path: plan.src.clone(),
            name: Some("bench-src".to_owned()),
            kind: LocationKind::Local,
            s3: None,
        },
    )?;
    locations::add(
        &conn,
        &locations::AddRequest {
            path: plan.dst.clone(),
            name: Some("bench-dst".to_owned()),
            kind: LocationKind::Local,
            s3: None,
        },
    )?;
    flows::add(
        &conn,
        &flows::AddRequest {
            from: "bench-src".to_owned(),
            to: "bench-dst".to_owned(),
            name: Some(FLOW.to_owned()),
            prefix: None,
            excludes: Vec::new(),
        },
    )?;

    Ok(conn)
}

/// Keeps the [`Summary`] that `run_end` carries.
///
/// `backup::run` returns `Err(PartialRun)` when some entries failed, and an error has no
/// summary attached — so a run over the fixture, which contains a `0000` file nothing can
/// read by design, would otherwise report zero files copied. The M3a event stream emits
/// `run_end` on the failure path for exactly this reason, and this is the first consumer
/// to depend on it.
#[derive(Default)]
struct Capture(Option<Summary>);

impl backup::Observer for Capture {
    fn on(&mut self, event: &backup::Event<'_>) {
        if let backup::Event::RunEnd { summary } = event {
            self.0 = Some((*summary).clone());
        }
    }
}

/// One backup, timed.
fn timed_run(conn: &nodh_index::Connection, opts: &Options) -> Result<(Summary, Duration)> {
    let mut capture = Capture::default();

    let started = Instant::now();
    let outcome = backup::run(conn, FLOW, opts, &Cancel::new(), &mut capture);
    let elapsed = started.elapsed();

    match outcome {
        Ok(summary) => Ok((summary, elapsed)),
        Err(NodhError::PartialRun { .. }) => Ok((capture.0.unwrap_or_default(), elapsed)),
        Err(e) => Err(e),
    }
}

/// The flag sets to try, best first.
///
/// PLAN.md item 6 names `rsync -aX`, and on a stock Mac that command does not run: macOS
/// ships `openrsync` announcing itself as "rsync version 2.6.9 compatible", and it has no
/// `-X`. Falling back silently would compare metadata-preserving `nodh` against a copy that
/// dropped every extended attribute, so the flags that actually ran are reported with the
/// numbers.
const RSYNC_FLAGS: [&[&str]; 3] = [
    &["-aX"],
    &["-a", "--extended-attributes"],
    // Last resort. `-a` alone copies no xattrs at all, so a comparison against it flatters
    // `nodh` and the table has to say so.
    &["-a"],
];

/// Whether this `rsync` parses `flags` at all.
///
/// A dry run rather than parsing `--help`: what a binary documents and what it accepts
/// have differed before, and `--dry-run --list-only` writes nothing.
fn accepts(bin: &str, src: &Path, flags: &[&str]) -> Result<bool> {
    std::process::Command::new(bin)
        .args(flags)
        .arg("--dry-run")
        .arg("--list-only")
        .arg(src)
        .output()
        .map(|out| out.status.success())
        .map_err(|e| NodhError::source_io(Path::new(bin), e))
}

/// One `rsync`, timed.
fn rsync(bin: &str, src: &Path, dst: &Path, flags: &[&str]) -> Result<Duration> {
    // A trailing slash on the source is what makes rsync copy the *contents* rather than
    // the directory itself, which is what `nodh` does.
    let mut from = src.as_os_str().to_owned();
    from.push("/");

    let started = Instant::now();
    let status = std::process::Command::new(bin)
        .args(flags)
        .arg("--delete")
        .arg(from)
        .arg(dst)
        .status()
        .map_err(|e| NodhError::source_io(Path::new(bin), e))?;
    let elapsed = started.elapsed();

    // rsync exits 23 or 24 on "some files could not be transferred", which is the same
    // situation `nodh` reports as a partial run — the unreadable fixture entries. Anything
    // else means the comparison did not happen.
    let code = status.code().unwrap_or(-1);
    if !status.success() && code != 23 && code != 24 {
        return Err(NodhError::Validation {
            message: format!("{bin} exited {code}; it could not copy this tree"),
        });
    }

    Ok(elapsed)
}

/// Renders the measurement as a markdown table, so it can be pasted where it will be read.
#[must_use]
pub fn table(measured: &Measured) -> String {
    let mut out = String::from("| phase | wall | files | bytes | MB/s |\n|---|---|---|---|---|\n");
    for phase in &measured.phases {
        writeln!(
            out,
            "| {} | {} | {} | {} | {} |",
            phase.name,
            format_duration(phase.elapsed),
            phase
                .files
                .map_or_else(|| "-".to_owned(), |f| f.to_string()),
            phase.bytes.map_or_else(|| "-".to_owned(), human_bytes),
            throughput(phase),
        )
        .ok();
    }

    out.push_str(&verdict(measured));
    out
}

/// The two sentences the table exists to support.
fn verdict(measured: &Measured) -> String {
    let mut out = String::new();

    if let Some(flags) = &measured.rsync_flags {
        writeln!(out, "\nrsync ran as `rsync {flags} --delete`.").ok();
        if flags == "-a" {
            // Said out loud because it changes what the ratio means. `nodh` copies extended
            // attributes and ACLs and hashes every byte it reads; `rsync -a` does none of
            // those, so a `nodh` that loses this comparison has not necessarily lost.
            writeln!(
                out,
                "That is **not** like-for-like: `-a` alone copies no extended attributes \
                 and no ACLs, which nodh does copy."
            )
            .ok();
        }
    }
    if let Some(error) = &measured.rsync_error {
        writeln!(
            out,
            "\nNo comparison: {error}. nodh's own numbers above still stand.",
        )
        .ok();
    }

    if let (Some(nodh), Some(rs)) = (measured.get("nodh first"), measured.get("rsync first")) {
        writeln!(
            out,
            "\nFirst run: nodh is {} rsync. PLAN.md Part 7 item 6 wants at most 1.5×.",
            ratio(nodh.elapsed, rs.elapsed)
        )
        .ok();
    }
    if let (Some(nodh), Some(rs)) = (
        measured.get("nodh incremental"),
        measured.get("rsync incremental"),
    ) {
        writeln!(
            out,
            "Incremental: nodh is {} rsync. This is the one the index is for.",
            ratio(nodh.elapsed, rs.elapsed)
        )
        .ok();
    }

    out
}

/// `a` against `b`, phrased so the direction cannot be misread.
#[allow(clippy::cast_precision_loss)]
fn ratio(a: Duration, b: Duration) -> String {
    let (a, b) = (a.as_secs_f64(), b.as_secs_f64());
    if b <= 0.0 || a <= 0.0 {
        return "not comparable at this resolution".to_owned();
    }
    if a <= b {
        format!("{:.2}× faster than", b / a)
    } else {
        format!("{:.2}× slower than", a / b)
    }
}

/// Megabytes a second, or a dash when the phase did not report bytes.
#[allow(clippy::cast_precision_loss)]
fn throughput(phase: &Phase) -> String {
    let Some(bytes) = phase.bytes else {
        return "-".to_owned();
    };
    let secs = phase.elapsed.as_secs_f64();
    if bytes == 0 || secs <= 0.0 {
        return "-".to_owned();
    }
    format!("{:.0}", bytes as f64 / secs / 1_000_000.0)
}

/// A wall time at a resolution a person can compare by eye.
fn format_duration(elapsed: Duration) -> String {
    let secs = elapsed.as_secs_f64();
    if secs < 1.0 {
        format!("{:.0} ms", secs * 1000.0)
    } else {
        format!("{secs:.2} s")
    }
}

/// Base 1000, matching what `nodh` itself reports.
#[allow(clippy::cast_precision_loss)]
fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["kB", "MB", "GB", "TB", "PB", "EB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = UNITS[0];
    for next in UNITS {
        unit = next;
        value /= 1000.0;
        if value < 1000.0 {
            break;
        }
    }
    format!("{value:.1} {unit}")
}
