# Installing ModernWeather on Debian or Ubuntu

This guide installs ModernWeather and its database on one Debian or Ubuntu machine. For other
setups, see [INSTALL.md](../INSTALL.md).

## What you need

- Debian 12 or 13, or Ubuntu 24.04 or 26.04, 64-bit.
- An account that can use `sudo`.
- Enough disk and memory for the database: see "How big" in [INSTALL.md](../INSTALL.md#how-big).

## Steps

### 1. Install the database

ModernWeather stores its readings in PostgreSQL with TimescaleDB. Both come from their makers'
own package repositories, because the copies in Debian's and Ubuntu's repositories are too old
or lack features ModernWeather uses.

Add the two repositories:

```bash
sudo apt update
sudo apt install -y gnupg postgresql-common apt-transport-https lsb-release wget curl ca-certificates
sudo /usr/share/postgresql-common/pgdg/apt.postgresql.org.sh -y
echo "deb https://packagecloud.io/timescale/timescaledb/$(. /etc/os-release && echo "$ID")/ $(lsb_release -cs) main" \
  | sudo tee /etc/apt/sources.list.d/timescaledb.list
wget -qO- https://packagecloud.io/timescale/timescaledb/gpgkey \
  | sudo gpg --dearmor -o /etc/apt/trusted.gpg.d/timescaledb.gpg
sudo apt update
```

**On a 64-bit ARM machine** (`uname -m` prints `aarch64`), check first that Timescale has a
new enough build for your system:

```bash
apt-cache policy timescaledb-2-postgresql-17
```

The `Candidate:` line must be 2.31 or newer. If it is older, or says `(none)`, use the Docker
database from the [Raspberry Pi guide](install-raspberry-pi.md) instead; it works on any 64-bit
ARM machine.

Install the database and set it up for this machine's memory:

```bash
sudo apt install -y postgresql-17 timescaledb-2-postgresql-17 timescaledb-toolkit-postgresql-17
sudo timescaledb-tune --quiet --yes --pg-config /usr/lib/postgresql/17/bin/pg_config
sudo systemctl restart postgresql
```

### 2. Install ModernWeather

This finds the newest release and the right package for your machine:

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

### 3. Set up ModernWeather's database

```bash
sudo modernweather db init
```

It prints one line per step, and every line should start with ✅:

```
✅ Database server: PostgreSQL 17.12 (Debian 17.12-1.pgdg12+1), TimescaleDB 2.32.2
✅ Login: Login 'modernweather' created
✅ Database: Database 'modernweather' created
✅ TimescaleDB: TimescaleDB and TimescaleDB Toolkit enabled
✅ Connection test: ModernWeather's login connected to 127.0.0.1
✅ Saved in /var/lib/modernweather/config.db: ModernWeather will connect to postgres://modernweather:***@127.0.0.1:5432/modernweather?sslmode=prefer
```

It then runs `modernweather db check` for you (see "Check that it worked" below).

What it did:

- created a database login and a database, both called `modernweather`;
- made a random password for that login and saved it where ModernWeather reads it, so you
  never see or type it;
- restarted ModernWeather if it was already running.

Running it again is safe: it gives the login a new password and changes nothing else.

### 4. Start ModernWeather and sign in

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

Open `http://localhost:8081/` and enter the code. You will create your administrator account.

**If this machine has no screen**, reach that page from your own computer through SSH. Find the
machine's address with `hostname -I` (the first address it prints), then run this on your own
computer and keep it open:

```bash
ssh -L 8081:localhost:8081 <your-user>@<machine-address>
```

Now open `http://localhost:8081/` on your own computer. After you have signed in, you can make
the admin page reachable from your home network: set **System → Advanced → Admin address** to
`0.0.0.0`.

If the setup code has scrolled away, make a new one:

```bash
sudo -u modernweather modernweather reset-setup-token --config /var/lib/modernweather/config.db
```

## Check that it worked

```bash
sudo modernweather db check
```

Every line should start with ✅. Once ModernWeather has started, the last line reads
`✅ Weather tables: Up to date`.

## Using another database server

If PostgreSQL with TimescaleDB already runs on another machine, skip step 1. In step 3, tell
`db init` where that server is and give it the password of the server's `postgres` user in a
file, so the password is never typed on a command line:

```bash
nano pg_admin          # type the postgres password on the first line, save, and exit
sudo modernweather db init --admin-url postgres://postgres@<database-address>/postgres \
  --admin-password-file pg_admin
rm pg_admin
```

`<database-address>` is the database machine's address (run `hostname -I` on it). ModernWeather
does not keep the `postgres` password: it creates its own login with its own password, as above.

If ModernWeather must reach the database by a different address than the one you used in
`--admin-url` (for example, a name that only works on your home network), add
`--host <that address>`. It is the address saved for ModernWeather to use.

The database server must accept connections from this machine. If `db init` says the server
refused the login, see Troubleshooting.

## Troubleshooting

Start with `sudo modernweather db check`. Each ❌ line says what is wrong and the line under it,
starting `Fix:`, says what to do. The common ones:

**`❌ Database server: TimescaleDB is not installed on this server.`**
The database server has no TimescaleDB. Do step 1 again, and check that
`apt-cache policy timescaledb-2-postgresql-17` shows Timescale's repository.

**`❌ Database server: TimescaleDB is installed but not loaded.`**
TimescaleDB is installed, but PostgreSQL was not told to load it. Run
`sudo timescaledb-tune --quiet --yes --pg-config /usr/lib/postgresql/17/bin/pg_config`, then
`sudo systemctl restart postgresql`, then `sudo modernweather db init` again.

**`❌ Database server: This TimescaleDB is the Apache-only edition, …`**
The TimescaleDB installed is the cut-down edition from Debian's or Ubuntu's own repository.
Remove it (`sudo apt remove postgresql-17-timescaledb`) and install
`timescaledb-2-postgresql-17` from Timescale's repository as in step 1.

**`❌ Database server: The password for the admin login was not accepted.`**
With `--admin-password-file`, the password in that file is wrong. Check that the file holds only
the `postgres` user's password, on the first line.

**`❌ Database server: Could not reach the database server: …`**
ModernWeather cannot connect. On this machine, check that PostgreSQL is running:
`sudo systemctl status postgresql`. For another server, check the address, that PostgreSQL
there listens on the network (its `listen_addresses` setting), and that no firewall is in the
way.

**`❌ Database: Database 'modernweather' already exists, belongs to '…' and has … table(s) in it.`**
ModernWeather only sets up an empty database, so it will not take over one that already holds
tables. If that is an old ModernWeather database, keep using it: enter its address on the
**Storage → Weather database** page. Otherwise choose another name with `--database`, for
example `sudo modernweather db init --database weather`.

**`❌ Login: 'modernweather' is a superuser. ModernWeather's login must not be one.`**
A login called `modernweather` already exists with full rights over the database server.
ModernWeather will not run with those. Choose another name with `--user`, for example
`sudo modernweather db init --user mw`.

**`❌ Connection test: The database server refused ModernWeather's login.`**
The database server does not let ModernWeather's login connect. The `Fix:` line names a file and
gives one line to add to it. Open the file with `sudo nano <file>`, paste the line above the
first line that starts with `host`, save, then run `sudo systemctl reload postgresql` and
`sudo modernweather db init` again.

## Upgrading

Back up first: see [backup-and-restore.md](backup-and-restore.md).

Download the new release's package with step 2's commands and install it the same way. The
package restarts ModernWeather, which updates its own tables in the database as it starts.
