# Changelog

All notable changes to nodh are in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and nodh uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.3.0]

### Added

- `nodh location add --kind s3` asks for the S3 keys, tries them, and saves them in a file
  that only you can read. You no longer have to write a file or set variables.
- `nodh location keys <name>` replaces the saved keys. The old keys stay if the bucket refuses
  the new ones.
- The desktop app asks for the S3 keys in **Add Location**, tests them and saves them. A new
  bucket can also use the keys of a Location that you have.
- The app shows which keys each S3 Location uses, under **Settings › S3 keys** and in the
  Location itself, and **Replace keys** changes them.
- The README, the website and the app list the S3-compatible providers and their endpoints.
  We tested nodh with a real Cloudflare R2 bucket.
- `--keys-from <location>` uses the keys of another location, and `--keys-stdin` reads keys
  from a script.

### Changed

- The file for S3 keys is now named `nodh_credentials`. nodh does not read
  `credentials.env` any more. If you made that file for 0.2.3, rename it to
  `nodh_credentials`, or run `nodh location keys <name>`.
- The **Add Location** window is wider, and **Test connection** stays in view.
- An endpoint that ends with the name of the bucket works, as Cloudflare R2 shows it. nodh
  removes the name.
- `nodh location rm` deletes the S3 keys that nodh saved, when no other location uses them.

### Fixed

- The desktop app can add an S3 bucket. **Test connection** always failed with "nodh
  could not complete that request", even when the keys were correct.

## [0.2.3]

### Added

- nodh reads S3 keys from a file named `credentials.env` in the catalog folder when the
  environment variables are not set. Scheduled backups and the desktop app do not see the
  variables of your terminal, so they need this file. nodh refuses to use it when other
  users of the computer can read it.
- Temporary S3 keys work. Put the token in `{PREFIX}_SESSION_TOKEN`.

### Changed

- Commands and the desktop app show a bucket destination as `s3://bucket/folder`.
- `nodh backup --delete-source` refuses a flow whose source is a bucket before the backup
  starts. nodh cannot delete source files from a bucket.

### Fixed

- Backups to an S3 bucket work. nodh looked for the bucket as a folder on your computer,
  so every backup to or from a bucket stopped before it copied a file. Verify and reindex
  now read the bucket too.
- Large files upload to S3. A file over about 80 GB needed more parts than S3 allows.
- A slow connection no longer makes an S3 upload fail after a fixed time, and nodh sends
  a failed part again.
- A download from S3 that breaks off is asked for again. nodh used to take the part that
  arrived for the whole file, so a backup from a bucket could store a file cut short.
- A failed S3 upload no longer leaves its parts in the bucket, where the provider charges
  for them.
- A backup that crashed no longer blocks the next backup of the same flow to a bucket for
  6 hours, when both run on the same computer.
- When a bucket stops answering in the middle of its file list, nodh no longer marks the
  files that it did not see as deleted.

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

[Unreleased]: https://github.com/uttam-gelot/nodh/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/uttam-gelot/nodh/compare/v0.2.3...v0.3.0
[0.2.3]: https://github.com/uttam-gelot/nodh/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/uttam-gelot/nodh/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/uttam-gelot/nodh/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/uttam-gelot/nodh/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/uttam-gelot/nodh/releases/tag/v0.1.0
