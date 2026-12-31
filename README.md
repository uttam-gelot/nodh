<div align="center">

<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/nodh-logo-on-dark.svg">
    <img alt="nodh" src="assets/brand/nodh-logo.svg" height="72">
  </picture>
</h1>

**Know what's backed up, and where.**

nodh hashes every file as it copies, so you can check the backup later. Tag files, add
notes, and search them with the drive unplugged, from the app, the terminal or your AI.

Free and open source. If nodh disappears, your backup is still a folder.

[Website](https://nodh.dev) · [Install](#install) · [Quick Start](#quick-start) · [Desktop app](#the-desktop-app) · [Command line](#the-command-line) · [AI tools](#use-with-ai-tools)

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform: macOS | Linux | Windows](https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-lightgrey)](#requirements)
[![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![Desktop: Tauri v2](https://img.shields.io/badge/desktop-Tauri%20v2-24c8db?logo=tauri)](apps/desktop)
[![nodh MCP on mcprush](https://mcprush.com/badge/nodh-mcp/score.svg)](https://mcprush.com/to/nodh-mcp?ref=badge)
[![nodh — listed on Serverdex](https://serverdex.io/brand/badge.svg)](https://serverdex.io/server/io-github-uttam-gelot-nodh?utm_source=badge)
[![Indexed on TensorBlock MCP Index](https://mcp-index.tensorblock.co/v1/servers/github-uttam-gelot-nodh-06e86f0d/badge.svg)](https://www.tensorblock.co/mcp/servers/github-uttam-gelot-nodh-06e86f0d)


https://github.com/user-attachments/assets/c3519556-bf5f-4efc-ac0e-786f57fed828

[Watch the 90-second tour](https://nodh.dev/#tour)

</div>

---

## Contents

- [What is nodh?](#what-is-nodh)
- [Why plain files](#why-plain-files)
- [What nodh is not](#what-nodh-is-not)
- [Who is this for?](#who-is-this-for)
- [Install](#install)
- [Quick Start](#quick-start)
- [The desktop app](#the-desktop-app)
- [Feature comparison](#feature-comparison)
- [The command line](#the-command-line)
- [Use with AI tools](#use-with-ai-tools)
- [What we have not tested](#what-we-have-not-tested)
- [Requirements](#requirements)
- [Roadmap](#roadmap)
- [Contributing](#contributing)
- [License](#license)

## What is nodh?

nodh is a free, open-source backup tool for Mac, Windows and Linux. It copies your
folders to a drive or an S3 bucket as plain files. It hashes every file as it copies, and
can read the backup again to check it. Your AI assistant can check and run your backups.

The copies keep their permissions, timestamps, extended attributes and ACLs. nodh
records each file that it copies in a **catalog**. The catalog is a small database on
your computer. It lists each file, its hash, its tags and notes, and the drive that
holds the copy. Because of the catalog:

- The next backup copies only what changed.
- A search works when the drive is not connected. It finds a file and names the drive
  that holds it.
- Each backup also puts a copy of the catalog on the drive. If you lose the catalog
  on your computer, `nodh reindex` makes it again from the drive.

Two words have a fixed meaning in this README:

- A **location** is a place that nodh can read or write: a folder, a full drive, or an
  bucket at Amazon S3 or [a compatible provider](#s3-compatible-providers).
- A **Flow** backs up one location to another, for example one folder to one drive.
  Each command names a Flow by its name.

## Why plain files

Many backup tools store your files as hashed blocks in a repository, and only the tool
can read it. nodh writes a mirror tree. Your files are in `<drive>/data/`, with their
metadata. To restore a file, open the folder.

- **On a Mac:** open the drive in Finder.
- **On a Windows PC, Linux, an iPad or a phone:** format the drive as exFAT, and any
  device that reads exFAT can open the backup. nodh keeps what exFAT cannot store (such
  as ACLs) in a sidecar, so a restore to the original system puts it back.
- **In an S3 bucket:** open it with the provider's web console or any S3 client.

A mirror has a cost. It cannot pack small files together, so the first copy of many
small files is slower than with a repository format. In exchange, you can read the
backup without nodh.

## What nodh is not

- **No encryption** yet. Anyone with the drive can read the files. Encryption is
  [planned](#roadmap).
- **No earlier versions of a file.** A Flow keeps the latest copy of each file only.
  File versions are [planned](#roadmap).

## Who is this for?

- **People who back up to an external drive** and want to open it on any device, years
  from now, with no other software.
- **People with many drives** who need to know which drive holds a file. Tag a shoot,
  add a note, and find it a year later with the drive unplugged.
- **Photographers, editors and archivists** whose files have metadata that `cp` and
  most sync tools do not keep: tags, ACLs, extended attributes and creation dates.
- **People with little free space on a laptop** who want to move old files to a drive.
  nodh removes an original only after it reads the copy again and finds a match.
- **People who use AI tools.** Ask Claude, Cursor or another MCP client what is backed
  up, find a file, or run a backup. Nothing is removed unless you allow it.
- **Script authors.** Each read command can write JSON. Each run can write a stream of
  JSON events. Each type of failure has its own exit code.

## Install

This is an early release. Expect some issues, and please
[report them](https://github.com/uttam-gelot/nodh/issues).

nodh has two parts: the `nodh` command-line tool and the desktop app. Install one or
both. They use the same catalog, so a Flow that you make in one also shows in the
other.

The desktop app is not signed with a paid certificate yet. The first time you open it,
your system asks for your permission. The steps for each system are below.

### Mac

**Command-line tool.** The install script is the simplest way:

```bash
curl -fsSL https://github.com/uttam-gelot/nodh/releases/latest/download/install.sh | sh
```

You can also use a package manager:

```bash
npm install -g @uge/nodh   # npm
cargo install nodh         # Cargo, builds from source (Rust 1.88 or newer)
```

**Desktop app.** Add `--app` to the install script. It installs the app and the
command-line tool, and the app opens with no extra steps:

```bash
curl -fsSL https://github.com/uttam-gelot/nodh/releases/latest/download/install.sh | sh -s -- --app
```

Or download
[`Nodh-universal.dmg`](https://github.com/uttam-gelot/nodh/releases/latest/download/Nodh-universal.dmg)
(Apple silicon and Intel). macOS blocks this app the first time. To open it:

1. Drag Nodh to Applications and open it. macOS shows that it cannot check the app.
2. Open **System Settings › Privacy & Security**.
3. Click **Open Anyway**, then confirm.

Or run this command one time:

```bash
xattr -dr com.apple.quarantine /Applications/Nodh.app
```

### Windows

**Command-line tool.** The install script is the simplest way. Run it in PowerShell:

```powershell
irm https://github.com/uttam-gelot/nodh/releases/latest/download/install.ps1 | iex
```

The script puts `nodh.exe` in `%LOCALAPPDATA%\Programs\nodh\bin` and adds that folder
to your user `PATH`. Open a new terminal after it finishes.

You can also use a package manager:

```powershell
npm install -g @uge/nodh   # npm
cargo install nodh         # Cargo, builds from source (Rust 1.88 or newer)
```

**Desktop app.** Download
[`Nodh-windows-x86_64-setup.exe`](https://github.com/uttam-gelot/nodh/releases/latest/download/Nodh-windows-x86_64-setup.exe)
and run it. Windows SmartScreen blocks it the first time. To continue:

1. In the "Windows protected your PC" window, click **More info**.
2. Click **Run anyway**.

### Linux

**Command-line tool.** The install script is the simplest way:

```bash
curl -fsSL https://github.com/uttam-gelot/nodh/releases/latest/download/install.sh | sh
```

You can also use a package manager:

```bash
npm install -g @uge/nodh   # npm
cargo install nodh         # Cargo, builds from source (Rust 1.88 or newer)
```

**Desktop app.** Download the file for your processor from the
[latest release](https://github.com/uttam-gelot/nodh/releases/latest):

| Processor | AppImage | Debian and Ubuntu |
|---|---|---|
| x86_64 | `Nodh-linux-x86_64.AppImage` | `Nodh-linux-x86_64.deb` |
| ARM64 | `Nodh-linux-aarch64.AppImage` | `Nodh-linux-aarch64.deb` |

To open the AppImage, make it executable first. Use the name of your file:

```bash
chmod +x Nodh-linux-x86_64.AppImage
./Nodh-linux-x86_64.AppImage
```

To install the `.deb`, run `sudo apt install ./Nodh-linux-x86_64.deb`.

### About the install scripts

The scripts find your system and processor and download the matching build. They check
the download against the release's `SHA256SUMS` and stop if it does not match.
`install.sh` puts `nodh` in `~/.local/bin` and never uses `sudo`. Run a script again
to upgrade.

### Build from source

You need Rust 1.88 or newer. The app also needs [Bun](https://bun.sh) and the
[Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/).

```bash
git clone https://github.com/uttam-gelot/nodh.git && cd nodh
cargo build --release -p nodh      # the CLI is target/release/nodh
cd apps/desktop && bun install && bun run tauri:build
```

## Quick Start

**In the app.** Open it. The Dashboard shows a setup guide that takes you to your
first backup. See [The desktop app](#the-desktop-app).

**On the command line.** Back up a folder to a drive:

```bash
nodh location add ~/Documents --name docs
nodh location add /Volumes/MyHDD --name hdd
nodh flow add --from docs --to hdd --name nightly
nodh backup nightly
```

Tag a file, then find it later with the drive unplugged. The `DESTINATION` column
names the drive that holds it:

```bash
nodh tag add nightly Taxes/2026.pdf taxes
nodh find taxes
```

> **Note:** nodh does not delete files from a destination unless you run
> `nodh prune --confirm`. It removes a *source* file only after it verifies the copy.

## The desktop app

When you start the app for the first time, the Dashboard shows a setup guide with five
steps:

1. Create the catalog, the database where nodh records your backups.
2. Add the folder that you want to back up.
3. Add the drive or bucket where the backup goes.
4. Connect the two with a Flow.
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
| **Dashboard** | See the state of each Flow. Act first on the Flows that need attention. |
| **Flows** | Back up, verify, restore and check changes. Set the backup, retention and verify schedules. |
| **Locations** | Add, probe and forget locations. When you connect a known drive, back up its Flows with one click. |
| **Browse** | Search all files that nodh tracks in all Flows, with tags and notes on files and folders. Double-click a file to open it. |
| **Settings** | Theme, scheduled backups on or off, backup defaults, retention, files to skip in every backup, S3 keys, the command-line tool and AI tool setup. A location or a Flow can change each default. |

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
| S3-compatible destination | [Yes](#s3-compatible-providers) | No | Yes | Yes | Yes |
| Desktop app | Yes | No | Partial, web GUI | No | Yes |
| MCP server for AI tools | [Yes](#use-with-ai-tools) | No | Partial, third-party | Partial, third-party | No |
| Platforms | All major | macOS, Linux. Windows through WSL | All major, and BSD | All major, and BSD | All major |

"All major" means macOS, Linux and Windows. The nodh column comes from the code in
this repository. The other columns come from
the documentation of each tool, checked in December 2026. If a cell is wrong, please
open an issue.

### Speed

**On an Apple M4 Pro Mac, nodh in fast mode is 1.6× faster than rsync for the first copy
of many small files, and 1.8× faster when nothing changed.** It also hashes each file and
records it in the catalog, which rsync does not do. The result is different on
[other systems](#linux-macos-and-windows-in-ci), and nodh is not always the fastest.

#### On an M4 Pro Mac

We ran this test on 3 December 2026. It copied 50,000 small files (1 to 16 KiB, about
435 MB of random data) on the internal SSD of an Apple M4 Pro with macOS 27.2.1. The
tables show wall-clock seconds, so lower is better. Each value is the median of 3 runs,
except "1% changed", which ran one time.

nodh has two durability modes (see [Durability](#durability) below). In fast mode,
nodh does not wait for the drive after each file. rsync and rclone also do not wait,
so the first table compares tools that work the same way.

| Tool | First copy | No change | 1% changed | Output |
|---|---:|---:|---:|---|
| **`nodh --durability fast`** | **8.23** | **1.16** | **1.69** | mirror tree, hashed and indexed |
| `rsync -aX` 3.5.2 | 13.55 | 2.10 | 2.19 | mirror tree |
| `rclone sync` 1.76 | 12.74 | 0.35 | 0.35 | mirror tree |

- **First copy.** nodh is 1.6× faster than rsync and 1.5× faster than rclone.
- **No change.** nodh is 1.8× faster than rsync, because it compares each file with
  its catalog and does not read the destination. rclone is faster than nodh, because
  it compares only size and modification time.
- **1% changed.** nodh is 1.3× faster than rsync.

In safe mode, the default, nodh waits until each file is on the drive. The second
table compares it with rsync in the same mode. The first copy takes the same time,
and nodh is still 1.8× faster when nothing changed.

| Tool | First copy | No change | 1% changed |
|---|---:|---:|---:|
| **`nodh`** (safe, the default) | **13.92** | **1.16** | **1.52** |
| `rsync -aX --fsync` 3.5.2 | 13.97 | 2.08 | not run |

The tables compare sync tools only. `cp` is not in them: it copies once and keeps no
state, so it does less work than any of them. restic and kopia are not in them either:
they write a packed repository, not a copy of the files.

#### Linux, macOS and Windows in CI

We ran nodh 0.3.0 on GitHub Actions on 18 December 2026. "Small files" is the same set of
50,000 files. "Large files" is four files of 1 GiB, and the last column is a run after
1 MiB changed in one of them. The values are seconds, so lower is better.

| System | Tool | Small files: first copy | No change | 1% changed | Large files: first copy | One file changed |
|---|---|---:|---:|---:|---:|---:|
| Linux | `nodh --durability fast` | 5.12 | 0.65 | 0.96 | 10.36 | 2.58 |
| Linux | `nodh` (safe, the default) | 4.92 | 0.66 | 0.97 | 10.25 | 2.56 |
| Linux | `rsync -aX` | 4.16 | 0.59 | 0.44 | 6.12 | 5.41 |
| Linux | `rsync -aX --fsync` | 20.08 | 0.59 | not run | 12.74 | not run |
| Linux | `rclone sync` | 4.56 | 0.61 | 0.66 | 4.75 | 4.11 |
| macOS | `nodh --durability fast` | 14.02 | 1.03 | 1.52 | 6.03 | 2.13 |
| macOS | `nodh` (safe, the default) | 43.93 | 1.14 | 1.28 | 5.68 | 2.54 |
| macOS | `rsync -aX` | 22.70 | 4.15 | 2.60 | 17.52 | 4.20 |
| macOS | `rsync -aX --fsync` | 22.39 | 2.18 | not run | 17.26 | not run |
| macOS | `rclone sync` | 15.22 | 0.66 | 0.73 | 11.93 | 6.01 |
| Windows | `nodh` (safe, the default) | 33.31 | 0.91 | 1.60 | 15.51 | 4.47 |
| Windows | `rclone sync` | 10.66 | 0.42 | 0.43 | 3.57 | 14.87 |

- **One large file changed.** nodh was the fastest on all three systems. This is one run
  on each system.
- **Linux.** rsync and rclone were faster than nodh for the first copy, most of all with
  large files. nodh in safe mode was 4× faster than `rsync --fsync` with small files.
- **macOS.** nodh in fast mode was the fastest for the first copy of small files, but
  rclone was faster in one of the two runs. nodh was also the fastest for the first copy
  of large files, in both modes. Safe mode took about twice as long as
  `rsync --fsync` with small files.
- **Windows.** rclone was 3× faster with small files and 4× faster with large files for
  the first copy. nodh has no fast mode on Windows. We did not test rsync there.

The first copy and "No change" values are the median of 2 runs, or 4 runs for nodh on
Windows. The "changed" values are one run, or 2 for nodh on Windows. These machines share
hardware with other jobs, and some times were very different between runs. For example, rsync
with no change on macOS took 7.19 s and then 1.10 s. Compare tools on one system only.

#### Durability

The `durability` setting is `safe` or `fast`. Set it for all Flows, for one drive, or
for one Flow, with `nodh settings set` or in the desktop app. `--durability` sets it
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
- In each test, the source and the destination are on one disk. A USB drive gives
  different numbers.
- For macOS, Linux and Windows, the manual **Bench** workflow in GitHub Actions runs the same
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
nodh schedule uninstall                   # stop the hourly job, keep the schedules
nodh diff <flow>                          # what the next run would do
nodh status                               # last run, what is left, whether it is stale
nodh verify <flow>                        # re-read the destination and check every hash
nodh restore <flow> --to <dir>            # copy a flow's files back
nodh reindex <flow>                       # make a flow's catalog again from the drive
nodh prune <flow> --confirm               # remove copies gone from the source
nodh find [QUERY]                         # search every flow, and see which drive has it
nodh tag add <flow> <path> <tag>          # tag a file or folder (path inside the source)
nodh note set <flow> <path> <text>        # add a note to a file or folder
nodh find --tag <tag>                     # find what has a tag, in every flow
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

### Back up to an S3 bucket

```
$ nodh location add backups --kind s3 --bucket my-bucket --region us-east-1
Access key ID: AKIA...
Secret access key (hidden):
Registered backups as "backups".
Connected. The keys are saved in ~/Library/Application Support/nodh/nodh_credentials.

$ nodh flow add --from photos --to backups --prefix laptop/photos
```

This flow writes `s3://my-bucket/laptop/photos/<file>`. `--prefix` sets the folder in the
bucket. The first argument of `location add` is only a label. For a provider other than Amazon,
add `--endpoint` and `--region` from [the table below](#s3-compatible-providers).

nodh tries the keys before it saves them. Commands, scheduled backups and the desktop app all
use the saved keys.

| To do this | Run |
| --- | --- |
| Replace the keys | `nodh location keys backups` |
| Use the same keys for another bucket | `nodh location add photos2 --kind s3 --bucket other --keys-from backups` |
| Give the keys from a script | `... --keys-stdin`, with the ID on line 1 and the secret on line 2 |
| Delete the keys | `nodh location rm backups`, when no other location uses them |

The keys are plain text in `nodh_credentials`, in the catalog folder (`NODH_INDEX_DIR`, see
`.env.example`). On macOS and Linux, only your user account can read the file, and nodh
refuses to use it if other users can.

To manage the keys yourself, pass `--credential-env NODH_S3_BACKUPS` and set
`NODH_S3_BACKUPS_ACCESS_KEY_ID` and `NODH_S3_BACKUPS_SECRET_ACCESS_KEY`. nodh uses these
variables in place of saved keys. Scheduled backups and the desktop app do not get the
variables of your shell.

### S3-compatible providers

We tested nodh with a real Amazon S3 bucket and a real Cloudflare R2 bucket. We chose the other
providers from their own documentation: each one has the S3 operations that nodh needs, but **we did not test them with
a real account yet.** If you use one, please [tell us how it went](https://github.com/uttam-gelot/nodh/issues).

| Provider | `--endpoint` | `--region` |
| --- | --- | --- |
| Amazon S3 | not needed | your region, such as `us-east-1` |
| Backblaze B2 | `https://s3.<region>.backblazeb2.com` | such as `us-west-004` |
| Cloudflare R2 | `https://<ACCOUNT_ID>.r2.cloudflarestorage.com` | `auto` |
| DigitalOcean Spaces | `https://<region>.digitaloceanspaces.com` | such as `nyc3` |
| Google Cloud Storage, with an HMAC key | `https://storage.googleapis.com` | `auto` |
| Hetzner Object Storage | `https://<location>.your-objectstorage.com` | such as `fsn1` |
| OVHcloud | `https://s3.<region>.io.cloud.ovh.net` | such as `gra`, in lower case |
| Scaleway | `https://s3.<region>.scw.cloud` | such as `fr-par` |
| Storj | `https://gateway.storjshare.io` | not needed |
| Wasabi | `https://s3.<region>.wasabisys.com` | such as `eu-central-1` |

Self-hosted servers such as Garage, SeaweedFS, MinIO and Ceph should also work. Most of them
need `--path-style`.

nodh puts a lock in the bucket so that two computers cannot run one flow at the same time.
The lock needs conditional writes (`If-None-Match`). Amazon S3, Cloudflare R2 and OVHcloud
document them. When a provider refuses them, as Backblaze B2 is reported to do, nodh shows a
warning and continues without the lock. A provider that ignores them without an error gives no
warning. On those, run a flow from one computer at a time.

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

**Without installing nodh:** if you have Node.js 18 or later, `npx` can download and run
nodh for you. Use `npx` in place of `nodh`:

```bash
claude mcp add nodh -- npx -y @uge/nodh mcp
```

```json
{
  "mcpServers": {
    "nodh": { "command": "npx", "args": ["-y", "@uge/nodh", "mcp"] }
  }
}
```

### Tools

| Tool | What it does |
|---|---|
| `status` | Last run of each Flow, and whether the Flow is stale |
| `list_flows`, `list_locations`, `devices` | The flows, the locations, and the mounted drives |
| `ls`, `find` | List or search the files nodh tracks |
| `diff` | What the next backup would copy. Copies nothing. |
| `prune_plan`, `restore_plan` | Preview a prune or a restore. Changes nothing. |
| `list_tags`, `show_note` | Read the tags and the note on a file |
| `backup` | Copy what changed. Sends progress, and you can cancel it. |
| `verify` | Read the destination again and check each hash |
| `add_tag`, `remove_tag`, `set_note`, `remove_note` | Change tags and notes in the catalog |

`backup` never removes a source file. Lists have a limit and say when they are cut
short, so a large Flow does not fill the context of the model.

### Tools that remove or overwrite files

`prune` and `restore` are off by default. To turn them on, start the server with a
flag:

```bash
claude mcp add nodh -- nodh mcp --allow-destructive
```

These two tools do not take a Flow or options. They take a `plan_id` from `prune_plan`
or `restore_plan`, and run exactly the plan that the preview showed. The server tells
the model to show you the plan and get your approval first. A `plan_id` works once and
expires after 10 minutes.

## What we have not tested

The automated tests run on macOS, Linux and Windows before each change, and the app and
the command-line tool have been tried on real computers on all three. We did not yet test
the items below. Expect issues here first, and please
[report them](https://github.com/uttam-gelot/nodh/issues).

- **A full test with an external drive.** Unplug the drive during a backup, connect it
  again, continue, verify and restore.
- **One exFAT drive on three systems.** Back up on one system and open the drive on
  the other two.
- **S3 providers other than Amazon S3 and Cloudflare R2.** The tests run against AWS Emulator
  and a small S3 server in this repository, and we tried nodh with a real Amazon S3 bucket and a
  real R2 bucket. We did not test the other providers with a real account yet.
- **AI tools.** We did not do a full test of `nodh mcp` with Claude Code, Claude
  Desktop and Cursor yet.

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
