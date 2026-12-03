#!/usr/bin/env bash
# Stops a release when the tag does not match the version in every manifest.
# The CLI, the app bundle and the app frontend each carry a version, and a
# release with two different numbers in it cannot be traced back to one commit.
#
# Usage: scripts/release/check-version.sh v0.1.0
set -euo pipefail

tag="${1:?usage: check-version.sh <tag, for example v0.1.0>}"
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

if [[ "$fail" -ne 0 ]]; then
  exit 1
fi
echo "version: $want"
