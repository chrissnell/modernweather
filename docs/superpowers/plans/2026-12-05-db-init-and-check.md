# `modernweather db init` and `db check` — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One command creates ModernWeather's database and login and saves the connection (`sudo modernweather db init`, or `db init --admin-url …` for another server), and one command says what is wrong with a weather database and how to fix it (`db check`). Work items **B1, B2, B3** of `docs/database-provisioning.md`.

**Architecture:** Two new `mw-store` modules hold everything that talks to PostgreSQL: `provision` (steps 1–5 of spec §4.3, reporting each step as it finishes, shared later with the management UI's setup, `docs/database-setup-ui.md`) and `db_check` (the §4.5 checks, as a pure `assess` over facts gathered in one query). The binary gets a `db` command module that parses flags, obtains the admin connection (from `--admin-url`, or by re-running itself as the `postgres` OS user through `runuser`), writes the URL into `config.db` through `config_admin::apply`, restarts the service and prints results.

**Tech Stack:** Rust, sqlx 0.8 (PostgreSQL + SQLite), tokio (`process`), serde/serde_json, secrecy.

**Spec:** `docs/database-provisioning.md` §4 (Part B), §12 rows "`db init --admin-url`", "Local path", "`db check`". Plan 1 (`docs/superpowers/plans/2026-12-04-weather-schema-migrations.md`, merged as PR #93) built `mw_store::schema`, which this plan uses.

**This is plan 2 of 3.** Plan 3 covers C1–C4: Helm init container, Docker Compose (including the hidden `db _make-secret`, which belongs with Compose), install guides, post-install messages, the daemon's "no database configured" log line, DESIGN.md, and retiring the Go provisioner.

**Decisions this plan makes that the spec leaves open — say so in the PR description:**

1. **The child process reports on stderr, not stdout** (spec §4.4 says stdout). `ci/layers.toml`'s `no-stdout-logging` rule allows stdout writes in three named files only, and the sanctioned console writer, `mw_obs::console_banner`, writes to stderr. The parent reads the child's stderr; lines that are not JSON (for example `runuser`'s own errors) are shown as they are.
2. **`db init` grants the new login `pg_read_all_settings`.** `shared_preload_libraries` is hidden from ordinary logins, so without it `db check` cannot tell whether TimescaleDB is loaded. It is read-only access to server settings.
3. **`db init` refuses to use an existing superuser as ModernWeather's login.** `--user postgres` would otherwise reset the superuser's password.
4. **`db init` checks for the Apache-only TimescaleDB edition at step 1**, not only in `db check` (§7.1 makes Community edition a requirement).
5. **`--port` defaults to the `--admin-url` port when one is given**, as `--host` defaults to its host (spec: 5432 always). On the local path it is 5432.
6. **The `pg_hba.conf` line for a remote server uses `samenet`** instead of `127.0.0.1/32`, which only fits a local server.
7. **The `timescaledb`-missing hint** (deferred from plan 1) goes into `VersionError::TimescaleAbsent`'s message.

Known limitation, not addressed: `CREATE ROLE … PASSWORD '…'` sends the password in the statement text, so a server with `log_statement = 'ddl'` or `'all'` writes it to its log. The Go provisioner had the same property. sqlx's own statement logging is turned off for these connections.

---

## Before you start

**Branch and worktree** (several agents share the main checkout; never `git switch` there):

```bash
cd /Users/cjs/dev/modernweather
git fetch origin
git worktree add .claude/worktrees/db-commands -b store/db-commands origin/main
cd .claude/worktrees/db-commands
```

All paths below are relative to that worktree.

**A database for the database tests**, as in plan 1:

```bash
docker run -d --rm --name mw-db-tests -p 55432:5432 \
  -e POSTGRES_PASSWORD=mwtest timescale/timescaledb-ha:pg17
export PGHOST=127.0.0.1 PGPORT=55432 PGUSER=postgres PGPASSWORD=mwtest
```

**Facts about this codebase you need:**

- `crates/mw-store/tests/db.rs` tests are `#[tokio::test]` + `#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]`, and every one must be listed in `DECLARED` in `xtask/src/dbtests.rs` (checked by `cargo test -p xtask`). Each must call `touched(&pool, "<test name>")` on a pool whose database has an `observations` table. Plan 1 added helpers you will use: `url()`, `prepare(&[])` (the shared, migrated database), `connect_to(name)`, `scratch(name)`, `drop_scratch(pool, name)`, `state(&pool)`.
- `ci/layers.toml` rule `no-stdout-logging`: no print macros (or their names, even in comments) outside `crates/modernweather/src/args.rs`, `crates/mw-obs/src/stderr.rs` and `crates/mw-proto/build.rs`. Console output from commands goes through `mw_obs::console_banner(&[String])`, which writes lines to stderr.
- `anyhow` is allowed only in the `modernweather` crate. `mw-store` uses `thiserror` enums. `mw-store` source may not contain `unwrap_or_default`.
- The command line is hand-parsed in `crates/modernweather/src/args.rs` (no `clap`); `main.rs` dispatches on `args::Parsed`.
- `mw_store::ident::fill` reads `/dev/urandom`; it is `pub(crate)`.
- `config_admin::apply(&mut tx, &Change::PutWeatherDatabase(url))` inside a SQLite transaction is how the management API saves the URL (`crates/modernweather/src/admin.rs`); the daemon reads it only at start.
- Database names and login names are put into SQL as quoted identifiers, and the password as a literal, so `Target::new` only accepts `[a-z_][a-z0-9_]{0,62}` names and alphanumeric passwords.

## File map

| File | Change | Responsibility |
|---|---|---|
| `crates/mw-store/src/ident.rs` | modify | `alphanumeric(len)` password generator |
| `crates/mw-store/src/provision.rs` | create | `Target`, `Step`, `Report`, `Problem`, `Prepared`, `Stopped`, `ServerFacts`, `server_facts`, `prepare` (steps 1–4), `test_login` (step 5), `app_url`, `hba_line`, `describe` |
| `crates/mw-store/src/db_check.rs` | create | `Check`, `Status`, `assess`, `run` |
| `crates/mw-store/src/version.rs` | modify | `TimescaleAbsent` message hint |
| `crates/mw-store/src/lib.rs` | modify | declare `provision`, `db_check` |
| `crates/mw-store/tests/db.rs` | modify | six provisioning/check tests |
| `xtask/src/dbtests.rs` | modify | `DECLARED` |
| `crates/modernweather/src/args.rs` | modify | `db` subcommands, `DbCommand`, usage |
| `crates/modernweather/src/db/mod.rs` | create | dispatch, report rendering |
| `crates/modernweather/src/db/store.rs` | create | read/write the URL in `config.db`, ownership |
| `crates/modernweather/src/db/init.rs` | create | `db init` |
| `crates/modernweather/src/db/local.rs` | create | the `runuser` parent and the `_local-provision` child |
| `crates/modernweather/src/db/check.rs` | create | `db check` |
| `crates/modernweather/src/main.rs` | modify | `mod db;`, dispatch |
| `crates/modernweather/Cargo.toml` | modify | `serde`, `serde_json` as normal dependencies |
| `ci/db/local-provision/run.sh`, `inside.sh` | create | the §12 "Local path" end-to-end test |

---

### Task 1: A password generator

**Files:**
- Modify: `crates/mw-store/src/ident.rs`

- [ ] **Step 1: Write the failing tests**

Add to the `tests` module at the bottom of `ident.rs` (create `#[cfg(test)] mod tests { use super::*; }` if the file has none):

```rust
    #[test]
    fn a_password_is_the_length_asked_for_and_only_letters_and_digits() {
        let p = alphanumeric(32).expect("the kernel's random device is readable");
        assert_eq!(p.len(), 32);
        assert!(p.bytes().all(|b| b.is_ascii_alphanumeric()), "{p}");
    }

    #[test]
    fn two_passwords_differ() {
        assert_ne!(alphanumeric(32).ok(), alphanumeric(32).ok());
    }
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p mw-store --lib ident::`
Expected: compile error, `cannot find function alphanumeric`.

- [ ] **Step 3: Implement**

Add after `enrolment_token`:

```rust
/// `len` characters from `[A-Za-z0-9]`: a database password that needs no quoting in SQL
/// or in a URL (docs/database-provisioning.md §4.3 step 2).
pub fn alphanumeric(len: usize) -> Result<String, IdentError> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut out = String::with_capacity(len);
    let mut buf = [0u8; 64];
    while out.len() < len {
        fill(&mut buf)?;
        // 248 is 4 × 62; dropping bytes at or above it keeps every character equally likely.
        for b in buf.iter().filter(|b| **b < 248) {
            if out.len() == len {
                break;
            }
            out.push(char::from(ALPHABET[usize::from(*b % 62)]));
        }
    }
    Ok(out)
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test -p mw-store --lib ident::`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-store/src/ident.rs
git commit -m "store: generate alphanumeric database passwords"
```

---

### Task 2: Provisioning types, names, URL and `pg_hba.conf` line

**Files:**
- Create: `crates/mw-store/src/provision.rs`
- Modify: `crates/mw-store/src/lib.rs`

- [ ] **Step 1: Write the module with its types and failing tests**

Create `crates/mw-store/src/provision.rs`:

```rust
//! Creating the weather database and its login: steps 1–5 of `modernweather db init`
//! (docs/database-provisioning.md §4.3).
//!
//! Shared by `db init` and the management UI's setup (docs/database-setup-ui.md), so it knows
//! nothing about command lines, `config.db` or systemd. Each step reports as it finishes; a
//! failed step says what went wrong and how to fix it, and nothing after it runs. Every step
//! is safe to repeat.

use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize, Serialize};

/// Length of the generated application password.
pub const PASSWORD_LEN: usize = 32;

/// The steps, in order. The `snake_case` names are the management API's (setup-ui spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    CheckServer,
    CreateLogin,
    CreateDatabase,
    EnableExtensions,
    TestLogin,
}

/// One step's outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub step: Step,
    pub ok: bool,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

/// A failure as the operator reads it: what happened, and what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub detail: String,
    pub fix: Option<String>,
}

impl Problem {
    fn new(detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Problem {
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }
}

/// What steps 1–4 learn that step 5 needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prepared {
    /// `SHOW hba_file`, for the fix when the server refuses the new login.
    pub hba_file: Option<String>,
}

/// Setup stopped at this step; its report says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("database setup stopped at step {0:?}")]
pub struct Stopped(pub Step);

/// Why a [`Target`] was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error(
        "`{0}` cannot be used as a name: use up to 63 lower-case letters, digits and \
         underscores, starting with a letter or an underscore"
    )]
    Name(String),
    #[error("the password must be 16 or more letters and digits")]
    Password,
}

/// The database and login to create, and the login's password.
#[derive(Debug)]
pub struct Target {
    database: String,
    login: String,
    password: SecretString,
}

impl Target {
    /// Names and password go into SQL text, so only safe spellings are accepted.
    pub fn new(database: &str, login: &str, password: SecretString) -> Result<Self, NameError> {
        for name in [database, login] {
            if !valid_name(name) {
                return Err(NameError::Name(name.to_string()));
            }
        }
        let pw = password.expose_secret();
        if pw.len() < 16 || !pw.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(NameError::Password);
        }
        Ok(Target {
            database: database.to_string(),
            login: login.to_string(),
            password,
        })
    }

    pub fn database(&self) -> &str {
        &self.database
    }

    pub fn login(&self) -> &str {
        &self.login
    }

    pub fn password(&self) -> &SecretString {
        &self.password
    }
}

fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 63
        && matches!(bytes.next(), Some(b'a'..=b'z' | b'_'))
        && bytes.all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

/// The URL the daemon will use: the new login, over TCP, at `host:port`.
pub fn app_url(target: &Target, host: &str, port: u16, sslmode: &str) -> SecretString {
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    SecretString::from(format!(
        "postgres://{}:{}@{host}:{port}/{}?sslmode={sslmode}",
        target.login,
        target.password.expose_secret(),
        target.database
    ))
}

/// The `pg_hba.conf` line that lets the login in from where the daemon connects.
pub fn hba_line(target: &Target, host: &str) -> String {
    let local = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    let from = if local { "127.0.0.1/32" } else { "samenet" };
    format!(
        "host  {}  {}  {from}  scram-sha-256",
        target.database, target.login
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pw() -> SecretString {
        SecretString::from("abcdefghABCDEFGH12345678".to_string())
    }

    #[test]
    fn names_are_lower_case_identifiers_of_at_most_63_bytes() {
        assert!(Target::new("modernweather", "mw_app2", pw()).is_ok());
        assert!(Target::new("_x", "y", pw()).is_ok());
        for bad in ["", "Weather", "2db", "a-b", "a b", "a\"b", &"a".repeat(64)] {
            assert_eq!(
                Target::new(bad, "mw", pw()).err(),
                Some(NameError::Name(bad.to_string())),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_password_must_be_long_and_alphanumeric() {
        let short = SecretString::from("abc123".to_string());
        let quote = SecretString::from("abcdefghABCDEFGH'2345678".to_string());
        assert_eq!(Target::new("a", "b", short).err(), Some(NameError::Password));
        assert_eq!(Target::new("a", "b", quote).err(), Some(NameError::Password));
    }

    #[test]
    fn the_app_url_names_the_login_host_port_database_and_sslmode() {
        let t = Target::new("weather", "mw", pw()).expect("valid");
        assert_eq!(
            app_url(&t, "db", 5432, "prefer").expose_secret(),
            "postgres://mw:abcdefghABCDEFGH12345678@db:5432/weather?sslmode=prefer"
        );
        assert_eq!(
            app_url(&t, "::1", 5433, "require").expose_secret(),
            "postgres://mw:abcdefghABCDEFGH12345678@[::1]:5433/weather?sslmode=require"
        );
    }

    #[test]
    fn the_hba_line_fits_a_local_or_a_remote_server() {
        let t = Target::new("weather", "mw", pw()).expect("valid");
        assert_eq!(hba_line(&t, "127.0.0.1"), "host  weather  mw  127.0.0.1/32  scram-sha-256");
        assert_eq!(hba_line(&t, "localhost"), "host  weather  mw  127.0.0.1/32  scram-sha-256");
        assert_eq!(hba_line(&t, "192.168.1.20"), "host  weather  mw  samenet  scram-sha-256");
    }

    #[test]
    fn a_report_serialises_in_the_management_apis_shape() {
        let r = Report {
            step: Step::CheckServer,
            ok: true,
            detail: "PostgreSQL 17.6, TimescaleDB 2.32.2".into(),
            fix: None,
        };
        assert_eq!(
            serde_json::to_string(&r).expect("serialises"),
            r#"{"step":"check_server","ok":true,"detail":"PostgreSQL 17.6, TimescaleDB 2.32.2"}"#
        );
    }
}
```

`serde_json` is needed as a dev-dependency of `mw-store` for the last test. Add to `crates/mw-store/Cargo.toml` under `[dev-dependencies]`:

```toml
# `provision::Report`'s JSON is the management API's step shape (docs/database-setup-ui.md).
serde_json.workspace = true
```

Add to `crates/mw-store/src/lib.rs`, alphabetically after `peers`:

```rust
/// Creating the weather database and its login (`modernweather db init`, the UI's setup).
pub mod provision;
```

- [ ] **Step 2: Run the tests**

Run: `cargo test -p mw-store --lib provision::`
Expected: 5 passed. (These are pure functions, written with their tests; the failing-first step is the compile of the test module against the types.)

- [ ] **Step 3: Commit**

```bash
git add crates/mw-store/src/provision.rs crates/mw-store/src/lib.rs crates/mw-store/Cargo.toml
git commit -m "store: provisioning targets, reports and the application URL"
```

---

### Task 3: Server facts and the step 1 verdict

**Files:**
- Modify: `crates/mw-store/src/provision.rs`

- [ ] **Step 1: Write the failing tests**

Add to `provision.rs`'s `tests` module:

```rust
    fn healthy() -> ServerFacts {
        ServerFacts {
            server_version: "17.6".into(),
            pg_major: 17,
            database: "postgres".into(),
            timescale_available: Some("2.32.2".into()),
            timescale_installed: None,
            toolkit_available: true,
            toolkit_installed: false,
            preloaded: Some(true),
            license: Some("timescale".into()),
            login: "postgres".into(),
            superuser: true,
            owner: "postgres".into(),
        }
    }

    #[test]
    fn a_ready_server_passes_step_one_and_says_its_versions() {
        assert_eq!(
            assess_server(&healthy()),
            Ok("PostgreSQL 17.6, TimescaleDB 2.32.2".to_string())
        );
    }

    #[test]
    fn a_server_without_timescaledb_is_stopped_with_an_install_fix() {
        let f = ServerFacts { timescale_available: None, ..healthy() };
        let p = assess_server(&f).expect_err("refused");
        assert_eq!(p.detail, "TimescaleDB is not installed on this server.");
        assert!(p.fix.is_some_and(|f| f.contains("Timescale's repository")));
    }

    #[test]
    fn an_old_postgres_or_timescaledb_is_stopped() {
        let old_pg = ServerFacts { pg_major: 16, ..healthy() };
        assert!(assess_server(&old_pg).is_err());
        let old_ts = ServerFacts { timescale_available: Some("2.19.3".into()), ..healthy() };
        assert!(assess_server(&old_ts).is_err());
    }

    #[test]
    fn timescaledb_that_is_not_preloaded_is_stopped_with_the_tune_fix() {
        let f = ServerFacts { preloaded: Some(false), ..healthy() };
        assert_eq!(
            assess_server(&f),
            Err(Problem::new(
                "TimescaleDB is installed but not loaded.",
                "Run `sudo timescaledb-tune` on the database server and restart PostgreSQL, \
                 then try again."
            ))
        );
    }

    #[test]
    fn an_admin_login_that_cannot_read_settings_is_stopped() {
        let f = ServerFacts { preloaded: None, ..healthy() };
        let p = assess_server(&f).expect_err("refused");
        assert!(p.fix.is_some_and(|f| f.contains("superuser")));
    }

    #[test]
    fn the_apache_only_edition_is_stopped() {
        let f = ServerFacts { license: Some("apache".into()), ..healthy() };
        let p = assess_server(&f).expect_err("refused");
        assert!(p.detail.contains("Apache"), "{}", p.detail);
    }

    #[test]
    fn the_preload_setting_is_read_as_a_list() {
        assert!(preloads_timescale("timescaledb"));
        assert!(preloads_timescale("pg_stat_statements, timescaledb"));
        assert!(preloads_timescale("\"timescaledb\""));
        assert!(!preloads_timescale(""));
        assert!(!preloads_timescale("timescaledb_toolkit"));
    }
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p mw-store --lib provision::`
Expected: compile errors for `ServerFacts`, `assess_server`, `preloads_timescale`.

- [ ] **Step 3: Implement**

Add imports at the top of `provision.rs`:

```rust
use sqlx::{PgConnection, Row as _};

use crate::version::{self, Observed, VersionError};
```

Add after `hba_line`:

```rust
/// What one query learns about a server and the database the connection is on. Used by
/// step 1 here and by `db check` (`crate::db_check`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFacts {
    /// `server_version`, e.g. `17.6`.
    pub server_version: String,
    pub pg_major: u32,
    /// `current_database()`.
    pub database: String,
    /// The version `CREATE EXTENSION timescaledb` would install, if the server has it.
    pub timescale_available: Option<String>,
    /// The version installed in this database.
    pub timescale_installed: Option<String>,
    pub toolkit_available: bool,
    pub toolkit_installed: bool,
    /// Whether `shared_preload_libraries` names `timescaledb`; `None` when this login may not
    /// read the setting.
    pub preloaded: Option<bool>,
    /// `timescaledb.license`: `timescale` (Community) or `apache`; `None` when not loaded.
    pub license: Option<String>,
    /// `current_user`.
    pub login: String,
    pub superuser: bool,
    /// The owner of `current_database()`.
    pub owner: String,
}

/// Ask the server everything step 1 and `db check` need, in one round trip.
pub async fn server_facts(conn: &mut PgConnection) -> Result<ServerFacts, sqlx::Error> {
    let row = sqlx::query(
        "SELECT current_setting('server_version') AS server_version, \
                current_setting('server_version_num')::int / 10000 AS pg_major, \
                current_database()::text AS database, \
                (SELECT default_version FROM pg_available_extensions \
                  WHERE name = 'timescaledb') AS ts_available, \
                (SELECT extversion FROM pg_extension WHERE extname = 'timescaledb') \
                    AS ts_installed, \
                EXISTS (SELECT 1 FROM pg_available_extensions \
                         WHERE name = 'timescaledb_toolkit') AS toolkit_available, \
                EXISTS (SELECT 1 FROM pg_extension WHERE extname = 'timescaledb_toolkit') \
                    AS toolkit_installed, \
                (SELECT setting FROM pg_settings WHERE name = 'shared_preload_libraries') \
                    AS preload, \
                current_setting('timescaledb.license', true) AS license, \
                current_user::text AS login, \
                (SELECT rolsuper FROM pg_roles WHERE rolname = current_user) AS superuser, \
                (SELECT pg_get_userbyid(datdba)::text FROM pg_database \
                  WHERE datname = current_database()) AS owner",
    )
    .fetch_one(&mut *conn)
    .await?;
    let pg_major: i32 = row.try_get("pg_major")?;
    let preload: Option<String> = row.try_get("preload")?;
    let superuser: Option<bool> = row.try_get("superuser")?;
    Ok(ServerFacts {
        server_version: row.try_get("server_version")?,
        // `server_version_num / 10000` is never negative.
        pg_major: u32::try_from(pg_major).unwrap_or(0),
        database: row.try_get("database")?,
        timescale_available: row.try_get("ts_available")?,
        timescale_installed: row.try_get("ts_installed")?,
        toolkit_available: row.try_get("toolkit_available")?,
        toolkit_installed: row.try_get("toolkit_installed")?,
        preloaded: preload.as_deref().map(preloads_timescale),
        license: row.try_get("license")?,
        login: row.try_get("login")?,
        superuser: superuser == Some(true),
        owner: row.try_get("owner")?,
    })
}

/// Whether a `shared_preload_libraries` value names `timescaledb`.
pub(crate) fn preloads_timescale(setting: &str) -> bool {
    setting
        .split(',')
        .map(|s| s.trim().trim_matches('"'))
        .any(|s| s == "timescaledb")
}

/// Step 1's verdict: can ModernWeather's database be set up on this server?
fn assess_server(f: &ServerFacts) -> Result<String, Problem> {
    let observed = Observed::new(f.pg_major, f.timescale_available.as_deref(), f.toolkit_available);
    if let Err(e) = version::check(&observed) {
        return Err(match e {
            VersionError::TimescaleAbsent { .. } => Problem::new(
                "TimescaleDB is not installed on this server.",
                "Install TimescaleDB (Community edition, 2.31 or newer) from Timescale's \
                 repository or image, then try again.",
            ),
            VersionError::PostgresTooOld { .. } => {
                Problem::new(e.to_string(), "ModernWeather needs PostgreSQL 17 or newer.")
            }
            _ => Problem::new(
                e.to_string(),
                "Upgrade TimescaleDB to 2.31 or newer from Timescale's repository or image.",
            ),
        });
    }
    match f.preloaded {
        Some(true) => {}
        Some(false) => {
            return Err(Problem::new(
                "TimescaleDB is installed but not loaded.",
                "Run `sudo timescaledb-tune` on the database server and restart PostgreSQL, \
                 then try again.",
            ))
        }
        None => {
            return Err(Problem::new(
                "The admin login cannot read the server's settings.",
                "Connect as a superuser, such as postgres.",
            ))
        }
    }
    if f.license.as_deref() == Some("apache") {
        return Err(Problem::new(
            "This TimescaleDB is the Apache-only edition, which lacks the compression and \
             continuous aggregates ModernWeather uses.",
            "Install TimescaleDB from Timescale's own repository or image, not your \
             distribution's package or an -oss image.",
        ));
    }
    Ok(format!(
        "PostgreSQL {}, TimescaleDB {}",
        f.server_version,
        f.timescale_available.as_deref().unwrap_or("?")
    ))
}
```

`assess_server` is unused outside tests until Task 5; a `dead_code` warning until then is expected. Do not add `#[allow]`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p mw-store --lib provision::`
Expected: 12 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-store/src/provision.rs
git commit -m "store: step 1 of database setup decides whether the server is usable"
```

---

### Task 4: Turning sqlx errors into what to do

**Files:**
- Modify: `crates/mw-store/src/provision.rs`

- [ ] **Step 1: Write the failing tests**

```rust
    #[test]
    fn a_wrong_admin_password_points_at_the_password_file() {
        let p = problem_for(Some("28P01"), "password authentication failed", false, Who::Admin, "connect");
        assert_eq!(p.detail, "The password for the admin login was not accepted.");
        assert!(p.fix.is_some_and(|f| f.contains("--admin-password-file")));
    }

    #[test]
    fn a_wrong_app_password_says_to_run_init_again() {
        let p = problem_for(Some("28P01"), "password authentication failed", false, Who::App, "connect");
        assert!(p.fix.is_some_and(|f| f.contains("db init")));
    }

    #[test]
    fn a_missing_privilege_asks_for_a_superuser() {
        let p = problem_for(Some("42501"), "permission denied to create role", false, Who::Admin, "create the login");
        assert!(p.detail.contains("create the login"), "{}", p.detail);
        assert!(p.fix.is_some_and(|f| f.contains("superuser")));
    }

    #[test]
    fn an_unreachable_server_gets_the_network_fix() {
        let e = sqlx::Error::Io(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "refused"));
        let p = describe(&e, Who::Admin, "connect");
        assert!(p.detail.starts_with("Could not reach the database server"), "{}", p.detail);
        assert!(p.fix.is_some_and(|f| f.contains("listen_addresses")));
    }

    #[test]
    fn anything_else_is_reported_with_the_servers_words_and_no_fix() {
        let p = problem_for(Some("XX000"), "internal error", false, Who::Admin, "create the database");
        assert_eq!(p, Problem { detail: "Could not create the database: internal error".into(), fix: None });
    }
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p mw-store --lib provision::`
Expected: compile errors for `problem_for`, `describe`, `Who`.

- [ ] **Step 3: Implement**

Add after `assess_server`:

```rust
/// Whose connection failed: it changes the fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Who {
    Admin,
    App,
}

/// A sqlx failure as a [`Problem`]. `doing` completes "Could not …".
pub(crate) fn describe(e: &sqlx::Error, who: Who, doing: &str) -> Problem {
    let db = e.as_database_error();
    let code = db.and_then(|d| d.code()).map(|c| c.into_owned());
    let message = db.map_or_else(|| e.to_string(), |d| d.message().to_string());
    problem_for(code.as_deref(), &message, version::transport_failure(e), who, doing)
}

fn problem_for(
    code: Option<&str>,
    message: &str,
    unreachable: bool,
    who: Who,
    doing: &str,
) -> Problem {
    let login = match who {
        Who::Admin => "the admin login",
        Who::App => "ModernWeather's login",
    };
    match code {
        Some("28P01") => Problem::new(
            format!("The password for {login} was not accepted."),
            match who {
                Who::Admin => {
                    "Check the password in the file given to --admin-password-file, or in \
                     PGPASSWORD."
                }
                Who::App => {
                    "Run `sudo modernweather db init` again; it sets a new password and saves it."
                }
            },
        ),
        Some("28000") => Problem::new(
            format!("The database server refused {login}: {message}"),
            "Allow this machine in the server's pg_hba.conf, or run `sudo modernweather db \
             init` on the database machine.",
        ),
        Some("3D000") => Problem::new(
            format!("The database server says: {message}"),
            match who {
                Who::Admin => "End --admin-url with /postgres.",
                Who::App => "Run `sudo modernweather db init` to create it.",
            },
        ),
        Some("42501") => Problem::new(
            format!("Not allowed to {doing} as {login}: {message}"),
            "Connect as a superuser, such as postgres.",
        ),
        _ if unreachable => Problem::new(
            format!("Could not reach the database server: {message}"),
            "Check the address and port, that PostgreSQL is running, and that its \
             listen_addresses setting and any firewall allow this machine.",
        ),
        _ => Problem {
            detail: format!("Could not {doing}: {message}"),
            fix: None,
        },
    }
}
```

`version::transport_failure` is `pub(crate)` (plan 1 made it so).

- [ ] **Step 4: Run the tests**

Run: `cargo test -p mw-store --lib provision::`
Expected: 17 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-store/src/provision.rs
git commit -m "store: say what to do about a failed setup step"
```

---

### Task 5: Steps 1–5 against a real server

**Files:**
- Modify: `crates/mw-store/src/provision.rs`
- Modify: `crates/mw-store/tests/db.rs`
- Modify: `xtask/src/dbtests.rs`

- [ ] **Step 1: Add test helpers and five database tests to `tests/db.rs`**

Extend the imports at the top: change `use sqlx::{PgPool, Row};` to `use sqlx::{Connection as _, PgPool, Row};` and add:

```rust
use mw_store::provision::{self, Report, Step, Stopped, Target};
use secrecy::{ExposeSecret as _, SecretString};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
```

(Skip any of these the file already imports.) Add after plan 1's `state()` helper:

```rust
/// The test server as an admin connection, the way `db init --admin-url` gets one.
fn admin() -> PgConnectOptions {
    url().parse().expect("MW_DB_TESTS_URL is a URL")
}

/// Drop database and login `name`, left by an earlier run.
async fn forget(name: &str) {
    let admin = connect_to("postgres").await;
    for sql in [
        format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"),
        format!("DROP ROLE IF EXISTS \"{name}\""),
    ] {
        sqlx::query(&sql)
            .execute(&admin)
            .await
            .expect("the test login can create and drop scratch databases");
    }
    admin.close().await;
}

/// Database and login both called `name`, with a fresh password.
fn target(name: &str) -> Target {
    let password = mw_store::ident::alphanumeric(provision::PASSWORD_LEN)
        .expect("the kernel's random device is readable");
    Target::new(name, name, SecretString::from(password)).expect("a valid name")
}

/// Steps 1–5 against the test server, as `db init --admin-url` runs them.
async fn provision_into(t: &Target) -> (Result<SecretString, Stopped>, Vec<Report>) {
    let admin = admin();
    let mut reports = Vec::new();
    let result = async {
        let prepared =
            provision::prepare(&admin, t, &mut |r: &Report| reports.push(r.clone())).await?;
        let url = provision::app_url(t, admin.get_host(), admin.get_port(), "prefer");
        provision::test_login(&url, t, admin.get_host(), &prepared, &mut |r: &Report| {
            reports.push(r.clone())
        })
        .await?;
        Ok(url)
    }
    .await;
    (result, reports)
}

async fn pool_for(url: &SecretString) -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect(url.expose_secret())
        .await
        .expect("the new login connects")
}
```

Add the tests at the end of the file:

```rust
/// docs/database-provisioning.md §4.3 and §3.4: a fresh run, and the login it creates can
/// run every weather migration without being a superuser.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn provisioning_sets_up_a_database_its_own_login_can_migrate() {
    let name = "mw_prov_fresh";
    forget(name).await;
    let t = target(name);

    let (result, reports) = provision_into(&t).await;

    let url = result.unwrap_or_else(|e| panic!("{e}: {reports:#?}"));
    let steps: Vec<Step> = reports.iter().map(|r| r.step).collect();
    assert_eq!(
        steps,
        [
            Step::CheckServer,
            Step::CreateLogin,
            Step::CreateDatabase,
            Step::EnableExtensions,
            Step::TestLogin
        ]
    );
    assert!(reports.iter().all(|r| r.ok), "{reports:#?}");
    let app = pool_for(&url).await;
    let superuser: bool =
        sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = current_user")
            .fetch_one(&app)
            .await
            .expect("pg_roles is readable");
    assert!(!superuser);
    schema::migrate(&app)
        .await
        .expect("the database's owner can run every weather migration");
    touched(&app, "provisioning_sets_up_a_database_its_own_login_can_migrate").await;
    app.close().await;
    forget(name).await;
}

/// §4.3 step 2: a second run sets a new password, which is how a lost `config.db` is
/// recovered, and leaves the tables alone.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn provisioning_again_changes_the_password_and_keeps_the_schema() {
    let name = "mw_prov_again";
    forget(name).await;
    let (first, reports) = provision_into(&target(name)).await;
    let old = first.unwrap_or_else(|e| panic!("{e}: {reports:#?}"));
    let app = pool_for(&old).await;
    schema::migrate(&app).await.expect("the first run's login migrates");
    app.close().await;

    let (second, reports) = provision_into(&target(name)).await;

    let new = second.unwrap_or_else(|e| panic!("{e}: {reports:#?}"));
    let detail = |step: Step| {
        reports
            .iter()
            .find(|r| r.step == step)
            .map(|r| r.detail.clone())
            .expect("the step reported")
    };
    assert!(detail(Step::CreateLogin).contains("already existed"));
    assert!(detail(Step::CreateDatabase).contains("already existed"));
    assert!(
        sqlx::PgConnection::connect(old.expose_secret()).await.is_err(),
        "the old password must stop working"
    );
    let app = pool_for(&new).await;
    assert_eq!(state(&app).await, SchemaState::Current);
    touched(&app, "provisioning_again_changes_the_password_and_keeps_the_schema").await;
    app.close().await;
    forget(name).await;
}

/// §4.3 step 3: an empty database somebody else created is handed to the login.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn an_empty_database_owned_by_another_login_is_handed_over() {
    let name = "mw_prov_handover";
    forget(name).await;
    let admin_pool = connect_to("postgres").await;
    sqlx::query(&format!("CREATE DATABASE \"{name}\""))
        .execute(&admin_pool)
        .await
        .expect("the test login can create and drop scratch databases");

    let (result, reports) = provision_into(&target(name)).await;

    result.unwrap_or_else(|e| panic!("{e}: {reports:#?}"));
    let owner: String = sqlx::query_scalar(
        "SELECT pg_get_userbyid(datdba)::text FROM pg_database WHERE datname = $1",
    )
    .bind(name)
    .fetch_one(&admin_pool)
    .await
    .expect("pg_database is readable");
    assert_eq!(owner, name);
    admin_pool.close().await;
    let shared = prepare(&[]).await;
    touched(&shared, "an_empty_database_owned_by_another_login_is_handed_over").await;
    forget(name).await;
}

/// §4.3 step 3: a database with tables that belongs to someone else is never taken over.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_non_empty_database_owned_by_another_login_is_refused() {
    let name = "mw_prov_taken";
    forget(name).await;
    let admin_pool = connect_to("postgres").await;
    sqlx::query(&format!("CREATE DATABASE \"{name}\""))
        .execute(&admin_pool)
        .await
        .expect("the test login can create and drop scratch databases");
    let theirs = connect_to(name).await;
    sqlx::query("CREATE TABLE public.kept (x int)")
        .execute(&theirs)
        .await
        .expect("a table can be created");
    theirs.close().await;

    let (result, reports) = provision_into(&target(name)).await;

    assert_eq!(result.err(), Some(Stopped(Step::CreateDatabase)), "{reports:#?}");
    let last = reports.last().expect("a report");
    assert!(!last.ok);
    let admin_login = admin().get_username().to_string();
    assert!(last.detail.contains(&admin_login), "{}", last.detail);
    assert!(last.detail.contains("1 table"), "{}", last.detail);
    let owner: String = sqlx::query_scalar(
        "SELECT pg_get_userbyid(datdba)::text FROM pg_database WHERE datname = $1",
    )
    .bind(name)
    .fetch_one(&admin_pool)
    .await
    .expect("pg_database is readable");
    assert_eq!(owner, admin_login);
    admin_pool.close().await;
    let shared = prepare(&[]).await;
    touched(&shared, "a_non_empty_database_owned_by_another_login_is_refused").await;
    forget(name).await;
}

/// `--user postgres` must not reset a superuser's password.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_superuser_is_never_made_the_weather_login() {
    let name = "mw_prov_super";
    forget(name).await;
    let admin_pool = connect_to("postgres").await;
    sqlx::query(&format!("CREATE ROLE \"{name}\" SUPERUSER LOGIN"))
        .execute(&admin_pool)
        .await
        .expect("the test login can create roles");

    let (result, reports) = provision_into(&target(name)).await;

    assert_eq!(result.err(), Some(Stopped(Step::CreateLogin)), "{reports:#?}");
    let no_password: bool =
        sqlx::query_scalar("SELECT rolpassword IS NULL FROM pg_authid WHERE rolname = $1")
            .bind(name)
            .fetch_one(&admin_pool)
            .await
            .expect("pg_authid is readable by a superuser");
    assert!(no_password, "the superuser's password must be untouched");
    let databases: i64 =
        sqlx::query_scalar("SELECT count(*) FROM pg_database WHERE datname = $1")
            .bind(name)
            .fetch_one(&admin_pool)
            .await
            .expect("pg_database is readable");
    assert_eq!(databases, 0);
    admin_pool.close().await;
    let shared = prepare(&[]).await;
    touched(&shared, "a_superuser_is_never_made_the_weather_login").await;
    forget(name).await;
}
```

Add the five names to the end of `DECLARED` in `xtask/src/dbtests.rs`:

```rust
    // docs/database-provisioning.md §4.3: `mw_store::provision`, steps 1–5 of `db init`.
    "provisioning_sets_up_a_database_its_own_login_can_migrate",
    "provisioning_again_changes_the_password_and_keeps_the_schema",
    "an_empty_database_owned_by_another_login_is_handed_over",
    "a_non_empty_database_owned_by_another_login_is_refused",
    "a_superuser_is_never_made_the_weather_login",
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p mw-store --test db --no-run`
Expected: compile errors, `cannot find function prepare in module provision` and `test_login`.

- [ ] **Step 3: Implement the steps**

Add to the imports of `provision.rs`:

```rust
use std::time::Duration;

use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions as _, Connection as _};
```

(merge with the existing `use sqlx::{PgConnection, Row as _};` into one `use sqlx::{ConnectOptions as _, Connection as _, PgConnection, Row as _};`).

Add after `PASSWORD_LEN`:

```rust
/// How long one connection attempt may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
```

Add at the end of the module, before `#[cfg(test)]`:

```rust
/// Connect once, giving up after [`CONNECT_TIMEOUT`].
pub(crate) async fn connect(options: &PgConnectOptions) -> Result<PgConnection, sqlx::Error> {
    match tokio::time::timeout(CONNECT_TIMEOUT, options.connect()).await {
        Ok(result) => result,
        Err(_) => Err(sqlx::Error::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "no answer within 10 seconds",
        ))),
    }
}

/// Steps 1–4: check the server, create or update the login, create the database, enable
/// the extensions. `admin` must be a superuser connection to any database on the server.
pub async fn prepare(
    admin: &PgConnectOptions,
    target: &Target,
    report: &mut (dyn FnMut(&Report) + Send),
) -> Result<Prepared, Stopped> {
    // The statements carry the password; sqlx must not log them.
    let admin = admin.clone().disable_statement_logging();
    match run_steps(&admin, target, &mut *report).await {
        Ok(prepared) => Ok(prepared),
        Err((step, problem)) => {
            report(&Report {
                step,
                ok: false,
                detail: problem.detail,
                fix: problem.fix,
            });
            Err(Stopped(step))
        }
    }
}

fn passed(report: &mut (dyn FnMut(&Report) + Send), step: Step, detail: String) {
    report(&Report {
        step,
        ok: true,
        detail,
        fix: None,
    });
}

async fn run_steps(
    admin: &PgConnectOptions,
    target: &Target,
    report: &mut (dyn FnMut(&Report) + Send),
) -> Result<Prepared, (Step, Problem)> {
    let mut conn = connect(admin)
        .await
        .map_err(|e| (Step::CheckServer, describe(&e, Who::Admin, "connect")))?;
    let facts = server_facts(&mut conn)
        .await
        .map_err(|e| (Step::CheckServer, describe(&e, Who::Admin, "read the server's version")))?;
    let detail = assess_server(&facts).map_err(|p| (Step::CheckServer, p))?;
    passed(report, Step::CheckServer, detail);
    let hba_file: Option<String> = sqlx::query_scalar("SELECT current_setting('hba_file')")
        .fetch_one(&mut conn)
        .await
        .ok();

    let detail = create_login(&mut conn, target)
        .await
        .map_err(|p| (Step::CreateLogin, p))?;
    passed(report, Step::CreateLogin, detail);

    let detail = create_database(&mut conn, admin, target)
        .await
        .map_err(|p| (Step::CreateDatabase, p))?;
    passed(report, Step::CreateDatabase, detail);
    let _ = conn.close().await;

    let detail = enable_extensions(admin, target, facts.toolkit_available)
        .await
        .map_err(|p| (Step::EnableExtensions, p))?;
    passed(report, Step::EnableExtensions, detail);

    Ok(Prepared { hba_file })
}

/// A utility statement, over the simple protocol so it is never kept in a statement cache.
async fn exec(conn: &mut PgConnection, sql: &str, doing: &str) -> Result<(), Problem> {
    sqlx::raw_sql(sql)
        .execute(&mut *conn)
        .await
        .map(drop)
        .map_err(|e| describe(&e, Who::Admin, doing))
}

/// Step 2.
async fn create_login(conn: &mut PgConnection, t: &Target) -> Result<String, Problem> {
    let superuser: Option<bool> =
        sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = $1")
            .bind(&t.login)
            .fetch_optional(&mut *conn)
            .await
            .map_err(|e| describe(&e, Who::Admin, "look up logins"))?;
    if superuser == Some(true) {
        return Err(Problem::new(
            format!("'{}' is a superuser. ModernWeather's login must not be one.", t.login),
            "Choose another name with --user.",
        ));
    }
    exec(conn, "SET password_encryption = 'scram-sha-256'", "set the password encryption").await?;
    let pw = t.password.expose_secret();
    let (sql, detail) = match superuser {
        None => (
            format!("CREATE ROLE \"{}\" LOGIN PASSWORD '{pw}'", t.login),
            format!("Login '{}' created", t.login),
        ),
        Some(_) => (
            format!("ALTER ROLE \"{}\" WITH LOGIN PASSWORD '{pw}'", t.login),
            format!("Login '{}' already existed; its password was changed", t.login),
        ),
    };
    exec(conn, &sql, "create the login").await?;
    // So `db check` can see whether TimescaleDB is preloaded; read-only.
    exec(
        conn,
        &format!("GRANT pg_read_all_settings TO \"{}\"", t.login),
        "let the login read the server's settings",
    )
    .await?;
    Ok(detail)
}

/// Step 3.
async fn create_database(
    conn: &mut PgConnection,
    admin: &PgConnectOptions,
    t: &Target,
) -> Result<String, Problem> {
    let owner: Option<String> = sqlx::query_scalar(
        "SELECT pg_get_userbyid(datdba)::text FROM pg_database WHERE datname = $1",
    )
    .bind(&t.database)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|e| describe(&e, Who::Admin, "look up databases"))?;
    match owner {
        None => {
            exec(
                conn,
                &format!("CREATE DATABASE \"{}\" OWNER \"{}\"", t.database, t.login),
                "create the database",
            )
            .await?;
            Ok(format!("Database '{}' created", t.database))
        }
        Some(owner) if owner == t.login => Ok(format!(
            "Database '{}' already existed and belongs to '{}'",
            t.database, t.login
        )),
        Some(owner) => {
            let mut db = on_database(admin, &t.database).await?;
            let tables: i64 =
                sqlx::query_scalar("SELECT count(*) FROM pg_tables WHERE schemaname = 'public'")
                    .fetch_one(&mut db)
                    .await
                    .map_err(|e| describe(&e, Who::Admin, "look inside the database"))?;
            let _ = db.close().await;
            if tables > 0 {
                return Err(Problem::new(
                    format!(
                        "Database '{}' already exists, belongs to '{owner}' and has {tables} \
                         table(s) in it.",
                        t.database
                    ),
                    format!(
                        "ModernWeather only sets up an empty database. Choose another name with \
                         --database, or, if this is ModernWeather's database, keep connecting \
                         as '{owner}'."
                    ),
                ));
            }
            exec(
                conn,
                &format!("ALTER DATABASE \"{}\" OWNER TO \"{}\"", t.database, t.login),
                "hand the database to the login",
            )
            .await?;
            Ok(format!(
                "Database '{}' already existed and was empty; it now belongs to '{}'",
                t.database, t.login
            ))
        }
    }
}

async fn on_database(admin: &PgConnectOptions, database: &str) -> Result<PgConnection, Problem> {
    connect(&admin.clone().database(database))
        .await
        .map_err(|e| describe(&e, Who::Admin, "connect to the weather database"))
}

/// Step 4. `CREATE EXTENSION timescaledb` needs a superuser and is in no migration (§3.4).
async fn enable_extensions(
    admin: &PgConnectOptions,
    t: &Target,
    toolkit_available: bool,
) -> Result<String, Problem> {
    let mut conn = on_database(admin, &t.database).await?;
    exec(&mut conn, "CREATE EXTENSION IF NOT EXISTS timescaledb", "enable TimescaleDB").await?;
    let detail = if toolkit_available {
        exec(
            &mut conn,
            "CREATE EXTENSION IF NOT EXISTS timescaledb_toolkit",
            "enable TimescaleDB Toolkit",
        )
        .await?;
        "TimescaleDB and TimescaleDB Toolkit enabled".to_string()
    } else {
        "TimescaleDB enabled. TimescaleDB Toolkit is not installed on this server, so stats_agg \
         and rollup will be unavailable"
            .to_string()
    };
    let _ = conn.close().await;
    Ok(detail)
}

/// Step 5: connect as the new login over TCP, exactly as the daemon will.
pub async fn test_login(
    url: &SecretString,
    target: &Target,
    host: &str,
    prepared: &Prepared,
    report: &mut (dyn FnMut(&Report) + Send),
) -> Result<(), Stopped> {
    let outcome = match url.expose_secret().parse::<PgConnectOptions>() {
        Err(e) => Err(Problem {
            detail: format!("The connection URL could not be read: {e}"),
            fix: None,
        }),
        Ok(options) => match connect(&options.disable_statement_logging()).await {
            Ok(conn) => {
                let _ = conn.close().await;
                Ok(())
            }
            Err(e) => Err(login_problem(&e, target, host, prepared)),
        },
    };
    match outcome {
        Ok(()) => {
            passed(
                report,
                Step::TestLogin,
                format!("ModernWeather's login connected to {host}"),
            );
            Ok(())
        }
        Err(p) => {
            report(&Report {
                step: Step::TestLogin,
                ok: false,
                detail: p.detail,
                fix: p.fix,
            });
            Err(Stopped(Step::TestLogin))
        }
    }
}

/// A refusal at step 5 is nearly always `pg_hba.conf` (RHEL-family defaults); the file is
/// not edited, the line is printed (§4.3 step 5).
fn login_problem(e: &sqlx::Error, t: &Target, host: &str, prepared: &Prepared) -> Problem {
    let code = e
        .as_database_error()
        .and_then(|d| d.code())
        .map(|c| c.into_owned());
    match code.as_deref() {
        Some("28000" | "28P01") => Problem::new(
            "The database server refused ModernWeather's login.",
            format!(
                "Add this line to {} above the other `host` lines, run `sudo systemctl reload \
                 postgresql`, then run this command again:\n     {}",
                prepared.hba_file.as_deref().unwrap_or("pg_hba.conf"),
                hba_line(t, host)
            ),
        ),
        _ => describe(e, Who::App, "connect as ModernWeather's login"),
    }
}
```

- [ ] **Step 4: Run unit tests, xtask tests, and the database gate**

Run: `cargo test -p mw-store --lib && cargo test -p xtask dbtests`
Expected: all pass, no `dead_code` warnings left from Task 3.

Run (with the `PG*` variables exported): `cargo xtask db-tests`
Expected: every declared test passes, including the five new ones.

If `a_non_empty_database_owned_by_another_login_is_refused` fails on the owner name, check what `admin().get_username()` returns for your `MW_DB_TESTS_URL`; it must be the login that created the database.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-store/src/provision.rs crates/mw-store/tests/db.rs xtask/src/dbtests.rs
git commit -m "store: create the weather database and its login, step by step"
```

---

### Task 6: `db_check` — the checks, as a pure function

**Files:**
- Create: `crates/mw-store/src/db_check.rs`
- Modify: `crates/mw-store/src/lib.rs`

- [ ] **Step 1: Write the module skeleton and failing tests**

Create `crates/mw-store/src/db_check.rs`:

```rust
//! `modernweather db check`: is this weather database one ModernWeather can use, and if
//! not, what to do (docs/database-provisioning.md §4.5). The first thing to ask for in a
//! support thread.

use sqlx::postgres::PgConnectOptions;
use sqlx::Connection as _;

use crate::provision::{self, ServerFacts, Who};
use crate::schema::{self, SchemaError, SchemaState};
use crate::version::{self, Version};

pub const REACHABLE: &str = "Server reachable";
pub const POSTGRES: &str = "PostgreSQL";
pub const TIMESCALE: &str = "TimescaleDB";
pub const LOADED: &str = "TimescaleDB loaded";
pub const TOOLKIT: &str = "TimescaleDB Toolkit";
pub const OWNER: &str = "Login owns the database";
pub const TABLES: &str = "Weather tables";

/// ✅, ⚠️ or ❌. Only `Fail` makes `db check` exit non-zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
    pub fix: Option<String>,
}

impl Check {
    fn pass(name: &'static str, detail: impl Into<String>) -> Self {
        Check { name, status: Status::Pass, detail: detail.into(), fix: None }
    }

    fn warn(name: &'static str, detail: impl Into<String>, fix: Option<String>) -> Self {
        Check { name, status: Status::Warn, detail: detail.into(), fix }
    }

    fn fail(name: &'static str, detail: impl Into<String>, fix: Option<String>) -> Self {
        Check { name, status: Status::Fail, detail: detail.into(), fix }
    }
}

/// Every check after "Server reachable", from what the server said.
pub fn assess(f: &ServerFacts, tables: &Result<SchemaState, SchemaError>) -> Vec<Check> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy() -> ServerFacts {
        ServerFacts {
            server_version: "17.6".into(),
            pg_major: 17,
            database: "modernweather".into(),
            timescale_available: Some("2.32.2".into()),
            timescale_installed: Some("2.32.2".into()),
            toolkit_available: true,
            toolkit_installed: true,
            preloaded: Some(true),
            license: Some("timescale".into()),
            login: "modernweather".into(),
            superuser: false,
            owner: "modernweather".into(),
        }
    }

    fn status(checks: &[Check], name: &str) -> Status {
        checks
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.status)
            .unwrap_or_else(|| panic!("no `{name}` check in {checks:#?}"))
    }

    #[test]
    fn a_healthy_database_passes_every_check() {
        let checks = assess(&healthy(), &Ok(SchemaState::Current));
        assert_eq!(checks.len(), 6);
        assert!(checks.iter().all(|c| c.status == Status::Pass), "{checks:#?}");
    }

    #[test]
    fn an_old_postgres_fails() {
        let f = ServerFacts { pg_major: 16, ..healthy() };
        assert_eq!(status(&assess(&f, &Ok(SchemaState::Current)), POSTGRES), Status::Fail);
    }

    #[test]
    fn timescaledb_missing_old_or_apache_only_fails() {
        for f in [
            ServerFacts { timescale_installed: None, ..healthy() },
            ServerFacts { timescale_installed: Some("2.19.3".into()), ..healthy() },
            ServerFacts { license: Some("apache".into()), ..healthy() },
        ] {
            assert_eq!(status(&assess(&f, &Ok(SchemaState::Current)), TIMESCALE), Status::Fail);
        }
    }

    #[test]
    fn a_missing_extension_names_both_fixes() {
        let f = ServerFacts { timescale_installed: None, ..healthy() };
        let checks = assess(&f, &Ok(SchemaState::Current));
        let fix = checks.iter().find(|c| c.name == TIMESCALE).and_then(|c| c.fix.clone());
        let fix = fix.expect("a fix");
        assert!(fix.contains("modernweather db init") && fix.contains("CREATE EXTENSION"), "{fix}");
    }

    #[test]
    fn not_preloaded_fails_and_unknown_only_warns() {
        let off = ServerFacts { preloaded: Some(false), ..healthy() };
        assert_eq!(status(&assess(&off, &Ok(SchemaState::Current)), LOADED), Status::Fail);
        let hidden = ServerFacts { preloaded: None, ..healthy() };
        assert_eq!(status(&assess(&hidden, &Ok(SchemaState::Current)), LOADED), Status::Warn);
    }

    #[test]
    fn a_missing_toolkit_is_reported_but_is_not_a_failure() {
        let f = ServerFacts { toolkit_installed: false, ..healthy() };
        assert_eq!(status(&assess(&f, &Ok(SchemaState::Current)), TOOLKIT), Status::Warn);
    }

    #[test]
    fn ownership_passes_warns_for_a_superuser_and_fails_otherwise() {
        let superuser = ServerFacts {
            login: "postgres".into(),
            superuser: true,
            owner: "postgres2".into(),
            ..healthy()
        };
        assert_eq!(status(&assess(&superuser, &Ok(SchemaState::Current)), OWNER), Status::Warn);
        let other = ServerFacts { owner: "someone".into(), ..healthy() };
        assert_eq!(status(&assess(&other, &Ok(SchemaState::Current)), OWNER), Status::Fail);
    }

    #[test]
    fn the_schema_states_that_the_daemon_handles_pass_and_the_refusals_fail() {
        for ok in [SchemaState::Current, SchemaState::Empty, SchemaState::Pending(vec![1])] {
            assert_eq!(status(&assess(&healthy(), &Ok(ok.clone())), TABLES), Status::Pass, "{ok:?}");
        }
        for bad in [
            SchemaState::Newer(1),
            SchemaState::Modified(1),
            SchemaState::Dirty(1),
            SchemaState::Unmanaged,
        ] {
            assert_eq!(status(&assess(&healthy(), &Ok(bad.clone())), TABLES), Status::Fail, "{bad:?}");
        }
        let unreadable = Err(SchemaError::Database(sqlx::Error::RowNotFound));
        assert_eq!(status(&assess(&healthy(), &unreadable), TABLES), Status::Fail);
    }
}
```

Add to `lib.rs`, alphabetically after `coverage`:

```rust
/// `modernweather db check`: what is wrong with a weather database, and the fix.
pub mod db_check;
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p mw-store --lib db_check::`
Expected: 8 tests FAIL with `not yet implemented`.

- [ ] **Step 3: Implement `assess`**

Replace the `todo!()` body:

```rust
pub fn assess(f: &ServerFacts, tables: &Result<SchemaState, SchemaError>) -> Vec<Check> {
    vec![
        postgres(f),
        timescale(f),
        loaded(f),
        toolkit(f),
        owner(f),
        weather_tables(tables),
    ]
}

fn postgres(f: &ServerFacts) -> Check {
    if f.pg_major >= version::REQUIRED_PG_MAJOR {
        Check::pass(POSTGRES, f.server_version.clone())
    } else {
        Check::fail(
            POSTGRES,
            format!("{} is older than {}", f.server_version, version::REQUIRED_PG_MAJOR),
            Some("ModernWeather needs PostgreSQL 17 or newer.".into()),
        )
    }
}

fn timescale(f: &ServerFacts) -> Check {
    let Some(installed) = f.timescale_installed.as_deref() else {
        return Check::fail(
            TIMESCALE,
            "TimescaleDB is not enabled in this database.",
            Some(
                "Run `sudo modernweather db init`, or run `CREATE EXTENSION timescaledb` in \
                 this database as a superuser."
                    .into(),
            ),
        );
    };
    let required = Version::required_timescale();
    match Version::parse(installed) {
        None => Check::fail(TIMESCALE, format!("The server reported `{installed}`, which is not a version."), None),
        Some(found) if found < required => Check::fail(
            TIMESCALE,
            format!("{installed} is older than {required}"),
            Some(format!(
                "Upgrade TimescaleDB to {required} or newer, then run `ALTER EXTENSION \
                 timescaledb UPDATE` in this database."
            )),
        ),
        Some(_) if f.license.as_deref() == Some("apache") => Check::fail(
            TIMESCALE,
            format!("{installed}, Apache-only edition, which lacks compression and continuous aggregates"),
            Some("Install TimescaleDB from Timescale's own repository or image.".into()),
        ),
        Some(_) => {
            let edition = match f.license.as_deref() {
                Some("timescale") => "Community edition",
                _ => "edition not reported",
            };
            Check::pass(TIMESCALE, format!("{installed}, {edition}"))
        }
    }
}

fn loaded(f: &ServerFacts) -> Check {
    match f.preloaded {
        Some(true) => Check::pass(LOADED, "Loaded when the server starts"),
        Some(false) => Check::fail(
            LOADED,
            "TimescaleDB is installed but not loaded when the server starts.",
            Some("Run `sudo timescaledb-tune` on the database server and restart PostgreSQL.".into()),
        ),
        None => Check::warn(
            LOADED,
            "This login cannot read the server's settings, so this was not checked.",
            None,
        ),
    }
}

fn toolkit(f: &ServerFacts) -> Check {
    if f.toolkit_installed {
        Check::pass(TOOLKIT, "Installed")
    } else {
        Check::warn(
            TOOLKIT,
            "Not installed, so stats_agg and rollup are unavailable. Optional.",
            Some(
                "Install timescaledb-toolkit-postgresql-17 from Timescale's repository, then \
                 run `CREATE EXTENSION timescaledb_toolkit` in this database as a superuser."
                    .into(),
            ),
        )
    }
}

fn owner(f: &ServerFacts) -> Check {
    if f.owner == f.login {
        Check::pass(OWNER, format!("'{}' owns '{}'", f.login, f.database))
    } else if f.superuser {
        Check::warn(
            OWNER,
            format!(
                "'{}' is a superuser. This works, but it is more access than ModernWeather needs.",
                f.login
            ),
            None,
        )
    } else {
        Check::fail(
            OWNER,
            format!("'{}' belongs to '{}', not to '{}'.", f.database, f.owner, f.login),
            Some(format!(
                "ModernWeather's login must own its database to create the weather tables. As \
                 a superuser, run: ALTER DATABASE \"{}\" OWNER TO \"{}\";",
                f.database, f.login
            )),
        )
    }
}

fn weather_tables(tables: &Result<SchemaState, SchemaError>) -> Check {
    let restore = Some(
        "Restore the database from a backup (docs/backup-and-restore.md), or ask for help with \
         the output of this command."
            .to_string(),
    );
    match tables {
        Ok(SchemaState::Current) => Check::pass(
            TABLES,
            format!("Up to date ({} updates applied)", schema::WEATHER_MIGRATOR.iter().count()),
        ),
        Ok(SchemaState::Empty) => {
            Check::pass(TABLES, "Empty. ModernWeather creates the tables when it starts.")
        }
        Ok(SchemaState::Pending(pending)) => Check::pass(
            TABLES,
            format!(
                "{} update(s) waiting. ModernWeather applies them when it starts.",
                pending.len()
            ),
        ),
        Ok(SchemaState::Newer(version)) => Check::fail(
            TABLES,
            SchemaError::Newer { version: *version }.to_string(),
            Some("Install that version of ModernWeather or a newer one.".into()),
        ),
        Ok(SchemaState::Modified(version)) => Check::fail(
            TABLES,
            SchemaError::Modified { file: schema::file_name(*version) }.to_string(),
            restore,
        ),
        Ok(SchemaState::Dirty(version)) => Check::fail(
            TABLES,
            SchemaError::Dirty { file: schema::file_name(*version) }.to_string(),
            restore,
        ),
        Ok(SchemaState::Unmanaged) => Check::fail(
            TABLES,
            SchemaError::Unmanaged.to_string(),
            Some(
                "Point ModernWeather at an empty database, for example with `sudo modernweather \
                 db init --database modernweather2`."
                    .into(),
            ),
        ),
        Err(e) => Check::fail(TABLES, mw_types::DisplayChain(e).to_string(), None),
    }
}
```

- [ ] **Step 4: Add `run`, which gathers the facts**

Add after `assess`:

```rust
/// Connect with `options` and run every check. Never fails: a connection that cannot be
/// made is the first check's failure.
pub async fn run(options: &PgConnectOptions) -> Vec<Check> {
    let place = format!(
        "{}:{}/{}",
        options.get_host(),
        options.get_port(),
        options.get_database().unwrap_or("(default database)")
    );
    let mut conn = match provision::connect(options).await {
        Ok(conn) => conn,
        Err(e) => {
            let p = provision::describe(&e, Who::App, "connect");
            return vec![Check::fail(REACHABLE, p.detail, p.fix)];
        }
    };
    let mut checks = vec![Check::pass(
        REACHABLE,
        format!("{place}, as '{}'", options.get_username()),
    )];
    match provision::server_facts(&mut conn).await {
        Ok(facts) => {
            let tables = schema::inspect(&mut conn).await;
            checks.extend(assess(&facts, &tables));
        }
        Err(e) => {
            let p = provision::describe(&e, Who::App, "read the server's version");
            checks.push(Check::fail(POSTGRES, p.detail, p.fix));
        }
    }
    let _ = conn.close().await;
    checks
}
```

If `SchemaError::Dirty`'s field is not named `file` in the merged `schema.rs`, use its actual name (check with `grep -n "Dirty" crates/mw-store/src/schema.rs`).

- [ ] **Step 5: Run the tests**

Run: `cargo test -p mw-store --lib db_check::`
Expected: 8 passed.

- [ ] **Step 6: Commit**

```bash
git add crates/mw-store/src/db_check.rs crates/mw-store/src/lib.rs
git commit -m "store: db check's verdicts over the server's facts"
```

---

### Task 7: `db_check::run` against a real server

**Files:**
- Modify: `crates/mw-store/tests/db.rs`
- Modify: `xtask/src/dbtests.rs`

- [ ] **Step 1: Write the test**

Add `use mw_store::db_check::{self, Status};` to the imports, and at the end of `tests/db.rs`:

```rust
/// §4.5: a database `db init` set up passes; one with tables ModernWeather did not make fails.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn db_check_passes_a_set_up_database_and_fails_one_with_unmanaged_tables() {
    let status = |checks: &[db_check::Check], name: &str| {
        checks
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.status)
            .unwrap_or_else(|| panic!("no `{name}` check in {checks:#?}"))
    };

    let name = "mw_check_ok";
    forget(name).await;
    let (result, reports) = provision_into(&target(name)).await;
    let url = result.unwrap_or_else(|e| panic!("{e}: {reports:#?}"));
    let app = pool_for(&url).await;
    schema::migrate(&app).await.expect("the login migrates");
    let options: PgConnectOptions = url.expose_secret().parse().expect("our own URL parses");

    let checks = db_check::run(&options).await;

    assert!(checks.iter().all(|c| c.status != Status::Fail), "{checks:#?}");
    assert_eq!(status(&checks, db_check::OWNER), Status::Pass);
    assert_eq!(status(&checks, db_check::LOADED), Status::Pass);
    assert_eq!(status(&checks, db_check::TABLES), Status::Pass);
    touched(&app, "db_check_passes_a_set_up_database_and_fails_one_with_unmanaged_tables").await;
    app.close().await;
    forget(name).await;

    let unmanaged = "mw_check_unmanaged";
    let pool = scratch(unmanaged).await;
    sqlx::query("CREATE TABLE observations (time timestamptz NOT NULL)")
        .execute(&pool)
        .await
        .expect("a hand-made table can be created");
    let checks = db_check::run(&admin().database(unmanaged)).await;
    assert_eq!(status(&checks, db_check::TABLES), Status::Fail, "{checks:#?}");
    drop_scratch(pool, unmanaged).await;
}
```

`LOADED` passes because `db init` granted the login `pg_read_all_settings` (Task 5).

Add to `DECLARED`:

```rust
    // §4.5: `db check` against a real server.
    "db_check_passes_a_set_up_database_and_fails_one_with_unmanaged_tables",
```

- [ ] **Step 2: Run it**

Run: `cargo test -p xtask dbtests && cargo xtask db-tests`
Expected: all declared tests pass.

- [ ] **Step 3: Commit**

```bash
git add crates/mw-store/tests/db.rs xtask/src/dbtests.rs
git commit -m "store: test db check against a real server"
```

---

### Task 8: The `timescaledb`-missing hint (deferred from plan 1)

**Files:**
- Modify: `crates/mw-store/src/version.rs:127`

- [ ] **Step 1: Write the failing test**

Add to `version.rs`'s `tests` module:

```rust
    #[test]
    fn a_missing_extension_says_how_to_add_it() {
        let e = check(&observed(17, None, false)).expect_err("no extension");
        let text = e.to_string();
        assert!(text.contains("modernweather db init"), "{text}");
        assert!(text.contains("CREATE EXTENSION timescaledb"), "{text}");
    }
```

(`observed(pg_major, ts, toolkit)` is the module's existing test helper.)

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p mw-store --lib version::`
Expected: the new test FAILS.

- [ ] **Step 3: Change the message**

Replace:

```rust
    #[error("the timescaledb extension is not installed; {required} or newer is required")]
```

with:

```rust
    #[error(
        "the timescaledb extension is not installed in this database; {required} or newer is \
         required. Run `modernweather db init`, or `CREATE EXTENSION timescaledb` as a superuser"
    )]
```

- [ ] **Step 4: Run the crate's tests**

Run: `cargo test -p mw-store --lib && cargo test -p modernweather`
Expected: all pass. If a `modernweather` test matched the old wording, update it to the new text.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-store/src/version.rs
git commit -m "store: a missing timescaledb extension says how to add it"
```

---

### Task 9: Parsing `modernweather db …`

**Files:**
- Modify: `crates/modernweather/src/args.rs`

- [ ] **Step 1: Write the failing tests**

Add to the `tests` module in `args.rs`:

```rust
    fn parse_db(args: &[&str]) -> Result<DbCommand, ArgsError> {
        let mut all = vec!["db"];
        all.extend_from_slice(args);
        match parse(all.iter().map(OsString::from))? {
            Parsed::Db(cmd) => Ok(cmd),
            other => panic!("expected a db command, got {other:?}"),
        }
    }

    #[test]
    fn db_init_has_working_defaults() {
        assert_eq!(
            parse_db(&["init"]),
            Ok(DbCommand::Init(DbInit {
                config: PathBuf::from("/var/lib/modernweather/config.db"),
                admin_url: None,
                admin_password_file: None,
                database: "modernweather".into(),
                user: "modernweather".into(),
                host: None,
                port: None,
                sslmode: "prefer".into(),
                if_unconfigured: false,
                wait: std::time::Duration::ZERO,
                restart: true,
            }))
        );
    }

    #[test]
    fn db_init_reads_every_flag_in_both_spellings() {
        let cmd = parse_db(&[
            "init",
            "--config=/c.db",
            "--admin-url",
            "postgres://postgres@db/postgres",
            "--admin-password-file",
            "/s/pg",
            "--database=weather",
            "--user",
            "mw",
            "--host",
            "db.lan",
            "--port=5433",
            "--sslmode",
            "require",
            "--if-unconfigured",
            "--wait",
            "5m",
            "--no-restart",
        ]);
        assert_eq!(
            cmd,
            Ok(DbCommand::Init(DbInit {
                config: PathBuf::from("/c.db"),
                admin_url: Some("postgres://postgres@db/postgres".into()),
                admin_password_file: Some(PathBuf::from("/s/pg")),
                database: "weather".into(),
                user: "mw".into(),
                host: Some("db.lan".into()),
                port: Some(5433),
                sslmode: "require".into(),
                if_unconfigured: true,
                wait: std::time::Duration::from_secs(300),
                restart: false,
            }))
        );
    }

    #[test]
    fn db_check_takes_a_config_or_a_url() {
        assert_eq!(
            parse_db(&["check", "--url", "postgres://h/d"]),
            Ok(DbCommand::Check(DbCheck {
                config: PathBuf::from("/var/lib/modernweather/config.db"),
                url: Some("postgres://h/d".into()),
            }))
        );
    }

    #[test]
    fn the_hidden_local_provision_takes_only_names() {
        assert_eq!(
            parse_db(&["_local-provision", "--database", "a", "--user", "b"]),
            Ok(DbCommand::LocalProvision { database: "a".into(), user: "b".into() })
        );
        assert!(matches!(
            parse_db(&["_local-provision", "--admin-url", "x"]),
            Err(ArgsError::NotAnOption { .. })
        ));
    }

    #[test]
    fn a_flag_from_another_db_command_is_refused() {
        assert_eq!(
            parse_db(&["check", "--no-restart"]),
            Err(ArgsError::NotAnOption {
                flag: "--no-restart".into(),
                command: "db check".into()
            })
        );
        assert!(matches!(parse_db(&["init", "--url", "x"]), Err(ArgsError::NotAnOption { .. })));
    }

    #[test]
    fn bad_db_values_are_refused() {
        for args in [
            &["init", "--sslmode", "maybe"][..],
            &["init", "--port", "0"][..],
            &["init", "--port", "seventy"][..],
            &["init", "--wait", "5x"][..],
            &["init", "--wait", ""][..],
        ] {
            assert!(matches!(parse_db(args), Err(ArgsError::BadValue { .. })), "{args:?}");
        }
    }

    #[test]
    fn an_unknown_db_command_is_refused() {
        assert_eq!(
            parse_db(&["frob"]),
            Err(ArgsError::NoSuchCommand { words: "db frob".into() })
        );
        assert_eq!(parse_db(&[]), Err(ArgsError::NoSuchCommand { words: "db".into() }));
    }

    #[test]
    fn durations_read_seconds_minutes_and_hours() {
        assert_eq!(duration("0"), Some(std::time::Duration::ZERO));
        assert_eq!(duration("30"), Some(std::time::Duration::from_secs(30)));
        assert_eq!(duration("30s"), Some(std::time::Duration::from_secs(30)));
        assert_eq!(duration("5m"), Some(std::time::Duration::from_secs(300)));
        assert_eq!(duration("1h"), Some(std::time::Duration::from_secs(3600)));
        assert_eq!(duration("m"), None);
        assert_eq!(duration("1d"), None);
    }
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p modernweather --bin modernweather args::`
Expected: compile errors for `DbCommand`, `DbInit`, `DbCheck`, `Parsed::Db`, `NotAnOption`, `BadValue`, `duration`.

- [ ] **Step 3: Add the types**

After `MigrateArgs` in `args.rs`, add:

```rust
/// Where `db` commands find the configuration database when `--config` is not given: the
/// packages' path (docs/database-provisioning.md §4.2).
pub const DEFAULT_CONFIG: &str = "/var/lib/modernweather/config.db";

/// `modernweather db …` (docs/database-provisioning.md §4.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbCommand {
    Init(DbInit),
    Check(DbCheck),
    /// Hidden: the half of `db init` that runs as the `postgres` OS user (§4.4).
    LocalProvision { database: String, user: String },
}

/// `db init`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbInit {
    pub config: PathBuf,
    /// A superuser URL. Without it, the local path: `runuser -u postgres`.
    pub admin_url: Option<String>,
    pub admin_password_file: Option<PathBuf>,
    pub database: String,
    pub user: String,
    /// The address written into the daemon's URL. Default: the admin URL's host, or 127.0.0.1.
    pub host: Option<String>,
    /// Default: the admin URL's port, or 5432.
    pub port: Option<u16>,
    pub sslmode: String,
    /// Exit 0 at once if `config.db` already has a weather database (Compose, Helm).
    pub if_unconfigured: bool,
    /// Keep retrying the admin connection this long (containers that start first).
    pub wait: std::time::Duration,
    /// `systemctl try-restart modernweather` after saving; off with `--no-restart`.
    pub restart: bool,
}

/// `db check`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbCheck {
    pub config: PathBuf,
    /// Check this URL instead of the configured one.
    pub url: Option<String>,
}
```

Add a variant to `Parsed`:

```rust
    /// `db init`, `db check`, or the hidden `db _local-provision`.
    Db(DbCommand),
```

Add two variants to `ArgsError`, and add the `db` commands to `NoSuchCommand`'s message:

```rust
    /// A flag that `db <command>` does not take.
    #[error("{flag} is not an option of `{command}`")]
    NotAnOption {
        flag: String,
        command: String,
    },
    /// A value that is not one the flag accepts.
    #[error("`{value}` is not a valid {flag}; expected {expected}")]
    BadValue {
        flag: &'static str,
        value: String,
        expected: &'static str,
    },
```

```rust
    #[error(
        "`{words}` is not a command; expected discover, reset-password, reset-setup-token, \
             `sessions revoke --all`, migrate-config, `db init` or `db check`"
    )]
```

- [ ] **Step 4: Extract the flag splitter, and route `db` first**

In `parse`, the loop starts with this block:

```rust
        let bytes = arg.as_bytes();
        let (flag, inline) = match bytes.iter().position(|b| *b == b'=') {
            Some(at) if bytes.starts_with(b"--") => (
                String::from_utf8_lossy(&bytes[..at]).into_owned(),
                Some(OsStr::from_bytes(&bytes[at + 1..]).to_os_string()),
            ),
            _ => (arg.to_string_lossy().into_owned(), None),
        };
```

Replace it with `let (flag, inline) = split_flag(&arg);` (keep the comment above it), and add the function after `reject_daemon_flags`:

```rust
/// `--flag=value` into its two halves, splitting on the `=` byte so a value that is not
/// UTF-8 survives; anything else is a flag or word with no inline value.
fn split_flag(arg: &OsStr) -> (String, Option<OsString>) {
    let bytes = arg.as_bytes();
    match bytes.iter().position(|b| *b == b'=') {
        Some(at) if bytes.starts_with(b"--") => (
            String::from_utf8_lossy(&bytes[..at]).into_owned(),
            Some(OsStr::from_bytes(&bytes[at + 1..]).to_os_string()),
        ),
        _ => (arg.to_string_lossy().into_owned(), None),
    }
}
```

At the very top of `parse`, before the `let mut config = None;` line, add:

```rust
    let mut args = args.into_iter().peekable();
    // `db` takes its own flags and must come first: `modernweather db init …`.
    if args.peek().is_some_and(|a| a.as_os_str() == "db") {
        args.next();
        return parse_db(args);
    }
```

and delete the later line `let mut args = args.into_iter();`.

- [ ] **Step 5: Add `parse_db` and `duration`**

Add after `parse`:

```rust
const DB_VALUED: &[&str] = &[
    "--config",
    "--admin-url",
    "--admin-password-file",
    "--database",
    "--user",
    "--host",
    "--port",
    "--sslmode",
    "--wait",
    "--url",
];
const DB_SWITCHES: &[&str] = &["--if-unconfigured", "--no-restart"];
const SSLMODES: &[&str] = &["disable", "allow", "prefer", "require", "verify-ca", "verify-full"];

fn parse_db<I: Iterator<Item = OsString>>(mut args: I) -> Result<Parsed, ArgsError> {
    let sub = args
        .next()
        .map(|a| a.to_string_lossy().into_owned())
        .unwrap_or_else(String::new);
    let command = format!("db {sub}").trim_end().to_string();
    let allowed: &[&str] = match sub.as_str() {
        "init" => &[
            "--config",
            "--admin-url",
            "--admin-password-file",
            "--database",
            "--user",
            "--host",
            "--port",
            "--sslmode",
            "--wait",
            "--if-unconfigured",
            "--no-restart",
        ],
        "check" => &["--config", "--url"],
        "_local-provision" => &["--database", "--user"],
        "-h" | "--help" => {
            print!("{USAGE}");
            return Ok(Parsed::Printed);
        }
        _ => return Err(ArgsError::NoSuchCommand { words: command }),
    };

    let mut values: std::collections::HashMap<&'static str, OsString> = Default::default();
    let mut switches: std::collections::HashSet<&'static str> = Default::default();
    while let Some(arg) = args.next() {
        let (flag, inline) = split_flag(&arg);
        if flag == "-h" || flag == "--help" {
            print!("{USAGE}");
            return Ok(Parsed::Printed);
        }
        if let Some(name) = DB_VALUED.iter().copied().find(|f| *f == flag) {
            let value = match inline {
                Some(v) => v,
                None => args
                    .next()
                    .ok_or_else(|| ArgsError::MissingValue { flag: flag.clone() })?,
            };
            values.insert(name, value);
        } else if let Some(name) = DB_SWITCHES.iter().copied().find(|f| *f == flag) {
            switches.insert(name);
        } else {
            return Err(ArgsError::Unknown {
                arg: arg.to_string_lossy().into_owned(),
            });
        }
        if !allowed.contains(&flag.as_str()) {
            return Err(ArgsError::NotAnOption { flag, command });
        }
    }

    let text = |name: &str| values.get(name).map(|v| v.to_string_lossy().into_owned());
    let database = text("--database").unwrap_or_else(|| "modernweather".to_string());
    let user = text("--user").unwrap_or_else(|| "modernweather".to_string());
    let config = values
        .get("--config")
        .map_or_else(|| PathBuf::from(DEFAULT_CONFIG), PathBuf::from);

    let cmd = match sub.as_str() {
        "check" => DbCommand::Check(DbCheck {
            config,
            url: text("--url"),
        }),
        "_local-provision" => DbCommand::LocalProvision { database, user },
        _ => {
            let port = match text("--port") {
                None => None,
                Some(v) => Some(v.parse::<u16>().ok().filter(|p| *p > 0).ok_or(
                    ArgsError::BadValue {
                        flag: "--port",
                        value: v,
                        expected: "a port number",
                    },
                )?),
            };
            let sslmode = text("--sslmode").unwrap_or_else(|| "prefer".to_string());
            if !SSLMODES.contains(&sslmode.as_str()) {
                return Err(ArgsError::BadValue {
                    flag: "--sslmode",
                    value: sslmode,
                    expected: "disable, allow, prefer, require, verify-ca or verify-full",
                });
            }
            let wait = match text("--wait") {
                None => std::time::Duration::ZERO,
                Some(v) => duration(&v).ok_or(ArgsError::BadValue {
                    flag: "--wait",
                    value: v,
                    expected: "a duration such as 30s, 5m or 1h",
                })?,
            };
            DbCommand::Init(DbInit {
                config,
                admin_url: text("--admin-url"),
                admin_password_file: values.get("--admin-password-file").map(PathBuf::from),
                database,
                user,
                host: text("--host"),
                port,
                sslmode,
                if_unconfigured: switches.contains("--if-unconfigured"),
                wait,
                restart: !switches.contains("--no-restart"),
            })
        }
    };
    Ok(Parsed::Db(cmd))
}

/// `30`, `30s`, `5m`, `1h`.
fn duration(text: &str) -> Option<std::time::Duration> {
    let at = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let (digits, unit) = text.split_at(at);
    let n: u64 = digits.parse().ok()?;
    let secs = match unit {
        "" | "s" => n,
        "m" => n.checked_mul(60)?,
        "h" => n.checked_mul(3600)?,
        _ => return None,
    };
    Some(std::time::Duration::from_secs(secs))
}
```

- [ ] **Step 6: Document the commands in `USAGE`**

In the `Usage:` lines, after `modernweather sessions revoke --all --config <path>`, add:

```
       modernweather db init [options]
       modernweather db check [--config <path>] [--url <url>]
```

At the end of `USAGE`, before the closing `";`, add:

```

Database setup. ModernWeather keeps readings in PostgreSQL 17 or newer with TimescaleDB:
  db init                  Create ModernWeather's database and login on the server, and
                           save the connection in the configuration database. Run it with
                           sudo on the database machine, or give --admin-url
                           postgres://postgres@<server>/postgres for another machine, with
                           the password in --admin-password-file <file> or PGPASSWORD.
                           Safe to run again: it sets a new password and saves it.
                           --config <path>       default /var/lib/modernweather/config.db
                           --database <name>     default modernweather
                           --user <name>         default modernweather
                           --host, --port        where ModernWeather connects; default the
                                                 --admin-url's, or 127.0.0.1:5432
                           --sslmode <mode>      default prefer
                           --if-unconfigured     do nothing if a database is already saved
                           --wait <duration>     keep trying the server, e.g. 5m
                           --no-restart          do not restart the modernweather service
  db check                 Check the weather database and say what to fix. --url checks
                           that connection instead of the saved one.
```

- [ ] **Step 7: Run the tests**

Run: `cargo test -p modernweather --bin modernweather args::`
Expected: all pass, old and new.

`main.rs` will not compile until Task 12 adds the `Parsed::Db` arm; if `cargo test` fails on a non-exhaustive match in `main.rs`, add this temporary arm there now and replace it in Task 12:

```rust
        Ok(args::Parsed::Db(_)) => return ExitCode::FAILURE,
```

- [ ] **Step 8: Commit**

```bash
git add crates/modernweather/src/args.rs crates/modernweather/src/main.rs
git commit -m "modernweather: parse the db init and db check command lines"
```

---

### Task 10: Reading and writing the URL in `config.db`

**Files:**
- Create: `crates/modernweather/src/db/mod.rs`
- Create: `crates/modernweather/src/db/store.rs`
- Modify: `crates/modernweather/src/main.rs` (`mod db;`)

- [ ] **Step 1: Create the module with failing tests**

Create `crates/modernweather/src/db/mod.rs`:

```rust
//! `modernweather db`: set up the weather database, and check it
//! (docs/database-provisioning.md §4).
//!
//! These run instead of the daemon and before any subscriber exists, so what they say goes
//! to the console through `mw_obs::console_banner`, as W5 §3.6's recovery commands do.

mod store;
```

Create `crates/modernweather/src/db/store.rs`:

```rust
//! The weather database's URL in `config.db`, written the way the management API writes it.

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use mw_store::config_admin::{self, Change};
use mw_store::config_db;
use secrecy::{ExposeSecret as _, SecretString};

/// The saved URL, or `None` when there is no `config.db` or no row. Never creates the file.
pub async fn configured_url(path: &Path) -> anyhow::Result<Option<SecretString>> {
    todo!()
}

/// Save `url` as the weather database, creating and migrating `config.db` if needed.
pub async fn save_url(path: &Path, url: &SecretString) -> anyhow::Result<()> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mw-db-store-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        dir
    }

    #[tokio::test]
    async fn a_saved_url_reads_back_and_a_second_save_replaces_it() {
        let dir = scratch_dir("save");
        let path = dir.join("config.db");
        let first = SecretString::from("postgres://mw:a@db:5432/modernweather".to_string());
        let second = SecretString::from("postgres://mw:b@db:5432/modernweather".to_string());

        save_url(&path, &first).await.expect("saves into a new config.db");
        save_url(&path, &second).await.expect("saves again");

        let read = configured_url(&path).await.expect("reads").expect("a row");
        assert_eq!(read.expose_secret(), second.expose_secret());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_missing_config_has_no_url_and_is_not_created() {
        let dir = scratch_dir("missing");
        let path = dir.join("config.db");
        assert!(configured_url(&path).await.expect("reads").is_none());
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_effective_uid_is_the_second_uid_field() {
        let status = "Name:\tmodernweather\nUid:\t1000\t0\t0\t0\nGid:\t1000\t1000\t1000\t1000\n";
        assert_eq!(euid_from_status(status), Some(0));
        assert_eq!(euid_from_status("Name:\tx\n"), None);
    }
}
```

Add `mod db;` to `crates/modernweather/src/main.rs` in the alphabetical `mod` list (after `config`).

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p modernweather --bin modernweather db::store::`
Expected: compile error for `euid_from_status`; once that exists, the async tests fail with `not yet implemented`.

- [ ] **Step 3: Implement**

Replace the two `todo!()` bodies and add the ownership helpers:

```rust
pub async fn configured_url(path: &Path) -> anyhow::Result<Option<SecretString>> {
    if !path.exists() {
        return Ok(None);
    }
    let pool = config_db::open(path)
        .await
        .with_context(|| format!("opening {}", path.display()))?;
    let row = config_db::weather_database(&pool).await;
    pool.close().await;
    fix_ownership(path)?;
    Ok(row
        .with_context(|| format!("reading the weather database setting in {}", path.display()))?
        .map(|r| r.url))
}

pub async fn save_url(path: &Path, url: &SecretString) -> anyhow::Result<()> {
    // Migrated first, so this works before the daemon has ever started (§4.3 step 6).
    let pool = config_db::open_and_migrate(path)
        .await
        .with_context(|| format!("opening {}", path.display()))?;
    let saved = async {
        let mut tx = pool.begin().await?;
        config_admin::apply(
            &mut tx,
            &Change::PutWeatherDatabase(url.expose_secret().to_string()),
        )
        .await?;
        tx.commit().await?;
        anyhow::Ok(())
    }
    .await;
    pool.close().await;
    fix_ownership(path)?;
    saved.with_context(|| format!("saving the weather database in {}", path.display()))
}

/// Run as root, give `config.db` and its WAL/SHM files to the directory's owner with mode
/// 0640, as the packages' `postinst` does; otherwise the daemon could not open a file root
/// just created.
fn fix_ownership(path: &Path) -> anyhow::Result<()> {
    if effective_uid() != Some(0) {
        return Ok(());
    }
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let owner = std::fs::metadata(dir).with_context(|| format!("reading {}", dir.display()))?;
    for suffix in ["", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        let file = PathBuf::from(name);
        if file.exists() {
            std::os::unix::fs::chown(&file, Some(owner.uid()), Some(owner.gid()))
                .with_context(|| format!("giving {} to the directory's owner", file.display()))?;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640))
                .with_context(|| format!("setting the mode of {}", file.display()))?;
        }
    }
    Ok(())
}

/// This process's effective user id, from `/proc` (Linux); `None` elsewhere. Read from the
/// file rather than `geteuid(2)`, which would need `libc` or `unsafe`.
pub fn effective_uid() -> Option<u32> {
    euid_from_status(&std::fs::read_to_string("/proc/self/status").ok()?)
}

fn euid_from_status(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test -p modernweather --bin modernweather db::store::`
Expected: 3 passed. (Unused-function warnings for `save_url`/`configured_url` outside tests are expected until Task 11.)

- [ ] **Step 5: Commit**

```bash
git add crates/modernweather/src/db crates/modernweather/src/main.rs
git commit -m "modernweather: save the weather database URL into config.db from the command line"
```

---

### Task 11: `db init`, `db check` and the local path

**Files:**
- Modify: `crates/modernweather/src/db/mod.rs`
- Create: `crates/modernweather/src/db/init.rs`, `check.rs`, `local.rs`
- Modify: `crates/modernweather/Cargo.toml`

- [ ] **Step 1: Dependencies**

In `crates/modernweather/Cargo.toml` `[dependencies]`, add:

```toml
# `db init`'s two processes talk in JSON lines: the `postgres`-user child reports each
# setup step to the root parent (docs/database-provisioning.md §4.4).
serde.workspace = true
serde_json.workspace = true
```

and remove `serde_json.workspace = true` (with its comment) from `[dev-dependencies]`, since a normal dependency is available to tests too.

- [ ] **Step 2: Write the failing tests**

Create `crates/modernweather/src/db/check.rs`:

```rust
//! `db check`.

use anyhow::Context as _;
use mw_store::db_check::{self, Check, Status};
use mw_store::version;
use secrecy::{ExposeSecret as _, SecretString};
use sqlx::postgres::PgConnectOptions;

use super::{say, store};
use crate::args::DbCheck;

pub async fn run(cmd: &DbCheck) -> anyhow::Result<bool> {
    todo!()
}

/// Run every check against `url` and print them. `Ok(false)` when any failed.
pub async fn show(url: &SecretString) -> anyhow::Result<bool> {
    todo!()
}

fn render(c: &Check) -> Vec<String> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_check_shows_its_fix_on_the_next_line() {
        let c = Check {
            name: db_check::LOADED,
            status: Status::Fail,
            detail: "TimescaleDB is installed but not loaded when the server starts.".into(),
            fix: Some("Run `sudo timescaledb-tune`.".into()),
        };
        assert_eq!(
            render(&c),
            [
                "❌ TimescaleDB loaded: TimescaleDB is installed but not loaded when the server starts.",
                "   Fix: Run `sudo timescaledb-tune`."
            ]
        );
    }

    #[test]
    fn a_passing_check_is_one_line() {
        let c = Check { name: db_check::POSTGRES, status: Status::Pass, detail: "17.6".into(), fix: None };
        assert_eq!(render(&c), ["✅ PostgreSQL: 17.6"]);
    }
}
```

Create `crates/modernweather/src/db/local.rs` with the wire format and its test:

```rust
//! The local path (docs/database-provisioning.md §4.4): no `--admin-url`, run as root on
//! the database machine. The parent re-runs this binary as the `postgres` OS user through
//! `runuser`, which connects over the local socket with peer authentication and runs steps
//! 1–4; the parent, still root, runs steps 5–8. A separate process, because changing user
//! inside an async runtime is not safe.
//!
//! The child reports on stderr (`mw_obs::console_banner`, the console writer commands may
//! use), one JSON object per line; anything else it or `runuser` prints is shown as it is.

use std::process::Stdio;

use anyhow::Context as _;
use mw_store::provision::{self, Prepared, Report, Target};
use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnectOptions;
use sqlx::ConnectOptions as _;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

use super::say;

/// One line from the child.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    Report(Report),
    Prepared(Prepared),
}

#[cfg(test)]
mod tests {
    use super::*;
    use mw_store::provision::Step;

    #[test]
    fn a_line_round_trips_and_other_text_is_not_a_line() {
        let line = Line::Report(Report {
            step: Step::CreateLogin,
            ok: true,
            detail: "Login 'modernweather' created".into(),
            fix: None,
        });
        let json = serde_json::to_string(&line).expect("serialises");
        assert_eq!(serde_json::from_str::<Line>(&json).expect("parses"), line);
        assert!(serde_json::from_str::<Line>("runuser: user postgres does not exist").is_err());
    }
}
```

- [ ] **Step 3: Run to verify they fail**

Add `mod check; mod local;` to `db/mod.rs` and run:
`cargo test -p modernweather --bin modernweather db::`
Expected: compile error, `cannot find function say in module super`.

- [ ] **Step 4: Implement `db/mod.rs`**

Replace `crates/modernweather/src/db/mod.rs` with:

```rust
//! `modernweather db`: set up the weather database, and check it
//! (docs/database-provisioning.md §4).
//!
//! These run instead of the daemon and before any subscriber exists, so what they say goes
//! to the console through `mw_obs::console_banner`, as W5 §3.6's recovery commands do.

mod check;
mod init;
mod local;
mod store;

use mw_store::provision::{Report, Step};

use crate::args::DbCommand;

/// Run a `db` command. `Ok(false)` means it ran and reported a failure, so the exit code is 1
/// with nothing more to print.
pub async fn run(command: &DbCommand) -> anyhow::Result<bool> {
    match command {
        DbCommand::Init(cmd) => init::run(cmd).await,
        DbCommand::Check(cmd) => check::run(cmd).await,
        DbCommand::LocalProvision { database, user } => local::child(database, user).await,
    }
}

fn say(text: impl Into<String>) {
    mw_obs::console_banner(&[text.into()]);
}

/// One setup step, as the operator reads it.
fn show(r: &Report) {
    let label = match r.step {
        Step::CheckServer => "Database server",
        Step::CreateLogin => "Login",
        Step::CreateDatabase => "Database",
        Step::EnableExtensions => "TimescaleDB",
        Step::TestLogin => "Connection test",
    };
    let mark = if r.ok { "✅" } else { "❌" };
    let mut lines = vec![format!("{mark} {label}: {}", r.detail)];
    if let Some(fix) = &r.fix {
        lines.push(format!("   Fix: {fix}"));
    }
    mw_obs::console_banner(&lines);
}
```

- [ ] **Step 5: Implement `db/check.rs`**

Replace the three `todo!()` bodies:

```rust
pub async fn run(cmd: &DbCheck) -> anyhow::Result<bool> {
    let url = match &cmd.url {
        Some(url) => SecretString::from(url.clone()),
        None => match store::configured_url(&cmd.config).await? {
            Some(url) => url,
            None => {
                mw_obs::console_banner(&[
                    format!(
                        "❌ Weather database: none is saved in {}",
                        cmd.config.display()
                    ),
                    "   Fix: run `sudo modernweather db init`, or set one up in the management \
                     page under Data storage → Database."
                        .to_string(),
                ]);
                return Ok(false);
            }
        },
    };
    show(&url).await
}

pub async fn show(url: &SecretString) -> anyhow::Result<bool> {
    let options: PgConnectOptions = url.expose_secret().parse().with_context(|| {
        format!("{} is not a PostgreSQL URL", version::redact(url.expose_secret()))
    })?;
    say(format!("Checking {}", version::redact(url.expose_secret())));
    let checks = db_check::run(&options).await;
    for c in &checks {
        mw_obs::console_banner(&render(c));
    }
    Ok(!checks.iter().any(|c| c.status == Status::Fail))
}

fn render(c: &Check) -> Vec<String> {
    let mark = match c.status {
        Status::Pass => "✅",
        Status::Warn => "⚠️",
        Status::Fail => "❌",
    };
    let mut lines = vec![format!("{mark} {}: {}", c.name, c.detail)];
    if let Some(fix) = &c.fix {
        lines.push(format!("   Fix: {fix}"));
    }
    lines
}
```

- [ ] **Step 6: Implement `db/local.rs`**

Add after the `Line` enum:

```rust
/// Where PostgreSQL's socket is on Debian and RHEL; `PGHOST` overrides it.
const SOCKET_DIR: &str = "/var/run/postgresql";

/// Parent: run steps 1–4 as the `postgres` OS user. `Ok(None)` when setup stopped; the
/// failing step has already been shown.
pub async fn provision(
    target: &Target,
    report: &mut (dyn FnMut(&Report) + Send),
) -> anyhow::Result<Option<Prepared>> {
    let exe = std::env::current_exe().context("finding this program's own path")?;
    let mut child = tokio::process::Command::new("runuser")
        .args(["-u", "postgres", "--"])
        .arg(&exe)
        .args(["db", "_local-provision", "--database", target.database(), "--user", target.login()])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("`runuser` could not be started; this needs a Linux machine with PostgreSQL installed")?;

    // The password on stdin, never on a command line.
    let mut stdin = child.stdin.take().context("the child's stdin")?;
    stdin
        .write_all(format!("{}\n", target.password().expose_secret()).as_bytes())
        .await
        .context("handing the password to the postgres-user process")?;
    drop(stdin);

    let stderr = child.stderr.take().context("the child's stderr")?;
    let mut lines = BufReader::new(stderr).lines();
    let mut prepared = None;
    let mut reported = false;
    while let Some(line) = lines.next_line().await? {
        match serde_json::from_str::<Line>(&line) {
            Ok(Line::Report(r)) => {
                reported = true;
                report(&r);
            }
            Ok(Line::Prepared(p)) => prepared = Some(p),
            Err(_) => say(line),
        }
    }
    let status = child.wait().await?;
    if !status.success() && !reported {
        say(
            "The setup could not run as the `postgres` user. Is PostgreSQL installed on this \
             machine? If the database is on another machine, give --admin-url instead.",
        );
    }
    Ok(prepared.filter(|_| status.success()))
}

/// Child (`db _local-provision`), running as the `postgres` OS user.
pub async fn child(database: &str, user: &str) -> anyhow::Result<bool> {
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context("reading the password from the parent")?;
    let password = SecretString::from(line.trim_end_matches(['\r', '\n']).to_string());
    let target = Target::new(database, user, password)?;
    let socket = std::env::var("PGHOST")
        .ok()
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| SOCKET_DIR.to_string());
    let admin = PgConnectOptions::new()
        .host(&socket)
        .username("postgres")
        .database("postgres")
        .disable_statement_logging();
    let mut emit = |r: &Report| send(&Line::Report(r.clone()));
    match provision::prepare(&admin, &target, &mut emit).await {
        Ok(prepared) => {
            send(&Line::Prepared(prepared));
            Ok(true)
        }
        Err(_) => Ok(false),
    }
}

fn send(line: &Line) {
    if let Ok(json) = serde_json::to_string(line) {
        mw_obs::console_banner(&[json]);
    }
}
```

- [ ] **Step 7: Implement `db/init.rs`**

Create `crates/modernweather/src/db/init.rs`:

```rust
//! `db init` (docs/database-provisioning.md §4.3).

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use mw_store::provision::{self, Report, Target};
use mw_store::{ident, version};
use secrecy::{ExposeSecret as _, SecretString};
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions as _, Connection as _};

use super::{check, local, say, show, store};
use crate::args::DbInit;

pub async fn run(cmd: &DbInit) -> anyhow::Result<bool> {
    if cmd.if_unconfigured && store::configured_url(&cmd.config).await?.is_some() {
        say(format!(
            "{} already has a weather database; nothing to do.",
            cmd.config.display()
        ));
        return Ok(true);
    }
    let password = SecretString::from(ident::alphanumeric(provision::PASSWORD_LEN)?);
    let target = Target::new(&cmd.database, &cmd.user, password)?;
    let mut report = |r: &Report| show(r);

    // Steps 1–4, and where the daemon will connect.
    let (prepared, host, port) = match &cmd.admin_url {
        Some(url) => {
            let admin = admin_options(url, cmd.admin_password_file.as_deref())?;
            wait_for(&admin, cmd.wait).await;
            let host = cmd.host.clone().unwrap_or_else(|| admin.get_host().to_string());
            let port = cmd.port.unwrap_or(admin.get_port());
            match provision::prepare(&admin, &target, &mut report).await {
                Ok(prepared) => (prepared, host, port),
                Err(_) => return Ok(false),
            }
        }
        None => {
            anyhow::ensure!(
                store::effective_uid() == Some(0),
                "run this with sudo on the database machine, or give --admin-url"
            );
            match local::provision(&target, &mut report).await? {
                Some(prepared) => (
                    prepared,
                    cmd.host.clone().unwrap_or_else(|| "127.0.0.1".to_string()),
                    cmd.port.unwrap_or(5432),
                ),
                None => return Ok(false),
            }
        }
    };

    // Step 5.
    let url = provision::app_url(&target, &host, port, &cmd.sslmode);
    if provision::test_login(&url, &target, &host, &prepared, &mut report)
        .await
        .is_err()
    {
        return Ok(false);
    }

    // Steps 6–8.
    store::save_url(&cmd.config, &url).await?;
    say(format!(
        "✅ Saved in {}: ModernWeather will connect to {}",
        cmd.config.display(),
        version::redact(url.expose_secret())
    ));
    if cmd.restart {
        restart();
    }
    say("");
    check::show(&url).await
}

/// The admin connection. The password comes from the file, else `PGPASSWORD`, else the URL;
/// the documentation shows only the first two, so it never appears in a process listing.
fn admin_options(url: &str, password_file: Option<&Path>) -> anyhow::Result<PgConnectOptions> {
    let options: PgConnectOptions = url
        .parse()
        .context("--admin-url is not a PostgreSQL URL, such as postgres://postgres@db.lan/postgres")?;
    let password = match password_file {
        Some(path) => Some(first_line(path)?),
        None => std::env::var("PGPASSWORD").ok().filter(|p| !p.is_empty()),
    };
    Ok(match password {
        Some(p) => options.password(&p),
        None => options,
    })
}

fn first_line(path: &Path) -> anyhow::Result<String> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let line = text.lines().next().unwrap_or("").to_string();
    anyhow::ensure!(!line.is_empty(), "{} is empty", path.display());
    Ok(line)
}

/// `--wait`: retry until the server answers or time runs out. A server that answers with an
/// error (a wrong password, say) has answered, so waiting stops and step 1 reports it.
async fn wait_for(admin: &PgConnectOptions, wait: Duration) {
    if wait.is_zero() {
        return;
    }
    let deadline = Instant::now() + wait;
    let mut said = false;
    loop {
        match tokio::time::timeout(Duration::from_secs(10), admin.connect()).await {
            Ok(Ok(conn)) => {
                let _ = conn.close().await;
                return;
            }
            Ok(Err(e)) if e.as_database_error().is_some() => return,
            _ => {}
        }
        if Instant::now() >= deadline {
            return;
        }
        if !said {
            say("Waiting for the database server to accept connections…");
            said = true;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// Step 7. The daemon reads its database setting only when it starts.
fn restart() {
    if !Path::new("/run/systemd/system").exists() {
        return;
    }
    let systemctl = |args: &[&str]| {
        std::process::Command::new("systemctl")
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if !systemctl(&["is-active", "--quiet", "modernweather"]) {
        say("ModernWeather is not running yet. Start it with: sudo systemctl enable --now modernweather");
    } else if systemctl(&["try-restart", "modernweather"]) {
        say("✅ Restarted ModernWeather so it uses the new connection");
    } else {
        say("❌ ModernWeather could not be restarted. Run: sudo systemctl restart modernweather");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_file_is_read_to_its_first_line() {
        let path = std::env::temp_dir().join(format!("mw-db-init-pw-{}", std::process::id()));
        std::fs::write(&path, "s3cret\nignored\n").expect("writes");
        assert_eq!(first_line(&path).expect("reads"), "s3cret");
        std::fs::write(&path, "").expect("writes");
        assert!(first_line(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_bad_admin_url_is_refused_with_an_example() {
        let e = admin_options("mysql://x", None).expect_err("refused");
        assert!(e.to_string().contains("postgres://"), "{e}");
    }
}
```

- [ ] **Step 8: Run the tests**

Run: `cargo test -p modernweather --bin modernweather db::`
Expected: all pass. `db::run` is still unused until Task 12.

- [ ] **Step 9: Commit**

```bash
git add crates/modernweather/src/db crates/modernweather/Cargo.toml Cargo.lock
git commit -m "modernweather: db init, db check and the local setup path"
```

---

### Task 12: Dispatch from `main`

**Files:**
- Modify: `crates/modernweather/src/main.rs`

- [ ] **Step 1: Add the arm**

In `main`, before the `Ok(args::Parsed::Command(command))` arm (replacing the temporary arm from Task 9 if you added it):

```rust
        // docs/database-provisioning.md §4: setup and diagnosis, run instead of the daemon.
        // `Ok(false)` has already said what failed.
        Ok(args::Parsed::Db(command)) => {
            return match db::run(&command).await {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::FAILURE,
                Err(e) => {
                    args::fatal(&format!("{e:#}"));
                    ExitCode::FAILURE
                }
            }
        }
```

- [ ] **Step 2: Build, lint, test**

Run:

```bash
cargo clippy -p modernweather -p mw-store --all-targets -- -D warnings
cargo test -p modernweather -p mw-store
cargo xtask gate-layout
```

Expected: no warnings; all tests pass; the layout gate passes (no print macros outside the allowed files, `anyhow` only in `modernweather`).

- [ ] **Step 3: Try it by hand against the test container**

Use a separate login so the shared database is untouched. The password goes through a file, never the command line:

```bash
printf '%s\n' "$PGPASSWORD" > /tmp/mw-admin-pw && chmod 600 /tmp/mw-admin-pw
cargo run -p modernweather -- db init --config /tmp/mw-try/config.db \
  --admin-url "postgres://postgres@127.0.0.1:55432/postgres" \
  --admin-password-file /tmp/mw-admin-pw --database mw_try --user mw_try --no-restart
cargo run -p modernweather -- db check --config /tmp/mw-try/config.db
cargo run -p modernweather -- db init --config /tmp/mw-try/config.db --if-unconfigured \
  --admin-url "postgres://postgres@127.0.0.1:55432/postgres" --admin-password-file /tmp/mw-admin-pw
```

(Create `/tmp/mw-try` first: `mkdir -p /tmp/mw-try`.)

Expected:
1. Five ✅ step lines, a "Saved in /tmp/mw-try/config.db" line with the password shown as `***`, then the `db check` list with no ❌ ("Weather tables: Empty…").
2. The same check list; exit code 0 (`echo $?`).
3. "…already has a weather database; nothing to do." and exit 0.

Then run `cargo run -p modernweather -- db init` with no `--admin-url` as a normal user. Expected: `modernweather: run this with sudo on the database machine, or give --admin-url`, exit 1.

Clean up: `rm -rf /tmp/mw-try /tmp/mw-admin-pw` and `psql -h 127.0.0.1 -p 55432 -U postgres -c 'DROP DATABASE mw_try WITH (FORCE)' -c 'DROP ROLE mw_try'`.

- [ ] **Step 4: Commit**

```bash
git add crates/modernweather/src/main.rs
git commit -m "modernweather: run db commands from main"
```

---

### Task 13: The local path, end to end on Debian

Spec §12 row "Local path": `sudo modernweather db init` on Debian with PostgreSQL 17 from PGDG and TimescaleDB from Timescale's repository, then the daemon migrates and `db check` passes.

**Files:**
- Create: `ci/db/local-provision/run.sh`
- Create: `ci/db/local-provision/inside.sh`

- [ ] **Step 1: Write the outer script**

`ci/db/local-provision/run.sh`:

```bash
#!/usr/bin/env bash
# `sudo modernweather db init` end to end on Debian with Timescale's packages
# (docs/database-provisioning.md §12, "Local path").
#
# Usage: ci/db/local-provision/run.sh <path to an x86_64 Linux modernweather binary>
# Build one with: cargo xtask dist --target x86_64-unknown-linux-musl
set -euo pipefail
[ $# -eq 1 ] || { echo "usage: $0 <linux-amd64 modernweather binary>" >&2; exit 2; }
bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
here="$(cd "$(dirname "$0")" && pwd)"
docker run --rm --platform linux/amd64 \
  -v "$bin:/usr/bin/modernweather:ro" \
  -v "$here/inside.sh:/inside.sh:ro" \
  debian:bookworm bash /inside.sh
```

- [ ] **Step 2: Write the inner script**

`ci/db/local-provision/inside.sh`. The repository commands follow Timescale's self-hosted Linux install guide (<https://www.tigerdata.com/docs/self-hosted/latest/install/installation-linux>); check them against it if a step fails.

```bash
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
echo "local path: OK"
```

```bash
chmod +x ci/db/local-provision/run.sh ci/db/local-provision/inside.sh
```

- [ ] **Step 3: Run it**

```bash
cargo xtask dist --target x86_64-unknown-linux-musl
ci/db/local-provision/run.sh target/x86_64-unknown-linux-musl/dist/modernweather
```

(If `xtask dist` puts the binary elsewhere, it prints the path; use that.)

Expected: the run ends with `local path: OK`. The `db init` output shows five ✅ lines and "ModernWeather is not running yet…" is absent (`--no-restart`). `db check` shows ✅ for every check, including "Weather tables: Up to date (…)".

Investigate any failure; do not edit the script to skip a step. The likeliest failure is a Timescale repository command that has changed; compare with the guide linked above.

- [ ] **Step 4: Commit**

```bash
git add ci/db/local-provision
git commit -m "ci: run sudo modernweather db init end to end on Debian"
```

---

### Task 14: Full verification

- [ ] **Step 1: Format, lint, test, layout**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask gate-layout
```

Expected: all clean.

- [ ] **Step 2: Database gate**

```bash
cargo xtask db-tests
```

Expected: every declared test passes — plan 1's eight migrator tests plus this plan's six.

- [ ] **Step 3: Stop the test database**

```bash
docker stop mw-db-tests
```

---

## Spec coverage (B1–B3)

| Spec item | Task |
|---|---|
| §4.1 `mw_store::provision`: step enum, success/failure detail, no CLI/`config.db`/systemd knowledge | 2–5 |
| §4.2 `db init` / `db check` flags and defaults; hidden `_local-provision` | 9 |
| §4.2 hidden `_make-secret` | plan 3 (C2, Compose) |
| §4.3 step 1: PostgreSQL ≥ 17, TimescaleDB available, preloaded (fix: `timescaledb-tune`) | 3, 5 |
| §4.3 step 2: create or alter the login, new 32-char password every run, `scram-sha-256` | 1, 5 |
| §4.3 step 3: create the database; hand over an empty one; refuse a non-empty one, naming the owner | 5 |
| §4.3 step 4: `timescaledb`, then Toolkit if available, else a note | 5 |
| §4.3 step 5: TCP test, `pg_hba.conf` path and line on `28000`/`28P01`, file not edited | 5 |
| §4.3 step 6: `config_admin::apply(PutWeatherDatabase)` after the config migrator; chown/0640 as root | 10 |
| §4.3 step 7: `systemctl try-restart`, `--no-restart`, skipped without systemd | 11 |
| §4.3 step 8: redacted URL, then `db check` | 11 |
| `--if-unconfigured`, `--wait`, "run with sudo … or give `--admin-url`" | 9, 11, 12 |
| §4.4 `--admin-url` with password from URL, file or `PGPASSWORD` | 11 |
| §4.4 local path: password on stdin, `runuser`, JSON step reports, child runs 1–4, parent 5–8 | 11, 13 |
| §4.5 `db check`: each check ✅/❌ with fix, Toolkit not a ❌, schema state, non-zero exit | 6, 7, 11 |
| §4.6 not ported: `pg_hba` editing, `postgres` password, prompts, `--reprovision` | not built |
| §3.3 `timescaledb`-missing hint | 8 |
| §12 `db init --admin-url`: fresh, second run, after losing `config.db` (= second run), refused non-empty, `--if-unconfigured` | 5, 10, 12 |
| §12 local path on Debian | 13 |
| §12 `db check`: Part A fixtures | 6 (all schema states), 7 |
| §12 `db check`: Apache-only build, non-preloaded TimescaleDB | 6 (unit: facts from such servers) |
