# nodh: know what's backed up, and where

> nodh is a free, open-source backup tool for Mac, Windows and Linux. It copies your folders to a drive or an S3 bucket as plain files, reads every copy back to check it, and lets your AI assistant check and run your backups.

If nodh disappears tomorrow, your backup is still a folder.

## Find any file, on any drive

nodh keeps a catalog of every file it copied: its path, its BLAKE3 hash, its tags and notes, and the drive that holds it. Search by name, path, tag or note. Search works with the drive unplugged, and each result names the drive that holds it.

## Open it anywhere

Many backup tools store files as hashed blocks that only the tool can read. nodh writes a mirror: your files sit in `<drive>/data/<Flow name>/` as normal files. Open them in Finder, Explorer or any file manager, on any computer.

## Every copy checked

- nodh reads each file back from the drive and matches its BLAKE3 hash against the original.
- A large file picks up where it stopped after a drive is pulled.
- Dates, permissions, extended attributes and ACLs go with the file.
- Check Changes lists every file the next backup will copy.
- `--delete-source` removes an original only after its copy checks out, to the Trash or for good.

## Ask your AI

`nodh mcp` is a Model Context Protocol server. Claude Code, Claude Desktop and Cursor can check status, search your files and run a backup. It runs over stdio and opens no network port. `prune` and `restore` stay off unless you pass `--allow-destructive`, and then run only a plan you approved. A plan works once and expires after 10 minutes.

```sh
claude mcp add nodh -- nodh mcp
```

## Download

Version 0.3.0, MIT license. The desktop app is not signed yet, so your system asks for permission the first time.

- macOS (Apple silicon and Intel): [Nodh-universal.dmg](https://github.com/uttam-gelot/nodh/releases/latest/download/Nodh-universal.dmg)
- Windows (64-bit): [Nodh-windows-x86_64-setup.exe](https://github.com/uttam-gelot/nodh/releases/latest/download/Nodh-windows-x86_64-setup.exe)
- Linux (x86_64): [Nodh-linux-x86_64.AppImage](https://github.com/uttam-gelot/nodh/releases/latest/download/Nodh-linux-x86_64.AppImage). ARM64 and `.deb` builds are on the [latest release](https://github.com/uttam-gelot/nodh/releases/latest).

Command-line tool:

```sh
curl -fsSL https://github.com/uttam-gelot/nodh/releases/latest/download/install.sh | sh          # macOS and Linux
irm https://github.com/uttam-gelot/nodh/releases/latest/download/install.ps1 | iex               # Windows PowerShell
npm install -g @uge/nodh
cargo install nodh                      # Rust 1.88 or newer
```

## Quick start

```sh
nodh location add ~/Documents --name docs
nodh location add /Volumes/MyHDD --name hdd
nodh flow add --from docs --to hdd --name nightly
nodh backup nightly
nodh find taxes
```

## FAQ

### What is nodh?

nodh is a free, open-source backup tool for Mac, Windows and Linux. It copies your folders to a drive or an S3 bucket as plain files, reads every copy back to check it, and lets your AI assistant check and run your backups.

### Can I open my backup without nodh?

Yes. nodh writes a mirror, not an archive. Your files sit in <drive>/data/<Flow name>/ as normal files. Open them in Finder, Explorer or any file manager, on any computer, with or without nodh installed.

### How is nodh different from restic, Kopia or Borg?

restic, Kopia and Borg store files as hashed blocks in a repository that only the tool can read. nodh writes plain files. The trade: nodh has no earlier versions, no encryption and no deduplication. If you need those, use restic or Kopia.

### How is nodh different from an rsync script?

nodh stores a BLAKE3 hash of every file in a catalog, re-reads the destination to verify it, removes a source file only after a verified copy, resumes a large file mid-transfer after a drive is pulled, and lets you search, tag and annotate every file it tracks.

### Does nodh encrypt my backup?

No. Files are stored as plain files. Use an encrypted APFS volume or server-side encryption on the bucket. Built-in encryption is on the roadmap.

### Does nodh keep old versions of a file?

No. nodh is a mirror: a changed file overwrites its copy. A file deleted at the source stays at the destination until you run nodh prune --confirm.

### Which systems does nodh support?

macOS, Windows and Linux, with a desktop app and a command-line tool on each. Destinations can be local folders, external drives or S3-compatible buckets.

### Which S3 providers work with nodh?

Amazon S3 and providers with an S3-compatible API: Backblaze B2, Cloudflare R2, DigitalOcean Spaces, Google Cloud Storage, Hetzner, OVHcloud, Scaleway, Storj and Wasabi, plus self-hosted servers such as Garage, SeaweedFS, MinIO and Ceph. nodh has been tested with a real Amazon S3 bucket and a real Cloudflare R2 bucket. The documentation of the others lists what nodh needs, but they have not been tested with a real account yet. The README has the endpoint for each provider.

### Is nodh ready to use?

nodh 0.3.0 is an early release. The automated tests run on macOS, Linux and Windows before every change, and the app and the command-line tool have been tried on real computers on all three. Amazon S3 and Cloudflare R2 are the only S3 providers tested with a real account so far, so expect issues with the others first. The README lists what is not tested yet.

### Can AI tools run my backups?

Yes. nodh mcp is a Model Context Protocol server. Claude Code, Claude Desktop or Cursor can read backup status, search files and start a backup. Commands that remove files stay off unless you pass --allow-destructive.

Source: https://github.com/uttam-gelot/nodh
