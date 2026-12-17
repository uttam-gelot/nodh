//! The `clap` surface: every subcommand and flag `nodh` accepts.
//!
//! The whole command set is defined even though only `location` and `flow` are
//! implemented. Defining it once means `--help` describes the real tool from the first
//! commit, flag names get argued about before anyone's scripts depend on them, and
//! each milestone fills in a body rather than reopening the CLI design.
//!
//! The shape follows the model: you register **locations**, pair two of them into a
//! **flow**, and then every other command takes a flow name. Nothing takes a pair of
//! paths, because a pair of paths is not something the index can key state on.
//!
//! `clap` types appear only in this module. Command functions take these arg structs
//! and a `&Config`; domain code in `nodh-core` takes plain structs, so it stays testable
//! without constructing a parser.

use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

/// Back up files between registered locations, with resume and full metadata fidelity.
#[derive(Debug, Parser)]
#[command(
    name = "nodh",
    version,
    about = "Back up files between registered locations, with full metadata fidelity",
    long_about = "nodh mirrors one place onto another as plain browsable files, tracks \
                  what it has copied in a local index so re-runs are incremental, and \
                  resumes where it stopped when a half-finished drive is plugged back \
                  in.\n\n\
                  Register the places you care about with `nodh location add`, pair two \
                  of them with `nodh flow add`, then run the flow by name. A location \
                  can be the source of one flow and the destination of another.\n\n\
                  Exit codes: 0 success, 2 bad input or configuration, 3 source \
                  unreadable, 4 destination unwritable, 5 index error, 6 some files \
                  failed, 7 not implemented yet, 8 stopped before finishing.",
    propagate_version = true
)]
pub struct Cli {
    /// Flags accepted by every subcommand.
    #[command(flatten)]
    pub global: GlobalArgs,

    /// The subcommand to run.
    #[command(subcommand)]
    pub command: Commands,
}

/// Options that apply to every subcommand.
// A flags struct mirrors the command line one field per flag. Folding independent
// booleans into enums here would misrepresent the CLI, which accepts them in any
// combination.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Args, Clone)]
pub struct GlobalArgs {
    /// Increase log verbosity; repeat for more detail (-v, -vv)
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    pub verbose: u8,

    /// Suppress everything except errors
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    pub quiet: bool,

    /// Report what would happen without writing anything
    #[arg(long, global = true)]
    pub dry_run: bool,

    /// Emit newline-delimited JSON events instead of human-readable output
    #[arg(long, global = true)]
    pub json: bool,

    /// Skip paths matching this glob for this run; repeat for more than one
    ///
    /// A flow's own `--exclude` patterns, set at `nodh flow add`, always apply. These
    /// are additional.
    #[arg(long = "exclude", value_name = "GLOB", global = true)]
    pub excludes: Vec<String>,

    /// Number of parallel copy threads; auto-tuned from the drive type when unset
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u16).range(1..=64), global = true)]
    pub writers: Option<u16>,

    /// Which metadata fields decide whether a file changed; falls back to the
    /// settings store, then to the safe default, when unset
    #[arg(long = "files-cache", value_enum, global = true)]
    pub files_cache: Option<FilesCache>,

    /// Ignore inode numbers when detecting changes
    ///
    /// Network mounts and some FUSE filesystems hand out a fresh inode on every
    /// mount, which otherwise reports every file as changed on every run.
    #[arg(long, global = true)]
    pub ignore_inode: bool,

    /// Always copy bytes, never share blocks with the source
    ///
    /// When the destination is on the same volume as the source, a file is normally
    /// published as a copy-on-write clone: no bytes are written and no space is used
    /// until one side changes. The clone still gets a content hash, read from the source
    /// in a second pass — the two are the same blocks, so there is nothing for them to
    /// disagree about. This turns that off and takes the one-pass copy for everything.
    #[arg(long, global = true)]
    pub no_clone: bool,

    /// Whether each file waits for the drive before it gets its final name; falls back
    /// to the `durability` setting, then to `safe`, when unset
    ///
    /// Either way, the catalog records a file as copied only after its bytes are on
    /// the drive. `fast` skips the wait for each file and flushes the whole drive once
    /// per batch instead. If the power fails or the drive is unplugged during a run,
    /// files at the destination can have their final name but be empty or incomplete.
    /// The next run copies those files again from the source, and `nodh verify` reports
    /// them. Not available on Windows, where the run uses `safe` and says so.
    #[arg(long, value_enum, global = true)]
    pub durability: Option<DurabilityArg>,
}

/// The `--durability` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DurabilityArg {
    /// Wait until each file is on the drive before it gets its final name. The default.
    Safe,
    /// Skip that wait and flush the whole drive once per batch. Faster with many small
    /// files.
    Fast,
}

/// Which fields the change-detection cache compares.
///
/// The default keys on `ctime` because it is kernel-controlled and cannot be set from
/// userspace, while `mtime` can — `touch -t`, unzip, installers and rsync all set it
/// freely. An mtime-keyed tool silently skips files those touched, forever. The
/// weaker options exist so a user can trade that safety for speed knowingly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum FilesCache {
    /// Compare ctime, inode and size. The safe default.
    #[default]
    #[value(name = "ctime,inode,size")]
    CtimeInodeSize,
    /// Compare mtime and size. Faster on filesystems with unstable inodes; misses
    /// content changes that restored an old mtime.
    #[value(name = "mtime,size")]
    MtimeSize,
    /// Compare size only. Misses any edit that preserves length.
    #[value(name = "size")]
    Size,
    /// Re-copy everything every run.
    #[value(name = "disabled")]
    Disabled,
}

/// How a read command formats its results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum OutputFormat {
    /// Aligned columns for a terminal.
    #[default]
    Human,
    /// JSON, for scripts.
    Json,
}

/// Which backend serves a location.
///
/// Mirrors [`nodh_core::LocationKind`] rather than deriving `ValueEnum` on it directly:
/// `clap` derives belong in this module, and `nodh-core` must stay parser-free.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum LocationKindArg {
    /// A directory on a filesystem this machine has mounted.
    #[default]
    Local,
    /// A bucket on S3 or an S3-compatible object store.
    S3,
}

impl From<LocationKindArg> for nodh_core::LocationKind {
    fn from(value: LocationKindArg) -> Self {
        match value {
            LocationKindArg::Local => Self::Local,
            LocationKindArg::S3 => Self::S3,
        }
    }
}

/// What to do with source files after they are verified at the destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DeleteMode {
    /// Move them to the system trash (Trash, or the Recycle Bin on Windows), where they
    /// can still be recovered.
    Trash,
    /// Unlink them permanently.
    Permanent,
}

/// How restore handles files or links that already exist under `--to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum RestoreConflictArg {
    /// Leave existing target paths alone and report them as skipped.
    #[default]
    Skip,
    /// Replace existing target paths with the backed-up entry.
    Overwrite,
}

impl From<RestoreConflictArg> for nodh_engine::restore::ConflictPolicy {
    fn from(value: RestoreConflictArg) -> Self {
        match value {
            RestoreConflictArg::Skip => Self::Skip,
            RestoreConflictArg::Overwrite => Self::Overwrite,
        }
    }
}

/// Every `nodh` subcommand.
#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Manage the places nodh can read from or write to
    #[command(subcommand)]
    Location(LocationCmd),
    /// Manage source-to-destination pairings
    #[command(subcommand)]
    Flow(FlowCmd),
    /// Get, set and inspect configuration at global, location, or flow scope
    #[command(subcommand)]
    Settings(SettingsCmd),
    /// Run a flow, resuming if a previous run stopped
    Backup(BackupArgs),
    /// Show and run scheduled backups
    ///
    /// A flow's schedule is the `backup_schedule` setting, set at flow, location or
    /// global scope with `nodh settings set backup_schedule <VALUE>`. VALUE is `off`,
    /// `every:<hours>`, `daily:<hour>`, `weekly:<days>:<hour>` such as
    /// `weekly:mon,thu:21`, or `connect:<hours>` (when the drive is connected, at most
    /// once in that many hours). `schedule_skip_on_battery` and `schedule_catch_up` are
    /// `true` or `false`.
    #[command(subcommand)]
    Schedule(ScheduleCmd),
    /// Show the last run, what is left, and whether the backup is stale
    Status(StatusArgs),
    /// Re-read the destination and confirm every file matches the index
    Verify(VerifyArgs),
    /// Restore files, including metadata the destination could not store
    Restore(RestoreArgs),
    /// Rebuild the index from what is on the destination drive
    Reindex(ReindexArgs),
    /// List mounted volumes and show which hold a backup
    Devices(ListArgs),
    /// Remove destination files whose source is gone
    Prune(PruneArgs),
    /// List what a flow has backed up
    Ls(LsArgs),
    /// Search tracked entries across every flow, with filters and sorting
    Find(FindArgs),
    /// Show what would change on the next run
    Diff(FlowRefArgs),
    /// Attach or remove keyword tags on a tracked file or directory
    #[command(subcommand)]
    Tag(TagCmd),
    /// Attach, show, or remove a freeform note on a tracked file or directory
    #[command(subcommand)]
    Note(NoteCmd),
    /// Serve the Model Context Protocol on stdin and stdout, for AI tools
    ///
    /// An AI client such as Claude Code starts this command as a child process. Do not
    /// run it in a terminal: it waits for JSON-RPC messages on stdin.
    Mcp(McpArgs),
}

/// Arguments for `nodh mcp`.
#[derive(Debug, Args)]
pub struct McpArgs {
    /// Also offer the tools that remove or overwrite files: `prune` and `restore`
    ///
    /// Each one runs only a plan that the AI tool made first with `prune_plan` or
    /// `restore_plan`, so the plan can be shown to you before anything changes.
    #[arg(long)]
    pub allow_destructive: bool,
}

/// `nodh tag` subcommands.
#[derive(Debug, Subcommand)]
pub enum TagCmd {
    /// Attach a tag to a tracked entry
    Add(TagRefArgs),
    /// Remove a tag from a tracked entry
    Rm(TagRefArgs),
    /// List the tags on a tracked entry
    Ls(TagLsArgs),
}

/// `nodh note` subcommands.
#[derive(Debug, Subcommand)]
pub enum NoteCmd {
    /// Set the note on a tracked entry, replacing whatever was there
    Set(NoteSetArgs),
    /// Show the note on a tracked entry
    Show(NoteRefArgs),
    /// Remove the note on a tracked entry
    Unset(NoteRefArgs),
}

/// `nodh location` subcommands.
#[derive(Debug, Subcommand)]
pub enum LocationCmd {
    /// Register a place and report what its filesystem can store
    Add(LocationAddArgs),
    /// List registered locations
    Ls(ListArgs),
    /// Re-measure what a location's filesystem can store
    Probe(LocationRefArgs),
    /// Change a location's name; nothing on the drive is touched
    Edit(LocationEditArgs),
    /// Save new S3 keys for a location, after a check that the bucket accepts them
    Keys(LocationKeysArgs),
    /// Forget a location and the S3 keys nodh saved for it; refused while a flow still uses it
    Rm(LocationRefArgs),
}

/// `nodh flow` subcommands.
#[derive(Debug, Subcommand)]
pub enum FlowCmd {
    /// Pair two registered locations
    Add(FlowAddArgs),
    /// List flows
    Ls(ListArgs),
    /// Show one flow in full
    Show(FlowRefArgs),
    /// Change a flow's name or exclude patterns
    Edit(FlowEditArgs),
    /// Forget a flow; the files already backed up are left alone
    Rm(FlowRefArgs),
}

/// `nodh settings` subcommands.
#[derive(Debug, Subcommand)]
pub enum SettingsCmd {
    /// Set a value at one scope
    Set(SettingsSetArgs),
    /// Read the value set at one scope
    Get(SettingsGetArgs),
    /// Remove the value set at one scope
    Unset(SettingsUnsetArgs),
    /// List every value set at one scope
    Ls(SettingsLsArgs),
}

/// Which scope a `nodh settings` command reads or writes.
///
/// Exactly one is required. There is no implicit default scope, the same way
/// `--delete-source` has no default mode — a setting that silently landed at global
/// when the user meant `--flow nightly` would be a hard mistake to notice later.
#[derive(Debug, Args, Clone)]
#[group(required = true, multiple = false)]
pub struct SettingsScopeArgs {
    /// The workspace-wide default
    #[arg(long)]
    pub global: bool,
    /// A registered location's override
    #[arg(long, value_name = "NAME")]
    pub location: Option<String>,
    /// A single flow's override
    #[arg(long, value_name = "NAME")]
    pub flow: Option<String>,
}

/// Arguments for `nodh settings set`.
#[derive(Debug, Args)]
pub struct SettingsSetArgs {
    /// Which scope to set it at
    #[command(flatten)]
    pub scope: SettingsScopeArgs,
    /// Setting name, e.g. `prune_days`
    #[arg(value_name = "KEY")]
    pub key: String,
    /// New value
    #[arg(value_name = "VALUE")]
    pub value: String,
}

/// Arguments for `nodh settings get`.
#[derive(Debug, Args)]
pub struct SettingsGetArgs {
    /// Which scope to read
    #[command(flatten)]
    pub scope: SettingsScopeArgs,
    /// Setting name
    #[arg(value_name = "KEY")]
    pub key: String,
}

/// Arguments for `nodh settings unset`.
#[derive(Debug, Args)]
pub struct SettingsUnsetArgs {
    /// Which scope to clear it from
    #[command(flatten)]
    pub scope: SettingsScopeArgs,
    /// Setting name
    #[arg(value_name = "KEY")]
    pub key: String,
}

/// Arguments for `nodh settings ls`.
#[derive(Debug, Args)]
pub struct SettingsLsArgs {
    /// Which scope to list
    #[command(flatten)]
    pub scope: SettingsScopeArgs,
    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
    pub format: OutputFormat,
}

impl Commands {
    /// The subcommand name as typed, for error messages and log fields.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Location(sub) => match sub {
                LocationCmd::Add(_) => "location add",
                LocationCmd::Ls(_) => "location ls",
                LocationCmd::Probe(_) => "location probe",
                LocationCmd::Edit(_) => "location edit",
                LocationCmd::Keys(_) => "location keys",
                LocationCmd::Rm(_) => "location rm",
            },
            Self::Flow(sub) => match sub {
                FlowCmd::Add(_) => "flow add",
                FlowCmd::Ls(_) => "flow ls",
                FlowCmd::Show(_) => "flow show",
                FlowCmd::Edit(_) => "flow edit",
                FlowCmd::Rm(_) => "flow rm",
            },
            Self::Settings(sub) => match sub {
                SettingsCmd::Set(_) => "settings set",
                SettingsCmd::Get(_) => "settings get",
                SettingsCmd::Unset(_) => "settings unset",
                SettingsCmd::Ls(_) => "settings ls",
            },
            Self::Backup(_) => "backup",
            Self::Schedule(sub) => match sub {
                ScheduleCmd::Show(_) => "schedule show",
                ScheduleCmd::RunDue => "schedule run-due",
                ScheduleCmd::Install(_) => "schedule install",
                ScheduleCmd::Uninstall => "schedule uninstall",
            },
            Self::Status(_) => "status",
            Self::Verify(_) => "verify",
            Self::Restore(_) => "restore",
            Self::Reindex(_) => "reindex",
            Self::Devices(_) => "devices",
            Self::Prune(_) => "prune",
            Self::Ls(_) => "ls",
            Self::Find(_) => "find",
            Self::Diff(_) => "diff",
            Self::Tag(sub) => match sub {
                TagCmd::Add(_) => "tag add",
                TagCmd::Rm(_) => "tag rm",
                TagCmd::Ls(_) => "tag ls",
            },
            Self::Note(sub) => match sub {
                NoteCmd::Set(_) => "note set",
                NoteCmd::Show(_) => "note show",
                NoteCmd::Unset(_) => "note unset",
            },
            Self::Mcp(_) => "mcp",
        }
    }
}

/// Arguments for `nodh location add`.
#[derive(Debug, Args)]
pub struct LocationAddArgs {
    /// Folder, mount point or drive to register. For `--kind s3`, any label that is not
    /// used yet, such as the bucket name: the folder inside the bucket is set by
    /// `nodh flow add --prefix`
    #[arg(value_name = "PATH")]
    pub path: PathBuf,

    /// Name to refer to it by; derived from the folder name when omitted
    #[arg(long, value_name = "NAME")]
    pub name: Option<String>,

    /// Which backend serves it
    #[arg(long, value_enum, default_value_t = LocationKindArg::Local)]
    pub kind: LocationKindArg,

    /// Bucket name — required with `--kind s3`
    #[arg(long, value_name = "BUCKET")]
    pub bucket: Option<String>,

    /// Endpoint URL of the provider, without the bucket — `--kind s3` only; omit it for Amazon
    /// S3. Example for Cloudflare R2: `https://<ACCOUNT_ID>.r2.cloudflarestorage.com`
    #[arg(long, value_name = "URL")]
    pub endpoint: Option<String>,

    /// Region — `--kind s3` only, where the provider requires one. Cloudflare R2 uses `auto`
    #[arg(long, value_name = "REGION")]
    pub region: Option<String>,

    /// Use path-style addressing (`endpoint/bucket/key`) instead of virtual-hosted —
    /// `--kind s3` only, required by some self-hosted S3-compatible targets
    #[arg(long)]
    pub path_style: bool,

    /// Use the saved S3 keys of another location — `--kind s3` only. Without this flag,
    /// `--keys-stdin` or `--credential-env`, nodh asks for the keys and saves them
    #[arg(long, value_name = "LOCATION", conflicts_with_all = ["keys_stdin", "credential_env"])]
    pub keys_from: Option<String>,

    /// Read the S3 keys from standard input — `--kind s3` only. Line 1 is the access key ID,
    /// line 2 is the secret access key, and line 3 is the session token of temporary keys
    #[arg(long, conflicts_with = "credential_env")]
    pub keys_stdin: bool,

    /// Prefix of the environment variables that hold the S3 keys, for keys that you manage
    /// yourself — `--kind s3` only. nodh reads `{PREFIX}_ACCESS_KEY_ID`,
    /// `{PREFIX}_SECRET_ACCESS_KEY` and, for temporary keys, `{PREFIX}_SESSION_TOKEN`. When
    /// none is set, nodh looks for the same names in `nodh_credentials` in the catalog folder
    #[arg(long, value_name = "PREFIX")]
    pub credential_env: Option<String>,
}

/// Arguments for `nodh location keys`.
#[derive(Debug, Args)]
pub struct LocationKeysArgs {
    /// Name of the S3 location
    #[arg(value_name = "NAME")]
    pub name: String,

    /// Read the keys from standard input. Line 1 is the access key ID, line 2 is the secret
    /// access key, and line 3 is the session token of temporary keys
    #[arg(long)]
    pub keys_stdin: bool,
}

/// Arguments naming one location.
#[derive(Debug, Args)]
pub struct LocationRefArgs {
    /// Name of the location
    #[arg(value_name = "NAME")]
    pub name: String,
}

/// Arguments for `nodh flow add`.
#[derive(Debug, Args)]
pub struct FlowAddArgs {
    /// Location to read from
    #[arg(long = "from", value_name = "LOCATION")]
    pub from: String,

    /// Location to write to
    #[arg(long = "to", value_name = "LOCATION")]
    pub to: String,

    /// Name for this flow; derived from the two location names when omitted
    #[arg(long, value_name = "NAME")]
    pub name: Option<String>,

    /// Folder this flow owns: under data/ on a drive, or directly in an S3 bucket
    ///
    /// Defaults to the flow name, so two flows onto one drive never collide.
    #[arg(long, value_name = "DIR")]
    pub prefix: Option<PathBuf>,

    /// Skip paths matching this glob on every run of this flow; repeat for more
    #[arg(long = "exclude", value_name = "GLOB")]
    pub excludes: Vec<String>,
}

/// Arguments for `nodh location edit`.
#[derive(Debug, Args)]
pub struct LocationEditArgs {
    /// Name of the location to change
    #[arg(value_name = "NAME")]
    pub name: String,

    /// New name for the location
    #[arg(long = "name", value_name = "NEW_NAME")]
    pub new_name: Option<String>,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
    pub format: OutputFormat,
}

/// Arguments for `nodh flow edit`.
///
/// The exclude flags edit the stored list rather than replace it, so adding one
/// pattern does not mean retyping the others. They apply in the order clear, remove,
/// add, which makes `--exclude-clear --exclude-add X` mean "only X".
#[derive(Debug, Args)]
pub struct FlowEditArgs {
    /// Name of the flow to change
    #[arg(value_name = "FLOW")]
    pub flow: String,

    /// New name for the flow; the destination folder keeps its name
    #[arg(long = "name", value_name = "NEW_NAME")]
    pub new_name: Option<String>,

    /// Add an exclude pattern; repeat for more
    #[arg(long = "exclude-add", value_name = "GLOB")]
    pub exclude_add: Vec<String>,

    /// Remove an exclude pattern; repeat for more
    #[arg(long = "exclude-rm", value_name = "GLOB")]
    pub exclude_rm: Vec<String>,

    /// Remove every exclude pattern
    #[arg(long = "exclude-clear")]
    pub exclude_clear: bool,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
    pub format: OutputFormat,
}

/// Arguments naming one flow.
#[derive(Debug, Args)]
pub struct FlowRefArgs {
    /// Name of the flow
    #[arg(value_name = "FLOW")]
    pub flow: String,
}

/// Arguments for a listing command.
#[derive(Debug, Args)]
pub struct ListArgs {
    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
    pub format: OutputFormat,
}

/// `nodh schedule` subcommands.
#[derive(Debug, Subcommand)]
pub enum ScheduleCmd {
    /// Show each flow's schedule, its last backup, and when the next one is due
    Show(ScheduleShowArgs),
    /// Back up every flow that is due and whose drives are plugged in
    ///
    /// The job the operating system starts once an hour runs this command. A due flow
    /// whose source or destination is not there now is skipped until the next check.
    RunDue,
    /// Add the hourly job that runs `nodh schedule run-due` to the operating system
    ///
    /// A launchd agent on macOS, a systemd user timer on Linux. Run it again after
    /// moving the nodh program. The job uses the same catalog as this command.
    Install(ScheduleInstallArgs),
    /// Remove the hourly job; flow schedules stay as they are
    Uninstall,
}

/// Arguments for `nodh schedule install`.
#[derive(Debug, Args)]
pub struct ScheduleInstallArgs {
    /// The nodh program the job starts; defaults to this one
    #[arg(long, value_name = "PATH")]
    pub exe: Option<PathBuf>,
}

/// Arguments for `nodh schedule show`.
#[derive(Debug, Args)]
pub struct ScheduleShowArgs {
    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
    pub format: OutputFormat,
}

/// Arguments for `nodh status`.
#[derive(Debug, Args)]
pub struct StatusArgs {
    /// Flow to report on; defaults to `NODH_FLOW`, or all flows if that is unset
    #[arg(value_name = "FLOW")]
    pub flow: Option<String>,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
    pub format: OutputFormat,
}

/// Arguments for `nodh verify`.
#[derive(Debug, Args)]
pub struct VerifyArgs {
    /// Flow to verify
    #[arg(value_name = "FLOW")]
    pub flow: String,

    /// Re-hash every file, not only those never verified
    #[arg(long)]
    pub all: bool,
}

/// Arguments for `nodh restore`.
#[derive(Debug, Args)]
pub struct RestoreArgs {
    /// Flow to restore from
    #[arg(value_name = "FLOW")]
    pub flow: String,

    /// Directory to restore into
    ///
    /// Required and never defaulted to the original absolute paths — a restore that
    /// silently overwrites the live tree it was meant to protect is not recoverable.
    #[arg(long = "to", value_name = "DIR")]
    pub into: PathBuf,

    /// Restore only paths matching this glob; repeat for more than one
    #[arg(long = "path", value_name = "GLOB")]
    pub paths: Vec<String>,

    /// What to do when a selected path already exists under --to
    #[arg(long, value_enum, default_value_t = RestoreConflictArg::Skip, value_name = "MODE")]
    pub on_conflict: RestoreConflictArg,
}

/// Arguments for `nodh reindex`.
#[derive(Debug, Args)]
pub struct ReindexArgs {
    /// Flow to reindex
    #[arg(value_name = "FLOW")]
    pub flow: String,

    /// Skip the confirmation prompt before discarding the flow's existing rows
    #[arg(long)]
    pub yes: bool,

    /// Reconstruct rows the source can't be re-read for, from destination + sidecar
    /// evidence only
    #[arg(long)]
    pub allow_unreachable_source: bool,
}

/// Arguments for `nodh prune`.
#[derive(Debug, Args)]
pub struct PruneArgs {
    /// Flow to prune
    #[arg(value_name = "FLOW")]
    pub flow: String,

    /// How many days a deleted-from-source file's destination copy is kept
    ///
    /// Overrides whatever `prune_days` resolves to via `nodh settings` (flow, then its
    /// destination location, then global). Required if none of those has a value.
    #[arg(long, value_name = "DAYS", value_parser = clap::value_parser!(u32).range(1..))]
    pub older_than_days: Option<u32>,

    /// Actually delete
    ///
    /// Without this the command prints what it would remove and exits 0, so the safe
    /// path is the default and the destructive one stays scriptable.
    #[arg(long)]
    pub confirm: bool,
}

/// Arguments for `nodh ls`.
#[derive(Debug, Args)]
pub struct LsArgs {
    /// Flow to list
    #[arg(value_name = "FLOW")]
    pub flow: String,

    /// Only show paths under this prefix
    #[arg(value_name = "PREFIX")]
    pub prefix: Option<PathBuf>,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
    pub format: OutputFormat,
}

/// What kind of entry `nodh find --type` filters to.
///
/// Mirrors [`nodh_core::meta::EntryKind`] rather than deriving `ValueEnum` on it
/// directly: `clap` derives belong in this module, and `nodh-core` must stay
/// parser-free. Names match [`crate::output::kind_label`]'s strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum EntryKindArg {
    /// A regular file.
    File,
    /// A directory.
    Dir,
    /// A symbolic link.
    Link,
    /// A named pipe.
    Fifo,
    /// A unix domain socket.
    Socket,
    /// A block or character device node.
    Device,
}

impl From<EntryKindArg> for nodh_core::meta::EntryKind {
    fn from(value: EntryKindArg) -> Self {
        match value {
            EntryKindArg::File => Self::File,
            EntryKindArg::Dir => Self::Dir,
            EntryKindArg::Link => Self::Symlink,
            EntryKindArg::Fifo => Self::Fifo,
            EntryKindArg::Socket => Self::Socket,
            EntryKindArg::Device => Self::Device,
        }
    }
}

/// What `nodh find --sort` orders by.
///
/// Mirrors [`nodh_index::store::files::SortField`] rather than deriving `ValueEnum` on
/// it directly, for the same reason as [`EntryKindArg`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum SortByArg {
    /// Path order — the same as `nodh ls`.
    #[default]
    Name,
    /// By size, smallest first unless `--desc`.
    Size,
    /// By modification time, oldest first unless `--desc`.
    Mtime,
    /// By entry type.
    Type,
    /// By tracked state (pending/copied/verified/...).
    State,
}

impl From<SortByArg> for nodh_index::store::files::SortField {
    fn from(value: SortByArg) -> Self {
        match value {
            SortByArg::Name => Self::Name,
            SortByArg::Size => Self::Size,
            SortByArg::Mtime => Self::Mtime,
            SortByArg::Type => Self::Kind,
            SortByArg::State => Self::State,
        }
    }
}

/// Arguments for `nodh find`.
#[derive(Debug, Args)]
pub struct FindArgs {
    /// Case-insensitive substring to search for in tracked paths, tags, and notes
    #[arg(value_name = "QUERY")]
    pub query: Option<String>,

    /// Search only this flow instead of every flow
    #[arg(long, value_name = "NAME")]
    pub flow: Option<String>,

    /// Only show entries of this type; repeatable
    #[arg(long = "type", value_enum, value_name = "TYPE")]
    pub kinds: Vec<EntryKindArg>,

    /// Only show entries at least this many bytes
    #[arg(long, value_name = "BYTES")]
    pub min_size: Option<u64>,

    /// Only show entries at most this many bytes
    #[arg(long, value_name = "BYTES")]
    pub max_size: Option<u64>,

    /// Column to sort by
    #[arg(long, value_enum, default_value_t = SortByArg::Name)]
    pub sort: SortByArg,

    /// Reverse the sort order
    #[arg(long)]
    pub desc: bool,

    /// Show at most this many results
    #[arg(long, value_name = "N")]
    pub limit: Option<i64>,

    /// Only show entries carrying this tag; repeat to require more than one
    #[arg(long = "tag", value_name = "TAG")]
    pub tags: Vec<String>,

    /// Only show entries whose note contains this text, case-insensitive
    #[arg(long, value_name = "TEXT")]
    pub note_contains: Option<String>,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
    pub format: OutputFormat,
}

/// Arguments naming one tracked entry and a tag on it, for `nodh tag add`/`nodh tag rm`.
#[derive(Debug, Args)]
pub struct TagRefArgs {
    /// Flow the entry belongs to
    #[arg(value_name = "FLOW")]
    pub flow: String,

    /// Path relative to the flow's source root
    #[arg(value_name = "PATH")]
    pub path: PathBuf,

    /// The tag
    #[arg(value_name = "TAG")]
    pub tag: String,
}

/// Arguments for `nodh tag ls`.
#[derive(Debug, Args)]
pub struct TagLsArgs {
    /// Flow the entry belongs to
    #[arg(value_name = "FLOW")]
    pub flow: String,

    /// Path relative to the flow's source root
    #[arg(value_name = "PATH")]
    pub path: PathBuf,
}

/// Arguments for `nodh note set`.
#[derive(Debug, Args)]
pub struct NoteSetArgs {
    /// Flow the entry belongs to
    #[arg(value_name = "FLOW")]
    pub flow: String,

    /// Path relative to the flow's source root
    #[arg(value_name = "PATH")]
    pub path: PathBuf,

    /// The note's text
    #[arg(value_name = "TEXT")]
    pub text: String,
}

/// Arguments naming one tracked entry, for `nodh note show`/`nodh note unset`.
#[derive(Debug, Args)]
pub struct NoteRefArgs {
    /// Flow the entry belongs to
    #[arg(value_name = "FLOW")]
    pub flow: String,

    /// Path relative to the flow's source root
    #[arg(value_name = "PATH")]
    pub path: PathBuf,
}

/// Arguments for `nodh backup`, which also carries the destructive delete gate.
///
/// Exactly one of `flow` or `auto` is required — `conflicts_with` only rules out
/// having both, so the bare-neither case parses fine and is rejected at the command
/// layer with [`nodh_core::NodhError::Validation`], since clap's derive cannot express
/// "at least one of" declaratively.
#[derive(Debug, Args)]
pub struct BackupArgs {
    /// Flow to run
    #[arg(value_name = "FLOW", conflicts_with = "auto")]
    pub flow: Option<String>,

    /// Scan mounted volumes and run every flow whose destination is plugged in
    ///
    /// Not combinable with `--delete-source`: confirming (or skipping confirmation
    /// for) a destructive deletion across a whole batch of flows in one unattended
    /// run is a separate design question, deferred rather than built here.
    #[arg(long, conflicts_with_all = ["flow", "delete_source"])]
    pub auto: bool,

    /// Delete each source file once its copy is verified
    ///
    /// Destructive. Requires a byte-for-byte match at the destination, runs only
    /// after all copying finishes, and prints the full list for confirmation first.
    #[arg(long, value_enum, value_name = "MODE", conflicts_with = "auto")]
    pub delete_source: Option<DeleteMode>,

    /// How many days a source file must have been verified before --delete-source
    /// will remove it
    ///
    /// Overrides whatever `delete_source_days` resolves to via `nodh settings` (flow,
    /// then its source location, then global). Meaningless without `--delete-source`;
    /// that dependency is checked at the command layer, not by clap, the same way
    /// `flow`/`auto` "at least one of" is.
    #[arg(long, value_name = "DAYS", value_parser = clap::value_parser!(u32).range(1..))]
    pub older_than_days: Option<u32>,

    /// Skip the confirmation prompt for --delete-source
    #[arg(long)]
    pub yes: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn the_cli_definition_is_internally_consistent() {
        // Catches duplicate short flags, bad `conflicts_with` targets and unreachable
        // defaults at test time rather than on a user's first run.
        Cli::command().debug_assert();
    }

    #[test]
    fn schedule_has_show_and_run_due() {
        let cli = Cli::try_parse_from(["nodh", "schedule", "run-due"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Schedule(ScheduleCmd::RunDue)
        ));

        let cli = Cli::try_parse_from(["nodh", "schedule", "show", "--format", "json"]).unwrap();
        let Commands::Schedule(ScheduleCmd::Show(args)) = &cli.command else {
            panic!("expected schedule show, got {:?}", cli.command);
        };
        assert!(matches!(args.format, OutputFormat::Json));

        let cli =
            Cli::try_parse_from(["nodh", "schedule", "install", "--exe", "/opt/nodh"]).unwrap();
        let Commands::Schedule(ScheduleCmd::Install(args)) = &cli.command else {
            panic!("expected schedule install, got {:?}", cli.command);
        };
        assert_eq!(args.exe.as_deref(), Some(std::path::Path::new("/opt/nodh")));

        assert!(Cli::try_parse_from(["nodh", "schedule"]).is_err());
    }

    #[test]
    fn location_add_takes_a_path_and_an_optional_name() {
        let cli = Cli::try_parse_from(["nodh", "location", "add", "/Volumes/MyHDD"]).unwrap();
        let Commands::Location(LocationCmd::Add(args)) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.path, PathBuf::from("/Volumes/MyHDD"));
        assert!(args.name.is_none(), "the name is derived when omitted");
        assert_eq!(args.kind, LocationKindArg::Local);
        assert_eq!(cli.command.name(), "location add");
    }

    #[test]
    fn location_add_requires_a_path() {
        assert!(Cli::try_parse_from(["nodh", "location", "add"]).is_err());
    }

    #[test]
    fn location_add_parses_s3_flags() {
        let cli = Cli::try_parse_from([
            "nodh",
            "location",
            "add",
            "backups/laptop",
            "--kind",
            "s3",
            "--bucket",
            "my-bucket",
            "--endpoint",
            "https://s3.example.com",
            "--region",
            "us-east-1",
            "--path-style",
            "--credential-env",
            "NODH_S3_TEST",
        ])
        .unwrap();
        let Commands::Location(LocationCmd::Add(args)) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.kind, LocationKindArg::S3);
        assert_eq!(args.bucket.as_deref(), Some("my-bucket"));
        assert_eq!(args.endpoint.as_deref(), Some("https://s3.example.com"));
        assert_eq!(args.region.as_deref(), Some("us-east-1"));
        assert!(args.path_style);
        assert_eq!(args.credential_env.as_deref(), Some("NODH_S3_TEST"));
    }

    #[test]
    fn location_add_takes_its_s3_keys_from_one_place_only() {
        let add = |flags: &[&str]| {
            let args = [&["nodh", "location", "add", "b", "--kind", "s3"], flags].concat();
            Cli::try_parse_from(args).is_ok()
        };
        assert!(add(&["--keys-stdin"]));
        assert!(add(&["--keys-from", "cloud"]));
        assert!(!add(&["--keys-stdin", "--keys-from", "cloud"]));
        assert!(!add(&["--keys-stdin", "--credential-env", "P"]));
        assert!(!add(&["--keys-from", "cloud", "--credential-env", "P"]));
    }

    #[test]
    fn location_add_s3_flags_default_to_absent() {
        let cli = Cli::try_parse_from(["nodh", "location", "add", "/Volumes/MyHDD"]).unwrap();
        let Commands::Location(LocationCmd::Add(args)) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert!(args.bucket.is_none());
        assert!(args.endpoint.is_none());
        assert!(args.region.is_none());
        assert!(!args.path_style);
        assert!(args.credential_env.is_none());
    }

    #[test]
    fn flow_add_requires_both_ends() {
        assert!(Cli::try_parse_from(["nodh", "flow", "add", "--from", "docs"]).is_err());
        assert!(Cli::try_parse_from(["nodh", "flow", "add", "--to", "hdd"]).is_err());

        let cli =
            Cli::try_parse_from(["nodh", "flow", "add", "--from", "docs", "--to", "hdd"]).unwrap();
        let Commands::Flow(FlowCmd::Add(args)) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.from, "docs");
        assert_eq!(args.to, "hdd");
        assert!(args.prefix.is_none());
    }

    #[test]
    fn repeated_flow_excludes_accumulate() {
        let cli = Cli::try_parse_from([
            "nodh",
            "flow",
            "add",
            "--from",
            "a",
            "--to",
            "b",
            "--exclude",
            "*.tmp",
            "--exclude",
            "cache/**",
        ])
        .unwrap();
        let Commands::Flow(FlowCmd::Add(args)) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.excludes, ["*.tmp", "cache/**"]);
    }

    #[test]
    fn every_run_command_is_addressed_by_flow_name() {
        // The whole point of the model: no command takes a pair of paths, because a
        // pair of paths is not something per-file state can be keyed on.
        let cli = Cli::try_parse_from(["nodh", "reindex", "nightly"]).unwrap();
        let Commands::Reindex(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.flow, "nightly");

        let cli = Cli::try_parse_from(["nodh", "diff", "nightly"]).unwrap();
        let Commands::Diff(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.flow, "nightly");

        let cli = Cli::try_parse_from(["nodh", "backup", "nightly"]).unwrap();
        let Commands::Backup(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.flow.as_deref(), Some("nightly"));
    }

    #[test]
    fn backup_auto_and_a_flow_name_together_are_a_usage_error() {
        let err = Cli::try_parse_from(["nodh", "backup", "nightly", "--auto"]).unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[test]
    fn backup_auto_and_delete_source_together_are_a_usage_error() {
        // Confirming (or skipping confirmation for) a destructive deletion across a
        // whole batch of flows in one unattended `--auto` run is a separate design
        // question, deferred rather than built here.
        let err = Cli::try_parse_from(["nodh", "backup", "--auto", "--delete-source", "trash"])
            .unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[test]
    fn backup_auto_alone_parses_with_no_flow_name() {
        let cli = Cli::try_parse_from(["nodh", "backup", "--auto"]).unwrap();
        let Commands::Backup(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert!(args.auto);
        assert!(args.flow.is_none());
    }

    #[test]
    fn bare_backup_with_neither_flow_nor_auto_still_parses() {
        // Rejecting "neither" is the command layer's job (NodhError::Validation) —
        // clap's derive has no declarative "at least one of" to lean on here.
        let cli = Cli::try_parse_from(["nodh", "backup"]).unwrap();
        let Commands::Backup(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert!(!args.auto);
        assert!(args.flow.is_none());
    }

    #[test]
    fn delete_source_is_off_unless_asked_for_by_name() {
        // Never inferable. It has to be typed, with a mode.
        let cli = Cli::try_parse_from(["nodh", "backup", "nightly"]).unwrap();
        let Commands::Backup(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert!(args.delete_source.is_none());

        let cli =
            Cli::try_parse_from(["nodh", "backup", "nightly", "--delete-source", "trash"]).unwrap();
        let Commands::Backup(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.delete_source, Some(DeleteMode::Trash));

        // And a bare `--delete-source` with no mode is a usage error, not a default.
        assert!(Cli::try_parse_from(["nodh", "backup", "nightly", "--delete-source"]).is_err());
    }

    #[test]
    fn delete_source_older_than_days_is_unset_until_asked_for_by_name() {
        let cli =
            Cli::try_parse_from(["nodh", "backup", "nightly", "--delete-source", "trash"]).unwrap();
        let Commands::Backup(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert!(args.older_than_days.is_none());

        let cli = Cli::try_parse_from([
            "nodh",
            "backup",
            "nightly",
            "--delete-source",
            "trash",
            "--older-than-days",
            "5",
        ])
        .unwrap();
        let Commands::Backup(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.older_than_days, Some(5));
    }

    #[test]
    fn delete_source_older_than_days_must_be_at_least_one() {
        assert!(
            Cli::try_parse_from([
                "nodh",
                "backup",
                "nightly",
                "--delete-source",
                "trash",
                "--older-than-days",
                "0",
            ])
            .is_err()
        );
    }

    #[test]
    fn the_safe_defaults_are_the_defaults() {
        let cli = Cli::try_parse_from(["nodh", "location", "ls"]).unwrap();
        assert!(!cli.global.dry_run);
        assert!(!cli.global.ignore_inode);
        assert!(
            cli.global.files_cache.is_none(),
            "unset until settings or the safe default resolve it"
        );
        assert_eq!(cli.global.verbose, 0);
        assert!(
            cli.global.writers.is_none(),
            "writer count is auto-tuned, not guessed"
        );
    }

    #[test]
    fn quiet_and_verbose_cannot_both_be_given() {
        let err = Cli::try_parse_from(["nodh", "-q", "-v", "location", "ls"]).unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[test]
    fn global_flags_are_accepted_after_a_nested_subcommand() {
        let cli =
            Cli::try_parse_from(["nodh", "location", "add", "/tmp/x", "--dry-run", "-vv"]).unwrap();
        assert!(cli.global.dry_run);
        assert_eq!(cli.global.verbose, 2);
    }

    #[test]
    fn writers_must_be_in_range() {
        assert!(Cli::try_parse_from(["nodh", "location", "ls", "--writers", "8"]).is_ok());
        assert!(Cli::try_parse_from(["nodh", "location", "ls", "--writers", "0"]).is_err());
        assert!(Cli::try_parse_from(["nodh", "location", "ls", "--writers", "999"]).is_err());
    }

    #[test]
    fn files_cache_accepts_only_known_keys() {
        let cli =
            Cli::try_parse_from(["nodh", "location", "ls", "--files-cache", "mtime,size"]).unwrap();
        assert_eq!(cli.global.files_cache, Some(FilesCache::MtimeSize));
        assert!(Cli::try_parse_from(["nodh", "location", "ls", "--files-cache", "magic"]).is_err());
    }

    #[test]
    fn prune_defaults_to_preview() {
        let cli = Cli::try_parse_from(["nodh", "prune", "nightly"]).unwrap();
        let Commands::Prune(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert!(!args.confirm, "the destructive path must be opt-in");
        assert!(
            args.older_than_days.is_none(),
            "unset until nodh settings or --older-than-days says otherwise"
        );
    }

    #[test]
    fn prune_older_than_days_must_be_at_least_one() {
        let cli =
            Cli::try_parse_from(["nodh", "prune", "nightly", "--older-than-days", "5"]).unwrap();
        let Commands::Prune(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.older_than_days, Some(5));

        assert!(
            Cli::try_parse_from(["nodh", "prune", "nightly", "--older-than-days", "0"]).is_err()
        );
    }

    #[test]
    fn settings_scope_requires_exactly_one_of_global_location_or_flow() {
        assert!(
            Cli::try_parse_from(["nodh", "settings", "set", "prune_days", "5"]).is_err(),
            "no scope at all must be refused"
        );
        assert!(
            Cli::try_parse_from([
                "nodh",
                "settings",
                "set",
                "--global",
                "--location",
                "hdd",
                "prune_days",
                "5"
            ])
            .is_err(),
            "two scopes at once must be refused"
        );

        let cli = Cli::try_parse_from(["nodh", "settings", "set", "--global", "prune_days", "5"])
            .unwrap();
        let Commands::Settings(SettingsCmd::Set(args)) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert!(args.scope.global);
        assert_eq!(args.key, "prune_days");
        assert_eq!(args.value, "5");
        assert_eq!(cli.command.name(), "settings set");
    }

    #[test]
    fn settings_scope_accepts_a_location_or_a_flow_name() {
        let cli =
            Cli::try_parse_from(["nodh", "settings", "get", "--location", "hdd", "prune_days"])
                .unwrap();
        let Commands::Settings(SettingsCmd::Get(args)) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.scope.location.as_deref(), Some("hdd"));
        assert!(args.scope.flow.is_none());

        let cli = Cli::try_parse_from([
            "nodh",
            "settings",
            "unset",
            "--flow",
            "nightly",
            "prune_days",
        ])
        .unwrap();
        let Commands::Settings(SettingsCmd::Unset(args)) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert_eq!(args.scope.flow.as_deref(), Some("nightly"));
    }

    #[test]
    fn restore_requires_an_explicit_target() {
        assert!(Cli::try_parse_from(["nodh", "restore", "nightly"]).is_err());
        assert!(Cli::try_parse_from(["nodh", "restore", "nightly", "--to", "/tmp/out"]).is_ok());
    }

    #[test]
    fn reindex_flags_default_off() {
        let cli = Cli::try_parse_from(["nodh", "reindex", "nightly"]).unwrap();
        let Commands::Reindex(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert!(
            !args.yes,
            "the confirmation prompt must be opt-out, not opt-in"
        );
        assert!(!args.allow_unreachable_source);

        let cli = Cli::try_parse_from([
            "nodh",
            "reindex",
            "nightly",
            "--yes",
            "--allow-unreachable-source",
        ])
        .unwrap();
        let Commands::Reindex(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert!(args.yes);
        assert!(args.allow_unreachable_source);
    }

    #[test]
    fn status_may_omit_the_flow() {
        // The one read command that is useful without an argument: "am I safe?" is a
        // question about every flow at once.
        let cli = Cli::try_parse_from(["nodh", "status"]).unwrap();
        let Commands::Status(args) = &cli.command else {
            panic!("wrong subcommand")
        };
        assert!(args.flow.is_none());
    }

    #[test]
    fn every_subcommand_parses_and_names_itself() {
        let cases: [(&[&str], &str); 15] = [
            (&["nodh", "location", "add", "/d"], "location add"),
            (&["nodh", "location", "ls"], "location ls"),
            (&["nodh", "location", "probe", "hdd"], "location probe"),
            (&["nodh", "location", "rm", "hdd"], "location rm"),
            (
                &["nodh", "flow", "add", "--from", "a", "--to", "b"],
                "flow add",
            ),
            (&["nodh", "flow", "ls"], "flow ls"),
            (&["nodh", "flow", "show", "nightly"], "flow show"),
            (&["nodh", "flow", "rm", "nightly"], "flow rm"),
            (&["nodh", "backup", "nightly"], "backup"),
            (&["nodh", "status"], "status"),
            (&["nodh", "verify", "nightly"], "verify"),
            (&["nodh", "restore", "nightly", "--to", "/o"], "restore"),
            (&["nodh", "reindex", "nightly"], "reindex"),
            (&["nodh", "devices"], "devices"),
            (&["nodh", "ls", "nightly"], "ls"),
        ];
        for (argv, want) in cases {
            let cli = Cli::try_parse_from(argv).unwrap_or_else(|e| panic!("{argv:?}: {e}"));
            assert_eq!(cli.command.name(), want);
        }
    }

    #[test]
    fn init_is_gone() {
        // Replaced by `location add` + `flow add`. Leaving it as a hidden alias would
        // mean two ways to express one thing, and `init` implies a destination-only
        // role the model no longer has.
        assert!(Cli::try_parse_from(["nodh", "init", "/Volumes/MyHDD"]).is_err());
    }
}
