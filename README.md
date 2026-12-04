<div align="center">

<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/nodh-logo-on-dark.svg">
    <img alt="nodh" src="assets/brand/nodh-logo.svg" height="72">
  </picture>
</h1>

**Know what's backed up, and where.**

nodh copies your folders to a drive or a bucket as plain files, and reads each copy back
to check it against the original. Open the backup on any computer, tablet or phone that
reads the drive, with or without nodh. nodh remembers which drive holds each file, so a
search finds it even with the drive unplugged. It keeps permissions, timestamps,
extended attributes and ACLs. Use the desktop app, the command line, or ask your AI tool.
All three use the same engine.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform: macOS | Linux | Windows](https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-lightgrey)](#requirements)
[![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![Desktop: Tauri v2](https://img.shields.io/badge/desktop-Tauri%20v2-24c8db?logo=tauri)](apps/desktop)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dashboard-dark.png">
  <img alt="The nodh desktop app: the Dashboard lists three Flows, one needs attention" src="docs/screenshots/dashboard-light.png" width="860">
</picture>

</div>

---

## Contents

- [What is nodh?](#what-is-nodh)
- [Why plain files](#why-plain-files)
- [Who is this for?](#who-is-this-for)
- [Quick Start](#quick-start)
- [The desktop app](#the-desktop-app)
- [Feature comparison](#feature-comparison)
- [The command line](#the-command-line)
- [Use with AI tools](#use-with-ai-tools)
- [Status](#status)
- [Requirements](#requirements)
- [Roadmap](#roadmap)
- [Contributing](#contributing)
- [License](#license)

## What is nodh?

nodh is a backup tool for macOS, Linux and Windows. It makes a mirror of one place in a different place.
The mirror holds **plain files** with their permissions, timestamps, extended attributes
and ACLs. nodh records what it copied, so the next run copies only what changed.

A **location** is a place that nodh can read or write: a folder, a full drive, or an
S3-compatible bucket. A **flow** connects two locations and sets the direction of the
copy. Each command identifies a flow by its name.

## Why plain files

Many backup tools store your files as hashed blocks in a repository, and only the tool
can read it. nodh writes a mirror tree. Your files are in `<drive>/data/`, with their
metadata, and the restore is to open the folder.

- **On a Mac:** open the drive in Finder.
- **On a Windows PC, Linux, an iPad or a phone:** format the drive as exFAT, and any
  device that reads exFAT can open the backup. nodh keeps what exFAT cannot store (such
  as ACLs) in a sidecar, so a restore to the original system puts it back.
- **In an S3 bucket:** open it with the provider's web console or any S3 client.

A mirror has a cost. It cannot pack small files together, so the first copy of many
small files is slower than with a repository format. The
[Feature comparison](#feature-comparison) shows the difference and the reasons. In
exchange, you can read the backup without nodh.

## Who is this for?

- **People who back up to an external drive** and want to open it on any device, years
  from now, with no other software.
- **Photographers, editors and archivists** whose files have metadata that `cp` and
  most sync tools do not keep: tags, ACLs, extended attributes and creation dates.
- **People with little free space on a laptop** who want to move old files to a drive.
  nodh removes an original only after it reads the copy again and finds a match.
- **People who use AI tools.** Ask Claude, Cursor or another MCP client what is backed
  up, find a file, or run a backup. Nothing is removed unless you allow it.
- **Script authors.** Each read command can write JSON. Each run can write a stream of
  JSON events. Each type of failure has its own exit code.

nodh is not the correct tool if you need encryption, earlier versions of a file, or
deduplication across machines. nodh is also not protection against ransomware: a
mirror has no history, so the next backup copies encrypted files over the good ones.
Keep a second backup with history next to nodh.

## Quick Start

This is an early release. Expect some issues, and please
[report them](https://github.com/uttam-gelot/nodh/issues).

**Install the command-line tool.** On macOS or Linux:

```bash
curl -fsSL https://github.com/uttam-gelot/nodh/releases/latest/download/install.sh | sh
```

The script puts `nodh` in `~/.local/bin` and checks the download against the
release's `SHA256SUMS`. Add `-s -- --app` after `sh` to install the desktop app on a
Mac as well. On Windows, in PowerShell:

```powershell
irm https://github.com/uttam-gelot/nodh/releases/latest/download/install.ps1 | iex
```

**Back up a folder:**

```bash
nodh location add ~/Documents --name docs
nodh location add /Volumes/MyHDD --name hdd
nodh flow add --from docs --to hdd --name nightly
nodh backup nightly
```

**Desktop app.** Download it from the
[latest release](https://github.com/uttam-gelot/nodh/releases/latest):

| System | File |
|---|---|
| macOS (Apple silicon and Intel) | `Nodh-universal.dmg` |
| Linux | `Nodh-linux-<arch>.AppImage` or `Nodh-linux-<arch>.deb` |
| Windows x64 | `Nodh-windows-x86_64-setup.exe` |

The app is not signed with a paid certificate yet, so your system asks before it
opens it the first time:

- **macOS:** drag Nodh to Applications and open it. When macOS blocks it, go to
  **System Settings › Privacy & Security** and click **Open Anyway**. Or run
  `xattr -dr com.apple.quarantine /Applications/Nodh.app`. The `install.sh --app`
  line above needs neither step.
- **Windows:** when SmartScreen shows "Windows protected your PC", click
  **More info**, then **Run anyway**.

**Build from source** (needs Rust 1.88 or newer; the app also needs
[Bun](https://bun.sh) and the
[Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/)):

```bash
git clone https://github.com/uttam-gelot/nodh.git && cd nodh
cargo build --release -p nodh      # the CLI is target/release/nodh
cd apps/desktop && bun install && bun run tauri:build
```

The CLI and the app use the same catalog. A flow that you make in one also appears in
the other.

> **Note:** nodh does not delete files from a destination unless you run
> `nodh prune --confirm`. It removes a *source* file only after it verifies the copy.

## The desktop app

When you start the app for the first time, the Dashboard shows a setup guide with five
steps:

1. Make the catalog.
2. Add a source folder.
3. Add a destination.
4. Connect the two with a flow.
5. Run the first backup.

Each step opens the screen that it needs. When the step is complete, the app returns
you to the guide.

<table>
  <tr>
    <td width="50%"><img alt="First-run setup guide with five steps" src="docs/screenshots/setup-guide.png"></td>
    <td width="50%"><img alt="A Flow's detail page with source, destination and latest backup" src="docs/screenshots/flow-detail.png"></td>
  </tr>
  <tr>
    <td><b>Setup guide.</b> Each step reads the current state, so the guide always shows the next step.</td>
    <td><b>Flow detail.</b> The source, the destination and the last run. Back up or restore from here.</td>
  </tr>
  <tr>
    <td><img alt="Check Changes tab listing new and changed files before a backup" src="docs/screenshots/check-changes.png"></td>
    <td><img alt="Browse screen showing backed-up files with tags and verify status" src="docs/screenshots/browse.png"></td>
  </tr>
  <tr>
    <td><b>Check Changes.</b> See what the next backup will copy before it starts.</td>
    <td><b>Browse.</b> Search all files that nodh tracks, with tags, notes and verify status.</td>
  </tr>
</table>

| Screen | What you do there |
|---|---|
| **Dashboard** | See the state of each flow. Act first on the flows that need attention. |
| **Flows** | Back up, verify, restore and check changes. Set the backup, retention and verify schedules. |
| **Locations** | Add, probe and forget locations. When you connect a known drive, back up its flows with one click. |
| **Browse** | Search all files that nodh tracks in all flows, with tags and notes on files and folders. Double-click a file to open it. |
| **Settings** | Theme, scheduled backups on or off, backup defaults, retention, files to skip in every backup, S3 credential prefixes, the command-line tool and AI tool setup. A location or a flow can change each default. |

The app does not run the scheduled full verify by itself yet.

## Feature comparison

### Features

| | nodh | rsync | rclone | restic | kopia |
|---|---|---|---|---|---|
| Backup is plain files that you can open in a file manager | Yes | Yes | Yes, if not encrypted | No | No |
| Encryption | No ([planned](#roadmap)) | No | Yes | Yes | Yes |
| Earlier versions of a file | No ([planned](#roadmap)) | Partial | Partial | Yes | Yes |
| Deduplication and compression | Partial, same file only | No | Partial, compression only (experimental) | Yes | Yes |
| Hash of each file stored in a catalog | Yes | No | Partial, `hasher` backend (experimental) | Yes | Yes |
| Read the destination again to check each hash | Yes | Partial, `--checksum` | Yes | Yes | Yes |
| Remove source files only after a verified copy | Yes | Partial | Partial | No | No |
| Tags and notes on each file | Yes | No | No | No | No |
| Search files by name, tag or note | Yes | No | No | Partial, by name | No |
| Offer a backup when you connect a known drive | Yes, one click | No | No | No | No |
| S3-compatible destination | Yes | No | Yes | Yes | Yes |
| Desktop app | Yes | No | Partial, web GUI | No | Yes |
| MCP server for AI tools | [Yes](#use-with-ai-tools) | No | Partial, third-party | Partial, third-party | No |
| Platforms | macOS, Linux, Windows | macOS, Linux, BSD. Windows through WSL or Cygwin | macOS, Linux, Windows, BSD | macOS, Linux, Windows, BSD | macOS, Linux, Windows |

The nodh column comes from the code in this repository. The other columns come from
the documentation of each tool, checked in December 2026. If a cell is wrong, please
open an issue.

### Speed

The test copied 50,000 small files (1 to 16 KiB, about 435 MB of random data) on the
internal SSD of an Apple M4 Pro with macOS 27.2.1. The tables show wall-clock seconds,
so lower is better. Each value is the median of 3 runs, except "1% changed", which ran
one time.

nodh has two durability modes (see [Durability](#durability) below). The first table
uses fast mode, the mode that compares fairly with rsync and rclone: none of these
tools waits for the drive after each file.

| Tool | First copy | No change | 1% changed | Output |
|---|---:|---:|---:|---|
| **`nodh --durability fast`** | **8.23** | **1.16** | **1.69** | mirror tree, hashed and indexed |
| `rsync -aX` 3.5.2 | 13.55 | 2.10 | 2.19 | mirror tree |
| `rclone sync` 1.76 | 12.74 | 0.35 | 0.35 | mirror tree |

- **First copy.** nodh is about 39% faster than rsync and 35% faster than rclone. It
  also does the most work, because it hashes each file and writes the catalog.
- **No change.** nodh is about 1.8× faster than rsync. nodh compares each file with its
  catalog and does not read the destination. rclone is faster than nodh, because it
  compares only size and modification time.

The second table compares the tools that wait for the drive after each file. Safe
mode is the nodh default.

| Tool | First copy | No change | 1% changed |
|---|---:|---:|---:|
| **`nodh`** (safe, the default) | **13.92** | **1.16** | **1.52** |
| `rsync -aX --fsync` 3.5.2 | 13.97 | 2.08 | not run |

On macOS, `rsync --fsync` calls `fsync`, which does not empty the drive's own cache.
nodh asks for a write barrier on each file and empties the drive's cache once per
batch, so it does more work for the same time.

The tables compare sync tools only. `cp` is not in them: it copies once and keeps no
state, so it does less work than any of them. restic and kopia are not in them either:
they write a packed repository, not a copy of the files.

#### Durability

The `durability` setting is `safe` or `fast`. Set it for all flows, for one drive, or
for one flow, with `nodh settings set` or in the desktop app. `--durability` sets it
for one run.

- **safe** (the default): each file waits until it is on the drive, then gets its
  final name.
- **fast**: files do not wait one by one. Before the catalog records a batch, nodh
  writes the whole drive. A power cut or an unplugged drive during a backup can leave
  files at the destination that look complete but are empty or cut short. The catalog
  never lists them, so the next backup copies them again, and `nodh verify` reports
  them. Fast mode is not available on Windows, which cannot write a whole drive at
  once without administrator rights. There nodh uses safe mode and says so.

**How we tested:**

- `scripts/bench/gen.py` makes the source tree from a fixed seed. The content is
  random, so no tool can compress or deduplicate it.
- `scripts/bench/run.sh` runs each tool. Each tool runs with an empty scratch `HOME`,
  so no tool starts with a cache from an earlier run.
- nodh runs with `--no-clone`. Without this flag, nodh makes APFS clones on one volume
  and copies no bytes. `run.sh` names the two nodh modes `nodh` (fast) and `nodhs`
  (safe), and `rsync --fsync` `rsyncf`.
- The results come from one machine, with source and destination on one SSD. A USB
  drive gives different numbers.
- For Linux and Windows, the manual **Bench** workflow in GitHub Actions runs the same
  script. It runs every tool in one VM, so compare tools within one run only.

The raw results, with CPU time and peak memory for each run, are in
[docs/benchmarks/](docs/benchmarks/).

## The command line

```bash
nodh location add <path> [--name N]       # register a place, report what it can store
nodh flow add --from <loc> --to <loc>     # pair two places
nodh backup <flow>                        # copy what changed
nodh backup --auto                        # back up every flow whose drive is plugged in
nodh settings set backup_schedule daily:21 --flow <flow>  # back up a flow each day at 21:00
nodh schedule show                        # each flow's schedule and when it runs next
nodh schedule run-due                     # back up each flow that is due now
nodh schedule install                     # run schedule run-due every hour (macOS, Linux)
nodh schedule uninstall                   # stop the hourly job; schedules are kept
nodh diff <flow>                          # what the next run would do
nodh status                               # last run, what is left, whether it is stale
nodh verify <flow>                        # re-read the destination and check every hash
nodh restore <flow> --to <dir>            # copy a flow's files back
nodh prune <flow> --confirm               # remove copies gone from the source
nodh find [QUERY]                         # search every flow, and see which drive has it
nodh settings set --global durability fast  # skip the wait per file, see Speed
nodh mcp [--allow-destructive]            # serve MCP to an AI tool over stdio
```

A second run over a tree with no changes copies nothing:

```
$ nodh backup nightly
nightly: 1204 files (4.1 GB), 96 directories, 3 links.
  0 unchanged, 0 metadata only, 0 no longer at the source.

$ nodh backup nightly
nightly: 0 files (0 B), 0 directories, 0 links.
  1303 unchanged, 0 metadata only, 0 no longer at the source.
```

`nodh --help` and `nodh <command> --help` show all commands and flags.

## Use with AI tools

`nodh mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server. With it,
an AI tool such as Claude Code, Claude Desktop or Cursor can read your backup status,
search the files nodh tracks, and run a backup for you.

The AI tool starts `nodh mcp` as a child process and talks to it over stdin and stdout.
The server opens no network port. It uses the same catalog as the `nodh` command.

The `nodh` binary must be on your `PATH`, or you must give its full path below. If you
installed only the desktop app, open **Settings › Advanced › Command-line tool** and click
**Install**. On macOS and with the Linux `.deb` package, the app links its own copy of
`nodh` at `~/.local/bin/nodh`. Add `~/.local/bin` to your `PATH` if your shell does not
find `nodh`. On Windows, the app adds its own folder to your user `PATH`. Open a new
terminal after you install. The Linux AppImage cannot do this, so use `install.sh`.

The desktop app can write this setup for you. Open **Settings › Advanced › AI assistants**
and click **Copy setup** next to your AI tool. The copied text uses the full path of
`nodh`, so it works in apps that do not read your shell's `PATH`.

**Claude Code:**

```bash
claude mcp add nodh -- nodh mcp
```

**Claude Desktop:** add this to `claude_desktop_config.json`, then restart the app.
The file is in `~/Library/Application Support/Claude/` on macOS and in
`%APPDATA%\Claude\` on Windows.

```json
{
  "mcpServers": {
    "nodh": { "command": "nodh", "args": ["mcp"] }
  }
}
```

**Cursor:** add the same `mcpServers` entry to `~/.cursor/mcp.json`.

### Tools

| Tool | What it does |
|---|---|
| `status` | Last run of each flow, and whether the flow is stale |
| `list_flows`, `list_locations`, `devices` | The flows, the locations, and the mounted drives |
| `ls`, `find` | List or search the files nodh tracks |
| `diff` | What the next backup would copy. Copies nothing. |
| `prune_plan`, `restore_plan` | Preview a prune or a restore. Changes nothing. |
| `list_tags`, `show_note` | Read the tags and the note on a file |
| `backup` | Copy what changed. Sends progress, and you can cancel it. |
| `verify` | Read the destination again and check each hash |
| `add_tag`, `remove_tag`, `set_note`, `remove_note` | Change tags and notes in the catalog |

`backup` never removes a source file. Lists have a limit and say when they are cut
short, so a large flow does not fill the context of the model.

### Tools that remove or overwrite files

`prune` and `restore` are off by default. To turn them on, start the server with a
flag:

```bash
claude mcp add nodh -- nodh mcp --allow-destructive
```

These two tools do not take a flow or options. They take a `plan_id` from `prune_plan`
or `restore_plan`, and run exactly the plan that the preview showed. The server tells
the model to show you the plan and get your approval first. A `plan_id` works once and
expires after 10 minutes.

## Status

All commands work, and the desktop app uses the same engine. nodh can:

- Copy files, and stop when you tell it to.
- Continue a large file from where it stopped after you disconnect the drive.
- Read a copy again to verify it.
- Remove a verified file from the source.
- Restore the files of a flow to any directory.
- Rebuild the catalog of a flow from the destination drive.

To check the copies right after a backup, run `nodh verify <flow>`. The
[Roadmap](#roadmap) shows the next work.

## Requirements

- macOS, Linux (x86_64 or ARM64) or Windows (x64).
  - On macOS, nodh makes APFS clones. It keeps the catalog in
    `~/Library/Application Support/nodh`.
  - On Linux, nodh makes reflink clones on Btrfs and XFS and copies on other
    filesystems. It keeps the catalog in `$XDG_DATA_HOME/nodh` (default
    `~/.local/share/nodh`) and finds drives under `/media`, `/run/media` and `/mnt`.
  - On Windows, nodh keeps the catalog in `%LOCALAPPDATA%\nodh`. To back up
    symlinks, turn on Developer Mode or run as administrator. nodh skips OneDrive
    files that are online-only and not on the disk.
- To build from source: Rust 1.88 or newer. For the desktop app, also
  [Bun](https://bun.sh) and the
  [Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/).

### What each system keeps

nodh records all of this metadata in its catalog. A restore puts back what the target
system and filesystem can hold, and warns about the rest. The catalog keeps the rest,
so a later restore to a system that can hold it puts it back.

| Metadata | macOS | Linux | Windows |
|---|---|---|---|
| Modification time | Yes | Yes | Yes |
| Creation time | Yes | No, Linux cannot set it | Yes |
| Permissions | Yes | Yes | Read-only flag only |
| Owner and group | As root only | As root only | No |
| Extended attributes | Yes | Yes, with POSIX ACLs | No |
| macOS ACLs | Yes | No | No |
| BSD file flags | Yes | No | No |
| Windows attributes | No | No | Yes |
| Symlinks | Yes | Yes | With Developer Mode |

All environment variables are optional. See `.env.example`.

The desktop app has its own README in [apps/desktop](apps/desktop).

## Roadmap

The roadmap lists the work that is not done yet. The list is not in a fixed order.

- [ ] **Encryption.** Optional client-side encryption for drive and S3 destinations.
  With encryption on, you need nodh and your key to read the backup.
- [ ] **Scheduled backups on Windows.** macOS and Linux run them with a launchd agent
  or a systemd timer. Windows has no hourly job yet.
- [ ] **File versions.** Keep earlier copies of changed files for a set time.
- [ ] **Same-file deduplication.** When a new file has the same hash as a file on the
  destination, make an APFS clone of that file. The two files share disk blocks, and
  Finder shows two normal files.
- [ ] **Compression.** Use the transparent compression of APFS and HFS+ on the
  destination. Finder opens the files as usual. exFAT drives and S3 do not support this.
- [ ] **Scheduled full verify in the app.** The app runs the full verify by itself.
- [ ] **Signed builds.** Signed and notarized desktop builds.
- [ ] **Homebrew.** A Homebrew formula and cask.

## Contributing

Issues and pull requests are welcome.

1. Fork the repo and make a branch with a type prefix (`feature/…`, `fix/…`, `chore/…`).
2. Write commits in [Conventional Commits](https://www.conventionalcommits.org/) form,
   with one logical change in each commit.
3. Run the checks for the code that you changed:
   - Rust: `cargo fmt`, `cargo clippy --all-targets`, `cargo test`
   - Desktop: `bun run typecheck`, `bun run lint`, `bun run format:check`, `bun run test`
4. Open a pull request. Say what changed and why.

Before each push, `lefthook` runs a secret scan, the tests, the linter and a format
check.

## License

[MIT](LICENSE)
