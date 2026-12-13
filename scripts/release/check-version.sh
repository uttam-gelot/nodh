#!/usr/bin/env bash
# Stops a release when the tag does not match the version in every manifest.
# The CLI, the app bundle, the app frontend and the MCP Registry entry each carry a
# version, and a release with two different numbers in it cannot be traced back to
# one commit.
#
# A tag is always vX.Y.Z: a "v" and three numbers, nothing after them. npm, crates.io
# and Homebrew take the X.Y.Z part as the version.
#
# Usage: scripts/release/check-version.sh v0.1.0
set -euo pipefail

tag="${1:?usage: check-version.sh <tag, for example v0.1.0>}"
if [[ ! "$tag" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  echo "error: tag '$tag' is not vX.Y.Z, for example v0.1.0" >&2
  exit 1
fi
want="${tag#v}"
root="$(cd "$(dirname "$0")/../.." && pwd)"

field() { sed -n "s/^version = \"\(.*\)\"/\1/p" "$1" | head -n 1; }
json() { sed -n "s/^  \"version\": \"\(.*\)\",/\1/p" "$1" | head -n 1; }

fail=0
check() {
  if [[ "$2" != "$want" ]]; then
    echo "error: $1 has version '$2', but the tag is '$tag'" >&2
    fail=1
  fi
}

for manifest in "$root"/crates/*/Cargo.toml "$root/apps/desktop/src-tauri/Cargo.toml"; do
  check "${manifest#"$root"/}" "$(field "$manifest")"
done
check apps/desktop/src-tauri/tauri.conf.json "$(json "$root/apps/desktop/src-tauri/tauri.conf.json")"
check apps/desktop/package.json "$(json "$root/apps/desktop/package.json")"
# server.json names the version twice: the MCP Registry entry, and the npm package in it.
check server.json "$(json "$root/server.json")"
check "server.json packages" "$(sed -n 's/^      "version": "\(.*\)",/\1/p' "$root/server.json" | head -n 1)"

if [[ "$fail" -ne 0 ]]; then
  exit 1
fi
echo "version: $want"
