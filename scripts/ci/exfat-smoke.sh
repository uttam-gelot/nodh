#!/usr/bin/env bash
# Backs up a small tree to a real exFAT filesystem, verifies it and restores it, then
# checks that the restore matches the source. exFAT stores no modes, owners, symlinks
# or extended attributes, so this run covers the sidecar and name-mapping paths that
# an APFS or ext4 test never reaches.
#
# Linux only. Needs sudo (to mount a loop device) and the exfatprogs package.
#
# Usage: scripts/ci/exfat-smoke.sh <path to nodh binary>
set -euo pipefail

nodh="$(cd "$(dirname "${1:?usage: exfat-smoke.sh <nodh binary>}")" && pwd)/$(basename "$1")"
work="$(mktemp -d)"
mnt="/mnt/nodh-exfat-$$"

cleanup() {
  sudo umount "$mnt" 2>/dev/null || true
  sudo rmdir "$mnt" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

# A private HOME, so the run never touches a real catalog or config.
export HOME="$work/home"
unset XDG_DATA_HOME XDG_CONFIG_HOME
mkdir -p "$HOME"

echo "== make and mount a 256 MiB exFAT image"
truncate -s 256M "$work/drive.img"
mkfs.exfat -L NODHTEST "$work/drive.img" > /dev/null
sudo mkdir -p "$mnt"
sudo mount -o loop,uid="$(id -u)",gid="$(id -g)" "$work/drive.img" "$mnt"

echo "== build the source tree"
src="$work/src"
mkdir -p "$src/photos/2026" "$src/empty dir"
printf 'hello\n' > "$src/readme.txt"
head -c 3000000 /dev/urandom > "$src/photos/2026/big.bin"
printf 'colon\n' > "$src/photos/a:b?.txt"
printf 'run\n' > "$src/run.sh"
chmod 755 "$src/run.sh"
ln -s readme.txt "$src/link-to-readme"
setfattr -n user.nodh.smoke -v kept "$src/readme.txt"

echo "== back up, verify, restore"
"$nodh" location add "$src" --name smoke-src
"$nodh" location add "$mnt" --name smoke-drive
"$nodh" flow add --from smoke-src --to smoke-drive --name smoke
"$nodh" backup smoke
"$nodh" verify smoke
"$nodh" restore smoke --to "$work/out"

echo "== compare"
fail=0
check() {
  if [[ "$2" != "$3" ]]; then
    echo "error: $1: expected '$2', got '$3'" >&2
    fail=1
  fi
}
diff -r --no-dereference "$src" "$work/out"
check "mode of run.sh" "755" "$(stat -c %a "$work/out/run.sh")"
check "symlink target" "readme.txt" "$(readlink "$work/out/link-to-readme")"
check "xattr on readme.txt" "kept" "$(getfattr --only-values -n user.nodh.smoke "$work/out/readme.txt")"
check "mtime of big.bin" "$(stat -c %Y "$src/photos/2026/big.bin")" \
  "$(stat -c %Y "$work/out/photos/2026/big.bin")"

# exFAT refuses ':' and '?', so the drive holds the private-use characters macOS uses
# for them (U+F022 and U+F025), and a Mac shows the original name.
if [[ ! -f "$mnt/data/smoke/photos/a$(printf '\xef\x80\xa2')b$(printf '\xef\x80\xa5').txt" ]]; then
  echo "error: the name with ':' and '?' is not mapped on the drive" >&2
  ls -la "$mnt/data/smoke/photos" >&2
  fail=1
fi

if [[ "$fail" -ne 0 ]]; then
  exit 1
fi
echo "exFAT smoke test passed"
