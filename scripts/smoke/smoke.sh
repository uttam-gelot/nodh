#!/usr/bin/env bash
# Release smoke test for the nodh CLI on macOS and Linux (GO_LIVE 3.4, 3.5, 9.19).
#
#   scripts/smoke/smoke.sh <dir-on-backup-drive> [--files N] [--keep] [--unplug]
#
# It runs the whole CLI life cycle against a real drive and checks each step:
# add Locations, add a Flow, back up, crash mid-copy and resume, verify, no-change
# run, change one file, restore and compare, the delete-source age guard, forget the
# Flow and the Locations.
#
# Safety:
#   - It uses its own catalog (NODH_INDEX_DIR), so your real Flows are not touched.
#   - It writes only to a new folder `nodh-smoke-<time>` inside the drive folder you
#     give, and to a new work folder in $HOME. It deletes both at the end unless you
#     pass --keep. It never writes anywhere else.
#   - delete-source runs, but removes nothing: every test file is verified today.
#
# Options:
#   --files N   number of small files in the test tree (default 2000)
#   --keep      keep the work folder and the drive folder at the end
#   --unplug    also do the unplug test: the script asks you to pull the drive out
#               during a backup, then to plug it back in, and checks the resume
#
# NODH_BIN selects the binary (default: `nodh` on PATH).
# Exit status: 0 when every check passed, 1 when one failed.
set -uo pipefail

NODH="${NODH_BIN:-nodh}"
FILES=2000
KEEP=0
UNPLUG=0
DRIVE=""
while [ $# -gt 0 ]; do
  case "$1" in
    --files) FILES="$2"; shift 2 ;;
    --keep) KEEP=1; shift ;;
    --unplug) UNPLUG=1; shift ;;
    -h|--help) sed -n '2,26p' "$0"; exit 0 ;;
    *) DRIVE="$1"; shift ;;
  esac
done
if [ -z "$DRIVE" ] || [ ! -d "$DRIVE" ]; then
  echo "usage: $0 <dir-on-backup-drive> [--files N] [--keep] [--unplug]" >&2
  exit 2
fi
command -v "$NODH" >/dev/null || { echo "nodh not found (set NODH_BIN)" >&2; exit 2; }

STAMP="$(date +%Y%m%d-%H%M%S)"
WORK="$HOME/nodh-smoke-$STAMP"
DEST="${DRIVE%/}/nodh-smoke-$STAMP"
SRC="$WORK/src"
mkdir "$WORK" "$DEST" "$SRC" || exit 2
export NODH_INDEX_DIR="$WORK/index"
LOG="$WORK/smoke.log"

PASS=0
FAIL=0
ok() { PASS=$((PASS + 1)); printf '  ok    %s\n' "$1"; }
bad() { FAIL=$((FAIL + 1)); printf '  FAIL  %s\n' "$1"; }
step() { printf '\n== %s\n' "$1"; }
# Runs nodh, logs the full output, and returns its exit status.
run() { echo "\$ nodh $*" >>"$LOG"; "$NODH" "$@" >>"$LOG" 2>&1; }
expect() { # expect <description> <wanted status> -- <nodh args...>
  local what="$1" want="$2"; shift 3
  run "$@"; local got=$?
  if [ "$got" = "$want" ]; then ok "$what"; else bad "$what (exit $got, wanted $want)"; fi
}

cleanup() {
  if [ "$KEEP" = 1 ]; then
    echo; echo "kept: $WORK"; echo "kept: $DEST"
  else
    rm -rf "$WORK" "$DEST"
  fi
}
trap cleanup EXIT

step "setup"
"$NODH" --version | tee -a "$LOG"
uname -srm | tee -a "$LOG"
echo "drive folder: $DEST"
echo "work folder:  $WORK"

# The test tree: many small files, nested folders, names that need care on other
# systems, an empty file, a symlink, a hard link, and one big file so a backup takes
# long enough to stop it in the middle.
mkdir -p "$SRC/photos/2026/trip" "$SRC/docs/deep/er/still" "$SRC/names"
i=0
while [ "$i" -lt "$FILES" ]; do
  head -c $((1024 + (i * 37) % 15000)) /dev/urandom >"$SRC/photos/2026/trip/img_$i.raw"
  i=$((i + 1))
done
head -c $((256 * 1024 * 1024)) /dev/urandom >"$SRC/big.bin"
: >"$SRC/empty.txt"
echo "café" >"$SRC/names/café.txt"
echo "日本" >"$SRC/names/日本語.txt"
echo "colon" >"$SRC/names/a:b.txt"
echo "question" >"$SRC/names/why?.txt"
echo "star" >"$SRC/names/st*r.txt"
echo "trailing dot" >"$SRC/names/dot."
echo "linked" >"$SRC/docs/original.txt"
ln -s original.txt "$SRC/docs/link.txt"
ln "$SRC/docs/original.txt" "$SRC/docs/hardlink.txt"
echo "deep" >"$SRC/docs/deep/er/still/file.txt"
ok "test tree: $FILES small files + 256 MiB file + special names"

step "locations and flow"
expect "location add source" 0 -- location add "$SRC" --name smoke-src
expect "location add destination" 0 -- location add "$DEST" --name smoke-dst
expect "flow add" 0 -- flow add --from smoke-src --to smoke-dst --name smoke
expect "location ls" 0 -- location ls
expect "flow show" 0 -- flow show smoke

step "backup, crash in the middle, resume"
"$NODH" backup smoke >>"$LOG" 2>&1 &
pid=$!
sleep 2
if kill -0 "$pid" 2>/dev/null; then
  kill -9 "$pid"; wait "$pid" 2>/dev/null
  ok "killed the first backup mid-copy (kill -9)"
else
  wait "$pid"
  echo "  note  first backup finished before the kill; resume not tested"
fi
expect "backup resumes and finishes" 0 -- backup smoke
expect "status" 0 -- status smoke
expect "verify after the first backup" 0 -- verify smoke

if [ "$UNPLUG" = 1 ]; then
  step "unplug test"
  echo "big" >>"$SRC/big.bin"
  head -c $((256 * 1024 * 1024)) /dev/urandom >"$SRC/big2.bin"
  echo "  A backup starts now. Pull the drive out while it runs."
  run backup smoke; got=$?
  if [ "$got" != 0 ]; then ok "backup reports the lost drive (exit $got)"; else bad "backup did not notice the unplug"; fi
  read -r -p "  Plug the drive back in, wait until it mounts, then press Enter. " _
  expect "backup resumes after the drive is back" 0 -- backup smoke
  expect "verify after the unplug" 0 -- verify smoke
fi

step "incremental runs"
expect "no-change backup" 0 -- backup smoke
echo "changed $(date)" >>"$SRC/docs/deep/er/still/file.txt"
expect "backup after one change" 0 -- backup smoke
expect "diff shows nothing left" 0 -- diff smoke
expect "verify after the change" 0 -- verify smoke
expect "find by name" 0 -- find café
expect "ls" 0 -- ls smoke

step "restore"
RESTORE="$WORK/restore"
expect "restore to a new folder" 0 -- restore smoke --to "$RESTORE"
# The restore lands the flow's files under $RESTORE; find the copy of the tree.
if diff -r "$SRC" "$RESTORE" >>"$LOG" 2>&1; then
  ok "restored tree matches the source byte for byte"
else
  bad "restored tree differs from the source (see $LOG)"
fi
if [ -L "$RESTORE/docs/link.txt" ]; then ok "symlink restored as a symlink"; else bad "symlink not restored as a symlink"; fi

step "delete-source keeps files verified less than a day ago"
# --older-than-days is at least 1, so a file verified today is never removed. This
# checks that guard. The real move to the trash is a next-day step in CHECKLIST.md.
TRASH_SRC="$WORK/trash-src"
mkdir "$TRASH_SRC"
for n in 1 2 3; do echo "trash me $n $STAMP" >"$TRASH_SRC/nodh-smoke-$n.txt"; done
expect "location add trash source" 0 -- location add "$TRASH_SRC" --name smoke-trash-src
expect "flow add trash flow" 0 -- flow add --from smoke-trash-src --to smoke-dst --name smoke-trash
expect "backup the trash flow" 0 -- backup smoke-trash
expect "verify the trash flow" 0 -- verify smoke-trash
expect "--older-than-days 0 is refused" 2 -- backup smoke-trash --delete-source trash --older-than-days 0 --yes
expect "backup with --delete-source trash" 0 -- backup smoke-trash --delete-source trash --older-than-days 1 --yes
left=$(find "$TRASH_SRC" -type f | wc -l | tr -d ' ')
if [ "$left" = 3 ]; then ok "files verified today stay in place"; else bad "only $left of 3 source files left"; fi

step "forget"
expect "flow rm smoke-trash" 0 -- flow rm smoke-trash
expect "flow rm smoke" 0 -- flow rm smoke
expect "location rm smoke-trash-src" 0 -- location rm smoke-trash-src
expect "location rm smoke-src" 0 -- location rm smoke-src
expect "location rm smoke-dst" 0 -- location rm smoke-dst
if [ -n "$(ls -A "$DEST")" ]; then ok "backed-up files stay on the drive after forget"; else bad "drive folder is empty after forget"; fi

printf '\n%s passed, %s failed. Full log: %s\n' "$PASS" "$FAIL" "$LOG"
if [ "$FAIL" -gt 0 ]; then
  KEEP=1
  echo "A check failed, so the work and drive folders are kept for a look."
fi

cat <<'EOF'

Do these by hand (see scripts/smoke/CHECKLIST.md):
  - the same flow in the desktop app
  - nodh mcp from Claude Code, Claude Desktop and Cursor
  - open the drive on the other systems and check the names
  - the next-day delete-source test
EOF
[ "$FAIL" = 0 ]
