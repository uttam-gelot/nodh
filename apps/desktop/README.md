# nodh Desktop

`nodh` Desktop is a standalone Tauri application. React and TypeScript provide the UI layer inside the native shell; this is not a browser-hosted web application.

## Prerequisites

- Bun
- Rust 1.88 or newer
- Tauri v2 platform prerequisites for the target operating system

## Commands

```bash
bun install
bun run tauri:dev
bun run tauri:build
bun run typecheck
bun run lint
bun run format:check
bun run test              # unit, then integration
bun run test:unit
bun run test:integration
```

## Demo mode

Demo mode runs the real UI in a browser with a fake native side and made-up data. Use it for screenshots and video. It lives in `demo/` and `vite.demo.config.ts`. Production builds do not include it.

```bash
bun run demo                  # http://localhost:1421
bun run shots                 # README screenshots to docs/screenshots/
bun run shots browse          # only the shots whose name contains "browse"
bun run shots --clip          # video clips (WebM) to demo-out/
```

URL options:

- `?demo=healthy` (default): three Flows with 30 days of history.
- `?demo=setup`: no Flow yet. Shows the setup guide.
- `?demo=unplugged`: the Samsung T7 drive is not connected.
- `&run-ms=8000`: how long a demo backup takes.

The first `bun run shots` needs WebKit: `bunx playwright-core install webkit`.

The app does not require environment variables. The real `.env` file is never committed or read by tooling.

Add shadcn primitives with:

```bash
bunx shadcn@latest add <name>
```

## Packaging

`bun run tauri:build` runs the frontend build then produces a release bundle for the host
platform in `target/release/bundle/` (verified on macOS: `nodh.app` + `nodh_<version>_aarch64.dmg`).
On Linux it makes a `.deb` and an AppImage. Install the
[Tauri Linux prerequisites](https://v2.tauri.app/start/prerequisites/#linux) first
(`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev`, `libayatana-appindicator3-dev`).

`tauri:build` first runs `scripts/build-cli-sidecar.sh`. The script builds the `nodh`
command-line tool in release mode and copies it to `src-tauri/binaries/nodh-<target-triple>`
(git-ignored). `src-tauri/tauri.bundle.conf.json` lists it as an `externalBin`, so the bundle
ships it as `Contents/MacOS/nodh` on macOS and `/usr/bin/nodh` in the `.deb`. The sidecar
config is separate from `tauri.conf.json`, so `tauri:dev` works without the binary. In a dev
build, Settings shows the command-line tool as not available.

Settings › Advanced › Command-line tool links the bundled binary at `~/.local/bin/nodh`
(`src-tauri/src/cli_install.rs`). It makes a symlink, so an app update also updates the tool,
and it never replaces or removes a file that it did not make. An AppImage runs from a
temporary mount, so a link to its binary would break when the app quits. Settings shows the
tool as not available there.
Bundle metadata (name, identifier, icon set, targets) lives in `src-tauri/tauri.conf.json`;
window-manager permissions (dialog, notification) live in `src-tauri/capabilities/default.json` —
a plugin registered in `src-tauri/src/setup.rs` without a matching permission entry there is
silently denied at runtime, not a build error, so check both when adding a plugin.

## Platform-specific folder access

`nodh` reads and writes local paths directly through Rust's standard filesystem APIs (not the Tauri
fs plugin), so no `fs:scope` capability is required — the OS is the only gate.

- **macOS**: the first read/write under a protected location (Desktop, Documents, Downloads, or a
  removable volume) triggers the standard TCC permission prompt. **Known gap:** the app does not
  yet create a macOS security-scoped bookmark when a Location is added, so persisted access can be
  lost on relaunch depending on how the folder was granted — an "Access needed again" reachability
  reason (as distinct from "Missing") has no backing implementation yet (checked: no
  `reachability` enum variant for it in `apps/desktop/src/schemas/app-bootstrap.ts`, no
  bookmark/`NSURL` code anywhere in the repo). Needs its own implementation pass before macOS can
  show that reason.
- **Windows / Linux**: no OS-level re-grant step exists for local paths the current user account can
  already read/write; once added, a Location stays reachable across relaunches without a prompt.
- **Linux WebKitGTK**: rendering (blank-window / resize-flicker issues) has not been verified in
  this environment — no Linux machine available. Needs manual verification on a real Linux install
  before release.
