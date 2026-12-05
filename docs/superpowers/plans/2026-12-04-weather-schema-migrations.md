# Weather Schema Migrations in the Daemon — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `db:postgres` creates and upgrades the weather schema from the migrations the binary embeds, and refuses databases it cannot safely migrate (work item **A1** of `docs/database-provisioning.md`).

**Architecture:** A new module `mw_store::schema` holds `WEATHER_MIGRATOR` (`sqlx::migrate!("../../migrations")`), a pure classifier over the `_sqlx_migrations` ledger, `inspect` (reads the ledger) and `migrate` (inspects, refuses or runs sqlx's migrator). `db:postgres`'s `connect()` calls `migrate` after the version assertion and before the pool is published. The conformance harness stops applying migrations with `psql` (which leaves no ledger and would now be refused) and lets the daemon create the schema instead.

**Tech Stack:** Rust, sqlx 0.8.6 (`migrate` feature, PostgreSQL), TimescaleDB, tokio, thiserror.

**Spec:** `docs/database-provisioning.md` §3 (Part A), §12 (testing row "Part A"), §13 (A1).

**This is plan 1 of 3.** Plan 2 covers B1–B3 (`modernweather db init` / `db check`, `mw_store::provision`). Plan 3 covers C1–C4 (Helm, Compose, install guides, DESIGN.md). Two §3 items are deliberately left to later plans:

- The `timescaledb`-missing hint ("run `modernweather db init`, or …", §3.3 last row) names a command that does not exist until plan 2, so plan 2 adds it.
- The DESIGN.md D-8 clarification (§11) is C4, in plan 3.

---

## Before you start

**Branch and worktree.** Several agents share the main checkout; never `git switch` there. The spec lives on branch `docs/database-provisioning`, not yet on `main`, so branch from it:

```bash
cd /Users/cjs/dev/modernweather
git fetch origin
git worktree add .claude/worktrees/weather-migrator -b store/weather-migrator docs/database-provisioning
cd .claude/worktrees/weather-migrator
```

All paths below are relative to that worktree.

**A database for the database tests.** `crates/mw-store/tests/db.rs` needs a real TimescaleDB and is run through `cargo xtask db-tests`, which reads the standard libpq variables:

```bash
docker run -d --rm --name mw-db-tests -p 55432:5432 \
  -e POSTGRES_PASSWORD=mwtest timescale/timescaledb-ha:pg17
export PGHOST=127.0.0.1 PGPORT=55432 PGUSER=postgres PGPASSWORD=mwtest
```

(This is a throwaway test container; the password is not a secret.)

**Facts about this codebase you need:**

- `crates/mw-store/tests/db.rs` tests are all `#[tokio::test]` + `#[ignore = "..."]`. The gate `cargo xtask db-tests` runs them and **requires every test name to be listed in `DECLARED` in `xtask/src/dbtests.rs`**; the unit test `declared_matches_the_test_file` (run with `cargo test -p xtask`) fails if the two sets differ. Each db test must also call `touched(&pool, "<test name>")`, which runs `SELECT count(*) FROM observations` on that pool and records evidence the test reached the database.
- `expect(...)` messages in the test harness that mean "the environment is wrong" are listed in `HARNESS_FAILURES` in `xtask/src/dbtests.rs`, so the gate reports "no verdict" rather than "tests failed".
- `ci/layers.toml` rule `no-stdout-logging` forbids the stdout/stderr print macros (and even their names in comments) everywhere except three files. Log with `tracing` only.
- Errors that the supervisor sees are `mw_component::ComponentError::tick(what, source)`; it is always retryable with backoff. Severity for the log comes from `mw_types::Classify::class()` (`Class::RETRYABLE` or `Class::Fatal`).
- sqlx's `Migrator::run` takes a PostgreSQL advisory lock, re-reads `_sqlx_migrations` after taking it, and applies each pending migration in its own transaction.
- Cargo does **not** rebuild `mw-store` when a new file appears in `migrations/` (same as the existing configuration migrator). After adding a migration, `touch crates/mw-store/src/schema.rs`.

## File map

| File | Change | Responsibility |
|---|---|---|
| `crates/mw-store/src/schema.rs` | create | `WEATHER_MIGRATOR`, `SchemaState`, `SchemaError`, `file_name`, `state_of`, `inspect`, `migrate`, unit tests |
| `crates/mw-store/src/lib.rs` | modify | declare and re-export `schema` |
| `crates/mw-store/src/version.rs` | modify | make `transport_failure` `pub(crate)` |
| `crates/mw-store/src/pg.rs` | modify | `connect()` applies the schema after `assert_version` |
| `crates/mw-store/tests/db.rs` | modify | scratch-database helpers, seven migrator tests, `prepare()` uses `schema::migrate` |
| `xtask/src/dbtests.rs` | modify | `DECLARED` and `HARNESS_FAILURES` |
| `xtask/src/conformance.rs` | modify | stop applying migrations with `psql`; a daemon start creates the schema |
| `ci/conformance/README.md` | modify | the step list matches the new order |
| `docs/backup-and-restore.md` | modify | restore step 1 must leave a migration record |

---

### Task 1: The embedded migrator and migration file names

**Files:**
- Create: `crates/mw-store/src/schema.rs`
- Modify: `crates/mw-store/src/lib.rs`

- [ ] **Step 1: Write the failing test**

Create `crates/mw-store/src/schema.rs`:

```rust
//! The weather schema: the migrations this build embeds, and applying them (**D-8**).
//!
//! `db:postgres` runs [`migrate`] after the version assertion and before it publishes the
//! pool, so nothing writes into a schema this binary does not understand.
//! docs/database-provisioning.md §3 is the design.

use sqlx::migrate::Migrator;

/// `migrations/*.sql`. `sqlx::migrate!` reads only the top level, so the SQLite
/// configuration migrations in `migrations/config/` are not included.
///
/// Cargo does not notice a new file in `migrations/`; touch this file after adding one.
pub static WEATHER_MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// The file a migration version came from, e.g. `20261028165610_initial_schema.sql`, or
/// the bare version when this build does not have it.
pub fn file_name(version: i64) -> String {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_migrator_embeds_every_top_level_weather_migration_and_nothing_else() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .expect("migrations/ is readable")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".sql"))
            .collect();
        files.sort();
        let embedded: Vec<String> = WEATHER_MIGRATOR.iter().map(|m| file_name(m.version)).collect();
        assert_eq!(embedded, files);
    }

    #[test]
    fn a_version_this_build_does_not_have_is_named_by_number() {
        assert_eq!(file_name(1), "1");
    }
}
```

Add to `crates/mw-store/src/lib.rs`, after the `registry` module and before `schedule` (alphabetical, like the rest):

```rust
/// The weather schema's embedded migrations and the step that applies them (D-8).
pub mod schema;
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p mw-store --lib schema::`
Expected: both tests FAIL with a panic `not yet implemented` (and a clippy-level `todo` warning at build).

- [ ] **Step 3: Implement `file_name`**

Replace the `todo!()` body:

```rust
pub fn file_name(version: i64) -> String {
    // sqlx stores the description with the file name's underscores turned into spaces.
    WEATHER_MIGRATOR
        .iter()
        .find(|m| m.version == version)
        .map_or_else(
            || version.to_string(),
            |m| format!("{}_{}.sql", m.version, m.description.replace(' ', "_")),
        )
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p mw-store --lib schema::`
Expected: 2 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-store/src/schema.rs crates/mw-store/src/lib.rs
git commit -m "store: embed the weather migrations in mw-store"
```

---

### Task 2: Classify a database by its migration ledger

A pure function over the ledger's `(version, checksum)` rows, so every decision of spec §3.2/§3.3 is unit-tested without a database.

**Files:**
- Modify: `crates/mw-store/src/schema.rs`

- [ ] **Step 1: Write the failing tests**

Add the type and a stub after `file_name` in `schema.rs`:

```rust
/// What a weather database holds, measured against [`WEATHER_MIGRATOR`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaState {
    /// No migration record and no `observations`: a new or user-created empty database.
    Empty,
    /// Every embedded migration is applied and nothing else is.
    Current,
    /// Managed by ModernWeather; these embedded versions are not applied yet, oldest first.
    Pending(Vec<i64>),
    /// A migration is recorded that this build does not have: the newest such version.
    Newer(i64),
    /// A recorded migration's checksum differs from this build's file: the oldest such.
    Modified(i64),
    /// `observations` exists but there is no migration record.
    Unmanaged,
}

/// The state of a database that has a ledger, from its `(version, checksum)` rows.
///
/// Newer wins over Modified, which wins over Pending: a database ahead of this build is
/// refused whatever else is true of it.
fn state_of(applied: &[(i64, Vec<u8>)]) -> SchemaState {
    todo!()
}
```

Add to the `tests` module:

```rust
    fn full_ledger() -> Vec<(i64, Vec<u8>)> {
        WEATHER_MIGRATOR
            .iter()
            .map(|m| (m.version, m.checksum.to_vec()))
            .collect()
    }

    fn versions() -> Vec<i64> {
        WEATHER_MIGRATOR.iter().map(|m| m.version).collect()
    }

    #[test]
    fn a_ledger_with_every_migration_is_current() {
        assert_eq!(state_of(&full_ledger()), SchemaState::Current);
    }

    #[test]
    fn an_empty_ledger_has_every_migration_pending() {
        assert_eq!(state_of(&[]), SchemaState::Pending(versions()));
    }

    #[test]
    fn a_ledger_missing_the_last_migration_has_only_that_one_pending() {
        let mut ledger = full_ledger();
        let (last, _) = ledger.pop().expect("at least one migration");
        assert_eq!(state_of(&ledger), SchemaState::Pending(vec![last]));
    }

    #[test]
    fn a_recorded_migration_this_build_lacks_is_newer() {
        let mut ledger = full_ledger();
        ledger.push((99_991_231_000_000, vec![0]));
        ledger.push((99_991_231_000_001, vec![0]));
        assert_eq!(state_of(&ledger), SchemaState::Newer(99_991_231_000_001));
    }

    #[test]
    fn a_changed_checksum_is_modified_and_names_the_oldest() {
        let mut ledger = full_ledger();
        ledger[1].1 = vec![0];
        ledger[2].1 = vec![0];
        assert_eq!(state_of(&ledger), SchemaState::Modified(ledger[1].0));
    }

    #[test]
    fn newer_wins_over_modified() {
        let mut ledger = full_ledger();
        ledger[0].1 = vec![0];
        ledger.push((99_991_231_000_000, vec![0]));
        assert_eq!(state_of(&ledger), SchemaState::Newer(99_991_231_000_000));
    }
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p mw-store --lib schema::`
Expected: the six new tests FAIL with `not yet implemented`; the two from Task 1 pass.

- [ ] **Step 3: Implement `state_of`**

Add `use std::collections::BTreeMap;` at the top of the file and replace the body:

```rust
fn state_of(applied: &[(i64, Vec<u8>)]) -> SchemaState {
    let embedded: BTreeMap<i64, &[u8]> = WEATHER_MIGRATOR
        .iter()
        .map(|m| (m.version, m.checksum.as_ref()))
        .collect();

    if let Some(newest) = applied
        .iter()
        .map(|(v, _)| *v)
        .filter(|v| !embedded.contains_key(v))
        .max()
    {
        return SchemaState::Newer(newest);
    }
    if let Some(changed) = applied
        .iter()
        .filter(|(v, c)| embedded.get(v).is_some_and(|e| *e != c.as_slice()))
        .map(|(v, _)| *v)
        .min()
    {
        return SchemaState::Modified(changed);
    }
    let pending: Vec<i64> = embedded
        .keys()
        .copied()
        .filter(|v| !applied.iter().any(|(a, _)| a == v))
        .collect();
    if pending.is_empty() {
        SchemaState::Current
    } else {
        SchemaState::Pending(pending)
    }
}
```

`state_of` is unused outside tests until Task 4; if the build warns `dead_code`, leave it — Task 4 removes the warning. Do not add `#[allow]`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p mw-store --lib schema::`
Expected: 8 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-store/src/schema.rs
git commit -m "store: classify a weather database by its migration ledger"
```

---

### Task 3: The schema error and its classification

**Files:**
- Modify: `crates/mw-store/src/schema.rs`
- Modify: `crates/mw-store/src/version.rs` (the `fn transport_failure` line, ~line 196)

- [ ] **Step 1: Write the failing tests**

Add to the `tests` module in `schema.rs`:

```rust
    use mw_types::{Class, Classify as _};
    use sqlx::migrate::MigrateError;

    fn first() -> i64 {
        WEATHER_MIGRATOR.iter().next().expect("at least one migration").version
    }

    #[test]
    fn a_failed_migration_names_its_file() {
        let e = SchemaError::from(MigrateError::ExecuteMigration(sqlx::Error::RowNotFound, first()));
        assert!(
            matches!(&e, SchemaError::Failed { file, .. } if file == "20261028165610_initial_schema.sql"),
            "{e:?}"
        );
        assert!(e.to_string().contains("20261028165610_initial_schema.sql"));
        assert_eq!(e.class(), Class::Fatal);
    }

    #[test]
    fn a_migration_cut_off_by_the_connection_is_retryable() {
        let e = SchemaError::from(MigrateError::ExecuteMigration(sqlx::Error::PoolTimedOut, first()));
        assert_eq!(e.class(), Class::RETRYABLE);
    }

    #[test]
    fn sqlx_refusals_map_onto_the_specs_messages() {
        let newer = SchemaError::from(MigrateError::VersionMissing(99_991_231_000_000));
        assert_eq!(
            newer.to_string(),
            "the weather database was migrated by a newer ModernWeather (migration \
             99991231000000); install that version or newer"
        );
        let changed = SchemaError::from(MigrateError::VersionMismatch(first()));
        assert!(
            changed.to_string().contains("20261028165610_initial_schema.sql"),
            "{changed}"
        );
        assert_eq!(
            SchemaError::Unmanaged.to_string(),
            "this database has tables but no migration record; ModernWeather can only set \
             up an empty database"
        );
    }
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p mw-store --lib schema::`
Expected: compile error, `cannot find type SchemaError`.

- [ ] **Step 3: Implement `SchemaError`**

In `crates/mw-store/src/version.rs`, change `fn transport_failure(error: &sqlx::Error) -> bool {` to:

```rust
pub(crate) fn transport_failure(error: &sqlx::Error) -> bool {
```

In `schema.rs`, change the import line to `use sqlx::migrate::{MigrateError, Migrator};` and add after `SchemaState`:

```rust
/// Why the weather schema could not be brought up to date.
#[derive(Debug, thiserror::Error)]
pub enum SchemaError {
    #[error(
        "the weather database was migrated by a newer ModernWeather (migration {version}); \
         install that version or newer"
    )]
    Newer { version: i64 },

    #[error(
        "migration {file} in the weather database differs from the one this build has; \
         released migrations never change, so this build will not use it"
    )]
    Modified { file: String },

    #[error(
        "this database has tables but no migration record; ModernWeather can only set up \
         an empty database"
    )]
    Unmanaged,

    #[error("migration {file} failed and was rolled back")]
    Failed {
        file: String,
        #[source]
        source: sqlx::Error,
    },

    #[error("the weather database's migration record could not be read")]
    Database(#[source] sqlx::Error),

    #[error("the weather migrations could not be applied")]
    Migrate(#[source] MigrateError),
}

impl From<MigrateError> for SchemaError {
    fn from(e: MigrateError) -> Self {
        match e {
            MigrateError::ExecuteMigration(source, version) => SchemaError::Failed {
                file: file_name(version),
                source,
            },
            MigrateError::Execute(source) => SchemaError::Database(source),
            MigrateError::VersionMissing(version) => SchemaError::Newer { version },
            MigrateError::VersionMismatch(version) => SchemaError::Modified {
                file: file_name(version),
            },
            other => SchemaError::Migrate(other),
        }
    }
}

impl mw_types::Classify for SchemaError {
    /// A lost connection is retryable; a database this build refuses, or a migration the
    /// server rejected, is not fixed by asking again.
    fn class(&self) -> mw_types::Class {
        match self {
            SchemaError::Database(source) | SchemaError::Failed { source, .. }
                if crate::version::transport_failure(source) =>
            {
                mw_types::Class::RETRYABLE
            }
            _ => mw_types::Class::Fatal,
        }
    }
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p mw-store --lib`
Expected: all pass, including the 11 in `schema::tests` and the existing `version::tests`.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-store/src/schema.rs crates/mw-store/src/version.rs
git commit -m "store: name and classify weather schema failures"
```

---

### Task 4: `inspect` and `migrate`, tested against a real database

**Files:**
- Modify: `crates/mw-store/src/schema.rs`
- Modify: `crates/mw-store/src/lib.rs`
- Modify: `crates/mw-store/tests/db.rs`
- Modify: `xtask/src/dbtests.rs`

- [ ] **Step 1: Add scratch-database helpers to `tests/db.rs`**

The migrator tests need databases whose schema they control; the shared database is migrated by `prepare()`. Add `use mw_store::schema::{self, SchemaError, SchemaState};` to the `use` block at the top, then add after `prepare()`:

```rust
/// A pool on database `name` of the test server.
async fn connect_to(name: &str) -> PgPool {
    let options: sqlx::postgres::PgConnectOptions =
        url().parse().expect("MW_DB_TESTS_URL is a URL");
    sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect_with(options.database(name))
        .await
        .expect("MW_DB_TESTS_URL names a reachable server")
}

/// A new, empty database `name` with `timescaledb`, dropped first if an earlier run left it.
async fn scratch(name: &str) -> PgPool {
    let admin = connect_to("postgres").await;
    for sql in [
        format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"),
        format!("CREATE DATABASE \"{name}\""),
    ] {
        sqlx::query(&sql)
            .execute(&admin)
            .await
            .expect("the test login can create and drop scratch databases");
    }
    admin.close().await;
    let pool = connect_to(name).await;
    sqlx::query("CREATE EXTENSION IF NOT EXISTS timescaledb")
        .execute(&pool)
        .await
        .expect("the server has the timescaledb extension available (D-2)");
    pool
}

/// Close `pool` and drop its scratch database. Each one runs TimescaleDB background
/// workers, and the server has a fixed number of them.
async fn drop_scratch(pool: PgPool, name: &str) {
    pool.close().await;
    let admin = connect_to("postgres").await;
    sqlx::query(&format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"))
        .execute(&admin)
        .await
        .expect("the test login can create and drop scratch databases");
    admin.close().await;
}

async fn ledger_rows(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(pool)
        .await
        .expect("_sqlx_migrations is readable")
}

async fn state(pool: &PgPool) -> SchemaState {
    let mut conn = pool.acquire().await.expect("a connection");
    schema::inspect(&mut conn).await.expect("the schema can be inspected")
}
```

`connect_to("postgres")` is correct because the gate's server is the `timescaledb-ha` image, where the `postgres` database always exists and the login is a superuser (it already runs `CREATE EXTENSION`).

- [ ] **Step 2: Write the first three database tests**

Add at the end of `tests/db.rs`:

```rust
/// docs/database-provisioning.md §3.3, "Empty database": every migration applies.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn the_weather_migrator_sets_up_an_empty_database() {
    let name = "mw_schema_empty";
    let pool = scratch(name).await;
    assert_eq!(state(&pool).await, SchemaState::Empty);

    let applied = schema::migrate(&pool).await.expect("an empty database migrates");

    let all: Vec<i64> = schema::WEATHER_MIGRATOR.iter().map(|m| m.version).collect();
    assert_eq!(applied, all);
    assert_eq!(state(&pool).await, SchemaState::Current);
    assert_eq!(ledger_rows(&pool).await, all.len() as i64);
    touched(&pool, "the_weather_migrator_sets_up_an_empty_database").await;
    drop_scratch(pool, name).await;
}

/// §3.3, "Up to date": nothing runs.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_current_weather_database_runs_no_migration() {
    let name = "mw_schema_current";
    let pool = scratch(name).await;
    schema::migrate(&pool).await.expect("an empty database migrates");
    let before: Vec<(i64, DateTime<Utc>)> =
        sqlx::query_as("SELECT version, installed_on FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&pool)
            .await
            .expect("_sqlx_migrations is readable");

    let applied = schema::migrate(&pool).await.expect("a current database is accepted");

    assert!(applied.is_empty(), "{applied:?}");
    let after: Vec<(i64, DateTime<Utc>)> =
        sqlx::query_as("SELECT version, installed_on FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&pool)
            .await
            .expect("_sqlx_migrations is readable");
    assert_eq!(before, after);
    touched(&pool, "a_current_weather_database_runs_no_migration").await;
    drop_scratch(pool, name).await;
}

/// §3.3, "Behind": only the pending migration applies.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_weather_database_one_migration_behind_applies_only_that_one() {
    let name = "mw_schema_behind";
    let pool = scratch(name).await;
    let all: Vec<sqlx::migrate::Migration> = schema::WEATHER_MIGRATOR.iter().cloned().collect();
    let (last, older) = all.split_last().expect("at least one migration");
    // An older build's migrator. The fields are sqlx's doc-hidden ones; fine in a test.
    let older_build = sqlx::migrate::Migrator {
        migrations: std::borrow::Cow::Owned(older.to_vec()),
        ..sqlx::migrate::Migrator::DEFAULT
    };
    older_build.run(&pool).await.expect("the older build's migrations apply");
    assert_eq!(state(&pool).await, SchemaState::Pending(vec![last.version]));

    let applied = schema::migrate(&pool).await.expect("a database behind migrates");

    assert_eq!(applied, vec![last.version]);
    assert_eq!(state(&pool).await, SchemaState::Current);
    touched(&pool, "a_weather_database_one_migration_behind_applies_only_that_one").await;
    drop_scratch(pool, name).await;
}
```

Add the three names to the end of `DECLARED` in `xtask/src/dbtests.rs`:

```rust
    // docs/database-provisioning.md §3.3: `db:postgres` migrates the weather schema itself.
    // Each runs in its own scratch database, because the shared one is already migrated.
    "the_weather_migrator_sets_up_an_empty_database",
    "a_current_weather_database_runs_no_migration",
    "a_weather_database_one_migration_behind_applies_only_that_one",
```

And add the two new environment `expect` messages to `HARNESS_FAILURES`:

```rust
    "MW_DB_TESTS_URL is a URL",
    "the test login can create and drop scratch databases",
```

- [ ] **Step 3: Run them to verify they fail**

Run: `cargo test -p mw-store --test db --no-run`
Expected: compile errors `cannot find function inspect in module schema` and `cannot find function migrate`.

- [ ] **Step 4: Implement `inspect` and `migrate`**

In `schema.rs`, extend the imports:

```rust
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::{PgConnection, PgPool};
use tracing::info;
```

Add after `state_of`:

```rust
/// Read the database's migration record and say what it holds (spec §3.2).
pub async fn inspect(conn: &mut PgConnection) -> Result<SchemaState, SchemaError> {
    let (ledger, observations): (bool, bool) = sqlx::query_as(
        "SELECT to_regclass('public._sqlx_migrations') IS NOT NULL, \
                to_regclass('public.observations') IS NOT NULL",
    )
    .fetch_one(&mut *conn)
    .await
    .map_err(SchemaError::Database)?;
    if !ledger {
        return Ok(if observations {
            SchemaState::Unmanaged
        } else {
            SchemaState::Empty
        });
    }
    let applied: Vec<(i64, Vec<u8>)> =
        sqlx::query_as("SELECT version, checksum FROM public._sqlx_migrations ORDER BY version")
            .fetch_all(&mut *conn)
            .await
            .map_err(SchemaError::Database)?;
    Ok(state_of(&applied))
}

/// Bring the weather schema up to date, or refuse (spec §3.3). Returns the versions that
/// were pending, oldest first; empty when the database was already current.
///
/// The inspection is advisory: two daemons may both see migrations pending, and sqlx's
/// advisory lock makes the second find nothing left to do.
pub async fn migrate(pool: &PgPool) -> Result<Vec<i64>, SchemaError> {
    let state = {
        let mut conn = pool.acquire().await.map_err(SchemaError::Database)?;
        inspect(&mut conn).await?
    };
    let pending = match state {
        SchemaState::Current => return Ok(Vec::new()),
        SchemaState::Empty => WEATHER_MIGRATOR.iter().map(|m| m.version).collect(),
        SchemaState::Pending(pending) => pending,
        SchemaState::Newer(version) => return Err(SchemaError::Newer { version }),
        SchemaState::Modified(version) => {
            return Err(SchemaError::Modified {
                file: file_name(version),
            })
        }
        SchemaState::Unmanaged => return Err(SchemaError::Unmanaged),
    };
    let files: Vec<String> = pending.iter().map(|v| file_name(*v)).collect();
    info!(count = files.len(), migrations = ?files, "applying weather database migrations");
    WEATHER_MIGRATOR.run(pool).await?;
    Ok(pending)
}
```

In `crates/mw-store/src/lib.rs`, add beside the other `pub use` lines:

```rust
pub use crate::schema::{SchemaError, SchemaState, WEATHER_MIGRATOR};
```

- [ ] **Step 5: Run the unit tests, then the database tests**

Run: `cargo test -p mw-store --lib && cargo test -p xtask dbtests`
Expected: all pass (`declared_matches_the_test_file` confirms `DECLARED` matches).

Run (with the `PG*` variables from "Before you start" exported): `cargo xtask db-tests`
Expected: the gate reports every declared test passed, including the three new ones.

- [ ] **Step 6: Commit**

```bash
git add crates/mw-store/src/schema.rs crates/mw-store/src/lib.rs crates/mw-store/tests/db.rs xtask/src/dbtests.rs
git commit -m "store: inspect and migrate the weather schema"
```

---

### Task 5: The refusals and two daemons at once

These exercise behaviour already implemented in Tasks 2–4, against a real server. They should pass on the first run; if one fails, find out why before changing anything.

**Files:**
- Modify: `crates/mw-store/tests/db.rs`
- Modify: `xtask/src/dbtests.rs`

- [ ] **Step 1: Write the four tests**

Add at the end of `tests/db.rs`:

```rust
/// §3.3, "Has a migration this binary lacks": refused, and the database is left alone.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_weather_database_migrated_by_a_newer_build_is_refused() {
    let name = "mw_schema_newer";
    let pool = scratch(name).await;
    schema::migrate(&pool).await.expect("an empty database migrates");
    sqlx::query(
        "INSERT INTO _sqlx_migrations \
             (version, description, success, checksum, execution_time) \
         VALUES (99991231000000, 'from a newer build', true, '\\x00', 0)",
    )
    .execute(&pool)
    .await
    .expect("a ledger row can be added");

    let e = schema::migrate(&pool).await.expect_err("a newer database is refused");

    assert!(
        matches!(e, SchemaError::Newer { version: 99_991_231_000_000 }),
        "{e:?}"
    );
    assert!(e.to_string().contains("newer ModernWeather"), "{e}");
    touched(&pool, "a_weather_database_migrated_by_a_newer_build_is_refused").await;
    drop_scratch(pool, name).await;
}

/// §3.3, "An applied migration's checksum differs": refused, naming the file.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_changed_weather_migration_is_refused_by_its_file_name() {
    let name = "mw_schema_changed";
    let pool = scratch(name).await;
    schema::migrate(&pool).await.expect("an empty database migrates");
    let first = schema::WEATHER_MIGRATOR.iter().next().expect("a migration").version;
    sqlx::query("UPDATE _sqlx_migrations SET checksum = '\\x00' WHERE version = $1")
        .bind(first)
        .execute(&pool)
        .await
        .expect("a ledger row can be changed");

    let e = schema::migrate(&pool).await.expect_err("a changed migration is refused");

    assert!(
        matches!(&e, SchemaError::Modified { file } if file == "20261028165610_initial_schema.sql"),
        "{e:?}"
    );
    touched(&pool, "a_changed_weather_migration_is_refused_by_its_file_name").await;
    drop_scratch(pool, name).await;
}

/// §3.3, "Tables but no migration record": refused before anything is written.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_database_with_tables_but_no_migration_record_is_refused() {
    let name = "mw_schema_unmanaged";
    let pool = scratch(name).await;
    sqlx::query("CREATE TABLE observations (time timestamptz NOT NULL)")
        .execute(&pool)
        .await
        .expect("a hand-made table can be created");

    let e = schema::migrate(&pool).await.expect_err("an unmanaged database is refused");

    assert!(matches!(e, SchemaError::Unmanaged), "{e:?}");
    let ledger: bool =
        sqlx::query_scalar("SELECT to_regclass('public._sqlx_migrations') IS NOT NULL")
            .fetch_one(&pool)
            .await
            .expect("the catalogue is readable");
    assert!(!ledger, "the refusal must not create a migration record");
    touched(&pool, "a_database_with_tables_but_no_migration_record_is_refused").await;
    drop_scratch(pool, name).await;
}

/// §3.3, "Two daemons connect at once": the advisory lock serialises them and both succeed.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn two_daemons_migrating_one_database_at_once_both_succeed() {
    let name = "mw_schema_concurrent";
    let a = scratch(name).await;
    let b = connect_to(name).await;

    let (ra, rb) = tokio::join!(schema::migrate(&a), schema::migrate(&b));

    ra.expect("the first daemon migrates");
    rb.expect("the second daemon migrates or finds nothing to do");
    let all = schema::WEATHER_MIGRATOR.iter().count() as i64;
    assert_eq!(ledger_rows(&a).await, all);
    assert_eq!(state(&a).await, SchemaState::Current);
    touched(&a, "two_daemons_migrating_one_database_at_once_both_succeed").await;
    b.close().await;
    drop_scratch(a, name).await;
}
```

Add the four names to `DECLARED` in `xtask/src/dbtests.rs`, directly after the three from Task 4:

```rust
    "a_weather_database_migrated_by_a_newer_build_is_refused",
    "a_changed_weather_migration_is_refused_by_its_file_name",
    "a_database_with_tables_but_no_migration_record_is_refused",
    "two_daemons_migrating_one_database_at_once_both_succeed",
```

- [ ] **Step 2: Run them**

Run: `cargo test -p xtask dbtests && cargo xtask db-tests`
Expected: the xtask unit tests pass; the gate reports every declared test passed, now including seven migrator tests.

- [ ] **Step 3: Commit**

```bash
git add crates/mw-store/tests/db.rs xtask/src/dbtests.rs
git commit -m "store: test the weather migrator's refusals and concurrent starts"
```

---

### Task 6: The shared test database is migrated the way the daemon does it

**Files:**
- Modify: `crates/mw-store/tests/db.rs` (`prepare()`, ~lines 81–130)

- [ ] **Step 1: Switch `prepare()` to `schema::migrate`**

Replace:

```rust
    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .expect("migrations/ applies through the sqlx migrator");
```

with (keep the `expect` text: `HARNESS_FAILURES` matches it):

```rust
    schema::migrate(&pool)
        .await
        .expect("migrations/ applies through the sqlx migrator");
```

Replace the comment above the `CREATE EXTENSION` call:

```rust
    // The daemon never issues DDL at startup (**D-8**), and the migrations assume
    // `timescaledb` is already installed — exactly as `migrate-twice.sh` and the
    // conformance harness assume it. A test harness is where that assumption is satisfied.
```

with:

```rust
    // The migrations assume `timescaledb` is installed. Creating it needs a superuser, so
    // it is in no migration (docs/database-provisioning.md §3.4).
```

In `prepare()`'s doc comment, replace the sentences from "It is also the **only** place in this repository where the real `sqlx` migrator runs" to the end of that paragraph with:

```rust
/// It runs `mw_store::schema::migrate`, the step `db:postgres` runs, so the shared database
/// is migrated exactly as a daemon would migrate it.
```

- [ ] **Step 2: Run the gate**

Run: `cargo xtask db-tests`
Expected: every declared test passes. (If your test server's `postgres` database was ever migrated with `psql`, `prepare()` now fails with "tables but no migration record" — recreate the container.)

- [ ] **Step 3: Commit**

```bash
git add crates/mw-store/tests/db.rs
git commit -m "store: migrate the shared test database through schema::migrate"
```

---

### Task 7: `db:postgres` applies the schema before publishing the pool

**Files:**
- Modify: `crates/mw-store/src/pg.rs` (imports ~line 47–50; `connect()` ~lines 359–404; new method after `assert_version`)

There is no unit test here: `pg.rs`'s tests run without a database, and the migration behaviour is covered by Tasks 4–5. Task 8's conformance run is the end-to-end check that a real daemon migrates an empty database and then serves.

- [ ] **Step 1: Add the import**

After `use crate::frozen::FrozenReads;` add:

```rust
use crate::schema::{self, SchemaError};
```

- [ ] **Step 2: Replace the tail of `connect()`**

Replace this block at the end of `connect()`:

```rust
        match self.assert_version(&pool).await {
            Ok(()) => {
                self.report_coverage(&pool).await;
                Ok(pool)
            }
            Err(e) => {
                pool.close().await;
                Err(Err(ComponentError::tick(
                    "assert the weather database version (D-62)",
                    e,
                )))
            }
        }
    }
```

with:

```rust
        if let Err(e) = self.assert_version(&pool).await {
            pool.close().await;
            return Err(Err(ComponentError::tick(
                "assert the weather database version (D-62)",
                e,
            )));
        }
        // After the version assertion, so a server that is too old gets that error rather
        // than a failed migration; before the pool is returned, so nothing writes into
        // tables that do not exist yet (docs/database-provisioning.md §3.1).
        let migrated = tokio::select! {
            () = cx.cancelled() => {
                // Closing the pool ends the sessions, so the server rolls back the migration
                // in flight and releases the migrator's advisory lock.
                pool.close().await;
                return Err(Ok(()));
            }
            migrated = self.apply_schema(&pool) => migrated,
        };
        if let Err(e) = migrated {
            pool.close().await;
            return Err(Err(ComponentError::tick(
                "apply the weather database migrations (D-8)",
                e,
            )));
        }
        self.report_coverage(&pool).await;
        Ok(pool)
    }
```

- [ ] **Step 3: Add `apply_schema` after `assert_version`**

```rust
    /// **D-8**: bring the weather schema up to date from the migrations this build embeds.
    ///
    /// Logged here as well as returned: the supervisor logs state transitions at `debug!`,
    /// and a refused database is something the operator has to act on.
    async fn apply_schema(&self, pool: &PgPool) -> Result<(), SchemaError> {
        match schema::migrate(pool).await {
            Ok(applied) => {
                info!(
                    applied = applied.len(),
                    migrations = schema::WEATHER_MIGRATOR.iter().count(),
                    "the weather database schema is current"
                );
                Ok(())
            }
            Err(e) => {
                error!(
                    err = %DisplayChain(&e),
                    class = e.class().as_str(),
                    "the weather database schema could not be brought up to date; this \
                     component will retry, and readings keep spooling (D-27)"
                );
                Err(e)
            }
        }
    }
```

`Classify` is already imported in `pg.rs` (`use mw_types::{Class, Classify, DisplayChain};`), which is what makes `e.class()` resolve.

- [ ] **Step 4: Build, lint and run the crate's tests**

Run: `cargo clippy -p mw-store --all-targets -- -D warnings && cargo test -p mw-store --lib`
Expected: no warnings; all tests pass (the two existing `pg::tests` async tests never reach a database, so they are unaffected).

- [ ] **Step 5: Commit**

```bash
git add crates/mw-store/src/pg.rs
git commit -m "store: db:postgres applies the weather migrations before publishing the pool"
```

---

### Task 8: The conformance harness lets the daemon create the schema

**Why:** `cargo xtask conformance` currently applies `migrations/*.sql` with `psql -1 -f`, which creates the tables but no `_sqlx_migrations` record. After Task 7 the daemon refuses that database ("tables but no migration record"), so the gate would fail. The harness already lets the daemon create the *configuration* schema (`bootstrap_configuration`); this does the same for the weather schema. The schema start runs with nothing configured but the listener and the weather URL — no stations, no websites — so only the migrator writes to the database, and it is stopped as soon as every migration is recorded.

**Files:**
- Modify: `xtask/src/conformance.rs` (`main` ~lines 336–342; `prepare_weather_database` ~1331–1408; `seed_configuration` ~1625–1645; new fns after `bootstrap_configuration`)
- Modify: `ci/conformance/README.md` (~lines 94–100)

- [ ] **Step 1: Stop applying migrations in `prepare_weather_database`**

Delete this block at the end of `prepare_weather_database` (keep the `Ok(())`):

```rust
    say("Applying migrations/");
    for path in sql_files(&opts.root.join("migrations"))? {
        println!("    {}", path.display());
        // `-1` wraps each migration in one transaction, which is the property of
        // `sqlx::migrate` that matters here: a migration that fails half way through leaves
        // nothing behind. Applied in filename order, which is the other one.
        psql(opts, &target, &["-1", "-f", &path.to_string_lossy()])?;
    }
```

Replace the comment that begins `// The daemon does not create its own extensions; **D-8** forbids startup DDL` with:

```rust
    // The daemon creates the schema (`bootstrap_weather_schema`) but not the extensions:
    // they need a superuser and are in no migration (docs/database-provisioning.md §3.4).
```

- [ ] **Step 2: Move the two connection rows out of `seed_configuration`**

Cut the two `sqlite_write` calls at the top of `seed_configuration` (the `UPDATE listener ...` and the `INSERT INTO weather_database ...`) and the `say(...)` line into a new function placed just after `bootstrap_configuration`:

```rust
/// Point the daemon at `127.0.0.1:REST_PORT` and at the weather database prepared above.
///
/// Before the schema start rather than in `seed_configuration`, because that start needs
/// both: the URL to migrate, and a listener that is not the seeded `0.0.0.0:8080`.
fn point_at_weather_database(opts: &Options, config_db: &Path) -> Result<(), String> {
    say("Seeding the listener and the weather database");
    sqlite_write(
        config_db,
        &format!(
            // 127.0.0.1 rather than 0.0.0.0: this run talks to itself, and a gate that
            // publishes a half-built daemon on every interface is a gate with a side effect.
            "UPDATE listener SET listen_addr = '127.0.0.1', http_port = {REST_PORT} WHERE id = 1;"
        ),
    )?;
    sqlite_write(
        config_db,
        &format!(
            "INSERT INTO weather_database (id, url) VALUES (1, '{}');",
            // Doubling is the whole of SQL string escaping here, and the value is a URL
            // assembled from the environment rather than from a fixture.
            opts.db.target_url().replace('\'', "''")
        ),
    )?;
    Ok(())
}
```

`seed_configuration` now starts at the `// W1's seven stations and six websites` comment; give it a first line `say("Seeding the stations and websites");`. Update the doc comment of `seed_configuration` (it currently says "The two rows that make this a seeded configuration") to: `/// W1's stations and websites, and the spool reset that has to follow them.` and move the remaining paragraph about `listener` and `weather_database` (D-44) onto `point_at_weather_database`'s doc comment.

- [ ] **Step 3: Add `bootstrap_weather_schema` after `point_at_weather_database`**

```rust
/// Let the daemon create the weather schema, as an install does (docs/database-provisioning.md §3).
///
/// `db:postgres` applies `migrations/` with `sqlx::migrate!` and refuses a database with
/// tables but no migration record, so these files can no longer go in through `psql`. The
/// daemon runs with no stations and no websites, so the migrator is the only writer, and is
/// stopped once every migration is recorded. The seed then loads into the schema the shipped
/// binary produced.
fn bootstrap_weather_schema(
    opts: &Options,
    config_db: &Path,
    procs: &mut Processes,
) -> Result<(), String> {
    let migrations = sql_files(&opts.root.join("migrations"))?.len();
    say(&format!(
        "Bootstrapping the weather schema ({migrations} migration(s))"
    ));
    let mut cmd = Command::new(&opts.target_binary);
    cmd.args(["--config"])
        .arg(config_db)
        .args(["--log-format", "json"]);
    let bootstrap = procs.spawn(opts, "schema", cmd)?;

    let target = opts.db.target_url();
    let applied = || -> bool {
        psql_query(
            opts,
            &target,
            "select count(*) from _sqlx_migrations where success",
        )
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
            == Some(migrations)
    };
    let log = opts.log_dir.join("schema.log");
    await_for("the weather schema", Duration::from_secs(120), || {
        if applied() {
            return Wait::Ready;
        }
        if procs.exited(bootstrap) {
            if applied() {
                return Wait::Ready;
            }
            return Wait::GiveUp(format!(
                "the daemon exited before it had applied {migrations} weather migration(s)"
            ));
        }
        Wait::Pending
    })
    .map_err(|e| format!("{e}. The daemon's log is {}", log.display()))?;

    // The migrations have committed; nothing is left to flush.
    procs.stop(bootstrap)?;
    Ok(())
}
```

Before the ledger table exists, `psql_query` returns `Err` (relation does not exist), which `.ok()` turns into "not yet" — intended.

- [ ] **Step 4: Reorder `main`**

Replace:

```rust
    build_target(&opts)?;
    prepare_weather_database(&opts)?;
    seed_weather_database(&opts)?;

    let mut procs = Processes::new(opts.keep_running);
    let config_db = bootstrap_configuration(&opts, &mut procs)?;
    seed_configuration(&opts, &config_db)?;
    start_daemon(&opts, &config_db, &mut procs)?;
```

with:

```rust
    build_target(&opts)?;
    prepare_weather_database(&opts)?;

    let mut procs = Processes::new(opts.keep_running);
    let config_db = bootstrap_configuration(&opts, &mut procs)?;
    point_at_weather_database(&opts, &config_db)?;
    bootstrap_weather_schema(&opts, &config_db, &mut procs)?;
    seed_weather_database(&opts)?;
    seed_configuration(&opts, &config_db)?;
    start_daemon(&opts, &config_db, &mut procs)?;
```

- [ ] **Step 5: Update the README step list**

In `ci/conformance/README.md`, "What the Rust target's run does, in order", replace step 2:

```markdown
2. build the daemon and recreate `$PGDATABASE` empty, with the `timescaledb` extension;
```

and insert, as the new step 3 (renumber the steps after it):

```markdown
3. bootstrap the configuration database by starting the binary once, point it at
   `127.0.0.1:18080` and the weather database, then start it again with nothing else
   configured so `db:postgres` creates the weather schema through its own migrator — the
   same path an install takes. It is stopped as soon as `_sqlx_migrations` holds every file in
   `migrations/`;
```

Then edit the old step 4 ("bootstrap the configuration database by starting the binary once, then seed the listener, the …") so it no longer repeats the bootstrap or the listener/weather rows: it now only seeds the stations and websites from `rust-seed/01-config.sql`. Read the step through after editing; it must describe exactly what `seed_configuration` does.

- [ ] **Step 6: Build and run the xtask tests**

Run: `cargo clippy -p xtask --all-targets -- -D warnings && cargo test -p xtask`
Expected: no warnings, all pass.

- [ ] **Step 7: Run the conformance gate end to end**

Needs `psql`, `sqlite3` and `python3` on the PATH and the `PG*` variables exported (it uses database `mw_conformance`, which it drops and recreates).

Run: `cargo xtask conformance`
Expected: the log shows "Bootstrapping the weather schema (12 migration(s))", then the seed, then the replay, ending in the gate's green verdict. `target/conformance/logs/schema.log` (or wherever the run says its logs are) contains one `applying weather database migrations` line naming twelve files and one `the weather database schema is current`.

If the replay fails, compare against a run of `main` before concluding this change caused it.

- [ ] **Step 8: Commit**

```bash
git add xtask/src/conformance.rs ci/conformance/README.md
git commit -m "xtask: conformance lets the daemon create the weather schema"
```

---

### Task 9: The restore procedure leaves a migration record

**Why:** `docs/backup-and-restore.md` §3 step 1 offers `ci/db/migrate-twice.sh`'s applier as an alternative to `sqlx migrate run`. That applier records migrations in its own `_mw_ci_applied` table, not `_sqlx_migrations`, so a database restored that way is now refused by the daemon.

**Files:**
- Modify: `docs/backup-and-restore.md` (~lines 97–99)

- [ ] **Step 1: Edit step 1**

Replace:

```sh
# 1. a database at HEAD. The restore does not create the schema.
createdb modernweather && psql -c 'CREATE EXTENSION timescaledb' modernweather
sqlx migrate run                       # or ci/db/migrate-twice.sh's applier
```

with:

```sh
# 1. a database at HEAD. The restore does not create the schema.
createdb modernweather && psql -c 'CREATE EXTENSION timescaledb' modernweather
sqlx migrate run --source migrations   # must be sqlx: the daemon refuses a schema with
                                       # no _sqlx_migrations record (database-provisioning.md §3.3)
```

- [ ] **Step 2: Commit**

```bash
git add docs/backup-and-restore.md
git commit -m "docs: a restored database must be migrated by sqlx"
```

---

### Task 10: Full verification

- [ ] **Step 1: Format, lint, test**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask gate-layout
```

Expected: all clean. `gate-layout` checks `ci/layers.toml`'s source rules (for example, no stdout macros in `schema.rs`).

- [ ] **Step 2: Database gates**

```bash
cargo xtask db-tests
cargo xtask conformance
```

Expected: both green; `db-tests` lists 26 declared tests (19 existing + 7 new).

- [ ] **Step 3: `ci/db/migrate-twice.sh` is unaffected**

It applies migrations to its own database with its own ledger and never starts the daemon, so it needs no change. Confirm by running it as CI does (see `.github/workflows/full.yml` for the environment it expects) or by checking that nothing in it starts `modernweather`:

```bash
grep -n modernweather ci/db/migrate-twice.sh
```

Expected: no lines that run the binary.

- [ ] **Step 4: Stop the test database**

```bash
docker stop mw-db-tests
```

---

## Spec coverage (A1)

| Spec item | Task |
|---|---|
| §3.1 `WEATHER_MIGRATOR`, top level only | 1 |
| §3.1 run in `connect()` after `assert_version`, before the pool is returned | 7 |
| §3.2 pre-run inspection table | 2, 4 |
| §3.3 empty / current / behind | 4 |
| §3.3 failed migration: rolled back, `tick` naming the migration, retried | 3 (message, class), 7 (`tick`) |
| §3.3 newer than the binary; never `ignore_missing` | 2, 3, 5 |
| §3.3 checksum differs, naming the file | 2, 3, 5 |
| §3.3 tables without a record | 2, 3, 5 |
| §3.3 two daemons at once | 5 |
| §3.3 `timescaledb` missing hint | plan 2 (names `db init`) |
| §3.3 one `info!` naming every pending migration | 4 |
| §3.4–3.6 privileges, existing installs, aggregates | no code; existing installs already have a full `_sqlx_migrations` (§3.5) |
| §12 "Part A" tests, one per §3.3 row | 4, 5 |
| Paths that built the schema without a record (conformance, restore doc) | 8, 9 |
