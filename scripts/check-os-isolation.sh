#!/usr/bin/env bash
# Keeps OS-specific code and `unsafe` inside crates/nodh-os.
#
# Two rules, both from the nodh-os crate docs:
#   1. An OS `cfg` (target_os, unix, windows) appears only in nodh-os. A test may gate
#      itself with `cfg(all(test, ...))`, and files under a `tests/` folder are exempt.
#   2. `unsafe` blocks, fns, impls and extern blocks appear only in nodh-os.
#
# Exits 1 and lists each offending line when a rule is broken.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

files=$(git ls-files -- 'crates/*.rs' 'apps/desktop/src-tauri/*.rs' \
  | grep -v '^crates/nodh-os/' \
  | grep -v '/tests/' || true)

if [ -z "$files" ]; then
  exit 0
fi

cfg_hits=$(echo "$files" | xargs grep -nE 'cfg!?\((all\(|any\(|not\()?[^)]*\b(target_os|unix|windows)\b' \
  | grep -v 'cfg(all(test,' || true)
unsafe_hits=$(echo "$files" | xargs grep -nE '\bunsafe[[:space:]]*(\{|extern|fn|impl)' || true)

status=0
if [ -n "$cfg_hits" ]; then
  echo "OS cfg found outside crates/nodh-os. Move the code into a nodh-os adapter:" >&2
  echo "$cfg_hits" >&2
  status=1
fi
if [ -n "$unsafe_hits" ]; then
  echo "unsafe found outside crates/nodh-os. Move the call into a nodh-os adapter:" >&2
  echo "$unsafe_hits" >&2
  status=1
fi
exit "$status"
