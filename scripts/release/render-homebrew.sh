#!/usr/bin/env bash
# Fills the Homebrew templates in packaging/homebrew with the version and the
# SHA-256 of each release file. It writes <out-dir>/Formula/nodh.rb (the command)
# and <out-dir>/Casks/nodh-app.rb (the Mac app), the same paths as in the tap
# repository uttam-gelot/homebrew-nodh.
#
# Usage: scripts/release/render-homebrew.sh <version> <dist-dir> <out-dir>
set -euo pipefail

usage="usage: render-homebrew.sh <version> <dist-dir> <out-dir>"
version="${1:?$usage}"
dist="${2:?$usage}"
out="${3:?$usage}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
templates="$root/packaging/homebrew"

sha() {
  local file="$dist/$1"
  if [[ ! -f "$file" ]]; then
    echo "error: $file is missing" >&2
    exit 1
  fi
  if command -v sha256sum >/dev/null; then
    sha256sum "$file" | cut -d ' ' -f 1
  else
    shasum -a 256 "$file" | cut -d ' ' -f 1
  fi
}

mac="$(sha nodh-universal-apple-darwin.tar.gz)"
linux_x86_64="$(sha nodh-x86_64-unknown-linux-gnu.tar.gz)"
linux_aarch64="$(sha nodh-aarch64-unknown-linux-gnu.tar.gz)"
dmg="$(sha Nodh-universal.dmg)"

mkdir -p "$out/Formula" "$out/Casks"
sed -e "s/@VERSION@/$version/g" \
  -e "s/@SHA256_MACOS@/$mac/" \
  -e "s/@SHA256_LINUX_X86_64@/$linux_x86_64/" \
  -e "s/@SHA256_LINUX_AARCH64@/$linux_aarch64/" \
  "$templates/nodh.rb.in" >"$out/Formula/nodh.rb"
sed -e "s/@VERSION@/$version/g" -e "s/@SHA256_DMG@/$dmg/" \
  "$templates/nodh-app.rb.in" >"$out/Casks/nodh-app.rb"

if grep -n "@[A-Z0-9_]*@" "$out/Formula/nodh.rb" "$out/Casks/nodh-app.rb"; then
  echo "error: a template field above was not filled" >&2
  exit 1
fi
echo "formula: $out/Formula/nodh.rb"
echo "cask: $out/Casks/nodh-app.rb"
