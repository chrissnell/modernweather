#!/usr/bin/env bash
# The station Pi's half of docs/install-raspberry-pi.md, inside a Debian container.
# $1: the database's address as this container sees it.
set -euo pipefail
host="$1"

echo "== the modernweather user and directory, as the .deb's postinst makes them"
addgroup --system modernweather >/dev/null
adduser --system --ingroup modernweather --home /var/lib/modernweather --no-create-home \
  --shell /usr/sbin/nologin modernweather >/dev/null
install -d -o modernweather -g modernweather -m 750 /var/lib/modernweather

echo "== db init, as the guide gives it (no systemd in a container, so --no-restart)"
modernweather db init --admin-url "postgres://postgres@${host}:5432/postgres" \
  --admin-password-file /secrets/pg_admin --no-restart

echo "== the daemon creates the weather tables as its own login"
runuser -u modernweather -- modernweather --config /var/lib/modernweather/config.db \
  --log-format json > /tmp/daemon.log 2>&1 &
for _ in $(seq 120); do
  grep -q 'the weather database schema is current' /tmp/daemon.log && break
  sleep 1
done
grep -q 'the weather database schema is current' /tmp/daemon.log \
  || { cat /tmp/daemon.log; exit 1; }
modernweather db check
echo "station: OK"
