# Installing ModernWeather on a Raspberry Pi

This guide installs ModernWeather on the Raspberry Pi your weather station plugs into, and its
database on a Pi with a USB SSD. For other setups, see [INSTALL.md](../INSTALL.md).

## What you need

- A USB SSD for the database. Not the SD card: the database writes all the time, and that wears
  SD cards out.
- Pick one of these layouts:

| Layout | Pis | Suits you if |
|---|---|---|
| **One Pi** | A Pi 4 or Pi 5 with 4 GB of memory or more, on 64-bit Raspberry Pi OS. 2 GB works if little else runs on it. | you want one machine |
| **Two Pis** | A Pi 4 or Pi 5 (64-bit, 4 GB or more) runs only the database. The station Pi can be any model. | your station Pi is small, or you want a database problem never to stop the station |
| **Pi plus another computer** | Any Pi runs only ModernWeather. The database goes on a computer or server you already have. | your Pi is a Zero, a Pi 1 to 3, a 1 GB model, or runs 32-bit Raspberry Pi OS |

For **Pi plus another computer**, set up the database on the other computer with the
[Debian guide](install-debian.md) (its steps 1 and 3) or [Docker Compose](install-docker-compose.md),
or use one you already have ([INSTALL.md](../INSTALL.md#already-have-a-postgresql-database)).
Then follow Part 2 below with "Two Pis" in mind, using that computer as the database machine.

## Part 1: the database, on the 64-bit Pi

Do this on the Pi that will run the database: the only Pi for **One Pi**, the database Pi for
**Two Pis**.

### 1. Check that the Pi runs 64-bit

```bash
uname -m
```

It must print `aarch64`. If it prints `armv7l` or `armv6l`, this Pi runs 32-bit Raspberry Pi OS
and cannot run the database. Reinstall it with the 64-bit Raspberry Pi OS, or use the
**Pi plus another computer** layout.

### 2. Mount the SSD at `/mnt/ssd`

Plug in the SSD and mount it at `/mnt/ssd`, so that it is mounted again after every restart.
Raspberry Pi's own guide shows how:
<https://www.raspberrypi.com/documentation/computers/configuration.html#mount-a-storage-device>.

Check it is there: `df -h /mnt/ssd` should show the SSD's size.

### 3. Install Docker, keeping its files on the SSD

The database runs in Docker. Docker normally keeps everything on the SD card, so first tell it
to use the SSD:

```bash
sudo mkdir -p /etc/docker /mnt/ssd/docker
echo '{"data-root": "/mnt/ssd/docker"}' | sudo tee /etc/docker/daemon.json
```

Then install Docker with Docker's own installer:

```bash
curl -fsSL https://get.docker.com | sudo sh
```

Check that Docker uses the SSD. This must print `/mnt/ssd/docker`:

```bash
sudo docker info --format '{{.DockerRootDir}}'
```

### 4. Start the database

```bash
sudo mkdir -p /mnt/ssd/modernweather-db
cd /mnt/ssd/modernweather-db
sudo curl -fLO https://github.com/chrissnell/modernweather/releases/latest/download/compose.database.yaml
sudo docker compose -f compose.database.yaml up -d
```

The first start downloads the database (about 1 GB) and takes a few minutes. It also makes a
random password for the database's administrator and keeps it in
`/mnt/ssd/modernweather-db/secrets/pg_admin`. You will not need to type it.

Wait until the database says `healthy`:

```bash
sudo docker compose -f compose.database.yaml ps
```

## Part 2: ModernWeather, on the station Pi

Do this on the Pi the station plugs into: the same Pi for **One Pi**, the other Pi for
**Two Pis**.

### 5. Install ModernWeather

This finds the newest release and the right package for your Pi:

```bash
VERSION=$(curl -fsSL https://api.github.com/repos/chrissnell/modernweather/releases/latest \
  | sed -n 's/.*"tag_name": *"v\{0,1\}\([^"]*\)".*/\1/p')
case "$(uname -m)" in
  x86_64)  LABEL=linux-amd64 ;;
  aarch64) LABEL=linux-arm64 ;;
  armv7l)  LABEL=linux-armv7 ;;
  armv6l)  LABEL=linux-armv6 ;;
esac
curl -fLO "https://github.com/chrissnell/modernweather/releases/download/v${VERSION}/modernweather_${VERSION}_${LABEL}.deb"
sudo apt install "./modernweather_${VERSION}_${LABEL}.deb"
```

### 6. Connect ModernWeather to the database

**One Pi:**

```bash
sudo modernweather db init --admin-url postgres://postgres@127.0.0.1/postgres \
  --admin-password-file /mnt/ssd/modernweather-db/secrets/pg_admin
```

**Two Pis:** first let the station Pi reach the database. On the **database Pi**, open
`/mnt/ssd/modernweather-db/compose.database.yaml` with `sudo nano`, change the line

```yaml
      - "127.0.0.1:5432:5432"
```

to

```yaml
      - "5432:5432"
```

save, and run `sudo docker compose -f compose.database.yaml up -d` again in that directory.
While you are on the database Pi, find its address with `hostname -I` (the first address it
prints).

Then, on the **station Pi**, copy the administrator password across, use it, and delete the copy,
with the database Pi's address in place of `<database-pi>`:

```bash
scp <your-user>@<database-pi>:/mnt/ssd/modernweather-db/secrets/pg_admin ~/pg_admin
sudo modernweather db init --admin-url postgres://postgres@<database-pi>/postgres \
  --admin-password-file ~/pg_admin
rm ~/pg_admin
```

If `scp` says permission denied, make a copy you can read on the database Pi first, and delete
it after copying:

```bash
# on the database Pi
sudo cp /mnt/ssd/modernweather-db/secrets/pg_admin ~/pg_admin && sudo chown $USER ~/pg_admin
# on the station Pi, then the scp above; afterwards, on the database Pi
rm ~/pg_admin
```

Either way, `db init` prints one line per step, and every line should start with ✅:

```
✅ Database server: PostgreSQL 17.12 (Ubuntu 17.12-1.pgdg22.04+1), TimescaleDB 2.32.2
✅ Login: Login 'modernweather' created
✅ Database: Database 'modernweather' created
✅ TimescaleDB: TimescaleDB and TimescaleDB Toolkit enabled
✅ Connection test: ModernWeather's login connected to 127.0.0.1
✅ Saved in /var/lib/modernweather/config.db: ModernWeather will connect to postgres://modernweather:***@127.0.0.1:5432/modernweather?sslmode=prefer
```

It created ModernWeather's own database and login, with a random password saved where
ModernWeather reads it. ModernWeather does not keep the administrator password.

### 7. Start ModernWeather and sign in

```bash
sudo systemctl enable --now modernweather
sudo journalctl -u modernweather | grep -A7 'not set up yet'
```

The second command shows a one-time setup code, like this:

```
 ModernWeather is not set up yet.

 Open  http://localhost:8081/  on this machine and enter this one-time
 setup code:

     BSNF-3A5S-F7RG-53DF-TS03-VX1N-PKHQ-HK08-7QW2-CZBT-WJKQ-GTFF-S400
```

The setup page answers only on the Pi itself. If the Pi has no screen, reach it from your own
computer through SSH. Find the station Pi's address with `hostname -I`, then run this on your own
computer and keep it open:

```bash
ssh -L 8081:localhost:8081 <your-user>@<station-pi>
```

Open `http://localhost:8081/` on your own computer, enter the code, and create your
administrator account. After that, you can make the admin page reachable from your home network:
set **System → Advanced → Admin address** to `0.0.0.0`.

If the setup code has scrolled away, make a new one:

```bash
sudo -u modernweather modernweather reset-setup-token --config /var/lib/modernweather/config.db
```

## Check that it worked

On the station Pi:

```bash
sudo modernweather db check
```

Every line should start with ✅. Once ModernWeather has started, the last line reads
`✅ Weather tables: Up to date`.

## Troubleshooting

Start with `sudo modernweather db check` on the station Pi. Each ❌ line says what is wrong and
the line under it, starting `Fix:`, says what to do. The common ones:

**`❌ Database server: Could not reach the database server: …`**
ModernWeather cannot connect to the database. Check, in this order:

- On the database Pi, the database is running and `healthy`:
  `sudo docker compose -f compose.database.yaml ps` in `/mnt/ssd/modernweather-db`.
- **Two Pis:** the `ports:` line was changed to `"5432:5432"` and `up -d` was run again
  afterwards. `sudo docker compose -f compose.database.yaml port db 5432` on the database Pi
  should print `0.0.0.0:5432`.
- **Two Pis:** the address in `--admin-url` is the database Pi's, from `hostname -I` on it.
- **Two Pis:** no firewall on the database Pi blocks port 5432. Raspberry Pi OS has none unless
  you added one; if you use `ufw`, run `sudo ufw allow from <station-pi> to any port 5432` on
  the database Pi.

**`❌ Database server: The password for the admin login was not accepted.`**
The file given to `--admin-password-file` is not the database's administrator password. Copy
`/mnt/ssd/modernweather-db/secrets/pg_admin` again, as in step 6.

**`❌ Database: Database 'modernweather' already exists, belongs to '…' and has … table(s) in it.`**
ModernWeather only sets up an empty database, so it will not take over one that already holds
tables. If that is an old ModernWeather database, keep using it: enter its address on the
**Storage → Weather database** page. Otherwise choose another name, for example by adding
`--database weather` to the `db init` command.

**`docker: permission denied`** (or `Got permission denied while trying to connect to the
Docker daemon`). Put `sudo` in front of the `docker` command, as this guide does.

## Upgrading

Back up first: see [backup-and-restore.md](backup-and-restore.md).

- **The database**, on the database Pi, in `/mnt/ssd/modernweather-db`:

  ```bash
  sudo docker compose -f compose.database.yaml pull
  sudo docker compose -f compose.database.yaml up -d
  ```

- **ModernWeather**, on the station Pi: download the new release's package with step 5's
  commands and install it the same way. The package restarts ModernWeather, which updates its
  own tables in the database as it starts.
