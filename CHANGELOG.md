# Changelog

All notable changes to nodh are in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and nodh uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.0]

First public release.

- Mirror backup to a drive or to S3, as plain files in `<drive>/data/<flow>/`.
- A BLAKE3 hash for each file, kept in a SQLite catalog.
- `nodh verify` reads the copies again and checks each hash. A full verify also runs
  on a schedule.
- `--delete-source` removes a source file only after it reads the copy again.
- Resume of a large file after you disconnect the drive.
- File metadata in a sidecar on drives that cannot keep it, such as exFAT.
- Restore of a flow to any directory, and rebuild of the catalog from the drive.
- `nodh mcp`: an MCP server for AI tools. `prune` and `restore` need
  `--allow-destructive` and a plan that you approve.
- A desktop app for macOS on the same engine.

[Unreleased]: https://github.com/uttam-gelot/nodh/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/uttam-gelot/nodh/releases/tag/v0.1.0
