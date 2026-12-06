# Database provisioning — design

**Status:** approved design, 2026-12-04. **Changes:** D-40 (the provisioner is ported to Rust),
D-8 (clarified: the daemon applies its own migrations). **Next spec:** the management UI setup
step, `docs/database-setup-ui.md` (§9). **Implemented:** A1 (#93), B1–B3 (#95), C1–C4 (this change).

## 1. Problem

How a new install gets from "no database" to "readings are being written", for every way
ModernWeather is installed. Today three things are missing:

1. **Nothing applies the weather schema in production.** The daemon embeds only the
   configuration migrations (`mw_store::config_db::MIGRATOR`). The weather migrations in
   `migrations/*.sql` are applied by `ci/db/migrate-twice.sh`, by tests, and by hand.
   `db:postgres` checks the server version and then hands out a pool over whatever schema is
   there; on a fresh database, none. D-8 assumed the daemon would apply them; it was never built.
2. **Creating the database and its login is manual.** The Go
   `remoteweather-timescaledb-provisioner` writes the old Go `config.db` layout and tells the
   user the daemon creates its tables, which ModernWeather does not.
3. **The database URL is always typed by hand** in the management UI, even under Helm, where
   the chart created the database itself.

## 2. Goals and non-goals

**Goals**

- Docker Compose and Helm: a working station with no database step.
- Packages (including Raspberry Pi): one command after the database exists —
  `sudo modernweather db init`.
- No Go, no `psql` scripts, no `sqlx-cli` in any user-facing path.
- The daemon creates and upgrades the weather schema from the migrations it was built with, so
  it never writes to a schema it does not understand.
- User install documentation a home weather-station owner can follow: not a database
  administrator, comfortable typing commands they are given.

**Non-goals**

- Installing PostgreSQL or TimescaleDB from our packages (§8).
- Editing `pg_hba.conf`.
- Databases without the TimescaleDB Community features (§7.1).
- Taking over a database whose schema was built by hand without a migration record. Nobody
  builds the schema by hand; an *empty* database the user created themselves is supported.
- Moving an existing install that connects as `postgres` onto its own login.

## 3. Part A — the daemon applies the weather schema

### 3.1 Where

`mw_store` gains a second embedded migrator beside the configuration one:

```rust
pub static WEATHER_MIGRATOR: Migrator = sqlx::migrate!("../../migrations");
```

`sqlx::migrate!` reads only the top level of the directory, so the SQLite migrations in
`migrations/config/` are not included.

`db:postgres` runs it in `connect()` (`crates/mw-store/src/pg.rs`), **after** `assert_version`
succeeds and **before** the pool is returned. Migrating a server that is too old would produce a
worse error than the version assertion; returning the pool first would let `writer:timescale`
write into tables that do not exist yet.

This is D-8's model, not an exception to it: D-8 forbids DDL *outside* migrations, and applying
the migrations is the path it names.

### 3.2 Before running: is this a database we can migrate?

`connect()` inspects the database first:

| `_sqlx_migrations` | `public.observations` | Meaning | Action |
|---|---|---|---|
| exists | — | managed by ModernWeather | run the migrator |
| missing | missing | fresh or user-created empty database | run the migrator |
| missing | exists | tables without a migration record | refuse (§3.3) |

### 3.3 Behaviour

| Situation | Result |
|---|---|
| Empty database (extension present) | every migration applies; the pool is returned |
| Up to date | nothing runs |
| Behind | pending migrations apply in order, each in its own transaction; one `info!` line naming every pending file (one line, not one per migration: the log dedupe passes three events per callsite per 30 s) |
| A migration fails | it rolls back; `ComponentError::tick` naming the migration and carrying the server's error; the component backs off and retries like any connection failure; ingest continues into the spool (D-27) |
| Has a migration this binary lacks (downgrade) | refuse: "the weather database was migrated by a newer ModernWeather (migration N); install that version or newer". Never `ignore_missing` |
| An applied migration's checksum differs | refuse, naming the file. Released migrations are immutable |
| Tables but no migration record | refuse: "this database has tables but no migration record; ModernWeather can only set up an empty database" |
| Two daemons connect at once | sqlx's migrator holds a PostgreSQL advisory lock; the second waits, then finds nothing to do |
| `timescaledb` extension missing | the existing version-assertion failure, with the added hint "run `modernweather db init`, or `CREATE EXTENSION timescaledb` as a superuser" |

A long migration (D-9's `ADD COLUMN` waiting behind readers) only keeps `db:postgres` in its
connecting state; consumers already show `Waiting { on: ReadingStore, provider: db:postgres }`
and the spool absorbs readings.

### 3.4 Privileges

The migrations create tables, functions, continuous aggregates and policies in `public`. On
PostgreSQL 15+, `public` is owned by `pg_database_owner`, so **the login that owns the database
has every privilege the migrations need**; no `GRANT` is required. `db init` therefore makes the
application login the database owner.

`CREATE EXTENSION timescaledb` needs a superuser and is in no migration. It runs once, in
`db init` or in the container image.

### 3.5 Existing installs

The homelab production database (checked 2026-12-04, `modernweather-db-0`) already has
`_sqlx_migrations` with all twelve migrations recorded, `success = true`. It connects as
`postgres`, a superuser, which can run every migration, so it keeps working unchanged. `db init`
refuses to take over a non-empty database it does not own (§4.3 step 3), so it never converts
this install by accident.

### 3.6 Aggregates on a fresh database

The aggregates are created `WITH NO DATA`. On an empty database the refresh policies fill them
as readings arrive. `ci/db/rebuild-aggregates.sh` stays a separate operator step for databases
loaded in bulk.

## 4. Part B — `modernweather db`

### 4.1 Structure

- **`mw_store::provision`** — the shared core. Given an admin connection and a target
  (database name, login name, password), it runs the steps in §4.3 and reports each step's
  outcome as it completes (a step enum plus success/failure detail). It knows nothing about
  command lines, `config.db` or systemd. The CLI, the container one-shot step and the
  management UI (§9) all call it.
- **`crates/modernweather`** — the subcommands, parsed in `args.rs` beside `reset-password`,
  `migrate-config` and `discover`. They obtain the admin connection, call the core, write
  `config.db` and print results.

### 4.2 Commands

```
modernweather db init  [--config <path>] [--admin-url <url>] [--admin-password-file <path>]
                       [--database <name>] [--user <name>]
                       [--host <host>] [--port <port>] [--sslmode <mode>]
                       [--if-unconfigured] [--wait <duration>] [--no-restart]
modernweather db check [--config <path>] [--url <url>]
```

Defaults: `--config /var/lib/modernweather/config.db`, `--database modernweather`,
`--user modernweather`, `--port 5432`, `--sslmode prefer`, `--wait 0` (no retry).
`--host` defaults to the `--admin-url` host, or `127.0.0.1` on the local path. It is the
address written into the application URL, so it is the address the daemon will use.

Hidden subcommands, not shown in help and not documented for users:

- `db _local-provision` — the run-as-`postgres` half of the local path (§4.4).
- `db _config-read` / `db _config-save` — read or save the URL in `config.db` as the owner of
  its directory (§4.3 step 6).
- `db _make-secret <path>` — writes 32 random alphanumeric characters to `<path>` with mode
  `0600` if the file is missing or empty; otherwise does nothing. Used by Compose (§5.2),
  because the image is `FROM scratch` and has no shell.

### 4.3 `db init` steps

Each step is safe to repeat.

1. **Check the server** with `mw_store::version` (D-62): PostgreSQL ≥ 17; `timescaledb` in
   `pg_available_extensions`; `timescaledb` in `shared_preload_libraries`. If it is not
   preloaded, stop: "TimescaleDB is installed but not loaded. Run `sudo timescaledb-tune` and
   restart PostgreSQL."
2. **Create or update the login**: `CREATE ROLE "<user>" LOGIN PASSWORD '<pw>'`, or
   `ALTER ROLE … PASSWORD '<pw>'` if it exists. A new password every run is what lets a lost
   `config.db` be recovered by running `init` again. The password is 32 characters from
   `[A-Za-z0-9]` from the OS random source, so it needs no quoting in SQL or a URL; the server
   stores it as `scram-sha-256`.
3. **Create the database** if missing: `CREATE DATABASE "<db>" OWNER "<user>"`. If it exists
   and is owned by someone else, `ALTER DATABASE … OWNER TO` only when `public` has no tables;
   otherwise stop and name the owner. `postgres` and template databases are always refused.
4. **Enable extensions** in that database: `CREATE EXTENSION IF NOT EXISTS timescaledb`, then
   `timescaledb_toolkit` if available. If Toolkit is missing, print that stats_agg and rollup
   will be unavailable and continue.
5. **Test the new login over TCP**, as the daemon will connect. A `pg_hba.conf` refusal
   (SQLSTATE `28000`, or `28P01` for a password failure) is answered with the file's path
   (`SHOW hba_file`, read on the admin connection) and the line to add:
   `host  "<db>"  "<user>"  127.0.0.1/32  scram-sha-256` (`::1/128` for IPv6 loopback,
   `samehost` for `localhost`, `samenet` for a remote server). The file is not edited. RHEL-family
   defaults need this; Debian and Ubuntu do not.
6. **Write the URL** into `config.db` through `config_admin::apply(Change::PutWeatherDatabase)`,
   the code path the management API uses, after opening `config.db` with the configuration
   migrator (so it works before the daemon has ever started). The file and its WAL/SHM files
   are set to `0640`, matching `postinst`. When running as root and the directory belongs to
   another account, `config.db` is read and written by this binary re-run as that account
   (`setpriv`, `db _config-read`/`_config-save`), never by root: the account could otherwise
   plant a symlink there and have root write through it. If a re-run stops after step 2 has
   changed the login's password and the saved URL is for that login and database, the new URL
   is saved anyway, since the old one no longer works.
7. **Restart ModernWeather if it is running**: `systemctl try-restart modernweather` on systemd
   hosts, skipped with `--no-restart` or when systemd is absent (containers). The daemon reads
   `weather_database` only at start. The database server is never restarted.
8. **Print** the URL with the password redacted (`version::redact`), then the output of
   `db check`.

`--if-unconfigured` exits 0 before step 1 when `config.db` already has a `weather_database`
row. `--wait <duration>` retries the admin connection until it succeeds or the duration passes,
for containers that start before the database is ready.

Without `--admin-url`, when not root: stop with "run this with sudo on the database machine,
or give `--admin-url`".

### 4.4 Getting the admin connection

**`--admin-url`** (containers, Helm, remote servers): connect with sqlx. The password comes from
the URL, `--admin-password-file` or `PGPASSWORD`; the documentation only shows the last two,
so it never appears in a process listing.

**Local path** (no `--admin-url`, run as root on the database host — Debian/RPM and the
default `postgres` peer authentication): the parent process

1. generates the password (§4.3 step 2);
2. runs `runuser -u postgres -- /proc/self/exe db _local-provision --database … --user …`, giving
   it the password on stdin;
3. reads the child's step reports from stdout (one JSON object per line) and prints them.

The child, now the `postgres` OS user, connects with sqlx over the local socket
(`/var/run/postgresql`, or `PGHOST` if set) and runs steps 1–4 through `mw_store::provision`,
then exits. The parent, still root, runs steps 5–8. Changing user inside an async runtime is not
safe, which is why this is a separate process; both halves use the same Rust code and get real
SQLSTATEs, so the error handling of §4.3 applies unchanged.

### 4.5 `db check`

Connects with the configured URL (or `--url`) and prints one line per check, ✅ or ❌, with the
fix beside each ❌:

- server reachable
- PostgreSQL version
- TimescaleDB version, and Community rather than Apache-only edition
- TimescaleDB preloaded
- Toolkit present (a missing Toolkit is reported but is not a ❌)
- the login owns the database
- schema state against `WEATHER_MIGRATOR`: current / N pending / newer than this binary /
  tables without a migration record

Exits non-zero on any ❌. It replaces the Go tool's `status` and `test` and is the first thing
to ask for in a support thread.

### 4.6 Not ported from the Go tool

- `pg_hba.conf` editing — §4.3 step 5 prints the line instead.
- Setting a password on the `postgres` superuser.
- Interactive prompts — every input is a flag with a working default.
- `--reprovision` (drop and recreate) — too destructive for a provisioning command.

The Go provisioner is removed from the Go tree's release once B1 ships.

## 5. Part C — no database step on Compose and Helm

Both run `db init --if-unconfigured` once before the daemon. The daemon finds a URL on its first
start, connects as its own non-superuser login, and migrates (Part A).

### 5.1 Helm

When `timescaledb.enabled`, `templates/deployment.yaml` gets an init container:

- the same ModernWeather image, with the main container's `securityContext` (non-root,
  read-only root filesystem, no capabilities). It installs nothing; it runs the binary already in
  the image. This satisfies the namespace's `restricted` Pod Security, which an earlier Alpine
  init container violated (see the comment in `deployment.yaml`; that comment is updated to
  describe this container);
- `args: [db, init, --if-unconfigured, --config, <configPath>, --admin-url,
  postgres://postgres@<timescaledb service>:5432/postgres, --wait, 5m]`;
- `PGPASSWORD` from `timescaledb.auth.existingSecret` / `secretKey`, which the sub-chart
  already requires;
- the configuration PVC mounted at the daemon's path.

The `values.yaml` note "the chart cannot write the daemon's configuration database" is removed.
With `timescaledb.enabled: false` there is no init container; the user sets the URL in the
management UI or runs `db init --admin-url` against the external server.

### 5.2 Docker Compose

`packaging/docker/compose.yaml`, attached to each release. Four services:

| Service | Image | Does | Starts after |
|---|---|---|---|
| `secret` | ModernWeather | `db _make-secret /secrets/pg_admin` into the `secrets` volume | — |
| `db` | `timescale/timescaledb-ha:pg17` | PostgreSQL + TimescaleDB + Toolkit; `POSTGRES_PASSWORD_FILE=/secrets/pg_admin`; port **not** published; memory sized explicitly (below) | `secret` completed |
| `db-init` | ModernWeather | `db init --if-unconfigured --admin-url postgres://postgres@db/postgres --admin-password-file /secrets/pg_admin` | `db` healthy (`pg_isready`) |
| `modernweather` | ModernWeather | the daemon; public port published, management port on `127.0.0.1` only | `db-init` completed successfully |

The password file must be readable by two different users: the `-ha` image's `postgres` (uid
1000) and ModernWeather (uid 65532). `secret` runs as `user: "1000:65532"` and `_make-secret`
creates the file with mode `0640`, so `db` reads it as owner and `db-init` through the group.
C2 confirms both uids against the images.

The user runs `docker compose up` and claims the instance with the one-time code the daemon
prints. On later starts `secret` and `db-init` do nothing.

**Database-only file.** `packaging/docker/compose.database.yaml`, also attached to each release,
holds just `secret` and `db` for the Raspberry Pi layouts (§6). It differs from `compose.yaml` in
two ways: the admin password file is a bind mount (`./secrets/pg_admin`) so `db init` on the host
can read it, and port 5432 is published (on `127.0.0.1` by default; the two-Pi guide says which
line to change to reach it from the station Pi). The station Pi needs the password file once, for
`db init`; the guide copies it with `scp` and deletes the copy afterwards.

**Database memory.** Without limits the `-ha` image tunes itself for the whole host; the homelab
database got a 6 GB `shared_buffers` that way. `compose.yaml` sets a container memory limit and
the image's tuning inputs (`TS_TUNE_MEMORY`, and the CPU count) to a default suitable for a small
machine (1 GB), with a comment saying how to raise it. The variable names are checked against the
image when C2 is built.

## 6. Sizing

Measured on the homelab database, 2026-12-04: 13 months of history, 3 stations, about 24,000
readings a day in total.

| Measure | Value |
|---|---|
| Readings table | 18 M rows; 1.76 GB (compressed history 988 MB, from 19 GB uncompressed) |
| Continuous aggregates | 780 MB |
| Whole database | 3.5 GB; 11 GB on the volume including WAL |
| Database CPU | idle (9 millicores; load average 0.08 on 12 cores) |
| Database memory | dominated by the cache it is given; ~0.3 GB outside `shared_buffers` |
| Daemon | 10 MiB memory, 15 millicores |

User guidance derived from this:

- **Disk:** about 1.2 GB per station per year at this reading rate, plus headroom for WAL and
  for aggregate rebuilds.
- **Memory:** a database with about 1 GB of cache serves a home station well. The daemon itself
  fits anywhere.
- **Raspberry Pi:** three layouts, all using a USB SSD for the database rather than the SD
  card (continuous writes wear SD cards out):
  - **One Pi** — a Pi 4 or Pi 5 with 4 GB or more on a 64-bit OS runs both (2 GB works if little
    else runs).
  - **Two Pis** — a Pi 4/5 (64-bit, 4 GB+) runs only the database; the other Pi, any model,
    runs ModernWeather and the station. The station Pi can then be small, and a database
    problem cannot take the station down with it.
  - **Pi plus another machine** — Pi Zero, Pi 1–3, 1 GB models and 32-bit systems run only
    ModernWeather and keep the database on an existing computer or server.

## 7. TimescaleDB requirements and install methods

### 7.1 Requirements

- **PostgreSQL 17+** and **TimescaleDB 2.31.0+** (`mw_store::version`,
  `ci/sql/assert-timescaledb-version.sql`).
- **TimescaleDB Community edition**, from Timescale's repository or image. The schema uses
  compression and continuous aggregates, which the Apache-licensed builds lack. That rules out
  `timescaledb-2-oss-postgresql-*`, the image's `-oss` tags, and distribution packages
  (Debian's `postgresql-NN-timescaledb` is Apache-only and is 2.19.3 in trixie).
- **TimescaleDB Toolkit**: recommended, not required.
- **A 64-bit machine for the database.** Timescale publishes no 32-bit ARM builds.

### 7.2 Method by install type

| Install | ModernWeather from | Database from | Database setup |
|---|---|---|---|
| Raspberry Pi — one Pi | our `.deb` | `compose.database.yaml` on the same Pi | `sudo modernweather db init --admin-url … --admin-password-file …` |
| Raspberry Pi — two Pis | our `.deb` on the station Pi | `compose.database.yaml` on the database Pi | the same command on the station Pi, pointing at the database Pi |
| Debian / Ubuntu | our `.deb` | Timescale's apt repository | `sudo modernweather db init` |
| RHEL / Rocky / Fedora | our `.rpm` | Timescale's yum repository | `sudo modernweather db init`, plus the `pg_hba.conf` line it prints |
| Docker Compose | our image | the `-ha` image | none |
| Helm | our image | the chart's TimescaleDB sub-chart | none |
| An existing database | any | the user's | create an empty database and login, paste the URL in the UI, run `db check` |

On the Pi, the daemon runs from the package because it talks directly to a USB or serial station
under systemd; only the database is in Docker, which avoids the unconfirmed arm64 apt builds
(§7.3). The repository commands for Debian and RHEL follow Timescale's self-hosted install guide
(<https://www.tigerdata.com/docs/self-hosted/latest/install/installation-linux>), with
PostgreSQL 17, and are re-checked against it at each release.

### 7.3 Package availability (checked 2026-12-04)

- **Docker:** `timescale/timescaledb-ha:pg17` is published for amd64 and arm64; current release
  `pg17.12-ts2.32.2`. The `-oss` tags must not be used.
- **Toolkit:** `timescaledb-toolkit-postgresql-17` 1.30.0 is in Timescale's apt repository for
  Debian bookworm and trixie (amd64, arm64) and Ubuntu 26.04 (amd64).
- **TimescaleDB on arm64 apt:** a 2.31+ build is not confirmed; the newest arm64 build found was
  2.25.1 for Ubuntu 24.04. The Debian guide has the user check the version before installing.
- **Debian's own package:** Apache-only, 2.19.3. Not usable.

## 8. Why the packages do not install PostgreSQL

A `Depends:` on `timescaledb-2-postgresql-17` would make our package uninstallable without a
third-party repository, would install a database server on satellites and Raspberry Pis that
should not run one (D-44), and would make PostgreSQL's major version our decision instead of the
operator's. `Suggests:` is the most we add.

## 9. Part D — setup from the management UI (next spec)

A "set it up for me" option on **Data storage → Database**: the user gives the server address
and the admin password once; a new management API endpoint runs `mw_store::provision` in the
daemon, stores only the resulting application URL, discards the admin password, and the running
daemon picks up the URL as it does for any save from that page. It serves users with an admin
URL but no terminal on the ModernWeather machine (a remote or hosted database).

It is specified separately in `docs/database-setup-ui.md`, because it adds an endpoint that
accepts a superuser credential and needs its own security review. This design's only obligation
to it is §4.1: the provisioning steps live in `mw_store::provision`, report step-by-step
progress, and do not depend on the CLI.

## 10. User documentation

- **`INSTALL.md`** at the repository root: an index. A short table of install types, Raspberry
  Pi first, one line each on who it suits, each linking to its guide. It also holds what all
  guides share: the requirements of §7.1 in plain words, sizing from §6, "already have a
  database?", and `modernweather db check` as the first troubleshooting step.
- **One guide per install type**, each complete on its own, covering ModernWeather *and* its
  database, from nothing to claiming the instance:
  `docs/install-raspberry-pi.md`, `docs/install-debian.md`, `docs/install-rhel.md`,
  `docs/install-docker-compose.md`, `docs/install-helm.md`.
  Each has: what you need, numbered copy-paste steps, how to tell it worked, a troubleshooting
  section with error text taken from the code, and upgrading (the daemon updates the schema
  itself; back up first, linking `docs/backup-and-restore.md`).
- **Readers** are home weather-station owners: comfortable typing given commands, not database
  administrators. Plain English, no unexplained database terms, no marketing words.
- **Every command is run on a clean host** (container or VM) before it is documented. Passwords
  never appear on a command line. No placeholders or "coming soon".
- **Links:** README → INSTALL.md; the deb `postinst` and rpm `postinstall.sh` messages
  ("Next: set up the database — see INSTALL.md"); the daemon's log line when no
  `weather_database` row exists.

## 11. Decision changes (to record in DESIGN.md)

- **D-40, amended:** the TimescaleDB provisioner is ported to Rust as `modernweather db`, and the
  Go one is retired. The emulators stay in Go, for the reason D-40 gives.
- **D-8, clarified:** the daemon applies the weather migrations it embeds, in `db:postgres`, after
  the version assertion and before the pool is returned. A database ahead of the binary, or one
  with tables but no migration record, is refused.
- **New:** the application login owns its database and is not a superuser. `db init` is the only
  superuser step.

## 12. Testing

| Area | Verified by |
|---|---|
| Part A | `mw-store` database tests, one per row of §3.3: empty, current, one pending, newer than the binary, checksum mismatch, tables without a record, two concurrent connects |
| `db init --admin-url` | integration tests against the `-ha` image: fresh run; second run; run after deleting `config.db`; run against a non-empty database owned by another login (refused); `--if-unconfigured` with a row present (no-op) |
| Local path | a Debian container with the PGDG and Timescale packages: `sudo modernweather db init` end to end |
| `db check` | the Part A fixtures, plus an Apache-only build and a non-preloaded TimescaleDB |
| Helm | `helm install` into a clean namespace with `restricted` Pod Security reaches `writer:timescale` `Running` with no UI step |
| Compose | `docker compose up` on a clean host reaches the same state; a second `up` changes nothing |
| Pi layouts | one-Pi and two-Pi setups on arm64 (two containers or VMs for two Pis): `compose.database.yaml` plus the `.deb` and `db init --admin-url` reach `writer:timescale` `Running` |
| Docs | every command in INSTALL.md and the five guides run on a clean host |

## 13. Work items

| # | Item | Depends on |
|---|---|---|
| A1 | `WEATHER_MIGRATOR`, the pre-run inspection, the migrate step and refusals in `db:postgres` | — |
| B1 | `mw_store::provision` and `db init --admin-url` | A1 |
| B2 | the local path: `db _local-provision` via `runuser` | B1 |
| B3 | `db check` | A1 |
| C1 | Helm init container and `values.yaml`/`deployment.yaml` comments | B1 |
| C2 | `compose.yaml`, `compose.database.yaml` and `db _make-secret` | B1 |
| C3 | `INSTALL.md`, the five install guides, README and post-install links, daemon log line | A1–C2 |
| C4 | DESIGN.md entries (§11) | A1, B1 |
| — | Retire the Go provisioner from the Go tree's release | B1 |
| D | management UI setup — separate spec, `docs/database-setup-ui.md` | B1 |

A1 goes first: without it, every other path still ends with an empty database.
