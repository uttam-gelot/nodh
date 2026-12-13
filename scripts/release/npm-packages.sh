#!/usr/bin/env bash
# Builds the npm packages of one release from its files. It writes one folder per
# package into <out-dir>, each ready for `npm publish <folder>`:
#
#   nodh             @uge/nodh, the `nodh` command: a small Node launcher
#   nodh-darwin      @uge/nodh-darwin, the macOS binary (Apple silicon and Intel)
#   nodh-linux-x64   @uge/nodh-linux-x64
#   nodh-linux-arm64 @uge/nodh-linux-arm64
#   nodh-win32-x64   @uge/nodh-win32-x64
#
# The launcher lists every platform package as an optional dependency of the same
# version, and npm installs only the one whose "os" and "cpu" match the system.
# Publish the platform packages first and the launcher last.
#
# The launcher's "mcpName" must match "name" in server.json: the MCP Registry reads it
# from npm to prove that this package belongs to that server.
#
# Usage: scripts/release/npm-packages.sh <version> <dist-dir> <out-dir>
set -euo pipefail

usage="usage: npm-packages.sh <version> <dist-dir> <out-dir>"
version="${1:?$usage}"
dist="${2:?$usage}"
out="${3:?$usage}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
scope="@uge"
repo="https://github.com/uttam-gelot/nodh"

rm -rf "$out"
mkdir -p "$out"

# platform <folder> <os> <cpu list as JSON> <release file> <binary name> [libc]
platform() {
  local dir="$out/$1" os="$2" cpu="$3" file="$dist/$4" exe="$5" libc="${6:-}"
  mkdir -p "$dir/bin"
  case "$file" in
    *.zip) unzip -q -j -o "$file" "$exe" -d "$dir/bin" ;;
    *) tar -xzf "$file" -C "$dir/bin" "$exe" ;;
  esac
  chmod 755 "$dir/bin/$exe"
  cp "$root/LICENSE" "$dir/"
  local extra=""
  if [[ -n "$libc" ]]; then
    extra=$'\n'"  \"libc\": [\"$libc\"],"
  fi
  cat >"$dir/package.json" <<JSON
{
  "name": "$scope/$1",
  "version": "$version",
  "description": "The nodh binary for $os ($(tr -d '[]"' <<<"$cpu")). Install @uge/nodh instead.",
  "license": "MIT",
  "repository": { "type": "git", "url": "git+$repo.git" },
  "os": ["$os"],
  "cpu": $cpu,$extra
  "files": ["bin/", "LICENSE"],
  "preferUnplugged": true
}
JSON
  printf '# %s\n\nThe `nodh` binary for %s. Install [@uge/nodh](https://www.npmjs.com/package/@uge/nodh) instead: it picks the right binary for your system.\n' \
    "$scope/$1" "$os" >"$dir/README.md"
  echo "$scope/$1: $dir"
}

platform nodh-darwin darwin '["arm64", "x64"]' nodh-universal-apple-darwin.tar.gz nodh
platform nodh-linux-x64 linux '["x64"]' nodh-x86_64-unknown-linux-gnu.tar.gz nodh glibc
platform nodh-linux-arm64 linux '["arm64"]' nodh-aarch64-unknown-linux-gnu.tar.gz nodh glibc
platform nodh-win32-x64 win32 '["x64"]' nodh-x86_64-pc-windows-msvc.zip nodh.exe

launcher="$out/nodh"
mkdir -p "$launcher/bin"
cp "$root/packaging/npm/bin/nodh.js" "$launcher/bin/"
cp "$root/LICENSE" "$root/README.md" "$launcher/"
cat >"$launcher/package.json" <<JSON
{
  "name": "$scope/nodh",
  "version": "$version",
  "mcpName": "io.github.uttam-gelot/nodh",
  "description": "Backups as plain files, with every copy checked",
  "license": "MIT",
  "homepage": "https://nodh.dev",
  "repository": { "type": "git", "url": "git+$repo.git" },
  "keywords": ["backup", "sync", "cli", "mcp"],
  "bin": { "nodh": "bin/nodh.js" },
  "files": ["bin/", "LICENSE", "README.md"],
  "engines": { "node": ">=18" },
  "optionalDependencies": {
    "$scope/nodh-darwin": "$version",
    "$scope/nodh-linux-x64": "$version",
    "$scope/nodh-linux-arm64": "$version",
    "$scope/nodh-win32-x64": "$version"
  }
}
JSON
echo "$scope/nodh: $launcher"
