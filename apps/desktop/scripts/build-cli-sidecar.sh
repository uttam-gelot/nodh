#!/usr/bin/env bash
# Builds the `nodh` command-line tool and puts it where `tauri build` looks for a
# sidecar: src-tauri/binaries/nodh-<target-triple>. The app bundle then ships it as
# Contents/MacOS/nodh, and Settings can link it onto the user's PATH.
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
root="$(cd "$here/../.." && pwd)"
triple="$(rustc -vV | sed -n 's/^host: //p')"

cargo build --release --manifest-path "$root/Cargo.toml" -p nodh-cli
mkdir -p "$here/src-tauri/binaries"
cp "$root/target/release/nodh" "$here/src-tauri/binaries/nodh-$triple"
echo "sidecar: src-tauri/binaries/nodh-$triple"
