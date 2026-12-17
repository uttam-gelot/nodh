# Contributing

Issues and pull requests are welcome. For a problem that can lose data, read
[SECURITY.md](SECURITY.md) first and do not open a public issue.

## Set up

You need macOS, Rust 1.88 or newer, and for the desktop app
[Bun](https://bun.sh) and the [Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/).

```bash
cargo build --workspace
brew install lefthook gitleaks && lefthook install
```

Before each push, `lefthook` runs a secret scan, the tests, clippy and a format check.
If it blocks the push, fix the failure and push again.

## Make a change

1. Make a branch with a type prefix (`feature/…`, `fix/…`, `chore/…`).
2. Write commits in [Conventional Commits](https://www.conventionalcommits.org/) form,
   with one logical change in each commit.
3. Add tests. Unit tests go next to the code. CLI tests go in `crates/nodh-cli/tests/`
   and run the built `nodh` binary. Each test uses its own temporary directory and
   never your real catalog or a real drive.
4. Open a pull request. Say what changed and why.

## Rules for code that touches data

- No `unwrap`, `expect` or `panic` (clippy denies them). A panic in the middle of a run
  can leave a damaged backup.
- All SQL stays in `crates/nodh-index`.
- OS-specific code and `unsafe` stay in `crates/nodh-os`, behind the `Platform` trait.
  `scripts/check-os-isolation.sh` checks this at pre-push.
- A change to copy, verify, restore or delete needs a test that shows the source and
  the destination stay correct.

## Test with an S3 server

`cargo test` covers S3 with a small server written for nodh, which needs nothing
installed. CI also runs nodh against
[AWS Emulator](https://docs.aws.amazon.com/emulator/), which checks signatures and
conditional writes. To do the same run, you need Docker, the AWS CLI and Python 3, and no
AWS account:

```bash
cargo build -p nodh
scripts/ci/s3-emulator.sh target/debug/nodh
```

The first run downloads about 220 MB. To use another S3 server, give its address and keys
to `scripts/ci/s3-smoke.sh`.

## Test with an exFAT drive

exFAT keeps almost no metadata, so it finds bugs. A disk image is enough:

```bash
hdiutil create -size 200m -fs exFAT -volname NODHTEST /tmp/nodh-exfat.dmg
hdiutil attach /tmp/nodh-exfat.dmg
# ... add a location on /Volumes/NODHTEST, make a flow, back up twice ...
hdiutil detach /Volumes/NODHTEST && rm /tmp/nodh-exfat.dmg
```
