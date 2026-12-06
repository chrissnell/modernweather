#!/usr/bin/env bash
# `docker compose up` from nothing, then again (docs/database-provisioning.md §12, "Compose").
#
# Usage: ci/compose/run.sh <linux modernweather binary> [docker platform, default linux/amd64]
# Build one with: cargo xtask ui && cargo xtask dist --target x86_64-unknown-linux-musl
set -euo pipefail
[ $# -ge 1 ] || { echo "usage: $0 <linux modernweather binary> [platform]" >&2; exit 2; }
bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
platform="${2:-linux/amd64}"
repo="$(cd "$(dirname "$0")/../.." && pwd)"
file="$repo/packaging/docker/compose.yaml"
project="mw-compose-test-$$"
work="$(mktemp -d)"

# The check talks to the containers, not to the host's ports, so it publishes none: a
# ModernWeather already running on this machine must not make it fail.
cat > "$work/no-ports.yaml" <<'YAML'
services:
  modernweather:
    ports: !reset []
YAML
compose() { docker compose -p "$project" -f "$file" -f "$work/no-ports.yaml" "$@"; }
cleanup() { compose down -v >/dev/null 2>&1 || true; rm -rf "$work"; }
trap cleanup EXIT

echo "== the image, built as the release builds it"
mkdir -p "$work/$platform"
install -m 755 "$bin" "$work/$platform/modernweather"
cp -R "$repo/packaging/docker/Dockerfile" "$repo/packaging/docker/rootfs" "$work/"
docker build -q --platform "$platform" -t modernweather:compose-test "$work" >/dev/null
export MODERNWEATHER_IMAGE=modernweather:compose-test

logs_have() { # <service> <text> <seconds>
  for _ in $(seq "$3"); do
    # Not `grep -q`: it stops reading at the first match, and under pipefail the writer's
    # broken pipe then fails the whole pipeline.
    compose logs "$1" 2>&1 | grep "$2" >/dev/null && return 0
    sleep 1
  done
  compose logs; return 1
}

echo "== first up"
compose up -d
logs_have modernweather 'the weather database schema is current' 300
compose logs db-init | grep 'Saved in /var/lib/modernweather/config.db' >/dev/null
compose logs modernweather | grep 'one-time setup code' >/dev/null
before="$(compose exec -T db sha256sum /secrets/pg_admin)"

echo "== db check, as a user would run it"
compose run --rm --no-deps db-init db check

echo "== second up: the password and the database are left alone"
compose stop >/dev/null
compose up -d
logs_have db-init 'nothing to do' 120
logs_have secret 'left as it is' 30
test "$(compose exec -T db sha256sum /secrets/pg_admin)" = "$before"
# The second start's own line: it found every migration already applied.
logs_have modernweather '"applied":0,.*the weather database schema is current' 120
echo "compose: OK"
