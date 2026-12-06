#!/usr/bin/env bash
set -euo pipefail

echo "== PostgreSQL 17 (PGDG) and TimescaleDB (Timescale's repository), as docs/install-rhel.md"
dnf -qy install "https://download.postgresql.org/pub/repos/yum/reporpms/EL-$(rpm -E %{rhel})-$(uname -m)/pgdg-redhat-repo-latest.noarch.rpm" >/dev/null
dnf -qy module disable postgresql >/dev/null
cat > /etc/yum.repos.d/timescale_timescaledb.repo <<REPO
[timescale_timescaledb]
name=timescale_timescaledb
baseurl=https://packagecloud.io/timescale/timescaledb/el/$(rpm -E %{rhel})/\$basearch
repo_gpgcheck=1
gpgcheck=0
enabled=1
gpgkey=https://packagecloud.io/timescale/timescaledb/gpgkey
sslverify=1
sslcacert=/etc/pki/tls/certs/ca-bundle.crt
metadata_expire=300
REPO
dnf -qy install postgresql17-server timescaledb-2-postgresql-17 procps-ng util-linux >/dev/null
if dnf -qy install timescaledb-toolkit-postgresql-17 >/dev/null 2>&1; then
  echo "toolkit: installed"
else
  echo "toolkit: NOT AVAILABLE for this release (record this in docs/install-rhel.md)"
fi
# The guide runs `sudo /usr/pgsql-17/bin/postgresql-17-setup initdb`. That script reads PGDATA
# from systemd, which a container does not have, so this runs the initdb it would: the same
# data directory and the same options (postgresql-17-setup's perform_initdb).
runuser -u postgres -- /usr/pgsql-17/bin/initdb --pgdata=/var/lib/pgsql/17/data \
  -A scram-sha-256 --auth-local=peer >/dev/null
timescaledb-tune --quiet --yes --pg-config=/usr/pgsql-17/bin/pg_config >/dev/null

echo "== start PostgreSQL (systemd and systemd-tmpfiles do this on a real machine)"
install -d -o postgres -g postgres -m 2775 /run/postgresql
runuser -u postgres -- /usr/pgsql-17/bin/pg_ctl -D /var/lib/pgsql/17/data -l /tmp/pg.log -w start

echo "== the modernweather user and directory, as the .rpm's scriptlets make them"
groupadd --system modernweather
useradd --system --gid modernweather --home-dir /var/lib/modernweather --no-create-home \
  --shell /usr/sbin/nologin modernweather
install -d -o modernweather -g modernweather -m 750 /var/lib/modernweather

echo "== db init"
if ! modernweather db init --no-restart 2>&1 | tee /tmp/init.log; then
  echo "== db init asked for a pg_hba.conf line: add it as the guide says, reload, run again"
  # provision::hba_line: host  "<database>"  "<login>"  <from>  scram-sha-256
  line="$(grep -o 'host  *"modernweather"  *"modernweather"  *[^ ]*  *scram-sha-256' /tmp/init.log | head -1)"
  test -n "$line"
  hba="$(runuser -u postgres -- psql -Atc 'SHOW hba_file')"
  sed -i "/^# TYPE/a $line" "$hba"
  runuser -u postgres -- psql -qc 'SELECT pg_reload_conf()'
  modernweather db init --no-restart
fi
test "$(stat -c '%U:%a' /var/lib/modernweather/config.db)" = "modernweather:640"

echo "== the daemon creates the weather tables as its own login"
runuser -u modernweather -- modernweather --config /var/lib/modernweather/config.db \
  --log-format json > /tmp/daemon.log 2>&1 &
for _ in $(seq 60); do
  grep -q 'the weather database schema is current' /tmp/daemon.log && break
  sleep 1
done
grep -q 'the weather database schema is current' /tmp/daemon.log \
  || { cat /tmp/daemon.log; exit 1; }
modernweather db check
echo "rhel local path: OK"
