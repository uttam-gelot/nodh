#!/usr/bin/env bash
# Builds the `nodh` command-line tool and puts it where `tauri build` looks for a
# sidecar: src-tauri/binaries/nodh-<target-triple>. The app bundle ships it next to
# the app binary, and Settings can put it on the user's PATH.
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
root="$(cd "$here/../.." && pwd)"
triple="$(rustc -vV | sed -n 's/^host: //p')"

# Tauri expects the sidecar to keep the OS's executable suffix: nodh-<triple>.exe.
exe=""
case "$triple" in *-windows-*) exe=".exe" ;; esac

cargo build --release --locked --manifest-path "$root/Cargo.toml" -p nodh-cli
mkdir -p "$here/src-tauri/binaries"
cp "$root/target/release/nodh$exe" "$here/src-tauri/binaries/nodh-$triple$exe"
echo "sidecar: src-tauri/binaries/nodh-$triple$exe"
