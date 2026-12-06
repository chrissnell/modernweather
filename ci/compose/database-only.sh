#!/usr/bin/env bash
# The Raspberry Pi layouts (docs/database-provisioning.md §12, "Pi layouts"):
# compose.database.yaml, then ModernWeather on the "station" connecting to it.
#
# Linux Docker hosts only: Docker Desktop does not keep file owners in bind mounts.
# Port 5432 on this machine must be free.
#
# Usage: ci/compose/database-only.sh <linux modernweather binary> [platform, default linux/arm64]
set -euo pipefail
[ $# -ge 1 ] || { echo "usage: $0 <linux modernweather binary> [platform]" >&2; exit 2; }
[ "$(uname -s)" = Linux ] || { echo "run this on a Linux Docker host" >&2; exit 2; }
bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
platform="${2:-linux/arm64}"
repo="$(cd "$(dirname "$0")/../.." && pwd)"
project="mw-dbonly-test-$$"
work="$(mktemp -d)"

compose() { docker compose -p "$project" -f "$work/compose.database.yaml" "$@"; }
cleanup() { compose down -v >/dev/null 2>&1 || true; sudo rm -rf "$work"; }
trap cleanup EXIT

echo "== the image"
mkdir -p "$work/image/$platform"
install -m 755 "$bin" "$work/image/$platform/modernweather"
cp -R "$repo/packaging/docker/Dockerfile" "$repo/packaging/docker/rootfs" "$work/image/"
docker build -q --platform "$platform" -t modernweather:compose-test "$work/image" >/dev/null
export MODERNWEATHER_IMAGE=modernweather:compose-test

echo "== the database, as the guide starts it"
cp "$repo/packaging/docker/compose.database.yaml" "$work/"
compose up -d
for _ in $(seq 300); do
  [ "$(docker inspect -f '{{.State.Health.Status}}' "$(compose ps -q db)")" = healthy ] && break
  sleep 1
done
test "$(stat -c '%u:%g:%a' "$work/secrets/pg_admin")" = "1000:65532:640"
test "$(compose port db 5432)" = "127.0.0.1:5432"

echo "== the station"
docker run --rm --platform "$platform" --network "${project}_default" \
  -v "$bin:/usr/bin/modernweather:ro" \
  -v "$work/secrets:/secrets:ro" \
  -v "$repo/ci/compose/station.sh:/station.sh:ro" \
  debian:bookworm bash /station.sh db
echo "database-only: OK"
