#!/usr/bin/env bash
# Runs the emulator and, in front of it, the plain HTTP port 9000.
set -euo pipefail

socat TCP-LISTEN:9000,fork,reuseaddr \
  OPENSSL:127.0.0.1:9297,cafile="$HOME/.aws/emulator/9297/ca.pem" &
exec aws-emulator -p 9297
