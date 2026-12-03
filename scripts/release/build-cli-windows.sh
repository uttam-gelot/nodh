#!/usr/bin/env bash
# Builds nodh.exe for Windows and packs it as nodh-<target>.zip into <out-dir>.
# The C runtime is linked statically (.cargo/config.toml), so the .exe needs no
# Visual C++ redistributable. On a Mac or Linux host it builds with cargo-xwin.
#
# Usage: scripts/release/build-cli-windows.sh <out-dir> [target]
set -euo pipefail

out="${1:?usage: build-cli-windows.sh <out-dir> [target]}"
target="${2:-x86_64-pc-windows-msvc}"
root="$(cd "$(dirname "$0")/../.." && pwd)"

case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) build=(cargo build) ;;
  *) build=(cargo xwin build) ;;
esac
"${build[@]}" --release --locked --manifest-path "$root/Cargo.toml" -p nodh-cli --target "$target"

mkdir -p "$out"
archive="$(cd "$out" && pwd)/nodh-$target.zip"
(cd "$root/target/$target/release" && zip -q -j "$archive" nodh.exe)
echo "$archive"
