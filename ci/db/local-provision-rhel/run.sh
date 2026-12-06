#!/usr/bin/env bash
# `sudo modernweather db init` end to end on Rocky Linux 9 with PGDG and Timescale's packages.
#
# Usage: ci/db/local-provision-rhel/run.sh <linux modernweather binary> [platform, default linux/amd64]
# Build one with: cargo xtask dist --target x86_64-unknown-linux-musl
set -euo pipefail
[ $# -ge 1 ] || { echo "usage: $0 <linux modernweather binary> [platform]" >&2; exit 2; }
bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
platform="${2:-linux/amd64}"
here="$(cd "$(dirname "$0")" && pwd)"
docker run --rm --platform "$platform" \
  -v "$bin:/usr/bin/modernweather:ro" \
  -v "$here/inside.sh:/inside.sh:ro" \
  rockylinux:9 bash /inside.sh
