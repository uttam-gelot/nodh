#!/usr/bin/env bash
# Publishes the workspace crates to crates.io, and can be run again after a failure.
#
# A crate whose version is already on crates.io is left out, so a second run picks
# up where the first stopped. crates.io limits how fast new crates can be
# published (a burst of 5, then about one every 10 minutes). When it answers 429,
# this script waits and tries again, up to a fixed number of tries.
#
# Usage: scripts/release/publish-crates.sh X.Y.Z [--dry-run]
set -euo pipefail

version="${1:?usage: publish-crates.sh X.Y.Z [--dry-run]}"
dry_run="${2:-}"
wait_seconds=660
max_tries=6

# The path of a crate's file in the crates.io sparse index.
index_path() {
  local name="$1"
  case "${#name}" in
    1) echo "1/$name" ;;
    2) echo "2/$name" ;;
    3) echo "3/${name:0:1}/$name" ;;
    *) echo "${name:0:2}/${name:2:2}/$name" ;;
  esac
}

is_published() {
  curl -sf -A "nodh-release (github.com/uttam-gelot/nodh)" \
    "https://index.crates.io/$(index_path "$1")" |
    grep -q "\"vers\":\"$version\""
}

packages="$(cargo metadata --no-deps --format-version 1 |
  jq -r '.packages[] | select(.publish != []) | .name')"

for try in $(seq 1 "$max_tries"); do
  exclude=()
  pending=()
  for name in $packages; do
    if is_published "$name"; then
      exclude+=(--exclude "$name")
    else
      pending+=("$name")
    fi
  done

  if [[ ${#pending[@]} -eq 0 ]]; then
    echo "Every crate is on crates.io at $version"
    exit 0
  fi
  echo "To publish: ${pending[*]}"

  flags=(--workspace --locked "${exclude[@]}")
  [[ "$dry_run" == --dry-run ]] && flags+=(--dry-run)

  log="$(mktemp)"
  if cargo publish "${flags[@]}" 2>&1 | tee "$log"; then
    exit 0
  fi
  if ! grep -q "429 Too Many Requests" "$log"; then
    exit 1
  fi
  if [[ "$try" -eq "$max_tries" ]]; then
    echo "::error::crates.io still limits new crates after $max_tries tries. Run Publish again later."
    exit 1
  fi
  echo "crates.io limits new crates. Waiting ${wait_seconds}s (try $try of $max_tries)."
  sleep "$wait_seconds"
done
