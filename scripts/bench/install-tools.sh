#!/usr/bin/env bash
# Install the tool that scripts/bench/run.sh compares nodh against and the runner image
# lacks (rclone), for the bench workflow on Linux and Windows. macOS numbers come from a
# local run.
#
# Usage: scripts/bench/install-tools.sh linux|windows DIR
#
# Downloads a pinned rclone release into DIR and checks the download against a SHA-256
# copied from that release's checksum file. A mismatch stops the script before anything
# runs. rsync comes from the runner image.
#
# To update rclone: change its version and both hashes below, from the release's
# SHA256SUMS.
set -euo pipefail

OS=${1:?usage: install-tools.sh linux|windows DIR}
BIN=${2:?usage: install-tools.sh linux|windows DIR}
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
  *) echo "unknown OS: $OS (use linux or windows)" >&2; exit 2 ;;
esac

mkdir -p "$BIN"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

fetch() { # url sha256 -> $TMP/<file name>
  local file=$TMP/${1##*/}
  curl -fsSL --retry 3 -o "$file" "$1"
  echo "$2  $file" | sha256sum -c --quiet - || { echo "checksum mismatch: $1" >&2; exit 1; }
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

fetch "https://github.com/rclone/rclone/releases/download/v$RCLONE/$RCLONE_ASSET" "$RCLONE_SHA"
unpack "$TMP/$RCLONE_ASSET" rclone

echo "Installed into $BIN: rclone $RCLONE"
