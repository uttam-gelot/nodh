#!/bin/sh
# Installs the nodh command-line tool for the current user on macOS or Linux, and
# with --app the desktop app on macOS. Never uses sudo. Run it again to upgrade.
#
# Usage:
#   curl -fsSL https://github.com/uttam-gelot/nodh/releases/latest/download/install.sh | sh
#   curl -fsSL .../install.sh | sh -s -- --app --version 0.1.0
#
# Options:
#   --app            Also install Nodh.app to /Applications (macOS only).
#   --version X.Y.Z  Install this release instead of the latest one.
#   --bin-dir DIR    Put the nodh binary here. Default: ~/.local/bin.
#
# NODH_RELEASE_URL replaces the download location, for a test against local files.
set -eu

repo="uttam-gelot/nodh"
version=""
want_app=0
bin_dir="${HOME}/.local/bin"

say() { printf '%s\n' "$*"; }
fail() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

while [ $# -gt 0 ]; do
  case "$1" in
    --app) want_app=1 ;;
    --version)
      [ $# -ge 2 ] || fail "--version needs a value, for example --version 0.1.0"
      version="${2#v}"
      shift
      ;;
    --bin-dir)
      [ $# -ge 2 ] || fail "--bin-dir needs a directory"
      bin_dir="$2"
      shift
      ;;
    -h | --help)
      say "Usage: install.sh [--app] [--version X.Y.Z] [--bin-dir DIR]"
      exit 0
      ;;
    *) fail "unknown option: $1" ;;
  esac
  shift
done

case "$(uname -s)" in
  Darwin) os=macos target="universal-apple-darwin" ;;
  Linux)
    os=linux
    case "$(uname -m)" in
      x86_64 | amd64) target="x86_64-unknown-linux-gnu" ;;
      aarch64 | arm64) target="aarch64-unknown-linux-gnu" ;;
      *) fail "nodh has no Linux build for $(uname -m)" ;;
    esac
    ;;
  *) fail "this script is for macOS and Linux. On Windows, use install.ps1." ;;
esac

if [ "$want_app" -eq 1 ] && [ "$os" != macos ]; then
  fail "--app is for macOS. On Linux, download the AppImage or .deb from https://github.com/$repo/releases"
fi

if [ -n "${NODH_RELEASE_URL:-}" ]; then
  base="$NODH_RELEASE_URL"
elif [ -n "$version" ]; then
  base="https://github.com/$repo/releases/download/v$version"
else
  base="https://github.com/$repo/releases/latest/download"
fi

if command -v curl > /dev/null 2>&1; then
  fetch() { curl -fsSL --proto '=https,file' -o "$2" "$1"; }
elif command -v wget > /dev/null 2>&1; then
  fetch() { wget -q -O "$2" "$1"; }
else
  fail "curl or wget is needed to download nodh"
fi

if command -v sha256sum > /dev/null 2>&1; then
  sha256() { sha256sum "$1" | cut -d ' ' -f 1; }
elif command -v shasum > /dev/null 2>&1; then
  sha256() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
else
  fail "sha256sum or shasum is needed to check the download"
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM

fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" || fail "cannot download $base/SHA256SUMS"

# Downloads one release file into $tmp and stops unless its SHA-256 matches the
# line for it in SHA256SUMS.
get() {
  say "Downloading $1"
  fetch "$base/$1" "$tmp/$1" || fail "cannot download $base/$1"
  want="$(awk -v name="$1" '$2 == name || $2 == "*" name { print $1 }' "$tmp/SHA256SUMS")"
  [ -n "$want" ] || fail "SHA256SUMS has no line for $1"
  [ "$(sha256 "$tmp/$1")" = "$want" ] || fail "$1 does not match its SHA-256. Try again."
}

cli="nodh-$target.tar.gz"
get "$cli"
mkdir -p "$tmp/cli" "$bin_dir"
tar -xzf "$tmp/$cli" -C "$tmp/cli"
# Copy, then rename: a running nodh keeps its old file, and a half-copied file is
# never left at the final path.
cp "$tmp/cli/nodh" "$bin_dir/.nodh.new"
chmod 755 "$bin_dir/.nodh.new"
mv -f "$bin_dir/.nodh.new" "$bin_dir/nodh"
say "Installed nodh to $bin_dir/nodh"

if [ "$want_app" -eq 1 ]; then
  app="Nodh-universal-apple-darwin.app.tar.gz"
  get "$app"
  apps="/Applications"
  [ -w "$apps" ] || apps="$HOME/Applications"
  mkdir -p "$apps" "$tmp/app"
  tar -xzf "$tmp/$app" -C "$tmp/app"
  [ -d "$tmp/app/Nodh.app" ] || fail "$app holds no Nodh.app"
  # A download by curl carries no quarantine flag, so macOS opens this copy without
  # the Gatekeeper steps an unsigned .dmg needs.
  rm -rf "$apps/Nodh.app"
  mv "$tmp/app/Nodh.app" "$apps/Nodh.app"
  say "Installed Nodh.app to $apps"
fi

case ":$PATH:" in
  *":$bin_dir:"*) say "Run 'nodh --help' to start." ;;
  *)
    say ""
    say "$bin_dir is not on your PATH. Add this line to your shell profile"
    say "(~/.zshrc, ~/.bashrc or ~/.profile), then open a new terminal:"
    say ""
    say "  export PATH=\"$bin_dir:\$PATH\""
    ;;
esac
