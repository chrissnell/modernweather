#!/usr/bin/env bash
# `sudo modernweather db init` end to end on Debian with Timescale's packages
# (docs/database-provisioning.md §12, "Local path").
#
# Usage: ci/db/local-provision/run.sh <path to an x86_64 Linux modernweather binary>
# Build one with: cargo xtask dist --target x86_64-unknown-linux-musl
set -euo pipefail
[ $# -eq 1 ] || { echo "usage: $0 <linux-amd64 modernweather binary>" >&2; exit 2; }
bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
here="$(cd "$(dirname "$0")" && pwd)"
docker run --rm --platform linux/amd64 \
  -v "$bin:/usr/bin/modernweather:ro" \
  -v "$here/inside.sh:/inside.sh:ro" \
  debian:bookworm bash /inside.sh
