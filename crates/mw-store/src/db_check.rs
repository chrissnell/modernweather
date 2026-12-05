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
        Check {
            name,
            status: Status::Pass,
            detail: detail.into(),
            fix: None,
        }
    }

    fn warn(name: &'static str, detail: impl Into<String>, fix: Option<String>) -> Self {
        Check {
            name,
            status: Status::Warn,
            detail: detail.into(),
            fix,
        }
    }

    fn fail(name: &'static str, detail: impl Into<String>, fix: Option<String>) -> Self {
        Check {
            name,
            status: Status::Fail,
            detail: detail.into(),
            fix,
        }
    }
}

/// Every check after "Server reachable", from what the server said.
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

fn postgres(f: &ServerFacts) -> Check {
    if f.pg_major >= version::REQUIRED_PG_MAJOR {
        Check::pass(POSTGRES, f.server_version.clone())
    } else {
        Check::fail(
            POSTGRES,
            format!(
                "{} is older than {}",
                f.server_version,
                version::REQUIRED_PG_MAJOR
            ),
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
            Some(
                "Run `sudo timescaledb-tune` on the database server and restart PostgreSQL.".into(),
            ),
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
            format!(
                "'{}' belongs to '{}', not to '{}'.",
                f.database, f.owner, f.login
            ),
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
            format!(
                "Up to date ({} updates applied)",
                schema::WEATHER_MIGRATOR.iter().count()
            ),
        ),
        Ok(SchemaState::Empty) => Check::pass(
            TABLES,
            "Empty. ModernWeather creates the tables when it starts.",
        ),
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
            SchemaError::Modified {
                file: schema::file_name(*version),
            }
            .to_string(),
            restore,
        ),
        Ok(SchemaState::Dirty(version)) => Check::fail(
            TABLES,
            SchemaError::Dirty {
                file: schema::file_name(*version),
            }
            .to_string(),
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
        assert!(
            checks.iter().all(|c| c.status == Status::Pass),
            "{checks:#?}"
        );
    }

    #[test]
    fn an_old_postgres_fails() {
        let f = ServerFacts {
            pg_major: 16,
            ..healthy()
        };
        assert_eq!(
            status(&assess(&f, &Ok(SchemaState::Current)), POSTGRES),
            Status::Fail
        );
    }

    #[test]
    fn timescaledb_missing_old_or_apache_only_fails() {
        for f in [
            ServerFacts {
                timescale_installed: None,
                ..healthy()
            },
            ServerFacts {
                timescale_installed: Some("2.19.3".into()),
                ..healthy()
            },
            ServerFacts {
                license: Some("apache".into()),
                ..healthy()
            },
        ] {
            assert_eq!(
                status(&assess(&f, &Ok(SchemaState::Current)), TIMESCALE),
                Status::Fail
            );
        }
    }

    #[test]
    fn a_missing_extension_names_both_fixes() {
        let f = ServerFacts {
            timescale_installed: None,
            ..healthy()
        };
        let checks = assess(&f, &Ok(SchemaState::Current));
        let fix = checks
            .iter()
            .find(|c| c.name == TIMESCALE)
            .and_then(|c| c.fix.clone());
        let fix = fix.expect("a fix");
        assert!(
            fix.contains("modernweather db init") && fix.contains("CREATE EXTENSION"),
            "{fix}"
        );
    }

    #[test]
    fn not_preloaded_fails_and_unknown_only_warns() {
        let off = ServerFacts {
            preloaded: Some(false),
            ..healthy()
        };
        assert_eq!(
            status(&assess(&off, &Ok(SchemaState::Current)), LOADED),
            Status::Fail
        );
        let hidden = ServerFacts {
            preloaded: None,
            ..healthy()
        };
        assert_eq!(
            status(&assess(&hidden, &Ok(SchemaState::Current)), LOADED),
            Status::Warn
        );
    }

    #[test]
    fn a_missing_toolkit_is_reported_but_is_not_a_failure() {
        let f = ServerFacts {
            toolkit_installed: false,
            ..healthy()
        };
        assert_eq!(
            status(&assess(&f, &Ok(SchemaState::Current)), TOOLKIT),
            Status::Warn
        );
    }

    #[test]
    fn ownership_passes_warns_for_a_superuser_and_fails_otherwise() {
        let superuser = ServerFacts {
            login: "postgres".into(),
            superuser: true,
            owner: "postgres2".into(),
            ..healthy()
        };
        assert_eq!(
            status(&assess(&superuser, &Ok(SchemaState::Current)), OWNER),
            Status::Warn
        );
        let other = ServerFacts {
            owner: "someone".into(),
            ..healthy()
        };
        assert_eq!(
            status(&assess(&other, &Ok(SchemaState::Current)), OWNER),
            Status::Fail
        );
    }

    #[test]
    fn the_schema_states_that_the_daemon_handles_pass_and_the_refusals_fail() {
        for ok in [
            SchemaState::Current,
            SchemaState::Empty,
            SchemaState::Pending(vec![1]),
        ] {
            assert_eq!(
                status(&assess(&healthy(), &Ok(ok.clone())), TABLES),
                Status::Pass,
                "{ok:?}"
            );
        }
        for bad in [
            SchemaState::Newer(1),
            SchemaState::Modified(1),
            SchemaState::Dirty(1),
            SchemaState::Unmanaged,
        ] {
            assert_eq!(
                status(&assess(&healthy(), &Ok(bad.clone())), TABLES),
                Status::Fail,
                "{bad:?}"
            );
        }
        let unreadable = Err(SchemaError::Database(sqlx::Error::RowNotFound));
        assert_eq!(
            status(&assess(&healthy(), &unreadable), TABLES),
            Status::Fail
        );
    }
}
