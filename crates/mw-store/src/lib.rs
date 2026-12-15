//! Storage: `sqlx` against PostgreSQL and SQLite.
//!
//! Owns the pools and implements `ReadingStore`, `ForecastStore`, `AlertStore`,
//! `SnowCache`, `ConfigStore`, `ConfigAdmin` and `StationRegistry` -- the capability
//! handle traits `mw-component` declares. Column names come from
//! `mw_types::AggregateColumn`, not from string literals.
//!
//! **The storage layer must not be able to name an endpoint**, so this crate may not
//! depend on `axum`, `tonic`, `mw-api-legacy` or `mw-web` (docs/service-architecture.md
//! §1.2).
//!
//! The writer stores `NULL` for a metric a station did not report. The frozen contract's
//! zeros are produced one layer later, at the DTO in `mw-api-legacy`; the two facts live
//! in two crates and cannot be confused (§1.7).

/// The three administrative-authentication tables, as statements (W5 §3, **M7-2**).
pub mod admin_auth;
/// `ConfigAdmin`'s write half: one statement set per thing an operator can change (M7-1).
pub mod config_admin;
/// The configuration store and its migrations (D-8, A-W6-2).
pub mod config_db;
/// The **Go** configuration database, and its translation onto this schema (M7-4).
pub mod config_go;
/// A configured station key against the history the database already holds under it.
pub mod coverage;
/// `modernweather db check`: what is wrong with a weather database, and the fix.
pub mod db_check;
/// `ForecastStore` and `SnowCache`: the frozen REST surface's own two reads.
pub mod frozen;
/// Minting this node's `NodeId` and an enrolment token, with no UUID or RNG crate (W7 D-5).
pub mod ident;
/// `PeerRegistry` over `peers` and the registration path W7 §5.1 gives `ingest:*`.
pub mod peers;
/// `db:postgres`: the weather pool, its version assertion and its publish/revoke loop.
pub mod pg;
/// Creating the weather database and its login (`modernweather db init`, the UI's setup).
pub mod provision;
/// The read half of `ReadingStore`: the roll-up's three reads, the snapshot seed, and
/// `/span` and `/almanac`.
pub mod reader;
/// `StationRegistry` over a published snapshot of `config.stations` -- W2a §4a.6's single
/// identity-resolution gate.
pub mod registry;
/// `ScheduleStore` over `component_schedule` alone -- the supervisor's own durable state
/// (**D-41**).
pub mod schedule;
/// The weather schema's embedded migrations and the step that applies them (D-8).
pub mod schema;
/// `TimescaleStore`: both halves of the weather pool, as the one published handle.
pub mod store;
/// The startup database-version assertion (**D-62**).
pub mod version;
/// `writer:timescale`'s batch `INSERT` and **D-56**'s read-side projections.
pub mod writer;

pub use crate::admin_auth::{AuthStoreError, Claimed, Credential, NewAccount, SessionRow};
pub use crate::config_admin::{
    restore, snapshot, AerisWrite, Change, ConfigAdminError, ListenerWrite, MqttWrite, Pairing,
    ReferenceTempWrite, SeasonAdjustmentWrite, ServiceWrite, StationWrite, WebsiteWrite,
};
pub use crate::config_db::WebsiteUnits;
pub use crate::coverage::{Configured, CoverageProblem, Recorded};
pub use crate::frozen::FrozenReads;
pub use crate::peers::{EnrolmentTokenRow, FleetPeer, PeerSnapshot, PeerStore};
pub use crate::reader::TimescaleReader;
pub use crate::registry::{
    hash_ingest_secret, ConfigRegistry, RegistrySnapshot, SecretHashError, SecretProblem,
    StationEntry, ZoneProblem,
};
pub use crate::schedule::SqliteScheduleStore;
pub use crate::schema::{SchemaError, SchemaState, WEATHER_MIGRATOR};
pub use crate::store::TimescaleStore;
pub use crate::writer::TimescaleWriter;
