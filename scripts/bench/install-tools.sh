#!/usr/bin/env bash
# Install the tools that scripts/bench/run.sh compares nodh against, for the bench
# workflow on Linux and Windows. macOS numbers come from a local run.
#
# Usage: scripts/bench/install-tools.sh linux|windows DIR
#
# Downloads pinned releases of rclone, restic and kopia into DIR and checks each
# download against a SHA-256 copied from that release's checksum file. A mismatch stops
# the script before anything runs. rsync and cp come from the runner image.
#
# To update a tool: change its version and both hashes below, from the release's
# SHA256SUMS (rclone, restic) or checksums.txt (kopia).
set -euo pipefail

OS=${1:?usage: install-tools.sh linux|windows DIR}
BIN=${2:?usage: install-tools.sh linux|windows DIR}
PY=$(command -v python3 || command -v python)

RCLONE=1.76.0
RESTIC=0.20.0
KOPIA=0.23.1

case $OS in
  linux)
    EXE=
    RCLONE_ASSET=rclone-v$RCLONE-linux-amd64.zip
    RCLONE_SHA=b00f00b3266c3764413afe599d3ec316f6f43b3e0ea8a0bc1d186d2133e46df7
    RESTIC_ASSET=restic_${RESTIC}_linux_amd64.bz2
    RESTIC_SHA=0ccd9fa7885074a24603b051e01bf9bd8b5e45d6a1791e9d9887e9e9372107f7
    KOPIA_ASSET=kopia-$KOPIA-linux-x64.tar.gz
    KOPIA_SHA=416d0f84a3dbb321a8b2d8f0997b1a0a6e915babe79ee76fa6e4d2bd1e1c5178
    ;;
  windows)
    EXE=.exe
    RCLONE_ASSET=rclone-v$RCLONE-windows-amd64.zip
    RCLONE_SHA=8b4fd2737ade4e70c057ef4a49deb7cffe94b0fb9d7587c189d149823f21a1dc
    RESTIC_ASSET=restic_${RESTIC}_windows_amd64.zip
    RESTIC_SHA=bba9061c3dce081701ab353ec8cb73a78be73b71a538aad560f2d1067602b7fe
    KOPIA_ASSET=kopia-$KOPIA-windows-x64.zip
    KOPIA_SHA=f0369d9657dbe47a1b8b6ff4e308c5958a4813b405d4e32ae9d81b3f2b3d8251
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
    *.tar.gz) tar -xzf "$1" -C "$dir" ;;
    *.bz2) bzip2 -dc "$1" > "$dir/$2$EXE" ;;
  esac
  # Archives name the binary differently (restic_0.20.0_windows_amd64.exe, a versioned
  # folder), so take the one executable whose name starts with the tool's name.
  local found
  found=$(find "$dir" -type f -name "$2*" ! -name '*.txt' ! -name '*.md' ! -name '*.1' ! -name '*.html' | head -n 1)
  [ -n "$found" ] || { echo "no $2 binary in $1" >&2; exit 1; }
  mv "$found" "$BIN/$2$EXE"
  chmod +x "$BIN/$2$EXE"
}

fetch "https://github.com/rclone/rclone/releases/download/v$RCLONE/$RCLONE_ASSET" "$RCLONE_SHA"
unpack "$TMP/$RCLONE_ASSET" rclone
fetch "https://github.com/restic/restic/releases/download/v$RESTIC/$RESTIC_ASSET" "$RESTIC_SHA"
unpack "$TMP/$RESTIC_ASSET" restic
fetch "https://github.com/kopia/kopia/releases/download/v$KOPIA/$KOPIA_ASSET" "$KOPIA_SHA"
unpack "$TMP/$KOPIA_ASSET" kopia

echo "Installed into $BIN: rclone $RCLONE, restic $RESTIC, kopia $KOPIA"
