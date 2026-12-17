//! Fixtures shared by the integration tests.
//!
//! Every test gets its own temp directories, its own catalog database, and its own
//! environment. Nothing here touches the developer's real `NODH_INDEX_DIR`, home
//! directory, or a real volume — and because the environment is passed per-command
//! rather than set on the process, the tests are safe to run in parallel.
//!
//! `dead_code` is allowed because this module is compiled separately into each
//! integration-test binary: a helper only `cli_flow.rs` uses looks unused from
//! `cli_location.rs`, and vice versa.
#![allow(dead_code)]

pub mod fake_s3;
pub mod mcp;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// A temp directory that removes itself when the test ends.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Creates a uniquely named temp directory.
    pub fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "nodh-it-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&path).ok();
        std::fs::create_dir_all(&path).expect("could not create temp dir");
        Self { path }
    }

    /// The directory itself.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A path inside it, creating it as a directory first.
    pub fn subdir(&self, rel: &str) -> PathBuf {
        let path = self.path.join(rel);
        std::fs::create_dir_all(&path).expect("could not create subdirectory");
        path
    }

    /// A path inside it, without creating anything.
    pub fn join(&self, rel: &str) -> PathBuf {
        self.path.join(rel)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.path).ok();
    }
}

/// An isolated `nodh` invocation: its own working area and its own catalog.
pub struct Harness {
    /// Scratch space the test registers locations from.
    pub work: TempDir,
    /// Where `nodh.sqlite` goes.
    pub index: TempDir,
}

impl Harness {
    /// Builds a harness for one test.
    pub fn new(tag: &str) -> Self {
        Self {
            work: TempDir::new(&format!("{tag}-work")),
            index: TempDir::new(&format!("{tag}-idx")),
        }
    }

    /// Runs the real `nodh` binary with this harness's environment.
    ///
    /// `CARGO_BIN_EXE_nodh` is set by cargo for integration tests, so this exercises the
    /// binary a user would run — argument parsing, exit code and all — not just the
    /// library behind it.
    pub fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nodh"))
            // `env_clear` would drop PATH and HOME, which `hostname` and the default
            // index dir need; removing just the NODH_* vars keeps the test isolated
            // from a developer's shell without breaking the process.
            .env_remove("NODH_LOG_LEVEL")
            .env_remove("NODH_FLOW")
            .env("NODH_INDEX_DIR", self.index.path())
            .args(args)
            .output()
            .expect("failed to run the nodh binary")
    }

    /// Runs the real `nodh` binary with extra environment variables, such as the credentials
    /// of an S3 location.
    pub fn run_with_env(&self, env: &[(&str, &str)], args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nodh"))
            .env_remove("NODH_LOG_LEVEL")
            .env_remove("NODH_FLOW")
            .env("NODH_INDEX_DIR", self.index.path())
            .envs(env.iter().copied())
            .args(args)
            .output()
            .expect("failed to run the nodh binary")
    }

    /// Creates a subdirectory and registers it as a location.
    pub fn add_location(&self, dir: &str, name: &str) -> PathBuf {
        let path = self.work.subdir(dir);
        let out = self.run(&[
            "location",
            "add",
            &path.display().to_string(),
            "--name",
            name,
        ]);
        assert_eq!(
            code(&out),
            0,
            "location add {name} failed:\n{}",
            stderr(&out)
        );
        path
    }

    /// Pairs two already-registered locations.
    pub fn add_flow(&self, from: &str, to: &str, name: &str) -> Output {
        self.run(&["flow", "add", "--from", from, "--to", to, "--name", name])
    }

    /// Runs the real `nodh` binary, feeding `input` on stdin.
    ///
    /// [`Harness::run`] inherits this test process's own stdin, which is fine for
    /// every command that never reads it — but `--delete-source`'s confirmation prompt
    /// does, and inheriting a test runner's stdin there is not the same thing as
    /// answering the prompt.
    pub fn run_with_stdin(&self, args: &[&str], input: &[u8]) -> Output {
        self.run_with_env_and_stdin(&[], args, input)
    }

    /// [`Harness::run_with_stdin`] with extra environment variables.
    pub fn run_with_env_and_stdin(
        &self,
        env: &[(&str, &str)],
        args: &[&str],
        input: &[u8],
    ) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nodh"))
            .env_remove("NODH_LOG_LEVEL")
            .env_remove("NODH_FLOW")
            .env("NODH_INDEX_DIR", self.index.path())
            .envs(env.iter().copied())
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("failed to spawn the nodh binary");
        child
            .stdin
            .take()
            .expect("child stdin was not piped")
            .write_all(input)
            .expect("failed to write to child stdin");
        child.wait_with_output().expect("child process failed")
    }

    /// Runs the real `nodh` binary with `NODH_VOLUMES_DIR` pointed at `volumes_dir` instead
    /// of the real `/Volumes` — for `nodh devices`/`nodh backup --auto`, which otherwise
    /// scan a hardcoded OS path this harness must never touch.
    pub fn run_with_volumes(&self, volumes_dir: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nodh"))
            .env_remove("NODH_LOG_LEVEL")
            .env_remove("NODH_FLOW")
            .env("NODH_INDEX_DIR", self.index.path())
            .env("NODH_VOLUMES_DIR", volumes_dir)
            .args(args)
            .output()
            .expect("failed to run the nodh binary")
    }

    /// Backs up, verifies, then removes the source files of `flow` with
    /// `--delete-source`. Every file written to the source before this call ends as a
    /// `DeletedFromSource` row with a fresh `state_changed_at`.
    pub fn seed_gone(&self, flow: &str) {
        assert_eq!(code(&self.run(&["backup", flow])), 0);
        assert_eq!(code(&self.run(&["verify", flow])), 0);
        // `--delete-source` requires a `delete_source_days` cutoff of its own; backdate
        // the just-verified rows so a 1-day cutoff (the minimum the flag accepts) is
        // satisfied immediately, purely to get this fixture into a `gone` state.
        self.catalog()
            .execute(
                "UPDATE files SET state_changed_at = '2000-01-01T00:00:00Z' WHERE state = 3",
                [],
            )
            .unwrap();
        let out = self.run(&[
            "backup",
            flow,
            "--delete-source",
            "permanent",
            "--older-than-days",
            "1",
            "--yes",
        ]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
    }

    /// Rewrites every `DeletedFromSource` row's `state_changed_at` to `age_days` in
    /// the past — direct catalog access, since there is no CLI or clock-injection
    /// path to backdate it otherwise.
    pub fn backdate_gone(&self, age_days: i64) {
        let then = nodh_core::time::format_rfc3339(
            nodh_core::time::now_secs().saturating_sub(u64::try_from(age_days).unwrap() * 86_400),
        );
        self.catalog()
            .execute(
                "UPDATE files SET state_changed_at = ?1 WHERE state = 5",
                [then],
            )
            .unwrap();
    }

    /// The folder that holds this harness's catalog.
    pub fn index_dir(&self) -> &Path {
        self.index.path()
    }

    /// Opens this harness's catalog directly, for fixtures no command can build.
    pub fn catalog(&self) -> nodh_index::Connection {
        nodh_index::connection::open(&self.index.path().join("nodh.sqlite")).unwrap()
    }

    /// Reads a destination's `.nodh/location.json` as JSON.
    pub fn manifest(dest: &Path) -> serde_json::Value {
        let text = std::fs::read_to_string(dest.join(".nodh/location.json"))
            .expect("location.json not written");
        serde_json::from_str(&text).expect("location.json is not valid JSON")
    }
}

/// The captured stdout of a command, as a string.
pub fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The captured stderr of a command, as a string.
pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// `path` written with the platform separator, as the CLI and MCP show paths.
pub fn native(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

/// The process exit code, or `-1` if it was killed by a signal.
pub fn code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}
