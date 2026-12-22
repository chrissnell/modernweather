//! The configuration store's **write** half: one statement set per thing an operator can
//! change, and nothing else.
//!
//! The read half is [`crate::config_db`]. This module is the other direction, and it exists
//! because `ConfigAdmin` is the only way configuration changes at run time (W2a §2.5: there
//! is no `reload`, a committed write bumps the generation and the supervisor reconciles the
//! plan diff).
//!
//! # What this module is not
//!
//! **It is not the management API's handler set, and it does not own the transaction.** The
//! API's types are `mw_api_mgmt`'s -- `ci/layers.toml` puts that crate one layer above this
//! one and forbids it from naming `mw-store` at all, so a [`Change`] here is the binary's
//! translation of a request body rather than the body itself. That copy is the same one
//! `crates/modernweather/src/config.rs` already makes column-into-field for every registrar,
//! and it buys the same property: this crate cannot grow a route and that crate cannot grow
//! a query.
//!
//! **It does not decide what a change means.** [`apply`] takes a connection, so the caller
//! chooses whether the surrounding transaction commits or rolls back -- which is exactly how
//! `POST /api/v1/config/preview` and a real save come from one code path (W5 §2.4). The
//! preview rolls back; the save commits. Nothing else differs, which is what makes
//! implementation-plan.md **M7-1**'s "a save's preview names exactly the components that then
//! restart" a structural property rather than an assertion two code paths have to keep
//! agreeing on.
//!
//! # Why the schema is the validator
//!
//! Every table in `migrations/config/` carries its constraints as `CHECK`s and foreign keys,
//! because **D-8** makes the schema the schema: `station_service`'s composite foreign key is
//! what stops a pairing naming one service while pointing at an account of another, and
//! `uploader`'s exhaustive per-kind exclusion lists are what stop a `pws_api_key` landing on
//! an APRS row. Re-deriving those rules in Rust would be a second copy that drifts, so this
//! module writes the columns and lets the constraints refuse -- [`ConfigAdminError::Rejected`]
//! carries the constraint's own text. The checks the *operator* needs stated in their own
//! words are separately in `mw_api_mgmt`, on the field, per W5 §7.2; this is the backstop
//! under them, and it is the one both write paths share.

use sqlx::sqlite::SqliteConnection;
use sqlx::Row;

/// Why a configuration write could not be applied.
///
/// Typed per module and preserving its cause chain (**D-34**).
#[derive(Debug, thiserror::Error)]
pub enum ConfigAdminError {
    /// The database refused the row: a `CHECK`, a `UNIQUE` or a foreign key.
    ///
    /// Separate from [`ConfigAdminError::Query`] because the two have different audiences. A
    /// rejection is about the *values* an operator supplied and is rendered as a `422` with
    /// the constraint named; a query failure is about the database and is a `500`.
    #[error("the configuration database refused the change to `{table}`: {detail}")]
    Rejected {
        /// Which table.
        table: &'static str,
        /// SQLite's own words, which name the constraint.
        detail: String,
    },

    /// The statement failed for a reason that is not the operator's.
    #[error("the configuration database could not be written: {what}")]
    Query {
        /// Which write, in words an operator can act on.
        what: &'static str,
        #[source]
        source: sqlx::Error,
    },

    /// The change names a row that is not there.
    #[error("there is no {what} called `{id}`")]
    NoSuchRow {
        /// What kind of row.
        what: &'static str,
        /// What was asked for.
        id: String,
    },
}

/// Classify a `sqlx` error as the operator's fault or the database's.
///
/// SQLite reports a `CHECK`, a `UNIQUE` and a foreign key as `SQLITE_CONSTRAINT`, which
/// `sqlx` exposes through `DatabaseError::is_check_violation` and friends; anything else --
/// a closed connection, a disk error, a syntax mistake in this file -- is not something the
/// request can fix.
fn classify(table: &'static str, what: &'static str, source: sqlx::Error) -> ConfigAdminError {
    if let sqlx::Error::Database(db) = &source {
        if db.is_check_violation() || db.is_unique_violation() || db.is_foreign_key_violation() {
            return ConfigAdminError::Rejected {
                table,
                detail: db.message().to_string(),
            };
        }
    }
    ConfigAdminError::Query { what, source }
}

/// One `stations` row, as a write supplies it.
///
/// Every mutable column, including the ones a given `transport_kind` must leave NULL: the
/// table's `CHECK`s are what pair them up, and a partial struct here would mean a transport
/// change that left the previous kind's columns behind. `station_key` is the identity and is
/// not mutable -- renaming it would rename the station's component ids and orphan its
/// history in the weather database, which is a migration rather than an edit (W5 §1.2).
#[derive(Debug, Clone, Default)]
pub struct StationWrite {
    /// `station_key` -- which row this is.
    pub station_key: String,
    /// `id`, the surrogate integer, on an **insert only**.
    ///
    /// `None` is "let SQLite choose", which is every ordinary create. [`snapshot`] fills it
    /// and [`restore`] replays it, because the column reaches the **frozen** contract as
    /// `stations[].id` and `/api/stations`' `id` -- so a revert that renumbered the stations
    /// would change what a frozen response means (W1, **D-37**).
    pub id: Option<i64>,
    /// `name`.
    pub name: String,
    /// `type`.
    pub kind: String,
    /// `enabled` -- the "Collecting readings" toggle.
    pub enabled: bool,
    /// `owning_node_id`, as the 16 raw bytes. Only an insert supplies it; an update leaves
    /// the column alone, because a station does not change owner by being edited.
    pub owning_node_id: Option<Vec<u8>>,
    /// `identity_kind`.
    pub identity_kind: String,
    /// `presented_key`.
    pub presented_key: Option<String>,
    /// `ingest_secret_hash` -- already an Argon2id PHC string.
    ///
    /// Hashed by [`crate::registry::hash_ingest_secret`] before it reaches here, and
    /// `None` means "leave whatever is stored alone" rather than "clear it": a `PUT` of a
    /// station form that does not retype the secret must not erase it, because no endpoint
    /// returns one to retype (**D-67**). Clearing is [`Change::ClearIngestSecret`].
    pub ingest_secret_hash: Option<String>,
    /// `latitude`.
    pub latitude: Option<f64>,
    /// `longitude`.
    pub longitude: Option<f64>,
    /// `altitude_m`.
    pub altitude_m: Option<f64>,
    /// `timezone`.
    pub timezone: Option<String>,
    /// `wind_dir_correction_degrees`.
    pub wind_dir_correction_degrees: i64,
    /// `snow_base_distance_mm`.
    pub snow_base_distance_mm: Option<f64>,
    /// `snow_season_adjustment_mm` and `snow_season_adjustment_set_at`, as the one decision
    /// a write makes about them. [`SeasonAdjustmentWrite`] has the three cases.
    pub season_adjustment: SeasonAdjustmentWrite,
    /// `snow_reference_temp_station` and `snow_reference_temp_metric`, as the one decision
    /// a write makes about them. [`ReferenceTempWrite`] has the two cases.
    pub snow_reference_temp: ReferenceTempWrite,
    /// `transport_kind`.
    pub transport_kind: Option<String>,
    /// `transport_dev`.
    pub transport_dev: Option<String>,
    /// `transport_baud`.
    pub transport_baud: Option<i64>,
    /// `transport_host`.
    pub transport_host: Option<String>,
    /// `transport_port`.
    pub transport_port: Option<i64>,
    /// `transport_url`.
    pub transport_url: Option<String>,
    /// `transport_method`.
    pub transport_method: Option<String>,
    /// `transport_auth` -- a credential, with [`StationWrite::ingest_secret_hash`]'s
    /// leave-it-alone semantics for the same reason.
    pub transport_auth: Option<String>,
    /// `transport_streaming`.
    pub transport_streaming: Option<bool>,
    /// `transport_mount`.
    pub transport_mount: Option<String>,
    /// `transport_group`.
    pub transport_group: Option<String>,
    /// `transport_topic`.
    pub transport_topic: Option<String>,
    /// `transport_tls_ca_path`.
    pub transport_tls_ca_path: Option<String>,
    /// `transport_tls_cert_path`.
    pub transport_tls_cert_path: Option<String>,
    /// `transport_tls_key_path`.
    pub transport_tls_key_path: Option<String>,
    /// `wll_sensor_mapping` -- "which sensor is which", as the stored JSON.
    pub wll_sensor_mapping: Option<String>,
    /// `wll_poll_interval_seconds`.
    pub wll_poll_interval_seconds: Option<i64>,
}

/// What a station write does to the two season-adjustment columns.
///
/// Three cases rather than two nullable numbers, because "the operator did not touch the
/// box" and "the operator emptied the box" are different intentions and a single
/// `Option<f64>` cannot hold both. That distinction is the same one [`StationWrite`]'s
/// credentials already make — an omitted secret keeps the stored one — and it is what makes
/// the season stamp correct: the stamp is "when the operator entered this amount", so it
/// moves exactly when an amount is entered and at no other time.
///
/// The alternative, comparing the submitted amount against the stored one and moving the
/// stamp only on a difference, has one case it cannot get right: an operator who misses a
/// storm of the same size in two successive winters types the same number, so no difference
/// is seen, the stamp stays in the first winter and the second winter's total silently omits
/// the correction.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum SeasonAdjustmentWrite {
    /// **The field was not supplied**: keep whatever is stored, stamp included. The default,
    /// so a caller that has nothing to say about a snow gauge cannot accidentally clear one,
    /// and the case every edit to an unrelated field takes.
    ///
    /// On an insert there is nothing to keep, so this stores no adjustment.
    #[default]
    Keep,
    /// **The operator emptied the box.** Both columns go: an amount with no season has
    /// nothing to belong to.
    Clear,
    /// **The operator entered this amount**, in millimetres, at this instant.
    Set {
        /// The amount, in millimetres. The column's `CHECK` is `> 0`.
        amount_mm: f64,
        /// When it was entered, as unix seconds — the clock's, never the operator's.
        set_at: i64,
    },
}

impl SeasonAdjustmentWrite {
    /// The two columns to write, given what is already stored for them.
    ///
    /// **Both, or neither.** The amount has no season to belong to without the instant, and
    /// the instant means nothing without an amount, so a half-written pair -- including one
    /// read back out of a row that predates the pairing -- is stored as no adjustment rather
    /// than as a state every reader below has to interpret. SQLite cannot add a table-level
    /// `CHECK` by `ALTER TABLE` (the migration records the constraint it would write), so
    /// this is where the pairing holds, and it is one function rather than four `bind` sites
    /// free to disagree.
    fn columns(self, kept: (Option<f64>, Option<i64>)) -> (Option<f64>, Option<i64>) {
        let pair = match self {
            Self::Keep => kept,
            Self::Clear => (None, None),
            Self::Set { amount_mm, set_at } => (Some(amount_mm), Some(set_at)),
        };
        match pair {
            (Some(mm), Some(at)) => (Some(mm), Some(at)),
            _ => (None, None),
        }
    }
}

/// What a station write does to a gauge's reference thermometer.
///
/// Two cases for [`SeasonAdjustmentWrite`]'s reason: a writer that has nothing to say about
/// the setting -- the Go-config import on a re-run, an edit that does not carry the field --
/// must not clear a thermometer the owner picked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ReferenceTempWrite {
    /// **The setting was not supplied**: keep whatever is stored. The default, so a caller
    /// that does not know the setting cannot clear it. On an insert there is nothing to
    /// keep, so this stores none.
    #[default]
    Keep,
    /// **This is the setting now**: the station key and the reading's registry name, or
    /// `None` for no thermometer.
    Set(Option<(String, String)>),
}

impl ReferenceTempWrite {
    /// The two columns to write, given what is already stored for them. Both or neither,
    /// as [`SeasonAdjustmentWrite::columns`] has it: a station with no reading, or a
    /// reading with no station, is stored as no thermometer.
    fn columns(&self, kept: (Option<String>, Option<String>)) -> (Option<String>, Option<String>) {
        let pair = match self {
            Self::Keep => kept,
            Self::Set(pair) => pair.clone().unzip(),
        };
        match pair {
            (Some(station), Some(metric)) => (Some(station), Some(metric)),
            _ => (None, None),
        }
    }
}

/// One `website` row, as a write supplies it.
///
/// `radar_token` and `radar_registered_at` are **not** here: they are write-only and set by
/// registration alone (W5 §1.5), which is [`Change::RegisterRadar`].
#[derive(Debug, Clone, Default)]
pub struct WebsiteWrite {
    /// `id`, or `None` to let SQLite choose one.
    ///
    /// `Some` means **this row, by id, creating it with that id if it is not there** --
    /// which is what [`restore`] needs and what [`StationWrite::id`] means one table over.
    /// The *route* is what refuses a `PUT` to an id nothing has: `mw_api_mgmt` looks the id
    /// up and answers `404` before the change is built, because "edit this" and "put this
    /// back" are different intentions and only one of them may invent a row.
    pub id: Option<i64>,
    /// `name`.
    pub name: String,
    /// `hostname` -- lower-case, port-free, no trailing dot. `""` is the default website.
    pub hostname: String,
    /// `page_title`.
    pub page_title: String,
    /// `about_station_html`.
    pub about_station_html: String,
    /// `primary_station_key`.
    pub primary_station_key: Option<String>,
    /// `snow_enabled`.
    pub snow_enabled: bool,
    /// `snow_station_key`.
    pub snow_station_key: Option<String>,
    /// `air_quality_enabled`.
    pub air_quality_enabled: bool,
    /// `air_quality_station_key`.
    pub air_quality_station_key: Option<String>,
    /// `is_portal`.
    pub is_portal: bool,
    /// `json_api_key`. Empty is off.
    pub json_api_key: String,
    /// `apple_app_id`.
    pub apple_app_id: String,
    /// `tls_cert_path`.
    pub tls_cert_path: Option<String>,
    /// `tls_key_path`.
    pub tls_key_path: Option<String>,
    /// `is_default_tls`.
    pub is_default_tls: bool,
    /// The `unit_*` columns.
    pub units: crate::config_db::WebsiteUnits,
}

/// One `uploader` row and its one `station_service` pairing, as a write supplies it.
///
/// The pairing travels with the account because the screen does: W5 §1.4 presents **one page
/// per service** that edits both halves together, which is the whole point of **D-66**'s
/// split -- the Go schema configures the same service in two places and the UI resolves that
/// by never showing the operator the seam.
#[derive(Debug, Clone, Default)]
pub struct ServiceWrite {
    /// `uploader.kind`, which is also the path segment the route is keyed by.
    pub kind: String,
    /// `uploader.id`, on an **insert only**. [`StationWrite::id`]'s reason, one table over:
    /// `station_service`'s composite foreign key names it.
    pub id: Option<i64>,
    /// `uploader.name`.
    pub name: String,
    /// `uploader.enabled`.
    pub enabled: bool,
    /// `uploader.interval_seconds`.
    pub interval_seconds: Option<i64>,
    /// `uploader.api_endpoint`.
    pub api_endpoint: Option<String>,
    /// `uploader.aprs_symbol_table`.
    pub aprs_symbol_table: Option<String>,
    /// `uploader.aprs_symbol_code`.
    pub aprs_symbol_code: Option<String>,
    /// `uploader.aprs_comment`.
    pub aprs_comment: Option<String>,
    /// `uploader.aprs_server`.
    pub aprs_server: Option<String>,
    /// `uploader.aprs_transport`.
    pub aprs_transport: Option<String>,
    /// `uploader.aprs_kiss_serial_device`.
    pub aprs_kiss_serial_device: Option<String>,
    /// `uploader.aprs_kiss_serial_baud`.
    pub aprs_kiss_serial_baud: Option<i64>,
    /// `uploader.aprs_kiss_tcp_address`.
    pub aprs_kiss_tcp_address: Option<String>,
    /// `uploader.aprs_kiss_path`.
    pub aprs_kiss_path: Option<String>,
    /// `uploader.aprs_kiss_destination`.
    pub aprs_kiss_destination: Option<String>,
    /// The stations this service is turned on for, and each one's identifier at the far end.
    ///
    /// Replaces the service's whole pairing set, because the screen does: "share Backyard
    /// and not Front Garden" is one state, and applying it as an add plus a remove would
    /// leave an intermediate configuration the supervisor could reconcile against.
    pub pairings: Vec<Pairing>,
}

/// One `station_service` row.
#[derive(Clone, PartialEq, Eq)]
pub struct Pairing {
    /// `station_key`.
    pub station_key: String,
    /// `remote_station_id` -- the Station ID (WU/PWS) or call sign (APRS) at the far end.
    pub remote_station_id: Option<String>,
    /// `remote_station_key` -- this station's WU/PWS key, with
    /// [`StationWrite::ingest_secret_hash`]'s leave-it-alone semantics: no endpoint returns
    /// it, so `None` or an empty string keeps the stored one.
    pub remote_station_key: Option<String>,
}

impl std::fmt::Debug for Pairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pairing")
            .field("station_key", &self.station_key)
            .field("remote_station_id", &self.remote_station_id)
            .field(
                "remote_station_key",
                &self.remote_station_key.as_ref().map(|_| "<set>"),
            )
            .finish()
    }
}

/// The `aeris_account` row and its pairings, as a write supplies it.
#[derive(Debug, Clone, Default)]
pub struct AerisWrite {
    /// `enabled`.
    pub enabled: bool,
    /// `client_id`.
    pub client_id: Option<String>,
    /// `client_secret`, with the leave-it-alone semantics of every other credential here.
    pub client_secret: Option<String>,
    /// `api_endpoint`.
    pub api_endpoint: Option<String>,
    /// `refresh_interval_seconds`.
    pub refresh_interval_seconds: Option<i64>,
    /// Which stations get forecasts and alerts.
    pub stations: Vec<String>,
}

/// The MQTT output as the management API saves it.
#[derive(Debug, Clone, Default)]
pub struct MqttWrite {
    /// The page's switch.
    pub enabled: bool,
    /// Broker host.
    pub host: String,
    /// Broker port.
    pub port: Option<i64>,
    /// Whether to use TLS.
    pub tls: bool,
    /// Username. `None` clears the password too.
    pub username: Option<String>,
    /// A new password, or `None` to keep the stored one (no endpoint returns it).
    pub password: Option<String>,
    /// Seconds between sends.
    pub interval_seconds: Option<i64>,
    /// Seconds of silence before a station is offline.
    pub stale_after_seconds: Option<i64>,
    /// Send every station.
    pub all_stations: bool,
    /// The chosen stations, by `station_key`.
    pub stations: Vec<String>,
    /// Topic prefix.
    pub topic_prefix: Option<String>,
    /// Discovery prefix.
    pub discovery_prefix: Option<String>,
}

/// The `listener` row, as a write supplies it.
///
/// `management_listen_addr` and `management_port` are here and the management API's
/// certificate paths are too, which is W5 §1.4's narrowing made real: the Go management
/// controller is editable through its own API *including its `auth_token`*, which is how an
/// operator locks themselves out in one `PUT`. Under §3 the token does not exist, and what
/// is left -- the address, the port and the certificate -- lives on `System → Advanced`
/// with the port change warning and the new URL.
#[derive(Debug, Clone, Default)]
pub struct ListenerWrite {
    /// `listen_addr`.
    pub listen_addr: String,
    /// `http_port`.
    pub http_port: i64,
    /// `https_port`.
    pub https_port: Option<i64>,
    /// `grpc_port` -- "App & integration port" on screen (§0.2).
    pub grpc_port: i64,
    /// `management_listen_addr`.
    pub management_listen_addr: String,
    /// `management_port`.
    pub management_port: i64,
    /// `management_tls_cert_path`.
    pub management_tls_cert_path: Option<String>,
    /// `management_tls_key_path`.
    pub management_tls_key_path: Option<String>,
}

/// Everything an operator can change, as one closed enum.
///
/// Closed rather than a string plus a JSON blob, for `Capability`'s reason one level up: a
/// change is a compile-time fact about this program, and a reader of `apply` can see the
/// whole of what the management API is able to do to the configuration database.
// `StationWrite` is thirty-odd columns and `DeleteStorage` is a unit, so the variants
// differ by an order of magnitude -- which `clippy::large_enum_variant` is right to notice
// and wrong to want boxed. One of these is constructed per request, never in a collection,
// and the indirection would buy nothing but a second allocation on the one path where the
// transaction is already open.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Change {
    /// Insert or update a station by key.
    PutStation(StationWrite),
    /// Delete a station. `ON DELETE SET NULL` on the three `website` columns and
    /// `ON DELETE CASCADE` on `station_service` are what make the consequences W5 §8.7
    /// shows the operator real rather than dangling references.
    DeleteStation(String),
    /// Clear a station's stored protocol secret.
    ClearIngestSecret(String),
    /// Insert or update a website.
    PutWebsite(WebsiteWrite),
    /// Delete a website.
    DeleteWebsite(i64),
    /// Record a radar registration: the token and the moment.
    RegisterRadar {
        /// Which website.
        website: i64,
        /// The token the registration returned.
        token: String,
    },
    /// Withdraw a radar registration.
    UnregisterRadar(i64),
    /// Set the weather database's URL. One row, so this is both insert and update.
    PutWeatherDatabase(String),
    /// Remove the weather database row. **Meaningful**: a node with no row has no
    /// `db:postgres` and therefore no `writer:timescale` (**D-44**).
    DeleteWeatherDatabase,
    /// Insert or update one upload service and replace its pairings.
    PutService(ServiceWrite),
    /// Delete an upload service by kind -- "Stop sharing with Weather Underground".
    DeleteService(String),
    /// Insert or update the Aeris account and replace its pairings.
    PutAeris(AerisWrite),
    /// Delete the Aeris account -- "Stop fetching forecasts".
    DeleteAeris,
    /// Replace the forecast pairings **without** touching the account row.
    ///
    /// Not reachable from a route: [`snapshot`] emits it for the one state the schema admits
    /// and `PutAeris` cannot express -- stations paired with forecasts on a node that has no
    /// `aeris_account` row yet.
    PairForecasts(Vec<String>),
    /// Create or replace the MQTT output.
    PutMqtt(MqttWrite),
    /// Remove the MQTT output.
    DeleteMqtt,
    /// Update the listener row.
    PutListener(ListenerWrite),
}

impl Change {
    /// The one-word name a log line and a metric label use.
    ///
    /// Internal: an operator never sees it (**D-36**), and the management API's own response
    /// carries the user-facing rendering instead.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Change::PutStation(_) => "put_station",
            Change::DeleteStation(_) => "delete_station",
            Change::ClearIngestSecret(_) => "clear_ingest_secret",
            Change::PutWebsite(_) => "put_website",
            Change::DeleteWebsite(_) => "delete_website",
            Change::RegisterRadar { .. } => "register_radar",
            Change::UnregisterRadar(_) => "unregister_radar",
            Change::PutWeatherDatabase(_) => "put_weather_database",
            Change::DeleteWeatherDatabase => "delete_weather_database",
            Change::PutService(_) => "put_service",
            Change::DeleteService(_) => "delete_service",
            Change::PutAeris(_) => "put_aeris",
            Change::DeleteAeris => "delete_aeris",
            Change::PairForecasts(_) => "pair_forecasts",
            Change::PutMqtt(_) => "put_mqtt",
            Change::DeleteMqtt => "delete_mqtt",
            Change::PutListener(_) => "put_listener",
        }
    }
}

/// Apply one change to the connection's current transaction.
///
/// **Does not commit.** The caller owns the transaction, which is what lets the preview and
/// the save be one code path: see the module documentation.
pub async fn apply(conn: &mut SqliteConnection, change: &Change) -> Result<(), ConfigAdminError> {
    match change {
        Change::PutStation(s) => put_station(conn, s).await,
        Change::DeleteStation(key) => {
            // The reference is not a foreign key (its migration has why), so a gauge that
            // consulted this station's thermometer is cleared here.
            exec(
                conn,
                sqlx::query(
                    "UPDATE stations SET snow_reference_temp_station = NULL, \
                     snow_reference_temp_metric = NULL, updated_at = unixepoch() \
                     WHERE snow_reference_temp_station = ?",
                )
                .bind(key),
                "stations",
                "clearing the snow gauges that referenced a station",
            )
            .await?;
            let n = exec(
                conn,
                sqlx::query("DELETE FROM stations WHERE station_key = ?").bind(key),
                "stations",
                "deleting a station",
            )
            .await?;
            missing(n, "weather station", key)
        }
        Change::ClearIngestSecret(key) => {
            let n = exec(
                conn,
                sqlx::query(
                    "UPDATE stations SET ingest_secret_hash = NULL, \
                     updated_at = unixepoch() WHERE station_key = ?",
                )
                .bind(key),
                "stations",
                "clearing a station's protocol secret",
            )
            .await?;
            missing(n, "weather station", key)
        }
        Change::PutWebsite(w) => put_website(conn, w).await,
        Change::DeleteWebsite(id) => {
            let n = exec(
                conn,
                sqlx::query("DELETE FROM website WHERE id = ?").bind(id),
                "website",
                "deleting a website",
            )
            .await?;
            missing(n, "website", &id.to_string())
        }
        Change::RegisterRadar { website, token } => {
            let n = exec(
                conn,
                sqlx::query(
                    "UPDATE website SET radar_enabled = 1, radar_token = ?, \
                     radar_registered_at = unixepoch(), updated_at = unixepoch() \
                     WHERE id = ?",
                )
                .bind(token)
                .bind(website),
                "website",
                "recording a radar registration",
            )
            .await?;
            missing(n, "website", &website.to_string())
        }
        Change::UnregisterRadar(id) => {
            let n = exec(
                conn,
                sqlx::query(
                    "UPDATE website SET radar_enabled = 0, radar_token = '', \
                     radar_registered_at = NULL, updated_at = unixepoch() WHERE id = ?",
                )
                .bind(id),
                "website",
                "withdrawing a radar registration",
            )
            .await?;
            missing(n, "website", &id.to_string())
        }
        Change::PutWeatherDatabase(url) => {
            exec(
                conn,
                sqlx::query(
                    "INSERT INTO weather_database (id, url) VALUES (1, ?) \
                     ON CONFLICT (id) DO UPDATE SET url = excluded.url, \
                     updated_at = unixepoch()",
                )
                .bind(url),
                "weather_database",
                "setting the weather database's URL",
            )
            .await?;
            Ok(())
        }
        Change::DeleteWeatherDatabase => {
            exec(
                conn,
                sqlx::query("DELETE FROM weather_database WHERE id = 1"),
                "weather_database",
                "removing the weather database",
            )
            .await?;
            Ok(())
        }
        Change::PutService(s) => put_service(conn, s).await,
        Change::DeleteService(kind) => {
            // `station_service`'s composite foreign key is `ON DELETE CASCADE`, so the
            // pairings go with the account: "stop sharing with Weather Underground" leaves
            // no pairing pointing at an account that is gone.
            let n = exec(
                conn,
                sqlx::query("DELETE FROM uploader WHERE kind = ?").bind(kind),
                "uploader",
                "deleting an upload service",
            )
            .await?;
            missing(n, "service", kind)
        }
        Change::PutAeris(a) => put_aeris(conn, a).await,
        Change::DeleteAeris => {
            exec(
                conn,
                sqlx::query("DELETE FROM station_service WHERE service = 'aeris'"),
                "station_service",
                "removing the Aeris pairings",
            )
            .await?;
            exec(
                conn,
                sqlx::query("DELETE FROM aeris_account WHERE id = 1"),
                "aeris_account",
                "removing the Aeris account",
            )
            .await?;
            Ok(())
        }
        Change::PairForecasts(stations) => {
            exec(
                conn,
                sqlx::query("DELETE FROM station_service WHERE service = 'aeris'"),
                "station_service",
                "replacing the forecast pairings",
            )
            .await?;
            for key in stations {
                exec(
                    conn,
                    sqlx::query(
                        "INSERT INTO station_service (station_key, service, uploader_id) \
                         VALUES (?, 'aeris', NULL)",
                    )
                    .bind(key),
                    "station_service",
                    "pairing a station with forecasts and alerts",
                )
                .await?;
            }
            Ok(())
        }
        Change::PutMqtt(w) => put_mqtt(conn, w).await,
        Change::DeleteMqtt => {
            exec(
                conn,
                sqlx::query("DELETE FROM mqtt_station"),
                "mqtt_station",
                "removing the MQTT stations",
            )
            .await?;
            exec(
                conn,
                sqlx::query("DELETE FROM mqtt_output WHERE id = 1"),
                "mqtt_output",
                "removing the MQTT output",
            )
            .await?;
            Ok(())
        }
        Change::PutListener(l) => put_listener(conn, l).await,
    }
}

/// `Ok` for a statement that matched a row, [`ConfigAdminError::NoSuchRow`] for one that did
/// not.
///
/// Reported rather than accepted: a `200` for a `DELETE` that deleted nothing tells an
/// operator their change took effect when the row they named does not exist, which is the
/// class of lie W5 §2.1 is about.
fn missing(rows: u64, what: &'static str, id: &str) -> Result<(), ConfigAdminError> {
    if rows == 0 {
        return Err(ConfigAdminError::NoSuchRow {
            what,
            id: id.to_string(),
        });
    }
    Ok(())
}

/// Run one statement, classifying its failure, and report how many rows it touched.
async fn exec<'q>(
    conn: &mut SqliteConnection,
    query: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'q>>,
    table: &'static str,
    what: &'static str,
) -> Result<u64, ConfigAdminError> {
    let done = query
        .execute(&mut *conn)
        .await
        .map_err(|e| classify(table, what, e))?;
    Ok(done.rows_affected())
}

async fn put_station(
    conn: &mut SqliteConnection,
    s: &StationWrite,
) -> Result<(), ConfigAdminError> {
    // The read is one statement for four "keep what is stored" fields, and it is also what
    // decides insert against update below. A failure here is an error rather than an assumed
    // empty row: assuming empty would clear a credential and re-stamp a season adjustment
    // into the current season, which are the two things this read exists to prevent.
    #[allow(clippy::type_complexity)]
    let existing: Option<(
        Option<String>,
        Option<String>,
        Option<f64>,
        Option<i64>,
        (Option<String>, Option<String>),
    )> = sqlx::query(
        "SELECT ingest_secret_hash, transport_auth, snow_season_adjustment_mm, \
             snow_season_adjustment_set_at, snow_reference_temp_station, \
             snow_reference_temp_metric FROM stations WHERE station_key = ?",
    )
    .bind(&s.station_key)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|e| classify("stations", "reading the station being edited", e))?
    .map(|r| {
        (
            r.get("ingest_secret_hash"),
            r.get("transport_auth"),
            r.get("snow_season_adjustment_mm"),
            r.get("snow_season_adjustment_set_at"),
            (
                r.get("snow_reference_temp_station"),
                r.get("snow_reference_temp_metric"),
            ),
        )
    });

    // A credential the form did not retype keeps the stored value. `None` means "not
    // supplied", never "clear it": no endpoint returns a secret to retype (**D-67**), so
    // treating absence as a clear would erase a working credential on every save of the
    // page that holds it. Clearing is an action of its own.
    let (kept_secret, kept_auth, kept_mm, kept_at, kept_reference) =
        existing
            .clone()
            .unwrap_or((None, None, None, None, (None, None)));
    let secret = s.ingest_secret_hash.clone().or(kept_secret);
    let auth = s.transport_auth.clone().or(kept_auth);
    // The same rule, for the same reason, on the field whose stamp decides which season it
    // counts toward. `Keep` against an absent row is no adjustment.
    let adjustment = s.season_adjustment.columns((kept_mm, kept_at));
    // And on the thermometer a gauge's totals consult: a write that does not carry the
    // setting keeps it.
    let (reference_station, reference_metric) = s.snow_reference_temp.columns(kept_reference);

    if existing.is_some() {
        exec(
            conn,
            sqlx::query(
                "UPDATE stations SET name = ?, type = ?, enabled = ?, identity_kind = ?, \
                 presented_key = ?, ingest_secret_hash = ?, latitude = ?, longitude = ?, \
                 altitude_m = ?, timezone = ?, \
                 wind_dir_correction_degrees = ?, snow_base_distance_mm = ?, \
                 snow_season_adjustment_mm = ?, snow_season_adjustment_set_at = ?, \
                 snow_reference_temp_station = ?, snow_reference_temp_metric = ?, \
                 transport_kind = ?, transport_dev = ?, transport_baud = ?, \
                 transport_host = ?, transport_port = ?, transport_url = ?, \
                 transport_method = ?, transport_auth = ?, transport_streaming = ?, \
                 transport_mount = ?, transport_group = ?, transport_topic = ?, \
                 transport_tls_ca_path = ?, transport_tls_cert_path = ?, \
                 transport_tls_key_path = ?, wll_sensor_mapping = ?, \
                 wll_poll_interval_seconds = ?, updated_at = unixepoch() \
                 WHERE station_key = ?",
            )
            .bind(&s.name)
            .bind(&s.kind)
            .bind(s.enabled)
            .bind(&s.identity_kind)
            .bind(&s.presented_key)
            .bind(&secret)
            .bind(s.latitude)
            .bind(s.longitude)
            .bind(s.altitude_m)
            .bind(&s.timezone)
            .bind(s.wind_dir_correction_degrees)
            .bind(s.snow_base_distance_mm)
            .bind(adjustment.0)
            .bind(adjustment.1)
            .bind(&reference_station)
            .bind(&reference_metric)
            .bind(&s.transport_kind)
            .bind(&s.transport_dev)
            .bind(s.transport_baud)
            .bind(&s.transport_host)
            .bind(s.transport_port)
            .bind(&s.transport_url)
            .bind(&s.transport_method)
            .bind(&auth)
            .bind(s.transport_streaming)
            .bind(&s.transport_mount)
            .bind(&s.transport_group)
            .bind(&s.transport_topic)
            .bind(&s.transport_tls_ca_path)
            .bind(&s.transport_tls_cert_path)
            .bind(&s.transport_tls_key_path)
            .bind(&s.wll_sensor_mapping)
            .bind(s.wll_poll_interval_seconds)
            .bind(&s.station_key),
            "stations",
            "updating a station",
        )
        .await?;
        return Ok(());
    }

    // `owning_node_id` is `NOT NULL CHECK (length(...) = 16)` and has no default, so an
    // insert needs one. A node that has never started has no identity to put there, which
    // is a refusal naming the cause rather than a constraint violation naming a column.
    let owner = s
        .owning_node_id
        .as_ref()
        .ok_or_else(|| ConfigAdminError::NoSuchRow {
            what: "node identity, which a new station needs an owner from",
            id: s.station_key.clone(),
        })?;
    exec(
        conn,
        sqlx::query(
            // `id` is bound rather than omitted, and a NULL means "choose one": SQLite
            // assigns `rowid` for a NULL `INTEGER PRIMARY KEY`, which is what makes one
            // statement serve both an ordinary create and `restore`'s replay of a row whose
            // surrogate id reaches the frozen contract.
            "INSERT INTO stations (id, station_key, owning_node_id, name, type, enabled, \
             identity_kind, presented_key, ingest_secret_hash, latitude, longitude, \
             altitude_m, timezone, wind_dir_correction_degrees, \
             snow_base_distance_mm, snow_season_adjustment_mm, \
             snow_season_adjustment_set_at, snow_reference_temp_station, \
             snow_reference_temp_metric, transport_kind, transport_dev, transport_baud, \
             transport_host, transport_port, transport_url, transport_method, \
             transport_auth, transport_streaming, transport_mount, transport_group, \
             transport_topic, transport_tls_ca_path, transport_tls_cert_path, \
             transport_tls_key_path, wll_sensor_mapping, wll_poll_interval_seconds) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, \
             ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(s.id)
        .bind(&s.station_key)
        .bind(owner)
        .bind(&s.name)
        .bind(&s.kind)
        .bind(s.enabled)
        .bind(&s.identity_kind)
        .bind(&s.presented_key)
        .bind(&secret)
        .bind(s.latitude)
        .bind(s.longitude)
        .bind(s.altitude_m)
        .bind(&s.timezone)
        .bind(s.wind_dir_correction_degrees)
        .bind(s.snow_base_distance_mm)
        .bind(adjustment.0)
        .bind(adjustment.1)
        .bind(&reference_station)
        .bind(&reference_metric)
        .bind(&s.transport_kind)
        .bind(&s.transport_dev)
        .bind(s.transport_baud)
        .bind(&s.transport_host)
        .bind(s.transport_port)
        .bind(&s.transport_url)
        .bind(&s.transport_method)
        .bind(&auth)
        .bind(s.transport_streaming)
        .bind(&s.transport_mount)
        .bind(&s.transport_group)
        .bind(&s.transport_topic)
        .bind(&s.transport_tls_ca_path)
        .bind(&s.transport_tls_cert_path)
        .bind(&s.transport_tls_key_path)
        .bind(&s.wll_sensor_mapping)
        .bind(s.wll_poll_interval_seconds),
        "stations",
        "adding a station",
    )
    .await?;
    Ok(())
}

async fn put_website(
    conn: &mut SqliteConnection,
    w: &WebsiteWrite,
) -> Result<(), ConfigAdminError> {
    // An explicit id is an upsert, for the reason the field's own documentation gives. The
    // column list names `id` so the one statement serves both, and `ON CONFLICT (id)` is
    // what makes the replay idempotent against a row the delete did not reach.
    match w.id {
        Some(id) => {
            exec(
                conn,
                sqlx::query(
                    "INSERT INTO website (id, name, hostname, page_title, \
                     about_station_html, primary_station_key, snow_enabled, \
                     snow_station_key, air_quality_enabled, air_quality_station_key, \
                     is_portal, apple_app_id, tls_cert_path, tls_key_path, is_default_tls, \
                     unit_preset, unit_temperature, unit_speed, unit_pressure, unit_rain, \
                     unit_snow, unit_distance, json_api_key) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
                     ON CONFLICT (id) DO UPDATE SET name = excluded.name, \
                     hostname = excluded.hostname, page_title = excluded.page_title, \
                     about_station_html = excluded.about_station_html, \
                     primary_station_key = excluded.primary_station_key, \
                     snow_enabled = excluded.snow_enabled, \
                     snow_station_key = excluded.snow_station_key, \
                     air_quality_enabled = excluded.air_quality_enabled, \
                     air_quality_station_key = excluded.air_quality_station_key, \
                     is_portal = excluded.is_portal, \
                     apple_app_id = excluded.apple_app_id, \
                     tls_cert_path = excluded.tls_cert_path, \
                     tls_key_path = excluded.tls_key_path, \
                     is_default_tls = excluded.is_default_tls, \
                     unit_preset = excluded.unit_preset, \
                     unit_temperature = excluded.unit_temperature, \
                     unit_speed = excluded.unit_speed, \
                     unit_pressure = excluded.unit_pressure, \
                     unit_rain = excluded.unit_rain, \
                     unit_snow = excluded.unit_snow, \
                     unit_distance = excluded.unit_distance, \
                     json_api_key = excluded.json_api_key, \
                     updated_at = unixepoch()",
                )
                .bind(id)
                .bind(&w.name)
                .bind(&w.hostname)
                .bind(&w.page_title)
                .bind(&w.about_station_html)
                .bind(&w.primary_station_key)
                .bind(w.snow_enabled)
                .bind(&w.snow_station_key)
                .bind(w.air_quality_enabled)
                .bind(&w.air_quality_station_key)
                .bind(w.is_portal)
                .bind(&w.apple_app_id)
                .bind(&w.tls_cert_path)
                .bind(&w.tls_key_path)
                .bind(w.is_default_tls)
                .bind(&w.units.preset)
                .bind(&w.units.temperature)
                .bind(&w.units.speed)
                .bind(&w.units.pressure)
                .bind(&w.units.rain)
                .bind(&w.units.snow)
                .bind(&w.units.distance)
                .bind(&w.json_api_key),
                "website",
                "writing a website",
            )
            .await?;
            Ok(())
        }
        None => {
            exec(
                conn,
                sqlx::query(
                    "INSERT INTO website (name, hostname, page_title, about_station_html, \
                     primary_station_key, snow_enabled, snow_station_key, \
                     air_quality_enabled, air_quality_station_key, is_portal, \
                     apple_app_id, tls_cert_path, tls_key_path, is_default_tls, \
                     unit_preset, unit_temperature, unit_speed, unit_pressure, unit_rain, \
                     unit_snow, unit_distance, json_api_key) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(&w.name)
                .bind(&w.hostname)
                .bind(&w.page_title)
                .bind(&w.about_station_html)
                .bind(&w.primary_station_key)
                .bind(w.snow_enabled)
                .bind(&w.snow_station_key)
                .bind(w.air_quality_enabled)
                .bind(&w.air_quality_station_key)
                .bind(w.is_portal)
                .bind(&w.apple_app_id)
                .bind(&w.tls_cert_path)
                .bind(&w.tls_key_path)
                .bind(w.is_default_tls)
                .bind(&w.units.preset)
                .bind(&w.units.temperature)
                .bind(&w.units.speed)
                .bind(&w.units.pressure)
                .bind(&w.units.rain)
                .bind(&w.units.snow)
                .bind(&w.units.distance)
                .bind(&w.json_api_key),
                "website",
                "adding a website",
            )
            .await?;
            Ok(())
        }
    }
}

async fn put_service(
    conn: &mut SqliteConnection,
    s: &ServiceWrite,
) -> Result<(), ConfigAdminError> {
    let existing: Option<i64> = sqlx::query("SELECT id FROM uploader WHERE kind = ?")
        .bind(&s.kind)
        .fetch_optional(&mut *conn)
        .await
        .map_err(|e| classify("uploader", "reading the service being edited", e))?
        .map(|r| r.get("id"));

    let id = match existing {
        Some(id) => {
            exec(
                conn,
                sqlx::query(
                    "UPDATE uploader SET name = ?, enabled = ?, interval_seconds = ?, \
                     api_endpoint = ?, aprs_symbol_table = ?, aprs_symbol_code = ?, aprs_comment = ?, \
                     aprs_server = ?, aprs_transport = ?, aprs_kiss_serial_device = ?, \
                     aprs_kiss_serial_baud = ?, aprs_kiss_tcp_address = ?, \
                     aprs_kiss_path = ?, aprs_kiss_destination = ?, \
                     updated_at = unixepoch() WHERE id = ?",
                )
                .bind(&s.name)
                .bind(s.enabled)
                .bind(s.interval_seconds)
                .bind(&s.api_endpoint)
                .bind(&s.aprs_symbol_table)
                .bind(&s.aprs_symbol_code)
                .bind(&s.aprs_comment)
                .bind(&s.aprs_server)
                .bind(&s.aprs_transport)
                .bind(&s.aprs_kiss_serial_device)
                .bind(s.aprs_kiss_serial_baud)
                .bind(&s.aprs_kiss_tcp_address)
                .bind(&s.aprs_kiss_path)
                .bind(&s.aprs_kiss_destination)
                .bind(id),
                "uploader",
                "updating an upload service",
            )
            .await?;
            id
        }
        None => {
            let row = sqlx::query(
                "INSERT INTO uploader (id, kind, name, enabled, interval_seconds, \
                 api_endpoint, aprs_symbol_table, \
                 aprs_symbol_code, aprs_comment, aprs_server, aprs_transport, \
                 aprs_kiss_serial_device, aprs_kiss_serial_baud, aprs_kiss_tcp_address, \
                 aprs_kiss_path, aprs_kiss_destination) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
                 RETURNING id",
            )
            .bind(s.id)
            .bind(&s.kind)
            .bind(&s.name)
            .bind(s.enabled)
            .bind(s.interval_seconds)
            .bind(&s.api_endpoint)
            .bind(&s.aprs_symbol_table)
            .bind(&s.aprs_symbol_code)
            .bind(&s.aprs_comment)
            .bind(&s.aprs_server)
            .bind(&s.aprs_transport)
            .bind(&s.aprs_kiss_serial_device)
            .bind(s.aprs_kiss_serial_baud)
            .bind(&s.aprs_kiss_tcp_address)
            .bind(&s.aprs_kiss_path)
            .bind(&s.aprs_kiss_destination)
            .fetch_one(&mut *conn)
            .await
            .map_err(|e| classify("uploader", "adding an upload service", e))?;
            row.get("id")
        }
    };

    // Read before the delete below, which is what makes "blank keeps the stored key" work.
    let kept: std::collections::HashMap<String, String> = sqlx::query(
        "SELECT station_key, remote_station_key FROM station_service \
         WHERE service = ? AND remote_station_key IS NOT NULL",
    )
    .bind(&s.kind)
    .fetch_all(&mut *conn)
    .await
    .map_err(|e| classify("station_service", "reading the stored station keys", e))?
    .into_iter()
    .map(|r| (r.get("station_key"), r.get("remote_station_key")))
    .collect();

    // The pairing set is replaced rather than merged, for the reason
    // `ServiceWrite::pairings` gives: a delete-then-insert inside the transaction is one
    // state change from the supervisor's point of view, because it never sees the middle.
    exec(
        conn,
        sqlx::query("DELETE FROM station_service WHERE service = ?").bind(&s.kind),
        "station_service",
        "replacing a service's stations",
    )
    .await?;
    for p in &s.pairings {
        exec(
            conn,
            sqlx::query(
                "INSERT INTO station_service (station_key, service, uploader_id, \
                 remote_station_id, remote_station_key) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(&p.station_key)
            .bind(&s.kind)
            .bind(id)
            .bind(&p.remote_station_id)
            .bind(
                p.remote_station_key
                    .clone()
                    .filter(|k| !k.is_empty())
                    .or_else(|| kept.get(&p.station_key).cloned()),
            ),
            "station_service",
            "pairing a station with a service",
        )
        .await?;
    }
    Ok(())
}

async fn read_mqtt(conn: &mut SqliteConnection) -> Result<Option<MqttWrite>, ConfigAdminError> {
    let Some(r) = sqlx::query(
        "SELECT enabled, host, port, tls, username, password, interval_seconds, \
         stale_after_seconds, all_stations, topic_prefix, discovery_prefix \
         FROM mqtt_output WHERE id = 1",
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(|e| classify("mqtt_output", "reading the MQTT output", e))?
    else {
        return Ok(None);
    };
    let stations: Vec<String> =
        sqlx::query_scalar("SELECT station_key FROM mqtt_station ORDER BY station_key")
            .fetch_all(&mut *conn)
            .await
            .map_err(|e| classify("mqtt_station", "reading the MQTT stations", e))?;
    Ok(Some(MqttWrite {
        enabled: r.get::<i64, _>("enabled") != 0,
        host: r.get("host"),
        port: r.get("port"),
        tls: r.get::<i64, _>("tls") != 0,
        username: r.get("username"),
        password: r.get("password"),
        interval_seconds: r.get("interval_seconds"),
        stale_after_seconds: r.get("stale_after_seconds"),
        all_stations: r.get::<i64, _>("all_stations") != 0,
        stations,
        topic_prefix: r.get("topic_prefix"),
        discovery_prefix: r.get("discovery_prefix"),
    }))
}

async fn put_mqtt(conn: &mut SqliteConnection, w: &MqttWrite) -> Result<(), ConfigAdminError> {
    let kept = read_mqtt(conn).await?.and_then(|stored| stored.password);
    let password = if w.username.is_some() {
        w.password.clone().or(kept)
    } else {
        None
    };
    exec(
        conn,
        sqlx::query(
            "INSERT INTO mqtt_output (id, enabled, host, port, tls, username, password, \
             interval_seconds, stale_after_seconds, all_stations, topic_prefix, discovery_prefix) \
             VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT (id) DO UPDATE SET enabled = excluded.enabled, host = excluded.host, \
             port = excluded.port, tls = excluded.tls, username = excluded.username, \
             password = excluded.password, interval_seconds = excluded.interval_seconds, \
             stale_after_seconds = excluded.stale_after_seconds, \
             all_stations = excluded.all_stations, topic_prefix = excluded.topic_prefix, \
             discovery_prefix = excluded.discovery_prefix, updated_at = unixepoch()",
        )
        .bind(w.enabled)
        .bind(&w.host)
        .bind(w.port)
        .bind(w.tls)
        .bind(&w.username)
        .bind(&password)
        .bind(w.interval_seconds)
        .bind(w.stale_after_seconds)
        .bind(w.all_stations)
        .bind(&w.topic_prefix)
        .bind(&w.discovery_prefix),
        "mqtt_output",
        "saving the MQTT output",
    )
    .await?;
    exec(
        conn,
        sqlx::query("DELETE FROM mqtt_station"),
        "mqtt_station",
        "replacing the MQTT stations",
    )
    .await?;
    for key in &w.stations {
        exec(
            conn,
            sqlx::query("INSERT INTO mqtt_station (station_key) VALUES (?)").bind(key),
            "mqtt_station",
            "choosing a station for MQTT",
        )
        .await?;
    }
    Ok(())
}

async fn put_aeris(conn: &mut SqliteConnection, a: &AerisWrite) -> Result<(), ConfigAdminError> {
    let kept: Option<String> = sqlx::query("SELECT client_secret FROM aeris_account WHERE id = 1")
        .fetch_optional(&mut *conn)
        .await
        .map_err(|e| classify("aeris_account", "reading the Aeris account", e))?
        .and_then(|r| r.get("client_secret"));
    let secret = a.client_secret.clone().or(kept);

    exec(
        conn,
        sqlx::query(
            "INSERT INTO aeris_account (id, enabled, client_id, client_secret, \
             api_endpoint, refresh_interval_seconds) VALUES (1, ?, ?, ?, ?, ?) \
             ON CONFLICT (id) DO UPDATE SET enabled = excluded.enabled, \
             client_id = excluded.client_id, client_secret = excluded.client_secret, \
             api_endpoint = excluded.api_endpoint, \
             refresh_interval_seconds = excluded.refresh_interval_seconds, \
             updated_at = unixepoch()",
        )
        .bind(a.enabled)
        .bind(&a.client_id)
        .bind(&secret)
        .bind(&a.api_endpoint)
        .bind(a.refresh_interval_seconds),
        "aeris_account",
        "setting the Aeris account",
    )
    .await?;

    exec(
        conn,
        sqlx::query("DELETE FROM station_service WHERE service = 'aeris'"),
        "station_service",
        "replacing the Aeris pairings",
    )
    .await?;
    for key in &a.stations {
        exec(
            conn,
            sqlx::query(
                "INSERT INTO station_service (station_key, service, uploader_id) \
                 VALUES (?, 'aeris', NULL)",
            )
            .bind(key),
            "station_service",
            "pairing a station with forecasts and alerts",
        )
        .await?;
    }
    Ok(())
}

async fn put_listener(
    conn: &mut SqliteConnection,
    l: &ListenerWrite,
) -> Result<(), ConfigAdminError> {
    let n = exec(
        conn,
        sqlx::query(
            "UPDATE listener SET listen_addr = ?, http_port = ?, https_port = ?, \
             grpc_port = ?, management_listen_addr = ?, management_port = ?, \
             management_tls_cert_path = ?, management_tls_key_path = ?, \
             updated_at = unixepoch() WHERE id = 1",
        )
        .bind(&l.listen_addr)
        .bind(l.http_port)
        .bind(l.https_port)
        .bind(l.grpc_port)
        .bind(&l.management_listen_addr)
        .bind(l.management_port)
        .bind(&l.management_tls_cert_path)
        .bind(&l.management_tls_key_path),
        "listener",
        "updating the listener",
    )
    .await?;
    // The `listener` row is seeded by the first migration and `CHECK (id = 1)` makes a
    // second one unrepresentable, so zero rows means the row this whole process binds from
    // is missing -- which is worth a refusal rather than a `200` and a bumped generation.
    missing(n, "listener configuration", "1")
}

// ---------------------------------------------------------------------------------------
// One step back
//
// W5 §2.4's **Undo save** is "a real action, not a hope": because every write has a
// generation, the server keeps the previous committed configuration and restores it. The
// scope is deliberately small -- one step, offered only on the failure banner -- and full
// configuration history is OQ-W5-5.
//
// # Why the previous configuration is kept as a replayable snapshot rather than as an
// # inverse change
//
// The obvious implementation is to compute each change's inverse: the opposite of
// `PutStation` is `PutStation(the row as it was)`, and the opposite of `DeleteStation` is
// the row plus its pairings. It is also the one that quietly goes wrong, in two ways that
// no test of the forward direction can see.
//
// First, **a credential has no inverse through the write path.** `Change::PutStation`
// treats `None` as "keep what is stored", which is the right rule for a form -- no response
// returns a secret to retype (D-67) -- and it means the inverse of overwriting a secret is
// not expressible as a `Change` unless the OLD hash is captured. Second, **a delete
// cascades**: dropping a station takes its `station_service` rows with it and NULLs three
// `website` columns, so the inverse of one `DeleteStation` is a row, a set of pairings and
// up to three website updates. Each inverse is a separate thing to get right, and they are
// only exercised by the undo path.
//
// A snapshot has one shape for every change, and the forward path is what replays it. The
// surrogate ids travel with it, because `stations.id` and `website.id` reach the FROZEN
// contract -- a revert that renumbered them would change what `/stationinfo` means.
// ---------------------------------------------------------------------------------------

/// Every configurable row, as the changes that would recreate it.
///
/// Read inside the caller's transaction, so a snapshot taken immediately before a write is
/// the configuration that write replaces -- not a configuration some other connection
/// committed in between.
///
/// **`node` is not here**, and that is not an omission: the node's identity, time zone and
/// spool are not editable through the management API (W5 §1.4 moves what is editable to
/// `System → Advanced`, and the identity is minted once), so a revert has nothing to put
/// back. `listener` *is* here, because its ports are editable.
pub async fn snapshot(conn: &mut SqliteConnection) -> Result<Vec<Change>, ConfigAdminError> {
    let mut out: Vec<Change> = Vec::new();

    // Stations first: `website.primary_station_key`, `website.snow_station_key`,
    // `website.air_quality_station_key` and `station_service.station_key` all reference
    // them, so a replay in any other order fails a foreign key.
    let rows = sqlx::query(
        "SELECT id, station_key, owning_node_id, name, type, enabled, identity_kind, \
                presented_key, ingest_secret_hash, latitude, longitude, altitude_m, \
                timezone, wind_dir_correction_degrees, \
                snow_base_distance_mm, snow_season_adjustment_mm, \
                snow_season_adjustment_set_at, snow_reference_temp_station, \
                snow_reference_temp_metric, transport_kind, transport_dev, \
                transport_baud, \
                transport_host, transport_port, transport_url, transport_method, \
                transport_auth, transport_streaming, transport_mount, transport_group, \
                transport_topic, transport_tls_ca_path, transport_tls_cert_path, \
                transport_tls_key_path, wll_sensor_mapping, wll_poll_interval_seconds \
         FROM stations ORDER BY id",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(|e| classify("stations", "snapshotting the stations", e))?;
    for r in rows {
        out.push(Change::PutStation(StationWrite {
            id: Some(r.get("id")),
            station_key: r.get("station_key"),
            owning_node_id: Some(r.get("owning_node_id")),
            name: r.get("name"),
            kind: r.get("type"),
            enabled: r.get("enabled"),
            identity_kind: r.get("identity_kind"),
            presented_key: r.get("presented_key"),
            ingest_secret_hash: r.get("ingest_secret_hash"),
            latitude: r.get("latitude"),
            longitude: r.get("longitude"),
            altitude_m: r.get("altitude_m"),
            timezone: r.get("timezone"),
            wind_dir_correction_degrees: r.get("wind_dir_correction_degrees"),
            snow_base_distance_mm: r.get("snow_base_distance_mm"),
            // A row read back for a backup carries the stored pair verbatim, so that
            // `restore` writes the season it was entered for and not the season the
            // restore happens in. A half-written pair cannot exist (`columns`), and is
            // `Clear` here rather than a panic if one ever does.
            season_adjustment: match (
                r.get("snow_season_adjustment_mm"),
                r.get("snow_season_adjustment_set_at"),
            ) {
                (Some(amount_mm), Some(set_at)) => SeasonAdjustmentWrite::Set { amount_mm, set_at },
                _ => SeasonAdjustmentWrite::Clear,
            },
            // Verbatim, like the adjustment above: a restore puts back what was stored,
            // including "none".
            snow_reference_temp: ReferenceTempWrite::Set(
                r.get::<Option<String>, _>("snow_reference_temp_station")
                    .zip(r.get::<Option<String>, _>("snow_reference_temp_metric")),
            ),
            transport_kind: r.get("transport_kind"),
            transport_dev: r.get("transport_dev"),
            transport_baud: r.get("transport_baud"),
            transport_host: r.get("transport_host"),
            transport_port: r.get("transport_port"),
            transport_url: r.get("transport_url"),
            transport_method: r.get("transport_method"),
            transport_auth: r.get("transport_auth"),
            transport_streaming: r.get("transport_streaming"),
            transport_mount: r.get("transport_mount"),
            transport_group: r.get("transport_group"),
            transport_topic: r.get("transport_topic"),
            transport_tls_ca_path: r.get("transport_tls_ca_path"),
            transport_tls_cert_path: r.get("transport_tls_cert_path"),
            transport_tls_key_path: r.get("transport_tls_key_path"),
            wll_sensor_mapping: r.get("wll_sensor_mapping"),
            wll_poll_interval_seconds: r.get("wll_poll_interval_seconds"),
        }));
    }

    let rows = sqlx::query(
        "SELECT id, name, hostname, page_title, about_station_html, primary_station_key, \
                snow_enabled, snow_station_key, air_quality_enabled, \
                air_quality_station_key, is_portal, apple_app_id, radar_enabled, \
                radar_token, tls_cert_path, tls_key_path, is_default_tls, \
                unit_preset, unit_temperature, unit_speed, unit_pressure, unit_rain, \
                unit_snow, unit_distance, json_api_key \
         FROM website ORDER BY id",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(|e| classify("website", "snapshotting the websites", e))?;
    for r in rows {
        let id: i64 = r.get("id");
        out.push(Change::PutWebsite(WebsiteWrite {
            id: Some(id),
            name: r.get("name"),
            hostname: r.get("hostname"),
            page_title: r.get("page_title"),
            about_station_html: r.get("about_station_html"),
            primary_station_key: r.get("primary_station_key"),
            snow_enabled: r.get("snow_enabled"),
            snow_station_key: r.get("snow_station_key"),
            air_quality_enabled: r.get("air_quality_enabled"),
            air_quality_station_key: r.get("air_quality_station_key"),
            is_portal: r.get("is_portal"),
            json_api_key: r.get("json_api_key"),
            apple_app_id: r.get("apple_app_id"),
            tls_cert_path: r.get("tls_cert_path"),
            tls_key_path: r.get("tls_key_path"),
            is_default_tls: r.get("is_default_tls"),
            units: crate::config_db::WebsiteUnits::from_row(&r),
        }));
        // The radar registration is write-only and is not a column `PutWebsite` carries
        // (W5 §1.5), so it is replayed as the action that set it. `radar_registered_at` is
        // re-stamped rather than preserved: the moment on the screen is "registered on",
        // and a revert *is* a registration as far as this node is concerned.
        let token: String = r.get("radar_token");
        if !token.is_empty() {
            out.push(Change::RegisterRadar { website: id, token });
        }
    }

    // `uploader` before `station_service`, which `PutService` carries: the pairing's
    // composite foreign key names both the id and the kind.
    let rows = sqlx::query(
        "SELECT id, kind, name, enabled, interval_seconds, api_endpoint, \
                aprs_symbol_table, aprs_symbol_code, aprs_comment, \
                aprs_server, aprs_transport, aprs_kiss_serial_device, \
                aprs_kiss_serial_baud, aprs_kiss_tcp_address, aprs_kiss_path, \
                aprs_kiss_destination \
         FROM uploader ORDER BY id",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(|e| classify("uploader", "snapshotting the upload services", e))?;
    for r in rows {
        let kind: String = r.get("kind");
        // **By `uploader_id` as well as by service.** `uploader.kind` is not unique -- only
        // `name` is -- so a configuration with two accounts of one kind (which `plan()`
        // refuses at boot, but whose rows exist) would otherwise give every account the
        // union of the pairings, and a snapshot-and-replay would collapse them.
        let id: i64 = r.get("id");
        let pairings = sqlx::query(
            "SELECT station_key, remote_station_id, remote_station_key FROM station_service \
             WHERE service = ? AND uploader_id = ? ORDER BY station_key",
        )
        .bind(&kind)
        .bind(id)
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| classify("station_service", "snapshotting a service's stations", e))?;
        out.push(Change::PutService(ServiceWrite {
            id: Some(id),
            kind,
            name: r.get("name"),
            enabled: r.get("enabled"),
            interval_seconds: r.get("interval_seconds"),
            api_endpoint: r.get("api_endpoint"),
            aprs_symbol_table: r.get("aprs_symbol_table"),
            aprs_symbol_code: r.get("aprs_symbol_code"),
            aprs_comment: r.get("aprs_comment"),
            aprs_server: r.get("aprs_server"),
            aprs_transport: r.get("aprs_transport"),
            aprs_kiss_serial_device: r.get("aprs_kiss_serial_device"),
            aprs_kiss_serial_baud: r.get("aprs_kiss_serial_baud"),
            aprs_kiss_tcp_address: r.get("aprs_kiss_tcp_address"),
            aprs_kiss_path: r.get("aprs_kiss_path"),
            aprs_kiss_destination: r.get("aprs_kiss_destination"),
            pairings: pairings
                .into_iter()
                .map(|p| Pairing {
                    station_key: p.get("station_key"),
                    remote_station_id: p.get("remote_station_id"),
                    // As stored: a `Some` always wins over the keep rule, and a `None`
                    // pairing had no key to keep.
                    remote_station_key: p.get("remote_station_key"),
                })
                .collect(),
        }));
    }

    let aeris = sqlx::query(
        "SELECT enabled, client_id, client_secret, api_endpoint, refresh_interval_seconds \
         FROM aeris_account WHERE id = 1",
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(|e| classify("aeris_account", "snapshotting the forecast account", e))?;
    // The pairings are read **whether or not there is an account row**. `station_service`
    // has no foreign key to `aeris_account` -- the pairing carries no `uploader_id` by
    // design, because Aeris is not an uploader -- so rows with `service = 'aeris'` and no
    // account are representable. `restore` deletes them with everything else, so a snapshot
    // that skipped them would lose which stations were paired every time an operator
    // reverted on a node that had not finished configuring forecasts.
    let stations: Vec<String> = sqlx::query(
        "SELECT station_key FROM station_service WHERE service = 'aeris' \
         ORDER BY station_key",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(|e| classify("station_service", "snapshotting the forecast stations", e))?
    .into_iter()
    .map(|s| s.get("station_key"))
    .collect();
    match aeris {
        Some(r) => out.push(Change::PutAeris(AerisWrite {
            enabled: r.get("enabled"),
            client_id: r.get("client_id"),
            client_secret: r.get("client_secret"),
            api_endpoint: r.get("api_endpoint"),
            refresh_interval_seconds: r.get("refresh_interval_seconds"),
            stations,
        })),
        // No account, but pairings: replayed as the pairings alone, which `PutAeris` would
        // turn into an account row that was never there.
        None if !stations.is_empty() => out.push(Change::PairForecasts(stations)),
        None => {}
    }

    let db = sqlx::query("SELECT url FROM weather_database WHERE id = 1")
        .fetch_optional(&mut *conn)
        .await
        .map_err(|e| classify("weather_database", "snapshotting the weather database", e))?;
    if let Some(r) = db {
        out.push(Change::PutWeatherDatabase(r.get("url")));
    }

    let l = sqlx::query(
        "SELECT listen_addr, http_port, https_port, grpc_port, management_listen_addr, \
                management_port, management_tls_cert_path, management_tls_key_path \
         FROM listener WHERE id = 1",
    )
    .fetch_one(&mut *conn)
    .await
    .map_err(|e| classify("listener", "snapshotting the listener", e))?;
    out.push(Change::PutListener(ListenerWrite {
        listen_addr: l.get("listen_addr"),
        http_port: l.get("http_port"),
        https_port: l.get("https_port"),
        grpc_port: l.get("grpc_port"),
        management_listen_addr: l.get("management_listen_addr"),
        management_port: l.get("management_port"),
        management_tls_cert_path: l.get("management_tls_cert_path"),
        management_tls_key_path: l.get("management_tls_key_path"),
    }));

    // Last, so its stations already exist when a restore replays it.
    if let Some(w) = read_mqtt(conn).await? {
        out.push(Change::PutMqtt(w));
    }

    Ok(out)
}

/// Put a [`snapshot`] back, in the caller's transaction.
///
/// Clears every table the snapshot covers and replays it through [`apply`], so the restore
/// path and the save path are the same statements. The clear is why this is not simply "run
/// the changes": a row that exists now and did not exist then has to go, and no forward
/// change says so.
///
/// **`DELETE FROM stations` cascades**, which is what makes one statement enough: the
/// `station_service` pairings go with it and the three `website` references are set to NULL.
/// The replay then puts all of them back, which is why the order below is stations, then
/// websites, then services.
pub async fn restore(
    conn: &mut SqliteConnection,
    snapshot: &[Change],
) -> Result<(), ConfigAdminError> {
    for (table, what) in [
        ("station_service", "clearing the service pairings"),
        ("mqtt_station", "clearing the MQTT stations"),
        ("uploader", "clearing the upload services"),
        ("aeris_account", "clearing the forecast account"),
        ("mqtt_output", "clearing the MQTT output"),
        ("website", "clearing the websites"),
        ("stations", "clearing the stations"),
        ("weather_database", "clearing the weather database"),
    ] {
        exec(
            conn,
            sqlx::query(&format!("DELETE FROM {table}")),
            table,
            what,
        )
        .await?;
    }
    for change in snapshot {
        apply(conn, change).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    /// **Both columns or neither, and the three cases of a write.** A half-written pair is
    /// stored as none: the amount has no season to belong to without the instant, and the
    /// instant means nothing without an amount. SQLite cannot express that as a `CHECK`
    /// added by `ALTER TABLE`, so it holds here — and this is the test that says so,
    /// because the four `bind` sites would otherwise be free to drift.
    #[test]
    fn the_three_season_adjustment_writes_and_the_pairing() {
        let stored = (Some(304.8), Some(1_763_000_000));

        // `Keep` is the shape of every edit to an unrelated field, and the one case the
        // stamp's correctness rests on: it does not move.
        assert_eq!(
            SeasonAdjustmentWrite::Keep.columns(stored),
            stored,
            "an unrelated edit leaves the amount and its season alone"
        );
        assert_eq!(
            SeasonAdjustmentWrite::Keep.columns((None, None)),
            (None, None),
            "and on an insert there is nothing to keep"
        );

        assert_eq!(
            SeasonAdjustmentWrite::Clear.columns(stored),
            (None, None),
            "emptying the box clears the season with it"
        );

        // The operator entering the **same amount** in a later season: the stamp is the
        // submitted one, so the correction counts toward the season they are in now. This
        // is the case a stored-value comparison gets wrong.
        assert_eq!(
            SeasonAdjustmentWrite::Set {
                amount_mm: 304.8,
                set_at: 1_795_000_000,
            }
            .columns(stored),
            (Some(304.8), Some(1_795_000_000)),
            "the same amount entered again is entered again"
        );

        // The pairing, against a row that somehow holds half of one.
        assert_eq!(
            SeasonAdjustmentWrite::Keep.columns((Some(304.8), None)),
            (None, None),
            "an amount with no instant"
        );
        assert_eq!(
            SeasonAdjustmentWrite::Keep.columns((None, Some(1_763_000_000))),
            (None, None),
            "an instant with no amount"
        );
    }
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A scratch directory per test, removed on drop. The same twenty lines as
    /// `config_db`'s, for the reason its own comment gives: not needing `tempfile` is
    /// better than being permitted it.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "mw-config-admin-{}-{tag}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).expect("scratch directory");
            Self(dir)
        }

        fn db(&self) -> PathBuf {
            self.0.join("config.db")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn a_station(correction: i64) -> StationWrite {
        StationWrite {
            station_key: "csi".into(),
            name: "CSI".into(),
            kind: "campbellscientific".into(),
            enabled: true,
            owning_node_id: Some(vec![7u8; 16]),
            identity_kind: "fixed".into(),
            // The schema's CHECK ties the two: a station that is not identified by its own
            // registration has to name a transport. `tcp_out` with a host and a port is the
            // Campbell station's own shape, over the ser2net bridge M5-1a measured.
            transport_kind: Some("tcp_out".into()),
            transport_host: Some("127.0.0.1".into()),
            transport_port: Some(7001),
            wind_dir_correction_degrees: correction,
            ..Default::default()
        }
    }

    /// The correction a round trip reports for `csi`.
    fn stored_correction(changes: &[Change]) -> i64 {
        changes
            .iter()
            .find_map(|c| match c {
                Change::PutStation(s) if s.station_key == "csi" => {
                    Some(s.wind_dir_correction_degrees)
                }
                _ => None,
            })
            .expect("the station this test wrote")
    }

    /// A non-zero wind-direction correction survives a write and a read.
    ///
    /// Every other test of this column uses **zero**, which is the value a dropped binding
    /// also produces -- so an `UPDATE` that stopped naming the column, or a `SELECT` that
    /// stopped reading it, would pass all of them. The calibration is not cosmetic: the
    /// vane is bolted to a mast that is not aligned to north, so a station with the wrong
    /// correction reports a wind direction that is wrong by a constant and no downstream
    /// check can tell. Measured on the Campbell station on 2026-11-13, where the Go
    /// configuration's `-94` against this side's `0` made `winddir` differ on 100% of
    /// readings and `windd` on 100% of `/span` buckets.
    #[tokio::test]
    async fn a_wind_direction_correction_survives_a_write_and_a_read() {
        let scratch = Scratch::new("wind-dir-correction");
        let pool = crate::config_db::open_and_migrate(&scratch.db())
            .await
            .expect("the configuration schema applies");
        let mut conn = pool.acquire().await.expect("a connection");

        apply(&mut conn, &Change::PutStation(a_station(-94)))
            .await
            .expect("a station with a correction is accepted");
        assert_eq!(
            stored_correction(&snapshot(&mut conn).await.expect("snapshot")),
            -94
        );

        // An edit changes it, rather than the insert being the only path that writes it:
        // 266 is the same rotation the other way round, and the column's CHECK admits both.
        apply(&mut conn, &Change::PutStation(a_station(266)))
            .await
            .expect("an edit is accepted");
        assert_eq!(
            stored_correction(&snapshot(&mut conn).await.expect("snapshot")),
            266
        );

        // And clearing it clears it. `0` is the column's default, so this is the one case an
        // update that silently did nothing would be indistinguishable from -- which is why it
        // is asserted after a non-zero value rather than from a fresh row.
        apply(&mut conn, &Change::PutStation(a_station(0)))
            .await
            .expect("clearing is accepted");
        assert_eq!(
            stored_correction(&snapshot(&mut conn).await.expect("snapshot")),
            0
        );
    }

    /// The reference thermometer a round trip reports for one station.
    fn stored_reference(changes: &[Change], key: &str) -> Option<(String, String)> {
        changes
            .iter()
            .find_map(|c| match c {
                Change::PutStation(s) if s.station_key == key => {
                    Some(match &s.snow_reference_temp {
                        ReferenceTempWrite::Set(pair) => pair.clone(),
                        ReferenceTempWrite::Keep => panic!("a snapshot states the setting"),
                    })
                }
                _ => None,
            })
            .expect("the station this test wrote")
    }

    /// A gauge's reference thermometer survives a write, an edit and a read, and deleting
    /// the station it names clears it: the reference is not a foreign key, so nothing else
    /// would.
    #[tokio::test]
    async fn deleting_a_station_clears_the_gauges_that_referenced_its_thermometer() {
        let scratch = Scratch::new("snow-reference-temp");
        let pool = crate::config_db::open_and_migrate(&scratch.db())
            .await
            .expect("the configuration schema applies");
        let mut conn = pool.acquire().await.expect("a connection");

        let gauge = |reference: Option<(&str, &str)>| StationWrite {
            snow_reference_temp: ReferenceTempWrite::Set(
                reference.map(|(s, m)| (s.to_string(), m.to_string())),
            ),
            ..a_station_keyed("gauge")
        };
        for station in [a_station_keyed("wx"), a_station_keyed("other")] {
            apply(&mut conn, &Change::PutStation(station))
                .await
                .expect("a station is accepted");
        }
        apply(
            &mut conn,
            &Change::PutStation(gauge(Some(("other", "out_temp")))),
        )
        .await
        .expect("a gauge with a reference is accepted");
        // The update path writes it too, not only the insert.
        apply(
            &mut conn,
            &Change::PutStation(gauge(Some(("wx", "extra_temp1")))),
        )
        .await
        .expect("an edit is accepted");
        let stored = snapshot(&mut conn).await.expect("snapshot");
        assert_eq!(
            stored_reference(&stored, "gauge"),
            Some(("wx".to_string(), "extra_temp1".to_string()))
        );
        let row = crate::config_db::stations(&mut *conn)
            .await
            .expect("the stations")
            .into_iter()
            .find(|r| r.station_key == "gauge")
            .expect("the gauge");
        assert_eq!(row.snow_reference_temp_station.as_deref(), Some("wx"));
        assert_eq!(
            row.snow_reference_temp_metric.as_deref(),
            Some("extra_temp1")
        );

        // Deleting a station nothing references leaves it alone.
        apply(&mut conn, &Change::DeleteStation("other".into()))
            .await
            .expect("the delete is accepted");
        let stored = snapshot(&mut conn).await.expect("snapshot");
        assert!(stored_reference(&stored, "gauge").is_some());

        apply(&mut conn, &Change::DeleteStation("wx".into()))
            .await
            .expect("the delete is accepted");
        let stored = snapshot(&mut conn).await.expect("snapshot");
        assert_eq!(stored_reference(&stored, "gauge"), None);
        let row = crate::config_db::stations(&mut *conn)
            .await
            .expect("the stations")
            .into_iter()
            .find(|r| r.station_key == "gauge")
            .expect("the gauge");
        assert_eq!(row.snow_reference_temp_station, None);
        assert_eq!(row.snow_reference_temp_metric, None);
    }

    /// A write that says nothing about the thermometer keeps the stored one. The Go-config
    /// import is such a write, and so is any edit whose body does not carry the setting:
    /// neither may undo a choice the owner made.
    #[tokio::test]
    async fn a_write_that_does_not_carry_the_thermometer_keeps_the_stored_one() {
        let scratch = Scratch::new("snow-reference-keep");
        let pool = crate::config_db::open_and_migrate(&scratch.db())
            .await
            .expect("the configuration schema applies");
        let mut conn = pool.acquire().await.expect("a connection");

        apply(&mut conn, &Change::PutStation(a_station_keyed("wx")))
            .await
            .expect("a station is accepted");
        // On an insert there is nothing to keep.
        apply(&mut conn, &Change::PutStation(a_station_keyed("gauge")))
            .await
            .expect("a gauge is accepted");
        let stored = snapshot(&mut conn).await.expect("snapshot");
        assert_eq!(stored_reference(&stored, "gauge"), None);

        let chosen = Some(("wx".to_string(), "extra_temp1".to_string()));
        apply(
            &mut conn,
            &Change::PutStation(StationWrite {
                snow_reference_temp: ReferenceTempWrite::Set(chosen.clone()),
                ..a_station_keyed("gauge")
            }),
        )
        .await
        .expect("a gauge with a reference is accepted");

        // `a_station_keyed` leaves the field at its default, which is `Keep`.
        let unrelated = StationWrite {
            name: "Renamed".into(),
            ..a_station_keyed("gauge")
        };
        assert_eq!(unrelated.snow_reference_temp, ReferenceTempWrite::Keep);
        apply(&mut conn, &Change::PutStation(unrelated))
            .await
            .expect("an unrelated edit is accepted");
        let stored = snapshot(&mut conn).await.expect("snapshot");
        assert_eq!(stored_reference(&stored, "gauge"), chosen);

        // And `Set(None)` is how it is cleared.
        apply(
            &mut conn,
            &Change::PutStation(StationWrite {
                snow_reference_temp: ReferenceTempWrite::Set(None),
                ..a_station_keyed("gauge")
            }),
        )
        .await
        .expect("clearing is accepted");
        let stored = snapshot(&mut conn).await.expect("snapshot");
        assert_eq!(stored_reference(&stored, "gauge"), None);
    }

    async fn mqtt_memory() -> sqlx::SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("an in-memory database");
        crate::config_db::MIGRATOR
            .run(&pool)
            .await
            .expect("migrates");
        pool
    }

    fn mqtt_write(password: Option<&str>) -> MqttWrite {
        MqttWrite {
            enabled: true,
            host: "homeassistant.local".into(),
            port: None,
            tls: false,
            username: Some("modernweather".into()),
            password: password.map(str::to_string),
            interval_seconds: Some(30),
            stale_after_seconds: None,
            all_stations: true,
            stations: Vec::new(),
            topic_prefix: None,
            discovery_prefix: None,
        }
    }

    #[tokio::test]
    async fn mqtt_password_is_kept_when_not_retyped() {
        let pool = mqtt_memory().await;
        let mut conn = pool.acquire().await.expect("a connection");
        apply(&mut conn, &Change::PutMqtt(mqtt_write(Some("s3cret"))))
            .await
            .expect("saves");
        apply(&mut conn, &Change::PutMqtt(mqtt_write(None)))
            .await
            .expect("saves again");
        let row = crate::config_db::mqtt_output(&mut conn)
            .await
            .expect("reads")
            .expect("a row");
        assert_eq!(
            row.password
                .map(|p| secrecy::ExposeSecret::expose_secret(&p).to_string()),
            Some("s3cret".to_string())
        );
    }

    #[tokio::test]
    async fn mqtt_clearing_the_username_clears_the_password() {
        let pool = mqtt_memory().await;
        let mut conn = pool.acquire().await.expect("a connection");
        apply(&mut conn, &Change::PutMqtt(mqtt_write(Some("s3cret"))))
            .await
            .expect("saves");
        let anonymous = MqttWrite {
            username: None,
            password: None,
            ..mqtt_write(None)
        };
        apply(&mut conn, &Change::PutMqtt(anonymous))
            .await
            .expect("saves");
        let row = crate::config_db::mqtt_output(&mut conn)
            .await
            .expect("reads")
            .expect("a row");
        assert!(row.password.is_none());
    }

    #[tokio::test]
    async fn mqtt_survives_snapshot_and_restore() {
        let pool = mqtt_memory().await;
        let mut conn = pool.acquire().await.expect("a connection");
        apply(&mut conn, &Change::PutMqtt(mqtt_write(Some("s3cret"))))
            .await
            .expect("saves");
        let saved = snapshot(&mut conn).await.expect("snapshots");
        apply(&mut conn, &Change::DeleteMqtt)
            .await
            .expect("deletes");
        assert!(crate::config_db::mqtt_output(&mut conn)
            .await
            .expect("reads")
            .is_none());
        restore(&mut conn, &saved).await.expect("restores");
        let row = crate::config_db::mqtt_output(&mut conn)
            .await
            .expect("reads")
            .expect("back");
        assert_eq!(row.host, "homeassistant.local");
        assert!(row.password.is_some());
    }

    fn a_station_keyed(key: &str) -> StationWrite {
        StationWrite {
            station_key: key.into(),
            name: key.into(),
            ..a_station(0)
        }
    }

    fn wu(pairings: &[(&str, Option<&str>)]) -> ServiceWrite {
        ServiceWrite {
            kind: "wunderground".into(),
            name: "wu".into(),
            enabled: true,
            pairings: pairings
                .iter()
                .map(|(station, key)| Pairing {
                    station_key: (*station).into(),
                    remote_station_id: Some(format!("KWA-{station}")),
                    remote_station_key: key.map(str::to_string),
                })
                .collect(),
            ..Default::default()
        }
    }

    async fn stored_key(conn: &mut SqliteConnection, station: &str) -> Option<String> {
        sqlx::query_scalar(
            "SELECT remote_station_key FROM station_service \
             WHERE station_key = ? AND service = 'wunderground'",
        )
        .bind(station)
        .fetch_one(&mut *conn)
        .await
        .expect("the pairing exists")
    }

    /// No endpoint returns a key, so a form that was not retyped must not erase one.
    #[tokio::test]
    async fn a_blank_station_key_keeps_the_stored_one() {
        let scratch = Scratch::new("keep-station-key");
        let pool = crate::config_db::open_and_migrate(&scratch.db())
            .await
            .expect("the configuration schema applies");
        let mut conn = pool.acquire().await.expect("a connection");
        apply(&mut conn, &Change::PutStation(a_station_keyed("backyard")))
            .await
            .expect("station");

        apply(
            &mut conn,
            &Change::PutService(wu(&[("backyard", Some("k1"))])),
        )
        .await
        .expect("first save");
        apply(&mut conn, &Change::PutService(wu(&[("backyard", None)])))
            .await
            .expect("second save");
        assert_eq!(
            stored_key(&mut conn, "backyard").await.as_deref(),
            Some("k1")
        );

        // An empty string is a blank form field, not a new key.
        apply(
            &mut conn,
            &Change::PutService(wu(&[("backyard", Some(""))])),
        )
        .await
        .expect("third save");
        assert_eq!(
            stored_key(&mut conn, "backyard").await.as_deref(),
            Some("k1")
        );
    }

    /// The snapshot is the undo, so it carries each station's key as stored.
    #[tokio::test]
    async fn undo_restores_each_station_key() {
        let scratch = Scratch::new("undo-station-keys");
        let pool = crate::config_db::open_and_migrate(&scratch.db())
            .await
            .expect("the configuration schema applies");
        let mut conn = pool.acquire().await.expect("a connection");
        for key in ["backyard", "garden"] {
            apply(&mut conn, &Change::PutStation(a_station_keyed(key)))
                .await
                .expect("station");
        }
        apply(
            &mut conn,
            &Change::PutService(wu(&[("backyard", Some("k1")), ("garden", Some("k2"))])),
        )
        .await
        .expect("two stations");
        let before = snapshot(&mut conn).await.expect("snapshot");

        apply(
            &mut conn,
            &Change::PutService(wu(&[("backyard", Some("k9"))])),
        )
        .await
        .expect("one station, new key");
        for change in &before {
            apply(&mut conn, change).await.expect("replay");
        }
        assert_eq!(
            stored_key(&mut conn, "backyard").await.as_deref(),
            Some("k1")
        );
        assert_eq!(stored_key(&mut conn, "garden").await.as_deref(), Some("k2"));
    }

    async fn units_of(conn: &mut SqliteConnection, id: i64) -> crate::config_db::WebsiteUnits {
        crate::config_db::websites(&mut *conn)
            .await
            .expect("reads")
            .into_iter()
            .find(|w| w.id == id)
            .expect("the website")
            .units
    }

    #[tokio::test]
    async fn a_website_keeps_its_unit_preference() {
        use crate::config_db::WebsiteUnits;
        let scratch = Scratch::new("website-units");
        let pool = crate::config_db::open_and_migrate(&scratch.db())
            .await
            .expect("the configuration schema applies");
        let mut conn = pool.acquire().await.expect("a connection");
        let site = |units: WebsiteUnits| WebsiteWrite {
            id: Some(3),
            name: "home".into(),
            hostname: "home.test".into(),
            units,
            ..Default::default()
        };
        let metric_knots = WebsiteUnits {
            preset: "metric".into(),
            speed: Some("kn".into()),
            ..Default::default()
        };

        apply(&mut conn, &Change::PutWebsite(site(metric_knots.clone())))
            .await
            .expect("saves");
        assert_eq!(units_of(&mut conn, 3).await, metric_knots);

        let saved = snapshot(&mut conn).await.expect("snapshots");
        apply(
            &mut conn,
            &Change::PutWebsite(site(WebsiteUnits::default())),
        )
        .await
        .expect("saves again");
        let reset = units_of(&mut conn, 3).await;
        assert_eq!(reset.preset, "us");
        assert_eq!(reset, WebsiteUnits::default(), "no overrides");

        restore(&mut conn, &saved).await.expect("restores");
        assert_eq!(units_of(&mut conn, 3).await, metric_knots);
    }

    #[tokio::test]
    async fn a_websites_json_api_key_is_saved_and_restored() {
        let scratch = Scratch::new("website-json-api-key");
        let pool = crate::config_db::open_and_migrate(&scratch.db())
            .await
            .expect("the configuration schema applies");
        let mut conn = pool.acquire().await.expect("a connection");
        let site = |key: &str| WebsiteWrite {
            id: Some(3),
            name: "home".into(),
            hostname: "home.test".into(),
            json_api_key: key.into(),
            ..Default::default()
        };
        async fn key_of(conn: &mut SqliteConnection) -> String {
            crate::config_db::websites(&mut *conn)
                .await
                .expect("reads")
                .into_iter()
                .find(|w| w.id == 3)
                .expect("the website")
                .json_api_key
        }

        apply(&mut conn, &Change::PutWebsite(site("k-1")))
            .await
            .expect("saves");
        assert_eq!(key_of(&mut conn).await, "k-1");
        let saved = snapshot(&mut conn).await.expect("snapshots");
        apply(&mut conn, &Change::PutWebsite(site("")))
            .await
            .expect("clears");
        assert_eq!(key_of(&mut conn).await, "");
        restore(&mut conn, &saved).await.expect("restores");
        assert_eq!(key_of(&mut conn).await, "k-1");
    }
}
