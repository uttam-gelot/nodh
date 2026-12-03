#!/usr/bin/env bash
# Builds one universal `nodh` binary (Apple silicon and Intel) into <out-dir>.
#
# The binary is ad-hoc signed. Apple silicon refuses to run a binary with no valid
# signature, and `lipo` output is only safe to run once it is signed again as a
# whole. An ad-hoc signature is not a Developer ID: it proves nothing about who
# built the file, so Gatekeeper still blocks a copy that carries the quarantine flag.
#
# Usage: scripts/release/build-cli.sh <out-dir>
set -euo pipefail

out="${1:?usage: build-cli.sh <out-dir>}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
targets=(aarch64-apple-darwin x86_64-apple-darwin)

for target in "${targets[@]}"; do
  cargo build --release --locked --manifest-path "$root/Cargo.toml" -p nodh-cli --target "$target"
done

mkdir -p "$out"
lipo -create -output "$out/nodh" \
  "$root/target/aarch64-apple-darwin/release/nodh" \
  "$root/target/x86_64-apple-darwin/release/nodh"
lipo -info "$out/nodh"

codesign --force --sign - "$out/nodh"
codesign --verify --strict --verbose=2 "$out/nodh"
