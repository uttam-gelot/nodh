This is an early release. Expect some issues, and please report them: https://github.com/uttam-gelot/nodh/issues

## Install the command-line tool

macOS and Linux:

```sh
curl -fsSL https://github.com/uttam-gelot/nodh/releases/latest/download/install.sh | sh
```

Add `-s -- --app` after `sh` to install the desktop app on a Mac as well.

Windows (PowerShell):

```powershell
irm https://github.com/uttam-gelot/nodh/releases/latest/download/install.ps1 | iex
```

## Download the desktop app

| System | File |
|---|---|
| macOS (Apple silicon and Intel) | `Nodh-universal.dmg` |
| Linux x86_64 | `Nodh-linux-x86_64.AppImage` or `Nodh-linux-x86_64.deb` |
| Linux ARM64 | `Nodh-linux-aarch64.AppImage` or `Nodh-linux-aarch64.deb` |
| Windows x64 | `Nodh-windows-x86_64-setup.exe` |

The app is not signed with a paid certificate yet, so your system asks before it opens it the first time:

- **macOS:** drag Nodh to Applications and open it. When macOS blocks it, go to System Settings › Privacy & Security and click **Open Anyway**. Or run `xattr -dr com.apple.quarantine /Applications/Nodh.app` in Terminal. The `install.sh --app` line above needs neither step.
- **Windows:** when SmartScreen shows "Windows protected your PC", click **More info**, then **Run anyway**.

Check a download against `SHA256SUMS` with `shasum -a 256 -c SHA256SUMS --ignore-missing` (macOS), `sha256sum -c SHA256SUMS --ignore-missing` (Linux) or `Get-FileHash <file>` (Windows).
