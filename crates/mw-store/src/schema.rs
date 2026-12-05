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
    // sqlx stores the description with the file name's underscores turned into spaces.
    WEATHER_MIGRATOR
        .iter()
        .find(|m| m.version == version)
        .map_or_else(
            || version.to_string(),
            |m| format!("{}_{}.sql", m.version, m.description.replace(' ', "_")),
        )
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
