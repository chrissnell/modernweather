//! The tests that need a real TimescaleDB — and **fail rather than skip** when they do not
//! have one (W3 Decision 84).
//!
//! # Why this file's existence is itself a deliverable
//!
//! `ci/gates.toml` arms the `db-tests` gate on this path: the gate was declared by W6 with
//! `arms_when = "crates/mw-store/tests/db.rs"` and reported `DEFERRED` until the file
//! appeared. It is one of G-4's four undeclared gates and the one whose entire purpose is
//! to make *"green because it did not run"* unreachable — the failure mode
//! `docs/reconciliation.md` G-1 documents, where the `conformance` gate reported green by
//! deferral for two milestones while the suite it guarded had never run.
//!
//! So this file gets the failure mode right in **both** directions, and neither half is
//! enough on its own:
//!
//! 1. **A missing database is a panic, not a skip.** [`url`] has no fallback. Contrast
//!    `contract/conformance/tests/conformance.rs`, which self-skips when
//!    `CONFORMANCE_BASE_URL` is unset — correct for a crate that must stay green in a
//!    checkout with no server, and the reason the conformance gates drive the *binary*
//!    rather than relying on `cargo test` to notice.
//! 2. **Every test here is `#[ignore]`d, and `cargo xtask db-tests` asserts that exactly
//!    the declared ones ran and passed.** `#[ignore]` is what keeps the `test` job — which
//!    has no service container — green and honest; the declared list is what stops the
//!    gate passing because a filter matched nothing, a test was renamed, or a body was
//!    emptied. That is `xtask/src/emulators.rs`'s lesson applied here: a count catches a
//!    deleted test and does not catch a rename, so the names bind identity.
//!
//! Run them with `cargo xtask db-tests`. It checks that something is listening, sets
//! `MW_DB_TESTS_URL` from the standard libpq variables, and asserts afterwards that every
//! declared test ran and reached the database. It does **not** create a database and does
//! not apply the migrations: `PGDATABASE` defaults to `postgres`, which is the database the
//! `timescale/timescaledb-ha:pg17` service container already has, and [`prepare`] applies
//! `migrations/` from inside the test process through `sqlx`'s own migrator.
//!
//! # Isolation
//!
//! One database, shared by every test, and **isolation by station key** rather than by
//! database: each test owns a key nobody else uses and deletes its own rows first. The
//! alternative — a database per test — means dropping and recreating the whole aggregate
//! hierarchy per test, which is seconds of DDL each for a property none of them is about.
//! `observations`' unique index is `(station_id, time)`, so a key is a partition.

use std::collections::BTreeSet;
use std::sync::Arc;

use chrono::{DateTime, TimeZone, Utc};
use mw_component::{
    BucketLevel, BucketQuery, Partial, Piece, RangeQuery, ReadingSink, ReadingStore, SeriesQuery,
    StationRegistry, TotalsQuery,
};
use mw_store::config_db::StationRow;
use mw_store::db_check::{self, Status};
use mw_store::provision::{self, Report, Step, Stopped, Target};
use mw_store::schema::{self, SchemaError, SchemaState};
use mw_store::{version, ConfigRegistry, RegistrySnapshot, TimescaleReader, TimescaleWriter};
use mw_types::{
    Agg, Envelope, MetricKey, OriginId, Provenance, Reading, Seq, StationKey, DIMENSIONS, METRICS,
};
use secrecy::{ExposeSecret as _, SecretString};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection as _, PgPool, Row};

/// The connection string, or a failure that names the gate.
///
/// **No fallback, no skip.** W3 Decision 84 is that these tests fail CI if they skip, and
/// an `Option` here with a `return` at every call site is how that decision would quietly
/// stop holding — so the absence is a panic and the message says what to run.
fn url() -> String {
    match std::env::var("MW_DB_TESTS_URL") {
        Ok(url) if !url.trim().is_empty() => url,
        _ => panic!(
            "MW_DB_TESTS_URL is not set.\n\
             These tests need a real TimescaleDB and W3 Decision 84 makes skipping them a \
             CI failure rather than a pass, so this is a panic and not a `return`.\n\
             Run them with `cargo xtask db-tests`, which sets this variable from \
             PGHOST/PGPORT/PGUSER/PGPASSWORD/PGDATABASE and refuses to run if nothing is \
             listening. It does not create a database: PGDATABASE defaults to `postgres`. \
             CI runs them in the `db-tests` job against timescale/timescaledb-ha:pg17 \
             (DESIGN.md D-2)."
        ),
    }
}

/// A pool against a migrated database, with `station`'s rows removed.
///
/// The migrator is `sqlx`'s own and is idempotent, so every test may call this: the first
/// one applies `migrations/`, the rest find `_sqlx_migrations` already at HEAD.
/// It runs `mw_store::schema::migrate`, the step `db:postgres` runs, so the shared database
/// is migrated exactly as a daemon would migrate it.
async fn prepare(stations: &[&str]) -> PgPool {
    // A short acquire timeout rather than `sqlx`'s 30 s default: the common failure here is
    // "there is no server", and the gate's whole job is to say so. Eight tests waiting 30 s
    // each turns a four-second verdict into a four-minute one, which is long enough that
    // somebody reads it as a hung job rather than as the answer.
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect(&url())
        .await
        .expect("MW_DB_TESTS_URL names a reachable server");

    // The migrations assume `timescaledb` is installed. Creating it needs a superuser, so
    // it is in no migration (docs/database-provisioning.md §3.4).
    sqlx::query("CREATE EXTENSION IF NOT EXISTS timescaledb")
        .execute(&pool)
        .await
        .expect("the server has the timescaledb extension available (D-2)");
    // Best effort: the plain `timescale/timescaledb` images have no toolkit, and
    // `mw_store::version::check` treats its absence as a warning rather than an error
    // because W4 owns the `stats_agg` question (OQ-3).
    let _ = sqlx::query("CREATE EXTENSION IF NOT EXISTS timescaledb_toolkit")
        .execute(&pool)
        .await;

    schema::migrate(&pool)
        .await
        .expect("migrations/ applies through the sqlx migrator");

    for station in stations {
        // `stations` cascades to `station_metrics` and the two caches; `observations` has
        // no foreign key to it (W4 §2.1 records why), so it is deleted separately.
        sqlx::query("DELETE FROM observations WHERE station_id = $1")
            .bind(station)
            .execute(&pool)
            .await
            .expect("the test's own rows are removable");
        sqlx::query("DELETE FROM stations WHERE station_id = $1")
            .bind(station)
            .execute(&pool)
            .await
            .expect("the test's own projection row is removable");
    }
    pool
}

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
    schema::inspect(&mut conn)
        .await
        .expect("the schema can be inspected")
}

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

/// **Evidence that this test reached the database**, which `cargo xtask db-tests` requires
/// of every declared test before it reports the gate green.
///
/// The declared names stop a filter that matched nothing and stop a rename. They do not
/// stop a **gutted body**: a test emptied to `{}` still lists, still prints `... ok`, and
/// still counts. This is what stops that, and the mechanism is the point — the marker is
/// printed *after* a query, so it cannot be produced by a test that never connected.
/// Printing it from a helper the test must call is weaker than inspecting the rows from
/// outside, and it is what is available to a gate that deliberately carries no database
/// client of its own.
async fn touched(pool: &PgPool, test: &str) {
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM observations")
        .fetch_one(pool)
        .await
        .expect("the test reached the database");

    // Appended to a file the gate names, rather than printed. Two reasons, and the second
    // is the one that decided it:
    //
    // - `--nocapture` was the obvious route and does not work. libtest interleaves a
    //   passing test's stdout onto the same line as its own `test <name> ... ` prefix, so
    //   the verdict stops being parseable and `ok` lands on a line of its own.
    // - `ci/layers.toml`'s `no-stdout-logging` rule forbids this crate stdout and stderr
    //   macros outright (§5.1: those belong on the binary's argument-parsing path and
    //   nowhere else). A test convenience is not a reason to widen a deliberate rule --
    //   and that rule's scan is a substring match over the whole file, so this comment
    //   may not name the macro either.
    //
    // A file is unambiguous either way, needs no libtest flag, and is appended to in order
    // because the gate runs single-threaded. When the variable is unset -- a developer
    // running `cargo test` directly -- the query above still runs, which is the half that
    // belongs to the test; only the recording is skipped.
    if let Ok(path) = std::env::var("MW_DB_TESTS_EVIDENCE") {
        if !path.is_empty() {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(&path)
                .unwrap_or_else(|e| panic!("opening the evidence file {path}: {e}"));
            writeln!(f, "{test} observations={rows}").expect("writing the evidence file");
        }
    }
}

/// A `config.stations` row with coordinates, for the projection.
fn row(key: &str) -> StationRow {
    StationRow {
        id: 1,
        station_key: key.into(),
        owning_node_id: vec![1; 16],
        name: format!("{key} (configured)"),
        kind: "weatherlink-live".into(),
        enabled: true,
        identity_kind: "from_payload".into(),
        presented_key: Some(key.to_ascii_uppercase()),
        ingest_secret_hash: None,
        latitude: Some(39.7392),
        longitude: Some(-104.9903),
        altitude_m: Some(1609.0),
        timezone: Some("America/Denver".into()),
        snow_base_distance_mm: Some(1500.0),
        snow_season_adjustment_mm: None,
        snow_season_adjustment_set_at: None,
        snow_reference_temp_station: None,
        snow_reference_temp_metric: None,
        wind_dir_correction_degrees: 0,
        transport_kind: Some("udp_in".into()),
        transport_dev: None,
        transport_baud: None,
        transport_host: None,
        transport_port: Some(22222),
        transport_url: None,
        transport_method: None,
        transport_auth: None,
        transport_streaming: None,
        transport_mount: None,
        transport_group: None,
        transport_topic: None,
        transport_tls_ca_path: None,
        transport_tls_cert_path: None,
        transport_tls_key_path: None,
        wll_sensor_mapping: Some("th:1,wind:1,rain:1,baro".into()),
        wll_poll_interval_seconds: None,
    }
}

/// The writer, over a registry that knows `station`.
fn writer(pool: &PgPool, station: &str) -> TimescaleWriter {
    let registry: Arc<dyn StationRegistry> = Arc::new(ConfigRegistry::new(RegistrySnapshot::new(
        &[row(station)],
        std::iter::empty(),
    )));
    TimescaleWriter::new(pool.clone(), registry)
        .expect("the writer places every stored dimension metrics/registry.toml declares")
}

fn at(secs: i64) -> DateTime<Utc> {
    Utc.timestamp_opt(secs, 0).single().expect("in range")
}

/// One envelope, with the reading the caller built.
fn envelope(station: &str, observed_at: DateTime<Utc>, seq: u64, reading: Reading) -> Envelope {
    Envelope {
        station: StationKey::new(station),
        observed_at,
        received_at: observed_at,
        provenance: Provenance::admitted(OriginId::new([9; 16]), Seq::new(seq)),
        reading: Arc::new(Reading {
            time: observed_at,
            station_id: station.to_string(),
            ..reading
        }),
    }
}

// ---------------------------------------------------------------------------------------
// The constraint this item was handed from M2-4
// ---------------------------------------------------------------------------------------

/// **`mw_store::version::probe` against a real server.** Its SQL, its column aliases and
/// its decoded types have no other test, because no gate ran PostgreSQL for `mw-store`
/// until this file armed one.
///
/// The *comparison* [`version::check`] makes is a pure function and is tested against
/// versions no container here runs — that is the whole reason it is a pure function. What
/// a unit test cannot cover is the half this asserts: that the query parses, that
/// `pg_major`, `ts` and `toolkit` are the aliases the row is read back under, and that
/// `int4`, `Option<String>` and `bool` are what they decode as. A typo in any of those is
/// a startup assertion that fails on every server, including a correct one — and **D-62**
/// is allowed to be *skipped* for a server that did not answer in time (**D-27**), so that
/// failure would read as "the database was slow" rather than as a defect in this build.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn the_version_probe_reads_the_server_it_is_pointed_at() {
    // Also the migrated schema, because the marker query at the end reads `observations`.
    let pool = prepare(&[]).await;
    let observed = version::probe(&url())
        .await
        .expect("the probe's SQL runs and its columns decode");
    assert!(
        observed.pg_major >= version::REQUIRED_PG_MAJOR,
        "the container is PostgreSQL {} and this build requires {}",
        observed.pg_major,
        version::REQUIRED_PG_MAJOR
    );
    let reported = observed
        .timescale
        .as_deref()
        .expect("`extversion` decoded as a Some for an installed extension");
    assert!(
        version::Version::parse(reported).is_some(),
        "`{reported}` is not a dotted version, so `check` would answer Unreadable"
    );
    // The same call the boot sequence and `db:postgres` both make. `Ok(false)` is the
    // toolkit warning and is a pass.
    version::check(&observed).expect("the container satisfies D-42's required versions");

    // Repeatable, which is the half of `probe`'s contract a test can see: it opens a bare
    // `PgConnection` rather than a pool, so three extra iterations would not approach the
    // server's `max_connections` and this does **not** assert that the connection is
    // closed. Closure is why `probe` calls `conn.close()` on both paths -- without it the
    // server logs an unexpected EOF -- and asserting it would mean reading
    // `pg_stat_activity`, which is a test about PostgreSQL's bookkeeping rather than about
    // this function.
    for _ in 0..3 {
        version::probe(&url()).await.expect("repeatable");
    }
    touched(&pool, "the_version_probe_reads_the_server_it_is_pointed_at").await;
}

// ---------------------------------------------------------------------------------------
// "Readings land in `observations`"
// ---------------------------------------------------------------------------------------

/// The headline: a batch goes in, and comes back as the values that went in.
///
/// Also **D-26** at the only layer where it is observable: a metric the station did not
/// report is `NULL` in the column, not `0.0`. Asserted with `IS NULL` rather than by
/// reading a value back, because a `0.0` read into an `Option<f32>` is a `Some(0.0)` and
/// the question is whether the *column* is null.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn readings_land_in_observations_and_an_unreported_metric_is_null() {
    let station = "db-tests:lands";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);

    let batch = vec![
        envelope(
            station,
            at(1_767_225_600),
            1,
            Reading {
                out_temp: Some(41.5),
                out_humidity: Some(62.0),
                wind_speed: Some(7.25),
                station_name: Some("the back yard".into()),
                station_type: Some("weatherlink-live".into()),
                ..Reading::default()
            },
        ),
        envelope(
            station,
            at(1_767_225_602),
            2,
            Reading {
                out_temp: Some(41.0),
                ..Reading::default()
            },
        ),
    ];
    let stored = w.store(&batch).await.expect("the batch stores");
    assert_eq!(stored.stored, 2);
    assert_eq!(stored.rows, 2, "two distinct instants, two rows");

    let rows = sqlx::query(
        "SELECT time, outtemp, outhumidity, windspeed, stationname, stationtype, \
                (barometer IS NULL) AS barometer_is_null, \
                (rainrate IS NULL) AS rainrate_is_null, \
                (extratext1 IS NULL) AS extratext1_is_null, \
                (stormstart IS NULL) AS stormstart_is_null, \
                (lightning_day IS NULL) AS lightning_day_is_null, \
                (dateutc IS NULL) AS dateutc_is_null \
           FROM observations WHERE station_id = $1 ORDER BY time",
    )
    .bind(station)
    .fetch_all(&pool)
    .await
    .expect("the rows read back");
    assert_eq!(rows.len(), 2);

    assert_eq!(rows[0].get::<DateTime<Utc>, _>("time"), at(1_767_225_600));
    assert_eq!(rows[0].get::<Option<f32>, _>("outtemp"), Some(41.5));
    assert_eq!(rows[0].get::<Option<f32>, _>("outhumidity"), Some(62.0));
    assert_eq!(rows[0].get::<Option<f32>, _>("windspeed"), Some(7.25));
    // **M5-5: the two retired columns are never written, and the reading carried both.**
    // `station_name` and `station_type` are `role = "metadata"` now, so they reach the
    // daemon on the wire, feed the `stations` projection below, and are not bound by the
    // `INSERT`. The columns themselves are still there because the migration emits no
    // `DROP COLUMN` (H-4, D-19), which is exactly why this is worth asserting: a writer
    // that still bound them would pass every other test in this file.
    assert_eq!(
        rows[0].get::<Option<String>, _>("stationname"),
        None,
        "the reading reported a station name and the raw table is not where it goes"
    );
    assert_eq!(rows[0].get::<Option<String>, _>("stationtype"), None);

    // One column of each of the five `sql_type`s the registry declares, all unreported.
    for row in &rows {
        for column in [
            "barometer_is_null",
            "rainrate_is_null",
            "extratext1_is_null",
            "stormstart_is_null",
            "lightning_day_is_null",
            "dateutc_is_null",
        ] {
            assert!(
                row.get::<bool, _>(column),
                "{column}: an unreported metric is NULL and never 0.0 (D-26)"
            );
        }
    }
    // The second reading reported only a temperature, so every other column of it is null.
    assert_eq!(rows[1].get::<Option<f32>, _>("outtemp"), Some(41.0));
    assert_eq!(rows[1].get::<Option<f32>, _>("outhumidity"), None);
    // The wire metadata still reached the projection, which is the half of M5-5 that is a
    // move rather than a removal: the display name is read from `config.stations` first
    // and from the reading only as a fallback, and `row()` configures this station, so the
    // configured name is what is there.
    let name: String = sqlx::query_scalar("SELECT name FROM stations WHERE station_id = $1")
        .bind(station)
        .fetch_one(&pool)
        .await
        .expect("the projection row exists");
    assert_eq!(name, format!("{station} (configured)"));
    touched(
        &pool,
        "readings_land_in_observations_and_an_unreported_metric_is_null",
    )
    .await;
}

/// **Every column the registry declares exists in `observations`, with the declared type,
/// and nothing in `observations` is unaccounted for.**
///
/// This is what makes the writer's claim — "the column list is the registry's, not a
/// literal" — checkable rather than asserted, and it is checked against the catalogue
/// rather than by writing a value into all 212: the statement the other tests run already
/// *names* every column, so a missing one fails them, and what a catalogue comparison adds
/// is the two things an `INSERT` cannot see. A column the registry declares and the
/// migration never created, and a column the migration created that the registry has
/// forgotten — which is the direction `cargo xtask migrate` cannot catch either, because
/// it emits from the registry and has nothing to compare the database against.
///
/// Three columns are expected extras, each for a stated reason, and they are named here
/// rather than filtered silently so that a *fourth* unregistered column is a failure.
///
/// `extra` is W4 §4's escape hatch for unmodelled vendor fields, deliberately outside
/// `metrics/registry.toml` because the registry is the source of truth for *modelled*
/// metrics (OQ-W4-3).
///
/// `stationname` and `stationtype` are **M5-5's retired dimensions**, and their presence
/// here is the migration behaving as designed rather than a gap in it: a `metadata`
/// dimension leaves the generated DDL and no `DROP COLUMN` is emitted, because a dropped
/// attribute number is never released and is charged twice against the 1600-column ceiling
/// once the hypertable is compressed (H-4, D-19). So the columns stay where they are,
/// unwritten, and `metrics/snapshot.toml` keeps both identifiers allocated. The assertion
/// this test makes about them is therefore the opposite of the one it makes about the
/// metrics: these two must be in the catalogue and must NOT be in the registry's stored
/// set, and `readings_land_in_observations_and_an_unreported_metric_is_null` is what
/// asserts nothing writes them.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn the_observations_columns_are_exactly_what_the_registry_declares() {
    let pool = prepare(&[]).await;

    let actual: BTreeSet<(String, String)> = sqlx::query(
        "SELECT column_name, udt_name FROM information_schema.columns \
           WHERE table_name = 'observations' AND table_schema = current_schema()",
    )
    .fetch_all(&pool)
    .await
    .expect("the catalogue reads")
    .into_iter()
    .map(|r| {
        (
            r.get::<String, _>("column_name"),
            r.get::<String, _>("udt_name"),
        )
    })
    .collect();
    assert!(
        !actual.is_empty(),
        "`observations` has no columns, so migrations/ did not apply"
    );

    let mut declared: BTreeSet<(String, String)> = DIMENSIONS
        .iter()
        .filter(|d| d.stored)
        .map(|d| (d.column.to_string(), udt(d.sql_type)))
        .chain(
            METRICS
                .iter()
                .map(|m| (m.column.to_string(), udt(m.sql_type))),
        )
        .collect();
    declared.insert(("extra".to_string(), "jsonb".to_string()));
    // See the three-extras note above. Asserted as a *difference* between the catalogue and
    // the registry rather than inserted blindly: if a later migration does drop them, this
    // fails and names the line to delete, instead of quietly sanctioning a column that is
    // no longer there.
    for retired in ["stationname", "stationtype"] {
        assert!(
            actual.contains(&(retired.to_string(), "text".to_string())),
            "`{retired}` is M5-5's retired dimension and the migration emits no DROP \
             COLUMN, so it is still a column of `observations`. If it has been dropped by \
             hand, remove it from this list."
        );
        assert!(
            !DIMENSIONS.iter().any(|d| d.stored && d.column == retired),
            "`{retired}` is back in the registry's stored set, which is a column the \
             writer binds -- not a retired one"
        );
        declared.insert((retired.to_string(), "text".to_string()));
    }

    let only_declared: Vec<_> = declared.difference(&actual).collect();
    let only_actual: Vec<_> = actual.difference(&declared).collect();
    assert!(
        only_declared.is_empty(),
        "metrics/registry.toml declares {} column(s) `observations` does not have, so the \
         writer binds a column nothing created: {only_declared:?}. Run `cargo xtask \
         migrate` and apply the migration it emits.",
        only_declared.len()
    );
    assert!(
        only_actual.is_empty(),
        "`observations` has {} column(s) the registry does not declare, so the writer \
         never fills them: {only_actual:?}. Either add the [[metric]] entry or drop the \
         column -- `extra` is the one sanctioned exception (W4 §4).",
        only_actual.len()
    );
    touched(
        &pool,
        "the_observations_columns_are_exactly_what_the_registry_declares",
    )
    .await;
}

/// One metric of each `sql_type` the registry declares, written and read back.
///
/// The catalogue test above compares *names and types*; this is the half it cannot see —
/// that the writer's `$n::<type>[]` cast and `sqlx`'s binding of the Rust type agree with
/// the column. A `text` metric bound as a float, or a `timestamptz` bound as a string, is
/// a statement PostgreSQL rejects or a value it silently coerces, and five columns is the
/// whole of the type surface.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn one_metric_of_each_declared_type_round_trips() {
    let station = "db-tests:types";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);

    let observed_at = at(1_767_312_000);
    let reported = at(1_767_311_000);
    w.store(&[envelope(
        station,
        observed_at,
        1,
        Reading {
            // float4
            barometer: Some(29.9375),
            // int4
            lightning_day: Some(17),
            // int8 -- the registry's only one, and deliberately past 2^32 so a column
            // narrowed to int4 fails rather than truncating quietly.
            date_utc: Some(4_294_967_296),
            // text
            extra_text1: Some("a note from the station".into()),
            // timestamptz
            storm_start: Some(reported),
            ..Reading::default()
        },
    )])
    .await
    .expect("stores");

    let row = sqlx::query(
        "SELECT barometer, lightning_day, dateutc, extratext1, stormstart \
           FROM observations WHERE station_id = $1 AND time = $2",
    )
    .bind(station)
    .bind(observed_at)
    .fetch_one(&pool)
    .await
    .expect("one row");
    assert_eq!(row.get::<Option<f32>, _>("barometer"), Some(29.9375));
    assert_eq!(row.get::<Option<i32>, _>("lightning_day"), Some(17));
    assert_eq!(row.get::<Option<i64>, _>("dateutc"), Some(4_294_967_296));
    assert_eq!(
        row.get::<Option<String>, _>("extratext1").as_deref(),
        Some("a note from the station")
    );
    assert_eq!(
        row.get::<Option<DateTime<Utc>>, _>("stormstart"),
        Some(reported)
    );

    // A text metric is inventory too, which `Reading::get`'s `f64` would have missed.
    let keys: BTreeSet<String> =
        sqlx::query_scalar("SELECT metric_key FROM station_metrics WHERE station_id = $1")
            .bind(station)
            .fetch_all(&pool)
            .await
            .expect("read")
            .into_iter()
            .collect();
    assert!(keys.contains("extra_text1"), "got {keys:?}");
    assert!(keys.contains("storm_start"), "got {keys:?}");
    touched(&pool, "one_metric_of_each_declared_type_round_trips").await;
}

/// The PostgreSQL type name for a declared `sql_type`.
///
/// `information_schema.columns.udt_name` is the underlying type's name, which for
/// `float4`/`int4`/`int8` is the alias itself and for `timestamptz` is `timestamptz`.
fn udt(sql_type: mw_types::SqlType) -> String {
    sql_type.ddl().to_string()
}

// ---------------------------------------------------------------------------------------
// "A replayed prefix produces no duplicate rows"
// ---------------------------------------------------------------------------------------

/// `ON CONFLICT (station_id, time) DO UPDATE`, which is what makes a durable sink's
/// cancelled delivery safe to replay (W3 §2.3).
///
/// Three deliveries of overlapping prefixes of the same 40 envelopes, as a cancelled
/// occurrence and its retry would produce them. The row count must be 40 throughout, and
/// the stored values must be the batch's — not the first delivery's, which a `DO NOTHING`
/// would have left behind and which is the version of this that passes the count and
/// loses a correction.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_replayed_prefix_produces_no_duplicate_rows() {
    let station = "db-tests:replay";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);

    let batch: Vec<Envelope> = (0..40u8)
        .map(|i| {
            envelope(
                station,
                at(1_767_398_400 + i64::from(i) * 2),
                u64::from(i) + 1,
                Reading {
                    out_temp: Some(40.0 + f32::from(i)),
                    ..Reading::default()
                },
            )
        })
        .collect();

    // The whole batch, then a prefix, then the whole batch again.
    for slice in [&batch[..], &batch[..17], &batch[..]] {
        w.store(slice).await.expect("every delivery stores");
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM observations WHERE station_id = $1")
        .bind(station)
        .fetch_one(&pool)
        .await
        .expect("counted");
    assert_eq!(count, 40, "a replayed prefix produced no duplicate rows");

    // And every value is the one the envelope carried, which `DO NOTHING` would also
    // satisfy here -- so the next assertion is the one that distinguishes them.
    let temps: Vec<Option<f32>> =
        sqlx::query_scalar("SELECT outtemp FROM observations WHERE station_id = $1 ORDER BY time")
            .bind(station)
            .fetch_all(&pool)
            .await
            .expect("read back");
    assert_eq!(
        temps,
        (0..40u8)
            .map(|i| Some(40.0 + f32::from(i)))
            .collect::<Vec<_>>()
    );

    // A corrected reading for an instant already stored must replace it. `DO UPDATE` is
    // what W3 §2.3 specifies and `DO NOTHING` is the plausible alternative that would pass
    // the count above and silently keep the old value.
    let corrected = envelope(
        station,
        batch[5].observed_at,
        6,
        Reading {
            out_temp: Some(-11.5),
            barometer: Some(30.01),
            ..Reading::default()
        },
    );
    w.store(&[corrected]).await.expect("the correction stores");
    let row = sqlx::query(
        "SELECT outtemp, barometer FROM observations WHERE station_id = $1 AND time = $2",
    )
    .bind(station)
    .bind(batch[5].observed_at)
    .fetch_one(&pool)
    .await
    .expect("still exactly one row for that instant");
    assert_eq!(row.get::<Option<f32>, _>("outtemp"), Some(-11.5));
    assert_eq!(row.get::<Option<f32>, _>("barometer"), Some(30.01));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM observations WHERE station_id = $1")
        .bind(station)
        .fetch_one(&pool)
        .await
        .expect("counted");
    assert_eq!(
        count, 40,
        "the correction replaced a row rather than adding one"
    );
    touched(&pool, "a_replayed_prefix_produces_no_duplicate_rows").await;
}

/// Several envelopes in **one batch** sharing a `(station_id, time)`.
///
/// Not a corner case: `Ingress::admit` substitutes the frame's arrival instant for every
/// `PartialReading` the frame did not timestamp, so a Davis `LOOP 4` response is four
/// readings at one instant. Two things have to hold, and the second is the one that is
/// about data rather than about SQL.
///
/// 1. PostgreSQL refuses `ON CONFLICT DO UPDATE` twice against one row in one statement —
///    *"cannot affect row a second time"* — so without the merge the **whole batch** fails,
///    every time, for that station.
/// 2. Those four observations do not measure the same things. Keeping the last envelope
///    wholesale stores one of them and writes the other three as `NULL`, which is
///    indistinguishable from "the station did not report it" (**W3 D-26**) and is a
///    measurement nothing can recover. Each column takes the last non-`NULL` value instead.
///
/// The envelopes here carry **disjoint** metrics, which is the shape the Go frame actually
/// has and the shape a homogeneous fixture cannot distinguish.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn envelopes_sharing_an_instant_in_one_batch_are_merged_instead_of_failing() {
    let station = "db-tests:collapse";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);

    let observed_at = at(1_767_484_800);
    let batch: Vec<Envelope> = [
        Reading {
            out_temp: Some(30.0),
            ..Reading::default()
        },
        Reading {
            barometer: Some(29.92),
            ..Reading::default()
        },
        Reading {
            wind_speed: Some(7.25),
            ..Reading::default()
        },
        Reading {
            // A second value for a metric the first envelope also carried: last wins per
            // column, which is what a sequence of upserts would have left.
            out_temp: Some(33.0),
            out_humidity: Some(61.0),
            ..Reading::default()
        },
    ]
    .into_iter()
    .enumerate()
    .map(|(i, r)| envelope(station, observed_at, i as u64 + 1, r))
    .collect();

    let stored = w
        .store(&batch)
        .await
        .expect("a batch with a repeated instant is stored, not refused");
    assert_eq!(
        stored.stored, 4,
        "all four are durably handled, so the cursor advances past all four"
    );
    assert_eq!(stored.rows, 1, "and they are one row");

    let row = sqlx::query(
        "SELECT outtemp, outhumidity, barometer, windspeed \
           FROM observations WHERE station_id = $1 AND time = $2",
    )
    .bind(station)
    .bind(observed_at)
    .fetch_one(&pool)
    .await
    .expect("exactly one row");
    assert_eq!(
        row.get::<Option<f32>, _>("outtemp"),
        Some(33.0),
        "the later value for a metric two observations carried"
    );
    assert_eq!(row.get::<Option<f32>, _>("outhumidity"), Some(61.0));
    assert_eq!(
        row.get::<Option<f32>, _>("barometer"),
        Some(29.92),
        "the second observation's barometer survived the merge rather than being nulled"
    );
    assert_eq!(
        row.get::<Option<f32>, _>("windspeed"),
        Some(7.25),
        "and so did the third observation's wind speed"
    );

    // Every observation contributed, so every metric the frame carried is inventory.
    let keys: BTreeSet<String> =
        sqlx::query_scalar("SELECT metric_key FROM station_metrics WHERE station_id = $1")
            .bind(station)
            .fetch_all(&pool)
            .await
            .expect("read")
            .into_iter()
            .collect();
    assert_eq!(
        keys,
        ["barometer", "out_humidity", "out_temp", "wind_speed"]
            .into_iter()
            .map(String::from)
            .collect::<BTreeSet<_>>(),
        "got {keys:?}"
    );
    touched(
        &pool,
        "envelopes_sharing_an_instant_in_one_batch_are_merged_instead_of_failing",
    )
    .await;
}

// ---------------------------------------------------------------------------------------
// "`station_metrics` reflects what has been written", and the `stations` projection
// ---------------------------------------------------------------------------------------

/// **D-56**, both halves, in one transaction with the rows they describe.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn the_projections_reflect_what_has_been_written() {
    let station = "db-tests:projections";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);

    let first = at(1_767_571_200);
    let middle = at(1_767_571_230);
    let second = at(1_767_571_260);
    // **Two readings in the first batch, at different instants.** A batch of one cannot
    // tell `first_seen = min` from `first_seen = max`, and binding one instant to both
    // columns is the obvious implementation: measured, it stored a station's `first_seen`
    // thirty seconds after the earliest reading it had ever been sent.
    w.store(&[
        envelope(
            station,
            first,
            1,
            Reading {
                out_temp: Some(44.0),
                barometer: Some(29.92),
                // The DEVICE's claim about itself, which `row()` configures as
                // `weatherlink-live` -- two different strings on purpose, so the two
                // columns below cannot both pass by coincidence.
                station_type: Some("davis-vantage-pro".into()),
                ..Reading::default()
            },
        ),
        envelope(
            station,
            middle,
            2,
            Reading {
                out_temp: Some(44.5),
                ..Reading::default()
            },
        ),
    ])
    .await
    .expect("stores");

    // `stations`: the configured name, type, zone and coordinates, with the altitude
    // converted from the configuration's metres to the projection's feet.
    let row = sqlx::query(
        "SELECT name, type, reported_type, timezone, latitude, longitude, altitude_ft, \
                snow_base_distance_mm, first_seen, last_seen \
           FROM stations WHERE station_id = $1",
    )
    .bind(station)
    .fetch_one(&pool)
    .await
    .expect("the writer created the projection row");
    assert_eq!(
        row.get::<String, _>("name"),
        format!("{station} (configured)"),
        "the configuration is authoritative for the name, not the reading"
    );
    assert_eq!(row.get::<String, _>("type"), "weatherlink-live");
    // **M5-5: the two station types are two columns and neither is the other's fallback.**
    // `type` is `config.stations.type`, the vocabulary `/stationinfo` returns; `reported_type`
    // is the driver's self-reported name, which is what `/latest`'s `stationtype` must be
    // (docs/legacy-api-contract.md §3.1). The configuration wins the first and does not
    // touch the second, which is the assertion -- a writer that coalesced them would pass
    // every other check here.
    assert_eq!(
        row.get::<Option<String>, _>("reported_type").as_deref(),
        Some("davis-vantage-pro"),
        "the device's own claim, not the configured type"
    );
    assert_eq!(row.get::<String, _>("timezone"), "America/Denver");
    assert_eq!(row.get::<Option<f64>, _>("latitude"), Some(39.7392));
    let feet = row
        .get::<Option<f64>, _>("altitude_ft")
        .expect("the altitude is projected");
    assert!(
        (feet - 1609.0 / 0.3048).abs() < 1e-6,
        "1609 m is {feet} ft, which should be ~5279.5 -- the column names carry the units \
         so the conversion cannot be skipped"
    );
    assert_eq!(
        row.get::<Option<f64>, _>("snow_base_distance_mm"),
        Some(1500.0)
    );
    assert_eq!(
        row.get::<Option<DateTime<Utc>>, _>("last_seen"),
        Some(middle),
        "last_seen is the newest observation instant in the batch, not `now()`"
    );
    assert_eq!(
        row.get::<DateTime<Utc>, _>("first_seen"),
        first,
        "and first_seen is the oldest, not the same instant as last_seen"
    );
    let first_seen = row.get::<DateTime<Utc>, _>("first_seen");

    // `station_metrics`: exactly the metrics the batch carried, keyed by the registry's
    // stable key rather than by the column name.
    let keys: BTreeSet<String> =
        sqlx::query_scalar("SELECT metric_key FROM station_metrics WHERE station_id = $1")
            .bind(station)
            .fetch_all(&pool)
            .await
            .expect("read")
            .into_iter()
            .collect();
    assert_eq!(
        keys,
        ["barometer", "out_temp"]
            .into_iter()
            .map(String::from)
            .collect::<BTreeSet<_>>(),
        "`out_temp` is the registry key; `outtemp` is the column, and the column's own \
         COMMENT says which one belongs here"
    );
    // The same min/max property per metric. `out_temp` was in both readings and
    // `barometer` only in the first, so their spans differ -- which a single bound instant
    // would have collapsed.
    let span = sqlx::query(
        "SELECT metric_key, first_seen, last_seen FROM station_metrics \
           WHERE station_id = $1 ORDER BY metric_key",
    )
    .bind(station)
    .fetch_all(&pool)
    .await
    .expect("read");
    assert_eq!(span[0].get::<String, _>("metric_key"), "barometer");
    assert_eq!(span[0].get::<DateTime<Utc>, _>("first_seen"), first);
    assert_eq!(span[0].get::<DateTime<Utc>, _>("last_seen"), first);
    assert_eq!(span[1].get::<String, _>("metric_key"), "out_temp");
    assert_eq!(span[1].get::<DateTime<Utc>, _>("first_seen"), first);
    assert_eq!(span[1].get::<DateTime<Utc>, _>("last_seen"), middle);

    // A second batch adding a metric: the inventory grows, `last_seen` advances, and
    // `first_seen` does not move.
    w.store(&[envelope(
        station,
        second,
        2,
        Reading {
            out_temp: Some(45.0),
            wind_speed: Some(3.5),
            ..Reading::default()
        },
    )])
    .await
    .expect("stores");

    let keys: BTreeSet<String> =
        sqlx::query_scalar("SELECT metric_key FROM station_metrics WHERE station_id = $1")
            .bind(station)
            .fetch_all(&pool)
            .await
            .expect("read")
            .into_iter()
            .collect();
    assert!(
        keys.contains("wind_speed") && keys.contains("barometer"),
        "a metric that stopped being reported stays in the inventory: the table answers \
         'what has this station ever reported', which is what the Go TODO at \
         grpcreceiver/station.go:64 wanted. Got {keys:?}"
    );
    let row = sqlx::query("SELECT first_seen, last_seen FROM stations WHERE station_id = $1")
        .bind(station)
        .fetch_one(&pool)
        .await
        .expect("read");
    assert_eq!(row.get::<DateTime<Utc>, _>("first_seen"), first_seen);
    assert_eq!(
        row.get::<Option<DateTime<Utc>>, _>("last_seen"),
        Some(second)
    );

    // An out-of-order replay must not move `last_seen` backwards. `greatest(...)` is what
    // does it, and a plain assignment is the plausible alternative that passes every
    // assertion above.
    w.store(&[envelope(
        station,
        first,
        1,
        Reading {
            out_temp: Some(44.0),
            ..Reading::default()
        },
    )])
    .await
    .expect("stores");
    let last: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT last_seen FROM stations WHERE station_id = $1")
            .bind(station)
            .fetch_one(&pool)
            .await
            .expect("read");
    assert_eq!(last, Some(second), "a replay does not rewind last_seen");
    touched(&pool, "the_projections_reflect_what_has_been_written").await;
}

/// A station the registry has never heard of — a peer's received station, until M6-4
/// resolves its key — is **stored**, with the projection filled from the reading.
///
/// The alternative is refusing a reading because a non-authoritative projection row cannot
/// be built, and W4 §2.1 is explicit that readings are the thing that must not be lost
/// (**D-30**): "bookkeeping for a non-authoritative projection is not worth putting in
/// front of them".
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_station_the_registry_does_not_know_is_still_stored() {
    let station = "db-tests:unknown";
    let pool = prepare(&[station]).await;
    // A registry that knows a *different* station, so the lookup genuinely misses.
    let registry: Arc<dyn StationRegistry> = Arc::new(ConfigRegistry::new(RegistrySnapshot::new(
        &[row("db-tests:somebody-else")],
        std::iter::empty(),
    )));
    let w = TimescaleWriter::new(pool.clone(), registry).expect("builds");

    let observed_at = at(1_767_657_600);
    w.store(&[envelope(
        station,
        observed_at,
        1,
        Reading {
            out_temp: Some(33.0),
            station_name: Some("a satellite's station".into()),
            station_type: Some("davis".into()),
            ..Reading::default()
        },
    )])
    .await
    .expect("an unknown station's reading is stored");

    let row = sqlx::query(
        "SELECT name, type, reported_type, timezone, latitude FROM stations \
           WHERE station_id = $1",
    )
    .bind(station)
    .fetch_one(&pool)
    .await
    .expect("the projection row exists");
    assert_eq!(
        row.get::<String, _>("name"),
        "a satellite's station",
        "the reading's own name is the fallback"
    );
    assert_eq!(row.get::<String, _>("type"), "davis");
    assert_eq!(
        row.get::<Option<String>, _>("reported_type").as_deref(),
        Some("davis"),
        "with no configuration row the two type columns agree, because there is only one \
         answer -- which is why the test above uses two different strings"
    );
    assert_eq!(
        row.get::<String, _>("timezone"),
        "UTC",
        "the schema's own default, repeated because the column is NOT NULL"
    );
    assert_eq!(
        row.get::<Option<f64>, _>("latitude"),
        None,
        "a guessed coordinate would be worse than a NULL one"
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM observations WHERE station_id = $1")
        .bind(station)
        .fetch_one(&pool)
        .await
        .expect("counted");
    assert_eq!(count, 1);
    touched(
        &pool,
        "a_station_the_registry_does_not_know_is_still_stored",
    )
    .await;
}

/// **A station whose configuration row goes away does not lose its projection.**
///
/// The `stations` row is a projection of `config.stations` (W4 §2.1), and the writer is
/// what copies it. An operator who deletes or re-keys a configuration row while that
/// station still has unacked envelopes in the spool would otherwise have the replay rewrite
/// the projection from the reading: coordinates to `NULL`, `timezone` to `'UTC'`, and the
/// display name to whatever the driver calls itself — or to the bare station key. `/span`
/// renders that name, and M3-4's `Calendar { TzSource::Station }` reads that zone.
///
/// So the `DO UPDATE` is non-destructive: `coalesce` for the nullable columns, and the
/// three `NOT NULL` ones are only overwritten when the configuration actually had an answer.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_vanished_configuration_row_does_not_erase_the_projection() {
    let station = "db-tests:vanished";
    let pool = prepare(&[station]).await;

    // First pass: the station is configured, so the projection is filled from it.
    let configured = writer(&pool, station);
    let first = at(1_767_744_000);
    configured
        .store(&[envelope(
            station,
            first,
            1,
            Reading {
                out_temp: Some(44.0),
                station_name: Some("what the driver calls itself".into()),
                ..Reading::default()
            },
        )])
        .await
        .expect("stores");
    let projection =
        sqlx::query("SELECT name, timezone, latitude FROM stations WHERE station_id = $1")
            .bind(station)
            .fetch_one(&pool)
            .await
            .expect("the projection row exists");
    assert_eq!(
        projection.get::<String, _>("name"),
        format!("{station} (configured)")
    );
    assert_eq!(projection.get::<String, _>("timezone"), "America/Denver");
    assert_eq!(projection.get::<Option<f64>, _>("latitude"), Some(39.7392));

    // Second pass: the configuration row is gone and a spooled envelope replays.
    let orphaned: Arc<dyn StationRegistry> = Arc::new(ConfigRegistry::new(RegistrySnapshot::new(
        &[row("db-tests:somebody-else")],
        std::iter::empty(),
    )));
    let w = TimescaleWriter::new(pool.clone(), orphaned).expect("builds");
    w.store(&[envelope(
        station,
        at(1_767_744_060),
        2,
        Reading {
            out_temp: Some(45.0),
            station_name: Some("what the driver calls itself".into()),
            ..Reading::default()
        },
    )])
    .await
    .expect("an orphaned station's reading is still stored");

    let projection = sqlx::query(
        "SELECT name, type, timezone, latitude, longitude, altitude_ft, \
                snow_base_distance_mm, last_seen \
           FROM stations WHERE station_id = $1",
    )
    .bind(station)
    .fetch_one(&pool)
    .await
    .expect("the projection row is still there");
    assert_eq!(
        projection.get::<String, _>("name"),
        format!("{station} (configured)"),
        "the configured name survived; the reading's own name did not overwrite it"
    );
    assert_eq!(projection.get::<String, _>("type"), "weatherlink-live");
    assert_eq!(
        projection.get::<String, _>("timezone"),
        "America/Denver",
        "a station's rollover zone is not quietly reset to UTC"
    );
    assert_eq!(projection.get::<Option<f64>, _>("latitude"), Some(39.7392));
    assert_eq!(
        projection.get::<Option<f64>, _>("longitude"),
        Some(-104.9903)
    );
    assert!(projection.get::<Option<f64>, _>("altitude_ft").is_some());
    assert_eq!(
        projection.get::<Option<f64>, _>("snow_base_distance_mm"),
        Some(1500.0)
    );
    // `last_seen` still advances: the reading was stored, which is the fact it records.
    assert_eq!(
        projection.get::<Option<DateTime<Utc>>, _>("last_seen"),
        Some(at(1_767_744_060))
    );
    touched(
        &pool,
        "a_vanished_configuration_row_does_not_erase_the_projection",
    )
    .await;
}

/// **One statement at the designed batch size.**
///
/// W3 §2.4 sizes the durable cursor's read-ahead at 256 envelopes against PostgreSQL's
/// 65,535-bind-parameter limit — "at the registry's 216 allocated columns the hard ceiling
/// is 303 rows per multi-row `INSERT`; 256 is the power of two below it" — and the writer
/// uses `unnest`, which binds one array per column and is therefore 216 parameters for any
/// batch size. That turns §2.4's figure from a *limit* into a *latency* figure, and the
/// unit test asserts the parameter count against the statement text.
///
/// What only a real server can answer is whether the statement actually executes at that
/// width: array length is not parameter count, but a 256-element `timestamptz[]` across 216
/// arrays is 55,296 values in one round trip and nothing had ever run it.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_full_batch_of_256_is_one_statement() {
    let station = "db-tests:full-batch";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);

    // 256 is `mw_pipeline::READ_AHEAD`, which is what the cursor hands a sink.
    let batch: Vec<Envelope> = (0..256u32)
        .map(|i| {
            envelope(
                station,
                at(1_767_830_400 + i64::from(i) * 2),
                u64::from(i) + 1,
                Reading {
                    out_temp: Some(40.0 + i as f32 / 8.0),
                    barometer: Some(29.92),
                    out_humidity: Some(55.0),
                    extra_text1: Some(format!("reading {i}")),
                    lightning_day: Some(i as i32),
                    ..Reading::default()
                },
            )
        })
        .collect();

    let stored = w.store(&batch).await.expect("256 rows in one statement");
    assert_eq!(stored.stored, 256);
    assert_eq!(stored.rows, 256, "256 distinct instants, 256 rows");

    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM observations WHERE station_id = $1")
        .bind(station)
        .fetch_one(&pool)
        .await
        .expect("counted");
    assert_eq!(count, 256);
    // The ends, so a truncated array would be visible rather than averaged away.
    let first: Option<f32> = sqlx::query_scalar(
        "SELECT outtemp FROM observations WHERE station_id = $1 ORDER BY time LIMIT 1",
    )
    .bind(station)
    .fetch_one(&pool)
    .await
    .expect("read");
    let last: Option<f32> = sqlx::query_scalar(
        "SELECT outtemp FROM observations WHERE station_id = $1 ORDER BY time DESC LIMIT 1",
    )
    .bind(station)
    .fetch_one(&pool)
    .await
    .expect("read");
    assert_eq!(first, Some(40.0));
    assert_eq!(last, Some(40.0 + 255.0 / 8.0));
    touched(&pool, "a_full_batch_of_256_is_one_statement").await;
}

// ---------------------------------------------------------------------------------------
// The read half — implementation-plan.md M3-4
// ---------------------------------------------------------------------------------------

/// Refresh the aggregate hierarchy over `[from, to)`, bottom level first.
///
/// Every level is `materialized_only = true` (the W4 migration says why: TimescaleDB
/// cannot build an aggregate on a real-time aggregate), so an unrefreshed bucket returns
/// **no row** rather than a partial one — and each level reads the level below it
/// (**D-11**), so the order is load-bearing. In the daemon this is four policy jobs on four
/// staggered schedules; in a test it has to be done by hand or the reads below find
/// nothing.
///
/// The window is widened to whole buckets **per level**, because
/// `refresh_continuous_aggregate` refuses a window narrower than one of the view's own
/// buckets — "refresh window too small" — and a ten-minute range is narrower than a day.
/// Widening is also what the real policies do: each one's `start_offset` covers several
/// buckets so that a late or replayed reading in a recent bucket is picked up.
async fn materialise(pool: &PgPool, from: DateTime<Utc>, to: DateTime<Utc>) {
    for (view, bucket) in [
        ("observations_1m", 60i64),
        ("observations_5m", 300),
        ("observations_1h", 3600),
        ("observations_1d", 86_400),
    ] {
        let lo = from.timestamp() - from.timestamp().rem_euclid(bucket);
        let floored = to.timestamp() - to.timestamp().rem_euclid(bucket);
        let hi = if floored == to.timestamp() {
            to.timestamp()
        } else {
            floored + bucket
        };
        sqlx::query(&format!(
            "CALL refresh_continuous_aggregate('{view}', $1, $2)"
        ))
        .bind(at(lo))
        .bind(at(hi.max(lo + bucket)))
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("refreshing {view}: {e}"));
    }
}

/// **M3-4's first done-criterion: a ten-minute mean over the rolled-up buckets equals the
/// same mean computed directly from raw.**
///
/// Ten minutes with **uneven** counts, which is the case that distinguishes a correct
/// roll-up from the obvious wrong one: minute *k* carries *k+1* readings, so the mean of
/// the per-minute means is not the mean of the readings. **D-12** measured that
/// `avg(avg(x))` disagreed with the direct average in 658 of 868 real bucket pairs and in
/// **all 56** uneven ones.
///
/// What this covers and what it does not, stated because the two halves are in two crates
/// that may not name each other (`ci/layers.toml` puts `mw-store` and `mw-pipeline` in the
/// same layer):
///
/// - **Here**: that `observations_1m`'s `_sum` and `_count` really are the sum and count of
///   the raw readings, that [`TimescaleReader::buckets`] returns them in the positions
///   `mw_types::LEVELS[0].columns` declares, and that `Σsum / Σcount` over ten of them is
///   `avg()` over the raw rows — the database half, which no unit test can assert.
/// - **`mw_pipeline::rollup::ring`**: that `Ring::resolve` performs exactly that expression
///   for `Agg::Mean`, and the same for the other four strategies. The arithmetic below is
///   the same expression deliberately, so the two are checkable against each other by
///   reading them.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_ten_minute_mean_over_the_rolled_up_buckets_equals_the_mean_from_raw() {
    let station = "db-tests:rollup-mean";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);

    // 2026-01-05T00:00:00Z, well away from every other test's window so that the
    // continuous-aggregate refresh below is cheap.
    let base = 1_767_571_200i64;
    let mut batch: Vec<Envelope> = Vec::new();
    let mut seq = 0u64;
    for minute in 0..10i64 {
        // Minute k carries k+1 readings, each 1 degree apart from a per-minute base, so
        // the counts are uneven and the per-minute means differ.
        for reading in 0..=minute {
            seq += 1;
            batch.push(envelope(
                station,
                at(base + minute * 60 + reading),
                seq,
                Reading {
                    out_temp: Some(40.0 + (minute * 10 + reading) as f32),
                    wind_speed: Some(2.0 + minute as f32),
                    ..Reading::default()
                },
            ));
        }
    }
    let expected_rows = batch.len();
    w.store(&batch).await.expect("the readings are stored");
    materialise(&pool, at(base), at(base + 600)).await;

    // What the database says, directly from raw. `avg(real)` returns double precision, so
    // this is the same accumulation width the aggregate uses (**D-14**).
    let direct: f64 = sqlx::query_scalar(
        "SELECT avg(outtemp)::float8 FROM observations
         WHERE station_id = $1 AND time >= $2 AND time < $3",
    )
    .bind(station)
    .bind(at(base))
    .bind(at(base + 600))
    .fetch_one(&pool)
    .await
    .expect("the raw average");

    // What the read half says, rolled up. The same expression
    // `mw_pipeline::rollup::ring::Ring::resolve` evaluates for `Agg::Mean`.
    let reader = TimescaleReader::new(pool.clone());
    let buckets = reader
        .buckets(BucketQuery {
            station: StationKey::new(station),
            since: at(base),
            limit: 60,
        })
        .await
        .expect("the 1-minute level is materialised");
    assert_eq!(buckets.len(), 10, "ten minutes, ten buckets");
    assert!(
        buckets.windows(2).all(|w| w[0].bucket < w[1].bucket),
        "oldest first, which is what an incremental refresh resumes from"
    );
    let columns = mw_types::LEVELS
        .iter()
        .find(|l| l.name == "1m")
        .map(|l| l.columns)
        .expect("the 1-minute level");
    for b in &buckets {
        assert_eq!(
            b.values.len(),
            columns.len(),
            "one value per declared column, which is what lets a consumer index"
        );
    }
    let position = |name: &str| {
        columns
            .iter()
            .position(|c| c.column == name)
            .unwrap_or_else(|| panic!("{name} is not a 1-minute column"))
    };
    let (sum_at, count_at) = (position("outtemp_sum"), position("outtemp_count"));
    let mut total = 0.0f64;
    let mut n = 0.0f64;
    for b in &buckets {
        if let (Some(s), Some(c)) = (b.values[sum_at], b.values[count_at]) {
            total += s;
            n += c;
        }
    }
    assert!(n > 0.0, "ten buckets of readings");
    assert_eq!(n as usize, expected_rows, "every reading is counted once");
    let rolled = total / n;

    // The two agree. Asserted as an exact difference rather than an epsilon chosen for
    // comfort: both sides accumulate `outtemp::double precision` over the same values, so
    // the only room for disagreement is summation order, and the figure this prints is
    // what the PR reports.
    assert!(
        (rolled - direct).abs() < 1e-9,
        "rolled up {rolled}, direct {direct}, difference {}",
        rolled - direct
    );

    // **And the wrong answer is a long way away**, which is what makes the assertion above
    // mean something. The mean of the per-minute means is what `avg(avg(x))` would give.
    let mean_of_means: f64 = buckets
        .iter()
        .filter_map(|b| match (b.values[sum_at], b.values[count_at]) {
            (Some(s), Some(c)) if c > 0.0 => Some(s / c),
            _ => None,
        })
        .sum::<f64>()
        / buckets.len() as f64;
    assert!(
        (mean_of_means - rolled).abs() > 1.0,
        "the uneven counts have to make avg(avg(x)) wrong for this test to be testing \
         anything: mean-of-means {mean_of_means}, correct {rolled}"
    );

    // The max follows the same path and is exact for a different reason: the max of the
    // per-bucket maxima **is** the max of the readings, which is why a ten-minute wind gust
    // needs no raw access even though `calculate_wind_gust` reads raw.
    let max_at = position("windspeed_max");
    let gust = buckets
        .iter()
        .filter_map(|b| b.values[max_at])
        .fold(f64::NEG_INFINITY, f64::max);
    let direct_gust: f64 = sqlx::query_scalar(
        "SELECT max(windspeed)::float8 FROM observations
         WHERE station_id = $1 AND time >= $2 AND time < $3",
    )
    .bind(station)
    .bind(at(base))
    .bind(at(base + 600))
    .fetch_one(&pool)
    .await
    .expect("the raw maximum");
    assert!(
        (gust - direct_gust).abs() < 1e-9,
        "{gust} against {direct_gust}"
    );

    // A metric nothing reported is NULL in the bucket state too, so an empty window is
    // absent rather than zero (**D-26**) all the way down.
    let unreported = position("soiltemp4_sum");
    assert!(buckets.iter().all(|b| b.values[unreported].is_none()));

    touched(
        &pool,
        "a_ten_minute_mean_over_the_rolled_up_buckets_equals_the_mean_from_raw",
    )
    .await;
}

/// **The decomposition's exactness claim, against the database.** A range stitched from day
/// buckets with hour and minute edges sums to the same total as the raw rows it covers.
///
/// This is what makes a station-local month affordable: a local month in `America/Denver`
/// begins at `07:00Z`, which is on the 1-hour grid and not the 1-day one, so the shape is
/// *hour edges around day buckets*. **D-13** is why it is exact rather than close — a 1-day
/// bucket's `rainincremental_total` is the sum of its 24 hourly totals, which are the sums
/// of their 1-minute totals, every addition in double precision (**D-14**).
///
/// The Go equivalent stitches the same levels and loses up to five minutes of rain from
/// every figure: `update_rainfall_summary` reads raw rows `>= date_trunc('hour', NOW()) +
/// (minute/5*5) minutes`, so the 5-minute bucket in progress is counted by neither its
/// aggregate term nor its raw term.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_range_stitched_across_three_levels_totals_the_same_as_raw() {
    let station = "db-tests:rollup-stitch";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);

    // 2026-01-07T00:00:00Z. Three days of rain, one hundredth of an inch every ten
    // minutes, so the total over any range is a count of ten-minute slots.
    let base = 1_767_744_000i64;
    let minutes = 3 * 24 * 60;
    let mut seq = 0u64;
    for chunk in (0..minutes).step_by(256) {
        let batch: Vec<Envelope> = (chunk..(chunk + 256).min(minutes))
            .map(|m| {
                seq += 1;
                envelope(
                    station,
                    at(base + m * 60),
                    seq,
                    Reading {
                        rain_incremental: if m % 10 == 0 { Some(0.01) } else { None },
                        ..Reading::default()
                    },
                )
            })
            .collect();
        w.store(&batch).await.expect("stored");
    }
    materialise(&pool, at(base), at(base + minutes * 60)).await;

    let reader = TimescaleReader::new(pool.clone());
    // A range whose ends are on neither the day nor the hour grid, which is the shape a
    // station-local month in a 45-minute zone has: 2026-01-07T07:15Z to 2026-01-09T18:42Z,
    // floored to the minute.
    let from = at(base + 7 * 3600 + 15 * 60);
    let until = at(base + 2 * 86_400 + 18 * 3600 + 42 * 60);
    // `now` far enough past the range that every level's refresh margin is satisfied, so
    // the decomposition really does reach for day buckets.
    let now = until + chrono::Duration::days(2);

    // The pieces a caller builds. Re-derived here rather than imported: `mw-pipeline` owns
    // `decompose` and `ci/layers.toml` forbids this crate from naming it, so what this
    // test asserts is the **store's** half — that one sum per piece, across three levels,
    // adds up to the raw total. `mw_pipeline::rollup::calendar`'s own tests assert that the
    // pieces tile the range.
    let hour = chrono::Duration::hours(1);
    let first_hour = from + (hour - chrono::Duration::minutes(15));
    let first_day = at(base + 86_400);
    let last_day = at(base + 2 * 86_400);
    let last_hour = until - chrono::Duration::minutes(42);
    let pieces = vec![
        Piece {
            level: BucketLevel::Minute,
            from,
            until: first_hour,
        },
        Piece {
            level: BucketLevel::Hour,
            from: first_hour,
            until: first_day,
        },
        Piece {
            level: BucketLevel::Day,
            from: first_day,
            until: last_day,
        },
        Piece {
            level: BucketLevel::Hour,
            from: last_day,
            until: last_hour,
        },
        Piece {
            level: BucketLevel::Minute,
            from: last_hour,
            until,
        },
    ];
    // The pieces really do tile the range, asserted here so that a mistake in the fixture
    // above is a failure about the fixture rather than about the store.
    assert_eq!(pieces[0].from, from);
    assert_eq!(pieces.last().expect("non-empty").until, until);
    for pair in pieces.windows(2) {
        assert_eq!(pair[0].until, pair[1].from, "{:?} {:?}", pair[0], pair[1]);
    }
    assert!(
        pieces.iter().any(|p| p.level == BucketLevel::Day),
        "the point of the stitch is that the middle is day buckets"
    );
    // The margin `mw_pipeline::rollup::calendar` applies: `now` is two days past the
    // range's end, so every level's refresh interval has certainly passed and reaching for
    // day buckets is legitimate rather than a read of something unmaterialised.
    assert!(now - until > chrono::Duration::hours(1));

    let sums = reader
        .totals(TotalsQuery {
            station: StationKey::new(station),
            metric: mw_types::MetricKey::RainIncremental,
            pieces: pieces.clone(),
        })
        .await
        .expect("every level is materialised");
    assert_eq!(sums.len(), pieces.len(), "one answer per piece, in order");
    let stitched: f64 = sums.iter().flatten().sum();

    // **`sum(rainincremental::double precision)`, not `sum(rainincremental)::float8`**, and
    // the difference is the whole of **D-14**: `sum(real)` accumulates in `real` and
    // returns `real`, so casting its answer afterwards compares a float4 accumulation
    // against a float8 one. Measured here, that disagrees in the sixth significant figure
    // — 3.5699973106384277 against 3.569999920204282 — which is the aggregate hierarchy
    // being *right* and the convenient query being wrong. The generated views widen every
    // sum for exactly this reason ("sums accumulate in double precision, never in the
    // column's own type", which the metric registry's generator says in the header of every
    // SQL file it emits), and this is the comparison that makes them comparable.
    let direct: f64 = sqlx::query_scalar(
        "SELECT sum(rainincremental::double precision) FROM observations
         WHERE station_id = $1 AND time >= $2 AND time < $3",
    )
    .bind(station)
    .bind(from)
    .bind(until)
    .fetch_one(&pool)
    .await
    .expect("the raw total");
    assert!(
        (stitched - direct).abs() < 1e-12,
        "stitched {stitched}, direct {direct}, difference {}",
        stitched - direct
    );
    assert!(
        direct > 0.0,
        "there has to be rain for this to mean anything"
    );

    // A piece no bucket falls in is `None`, not `0.0` — which is what makes an offline
    // gauge distinguishable from a dry day (**D-26**). The Go equivalents all write
    // `COALESCE(SUM(period_rain), 0)`.
    let empty = reader
        .totals(TotalsQuery {
            station: StationKey::new(station),
            metric: mw_types::MetricKey::RainIncremental,
            pieces: vec![Piece {
                level: BucketLevel::Minute,
                from: at(base - 86_400),
                until: at(base - 86_000),
            }],
        })
        .await
        .expect("an empty range is a legitimate question");
    assert_eq!(empty, vec![None], "no buckets is absent, not zero");

    touched(
        &pool,
        "a_range_stitched_across_three_levels_totals_the_same_as_raw",
    )
    .await;
}

/// The hourly series the storm walk reads: in bucket order, with a dry hour as `None`
/// rather than as a gap in the sequence.
///
/// The **shape** is the answer here rather than the sum, which is why it is a third method
/// on the read half: a rain event ends after 24 hours with no rain, and a dry spell is not
/// expressible as a total. The Go implementation has no concept of an event at all —
/// `calculate_storm_rainfall` carries `-- Simple approach: storm is any rainfall in the
/// last 24 hours`.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn an_hourly_rain_series_is_read_in_order_with_dry_hours_absent() {
    let station = "db-tests:rollup-series";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);

    // 2026-01-11T00:00:00Z, six hours, raining in the first and the last only.
    let base = 1_768_089_600i64;
    let batch: Vec<Envelope> = (0..6i64)
        .map(|h| {
            envelope(
                station,
                at(base + h * 3600 + 90),
                u64::try_from(h + 1).expect("in range"),
                Reading {
                    rain_incremental: if h == 0 || h == 5 { Some(0.2) } else { None },
                    out_temp: Some(35.0),
                    ..Reading::default()
                },
            )
        })
        .collect();
    w.store(&batch).await.expect("stored");
    materialise(&pool, at(base), at(base + 6 * 3600)).await;

    let reader = TimescaleReader::new(pool.clone());
    let series = reader
        .series(SeriesQuery {
            station: StationKey::new(station),
            metric: mw_types::MetricKey::RainIncremental,
            level: BucketLevel::Hour,
            since: at(base),
            limit: 720,
        })
        .await
        .expect("the hourly level is materialised");

    assert_eq!(series.len(), 6, "six hours with readings in them");
    assert!(
        series.windows(2).all(|w| w[0].bucket < w[1].bucket),
        "oldest first, which the dry-gap walk depends on"
    );
    let wet: Vec<usize> = series
        .iter()
        .enumerate()
        .filter(|(_, b)| b.total.is_some_and(|t| t > 0.0))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(wet, vec![0, 5], "the first and the last hour, by position");
    assert!(
        series[1..5].iter().all(|b| b.total.is_none()),
        "a dry hour is NULL and not 0.0, because the bucket's sum is over no rain rows: \
         {series:?}"
    );
    // Within float4's precision of 0.2, not within a double's: `rainincremental` is a
    // `float4` column, so 0.2 is stored as 0.20000000298023224 and the bucket's
    // double-precision sum of it is exactly that. The widening (**D-14**) protects the
    // *accumulation* order, not the value a 4-byte column can hold.
    let first = series[0].total.expect("the first hour had rain");
    assert!((first - 0.2).abs() < 1e-6, "{first}");

    // A metric with no declared total is a named refusal rather than an empty series: W2
    // D-11's vocabulary doing its job.
    let e = reader
        .series(SeriesQuery {
            station: StationKey::new(station),
            metric: mw_types::MetricKey::OutTemp,
            level: BucketLevel::Hour,
            since: at(base),
            limit: 720,
        })
        .await
        .expect_err("out_temp declares mean, min and max and no total");
    let chain = mw_types::DisplayChain(&e).to_string();
    assert!(chain.contains("OutTemp"), "{chain}");
    assert!(chain.contains("does not declare a `total`"), "{chain}");

    touched(
        &pool,
        "an_hourly_rain_series_is_read_in_order_with_dry_hours_absent",
    )
    .await;
}

// ---------------------------------------------------------------------------------------
// `ReadingStore::latest` — the newest raw reading, read back whole
// ---------------------------------------------------------------------------------------

/// **The one half `crates/mw-pipeline/src/snapshot/tests.rs` cannot assert.** Those tests
/// drive `snapshot:warm` over a fake store, so they check what the component does with a
/// `Reading`; this one checks that a `Reading` comes back out of 214 real columns in the
/// types the columns hold.
///
/// Three properties, and each has its own way of failing silently:
///
/// 1. **Every declared type survives the round trip.** The decode is one arm per
///    `sql_type` and the placement is the generated `Reading::set`, so a column whose
///    SQL type and whose generated field disagree would read back as `None` — a sensor
///    that looks like it stopped reporting. `float4`, `int4`, `int8`, `text` and
///    `timestamptz` are all asserted, because `buckets`' float8 cast — which is correct
///    there — would turn the last two into NULL here.
/// 2. **An unreported metric comes back `None`, not `0.0`** (**D-26**). The write path's
///    own test asserts the column is NULL; this asserts the read path does not fill it in.
/// 3. **The `since` bound is W1 Decision 15's ten minutes and it is in the statement.** A
///    row outside the window is not returned at all, which is what makes `/latest`'s
///    documented 404 a property of the query rather than of a filter a caller might
///    forget.
/// 4. **`station_type` comes back and `station_name` does not** — M5-5. Neither is a column
///    of `observations` any more, and they take different routes on purpose:
///    `/latest`'s `stationtype` is the driver's self-reported name and is read from
///    `stations.reported_type`, while `stationname` is configuration and is resolved by
///    `mw_api_legacy::Renderer` rather than here. This is the only test that can see
///    either, because the statement is what both facts are properties of.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn the_newest_reading_in_the_window_is_read_back_whole() {
    let station = "db-tests:latest";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);
    let reader = TimescaleReader::new(pool.clone());

    // Three rows: one well outside the recency window, and two inside it.
    let stale = at(1_767_300_000);
    let older = at(1_767_311_940);
    let newest = at(1_767_312_000);
    let reported = at(1_767_311_000);
    w.store(&[
        envelope(
            station,
            stale,
            1,
            Reading {
                barometer: Some(28.00),
                ..Reading::default()
            },
        ),
        envelope(
            station,
            older,
            2,
            Reading {
                barometer: Some(29.00),
                out_temp: Some(40.0),
                ..Reading::default()
            },
        ),
        envelope(
            station,
            newest,
            3,
            Reading {
                // float4
                barometer: Some(29.9375),
                // int4
                lightning_day: Some(17),
                // int8, past 2^32 so a column narrowed to int4 fails rather than
                // truncating quietly.
                date_utc: Some(4_294_967_296),
                // text
                extra_text1: Some("a note from the station".into()),
                // timestamptz
                storm_start: Some(reported),
                // Wire metadata, and the driver's own vocabulary rather than the
                // configured one (`row()` configures `weatherlink-live`).
                station_type: Some("campbell".into()),
                station_name: Some("what the device calls itself".into()),
                ..Reading::default()
            },
        ),
    ])
    .await
    .expect("stores");

    // 1 + 2. The newest row inside the window, in the types the columns hold.
    let got = reader
        .latest(mw_component::LatestQuery {
            station: StationKey::new(station),
            since: newest - chrono::Duration::seconds(600),
        })
        .await
        .expect("the query runs")
        .expect("one row is inside the ten-minute window");
    assert_eq!(got.time, newest, "the newest, not the first or the oldest");
    assert_eq!(got.station_id, station);
    assert_eq!(got.barometer, Some(29.9375), "float4");
    assert_eq!(got.lightning_day, Some(17), "int4");
    assert_eq!(got.date_utc, Some(4_294_967_296), "int8");
    assert_eq!(
        got.extra_text1.as_deref(),
        Some("a note from the station"),
        "text -- which a float8 cast would have turned into NULL"
    );
    assert_eq!(got.storm_start, Some(reported), "timestamptz, likewise");
    // 4. The device's claim survives a restart. The reading carried it on the wire, no
    // column of `observations` holds it, and `snapshot:warm` reads it back through this
    // query -- which is the whole reason `stations.reported_type` exists.
    assert_eq!(
        got.station_type.as_deref(),
        Some("campbell"),
        "`/latest`'s `stationtype` is the driver's self-reported name, read back from the \
         projection now that no raw column carries it"
    );
    assert_eq!(
        got.station_name, None,
        "and `stationname` is NOT reconstructed here: it is configuration, and \
         `mw_api_legacy::Renderer` reads it from `config.stations` (M5-5 criterion 2)"
    );
    assert_eq!(
        got.out_temp, None,
        "the previous row reported an outdoor temperature and this one did not, so the \
         field is None rather than 0.0 (D-26) -- and rather than the earlier row's value, \
         which is what a read that merged rows would produce"
    );
    // Every other metric is absent, which is the whole point of storing NULL: a snapshot
    // rendered from this reading emits nothing for them rather than a zero.
    let reported_metrics = METRICS
        .iter()
        .filter(|m| got.value(m.key).is_some())
        .count();
    assert_eq!(
        reported_metrics, 5,
        "exactly the five metrics this row carried"
    );

    // 3. The recency bound is in the statement.
    let outside = reader
        .latest(mw_component::LatestQuery {
            station: StationKey::new(station),
            since: newest + chrono::Duration::seconds(1),
        })
        .await
        .expect("the query runs");
    assert!(
        outside.is_none(),
        "a station whose newest row is outside the window has no reading to seed, which \
         is the 404 `contract/fixtures/latest-no-recent-data` pins -- got {outside:?}"
    );

    // A station that has never reported is the same answer, by a different route.
    let unknown = reader
        .latest(mw_component::LatestQuery {
            station: StationKey::new("db-tests:latest-nobody"),
            since: newest - chrono::Duration::seconds(600),
        })
        .await
        .expect("the query runs");
    assert!(unknown.is_none());

    touched(&pool, "the_newest_reading_in_the_window_is_read_back_whole").await;
}

/// **W1-BUG-1 stays dead, end to end**: `/span` for a station that has never reported a
/// wind direction returns a bucket with `winddir = 0`, not an error.
///
/// `ci/db/schema-assertions.sql` A-3 asserts the finaliser in isolation --
/// `mw_circular_mean(NULL, NULL, NULL)` is `0` and not a division by zero. This asserts the
/// **query the frozen endpoint actually issues**, over a station whose `winddir` column is
/// NULL in every row, through `ReadingStore::span`. The two are different failures: the Go
/// bug is `SQLSTATE 22012` from `circular_avg_final` dividing by an accumulator that stayed
/// zero, and it is a *query* failure rather than a wrong number -- so a finaliser that was
/// right and a `SELECT` that called it with the wrong arguments would pass A-3 and `500`
/// here.
///
/// It is latent in the Go tree only because the Go writer inserts its whole reading struct,
/// zeros included. **This** writer stores `NULL` for an unreported metric (**D-26**), which
/// makes the defect live -- so the regression test belongs to the item that first issues
/// the query, which is M4-2.
///
/// `windd` is `"swift_optional": false` in `contract/legacy-v1.json`, so returning NULL
/// instead of `0` would fail the iOS decode of the whole `/span` response rather than one
/// field. W4 **D-8** chose zero for that reason.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_span_over_a_station_with_no_wind_direction_returns_zero_rather_than_failing() {
    let station = "db-tests:w1-bug-1";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);
    let reader = TimescaleReader::new(pool.clone());

    // 2026-01-12T00:00:00Z, away from every other test's window.
    let base = 1_768_176_000i64;
    let mut batch: Vec<Envelope> = Vec::new();
    for minute in 0..10i64 {
        batch.push(envelope(
            station,
            at(base + minute * 60),
            (minute + 1) as u64,
            Reading {
                out_temp: Some(40.0 + minute as f32),
                wind_speed: Some(3.0),
                // **No `wind_dir`.** Which is the whole test: the column is NULL in every
                // row, so the aggregate's sine sum, cosine sum and direction count are all
                // NULL and the Go finaliser divides by zero.
                ..Reading::default()
            },
        ));
    }
    w.store(&batch).await.expect("the readings are stored");
    materialise(&pool, at(base), at(base + 600)).await;

    let columns = vec![
        (MetricKey::OutTemp, Agg::Mean),
        (MetricKey::WindDir, Agg::CircularMean),
        (MetricKey::WindSpeed, Agg::Mean),
    ];
    let span = reader
        .span(mw_component::SpanQuery {
            station: StationKey::new(station),
            level: mw_component::BucketLevel::Minute,
            since: at(base),
            // The whole window is closed, so the prefix is all ten buckets and the tail is
            // the minute after them -- which has no readings and must come back `None`
            // rather than as a row of NULLs.
            tail_start: at(base + 600),
            columns,
            limit: 64,
        })
        .await
        .expect("the query RUNS, which is the half W1-BUG-1 is about");

    assert_eq!(span.prefix.len(), 10, "ten one-minute buckets");
    assert!(
        span.tail.is_none(),
        "the trailing bucket has no readings in it, so it is absent from the response \
         rather than a row of zeros"
    );
    for (i, bucket) in span.prefix.iter().enumerate() {
        assert_eq!(
            bucket.values[1],
            Some(0.0),
            "bucket {i}: a station that never reported a direction gets 0, not NULL -- \
             `windd` is a non-optional Swift Double and a missing key fails the decode of \
             the whole /span response"
        );
        assert_eq!(
            bucket.values[0],
            Some(f64::from(40.0 + i as f32)),
            "bucket {i}: the metrics it did report are unaffected"
        );
        assert_eq!(bucket.values[2], Some(3.0), "bucket {i}");
    }

    // And the converse, so that the zero above is not simply what this column always
    // returns: a station that *does* report a direction gets the vector mean of it.
    let reporting = "db-tests:w1-bug-1-reporting";
    let pool = prepare(&[reporting]).await;
    let w = writer(&pool, reporting);
    let reader = TimescaleReader::new(pool.clone());
    w.store(&[
        envelope(
            reporting,
            at(base),
            1,
            Reading {
                wind_dir: Some(80.0),
                ..Reading::default()
            },
        ),
        envelope(
            reporting,
            at(base + 10),
            2,
            Reading {
                wind_dir: Some(100.0),
                ..Reading::default()
            },
        ),
    ])
    .await
    .expect("stores");
    materialise(&pool, at(base), at(base + 60)).await;
    let span = reader
        .span(mw_component::SpanQuery {
            station: StationKey::new(reporting),
            level: mw_component::BucketLevel::Minute,
            since: at(base),
            tail_start: at(base + 60),
            columns: vec![(MetricKey::WindDir, Agg::CircularMean)],
            limit: 8,
        })
        .await
        .expect("the query runs");
    let got = span.prefix[0].values[0].expect("a direction was reported");
    assert!(
        (got - 90.0).abs() < 1e-6,
        "the vector mean of 80 and 100 degrees is 90, got {got}"
    );

    touched(
        &pool,
        "a_span_over_a_station_with_no_wind_direction_returns_zero_rather_than_failing",
    )
    .await;
}

fn minute_floor(t: DateTime<Utc>) -> DateTime<Utc> {
    at(t.timestamp() - t.timestamp().rem_euclid(60))
}

fn range_query(
    station: &str,
    from: DateTime<Utc>,
    until: DateTime<Utc>,
    columns: Vec<(MetricKey, Agg)>,
) -> RangeQuery {
    RangeQuery {
        station: StationKey::new(station),
        level: BucketLevel::Minute,
        from,
        until,
        tail_start: minute_floor(Utc::now()),
        columns,
        limit: 1_000,
    }
}

/// The view's sums and counts, merged across buckets, give the mean of the raw readings
/// themselves -- which a mean of per-bucket means would not, had the buckets uneven counts.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_range_in_the_past_merges_to_the_same_mean_as_the_raw_readings() {
    let station = "db-tests:range-past";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);
    let reader = TimescaleReader::new(pool.clone());

    let two_days_ago = (Utc::now() - chrono::Duration::days(2)).timestamp();
    let base = two_days_ago - two_days_ago.rem_euclid(3600);
    let values: Vec<f32> = (0..120).map(|i| 10.0 + i as f32 * 0.25).collect();
    let batch: Vec<Envelope> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            envelope(
                station,
                at(base + i as i64 * 30),
                i as u64 + 1,
                Reading {
                    out_temp: Some(*v),
                    ..Reading::default()
                },
            )
        })
        .collect();
    w.store(&batch).await.expect("the readings are stored");
    materialise(&pool, at(base), at(base + 3600)).await;

    let range = reader
        .range(range_query(
            station,
            at(base),
            at(base + 3600),
            vec![(MetricKey::OutTemp, Agg::Mean)],
        ))
        .await
        .expect("the range is read");

    assert_eq!(range.prefix.len(), 60, "sixty one-minute buckets");
    assert!(
        range.backfill.is_empty() && range.tail.is_none(),
        "{range:?}"
    );
    let merged = range
        .prefix
        .iter()
        .map(|b| b.values[0].expect("every minute has two readings"))
        .reduce(|a, b| a.merge(b).expect("both are means"))
        .expect("sixty buckets");
    let expected = values.iter().map(|v| f64::from(*v)).sum::<f64>() / values.len() as f64;
    let got = merged.finish().expect("a mean over readings");
    assert!((got - expected).abs() < 1e-6, "{got} != {expected}");
    touched(
        &pool,
        "a_range_in_the_past_merges_to_the_same_mean_as_the_raw_readings",
    )
    .await;
}

/// A range reaching now gets the still-filling minute from raw, though no aggregate has run.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_range_reaching_now_carries_the_unmaterialised_tail() {
    let station = "db-tests:range-tail";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);
    let reader = TimescaleReader::new(pool.clone());

    let mut q = range_query(
        station,
        at(0),
        at(0),
        vec![
            (MetricKey::OutTemp, Agg::Mean),
            (MetricKey::OutTemp, Agg::Max),
        ],
    );
    q.from = q.tail_start - chrono::Duration::minutes(10);
    q.until = q.tail_start + chrono::Duration::minutes(1);
    // Clear what an earlier run left in the view: `prepare` deletes raw rows only.
    materialise(&pool, q.from, q.tail_start).await;
    w.store(&[
        envelope(
            station,
            q.tail_start,
            1,
            Reading {
                out_temp: Some(20.0),
                ..Reading::default()
            },
        ),
        envelope(
            station,
            q.tail_start + chrono::Duration::seconds(1),
            2,
            Reading {
                out_temp: Some(22.0),
                ..Reading::default()
            },
        ),
    ])
    .await
    .expect("the readings are stored");

    let tail_start = q.tail_start;
    let range = reader.range(q).await.expect("the range is read");
    assert!(range.prefix.is_empty(), "{range:?}");
    assert!(range.backfill.is_empty(), "{range:?}");
    let tail = range.tail.expect("the current minute has readings");
    assert_eq!(tail.bucket, tail_start);
    assert_eq!(
        tail.values,
        vec![
            Some(Partial::Mean {
                sum: 42.0,
                count: 2.0
            }),
            Some(Partial::Max(22.0)),
        ]
    );
    touched(
        &pool,
        "a_range_reaching_now_carries_the_unmaterialised_tail",
    )
    .await;
}

/// Summed sines and cosines merge across buckets, so 350° and 10° average to north.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_circular_range_merges_across_north() {
    let station = "db-tests:range-north";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);
    let reader = TimescaleReader::new(pool.clone());

    // Relative to now: the 1-minute level keeps 7 days (see
    // `a_closed_bucket_the_aggregate_has_not_caught_up_to_is_still_returned`).
    let three_days_ago = (Utc::now() - chrono::Duration::days(3)).timestamp();
    let base = three_days_ago - three_days_ago.rem_euclid(3600);
    w.store(&[
        envelope(
            station,
            at(base),
            1,
            Reading {
                wind_dir: Some(350.0),
                ..Reading::default()
            },
        ),
        envelope(
            station,
            at(base + 60),
            2,
            Reading {
                wind_dir: Some(10.0),
                ..Reading::default()
            },
        ),
    ])
    .await
    .expect("the readings are stored");
    materialise(&pool, at(base), at(base + 120)).await;

    let range = reader
        .range(range_query(
            station,
            at(base),
            at(base + 120),
            vec![(MetricKey::WindDir, Agg::CircularMean)],
        ))
        .await
        .expect("the range is read");
    assert_eq!(range.prefix.len(), 2, "{range:?}");
    let merged = range.prefix[0].values[0]
        .zip(range.prefix[1].values[0])
        .and_then(|(a, b)| a.merge(b))
        .and_then(Partial::finish)
        .expect("two directions");
    assert!(merged.min(360.0 - merged) < 0.01, "{merged}");
    touched(&pool, "a_circular_range_merges_across_north").await;
}

/// **A closed bucket the refresh policy has not reached is still in the response.**
///
/// Every level is `materialized_only = true`, and each policy runs on a schedule -- one
/// minute at `1m` and `5m`, five at `1h`, **thirty** at `1d`. So between a bucket closing
/// and its policy running, that bucket is inside the prefix's range and absent from the
/// view. The tail used to be exactly one bucket wide starting at `floor(now)`, which put
/// that bucket in neither half: `/span/720h` dropped *yesterday* for the first half hour of
/// every UTC day, and the Go server cannot reproduce it because its views are
/// `materialized_only = false`.
///
/// This is the state constructed directly: ten minutes of readings, the aggregate refreshed
/// over the first seven only, and a query whose window covers all ten.
///
/// **No gate in the tree could fail on this before.** `ci/conformance/rust-seed/03-refresh.sql`
/// refreshes every level over `(NULL, NULL)` before the replay and every test above calls
/// `materialise` by hand, so every one of them sees a fully materialised prefix.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_closed_bucket_the_aggregate_has_not_caught_up_to_is_still_returned() {
    let station = "db-tests:refresh-lag";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);
    let reader = TimescaleReader::new(pool.clone());

    // **Relative to now, and that is load-bearing.** This was `1_768_780_800` —
    // 2026-01-19T00:00:00Z — chosen to sit away from every other test's window, and it
    // worked until the date aged out: the `1m` level carries a **7-day** retention policy
    // (`timescaledb_information.jobs`, `drop_after`), so a bucket 302 days old is dropped as
    // fast as `refresh_continuous_aggregate` materialises it. The assertion below then reads
    // the view as holding **nothing**, which is what CI failed on: `left: 0, right: 7`.
    //
    // The test is about a refresh that has not caught up, not about a date, so the window is
    // two days back, floored to a UTC day so the `1d` level's outward rounding in
    // `materialise` lands where the comments above expect. Two days is inside every
    // retention window this schema sets and far enough back that nothing is still filling.
    //
    // Every other test in this file still pins a fixed epoch. They survive because none of
    // them asserts the view's exact contents — but the same clock is under all of them, so
    // do not add one that does.
    let base = {
        let now = chrono::Utc::now().timestamp();
        let two_days_back = now - 2 * 86_400;
        two_days_back - two_days_back.rem_euclid(86_400)
    };
    let mut batch: Vec<Envelope> = Vec::new();
    for minute in 0..10i64 {
        batch.push(envelope(
            station,
            at(base + minute * 60),
            (minute + 1) as u64,
            Reading {
                out_temp: Some(10.0 + minute as f32),
                ..Reading::default()
            },
        ));
    }
    w.store(&batch).await.expect("the readings are stored");

    // The policy has reached minute 7 and no further, which is the ordinary steady state
    // for the few seconds after a bucket closes -- and for half an hour at the `1d` level.
    materialise(&pool, at(base), at(base + 7 * 60)).await;

    let query = mw_component::SpanQuery {
        station: StationKey::new(station),
        level: mw_component::BucketLevel::Minute,
        since: at(base),
        // Minute 10 is the still-filling bucket; minutes 0..=9 are closed.
        tail_start: at(base + 10 * 60),
        columns: vec![(MetricKey::OutTemp, Agg::Mean)],
        limit: 64,
    };
    let span = reader.span(query.clone()).await.expect("the query runs");

    assert_eq!(
        span.prefix.len(),
        7,
        "the view holds minutes 0..=6, which is what the policy was told to materialise"
    );
    assert_eq!(
        span.backfill.len(),
        3,
        "minutes 7, 8 and 9 are closed and not in the view, and used to be in neither half \
         of the answer: {:?}",
        span.backfill.iter().map(|b| b.bucket).collect::<Vec<_>>()
    );
    assert!(
        span.tail.is_none(),
        "no reading landed in minute 10, so the still-filling bucket is absent rather than \
         a row of zeros"
    );

    // **The response is continuous, and the backfilled buckets carry the right values** --
    // the same expression set the view uses, grouped on the same grid, so a backfilled
    // bucket is the one the policy will later materialise.
    let all: Vec<_> = span.buckets().collect();
    assert_eq!(all.len(), 10, "ten minutes in, ten buckets out");
    for (minute, bucket) in all.iter().enumerate() {
        assert_eq!(
            bucket.bucket,
            at(base + minute as i64 * 60),
            "bucket {minute} is on the grid and in order"
        );
        assert_eq!(
            bucket.values[0],
            Some(f64::from(10.0 + minute as f32)),
            "bucket {minute}'s mean"
        );
    }

    // And the cache-hit shape (**D-54**): `since == tail_start` asks for everything after a
    // prefix the caller already holds, which is the tail alone -- the prefix the handler
    // cached was complete by construction, because it only caches one that is.
    let hit = reader
        .span(mw_component::SpanQuery {
            since: at(base + 10 * 60),
            ..query
        })
        .await
        .expect("the query runs");
    assert!(hit.prefix.is_empty(), "the caller holds the prefix");
    assert!(
        hit.backfill.is_empty(),
        "a hit asks for nothing before the tail, because a cached prefix is a complete one"
    );

    touched(
        &pool,
        "a_closed_bucket_the_aggregate_has_not_caught_up_to_is_still_returned",
    )
    .await;
}

/// **The twelve `ORDER BY ... LIMIT 1`s behind `/almanac`, against a real server.**
///
/// `almanac:records` is the component W1 assumption 12 described the cache for and the plan
/// never declared, and `mw_pipeline::almanac` asserts its record table and its
/// carry-forward over a fake store. What a fake store cannot say anything about is the half
/// that is a statement: that `(metric, agg)` resolves to the column the registry declares
/// at the level asked for, that the carried direction is the bucket's finalised circular
/// mean rather than a raw column, that Go's `> 0` and `IS NOT NULL` filters select different
/// rows, and that two levels of the same column are two different records.
///
/// Three days of readings with the extremes placed by hand, and every assertion is against
/// a value this test put there.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run with `cargo xtask db-tests`"]
async fn the_almanac_extremes_are_the_argmax_of_the_history() {
    let station = "db-tests:almanac-extremes";
    let pool = prepare(&[station]).await;
    let w = writer(&pool, station);
    let reader = TimescaleReader::new(pool.clone());

    // 2026-06-01T00:00:00Z, away from every other test's window. Three whole UTC days, so
    // the day level has exactly three buckets and "which day" is an assertion.
    let base = 1_780_272_000i64;
    let day = 86_400i64;
    let mut batch: Vec<Envelope> = Vec::new();
    let mut seq = 0u64;
    let push = |batch: &mut Vec<Envelope>, seq: &mut u64, offset: i64, reading: Reading| {
        *seq += 1;
        batch.push(envelope(station, at(base + offset), *seq, reading));
    };

    // Day 0: the wind record and the solar record. The barometer reads **zero** here, which
    // is the dead-sensor row Go's `> 0` filter exists to skip -- and the lowest number in
    // the column, so a filter that did not skip it would pick this day.
    for minute in 0..5i64 {
        push(
            &mut batch,
            &mut seq,
            minute * 60,
            Reading {
                out_temp: Some(50.0 + minute as f32),
                out_humidity: Some(40.0),
                barometer: Some(0.0),
                wind_speed: Some(40.0 + minute as f32),
                // Due north, so the day's circular mean is an assertion with no rounding
                // to argue about.
                wind_dir: Some(0.0),
                rain_incremental: Some(0.01),
                solar_watts: Some(100.0 * (minute as f32 + 1.0)),
                ..Reading::default()
            },
        );
    }

    // Day 1: the high temperature, and the heaviest **hour** of rain -- all of it inside
    // one hour, so the hourly record is this hour and the daily record is a different day.
    for minute in 0..5i64 {
        push(
            &mut batch,
            &mut seq,
            day + minute * 60,
            Reading {
                out_temp: Some(90.0 + minute as f32),
                out_humidity: Some(30.0),
                barometer: Some(29.80),
                wind_speed: Some(10.0),
                wind_dir: Some(180.0),
                rain_incremental: Some(0.10),
                solar_watts: Some(50.0),
                ..Reading::default()
            },
        );
    }

    // Day 2: the low temperature, the low humidity, the lowest POSITIVE barometer, and the
    // heaviest **day** of rain -- spread over three hours, so no single hour of it beats
    // day 1's.
    for hour in 0..3i64 {
        for minute in 0..5i64 {
            push(
                &mut batch,
                &mut seq,
                2 * day + hour * 3600 + minute * 60,
                Reading {
                    out_temp: Some(5.0 + minute as f32),
                    out_humidity: Some(6.0 + minute as f32),
                    barometer: Some(29.10),
                    wind_speed: Some(5.0),
                    wind_dir: Some(270.0),
                    rain_incremental: Some(0.08),
                    solar_watts: Some(25.0),
                    ..Reading::default()
                },
            );
        }
    }
    w.store(&batch).await.expect("the readings are stored");
    materialise(&pool, at(base), at(base + 3 * day)).await;

    let extreme = |level, column, direction, positive_only, carry| {
        reader.extreme(mw_component::ExtremeQuery {
            station: StationKey::new(station),
            level,
            column,
            direction,
            positive_only,
            carry,
        })
    };
    let day_level = mw_component::BucketLevel::Day;

    // `high_temp`: day 1, and the day's own maximum rather than the last reading in it.
    let high_temp = extreme(
        day_level,
        (MetricKey::OutTemp, Agg::Max),
        mw_component::Extremum::Greatest,
        false,
        None,
    )
    .await
    .expect("the query runs")
    .expect("three days of temperatures");
    assert_eq!(high_temp.bucket, at(base + day));
    assert_eq!(high_temp.value, 94.0);
    assert_eq!(
        high_temp.carried, None,
        "no carry was asked for, so there is no `wind_dir` to serve"
    );

    // `low_temp`: the same column at the other end, which is a different column at the
    // level -- `outtemp_min`, not `outtemp_max` ordered the other way.
    let low_temp = extreme(
        day_level,
        (MetricKey::OutTemp, Agg::Min),
        mw_component::Extremum::Least,
        false,
        None,
    )
    .await
    .expect("the query runs")
    .expect("three days of temperatures");
    assert_eq!(low_temp.bucket, at(base + 2 * day));
    assert_eq!(low_temp.value, 5.0);

    // `high_wind_speed`, with the direction carried from the same bucket. **The carried
    // value is the day's finalised circular mean**, which is what Go serves beside the
    // gust -- not the direction at the instant of it.
    let wind = extreme(
        day_level,
        (MetricKey::WindSpeed, Agg::Max),
        mw_component::Extremum::Greatest,
        false,
        Some((MetricKey::WindDir, Agg::CircularMean)),
    )
    .await
    .expect("the query runs")
    .expect("three days of wind");
    assert_eq!(wind.bucket, at(base));
    assert_eq!(wind.value, 44.0);
    let carried = wind
        .carried
        .expect("a direction was asked for and reported");
    assert!(
        carried.abs() < 1e-6 || (carried - 360.0).abs() < 1e-6,
        "every reading in that day was due north, so the vector mean is 0 (or 360): \
         {carried}"
    );

    // **Go's two filters select different rows, and this is the pair that proves it.** Day
    // 0's barometer is zero, which is the lowest number in the column and a dead sensor.
    let low_barometer = extreme(
        day_level,
        (MetricKey::Barometer, Agg::Min),
        mw_component::Extremum::Least,
        true,
        None,
    )
    .await
    .expect("the query runs")
    .expect("two days of positive barometers");
    assert_eq!(
        low_barometer.bucket,
        at(base + 2 * day),
        "`> 0` skips the dead sensor, which is why `low_barometer` is `> 0` in Go and \
         `low_temp` is not"
    );
    // A tolerance here and an exact comparison on the temperatures above, for a reason
    // rather than out of caution: `barometer_min` is a `real` column, 29.10 is not exactly
    // representable in 24 bits of mantissa, and the cast to `float8` in the statement
    // widens the stored `29.100000381469727` rather than recovering the literal. The
    // temperatures, humidities and wind speeds in this test are whole numbers, which are.
    assert!(
        (low_barometer.value - 29.10).abs() < 1e-5,
        "{}",
        low_barometer.value
    );
    let including_zero = extreme(
        day_level,
        (MetricKey::Barometer, Agg::Min),
        mw_component::Extremum::Least,
        false,
        None,
    )
    .await
    .expect("the query runs")
    .expect("three days of barometers");
    assert_eq!(
        (including_zero.bucket, including_zero.value),
        (at(base), 0.0),
        "without the filter the dead sensor wins, so the flag is load-bearing rather than \
         decorative"
    );

    // `low_humidity`, the other `> 0` record.
    let low_humidity = extreme(
        day_level,
        (MetricKey::OutHumidity, Agg::Min),
        mw_component::Extremum::Least,
        true,
        None,
    )
    .await
    .expect("the query runs")
    .expect("three days of humidity");
    assert_eq!(
        (low_humidity.bucket, low_humidity.value),
        (at(base + 2 * day), 6.0)
    );

    // **`max_rain_hour` and `max_rain_day` are the same column at two levels**, and nothing
    // but the level distinguishes them. Day 1 put 0.5" into one hour; day 2 put 1.2" into
    // three, so the two records name different days.
    let rain_hour = extreme(
        mw_component::BucketLevel::Hour,
        (MetricKey::RainIncremental, Agg::Sum),
        mw_component::Extremum::Greatest,
        false,
        None,
    )
    .await
    .expect("the query runs")
    .expect("three days of rain");
    assert_eq!(rain_hour.bucket, at(base + day));
    assert!(
        (rain_hour.value - 0.5).abs() < 1e-6,
        "five readings of 0.10 inches in one hour: {}",
        rain_hour.value
    );
    let rain_day = extreme(
        day_level,
        (MetricKey::RainIncremental, Agg::Sum),
        mw_component::Extremum::Greatest,
        false,
        None,
    )
    .await
    .expect("the query runs")
    .expect("three days of rain");
    assert_eq!(rain_day.bucket, at(base + 2 * day));
    assert!(
        (rain_day.value - 1.2).abs() < 1e-6,
        "fifteen readings of 0.08 inches over one day: {}",
        rain_day.value
    );

    // **A metric the station never reported is `None`, not zero.** `high_pm25` and
    // `high_co2` are absent keys on a station with no air-quality sensor, which is what
    // makes `/almanac` eight keys for one station and fourteen for another.
    for column in [(MetricKey::Pm25, Agg::Max), (MetricKey::Co2, Agg::Max)] {
        assert_eq!(
            extreme(
                day_level,
                column,
                mw_component::Extremum::Greatest,
                true,
                None
            )
            .await
            .expect("the query runs"),
            None,
            "{column:?} was never reported"
        );
    }

    // `high_solar`: the day level names the peak day and the raw lookup inside it finds the
    // **reading**, which is the instant the contract serves. Day 0's peak is the fifth
    // reading, four minutes in.
    let solar_day = extreme(
        day_level,
        (MetricKey::SolarWatts, Agg::Max),
        mw_component::Extremum::Greatest,
        true,
        None,
    )
    .await
    .expect("the query runs")
    .expect("three days of sun");
    assert_eq!(solar_day.bucket, at(base));
    let peak = reader
        .raw_extreme(mw_component::RawExtremeQuery {
            station: StationKey::new(station),
            metric: MetricKey::SolarWatts,
            since: solar_day.bucket,
            until: solar_day.bucket + chrono::Duration::days(1),
            direction: mw_component::Extremum::Greatest,
            positive_only: true,
        })
        .await
        .expect("the query runs")
        .expect("that day has readings in it");
    assert_eq!(
        (peak.time, peak.value),
        (at(base + 4 * 60), 500.0),
        "a reading's own instant, not the bucket's midnight"
    );
    assert_eq!(
        peak.value, solar_day.value,
        "the day's maximum and the peak reading inside it are the same number, which is \
         what makes the two-step bounded rather than approximate"
    );

    // And the window is honoured rather than ignored: day 2's peak is 25 W/m², not 500.
    let elsewhere = reader
        .raw_extreme(mw_component::RawExtremeQuery {
            station: StationKey::new(station),
            metric: MetricKey::SolarWatts,
            since: at(base + 2 * day),
            until: at(base + 3 * day),
            direction: mw_component::Extremum::Greatest,
            positive_only: true,
        })
        .await
        .expect("the query runs")
        .expect("that day has readings in it");
    assert_eq!(elsewhere.value, 25.0);

    touched(&pool, "the_almanac_extremes_are_the_argmax_of_the_history").await;
}

/// **Every record name `almanac:records` can write satisfies `almanac_cache`'s `CHECK`, and
/// a replace is a replace.**
///
/// The `CHECK (record IN (...))` is the contract: "a typo here would silently drop a field
/// from a response rather than fail" is the column's own comment, and the only place that
/// claim can be tested is against a server that has the constraint. So this writes all
/// seventeen permitted names -- which is a superset of the twelve the component produces --
/// and reads them back through the handle `/almanac` reads through.
///
/// It also pins the three behaviours `mw_component::AlmanacCache::replace_almanac`
/// documents and a fake cannot establish: a record that is no longer the extreme
/// disappears, the write is one transaction, and an empty slice changes nothing.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run with `cargo xtask db-tests`"]
async fn the_almanac_cache_replaces_rows_and_accepts_every_permitted_record_name() {
    let station = "db-tests:almanac-cache";
    let pool = prepare(&[station]).await;
    // `almanac_cache` has a foreign key to `stations`, so the projection row has to exist
    // before anything can be written for it. One reading is the cheapest way to create it,
    // and it is `writer:timescale` that creates it in production too (**D-56**).
    writer(&pool, station)
        .store(&[envelope(
            station,
            at(1_780_272_000),
            1,
            Reading {
                out_temp: Some(70.0),
                ..Reading::default()
            },
        )])
        .await
        .expect("the reading is stored, which creates the projection row");

    let cache = Arc::new(mw_store::frozen::FrozenReads::new(pool.clone()));
    let handle: Arc<dyn mw_component::AlmanacCache> = cache;
    let reader = TimescaleReader::new(pool.clone());
    let key = StationKey::new(station);

    // All seventeen the `CHECK` permits, including the three snow records and the two AQI
    // ones that nothing writes today: the constraint is what this is about, and a name the
    // component may one day produce has to be a name the column accepts.
    let permitted = [
        "high_temp",
        "low_temp",
        "high_wind_speed",
        "max_rain_hour",
        "max_rain_day",
        "low_barometer",
        "low_humidity",
        "deepest_snow",
        "max_snow_hour",
        "max_snow_day",
        "high_solar",
        "high_pm25",
        "high_pm10_in",
        "high_co2",
        "high_tvoc",
        "high_aqi_pm25",
        "high_aqi_pm10",
    ];
    let records: Vec<mw_component::AlmanacRecord> = permitted
        .iter()
        .enumerate()
        .map(|(i, name)| mw_component::AlmanacRecord {
            record: (*name).to_string(),
            value: i as f32,
            observed_at: at(1_780_272_000 + i as i64 * 60),
            // A direction on one record only, so "an absent direction is a NULL and not a
            // zero" is an assertion rather than an accident of every row having one.
            wind_dir: if *name == "high_wind_speed" {
                Some(184.5)
            } else {
                None
            },
        })
        .collect();
    let written = handle
        .replace_almanac(&key, &records)
        .await
        .expect("every name satisfies the CHECK");
    assert_eq!(written, permitted.len() as u64);

    let read = reader
        .almanac(mw_component::AlmanacQuery {
            station: key.clone(),
        })
        .await
        .expect("the read runs");
    assert_eq!(read.len(), permitted.len());
    let wind = read
        .iter()
        .find(|r| r.record == "high_wind_speed")
        .expect("written");
    assert_eq!(wind.wind_dir, Some(184.5));
    assert!(
        read.iter()
            .filter(|r| r.record != "high_wind_speed")
            .all(|r| r.wind_dir.is_none()),
        "an absent direction is a NULL, which the handler renders as an absent key rather \
         than a zero"
    );

    // **A replace is a replace.** A record that is no longer the extreme has to disappear,
    // which is why this is a delete-and-insert rather than an upsert: an upsert-only writer
    // would make the cache a high-water mark that no correction can lower.
    let fewer = vec![mw_component::AlmanacRecord {
        record: "high_temp".to_string(),
        value: 101.0,
        observed_at: at(1_780_272_000),
        wind_dir: None,
    }];
    handle
        .replace_almanac(&key, &fewer)
        .await
        .expect("the write runs");
    let read = reader
        .almanac(mw_component::AlmanacQuery {
            station: key.clone(),
        })
        .await
        .expect("the read runs");
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].record, "high_temp");
    assert_eq!(read[0].value, 101.0);

    // **An empty slice changes nothing**, which is the one deliberate departure from Go's
    // function: its `DELETE` is unconditional, so a refresh that computed nothing emptied
    // the cache and `/almanac` served `{}` -- the state this capability exists to prevent.
    let unchanged = handle
        .replace_almanac(&key, &[])
        .await
        .expect("the no-op runs");
    assert_eq!(unchanged, 0);
    let read = reader
        .almanac(mw_component::AlmanacQuery { station: key })
        .await
        .expect("the read runs");
    assert_eq!(read.len(), 1, "the standing record survives an empty write");

    touched(
        &pool,
        "the_almanac_cache_replaces_rows_and_accepts_every_permitted_record_name",
    )
    .await;
}

// ---------------------------------------------------------------------------------------
// The check that would have caught the station-key splits (GRA-795, GRA-806)
// ---------------------------------------------------------------------------------------

/// **`mw_store::coverage::recorded`'s query against a real `stations` projection.**
///
/// The comparison [`mw_store::coverage::problems`] makes is a pure function with its own
/// table of cases, for the reason every pure function in this tree has one. What a unit
/// test over hand-built structs cannot say anything about is the half this asserts: that
/// `station_id`, `first_seen` and `last_seen` are the columns the row is read back under,
/// that they decode as `String` and two `Option<DateTime<Utc>>`, and that the projection
/// the **writer** maintains is populated by the time a reading is visible in
/// `observations` — which is the assumption that lets the check read one row per station
/// instead of `SELECT DISTINCT station_id` over the whole hypertable.
///
/// A typo in any of those three names is a check that returns an error on every database,
/// including a correct one, and `db:postgres` deliberately swallows that error so a
/// diagnostic cannot stop a daemon. So it would be silent, permanently, and the defect it
/// exists to catch would go back to being invisible. That is what this test is for.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_station_configured_away_from_its_own_history_is_reported_against_a_real_projection() {
    // Two keys: one the readings are under, one the configuration names. The 2026-11-16
    // defect in miniature -- both are legal keys, both would work, and nothing but this
    // relates them.
    let history = "db-tests:coverage-history";
    let live = "db-tests:coverage-live";
    let pool = prepare(&[history, live]).await;

    let ended = at(1_767_571_200);
    let began = at(1_767_574_800); // an hour later: the handover
    writer(&pool, history)
        .store(&[envelope(
            history,
            ended,
            1,
            Reading {
                out_temp: Some(44.0),
                ..Reading::default()
            },
        )])
        .await
        .expect("stores");

    // `stations` is shared by every test in this file -- isolation here is by station key
    // (see this file's header) -- so each comparison is fed this test's own two keys and
    // not whatever else the run has left behind.
    async fn mine(pool: &PgPool, a: &str, b: &str) -> Vec<mw_store::Recorded> {
        let mut conn = pool.acquire().await.expect("a connection");
        mw_store::coverage::recorded(&mut conn)
            .await
            .expect("the projection reads back")
            .into_iter()
            .filter(|r| r.station == a || r.station == b)
            .collect()
    }

    let configured = |key: &str| {
        vec![mw_store::Configured {
            station: StationKey::new(key),
            name: "Air Quality".to_owned(),
            collecting: true,
        }]
    };

    // --- Before the misconfigured station has written anything.
    let recorded = mine(&pool, history, live).await;
    assert_eq!(
        recorded.len(),
        1,
        "one reading under `{history}` and none under `{live}`, but the projection says \
         {recorded:?}"
    );
    assert_eq!(recorded[0].station, history);
    // The instants are the half that would be wrong-but-passing if the column names were
    // swapped or defaulted -- `SELECT station_id, now(), NULL` parses and says nothing.
    assert_eq!(
        recorded[0].first_seen, ended,
        "`first_seen` decodes as the instant the writer stored"
    );
    assert_eq!(recorded[0].last_seen, Some(ended));

    let rendered: Vec<String> = mw_store::coverage::problems(&configured(live), &recorded)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(rendered.len(), 2, "both directions, in {rendered:?}");
    assert!(
        rendered[0].contains(live) && rendered[0].contains(history),
        "the configured station names the key its history is actually under: {}",
        rendered[0]
    );
    assert!(
        rendered[1].contains(history),
        "the orphaned history is reported in its own right: {}",
        rendered[1]
    );

    // --- And after it has. **The state the deployment was actually in** on the day
    // somebody went looking: the station is writing, so it has a projection row and the
    // no-history arm is silent. What is left is the handover in the instants, and those
    // come out of the real projection here rather than out of a hand-built struct.
    writer(&pool, live)
        .store(&[envelope(
            live,
            began,
            1,
            Reading {
                out_temp: Some(45.0),
                ..Reading::default()
            },
        )])
        .await
        .expect("stores");

    let recorded = mine(&pool, history, live).await;
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    let problems = mw_store::coverage::problems(&configured(live), &recorded);
    assert!(
        !problems
            .iter()
            .any(|p| matches!(p, mw_store::CoverageProblem::NoHistory { .. })),
        "the station has readings now: {problems:?}"
    );
    let split = problems
        .iter()
        .find(|p| matches!(p, mw_store::CoverageProblem::Split { .. }))
        .unwrap_or_else(|| panic!("the split is still visible: {problems:?}"))
        .to_string();
    assert!(split.contains(live) && split.contains(history), "{split}");

    // And the fixed configuration -- both keys carried by configured stations -- is
    // silent. Without this half the test would pass against a check that reported
    // everything.
    let both = vec![
        mw_store::Configured {
            station: StationKey::new(history),
            name: "Air Quality".to_owned(),
            collecting: true,
        },
        mw_store::Configured {
            station: StationKey::new(live),
            name: "Air Quality (new key)".to_owned(),
            collecting: true,
        },
    ];
    assert_eq!(
        mw_store::coverage::problems(&both, &recorded),
        Vec::new(),
        "two stations, each keyed onto its own history, have nothing to report"
    );

    touched(
        &pool,
        "a_station_configured_away_from_its_own_history_is_reported_against_a_real_projection",
    )
    .await;
}

/// docs/database-provisioning.md §3.3, "Empty database": every migration applies.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn the_weather_migrator_sets_up_an_empty_database() {
    let name = "mw_schema_empty";
    let pool = scratch(name).await;
    assert_eq!(state(&pool).await, SchemaState::Empty);

    let applied = schema::migrate(&pool)
        .await
        .expect("an empty database migrates");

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
    schema::migrate(&pool)
        .await
        .expect("an empty database migrates");
    let before: Vec<(i64, DateTime<Utc>)> =
        sqlx::query_as("SELECT version, installed_on FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&pool)
            .await
            .expect("_sqlx_migrations is readable");

    let applied = schema::migrate(&pool)
        .await
        .expect("a current database is accepted");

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
    older_build
        .run(&pool)
        .await
        .expect("the older build's migrations apply");
    assert_eq!(state(&pool).await, SchemaState::Pending(vec![last.version]));

    let applied = schema::migrate(&pool)
        .await
        .expect("a database behind migrates");

    assert_eq!(applied, vec![last.version]);
    assert_eq!(state(&pool).await, SchemaState::Current);
    touched(
        &pool,
        "a_weather_database_one_migration_behind_applies_only_that_one",
    )
    .await;
    drop_scratch(pool, name).await;
}

/// §3.3, "Has a migration this binary lacks": refused, and the database is left alone.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_weather_database_migrated_by_a_newer_build_is_refused() {
    let name = "mw_schema_newer";
    let pool = scratch(name).await;
    schema::migrate(&pool)
        .await
        .expect("an empty database migrates");
    sqlx::query(
        "INSERT INTO _sqlx_migrations \
             (version, description, success, checksum, execution_time) \
         VALUES (99991231000000, 'from a newer build', true, '\\x00', 0)",
    )
    .execute(&pool)
    .await
    .expect("a ledger row can be added");

    let e = schema::migrate(&pool)
        .await
        .expect_err("a newer database is refused");

    assert!(
        matches!(
            e,
            SchemaError::Newer {
                version: 99_991_231_000_000
            }
        ),
        "{e:?}"
    );
    assert!(e.to_string().contains("newer ModernWeather"), "{e}");
    touched(
        &pool,
        "a_weather_database_migrated_by_a_newer_build_is_refused",
    )
    .await;
    drop_scratch(pool, name).await;
}

/// §3.3, "An applied migration's checksum differs": refused, naming the file.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_changed_weather_migration_is_refused_by_its_file_name() {
    let name = "mw_schema_changed";
    let pool = scratch(name).await;
    schema::migrate(&pool)
        .await
        .expect("an empty database migrates");
    let first = schema::WEATHER_MIGRATOR
        .iter()
        .next()
        .expect("a migration")
        .version;
    sqlx::query("UPDATE _sqlx_migrations SET checksum = '\\x00' WHERE version = $1")
        .bind(first)
        .execute(&pool)
        .await
        .expect("a ledger row can be changed");

    let e = schema::migrate(&pool)
        .await
        .expect_err("a changed migration is refused");

    assert!(
        matches!(&e, SchemaError::Modified { file } if file == "20261028165610_initial_schema.sql"),
        "{e:?}"
    );
    touched(
        &pool,
        "a_changed_weather_migration_is_refused_by_its_file_name",
    )
    .await;
    drop_scratch(pool, name).await;
}

/// A ledger row recorded as failed is refused rather than read as applied.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn a_weather_migration_recorded_as_failed_is_refused() {
    let name = "mw_schema_dirty";
    let pool = scratch(name).await;
    schema::migrate(&pool)
        .await
        .expect("an empty database migrates");
    let first = schema::WEATHER_MIGRATOR
        .iter()
        .next()
        .expect("a migration")
        .version;
    sqlx::query("UPDATE _sqlx_migrations SET success = false WHERE version = $1")
        .bind(first)
        .execute(&pool)
        .await
        .expect("a ledger row can be changed");

    let e = schema::migrate(&pool)
        .await
        .expect_err("a failed migration is refused");

    assert!(
        matches!(&e, SchemaError::Dirty { file } if file == "20261028165610_initial_schema.sql"),
        "{e:?}"
    );
    touched(&pool, "a_weather_migration_recorded_as_failed_is_refused").await;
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

    let e = schema::migrate(&pool)
        .await
        .expect_err("an unmanaged database is refused");

    assert!(matches!(e, SchemaError::Unmanaged), "{e:?}");
    let ledger: bool =
        sqlx::query_scalar("SELECT to_regclass('public._sqlx_migrations') IS NOT NULL")
            .fetch_one(&pool)
            .await
            .expect("the catalogue is readable");
    assert!(!ledger, "the refusal must not create a migration record");
    touched(
        &pool,
        "a_database_with_tables_but_no_migration_record_is_refused",
    )
    .await;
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
    touched(
        &a,
        "two_daemons_migrating_one_database_at_once_both_succeed",
    )
    .await;
    b.close().await;
    drop_scratch(a, name).await;
}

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
    touched(
        &app,
        "provisioning_sets_up_a_database_its_own_login_can_migrate",
    )
    .await;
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
    schema::migrate(&app)
        .await
        .expect("the first run's login migrates");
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
        sqlx::PgConnection::connect(old.expose_secret())
            .await
            .is_err(),
        "the old password must stop working"
    );
    let app = pool_for(&new).await;
    assert_eq!(state(&app).await, SchemaState::Current);
    touched(
        &app,
        "provisioning_again_changes_the_password_and_keeps_the_schema",
    )
    .await;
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
    touched(
        &shared,
        "an_empty_database_owned_by_another_login_is_handed_over",
    )
    .await;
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

    assert_eq!(
        result.err(),
        Some(Stopped(Step::CreateDatabase)),
        "{reports:#?}"
    );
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
    touched(
        &shared,
        "a_non_empty_database_owned_by_another_login_is_refused",
    )
    .await;
    forget(name).await;
}

/// §4.3 step 3: a template is never taken over, however empty it is; its owner and its
/// extensions would pass to every database created from it.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn an_empty_template_database_is_refused() {
    let name = "mw_prov_template";
    let admin_pool = connect_to("postgres").await;
    let untemplate = format!("ALTER DATABASE \"{name}\" IS_TEMPLATE false");
    let _ = sqlx::query(&untemplate).execute(&admin_pool).await;
    forget(name).await;
    sqlx::query(&format!("CREATE DATABASE \"{name}\" IS_TEMPLATE true"))
        .execute(&admin_pool)
        .await
        .expect("the test login can create and drop scratch databases");

    let (result, reports) = provision_into(&target(name)).await;

    assert_eq!(
        result.err(),
        Some(Stopped(Step::CreateDatabase)),
        "{reports:#?}"
    );
    let owner: String = sqlx::query_scalar(
        "SELECT pg_get_userbyid(datdba)::text FROM pg_database WHERE datname = $1",
    )
    .bind(name)
    .fetch_one(&admin_pool)
    .await
    .expect("pg_database is readable");
    assert_eq!(owner, admin().get_username());
    sqlx::query(&untemplate)
        .execute(&admin_pool)
        .await
        .expect("the template flag can be cleared");
    admin_pool.close().await;
    let shared = prepare(&[]).await;
    touched(&shared, "an_empty_template_database_is_refused").await;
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

    assert_eq!(
        result.err(),
        Some(Stopped(Step::CreateLogin)),
        "{reports:#?}"
    );
    let no_password: bool =
        sqlx::query_scalar("SELECT rolpassword IS NULL FROM pg_authid WHERE rolname = $1")
            .bind(name)
            .fetch_one(&admin_pool)
            .await
            .expect("pg_authid is readable by a superuser");
    assert!(no_password, "the superuser's password must be untouched");
    let databases: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_database WHERE datname = $1")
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

    assert!(
        checks.iter().all(|c| c.status != Status::Fail),
        "{checks:#?}"
    );
    assert_eq!(status(&checks, db_check::OWNER), Status::Pass);
    assert_eq!(status(&checks, db_check::LOADED), Status::Pass);
    assert_eq!(status(&checks, db_check::TABLES), Status::Pass);
    touched(
        &app,
        "db_check_passes_a_set_up_database_and_fails_one_with_unmanaged_tables",
    )
    .await;
    app.close().await;
    forget(name).await;

    let unmanaged = "mw_check_unmanaged";
    let pool = scratch(unmanaged).await;
    sqlx::query("CREATE TABLE observations (time timestamptz NOT NULL)")
        .execute(&pool)
        .await
        .expect("a hand-made table can be created");
    let checks = db_check::run(&admin().database(unmanaged)).await;
    assert_eq!(
        status(&checks, db_check::TABLES),
        Status::Fail,
        "{checks:#?}"
    );
    drop_scratch(pool, unmanaged).await;
}

/// **A gauge's totals asked for before its first reading are skipped, not refused.**
///
/// `snow_totals_cache` references `stations`, whose row the first stored reading creates.
/// A gauge just added is asked for its season total (the operator's adjustment alone) as
/// soon as `snow:depth` starts, which can be before that reading lands; the write used to
/// fail the foreign key and fault the component.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn snow_totals_for_a_station_with_no_reading_yet_are_skipped() {
    use mw_component::{SnowCache, SnowPatch};

    let station = "db-tests:new-gauge";
    let pool = prepare(&[station]).await;
    let cache = mw_store::FrozenReads::new(pool.clone());
    let key = StationKey::new(station);
    let patch = SnowPatch {
        season: Some(6.0),
        ..SnowPatch::default()
    };

    cache
        .store_totals(&key, patch)
        .await
        .expect("no stations row yet is not an error");
    let cached: i64 =
        sqlx::query_scalar("SELECT count(*) FROM snow_totals_cache WHERE station_id = $1")
            .bind(station)
            .fetch_one(&pool)
            .await
            .expect("counted");
    assert_eq!(cached, 0, "nothing to attach the row to yet");

    writer(&pool, station)
        .store(&[envelope(
            station,
            at(1_767_657_600),
            1,
            Reading {
                snow_distance: Some(1700.0),
                ..Reading::default()
            },
        )])
        .await
        .expect("the first reading is stored");
    cache
        .store_totals(&key, patch)
        .await
        .expect("written once the station row exists");
    let season: f32 =
        sqlx::query_scalar("SELECT snowseason FROM snow_totals_cache WHERE station_id = $1")
            .bind(station)
            .fetch_one(&pool)
            .await
            .expect("the row exists now");
    assert!((season - 6.0).abs() < f32::EPSILON);
    touched(
        &pool,
        "snow_totals_for_a_station_with_no_reading_yet_are_skipped",
    )
    .await;
}

/// **Replacing the increments after an instant keeps that instant's own and what came
/// before it, and stores the walk's checkpoint in the same transaction.** A fake cannot
/// establish the foreign key, the `>` on the delete, that a gauge never derived answers
/// `None`, or that a walk with no depth yet round-trips as NULLs rather than zeros.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn snow_increments_are_replaced_after_an_instant_and_the_checkpoint_is_stored() {
    use mw_component::{SnowCache, SnowIncrement, WalkCheckpoint};

    let station_id = "db-tests:snow-increments";
    let pool = prepare(&[station_id]).await;
    with_station(&pool, station_id).await;
    let cache = mw_store::FrozenReads::new(pool.clone());
    let station = StationKey::new(station_id);

    let t = |h: i64| at(1_796_000_000 + h * 3600);
    assert_eq!(cache.walk_checkpoint(&station).await.unwrap(), None);
    let rows = [
        SnowIncrement {
            at: t(0),
            amount_mm: 50.0,
        },
        SnowIncrement {
            at: t(3),
            amount_mm: 10.0,
        },
        SnowIncrement {
            at: t(5),
            amount_mm: 20.0,
        },
    ];
    // A walk that has seen no depth yet: both levels absent, not zero.
    let unstarted = WalkCheckpoint {
        at: t(-1),
        baseline_mm: None,
        previous_mm: None,
        counting: false,
    };
    cache
        .replace_increments(&station, t(-1), &rows, unstarted)
        .await
        .unwrap();
    assert_eq!(
        cache.walk_checkpoint(&station).await.unwrap(),
        Some(unstarted)
    );
    // Replacing after t(3) keeps t(0) and t(3) itself, drops t(5), and moves the
    // checkpoint with the walk's state.
    let later = [SnowIncrement {
        at: t(7),
        amount_mm: 5.0,
    }];
    let resumed = WalkCheckpoint {
        at: t(3),
        baseline_mm: Some(60.25),
        previous_mm: Some(61.5),
        counting: true,
    };
    cache
        .replace_increments(&station, t(3), &later, resumed)
        .await
        .unwrap();
    let got = cache.increments_since(&station, t(0)).await.unwrap();
    assert_eq!(got, vec![rows[0], rows[1], later[0]]);
    assert_eq!(
        cache.increments_since(&station, t(4)).await.unwrap(),
        vec![later[0]]
    );
    assert_eq!(
        cache.walk_checkpoint(&station).await.unwrap(),
        Some(resumed)
    );
    touched(
        &pool,
        "snow_increments_are_replaced_after_an_instant_and_the_checkpoint_is_stored",
    )
    .await;
}

/// **The estimates are read back as a mean per bucket of the width asked for**, on the
/// same grid as the aggregate levels, and a replace is bounded below. A fake cannot
/// establish `time_bucket`'s grid, the interval binding, or the `real` the mean is cast to.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn snow_estimates_are_read_back_as_a_mean_per_bucket() {
    use mw_component::{DepthEstimate, SnowCache};

    let station_id = "db-tests:snow-estimates";
    let pool = prepare(&[station_id]).await;
    with_station(&pool, station_id).await;
    let cache = mw_store::FrozenReads::new(pool.clone());
    let station = StationKey::new(station_id);

    // On an hour boundary: 1_796_000_400 is a multiple of 3600.
    let start = 1_796_000_400;
    let five = |n: i64| at(start + n * 300);
    let hour = std::time::Duration::from_secs(3600);
    assert_eq!(
        cache
            .estimate_series(&station, five(0), five(24), hour)
            .await
            .unwrap(),
        Vec::new(),
        "a gauge with no estimates"
    );
    // Twelve 5-minute estimates of 1.0, then twelve of 3.0.
    let rows: Vec<DepthEstimate> = (0..24)
        .map(|n| DepthEstimate {
            bucket: five(n),
            depth_in: if n < 12 { 1.0 } else { 3.0 },
        })
        .collect();
    cache
        .replace_estimates(&station, five(0), None, &rows)
        .await
        .unwrap();
    let hourly = cache
        .estimate_series(&station, five(0), five(24), hour)
        .await
        .unwrap();
    assert_eq!(
        hourly,
        vec![
            DepthEstimate {
                bucket: five(0),
                depth_in: 1.0
            },
            DepthEstimate {
                bucket: five(12),
                depth_in: 3.0
            },
        ]
    );
    // The upper bound is exclusive, and at their own width the rows come back as written.
    let own = cache
        .estimate_series(
            &station,
            five(10),
            five(13),
            std::time::Duration::from_secs(300),
        )
        .await
        .unwrap();
    assert_eq!(own, rows[10..13].to_vec());

    // Replacing from the second hour keeps the first.
    let later = [DepthEstimate {
        bucket: five(12),
        depth_in: 5.0,
    }];
    cache
        .replace_estimates(&station, five(12), None, &later)
        .await
        .unwrap();
    let hourly = cache
        .estimate_series(&station, five(0), five(24), hour)
        .await
        .unwrap();
    let depths: Vec<f32> = hourly.iter().map(|e| e.depth_in).collect();
    assert_eq!(depths, vec![1.0, 5.0]);
    touched(&pool, "snow_estimates_are_read_back_as_a_mean_per_bucket").await;
}

/// One alert for the alert-reader tests. `data` carries a realistic type code; the store
/// does not read it.
fn alert(
    id: &str,
    begins: Option<DateTime<Utc>>,
    expires: Option<DateTime<Utc>>,
) -> mw_component::Alert {
    mw_component::Alert {
        alert_id: id.into(),
        issued_at: None,
        begins_at: begins,
        expires_at: expires,
        name: id.to_uppercase(),
        color: String::new(),
        body: String::new(),
        body_full: String::new(),
        data: format!(r#"{{"id":"{id}","details":{{"type":"WS.W"}}}}"#),
    }
}

/// The projection row `alerts` and `alert_fetches` reference, created the way production
/// creates it: by the first stored reading.
async fn with_station(pool: &PgPool, station: &str) {
    writer(pool, station)
        .store(&[envelope(
            station,
            Utc::now(),
            1,
            Reading {
                out_temp: Some(50.0),
                ..Reading::default()
            },
        )])
        .await
        .expect("the reading is stored, which creates the projection row");
}

async fn current_ids(
    store: &mw_store::FrozenReads,
    key: &StationKey,
    now: DateTime<Utc>,
) -> Vec<String> {
    use mw_component::AlertReader;
    store
        .current_alerts(key, now)
        .await
        .expect("the current alerts are read")
        .into_iter()
        .map(|a| a.alert_id)
        .collect()
}

/// An alert the upstream stopped listing is hidden at once: a cancellation.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn alerts_absent_from_the_latest_fetch_are_hidden() {
    use mw_component::AlertStore;
    let station = "db-tests:alerts-dropped";
    let pool = prepare(&[station]).await;
    with_station(&pool, station).await;
    let store = mw_store::FrozenReads::new(pool.clone());
    let key = StationKey::new(station);
    let later = Utc::now() + chrono::TimeDelta::hours(6);

    store
        .store_alerts(
            &key,
            &[alert("a", None, Some(later)), alert("b", None, Some(later))],
        )
        .await
        .expect("the first fetch is stored");
    store
        .store_alerts(&key, &[alert("b", None, Some(later))])
        .await
        .expect("the second fetch is stored");

    assert_eq!(current_ids(&store, &key, Utc::now()).await, vec!["b"]);
    touched(&pool, "alerts_absent_from_the_latest_fetch_are_hidden").await;
}

/// An empty fetch is how the last cancellation arrives.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn an_empty_fetch_hides_every_alert() {
    use mw_component::AlertStore;
    let station = "db-tests:alerts-emptied";
    let pool = prepare(&[station]).await;
    with_station(&pool, station).await;
    let store = mw_store::FrozenReads::new(pool.clone());
    let key = StationKey::new(station);
    let later = Utc::now() + chrono::TimeDelta::hours(6);

    store
        .store_alerts(
            &key,
            &[alert("a", None, Some(later)), alert("b", None, Some(later))],
        )
        .await
        .expect("the first fetch is stored");
    let written = store
        .store_alerts(&key, &[])
        .await
        .expect("an empty fetch is a success");

    assert_eq!(written, 0);
    assert!(current_ids(&store, &key, Utc::now()).await.is_empty());
    touched(&pool, "an_empty_fetch_hides_every_alert").await;
}

#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn expired_alerts_are_hidden_and_upcoming_ones_are_shown() {
    use mw_component::AlertStore;
    let station = "db-tests:alerts-expiry";
    let pool = prepare(&[station]).await;
    with_station(&pool, station).await;
    let store = mw_store::FrozenReads::new(pool.clone());
    let key = StationKey::new(station);
    let now = Utc::now();

    store
        .store_alerts(
            &key,
            &[
                alert(
                    "old",
                    Some(now - chrono::TimeDelta::hours(3)),
                    Some(now - chrono::TimeDelta::hours(1)),
                ),
                alert(
                    "soon",
                    Some(now + chrono::TimeDelta::hours(2)),
                    Some(now + chrono::TimeDelta::hours(8)),
                ),
            ],
        )
        .await
        .expect("the fetch is stored");

    assert_eq!(current_ids(&store, &key, now).await, vec!["soon"]);
    touched(
        &pool,
        "expired_alerts_are_hidden_and_upcoming_ones_are_shown",
    )
    .await;
}

/// A failed fetch never reaches the store, so the last known set stays up until each
/// alert's own expiry -- safer than going blank in a storm.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn without_a_newer_fetch_alerts_stay_until_their_own_expiry() {
    use mw_component::AlertStore;
    let station = "db-tests:alerts-stale";
    let pool = prepare(&[station]).await;
    with_station(&pool, station).await;
    let store = mw_store::FrozenReads::new(pool.clone());
    let key = StationKey::new(station);
    let now = Utc::now();

    store
        .store_alerts(
            &key,
            &[alert("a", None, Some(now + chrono::TimeDelta::hours(1)))],
        )
        .await
        .expect("the fetch is stored");

    assert_eq!(current_ids(&store, &key, now).await, vec!["a"]);
    assert!(
        current_ids(&store, &key, now + chrono::TimeDelta::hours(2))
            .await
            .is_empty(),
        "gone once its own expiry has passed"
    );
    touched(
        &pool,
        "without_a_newer_fetch_alerts_stay_until_their_own_expiry",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn current_alerts_are_ordered_by_start_then_end() {
    use mw_component::AlertStore;
    let station = "db-tests:alerts-order";
    let pool = prepare(&[station]).await;
    with_station(&pool, station).await;
    let store = mw_store::FrozenReads::new(pool.clone());
    let key = StationKey::new(station);
    let now = Utc::now();
    let past = now - chrono::TimeDelta::hours(1);

    store
        .store_alerts(
            &key,
            &[
                alert(
                    "late-start",
                    Some(now + chrono::TimeDelta::hours(3)),
                    Some(now + chrono::TimeDelta::hours(10)),
                ),
                alert("no-end", Some(past), None),
                alert(
                    "early-end",
                    Some(past),
                    Some(now + chrono::TimeDelta::hours(2)),
                ),
                alert("no-start", None, Some(now + chrono::TimeDelta::hours(5))),
            ],
        )
        .await
        .expect("the fetch is stored");

    assert_eq!(
        current_ids(&store, &key, now).await,
        vec!["no-start", "early-end", "no-end", "late-start"]
    );
    touched(&pool, "current_alerts_are_ordered_by_start_then_end").await;
}

/// `now()` is the transaction's start, so one transaction means the fetch stamp and every
/// row the fetch wrote carry the same instant.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn the_fetch_is_recorded_in_the_same_transaction_as_the_upsert() {
    use mw_component::AlertStore;
    let station = "db-tests:alerts-same-tx";
    let pool = prepare(&[station]).await;
    with_station(&pool, station).await;
    let store = mw_store::FrozenReads::new(pool.clone());
    let key = StationKey::new(station);

    store
        .store_alerts(&key, &[alert("a", None, None), alert("b", None, None)])
        .await
        .expect("the fetch is stored");

    let same: bool = sqlx::query_scalar(
        "SELECT (SELECT fetched_at FROM alert_fetches WHERE station_id = $1) \
              = ALL (SELECT updated_at FROM alerts WHERE station_id = $1)",
    )
    .bind(station)
    .fetch_one(&pool)
    .await
    .expect("compared");
    assert!(
        same,
        "the fetch stamp and the rows share one transaction's now()"
    );
    touched(
        &pool,
        "the_fetch_is_recorded_in_the_same_transaction_as_the_upsert",
    )
    .await;
}

/// The reader's filter needs every alert in a fetch to carry that fetch's time, including
/// one whose content did not change.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn an_unchanged_alert_rewritten_by_a_later_fetch_moves_its_updated_at() {
    use mw_component::AlertStore;
    let station = "db-tests:alerts-rewrite";
    let pool = prepare(&[station]).await;
    with_station(&pool, station).await;
    let store = mw_store::FrozenReads::new(pool.clone());
    let key = StationKey::new(station);
    let same = [alert("a", None, None)];

    let read = || async {
        sqlx::query_scalar::<_, DateTime<Utc>>(
            "SELECT updated_at FROM alerts WHERE station_id = $1 AND alert_id = 'a'",
        )
        .bind(station)
        .fetch_one(&pool)
        .await
        .expect("the row exists")
    };
    store.store_alerts(&key, &same).await.expect("first fetch");
    let first = read().await;
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    store.store_alerts(&key, &same).await.expect("second fetch");
    let second = read().await;

    assert!(second > first, "{second} should be later than {first}");
    touched(
        &pool,
        "an_unchanged_alert_rewritten_by_a_later_fetch_moves_its_updated_at",
    )
    .await;
}

/// A station added a minute ago is fetched before its first reading creates the projection
/// row. Recording that fetch must not fail the foreign key and fault the component.
#[tokio::test]
#[ignore = "needs a real TimescaleDB; run `cargo xtask db-tests`"]
async fn an_empty_fetch_for_a_station_with_no_reading_yet_is_not_an_error() {
    use mw_component::AlertStore;
    let station = "db-tests:alerts-new-station";
    let pool = prepare(&[station]).await;
    let store = mw_store::FrozenReads::new(pool.clone());

    store
        .store_alerts(&StationKey::new(station), &[])
        .await
        .expect("no projection row yet is not an error");

    let stamped: i64 =
        sqlx::query_scalar("SELECT count(*) FROM alert_fetches WHERE station_id = $1")
            .bind(station)
            .fetch_one(&pool)
            .await
            .expect("counted");
    assert_eq!(stamped, 0, "nothing to attach the stamp to yet");
    touched(
        &pool,
        "an_empty_fetch_for_a_station_with_no_reading_yet_is_not_an_error",
    )
    .await;
}
