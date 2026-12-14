# Changelog

All notable changes to nodh are in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and nodh uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.2.2]

### Fixed

- Backups no longer fail with "database is locked" while a slow copy or a stalled drive
  holds them up. A backup used to keep the catalog's write lock for the whole wait, so
  every other backup, scheduled run or desktop action failed after 5 seconds.
- Searching across all backups finds every match. With more than 5,000 files in the
  catalog, the desktop app searched only the first 5,000 and could miss a file that a
  single backup's search found.
- The Linux x86_64 AppImage starts when another user mounted it, for example under
  `firejail --appimage`. Its launcher was stored so that only root could run it.
- The Linux AppImage no longer bundles `libwayland-client`, which can stop Tauri apps
  from starting on newer Mesa versions.

## [0.2.1]

### Added

- nodh is in the [MCP Registry](https://registry.modelcontextprotocol.io) as
  `io.github.uttam-gelot/nodh`. AI tools that read the registry can find it and start
  it with `npx -y @uge/nodh mcp`, with nothing to install first.

### Changed

- The README shows the desktop app in a sharp video in place of the blurry GIF.

### Security

- The desktop app uses zod 4.6.6, which fixes a way to exhaust memory with an oversized
  list (GHSA-mrhx-c7xc-m3w5). Its tests use vitest 4.1.11, which fixes two ways to read
  files through the test runner (GHSA-82fw-gwwq-j7x9, GHSA-5xrq-8626-4rwp).

## [0.2.0]

### Added

- A new Home screen in the desktop app. Your folders sit at the top, the drives that
  hold their copies at the bottom, and one line per flow joins them. The line's colour
  shows whether the copy is fine, copying, old or failed, and a key explains the
  colours. A card in the middle shows how many files have a copy and has the back up
  button. Panels beside it list what needs you, the runs of the last 14 days, the free
  space on each backup drive and the next scheduled backups. They hide as the window
  gets smaller. The old Dashboard is now the Overview page.

- A `durability` setting, `safe` (the default) or `fast`. Set it for all flows, for
  one drive, or for one flow, with `nodh settings set` or in the desktop app, or for
  one run with `--durability`. Safe waits until each file is on the drive before it
  gets its final name. Fast skips that wait and writes the whole drive once before the
  catalog records the batch. A power cut during a fast backup can leave files at the
  destination that look complete but are empty or cut short. The catalog never lists
  them, so the next backup copies them again. Fast is not available on Windows.

### Changed

- Faster copies of many small files. nodh skips the owner change when the owner is
  already right and the ACL clear when the file has none. On Linux, two threads wait
  for the drive while the copy threads go on to the next file.

### Fixed

- The copy of the catalog on a FAT32 drive under macOS was never written. A warning
  said "could not leave a copy of the index there". nodh now builds that copy on the
  local disk and then copies it to the drive. Warnings now also show the cause.

## [0.1.0]

First public release. This is an early release, so expect some issues.

- Mirror backup to a drive or to S3, as plain files in `<drive>/data/<flow>/`.
- A BLAKE3 hash for each file, kept in a SQLite catalog.
- `nodh verify` reads the copies again and checks each hash. A full verify also runs
  on a schedule.
- `--delete-source` removes a source file only after it reads the copy again.
- Resume of a large file after you disconnect the drive.
- File metadata in a sidecar on drives that cannot keep it, such as exFAT.
- Restore of a flow to any directory, and rebuild of the catalog from the drive. A
  restore warns about metadata the target system or drive cannot keep, such as ACLs
  on Linux. The catalog still holds it.
- `nodh mcp`: an MCP server for AI tools. `prune` and `restore` need
  `--allow-destructive` and a plan that you approve.
- macOS, Linux (x86_64 and ARM64) and Windows (x64).
- A desktop app on the same engine: a `.dmg` for macOS, an AppImage and a `.deb` for
  Linux, and an installer for Windows.
- `install.sh` and `install.ps1` install the command-line tool and check each
  download against `SHA256SUMS`.

[Unreleased]: https://github.com/uttam-gelot/nodh/compare/v0.2.2...HEAD
[0.2.2]: https://github.com/uttam-gelot/nodh/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/uttam-gelot/nodh/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/uttam-gelot/nodh/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/uttam-gelot/nodh/releases/tag/v0.1.0
