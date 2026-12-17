//! S3 keys that `nodh` saves: given once, then used without any variable of a shell.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use common::fake_s3::{BUCKET, FakeS3};
use common::{Harness, code, stderr, stdout};
use std::fs;
use std::path::PathBuf;
use std::process::Output;

const SECRET: &str = "s3cr3t/with+signs==";

struct Fixture {
    h: Harness,
    s3: FakeS3,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        Self {
            h: Harness::new(tag),
            s3: FakeS3::start(),
        }
    }

    /// `location add` for a bucket called `name`, with `flags` that say where its keys are.
    fn add(&self, name: &str, flags: &[&str], input: &str) -> Output {
        let endpoint = self.s3.endpoint();
        let mut args = vec!["location", "add", name, "--kind", "s3", "--bucket", BUCKET];
        args.extend([
            "--endpoint",
            endpoint,
            "--region",
            "us-east-1",
            "--path-style",
        ]);
        args.extend(flags);
        self.h.run_with_stdin(&args, input.as_bytes())
    }

    fn add_with_keys(&self, name: &str) {
        let out = self.add(name, &["--keys-stdin"], &format!("AKIA1\n{SECRET}\n"));
        assert_eq!(code(&out), 0, "{}", stderr(&out));
    }

    fn key_file(&self) -> PathBuf {
        self.h.index_dir().join("nodh_credentials")
    }

    /// The text of the key file, empty when there is none.
    fn saved(&self) -> String {
        fs::read_to_string(self.key_file()).unwrap_or_default()
    }

    fn locations(&self) -> String {
        stdout(&self.h.run(&["location", "ls"]))
    }
}

#[test]
fn keys_given_once_are_used_by_a_later_backup_and_never_printed() {
    let fx = Fixture::new("keysadd");
    let docs = fx.h.add_location("docs", "docs");
    fs::write(docs.join("a.txt"), b"alpha").unwrap();

    let out = fx.add(
        "klim-packs",
        &["--keys-stdin"],
        &format!("AKIA1\n{SECRET}\n"),
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stdout(&out).contains("keys are saved"), "{}", stdout(&out));
    assert!(!stdout(&out).contains(SECRET) && !stderr(&out).contains(SECRET));
    assert!(fx.saved().contains("NODH_S3_KLIM_PACKS_ACCESS_KEY_ID"));

    assert_eq!(code(&fx.h.add_flow("docs", "klim-packs", "up")), 0);
    let out = fx.h.run(&["backup", "up"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
}

#[cfg(unix)]
#[test]
fn only_the_user_can_read_the_saved_keys() {
    use std::os::unix::fs::PermissionsExt as _;
    let fx = Fixture::new("keysmode");
    fx.add_with_keys("cloud");
    let mode = fs::metadata(fx.key_file()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn keys_that_the_bucket_refuses_are_not_saved() {
    let fx = Fixture::new("keysrefused");
    fx.s3.refuse_all(true);
    let out = fx.add("cloud", &["--keys-stdin"], "AKIA1\nwrong\n");
    assert_eq!(code(&out), 4, "{}", stderr(&out));
    assert_eq!(fx.saved(), "");
    assert!(!fx.locations().contains("cloud"));
}

#[test]
fn a_dry_run_tries_the_keys_and_saves_nothing() {
    let fx = Fixture::new("keysdry");
    let out = fx.add("cloud", &["--keys-stdin", "--dry-run"], "AKIA1\nsecret\n");
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(fx.saved(), "");
    assert!(!fx.locations().contains("cloud"));
}

#[test]
fn without_a_terminal_nodh_names_the_flag_and_does_not_wait() {
    let fx = Fixture::new("keysnotty");
    let out = fx.add("cloud", &[], "AKIA1\nsecret\n");
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("--keys-stdin"), "{}", stderr(&out));
    assert_eq!(fx.saved(), "");
}

#[test]
fn new_keys_replace_the_old_ones_only_when_the_bucket_accepts_them() {
    let fx = Fixture::new("keysreplace");
    fx.add_with_keys("cloud");
    let replace = ["location", "keys", "cloud", "--keys-stdin"];

    fx.s3.refuse_all(true);
    let out = fx.h.run_with_stdin(&replace, b"AKIA2\nnew-secret\n");
    assert_eq!(code(&out), 4, "{}", stderr(&out));
    assert!(fx.saved().contains(SECRET));

    fx.s3.refuse_all(false);
    let out = fx.h.run_with_stdin(&replace, b"AKIA2\nnew-secret\n");
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(fx.saved().contains("new-secret"));
    assert!(!fx.saved().contains(SECRET));
}

#[test]
fn locations_that_share_keys_are_named_and_the_last_one_takes_the_keys_with_it() {
    let fx = Fixture::new("keysshared");
    fx.add_with_keys("one");
    let out = fx.add("two", &["--keys-from", "one"], "");
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let out = fx.h.run_with_stdin(
        &["location", "keys", "two", "--keys-stdin"],
        b"AKIA2\nnew-secret\n",
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stderr(&out).contains("one, two"), "{}", stderr(&out));

    assert_eq!(code(&fx.h.run(&["location", "rm", "one"])), 0);
    assert!(fx.saved().contains("new-secret"));
    assert_eq!(code(&fx.h.run(&["location", "rm", "two"])), 0);
    assert_eq!(fx.saved(), "");
}

#[test]
fn a_renamed_location_keeps_its_keys_and_frees_only_its_name() {
    let fx = Fixture::new("keysrename");
    fx.add_with_keys("cloud");
    let rename = ["location", "edit", "cloud", "--name", "old"];
    assert_eq!(code(&fx.h.run(&rename)), 0);
    assert_eq!(code(&fx.h.run(&["location", "probe", "old"])), 0);

    let out = fx.add(
        "cloud-2",
        &["--name", "cloud", "--keys-stdin"],
        "AKIA2\nother\n",
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(fx.saved().contains(SECRET), "the first keys were replaced");
    assert!(fx.saved().contains("NODH_S3_CLOUD_2_SECRET_ACCESS_KEY"));
}

#[test]
fn replacing_keys_warns_when_the_environment_hides_them() {
    let fx = Fixture::new("keysenv");
    let env = [
        ("NODH_IT_ACCESS_KEY_ID", "id"),
        ("NODH_IT_SECRET_ACCESS_KEY", "secret"),
    ];
    fx.add_with_keys("cloud");
    fs::write(
        fx.key_file(),
        fx.saved().replace("NODH_S3_CLOUD", "NODH_IT"),
    )
    .unwrap();
    let out = fx.add("mine", &["--credential-env", "NODH_IT"], "");
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let keys = ["location", "keys", "mine", "--keys-stdin"];
    let out =
        fx.h.run_with_env_and_stdin(&env, &keys, b"AKIA2\nnew-secret\n");
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(stderr(&out).contains("NODH_IT_"), "{}", stderr(&out));
}

#[test]
fn a_folder_has_no_keys_to_replace() {
    let h = Harness::new("keyslocal");
    h.add_location("docs", "docs");
    let out = h.run_with_stdin(&["location", "keys", "docs", "--keys-stdin"], b"a\nb\n");
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("not an S3"), "{}", stderr(&out));
}

#[test]
fn an_endpoint_pasted_with_the_bucket_at_its_end_works() {
    let fx = Fixture::new("keysendpoint");
    let endpoint = format!("{}/{BUCKET}", fx.s3.endpoint());
    let out = fx.h.run_with_stdin(
        &[
            "location",
            "add",
            "cloud",
            "--kind",
            "s3",
            "--bucket",
            BUCKET,
            "--endpoint",
            &endpoint,
            "--path-style",
            "--keys-stdin",
        ],
        format!("AKIA1\n{SECRET}\n").as_bytes(),
    );
    assert_eq!(code(&out), 0, "{}", stderr(&out));
}
