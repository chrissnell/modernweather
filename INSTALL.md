# Installing ModernWeather

ModernWeather collects readings from your weather station, stores them, and serves your
weather website. It stores readings in a database (PostgreSQL with TimescaleDB). Each guide
below sets up both ModernWeather and its database, from nothing to your first sign-in.

## Choose a guide

| Your setup | Guide | Suits you if |
|---|---|---|
| Raspberry Pi | [install-raspberry-pi.md](docs/install-raspberry-pi.md) | your station plugs into a Pi |
| Debian or Ubuntu | [install-debian.md](docs/install-debian.md) | you have a Debian or Ubuntu computer or server |
| Red Hat, Rocky or Alma Linux | [install-rhel.md](docs/install-rhel.md) | you have one of those on an Intel or AMD machine |
| Docker Compose | [install-docker-compose.md](docs/install-docker-compose.md) | you already use Docker |
| Kubernetes (Helm) | [install-helm.md](docs/install-helm.md) | you already run a Kubernetes cluster |

After installing, to see your station in Home Assistant, see
[docs/connect-home-assistant.md](docs/connect-home-assistant.md).

## What the database needs

- **PostgreSQL 17 or newer.**
- **TimescaleDB 2.31 or newer, the Community edition**, from Timescale's own package
  repository or Docker image. The copy in Debian's and Ubuntu's own repositories is a cut-down
  edition that lacks features ModernWeather uses, and so are Timescale's `-oss` packages and
  images. The guides install the right one.
- **TimescaleDB Toolkit**: recommended, not required.
- **A 64-bit machine for the database.** Timescale does not publish 32-bit ARM builds. Older
  and smaller Raspberry Pis can still run ModernWeather and keep the database elsewhere; the
  Raspberry Pi guide shows how.

## How big

Measured on a real install with three stations and 13 months of readings:

- **Disk:** about 1.2 GB per station per year, plus room to spare. Put the database on
  an SSD, not a Raspberry Pi's SD card: the database writes all the time, and that wears SD
  cards out.
- **Memory:** a database with about 1 GB of memory for its cache serves a home station well.
  ModernWeather itself needs very little.
- **Processor:** almost none. Any machine that can run the database is fast enough.

## Already have a PostgreSQL database?

If it meets the requirements above, you can use it. Either:

- let ModernWeather set itself up on it. Put the password of the database's `postgres` user in
  a file on its own line, then run this on the ModernWeather machine, with the database
  computer's address in place of `<database-address>`:

      sudo modernweather db init --admin-url postgres://postgres@<database-address>/postgres \
        --admin-password-file pg_admin

  Delete the file afterwards. ModernWeather makes its own login with its own password, and
  does not keep the `postgres` password. The Debian guide's "Another database server" section
  says more; or

- create an empty database and a login that owns it yourself, enter its address on
  ModernWeather's **Storage → Weather database** page, and run `sudo modernweather db check`.

## If something is wrong

Run this first, on the ModernWeather machine:

    sudo modernweather db check

It checks the database server, TimescaleDB, and ModernWeather's tables, and says what to fix
for anything marked ❌. Each guide's Troubleshooting section covers the common cases.
