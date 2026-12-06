#!/usr/bin/env bash
# Render checks for the chart's database init container (docs/database-provisioning.md §5.1).
# Needs only `helm`. Usage: ci/helm/render.sh
set -euo pipefail
chart="$(cd "$(dirname "$0")/../.." && pwd)/packaging/helm/modernweather"
common=(
  --set timescaledb.auth.existingSecret=mw-db-superuser
  --set timescaledb.persistence.local.node=node1
  --set timescaledb.persistence.local.path=/var/mnt/db
  --set timescaledb.persistence.storageClass=local-db
  --set timescaledb.backup.bucket=example-backups
  --set timescaledb.backup.credentials.existingSecret=mw-db-backup
  --set timescaledb.backup.rehearsal.sourceRepo=chrissnell/modernweather
)
render() { helm template mw "$chart" -n default "${common[@]}" "$@"; }
deployment() { render "$@" | awk '/^# Source: modernweather\/templates\/deployment.yaml/{p=1;next} /^# Source:/{p=0} p'; }

out="$(deployment)"
grep -q 'initContainers:' <<<"$out"
grep -q -- '- --if-unconfigured' <<<"$out"
grep -q '"postgres://postgres@mw-db-rw.default.svc.cluster.local:5432/postgres"' <<<"$out"
grep -q 'name: "mw-db-superuser"' <<<"$out"
grep -q 'name: PGPASSWORD' <<<"$out"
# The init container gets the same restricted securityContext as the daemon: both blocks.
test "$(grep -c 'readOnlyRootFilesystem: true' <<<"$out")" -eq 2
test "$(grep -c 'allowPrivilegeEscalation: false' <<<"$out")" -eq 2

out="$(deployment --set timescaledb.service.readWriteAlias=false --set timescaledb.backup.enabled=false)"
grep -q '"postgres://postgres@mw-db.default.svc.cluster.local:5432/postgres"' <<<"$out"

out="$(helm template mw "$chart" -n default --set timescaledb.enabled=false \
  | awk '/^# Source: modernweather\/templates\/deployment.yaml/{p=1;next} /^# Source:/{p=0} p')"
! grep -q 'initContainers:' <<<"$out"
echo "helm render: OK"
