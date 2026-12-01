<div align="center">

<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/nodh-logo-on-dark.svg">
    <img alt="nodh" src="assets/brand/nodh-logo.svg" height="72">
  </picture>
</h1>

**Backups you can open in Finder.**

nodh mirrors your folders onto a drive or a bucket as plain, browsable files, keeps
permissions, timestamps, extended attributes and ACLs, and checks every copy against
the original. Use the command line, or the desktop app that sits on top of the same
engine.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform: macOS](https://img.shields.io/badge/platform-macOS-lightgrey?logo=apple)](#requirements)
[![Rust 1.85+](https://img.shields.io/badge/Rust-1.85%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![Desktop: Tauri v2](https://img.shields.io/badge/desktop-Tauri%20v2-24c8db?logo=tauri)](apps/desktop)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dashboard-dark.png">
  <img alt="The nodh desktop app: the Dashboard lists three Flows, one needs attention" src="docs/screenshots/dashboard-light.png" width="860">
</picture>

</div>

---

## Contents

- [What is nodh?](#what-is-nodh)
- [Why this and not restic / kopia / borg](#why-this-and-not-restic--kopia--borg)
- [Who is this for?](#who-is-this-for)
- [Quick Start](#quick-start)
- [The desktop app](#the-desktop-app)
- [Performance](#performance)
- [The command line](#the-command-line)
- [Status](#status)
- [Requirements](#requirements)
- [Roadmap](#roadmap)
- [Contributing](#contributing)
- [License](#license)

## What is nodh?

A backup tool for macOS. It mirrors one place onto another as **plain, browsable
files**, with their permissions, timestamps, extended attributes and ACLs intact, and
tracks what it has copied so re-runs are incremental.

A **location** is any place nodh can read or write: a folder, a whole drive, or an
S3-compatible bucket. A **flow** pairs two locations and sets the direction. That is
the whole model. Everything else is addressed by a flow name.

## Why this and not restic / kopia / borg

Those tools are mature, and they all store your files as an opaque pile of hashed
blobs that only the tool can read. nodh writes a mirror tree instead, so the best restore
UI is Finder. Your files are at `<drive>/data/`, with their metadata intact.

The trade is real: a mirror cannot pack small files together, so a first copy of many
tiny files is slower than kopia's. The [Performance](#performance) numbers show by how
much. In exchange, the backup stays readable without nodh.

## Who is this for?

- **People who back up to an external drive** and want to open it on any Mac, years
  from now, without installing anything.
- **Photographers, editors and archivists** whose files carry metadata that `cp` and
  most sync tools drop: tags, ACLs, extended attributes, creation dates.
- **Anyone short on laptop space** who wants to move old files to a drive, but only
  after nodh has re-read the copy and confirmed it matches.
- **Scripters.** Every read command speaks JSON, every run can emit a JSON event
  stream, and every failure has its own exit code.

It is not for you if you need deduplication across machines, client-side encryption,
or Windows and Linux support. restic, kopia and borg do those well.

## Quick Start

**Command line:**

```bash
git clone git@github.com:uttam-gelot/nodh.git && cd nodh
cargo build --release
./target/release/nodh location add ~/Documents --name docs
./target/release/nodh location add /Volumes/MyHDD --name hdd
./target/release/nodh flow add --from docs --to hdd --name nightly
./target/release/nodh backup nightly
```

**Desktop app** (needs [Bun](https://bun.sh) and the
[Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/)):

```bash
cd apps/desktop
bun install
bun run tauri:dev      # or: bun run tauri:build for a .app bundle
```

The CLI and the app share one catalog, so a Flow made in one shows up in the other.

> **Note:** nodh never deletes anything from a destination unless you run
> `nodh prune --confirm`. It removes a *source* file only after it has verified the copy.

## The desktop app

On first launch, the Dashboard shows a five-step setup guide: create the catalog, add
a source folder, add a destination, connect them with a Flow, run the first backup.
Each step opens the screen it needs, then brings you back.

<table>
  <tr>
    <td width="50%"><img alt="First-run setup guide with five steps" src="docs/screenshots/setup-guide.png"></td>
    <td width="50%"><img alt="A Flow's detail page with source, destination and latest backup" src="docs/screenshots/flow-detail.png"></td>
  </tr>
  <tr>
    <td><b>Setup guide.</b> Each step reads live state, so it always shows the next thing to do.</td>
    <td><b>Flow detail.</b> Source, destination and the last run. Back up or restore from here.</td>
  </tr>
  <tr>
    <td><img alt="Check Changes tab listing new and changed files before a backup" src="docs/screenshots/check-changes.png"></td>
    <td><img alt="Browse screen showing backed-up files with tags and verify status" src="docs/screenshots/browse.png"></td>
  </tr>
  <tr>
    <td><b>Check Changes.</b> See what the next backup will copy before it runs.</td>
    <td><b>Browse.</b> Search everything nodh tracks, with tags, notes and verify status.</td>
  </tr>
</table>

| Screen | What you do there |
|---|---|
| **Dashboard** | See every Flow's state and act on what needs attention first. |
| **Flows** | Back up, verify, restore, check changes, and set retention and verify schedules. |
| **Locations** | Add, probe and forget places. Back up automatically when a known drive is plugged in. |
| **Browse** | Search everything nodh tracks across all Flows, with tags and notes. |
| **Settings** | Theme, backup defaults, retention, and S3 credential prefixes. |

The app does not run the scheduled full verify on its own yet, and it is not signed or
notarized. Build it locally with `bun run tauri:build`.

## Performance

50,000 small files (1 to 16 KiB, about 435 MB of random data), copied on the internal
SSD of an Apple M4 Pro with macOS 27.2.1. Wall-clock seconds, lower is better. Median of
3 runs, except "1% changed", which ran once.

| Tool | First copy | No change | 1% changed | Output |
|---|---:|---:|---:|---|
| **`nodh`** | **11.66** | **1.20** | **1.66** | mirror tree, hashed and indexed |
| `rsync -aX` 3.5.2 | 13.64 | 2.11 | 2.14 | mirror tree, no fsync |
| `rclone sync` 1.76 | 12.54 | 0.37 | 0.34 | mirror tree, no fsync |
| `cp -Rp` | 13.75 | — | — | mirror tree, one-shot |
| `restic` 0.19 | 5.24 | 2.11 | 2.23 | packed repository |
| `kopia` 0.23 | 1.67 | 0.20 | 0.24 | packed repository |

Of the tools that write a mirror tree, nodh is the fastest on a first copy. On a re-run with
nothing changed, it is about 1.8× faster than rsync. kopia and restic are faster on a first
copy because they pack small files into a few large ones, and their output is not readable
without the tool.

The raw results are in [docs/benchmarks/](docs/benchmarks/).

## The command line

```bash
nodh location add <path> [--name N]       # register a place, report what it can store
nodh flow add --from <loc> --to <loc>     # pair two places
nodh backup <flow>                        # copy what changed
nodh backup --auto                        # back up every flow whose drive is plugged in
nodh diff <flow>                          # what the next run would do
nodh status                               # last run, what is left, whether it is stale
nodh verify <flow>                        # re-read the destination and check every hash
nodh restore <flow> --to <dir>            # copy a flow's files back
nodh prune <flow> --confirm               # remove copies gone from the source
nodh find [QUERY]                         # search everything nodh tracks
```

A second run over an unchanged tree copies nothing:

```
$ nodh backup nightly
nightly: 1204 files (4.1 GB), 96 directories, 3 links.
  0 unchanged, 0 metadata only, 0 no longer at the source.

$ nodh backup nightly
nightly: 0 files (0 B), 0 directories, 0 links.
  1303 unchanged, 0 metadata only, 0 no longer at the source.
```

`nodh --help` and `nodh <command> --help` list every command and flag.

## Status

Every command works, and the desktop app runs on the same engine. nodh copies, stops
when you tell it to, and picks a large file up mid-transfer after the drive is pulled
out. It can re-read a copy to confirm it, remove a verified file from the source,
restore a flow's files to any directory, and rebuild a flow's catalog from the
destination drive.

`nodh backup --verify` is the one flag that still parses without doing anything. It exits
with code 7. The [Roadmap](#roadmap) lists what comes next.

## Requirements

- macOS (the metadata handling is APFS/HFS+/exFAT-specific)
- Rust 1.85 or newer. `rustup` will do.
- For the desktop app: [Bun](https://bun.sh) and the
  [Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/)

Every environment variable is optional. See `.env.example`.

The desktop app has its own README in [apps/desktop](apps/desktop).

## Roadmap

- [x] Incremental mirror backups with full macOS metadata
- [x] Resume after a pulled drive, crash journal, clean Ctrl-C
- [x] Verify, restore, reindex, gated delete-from-source
- [x] Prune, layered settings, search, tags and notes
- [x] S3-compatible locations
- [x] Desktop app with guided first-run setup
- [ ] `nodh backup --verify` (verify each file as part of the run)
- [ ] The desktop app runs the scheduled full verify on its own
- [ ] Signed and notarized desktop builds

## Contributing

Issues and pull requests are welcome.

1. Fork the repo and create a type-prefixed branch (`feature/…`, `fix/…`, `chore/…`).
2. Write commits in [Conventional Commits](https://www.conventionalcommits.org/) form,
   one logical change per commit.
3. Run the checks for what you touched:
   - Rust: `cargo fmt`, `cargo clippy --all-targets`, `cargo test`
   - Desktop: `bun run typecheck`, `bun run lint`, `bun run format:check`, `bun run test`
4. Open a pull request that says what changed and why.

`lefthook` runs a secret scan, the tests, the linter and a format check before each
push.

## License

[MIT](LICENSE)
