#!/usr/bin/env bash
# Runs s3-smoke.sh against AWS Emulator, AWS's own local copy of its services. The emulator
# runs in a container, keeps everything in memory, and needs no AWS account.
#
# Needs Docker, the AWS CLI and python3. Works on macOS and Linux.
#
# Usage: scripts/ci/s3-emulator.sh <path to nodh binary>
set -euo pipefail

nodh="${1:?usage: s3-emulator.sh <nodh binary>}"
here="$(cd "$(dirname "$0")" && pwd)"

docker build -t nodh-s3-emulator "$here/s3-emulator"
container="$(docker run -d --rm --memory=2g --memory-swap=2g -p 127.0.0.1::9000 nodh-s3-emulator)"
trap 'docker stop "$container" > /dev/null' EXIT
endpoint="http://$(docker port "$container" 9000/tcp | sed -n 1p)"

echo "== wait for the emulator at $endpoint"
ready=""
for _ in $(seq 60); do
  if curl -fsS "$endpoint/__admin/health" > /dev/null 2>&1; then
    ready=yes
    break
  fi
  sleep 1
done
if [[ -z "$ready" ]]; then
  docker logs "$container" >&2
  echo "error: the emulator did not start" >&2
  exit 1
fi

# The emulator makes new keys at each start. They open nothing but this container.
key() {
  docker exec "$container" cat /home/emulator/.aws/emulator/9297/emulator_credentials \
    | sed -n "s/^$1 *= *//p" | sed -n 1p
}
S3_SMOKE_ACCESS_KEY_ID="$(key aws_access_key_id)"
S3_SMOKE_SECRET_ACCESS_KEY="$(key aws_secret_access_key)"
export S3_SMOKE_ACCESS_KEY_ID S3_SMOKE_SECRET_ACCESS_KEY

"$here/s3-smoke.sh" "$nodh" "$endpoint"
