#!/usr/bin/env bash
# Render checks for the chart's database init container (docs/database-provisioning.md §5.1),
# its Prometheus pod annotations and its health checks.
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
# `! grep` would not do: `set -e` ignores a command negated with `!`. A function's status
# is not exempt.
absent() { ! grep -q -- "$1"; }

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
absent 'initContainers:' <<<"$out"
# Prometheus annotations: on by default, pointing at the management port.
out="$(deployment)"
grep -q 'prometheus.io/scrape: "true"' <<<"$out"
grep -q 'prometheus.io/port: "8081"' <<<"$out"
grep -q 'prometheus.io/path: /metrics' <<<"$out"
grep -q 'prometheus.io/scheme: http' <<<"$out"
# All three probes ask /healthz; none asks /metrics, which the public port does not serve.
absent '^ *path: /metrics' <<<"$out"
test "$(grep -c '^ *path: /healthz' <<<"$out")" -eq 3

# Follows a moved management port and an https management socket.
out="$(deployment --set containerPorts.management=9443 --set metrics.scheme=https)"
grep -q 'prometheus.io/port: "9443"' <<<"$out"
grep -q 'prometheus.io/scheme: https' <<<"$out"

# Off, and podAnnotations still render on their own and win on a clash.
out="$(deployment --set metrics.podAnnotations=false --set podAnnotations.foo=bar)"
absent 'prometheus.io/' <<<"$out"
grep -q 'foo: bar' <<<"$out"
out="$(deployment --set-string 'podAnnotations.prometheus\.io/scrape=false')"
grep -q 'prometheus.io/scrape: "false"' <<<"$out"
# HTTPS port, TLS Secret and the Ingress backend port. Off by default: none of it renders.
service() { render "$@" | awk '/^# Source: modernweather\/templates\/service.yaml/{p=1;next} /^# Source:/{p=0} p'; }
ingress() { render --set ingress.enabled=true --set ingress.className=c --set ingress.host=example.com "$@" \
  | awk '/^# Source: modernweather\/templates\/ingress.yaml/{p=1;next} /^# Source:/{p=0} p'; }
out="$(deployment)"
absent 'name: https' <<<"$out"
absent 'name: tls' <<<"$out"
absent 'name: https' <<<"$(service)"
grep -q 'name: http$' <<<"$(ingress)"

out="$(deployment --set service.https.enabled=true --set tls.existingSecret=mw-tls)"
grep -q 'containerPort: 8443' <<<"$out"
grep -q 'secretName: mw-tls' <<<"$out"
grep -q 'defaultMode: 0440' <<<"$out"
grep -q 'mountPath: /etc/modernweather/tls' <<<"$out"
# Health checks stay on the plain port: its redirector answers /healthz in both states.
test "$(grep -c 'port: http$' <<<"$out")" -eq 3
out="$(service --set service.https.enabled=true)"
grep -q 'port: 443' <<<"$out"
grep -q 'targetPort: https' <<<"$out"
grep -q 'name: https$' <<<"$(ingress --set service.https.enabled=true --set ingress.servicePort=https)"

# Refusals: https backend with no https Service port, an unknown port name, a port clash.
refused() { if "$@" >/dev/null 2>&1; then return 1; fi; }
refused ingress --set ingress.servicePort=https
refused ingress --set ingress.servicePort=grpc
refused render --set service.https.enabled=true --set containerPorts.https=8080
refused render --set service.grpc.enabled=true --set containerPorts.grpc=8081
echo "helm render: OK"
