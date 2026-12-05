# Release smoke checklist

Run this on each system before a release: a Mac, a Linux PC and a Windows PC, each one
clean (it never built nodh). Use a real external drive formatted as exFAT. The scripts
do the CLI part. The rest needs a person.

## 1. Install

| Check | Mac | Linux | Windows |
|---|---|---|---|
| CLI installs with `install.sh` (`install.ps1` on Windows), no `sudo` | ⬜ | ⬜ | ⬜ |
| `nodh --version` shows the release version | ⬜ | ⬜ | ⬜ |
| App opens from the release download (`.dmg` / AppImage or `.deb` / setup `.exe`) | ⬜ | ⬜ | ⬜ |
| Mac: "Open Anyway" in Privacy & Security works for the unsigned `.dmg` | ⬜ | | |
| Mac: `xattr -dr com.apple.quarantine /Applications/Nodh.app` works too | ⬜ | | |
| Mac: `install.sh --app` installs an app that opens with no Gatekeeper step | ⬜ | | |
| Windows: SmartScreen "More info › Run anyway" works for the setup `.exe` | | | ⬜ |
| Windows: `nodh` works in a new terminal after the app install (user `PATH`) | | | ⬜ |

## 2. CLI (scripted)

macOS and Linux:

```bash
scripts/smoke/smoke.sh /path/on/the/drive           # add --unplug for the unplug test
```

Windows (PowerShell):

```powershell
pwsh scripts/smoke/smoke.ps1 -Drive E:\             # add -Unplug for the unplug test
```

| Check | Mac | Linux | Windows |
|---|---|---|---|
| Script: every check passes | ⬜ | ⬜ | ⬜ |
| Script with `--unplug` / `-Unplug`: every check passes | ⬜ | ⬜ | ⬜ |

## 3. Desktop app

Same life cycle as the script, by hand:

| Check | Mac | Linux | Windows |
|---|---|---|---|
| Add a source folder and the drive as Locations | ⬜ | ⬜ | ⬜ |
| Create a Flow, run it, see progress and the finished run | ⬜ | ⬜ | ⬜ |
| Unplug the drive during a run: the app says so and shows the fix | ⬜ | ⬜ | ⬜ |
| Plug it back in: the run resumes (or starts with one click) | ⬜ | ⬜ | ⬜ |
| Verify, then restore one folder to a new place | ⬜ | ⬜ | ⬜ |
| Browse and search files, add a tag and a note | ⬜ | ⬜ | ⬜ |
| Forget the Flow, then the Locations; files stay on the drive | ⬜ | ⬜ | ⬜ |
| Light and dark theme, smallest window size | ⬜ | ⬜ | ⬜ |

## 4. Delete-source (the next day)

A file must be verified for at least one day before `--delete-source` removes it. Keep
one small test Flow from day 1 (run the script with `--keep`), then on day 2:

```bash
nodh backup <flow> --delete-source trash --older-than-days 1
```

| Check | Mac | Linux | Windows |
|---|---|---|---|
| The prompt lists the files before anything is removed | ⬜ | ⬜ | ⬜ |
| The files are in the Trash (Recycle Bin) and can be put back | ⬜ | ⬜ | ⬜ |
| `nodh verify <flow>` still passes | ⬜ | ⬜ | ⬜ |

## 5. AI tools (`nodh mcp`)

Config in the README, "Use with AI tools".

| Check | Claude Code | Claude Desktop | Cursor |
|---|---|---|---|
| Server starts and lists its tools | ⬜ | ⬜ | ⬜ |
| "What did my last backup copy?" gets a right answer | ⬜ | ⬜ | ⬜ |
| "Find files tagged X" gets a right answer | ⬜ | ⬜ | ⬜ |
| A tool that removes files asks before it runs | ⬜ | ⬜ | ⬜ |

## 6. One drive, every system

Back up on one system, then plug the drive into each of the others.

| Written on ↓, opened on → | Mac | Linux | Windows | iPad / phone |
|---|---|---|---|---|
| Mac | | ⬜ | ⬜ | ⬜ |
| Linux | ⬜ | | ⬜ | ⬜ |
| Windows | ⬜ | ⬜ | | ⬜ |

For each cell check:

- The files open in the file manager with no tool.
- Names with `: ? * |` show the right characters on a Mac, and a safe stand-in elsewhere.
- No `._` file next to every file (on a drive a Mac wrote).
- `nodh reindex` on the other system finds the backup, and `nodh verify` passes.
- `nodh restore` there restores the files and warns about metadata it cannot keep.

## 7. S3

| Check | State |
|---|---|
| Add an S3 Location on one real provider, back up, verify, restore | ⬜ |
