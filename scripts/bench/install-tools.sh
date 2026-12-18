#!/usr/bin/env bash
# Install the tool that scripts/bench/run.sh compares nodh against and the runner image
# lacks (rclone), for the bench workflow on Linux, Windows, and macOS.
#
# Usage: scripts/bench/install-tools.sh linux|windows|macos DIR
#
# Downloads a pinned rclone release into DIR and checks the download against a SHA-256
# copied from that release's checksum file. A mismatch stops the script before anything
# runs. On Linux and Windows, rsync comes from the runner image; on macOS, /usr/bin/rsync
# is Apple openrsync (which lacks -X and --fsync), so Homebrew rsync 3.x is ensured and
# linked into DIR so it precedes /usr/bin on PATH.
#
# To update rclone: change its version and all hashes below, from the release's
# SHA256SUMS.
set -euo pipefail

OS=${1:?usage: install-tools.sh linux|windows|macos DIR}
BIN=${2:?usage: install-tools.sh linux|windows|macos DIR}
PY=$(command -v python3 || command -v python)

RCLONE=1.76.0

case $OS in
  linux)
    EXE=
    RCLONE_ASSET=rclone-v$RCLONE-linux-amd64.zip
    RCLONE_SHA=b00f00b3266c3764413afe599d3ec316f6f43b3e0ea8a0bc1d186d2133e46df7
    ;;
  windows)
    EXE=.exe
    RCLONE_ASSET=rclone-v$RCLONE-windows-amd64.zip
    RCLONE_SHA=8b4fd2737ade4e70c057ef4a49deb7cffe94b0fb9d7587c189d149823f21a1dc
    ;;
  macos)
    EXE=
    case $(uname -m) in
      arm64)
        RCLONE_ASSET=rclone-v$RCLONE-osx-arm64.zip
        RCLONE_SHA=e72dc90b70f4947a7b72b61bde4a4fbba5777b2874fb448951ffdde67ebd0ab7
        ;;
      x86_64)
        RCLONE_ASSET=rclone-v$RCLONE-osx-amd64.zip
        RCLONE_SHA=4f5835733d52b818340f97b1fc0348a70461534d123363a183ca2b660219595a
        ;;
      *) echo "unsupported macOS architecture: $(uname -m)" >&2; exit 2 ;;
    esac
    ;;
  *) echo "unknown OS: $OS (use linux, windows, or macos)" >&2; exit 2 ;;
esac

mkdir -p "$BIN"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

verify_sha256() { # sha256 file
  if command -v sha256sum >/dev/null 2>&1; then
    echo "$1  $2" | sha256sum -c --quiet -
  elif command -v shasum >/dev/null 2>&1; then
    echo "$1  $2" | shasum -a 256 -c -q -
  else
    "$PY" -I -c 'import hashlib, sys
with open(sys.argv[2], "rb") as f:
    sys.exit(0 if hashlib.sha256(f.read()).hexdigest() == sys.argv[1] else 1)' "$1" "$2"
  fi
}

fetch() { # url sha256 -> $TMP/<file name>
  local file=$TMP/${1##*/}
  curl -fsSL --retry 3 -o "$file" "$1"
  verify_sha256 "$2" "$file" || { echo "checksum mismatch: $1" >&2; exit 1; }
}

unpack() { # archive tool -> $BIN/tool$EXE
  local dir=$TMP/$2
  mkdir -p "$dir"
  case $1 in
    *.zip) "$PY" -I -m zipfile -e "$1" "$dir" ;;
  esac
  # The archive holds the binary in a versioned folder, so take the one file whose name
  # starts with the tool's name.
  local found
  found=$(find "$dir" -type f -name "$2*" ! -name '*.txt' ! -name '*.md' ! -name '*.1' ! -name '*.html' | head -n 1)
  [ -n "$found" ] || { echo "no $2 binary in $1" >&2; exit 1; }
  mv "$found" "$BIN/$2$EXE"
  chmod +x "$BIN/$2$EXE"
}

ensure_macos_rsync() {
  local rsync_bin="" cur=""
  if command -v rsync >/dev/null 2>&1; then
    cur=$(command -v rsync)
    if ! "$cur" --version 2>&1 | grep -qi openrsync; then
      rsync_bin=$cur
    fi
  fi
  if [ -z "$rsync_bin" ] && command -v brew >/dev/null 2>&1; then
    local prefix_rsync
    prefix_rsync="$(brew --prefix)/bin/rsync"
    if [ -x "$prefix_rsync" ] && ! "$prefix_rsync" --version 2>&1 | grep -qi openrsync; then
      rsync_bin=$prefix_rsync
    else
      HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1 brew install rsync
      [ -x "$prefix_rsync" ] || { echo "Homebrew rsync not found at $prefix_rsync" >&2; exit 1; }
      rsync_bin=$prefix_rsync
    fi
  fi
  [ -n "$rsync_bin" ] || { echo "rsync 3.x requires Homebrew on macOS" >&2; exit 1; }
  if [ "$rsync_bin" != "$BIN/rsync" ]; then
    ln -sf "$rsync_bin" "$BIN/rsync"
  fi
}

fetch "https://github.com/rclone/rclone/releases/download/v$RCLONE/$RCLONE_ASSET" "$RCLONE_SHA"
unpack "$TMP/$RCLONE_ASSET" rclone

if [ "$OS" = macos ]; then
  ensure_macos_rsync
  rsync_ver=$("$BIN/rsync" --version | sed -n 1p)
  echo "Installed into $BIN: rclone $RCLONE, $rsync_ver"
else
  echo "Installed into $BIN: rclone $RCLONE"
fi
