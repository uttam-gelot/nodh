#!/usr/bin/env bash
# Copy benchmark: nodh against rsync, rclone, ditto, cp, restic and kopia.
#
# Usage:
#   scripts/bench/run.sh           full run (50,000 small files, 4 x 1 GiB, 2 reps)
#   scripts/bench/run.sh --smoke   500 files, 1 rep, nodh and rsync only; checks results
#
# Environment:
#   BENCH_DIR  work directory (default: a new directory under $TMPDIR). It holds the
#              source, the destination, a scratch HOME and results.csv.
#   WORKLOADS  "small large" by default
#   REPS       "1 2" by default
#   TOOLS      "rsync rsyncf rclone ditto cp restic kopia nodh" by default.
#              A tool that is not installed is skipped.
#   FILES      number of small files (default 50000)
#   NODH         nodh binary (default: target/release/nodh, built if missing)
#
# Safety:
#   - Every tool runs with HOME set to $BENCH_DIR/home, so no tool reads or writes your
#     real configuration, catalog, keychain or caches.
#   - kopia runs with --no-persist-credentials. restic and kopia use the password "bench".
#   - The run stops before it starts when the disk has less free space than it needs.
#   - Only paths inside $BENCH_DIR are deleted. The results stay in $BENCH_DIR.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)

SMOKE=0
if [ "${1:-}" = "--smoke" ]; then
  SMOKE=1
  : "${WORKLOADS:=small}" "${REPS:=1}" "${TOOLS:=nodh rsync}" "${FILES:=500}"
fi
: "${WORKLOADS:=small large}" "${REPS:=1 2}" "${FILES:=50000}"
: "${TOOLS:=rsync rsyncf rclone ditto cp restic kopia nodh}"

B=${BENCH_DIR:-$(mktemp -d "${TMPDIR:-/tmp}/nodh-bench.XXXXXX")}
mkdir -p "$B"
B=$(cd "$B" && pwd)
SRC=$B/src
DST=$B/dst
OUT=$B/results.csv

NODH=${NODH:-$REPO/target/release/nodh}
if [ ! -x "$NODH" ]; then
  echo "Building nodh (release)..."
  cargo build --release -p nodh-cli --manifest-path "$REPO/Cargo.toml"
fi
RSYNC=$(command -v rsync)

# --- free disk check: source + one destination copy + 20% margin -------------------
need_mb=0
for w in $WORKLOADS; do
  case $w in
    small) need_mb=$((need_mb + FILES * 18 / 1000)) ;;  # ~8.7 KB/file, pristine copy
    large) need_mb=$((need_mb + 4096)) ;;
    *) echo "unknown workload: $w" >&2; exit 2 ;;
  esac
done
need_mb=$((need_mb * 2 * 12 / 10))
free_mb=$(df -m "$B" | awk 'NR==2 {print $4}')
if [ "$free_mb" -lt "$need_mb" ]; then
  echo "Not enough free disk: need about ${need_mb} MB in $B, have ${free_mb} MB." >&2
  exit 1
fi

export HOME=$B/home RESTIC_PASSWORD=bench KOPIA_PASSWORD=bench
mkdir -p "$HOME" "$B/logs" "$DST"
echo "workload,tool,phase,rep,real_s,user_s,sys_s,rss_mb,exit" > "$OUT"

# --- source trees -------------------------------------------------------------------
for w in $WORKLOADS; do
  if [ "$w" = small ] && [ ! -d "$SRC/small.pristine" ]; then
    python3 -I "$HERE/gen.py" "$SRC/gen" small "$FILES"
    mv "$SRC/gen/small" "$SRC/small.pristine"
  elif [ "$w" = large ] && [ ! -d "$SRC/large" ]; then
    python3 -I "$HERE/gen.py" "$SRC" large
  fi
done
rm -rf "$SRC/gen"

measure() { # workload tool phase rep -- cmd...
  local w=$1 t=$2 p=$3 r=$4
  shift 5
  local base=$B/logs/$w-$t-$p-$r ec=0
  /usr/bin/time -l "$@" > "$base.log" 2> "$base.time" || ec=$?
  local real user sys rss
  read -r real user sys < <(awk '/ real /{print $1, $3, $5}' "$base.time")
  rss=$(awk '/maximum resident set size/{printf "%.1f", $1/1048576}' "$base.time")
  echo "$w,$t,$p,$r,$real,$user,$sys,$rss,$ec" | tee -a "$OUT"
}

clean_dst() {
  rm -rf "${DST:?}"/* "${HOME:?}"/Library "$HOME"/.cache "$HOME"/.config "$HOME"/.local
  sync
}

mutate() { # small: append 1 byte to 1% of files. large: overwrite 1 MiB mid-file.
  if [ "$1" = small ]; then
    find "$SRC/small" -type f | awk 'NR % 100 == 0' | while read -r f; do printf 'x' >> "$f"; done
  else
    dd if=/dev/urandom of="$SRC/large/big0.bin" bs=1m count=1 seek=500 conv=notrunc 2>/dev/null
  fi
}

have() {
  case $1 in
    nodh) [ -x "$NODH" ] ;;
    rsyncf) command -v rsync >/dev/null ;;
    *) command -v "$1" >/dev/null ;;
  esac
}

run_tool() { # workload tool rep
  local w=$1 t=$2 r=$3 s=$SRC/$1 d=$DST/$2
  clean_dst
  mkdir -p "$d"
  if [ "$w" = small ]; then
    rm -rf "$SRC/small"
    cp -R "$SRC/small.pristine" "$SRC/small"
  fi
  case $t in
    nodh)
      "$NODH" -q location add "$s" --name s >/dev/null
      "$NODH" -q location add "$d" --name d >/dev/null
      "$NODH" -q flow add --from s --to d --name f >/dev/null
      measure "$w" nodh first "$r" -- "$NODH" -q backup f --no-clone
      measure "$w" nodh nochange "$r" -- "$NODH" -q backup f --no-clone
      if [ "$r" = 1 ]; then mutate "$w"; measure "$w" nodh change1pct "$r" -- "$NODH" -q backup f --no-clone; fi ;;
    rsync)
      measure "$w" rsync first "$r" -- "$RSYNC" -aX "$s/" "$d/"
      measure "$w" rsync nochange "$r" -- "$RSYNC" -aX "$s/" "$d/"
      if [ "$r" = 1 ]; then mutate "$w"; measure "$w" rsync change1pct "$r" -- "$RSYNC" -aX "$s/" "$d/"; fi ;;
    rsyncf)
      measure "$w" rsyncf first "$r" -- "$RSYNC" -aX --fsync "$s/" "$d/"
      measure "$w" rsyncf nochange "$r" -- "$RSYNC" -aX --fsync "$s/" "$d/" ;;
    rclone)
      measure "$w" rclone first "$r" -- rclone sync --local-no-check-updated "$s" "$d"
      measure "$w" rclone nochange "$r" -- rclone sync "$s" "$d"
      if [ "$r" = 1 ]; then mutate "$w"; measure "$w" rclone change1pct "$r" -- rclone sync "$s" "$d"; fi ;;
    ditto) measure "$w" ditto first "$r" -- ditto --noclone "$s" "$d/x" ;;
    cp) measure "$w" cp first "$r" -- cp -Rp "$s" "$d/x" ;;
    restic)
      restic init -r "$d/repo" >/dev/null 2>&1
      measure "$w" restic first "$r" -- restic -r "$d/repo" backup -q "$s"
      measure "$w" restic nochange "$r" -- restic -r "$d/repo" backup -q "$s"
      if [ "$r" = 1 ]; then mutate "$w"; measure "$w" restic change1pct "$r" -- restic -r "$d/repo" backup -q "$s"; fi ;;
    kopia)
      kopia repository create filesystem --no-persist-credentials --path "$d/repo" >/dev/null 2>&1
      measure "$w" kopia first "$r" -- kopia snapshot create "$s"
      measure "$w" kopia nochange "$r" -- kopia snapshot create "$s"
      if [ "$r" = 1 ]; then mutate "$w"; measure "$w" kopia change1pct "$r" -- kopia snapshot create "$s"; fi ;;
    *) echo "unknown tool: $t" >&2; exit 2 ;;
  esac
  if [ "$SMOKE" = 1 ]; then check_copy "$w" "$t"; fi
}

# Smoke mode: the destination must hold the same files with the same bytes as the source.
check_copy() {
  local copy
  case $2 in
    nodh) copy=$DST/nodh/data/f ;;  # nodh keeps its catalog in .nodh and files under data/<flow>
    rsync | rsyncf) copy=$DST/$2 ;;
    *) return ;;
  esac
  if ! diff -rq "$SRC/$1" "$copy" >/dev/null; then
    echo "FAIL: $2 destination differs from the source" >&2
    diff -rq "$SRC/$1" "$copy" | head >&2
    exit 1
  fi
}

for w in $WORKLOADS; do
  for r in $REPS; do
    for t in $TOOLS; do
      if have "$t"; then run_tool "$w" "$t" "$r"; else echo "skip $t: not installed"; fi
    done
  done
done
clean_dst

if [ "$SMOKE" = 1 ]; then
  if awk -F, 'NR > 1 && $9 != 0 { bad = 1 } END { exit !bad }' "$OUT"; then
    echo "FAIL: a tool exited non-zero, see $OUT and $B/logs" >&2
    exit 1
  fi
  rows=$(($(wc -l < "$OUT") - 1))
  [ "$rows" -gt 0 ] || { echo "FAIL: no results" >&2; exit 1; }
  rm -rf "${B:?}"
  echo "smoke OK: $rows measurements"
else
  echo "Results: $OUT"
fi
