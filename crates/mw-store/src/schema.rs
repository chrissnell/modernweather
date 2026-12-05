//! The weather schema: the migrations this build embeds, and applying them (**D-8**).
//!
//! `db:postgres` runs [`migrate`] after the version assertion and before it publishes the
//! pool, so nothing writes into a schema this binary does not understand.
//! docs/database-provisioning.md §3 is the design.

use std::collections::BTreeMap;

use sqlx::migrate::{MigrateError, Migrator};
use sqlx::{PgConnection, PgPool};
use tracing::info;

/// `migrations/*.sql`. `sqlx::migrate!` reads only the top level, so the SQLite
/// configuration migrations in `migrations/config/` are not included.
///
/// Cargo does not notice a new file in `migrations/`; touch this file after adding one.
pub static WEATHER_MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// The file a migration version came from, e.g. `20261028165610_initial_schema.sql`, or
/// the bare version when this build does not have it.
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
    /// A migration is recorded as failed (`success = false`): the oldest such. sqlx 0.8
    /// never writes one, so this is a ledger edited by hand or by another tool.
    Dirty(i64),
    /// `observations` exists but there is no migration record.
    Unmanaged,
}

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

    #[error(
        "migration {file} is recorded in the weather database as failed; repair or recreate \
         the database before starting ModernWeather against it"
    )]
    Dirty { file: String },

    #[error("migration {file} failed")]
    Failed {
        file: String,
        #[source]
        source: sqlx::Error,
    },

    #[error("the weather database's migration record could not be read or written")]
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
            MigrateError::Dirty(version) => SchemaError::Dirty {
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

/// The state of a database that has a ledger, from its `(version, checksum)` rows.
///
/// Newer wins over Modified, which wins over Pending: a database ahead of this build is
/// refused whatever else is true of it.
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

/// Read the database's migration record and say what it holds (spec §3.2).
///
/// The names are unqualified, so they resolve through `search_path` exactly as sqlx's own
/// `_sqlx_migrations` and the migrations' tables do.
pub async fn inspect(conn: &mut PgConnection) -> Result<SchemaState, SchemaError> {
    let (ledger, observations): (bool, bool) = sqlx::query_as(
        "SELECT to_regclass('_sqlx_migrations') IS NOT NULL, \
                to_regclass('observations') IS NOT NULL",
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
    let rows: Vec<(i64, Vec<u8>, bool)> =
        sqlx::query_as("SELECT version, checksum, success FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&mut *conn)
            .await
            .map_err(SchemaError::Database)?;
    let applied: Vec<(i64, Vec<u8>)> = rows.iter().map(|(v, c, _)| (*v, c.clone())).collect();
    let state = state_of(&applied);
    // Below Newer and Modified, which are refusals already; above Current and Pending, so
    // a failed row is never read as applied and sqlx's own dirty check is not skipped.
    let failed = rows.iter().find(|(_, _, ok)| !ok).map(|(v, _, _)| *v);
    Ok(match (state, failed) {
        (SchemaState::Current | SchemaState::Pending(_), Some(version)) => {
            SchemaState::Dirty(version)
        }
        (state, _) => state,
    })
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
        SchemaState::Dirty(version) => {
            return Err(SchemaError::Dirty {
                file: file_name(version),
            })
        }
        SchemaState::Unmanaged => return Err(SchemaError::Unmanaged),
    };
    // One line naming every file: the dedupe layer passes three events per callsite per 30 s,
    // so a line per migration would drop most of a fresh install's names.
    let files: Vec<String> = pending.iter().map(|v| file_name(*v)).collect();
    info!(
        count = files.len(),
        migrations = ?files,
        "applying weather database migrations"
    );
    WEATHER_MIGRATOR.run(pool).await?;
    Ok(pending)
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
        let embedded: Vec<String> = WEATHER_MIGRATOR
            .iter()
            .map(|m| file_name(m.version))
            .collect();
        assert_eq!(embedded, files);
    }

    #[test]
    fn a_version_this_build_does_not_have_is_named_by_number() {
        assert_eq!(file_name(1), "1");
    }

    use mw_types::{Class, Classify as _};
    use sqlx::migrate::MigrateError;

    fn first() -> i64 {
        WEATHER_MIGRATOR
            .iter()
            .next()
            .expect("at least one migration")
            .version
    }

    #[test]
    fn a_failed_migration_names_its_file() {
        let e = SchemaError::from(MigrateError::ExecuteMigration(
            sqlx::Error::RowNotFound,
            first(),
        ));
        assert!(
            matches!(&e, SchemaError::Failed { file, .. } if file == "20261028165610_initial_schema.sql"),
            "{e:?}"
        );
        assert!(e.to_string().contains("20261028165610_initial_schema.sql"));
        assert_eq!(e.class(), Class::Fatal);
    }

    #[test]
    fn a_migration_cut_off_by_the_connection_is_retryable() {
        let e = SchemaError::from(MigrateError::ExecuteMigration(
            sqlx::Error::PoolTimedOut,
            first(),
        ));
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
            changed
                .to_string()
                .contains("20261028165610_initial_schema.sql"),
            "{changed}"
        );
        let dirty = SchemaError::from(MigrateError::Dirty(first()));
        assert!(
            matches!(&dirty, SchemaError::Dirty { file } if file == "20261028165610_initial_schema.sql"),
            "{dirty:?}"
        );
        assert_eq!(
            SchemaError::Unmanaged.to_string(),
            "this database has tables but no migration record; ModernWeather can only set \
             up an empty database"
        );
    }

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
}
