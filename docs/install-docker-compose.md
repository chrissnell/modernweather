# Installing ModernWeather with Docker Compose

This guide runs ModernWeather and its database in Docker on one machine. There is no database
step: the first start sets everything up. For other setups, see [INSTALL.md](../INSTALL.md).

## What you need

- Docker with Compose. `docker compose version` should print a version; if it does not, install
  Docker from <https://docs.docker.com/engine/install/>.
- A 64-bit machine. (`uname -m` prints `x86_64` or `aarch64`.)
- 1.5 GB of free memory, and the disk from "How big" in [INSTALL.md](../INSTALL.md#how-big).

## Steps

### 1. Download and start

```bash
mkdir modernweather && cd modernweather
curl -fLO https://github.com/chrissnell/modernweather/releases/latest/download/compose.yaml
docker compose up -d
```

The first start downloads the images and takes a few minutes. Later starts take seconds.

### 2. Get the setup code

```bash
docker compose logs modernweather | grep -A7 'not set up yet'
```

It shows a one-time setup code, like this:

```
 ModernWeather is not set up yet.

 Open  http://bb318e3fd192:8081/  and enter this one-time setup code:

     BSNF-3A5S-F7RG-53DF-TS03-VX1N-PKHQ-HK08-7QW2-CZBT-WJKQ-GTFF-S400
```

Ignore the address in that message: it is the container's own name. Use the next step's
address instead.

If nothing is shown yet, wait a minute and try again. If the code has scrolled away, make a
new one:

```bash
docker compose exec modernweather /usr/local/bin/modernweather reset-setup-token \
  --config /var/lib/modernweather/config.db
```

### 3. Sign in

Find this machine's address with `hostname -I` (the first address it prints). On any computer on
your home network, open `http://<machine-address>:8081/` and enter the code. You will create
your administrator account.

### 4. Keep the admin page reachable

**Do this before you leave the admin page.** Go to **System → Advanced**, set
**Admin address** to `0.0.0.0`, and save. Then:

```bash
docker compose restart modernweather
```

Without this, the admin page stops answering on port 8081 once your account exists: inside its
container it would listen only to itself. `0.0.0.0` lets Docker pass the port through. The
admin page still asks for your password.

Port 8081 is for your home network only. Do not forward it from your router to the internet.
Port 8080 is your public weather website; forward that one if you want the site public.

## What it set up

`compose.yaml` runs four services:

| Service | What it does |
|---|---|
| `secret` | On the first start, makes a random password for the database's administrator and stores it in a Docker volume. Then it stops. |
| `db` | The database: PostgreSQL with TimescaleDB. Only the other services can reach it. |
| `db-init` | On the first start, creates ModernWeather's own database and login and saves the connection. On later starts it sees that this is done and stops at once. |
| `modernweather` | ModernWeather itself: the website on port 8080, the admin page on 8081. |

You never see or type a database password. Your data is in three Docker volumes: `secrets`,
`db` (the readings) and `data` (ModernWeather's settings).

## How much memory

The database is given 1 GB of memory, set by two lines in `compose.yaml`:

```yaml
      TS_TUNE_MEMORY: 1GB
    mem_limit: 1g
```

That suits a home station. The database reads `TS_TUNE_MEMORY` only on its very first start,
so to give it more later, raise `mem_limit` (for example to `2g`), run `docker compose up -d`,
then:

```bash
docker compose exec db timescaledb-tune --yes --quiet --memory=2GB \
  --conf-path=/home/postgres/pgdata/data/postgresql.conf
docker compose restart db
```

## Check that it worked

```bash
docker compose run --rm --no-deps db-init db check
```

Every line should start with ✅:

```
✅ Server reachable: db:5432/modernweather, as 'modernweather'
✅ PostgreSQL: 17.12 (Ubuntu 17.12-1.pgdg22.04+1)
✅ TimescaleDB: 2.32.2, Community edition
✅ TimescaleDB loaded: Loaded when the server starts
✅ TimescaleDB Toolkit: Installed
✅ Login owns the database: 'modernweather' owns 'modernweather'
✅ Weather tables: Up to date (12 updates applied)
```

## Troubleshooting

**`docker compose ps -a` shows `db-init` exited with code 1.** Read what it said:

```bash
docker compose logs db-init
```

Each ❌ line says what is wrong, and the line under it, starting `Fix:`, says what to do. The
ones you may see here:

- **`❌ Database server: Could not reach the database server: …`** The database did not start
  in time. Run `docker compose up -d` again.
- **`❌ Database server: The password for the admin login was not accepted.`** The database
  was created with a different password than the one in the `secrets` volume, which happens if
  the `secrets` volume was deleted and the `db` volume was kept. Put the old `secrets` volume
  back, or, if this is a new install with no readings yet, start again from nothing with
  `docker compose down -v` and `docker compose up -d`. **`down -v` deletes all your data.**

**`Bind for 0.0.0.0:8080 failed: port is already allocated`.** Something else on this machine
uses port 8080 (or 8081). Change the left-hand number in `compose.yaml`'s `ports:` lines, for
example `"8090:8080"`, and use that number in the address instead.

**The admin page does not answer after you signed in.** Step 4 was missed, so the admin page
listens only inside its container. Open a way in with a small helper container that shares
ModernWeather's network and passes port 8081 through:

```bash
MW=$(docker compose ps -q modernweather)
docker run -d --rm --name mw-admin --network container:$MW alpine/socat \
  TCP-LISTEN:8081,bind=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' $MW),fork,reuseaddr \
  TCP:127.0.0.1:8081
```

Open `http://<machine-address>:8081/` again, sign in, and do step 4. The restart in step 4
also stops the helper. Then remove its image: `docker rmi alpine/socat`.

## Upgrading

Back up first: see [backup-and-restore.md](backup-and-restore.md).

Each release's `compose.yaml` names that release's version. To move to a new release, download
its `compose.yaml` over the old one, then:

```bash
docker compose pull
docker compose up -d
```

ModernWeather updates its own tables in the database as it starts.
