#!/usr/bin/env bash
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive

echo "== PostgreSQL 17 (PGDG) and TimescaleDB (Timescale's repository)"
apt-get update -qq
apt-get install -y -qq gnupg postgresql-common apt-transport-https lsb-release wget \
  ca-certificates procps >/dev/null
/usr/share/postgresql-common/pgdg/apt.postgresql.org.sh -y >/dev/null
echo "deb https://packagecloud.io/timescale/timescaledb/debian/ $(lsb_release -cs) main" \
  > /etc/apt/sources.list.d/timescaledb.list
wget -qO- https://packagecloud.io/timescale/timescaledb/gpgkey \
  | gpg --dearmor -o /etc/apt/trusted.gpg.d/timescaledb.gpg
apt-get update -qq
apt-get install -y -qq postgresql-17 timescaledb-2-postgresql-17 \
  timescaledb-toolkit-postgresql-17 >/dev/null
timescaledb-tune --quiet --yes --pg-config /usr/lib/postgresql/17/bin/pg_config >/dev/null
pg_ctlcluster 17 main start

echo "== the modernweather user and directory, as the .deb's postinst makes them"
addgroup --system modernweather >/dev/null
adduser --system --ingroup modernweather --home /var/lib/modernweather --no-create-home \
  --shell /usr/sbin/nologin modernweather >/dev/null
install -d -o modernweather -g modernweather -m 750 /var/lib/modernweather

echo "== db init (no systemd in a container, so --no-restart)"
modernweather db init --no-restart
test "$(stat -c '%U:%a' /var/lib/modernweather/config.db)" = "modernweather:640"

echo "== db init again: a new password, nothing else changes"
modernweather db init --no-restart

echo "== the daemon creates the weather tables as its own login"
runuser -u modernweather -- modernweather --config /var/lib/modernweather/config.db \
  --log-format json > /tmp/daemon.log 2>&1 &
for _ in $(seq 60); do
  grep -q 'the weather database schema is current' /tmp/daemon.log && break
  sleep 1
done
grep -q 'the weather database schema is current' /tmp/daemon.log \
  || { cat /tmp/daemon.log; exit 1; }

echo "== db check"
modernweather db check

echo "== root never writes through a link the service account planted"
pkill -f 'modernweather --config' || true
for _ in $(seq 30); do pgrep -f 'modernweather --config' >/dev/null || break; sleep 1; done
install -o root -g root -m 600 /dev/null /etc/mw-victim
rm -f /var/lib/modernweather/config.db-wal /var/lib/modernweather/config.db-shm
runuser -u modernweather -- ln -s /etc/mw-victim /var/lib/modernweather/config.db-wal
modernweather db check || true
test "$(stat -c '%U:%G:%a:%s' /etc/mw-victim)" = "root:root:600:0"
echo "local path: OK"
