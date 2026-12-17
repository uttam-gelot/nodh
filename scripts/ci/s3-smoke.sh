#!/usr/bin/env bash
# Backs up to a bucket on a running S3 server, and checks with the AWS CLI what arrived.
# The CLI tests use a server written for nodh. This run finds what that server is too
# forgiving to show: signatures, conditional writes, multipart rules, listings.
#
# Needs the AWS CLI and python3. Uses no AWS account: every request goes to <endpoint>.
#
# Usage: scripts/ci/s3-smoke.sh <path to nodh binary> <endpoint URL>
# Environment: S3_SMOKE_ACCESS_KEY_ID, S3_SMOKE_SECRET_ACCESS_KEY
set -euo pipefail

usage="usage: s3-smoke.sh <nodh binary> <endpoint URL>"
nodh="$(cd "$(dirname "${1:?$usage}")" && pwd)/$(basename "$1")"
endpoint="${2:?$usage}"
: "${S3_SMOKE_ACCESS_KEY_ID:?}" "${S3_SMOKE_SECRET_ACCESS_KEY:?}"
export S3_SMOKE_ACCESS_KEY_ID S3_SMOKE_SECRET_ACCESS_KEY

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# A private HOME, so the run never touches a real catalog or a real AWS profile.
export HOME="$work/home" NODH_INDEX_DIR="$work/index"
export AWS_CONFIG_FILE="$work/no-config" AWS_SHARED_CREDENTIALS_FILE="$work/no-credentials"
export AWS_ACCESS_KEY_ID="$S3_SMOKE_ACCESS_KEY_ID"
export AWS_SECRET_ACCESS_KEY="$S3_SMOKE_SECRET_ACCESS_KEY"
export AWS_REGION=us-east-1 AWS_EC2_METADATA_DISABLED=true AWS_PAGER=""
unset AWS_PROFILE AWS_SESSION_TOKEN AWS_ENDPOINT_URL
mkdir -p "$HOME" "$NODH_INDEX_DIR"

bucket="nodh-smoke-$$"
prefix="laptop/photos"

s3() { aws --endpoint-url "$endpoint" "$@"; }

fail() {
  echo "error: $1" >&2
  exit 1
}

check() { [[ "$2" == "$3" ]] || fail "$1: expected '$2', got '$3'"; }

# Runs nodh, shows its output, and requires one exit code.
expect() {
  local want="$1" got=0
  shift
  "$nodh" "$@" > "$work/said" 2>&1 || got=$?
  sed 's/^/   | /' "$work/said"
  check "exit code of 'nodh $*'" "$want" "$got"
}

# "<key> <time written>" for each object under $1, without nodh's metadata sidecars.
objects() {
  s3 s3api list-objects-v2 --bucket "$bucket" --prefix "$1" --output json > "$work/list"
  python3 - "$work/list" <<'PY'
import json, sys
text = open(sys.argv[1], encoding="utf-8").read()
for item in (json.loads(text) if text.strip() else {}).get("Contents") or []:
    if not item["Key"].endswith(".nodhmeta"):
        print(item["Key"], item["LastModified"], sep="\t")
PY
}

keys() { objects "$1" | cut -f1; }

open_uploads() {
  s3 s3api list-multipart-uploads --bucket "$bucket" --output json > "$work/uploads"
  grep -c '"UploadId":' "$work/uploads" || true
}

echo "== a bucket, and a source tree"
s3 s3api create-bucket --bucket "$bucket" > /dev/null
src="$work/src"
mkdir -p "$src/trip/day 1"
printf 'hello\n' > "$src/readme.txt"
: > "$src/empty.txt"
printf 'odd\n' > "$src/trip/day 1/a+b & (1)%20 été.txt"
head -c 20000000 /dev/urandom > "$src/big.bin"
for n in $(seq -w 1 60); do printf '%s\n' "$n" > "$src/trip/$n.txt"; done

echo "== register and back up"
expect 0 location add "$src" --name disk
expect 0 location add cloud-label --name cloud --kind s3 --bucket "$bucket" \
  --endpoint "$endpoint" --region us-east-1 --path-style --credential-env S3_SMOKE
expect 0 flow add --from disk --to cloud --name up --prefix "$prefix"
expect 0 backup up

echo "== what arrived, as the AWS CLI sees it"
(cd "$src" && find . -type f) | sed "s|^\./|$prefix/|" | LC_ALL=C sort > "$work/want"
keys "" | LC_ALL=C sort > "$work/got"
diff "$work/want" "$work/got" || fail "the bucket does not hold exactly the files of the source"
s3 s3 cp --quiet "s3://$bucket/$prefix/big.bin" "$work/big.bin"
cmp "$src/big.bin" "$work/big.bin"
check "open multipart uploads" 0 "$(open_uploads)"

echo "== a second run sends only the changed file"
objects "$prefix/" > "$work/before"
sleep 1
printf 'hello again\n' > "$src/readme.txt"
expect 0 backup up
objects "$prefix/" > "$work/after"
check "objects written by the second run" "$prefix/readme.txt" \
  "$(comm -13 <(sort "$work/before") <(sort "$work/after") | cut -f1)"
expect 0 verify up --all

echo "== an upload that a dead run left open is discarded"
s3 s3api create-multipart-upload --bucket "$bucket" --key "$prefix/dead.bin" > /dev/null
check "open multipart uploads before the run" 1 "$(open_uploads)"
expect 0 backup up
check "open multipart uploads after the run" 0 "$(open_uploads)"

echo "== the lock of another computer is respected, and an old one is taken over"
flow_id="$("$nodh" flow ls --format json | grep -oE '[0-9a-f]{8}-[0-9a-f-]{27}' | sed -n 1p)"
[[ -n "$flow_id" ]] || fail "flow ls printed no flow id"
lock="$prefix/.nodh/locks/$flow_id.lock"
claim() {
  printf '{"host":"another-computer","pid":1,"claimed_at":"%s","token":"t"}' "$1" > "$work/claim"
  s3 s3api put-object --bucket "$bucket" --key "$lock" --body "$work/claim" > /dev/null
}
claim "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
expect 2 backup up
s3 s3 cp --quiet "s3://$bucket/$lock" "$work/held"
cmp "$work/claim" "$work/held"
claim "2020-01-01T00:00:00Z"
expect 0 backup up
check "lock after the run" "" "$(keys "$prefix/.nodh/")"

echo "== restore, and rebuild the catalog"
expect 0 restore up --to "$work/out"
diff -r "$src" "$work/out"
expect 0 reindex up --yes
objects "$prefix/" > "$work/before"
expect 0 backup up
objects "$prefix/" > "$work/after"
cmp "$work/before" "$work/after" || fail "files were sent again after a reindex"

echo "== verify finds a changed and a missing object, and a backup repairs them"
printf 'HELLO AGAIN\n' > "$work/bad"
s3 s3api put-object --bucket "$bucket" --key "$prefix/readme.txt" --body "$work/bad" > /dev/null
s3 s3api delete-object --bucket "$bucket" --key "$prefix/trip/01.txt" > /dev/null
expect 6 verify up --all
expect 0 backup up
expect 0 verify up --all

echo "== a bucket as the source"
mkdir "$work/down"
expect 0 location add "$work/down" --name down-disk
# The sidecars nodh put there are its own, and it refuses to mirror them.
expect 0 flow add --from cloud --to down-disk --name down --exclude .nodhmeta
expect 0 backup down
diff -r -x .nodhmeta "$src" "$work/down/data/down/$prefix"

echo "== a wrong key is refused, and nothing is written"
printf 'new\n' > "$src/new.txt"
right_key="$S3_SMOKE_SECRET_ACCESS_KEY"
export S3_SMOKE_SECRET_ACCESS_KEY="not-the-right-key"
expect 4 backup up
export S3_SMOKE_SECRET_ACCESS_KEY="$right_key"
if grep -q "not-the-right-key" "$work/said"; then fail "the secret is in the output"; fi
check "the new file" "" "$(keys "$prefix/new.txt")"

echo "S3 smoke test passed"
