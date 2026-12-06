#!/usr/bin/env bash
# Runs the MQTT broker tests (crates/mw-output/tests/mqtt_broker.rs) against Mosquitto in
# Docker, with password authentication on. The image is small (about 10 MB).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
name=mw-mqtt-tests
port=${MW_MQTT_PORT:-18830}
work=$(mktemp -d)

cleanup() {
  docker rm -f "$name" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

cp "$here/mosquitto.conf" "$work/mosquitto.conf"
docker run --rm -v "$work:/work" eclipse-mosquitto:2 \
  mosquitto_passwd -b -c /work/passwd modernweather test-password
chmod 0644 "$work/passwd"

docker rm -f "$name" >/dev/null 2>&1 || true
docker run -d --name "$name" -p "127.0.0.1:$port:1883" \
  -v "$work/mosquitto.conf:/mosquitto/config/mosquitto.conf:ro" \
  -v "$work/passwd:/mosquitto/config/passwd:ro" \
  eclipse-mosquitto:2 >/dev/null

for _ in $(seq 1 30); do
  if docker logs "$name" 2>&1 | grep -q "running"; then break; fi
  sleep 1
done

MW_MQTT_TESTS="127.0.0.1:$port" \
  cargo test -p mw-output --test mqtt_broker -- --ignored --test-threads=1
