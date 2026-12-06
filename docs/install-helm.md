# Installing ModernWeather on Kubernetes with Helm

This guide installs ModernWeather and its database on a Kubernetes cluster with the chart in
`packaging/helm/modernweather`. There is no database step: an init container sets up
ModernWeather's database the first time the pod starts. The chart's
[README](../packaging/helm/modernweather/README.md) is the full reference; this is the short
path. For other setups, see [INSTALL.md](../INSTALL.md).

## What you need

- A Kubernetes cluster, version 1.29 or newer, and `kubectl` pointed at it.
- Helm 3.
- Somewhere to keep the database: a StorageClass that creates volumes by itself (most clusters
  have one; `kubectl get storageclass`), or a node and a directory on it.
- A checkout of this repository, for the chart:
  `git clone https://github.com/chrissnell/modernweather && cd modernweather`.

## Steps

The examples install into a namespace called `weather` with the release name `modernweather`.

### 1. Create the database's administrator password

The chart does not make this password, so that an upgrade can never change it. Create it once,
as a Secret; `openssl` makes a random one, so you never type it:

```bash
kubectl create namespace weather
kubectl create secret generic modernweather-db-superuser -n weather \
  --from-literal=password="$(openssl rand -base64 32)"
```

### 2. Write a values file

Save this as `values-home.yaml`. In place of `<release>`, put the newest release's version
without the `v`, as listed at <https://github.com/chrissnell/modernweather/releases>:

```yaml
image:
  tag: "<release>"
# Lets you claim the instance from a browser. It stops applying once you have an account.
setupListen: 0.0.0.0
timescaledb:
  auth:
    existingSecret: modernweather-db-superuser
  persistence:
    size: 20Gi
    storageClass: standard        # one from `kubectl get storageclass`
    local:
      enabled: false
  resources:
    requests:
      cpu: 250m
      memory: 1Gi
    limits:
      memory: 2Gi
  # The chart's defaults pin the database to a dedicated node; these lift that.
  nodeSelector: null
  tolerations: null
  # Off-site backups need a bucket; see the chart README to turn them on.
  backup:
    enabled: false
```

**To keep the database on one node's disk** instead of a StorageClass, replace the
`persistence:` block with this, using your node's name (`kubectl get nodes`) and a directory on
it:

```yaml
  persistence:
    size: 20Gi
    storageClass: modernweather-db-local
    local:
      enabled: true
      node: <node-name>
      path: /var/mnt/modernweather-db
```

`values-example.yaml` in the chart shows every other setting.

### 3. Install

```bash
helm install modernweather packaging/helm/modernweather -n weather -f values-home.yaml
```

Helm may print `warning: cannot overwrite table with non table for … nodeSelector`. That is
the `null` above doing its job.

### 4. Watch the database being set up

```bash
kubectl logs -n weather deploy/modernweather-modernweather -c db-init -f
```

Once the database pod is up, every line should start with ✅, ending with
`✅ Saved in /var/lib/modernweather/config.db: …`. The first start can take a few minutes while
the database image downloads.

### 5. Claim the instance

Get the one-time setup code:

```bash
kubectl logs -n weather deploy/modernweather-modernweather | grep -A6 'not set up yet'
```

Reach the admin page, and keep this running:

```bash
kubectl port-forward -n weather svc/modernweather-modernweather 8081:8081
```

Open `http://localhost:8081/`, enter the code, and create your administrator account. Before you
leave, set **System → Advanced → Admin address** to `0.0.0.0`; otherwise the admin page stops
answering through the Service once your account exists.

If the code has scrolled away, make a new one:

```bash
kubectl exec -n weather deploy/modernweather-modernweather -c modernweather -- \
  /usr/local/bin/modernweather reset-setup-token --config /var/lib/modernweather/config.db
```

## Check that it worked

```bash
kubectl exec -n weather deploy/modernweather-modernweather -c modernweather -- \
  /usr/local/bin/modernweather db check
```

The image has no shell, but running the program directly works. Every line should start with ✅.

## Using a database outside the cluster

Set `timescaledb.enabled: false` in your values file, and leave out the rest of the
`timescaledb:` block. There is then no database in the cluster and no init container.

On your database server, create an empty database and a login that owns it, as
[INSTALL.md](../INSTALL.md#already-have-a-postgresql-database) describes. Then, after claiming
the instance, enter its address on the admin page's **Storage → Weather database** page, and
run the `db check` command above.

## Troubleshooting

**The pod is stuck in `Init:CrashLoopBackOff` or `Init:Error`.** The init container could not
set up the database. Read what it said:

```bash
kubectl logs -n weather deploy/modernweather-modernweather -c db-init
```

Each ❌ line says what is wrong, and the line under it, starting `Fix:`, says what to do. The
common ones:

- **`❌ Database server: Could not reach the database server: …`** The database pod is not
  running. `kubectl get pods -n weather` shows why; a `Pending` database pod usually means no
  volume could be made for it (check `storageClass`).
- **`❌ Database server: The password for the admin login was not accepted.`** The Secret's
  password differs from the one the database was created with, which happens if the Secret was
  deleted and made again after the first install. Put the original password back in the Secret.

**`helm install` stops with a message starting `timescaledb.…`.** The chart checks its settings
before installing anything, and the message names the setting to fix, for example:

- `timescaledb.auth.existingSecret is required.` Do step 1, and set the Secret's name in the
  values file.
- `local.enabled is false and persistence.storageClass is empty, …` Set `storageClass`.
- `timescaledb.backup.bucket is required when backup.enabled.` Set `backup.enabled: false`, or
  configure backups as the chart README describes.

## Upgrading

Back up first: see [backup-and-restore.md](backup-and-restore.md), or the chart's own backup
CronJob in the chart README.

Set `image.tag` to the new release in your values file, update your checkout of this repository,
then:

```bash
helm upgrade modernweather packaging/helm/modernweather -n weather -f values-home.yaml
```

The init container sees the database is already set up and stops at once. ModernWeather updates
its own tables in the database as it starts.
