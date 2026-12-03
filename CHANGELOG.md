# Changelog

All notable changes to nodh are in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and nodh uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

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

[Unreleased]: https://github.com/uttam-gelot/nodh/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/uttam-gelot/nodh/releases/tag/v0.1.0
