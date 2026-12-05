//! The weather schema: the migrations this build embeds, and applying them (**D-8**).
//!
//! `db:postgres` runs [`migrate`] after the version assertion and before it publishes the
//! pool, so nothing writes into a schema this binary does not understand.
//! docs/database-provisioning.md §3 is the design.

use std::collections::BTreeMap;

use sqlx::migrate::Migrator;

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
    /// `observations` exists but there is no migration record.
    Unmanaged,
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
