//! What a write sends, what it is checked against, and the one type a preview and a save
//! both take.
//!
//! # One change type, two verbs
//!
//! W5 §2.4 shows the preview's body as a partial configuration document
//! (`{ "stations": [ ... ] }`), and W5 §8.7 requires the **deletion** consequence list to
//! come from the same `POST /api/v1/config/preview` call. Those two cannot both be true of a
//! partial document: a document that omits a station is indistinguishable from a document
//! that was not asked about it, so "delete Backyard" has no representation.
//!
//! So the preview takes a [`Change`] — the same value the mutating route builds from its own
//! body — and the deviation is deliberate. What it buys is the property M7-1's
//! done-criterion is stated over: the preview and the save are **literally one code path**
//! that differs only in whether the surrounding transaction commits, so "a save's preview
//! names exactly the components that then restart" is not two implementations agreeing.
//! Recorded here rather than only in the pull request, because a reader of the schema will
//! notice the shape before they notice the argument.
//!
//! # Validation is layered, and each layer has an audience
//!
//! 1. **Here**, in the operator's words, on the field they typed into (§7.2, §8.5):
//!    "Enter a hostname or IP address." Blocks the save.
//! 2. **`plan()`**, which §7.2 makes a validation error too — `PlanError::RouteConflict`
//!    renders on the hostname field as "Another website already uses `weather.example.com`."
//!    Reached through the preview, which is the same call the Save button already makes.
//! 3. **The schema's own `CHECK`s**, which are the backstop both write paths share
//!    (`mw_store::config_admin`'s module documentation has that argument).
//!
//! A connectivity failure is **not** in that list and never becomes one (§7.2): saving a
//! database password the database rejects is a legitimate save, because the database may be
//! down or about to be reconfigured. The save succeeds and §2.4's banner ⑤ reports the
//! component failing.

use crate::error::FieldError;

/// Deserialize a nullable field so that **absent** and **`null`** stay distinguishable.
///
/// `#[serde(default)]` on an `Option<Option<T>>` gives `None` for an absent field, and this
/// gives `Some(None)` for an explicit `null` — which is the difference between "I am not
/// talking about this field" and "clear it". Serde has no attribute for it because the outer
/// `Option` is the one it would otherwise collapse.
fn supplied<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

/// Every `transport_kind` the schema admits, and the fields each one requires.
///
/// The list is the column's own `CHECK`. Duplicated here on purpose and only for the
/// *message*: the schema stays the authority on what is storable, and this is what turns
/// `CHECK constraint failed: stations_transport_serial` into "Choose a serial port and a
/// baud rate."
const TRANSPORTS: &[&str] = &[
    "serial", "tcp_out", "http_out", "grpc_out", "mqtt_sub", "http_in", "udp_in",
];

/// Every `stations.type` the schema admits.
const STATION_KINDS: &[&str] = &[
    "campbellscientific",
    "davis",
    "snowgauge",
    "ambient-customized",
    "airgradient",
    "weatherlink-live",
];

/// Every `identity_kind` the schema admits.
const IDENTITY_KINDS: &[&str] = &[
    "fixed",
    "from_path",
    "from_query",
    "from_payload",
    "from_registration",
];

/// Every upload service, as its path segment.
pub const SERVICES: &[&str] = &["wunderground", "pwsweather", "aprs"];

/// How a station is reached, as a form submits it.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct TransportInput {
    /// One of `serial`, `tcp_out`, `http_out`, `grpc_out`, `mqtt_sub`, `http_in`, `udp_in`.
    /// Omitted for a station a peer forwards readings for.
    #[serde(default)]
    pub kind: Option<String>,
    /// The serial port.
    #[serde(default)]
    pub device: Option<String>,
    /// The baud rate.
    #[serde(default)]
    pub baud: Option<i64>,
    /// The host to dial.
    #[serde(default)]
    pub host: Option<String>,
    /// The port to dial.
    #[serde(default)]
    pub port: Option<i64>,
    /// The URL to poll or subscribe to.
    #[serde(default)]
    pub url: Option<String>,
    /// The HTTP method.
    #[serde(default)]
    pub method: Option<String>,
    /// Whether this transport streams rather than polls.
    #[serde(default)]
    pub streaming: Option<bool>,
    /// The MQTT topic.
    #[serde(default)]
    pub topic: Option<String>,
    /// The mount point an inbound transport listens on.
    #[serde(default)]
    pub mount: Option<String>,
    /// The consumer group.
    #[serde(default)]
    pub group: Option<String>,
    /// The CA bundle to verify against.
    #[serde(default)]
    pub tls_ca_path: Option<String>,
    /// This end's certificate.
    #[serde(default)]
    pub tls_cert_path: Option<String>,
    /// This end's key.
    #[serde(default)]
    pub tls_key_path: Option<String>,
    /// A transport credential. **Omit to keep the stored one**; no response ever returns it,
    /// so treating absence as a clear would erase a working credential on every save.
    #[serde(default)]
    pub credential: Option<String>,
}

/// A weather station, as the "Add a station" and "Station settings" forms submit it.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct StationInput {
    /// The domain identity. Required on a create and ignored on an update — the path
    /// segment is what identifies the row, and the key is not renameable.
    #[serde(default)]
    pub key: Option<String>,
    /// What the operator calls it.
    pub name: String,
    /// The hardware type.
    pub kind: String,
    /// The "Collecting readings" toggle.
    #[serde(default)]
    pub collecting: bool,
    /// How a frame's station identity is resolved.
    pub identity_kind: String,
    /// The identifier a non-`fixed` station presents.
    #[serde(default)]
    pub presented_key: Option<String>,
    /// A new protocol secret. Omit to keep the stored one.
    #[serde(default)]
    pub protocol_secret: Option<String>,
    /// Degrees north.
    #[serde(default)]
    pub latitude: Option<f64>,
    /// Degrees east.
    #[serde(default)]
    pub longitude: Option<f64>,
    /// Metres.
    #[serde(default)]
    pub altitude_m: Option<f64>,
    /// An IANA time-zone name.
    #[serde(default)]
    pub timezone: Option<String>,
    /// The vane's offset from north, in degrees.
    #[serde(default)]
    pub wind_dir_correction_degrees: i64,
    /// The distance a snow gauge reads with no snow under it, in millimetres.
    #[serde(default)]
    pub snow_base_distance_mm: Option<f64>,
    /// Snowfall to add to this gauge's season total, in **inches**.
    ///
    /// What the operator types, which is why it is inches: a storm report is in inches and
    /// so is the page. The binary converts to the column's millimetres.
    ///
    /// **Three states, and the outer `Option` is the one that matters.** The amount is
    /// stamped with the instant it was entered, and that stamp is what scopes it to one
    /// season — so the stamp has to move exactly when an operator enters an amount, and at
    /// no other time:
    ///
    /// * **absent** — not supplied. The stored amount and its season are left alone, which
    ///   is what every edit to an unrelated field must do; stamping on those would push
    ///   last winter's correction into this winter the next time somebody renamed the
    ///   station.
    /// * **`null`** — the operator emptied the box. The amount and the stamp both go.
    /// * **a number** — the operator entered this, now. It is stamped now, *including when
    ///   it is the same number as last time*: an operator who misses a storm of the same
    ///   size two winters running types the same amount, and that is an entry rather than
    ///   a no-op. Comparing against the stored value cannot tell those apart, which is why
    ///   this field is three-state and not two.
    ///
    /// The form sends it only when the operator touched the box, which is the same
    /// convention a credential field uses here (`of`'s module documentation in the binary).
    #[serde(default, deserialize_with = "supplied")]
    pub snow_season_adjustment_in: Option<Option<f64>>,
    /// The station whose thermometer a snow gauge's totals consult, as its key.
    ///
    /// **Three states**, for the reason the adjustment above has them: a body that does not
    /// mention the setting must not clear it.
    ///
    /// * **absent** -- not supplied. The stored thermometer is left alone.
    /// * **`null`** or `""` -- none.
    /// * **a key** -- that station, with the reading named below.
    #[serde(default, deserialize_with = "supplied")]
    pub snow_reference_temp_station: Option<Option<String>>,
    /// Which of that station's readings, as a registry name. `out_temp` when a station is
    /// given without one.
    #[serde(default)]
    pub snow_reference_temp_metric: Option<String>,
    /// How it is connected.
    #[serde(default)]
    pub transport: TransportInput,
    /// "Which sensor is which", as the resolved mapping.
    #[serde(default)]
    pub sensor_mapping: Option<String>,
    /// How often a WeatherLink Live unit is polled, in seconds.
    #[serde(default)]
    pub poll_interval_seconds: Option<i64>,
}

/// A website, as its form submits it.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct WebsiteInput {
    /// What the operator calls it.
    pub name: String,
    /// The hostname it is served under. `""` is the default website.
    #[serde(default)]
    pub hostname: String,
    /// The `<title>`.
    #[serde(default)]
    pub page_title: String,
    /// The "about this station" text, as HTML.
    #[serde(default)]
    pub about_station_html: String,
    /// The station the site shows when the request names none.
    #[serde(default)]
    pub primary_station_key: Option<String>,
    /// Whether the snow panel is on.
    #[serde(default)]
    pub snow_enabled: bool,
    /// Which station the snow panel reads.
    #[serde(default)]
    pub snow_station_key: Option<String>,
    /// Whether the air-quality panel is on.
    #[serde(default)]
    pub air_quality_enabled: bool,
    /// Which station the air-quality panel reads.
    #[serde(default)]
    pub air_quality_station_key: Option<String>,
    /// Whether this is the portal.
    #[serde(default)]
    pub is_portal: bool,
    /// The App Store id for the `apple-itunes-app` tag.
    #[serde(default)]
    pub apple_app_id: String,
    /// This site's certificate.
    #[serde(default)]
    pub tls_cert_path: Option<String>,
    /// This site's key.
    #[serde(default)]
    pub tls_key_path: Option<String>,
    /// Whether this site's certificate is the SNI fallback.
    #[serde(default)]
    pub is_default_tls: bool,
    /// The units the public site shows. Leave out to keep the current setting.
    #[serde(default)]
    pub units: Option<UnitsInput>,
    /// The key a program sends in `X-API-Key` to read `/data/v2/*`. `""` turns the JSON API
    /// off. Leave out to keep the current key.
    #[serde(default)]
    pub json_api_key: Option<String>,
}

/// The longest JSON data API key accepted.
pub const JSON_API_KEY_MAX: usize = 128;

/// A website's units: a preset, and any quantity shown in a unit other than the preset's.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct UnitsInput {
    /// One of `us`, `metric`, `uk`, `canada`, `metric_ms`.
    #[schema(example = "metric")]
    pub preset: String,
    /// `degF` or `degC`. Absent follows the preset.
    #[serde(default)]
    pub temperature: Option<String>,
    /// `mph`, `km/h`, `m/s` or `kn`. Absent follows the preset.
    #[serde(default)]
    pub speed: Option<String>,
    /// `inHg`, `hPa`, `kPa` or `mmHg`. Absent follows the preset.
    #[serde(default)]
    pub pressure: Option<String>,
    /// `in` or `mm`. Absent follows the preset.
    #[serde(default)]
    pub rain: Option<String>,
    /// `in`, `cm` or `mm`. Absent follows the preset.
    #[serde(default)]
    pub snow: Option<String>,
    /// `mi` or `km`. Absent follows the preset.
    #[serde(default)]
    pub distance: Option<String>,
}

impl UnitsInput {
    /// The six overrides, by registry quantity name.
    pub fn overrides(&self) -> [(&'static str, Option<&str>); 6] {
        [
            ("temperature", self.temperature.as_deref()),
            ("speed", self.speed.as_deref()),
            ("pressure", self.pressure.as_deref()),
            ("rain", self.rain.as_deref()),
            ("snow", self.snow.as_deref()),
            ("distance", self.distance.as_deref()),
        ]
    }

    fn problems(&self) -> Vec<FieldError> {
        use mw_types::units::{Preset, UnitChoice};
        let mut v = Vec::new();
        let choice = match Preset::parse(&self.preset) {
            Ok(p) => UnitChoice::from_preset(p),
            Err(e) => {
                v.push(FieldError::new("units.preset", e.to_string()));
                UnitChoice::from_preset(Preset::Us)
            }
        };
        for (quantity, code) in self.overrides() {
            // An empty override is a picker left on "same as the preset".
            if let Some(code) = code.filter(|c| !c.is_empty()) {
                if let Err(e) = choice.with(quantity, code) {
                    v.push(FieldError::new(format!("units.{quantity}"), e.to_string()));
                }
            }
        }
        v
    }
}

/// The weather database's connection, as its form submits it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct StorageInput {
    /// The PostgreSQL URL. A credential, so it is write-only: no response returns it.
    pub url: String,
}

/// One station a service is turned on for.
#[derive(Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct PairingInput {
    /// Which station.
    pub station_key: String,
    /// That station's identifier at the far end: the Station ID (Weather Underground, PWS
    /// Weather) or the call sign with SSID (APRS).
    #[serde(default)]
    pub remote_station_id: Option<String>,
    /// This station's Weather Underground or PWS Weather key. Omit to keep the stored one.
    /// Never returned.
    #[serde(default)]
    pub remote_station_key: Option<String>,
}

impl std::fmt::Debug for PairingInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingInput")
            .field("station_key", &self.station_key)
            .field("remote_station_id", &self.remote_station_id)
            .field(
                "remote_station_key",
                &self.remote_station_key.as_ref().map(|_| "<set>"),
            )
            .finish()
    }
}

/// One upload service, as its page submits it — the account and its stations together.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct ServiceInput {
    /// The account's name, which is the stable suffix of its component ids.
    pub name: String,
    /// Whether it is on.
    #[serde(default)]
    pub enabled: bool,
    /// How often it uploads, in seconds. Omit for the service's default.
    #[serde(default)]
    pub interval_seconds: Option<i64>,
    /// An endpoint override.
    #[serde(default)]
    pub api_endpoint: Option<String>,
    /// The APRS symbol table character.
    #[serde(default)]
    pub aprs_symbol_table: Option<String>,
    /// The APRS symbol code character.
    #[serde(default)]
    pub aprs_symbol_code: Option<String>,
    /// The APRS status comment.
    #[serde(default)]
    pub aprs_comment: Option<String>,
    /// The APRS-IS server.
    #[serde(default)]
    pub aprs_server: Option<String>,
    /// `aprs-is`, `kiss-serial` or `kiss-tcp`.
    #[serde(default)]
    pub aprs_transport: Option<String>,
    /// The KISS TNC's serial device.
    #[serde(default)]
    pub aprs_kiss_serial_device: Option<String>,
    /// The KISS TNC's baud rate.
    #[serde(default)]
    pub aprs_kiss_serial_baud: Option<i64>,
    /// The KISS-over-TCP address.
    #[serde(default)]
    pub aprs_kiss_tcp_address: Option<String>,
    /// The digipeater path.
    #[serde(default)]
    pub aprs_kiss_path: Option<String>,
    /// The KISS destination callsign.
    #[serde(default)]
    pub aprs_kiss_destination: Option<String>,
    /// Which stations this service is on for. Replaces the whole set.
    #[serde(default)]
    pub stations: Vec<PairingInput>,
}

/// Forecasts and alerts, as their page submits them.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct ForecastsInput {
    /// Whether to fetch forecasts and alerts.
    #[serde(default)]
    pub enabled: bool,
    /// The account's client id.
    #[serde(default)]
    pub client_id: Option<String>,
    /// A new client secret. Omit to keep the stored one.
    #[serde(default)]
    pub client_secret: Option<String>,
    /// An endpoint override.
    #[serde(default)]
    pub api_endpoint: Option<String>,
    /// How often to refresh, in seconds.
    #[serde(default)]
    pub refresh_interval_seconds: Option<i64>,
    /// Which stations get forecasts and alerts.
    #[serde(default)]
    pub stations: Vec<String>,
}

/// Where this node listens, as `System → Advanced` submits it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct ListenerInput {
    /// The address the public site binds.
    pub listen_addr: String,
    /// The public HTTP port.
    pub http_port: u16,
    /// The public HTTPS port.
    #[serde(default)]
    pub https_port: Option<u16>,
    /// The "App & integration port".
    pub grpc_port: u16,
    /// The address this API binds.
    pub management_listen_addr: String,
    /// The port this API binds.
    pub management_port: u16,
    /// This API's certificate.
    #[serde(default)]
    pub management_tls_cert_path: Option<String>,
    /// This API's key.
    #[serde(default)]
    pub management_tls_key_path: Option<String>,
}

/// A radar registration, as "Turn on the weather radar map" submits it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct RadarInput {
    /// The token the registration returned. Write-only: no response returns it (§1.5).
    pub token: String,
}

/// Everything an operator can change, as one discriminated union.
///
/// Both `POST /api/v1/config/preview` and every mutating route construct one of these, which
/// is what makes the preview and the save one code path. The discriminant is `change` so
/// that `openapi-typescript` emits a union the client narrows on rather than an object with
/// every field optional.
// The station variant is an order of magnitude larger than `DeleteStorage`, which
// `clippy::large_enum_variant` is right to notice and wrong to want fixed here: boxing it
// would put an indirection on the one type `utoipa` derives the request body's schema from,
// and a `Box<StationInput>` in a `oneOf` is a worse generated client for a value that is
// constructed once per request and never in a collection.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum Change {
    /// Add or update a weather station.
    PutStation {
        /// Which station. Absent on a create, where [`StationInput::key`] carries it.
        #[serde(default)]
        key: Option<String>,
        /// The form's values.
        station: StationInput,
    },
    /// Delete a weather station.
    DeleteStation {
        /// Which station.
        key: String,
    },
    /// Clear a station's stored protocol secret.
    ClearStationSecret {
        /// Which station.
        key: String,
    },
    /// Add or update a website.
    PutWebsite {
        /// Which website. Absent on a create.
        #[serde(default)]
        id: Option<i64>,
        /// The form's values.
        website: WebsiteInput,
    },
    /// Delete a website.
    DeleteWebsite {
        /// Which website.
        id: i64,
    },
    /// Record a radar registration.
    RegisterRadar {
        /// Which website.
        id: i64,
        /// The registration.
        radar: RadarInput,
    },
    /// Withdraw a radar registration.
    UnregisterRadar {
        /// Which website.
        id: i64,
    },
    /// Set the weather database's connection.
    PutStorage {
        /// The connection.
        storage: StorageInput,
    },
    /// Remove the weather database.
    DeleteStorage,
    /// Turn an upload service on, off, or change its settings.
    PutService {
        /// Which service: `wunderground`, `pwsweather` or `aprs`.
        service: String,
        /// The page's values.
        settings: ServiceInput,
    },
    /// Stop sharing with an upload service, and forget its account.
    DeleteService {
        /// Which service.
        service: String,
    },
    /// Turn forecasts and alerts on, off, or change their settings.
    PutForecasts {
        /// The page's values.
        forecasts: ForecastsInput,
    },
    /// Stop fetching forecasts and forget the account.
    DeleteForecasts,
    /// Create or replace the MQTT output.
    PutMqtt {
        /// The settings.
        mqtt: crate::mqtt::MqttInput,
    },
    /// Remove the MQTT output.
    DeleteMqtt,
    /// Change where this node listens.
    PutListener {
        /// The form's values.
        listener: ListenerInput,
    },
}

impl Change {
    /// The one-word name a log line uses. Internal (**D-36**).
    pub const fn as_str(&self) -> &'static str {
        match self {
            Change::PutStation { .. } => "put_station",
            Change::DeleteStation { .. } => "delete_station",
            Change::ClearStationSecret { .. } => "clear_station_secret",
            Change::PutWebsite { .. } => "put_website",
            Change::DeleteWebsite { .. } => "delete_website",
            Change::RegisterRadar { .. } => "register_radar",
            Change::UnregisterRadar { .. } => "unregister_radar",
            Change::PutStorage { .. } => "put_storage",
            Change::DeleteStorage => "delete_storage",
            Change::PutService { .. } => "put_service",
            Change::DeleteService { .. } => "delete_service",
            Change::PutForecasts { .. } => "put_forecasts",
            Change::DeleteForecasts => "delete_forecasts",
            Change::PutMqtt { .. } => "put_mqtt",
            Change::DeleteMqtt => "delete_mqtt",
            Change::PutListener { .. } => "put_listener",
        }
    }

    /// Everything wrong with this change that can be seen without the configuration.
    ///
    /// Empty means "nothing a form can tell you" — not "valid": the two checks that need
    /// more than the body are `plan()`'s and the schema's, and both are reached by applying
    /// the change inside a transaction.
    pub fn problems(&self) -> Vec<FieldError> {
        match self {
            Change::PutStation { key, station } => {
                let mut v = station.problems();
                let key = key.as_deref().or(station.key.as_deref());
                match key {
                    None | Some("") => v.push(FieldError::new(
                        "key",
                        "Give this station a short identifier, like `backyard`.",
                    )),
                    Some(k) if !is_key(k) => v.push(FieldError::new(
                        "key",
                        "Use lower-case letters, digits, `-` and `_` only.",
                    )),
                    Some(_) => {}
                }
                v
            }
            Change::PutWebsite { website, .. } => website.problems(),
            Change::PutStorage { storage } => storage.problems(),
            Change::PutService { service, settings } => {
                let mut v = settings.problems(service);
                if !SERVICES.contains(&service.as_str()) {
                    v.push(FieldError::new(
                        "service",
                        "That is not a service this daemon can share with.",
                    ));
                }
                v
            }
            Change::DeleteService { service } if !SERVICES.contains(&service.as_str()) => {
                vec![FieldError::new(
                    "service",
                    "That is not a service this daemon can share with.",
                )]
            }
            Change::PutForecasts { forecasts } => forecasts.problems(),
            Change::PutMqtt { mqtt } => mqtt.problems(),
            Change::PutListener { listener } => listener.problems(),
            Change::RegisterRadar { radar, .. } if radar.token.trim().is_empty() => {
                vec![FieldError::new(
                    "radar.token",
                    "Paste the token the radar registration gave you.",
                )]
            }
            _ => Vec::new(),
        }
    }

    /// Consequences worth saying out loud that do **not** block the save (§8.5).
    ///
    /// A warning explains a consequence; an error says what to type. The operator may know
    /// something the validator does not, which is why these are separate — today's UI
    /// blocks on both and explains neither.
    pub fn warnings(&self) -> Vec<String> {
        match self {
            // §2.4's own example.
            Change::PutService { service, settings } => {
                let mut v = Vec::new();
                if let Some(s) = settings.interval_seconds {
                    if service == "wunderground" && s < 60 {
                        v.push(
                            "Weather Underground asks for no more than one upload a minute; \
                             shorter intervals may be rejected."
                                .to_string(),
                        );
                    }
                }
                if settings.enabled && settings.stations.is_empty() {
                    v.push(
                        "This service is on but no station is shared with it, so nothing \
                         will be uploaded."
                            .to_string(),
                    );
                }
                v
            }
            Change::DeleteStorage => vec![
                "Readings already saved in the weather database are kept; this only stops \
                 new ones being written."
                    .to_string(),
            ],
            Change::DeleteStation { .. } => {
                vec!["Readings already saved in the weather database are kept.".to_string()]
            }
            Change::PutForecasts { forecasts }
                if forecasts.enabled && forecasts.stations.is_empty() =>
            {
                vec![
                    "Forecasts are on but no station is selected, so no forecast will be \
                     fetched."
                        .to_string(),
                ]
            }
            _ => Vec::new(),
        }
    }
}

/// A usable component-id suffix: the characters `ComponentId` admits in a segment.
fn is_key(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// The readings a snow gauge may use as its reference temperature: outdoor air
/// temperatures. Indoor, soil, leaf and the derived indices are not the air over the snow.
///
/// `out_temp`, `extra_temp1..7` and `temp1..10`, which is every such reading the registry
/// has; the form's list is the same one.
pub fn is_reference_temperature(name: &str) -> bool {
    let numbered = |prefix: &str, last: u8| {
        name.strip_prefix(prefix)
            .filter(|n| !n.starts_with('0'))
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=last).contains(&n))
    };
    name == "out_temp" || numbered("extra_temp", 7) || numbered("temp", 10)
}

/// `one of a, b, c` — for a message that has to name a closed set.
fn one_of(values: &[&str]) -> String {
    values.join(", ")
}

impl StationInput {
    fn problems(&self) -> Vec<FieldError> {
        let mut v = Vec::new();
        if self.name.trim().is_empty() {
            v.push(FieldError::new("name", "Give this station a name."));
        }
        if !STATION_KINDS.contains(&self.kind.as_str()) {
            v.push(FieldError::new(
                "kind",
                format!("Choose the kind of station: {}.", one_of(STATION_KINDS)),
            ));
        }
        if !IDENTITY_KINDS.contains(&self.identity_kind.as_str()) {
            v.push(FieldError::new(
                "identity_kind",
                format!(
                    "Choose how this station identifies itself: {}.",
                    one_of(IDENTITY_KINDS)
                ),
            ));
        }
        if self.identity_kind != "fixed"
            && self
                .presented_key
                .as_deref()
                .is_none_or(|k| k.trim().is_empty())
        {
            v.push(FieldError::new(
                "presented_key",
                "Enter the identifier this station sends.",
            ));
        }
        if let Some(lat) = self.latitude {
            if !(-90.0..=90.0).contains(&lat) {
                v.push(FieldError::new(
                    "latitude",
                    "Enter a latitude between -90 and 90.",
                ));
            }
        }
        if let Some(lon) = self.longitude {
            if !(-180.0..=180.0).contains(&lon) {
                v.push(FieldError::new(
                    "longitude",
                    "Enter a longitude between -180 and 180.",
                ));
            }
        }
        if !(-360..=360).contains(&self.wind_dir_correction_degrees) {
            v.push(FieldError::new(
                "wind_dir_correction_degrees",
                "Enter a correction between -360 and 360 degrees.",
            ));
        }
        if let Some(mm) = self.snow_base_distance_mm {
            if mm <= 0.0 {
                v.push(FieldError::new(
                    "snow_base_distance_mm",
                    "Enter how far the sensor is above bare ground, in millimetres.",
                ));
            }
        }
        if let Some(Some(inches)) = self.snow_season_adjustment_in {
            // `> 0` matches the column's own `CHECK`, and the reason is the meaning: this
            // is snow that **fell** and was not measured. A zero is an adjustment that
            // does nothing, which is what clearing the field is for, and the season total
            // is floored at zero anyway -- so a negative here is a value the arithmetic
            // above would discard without saying so.
            //
            // The upper bound is the one every other numeric field here has: Mount Baker's
            // 1990-91 season, the snowiest ever recorded anywhere, was 1140 inches, so a
            // four-figure correction is a decimal point in the wrong place rather than a
            // missed storm. Refusing it on the field beats storing a season total nobody
            // can explain.
            if !inches.is_finite() || inches <= 0.0 || inches > 1200.0 {
                v.push(FieldError::new(
                    "snow_season_adjustment_in",
                    "Enter how much unmeasured snow to add, in inches, or leave it empty.",
                ));
            }
        }
        // Whether the station exists, and is not this gauge, needs the configuration: the
        // binary checks those where it turns this into a write.
        if let Some(metric) = self.snow_reference_temp_metric.as_deref() {
            if !is_reference_temperature(metric) {
                v.push(FieldError::new(
                    "snow_reference_temp_metric",
                    "Pick a temperature reading.",
                ));
            }
            let station = self.snow_reference_temp_station.as_ref();
            if station.is_none_or(|s| s.as_deref().is_none_or(|k| k.trim().is_empty())) {
                v.push(FieldError::new(
                    "snow_reference_temp_station",
                    "Pick the station first.",
                ));
            }
        }
        v.extend(self.transport.problems());
        v
    }
}

impl TransportInput {
    fn problems(&self) -> Vec<FieldError> {
        let Some(kind) = self.kind.as_deref() else {
            return Vec::new();
        };
        if !TRANSPORTS.contains(&kind) {
            return vec![FieldError::new(
                "transport.kind",
                format!(
                    "Choose how this station is connected: {}.",
                    one_of(TRANSPORTS)
                ),
            )];
        }
        let mut v = Vec::new();
        // The schema's per-kind `CHECK`s, turned into the sentence the field needs. Only
        // the required-field half: the "and nothing else" half is the schema's, because a
        // second exclusion list here would be the defect that one exists to prevent.
        match kind {
            "serial" => {
                if self.device.as_deref().unwrap_or("").is_empty() {
                    v.push(FieldError::new(
                        "transport.device",
                        "Choose the serial port the station is plugged into.",
                    ));
                }
                if self.baud.is_none() {
                    v.push(FieldError::new(
                        "transport.baud",
                        "Choose the baud rate the station uses.",
                    ));
                }
            }
            "tcp_out" => {
                if self.host.as_deref().unwrap_or("").is_empty() {
                    v.push(FieldError::new(
                        "transport.host",
                        "Enter a hostname or IP address.",
                    ));
                }
                if !self.port.is_some_and(|p| (1..=65535).contains(&p)) {
                    v.push(FieldError::new(
                        "transport.port",
                        "Enter a port between 1 and 65535.",
                    ));
                }
            }
            // **`streaming` belongs to `grpc_out` alone**, and the two are separated here
            // rather than shared because the schema separates them: W2a §4a.3 is
            // `HttpOut { auth }` and `GrpcOut { streaming: bool }`, and the configuration
            // database carries that as `CHECK (transport_streaming IS NULL OR
            // COALESCE(transport_kind, '') = 'grpc_out')`.
            //
            // Requiring it for `http_out` as well made every `http_out` station
            // **unsatisfiable through this API**: omitting it was a 422 naming
            // `transport.streaming`, and supplying it was that `CHECK` failing with
            // SQLite's own wording. Three of the six station types the schema admits --
            // `weatherlink-live`, `airgradient` and `snowgauge` -- are reached that way,
            // so none of them could be created or edited at all. Found by
            // implementation-plan.md M7-3's second Playwright flow, which is the first
            // thing to create one.
            //
            // The snow gauge counted for a different reason when that was written: it was
            // `grpc_out` then, and the sentence named it because `weatherlink-live` and it
            // were the two the flow covered. Its firmware serves HTTP now
            // (`mw_station::snowgauge`), so it is an `http_out` row like the other two and
            // the rule below is what it depends on.
            "http_out" => {
                if self.url.as_deref().unwrap_or("").is_empty() {
                    v.push(FieldError::new(
                        "transport.url",
                        "Enter the address to poll.",
                    ));
                }
                if self.streaming.is_some() {
                    // Refused here rather than left to the `CHECK`, so the operator reads
                    // a sentence about their form instead of a constraint name.
                    v.push(FieldError::new(
                        "transport.streaming",
                        "A connection over the web is always polled, so this does not apply.",
                    ));
                }
            }
            "grpc_out" => {
                if self.url.as_deref().unwrap_or("").is_empty() {
                    v.push(FieldError::new(
                        "transport.url",
                        "Enter the address to connect to.",
                    ));
                }
                if self.streaming.is_none() {
                    v.push(FieldError::new(
                        "transport.streaming",
                        "Say whether this connection stays open or is polled.",
                    ));
                }
            }
            "mqtt_sub" => {
                if self.url.as_deref().unwrap_or("").is_empty() {
                    v.push(FieldError::new(
                        "transport.url",
                        "Enter the address of the broker.",
                    ));
                }
                if self.topic.as_deref().unwrap_or("").is_empty() {
                    v.push(FieldError::new(
                        "transport.topic",
                        "Enter the topic the station publishes to.",
                    ));
                }
            }
            // `http_in` and `udp_in` are inbound: the station reaches us, so there is
            // nothing to dial and the listener is the one the node already has.
            _ => {}
        }
        v
    }
}

impl WebsiteInput {
    fn problems(&self) -> Vec<FieldError> {
        let mut v = Vec::new();
        if self.name.trim().is_empty() {
            v.push(FieldError::new("name", "Give this website a name."));
        }
        // The hostname's three `CHECK`s are the three steps W3 §6.3 normalises a `Host`
        // header by, so a stored value that has not had all three applied is a row that can
        // never match. Each one gets its own sentence, because each is a different typo.
        let h = &self.hostname;
        if h != &h.to_lowercase() {
            v.push(FieldError::new(
                "hostname",
                "Enter the hostname in lower case.",
            ));
        }
        if h.contains(':') {
            v.push(FieldError::new(
                "hostname",
                "Leave the port off the hostname — the ports are set under System.",
            ));
        }
        if h.ends_with('.') {
            v.push(FieldError::new(
                "hostname",
                "Leave the trailing dot off the hostname.",
            ));
        }
        if self.snow_enabled && self.snow_station_key.as_deref().is_none_or(str::is_empty) {
            v.push(FieldError::new(
                "snow_station_key",
                "Choose which station the snow panel reads.",
            ));
        }
        if self.air_quality_enabled
            && self
                .air_quality_station_key
                .as_deref()
                .is_none_or(str::is_empty)
        {
            v.push(FieldError::new(
                "air_quality_station_key",
                "Choose which station the air-quality panel reads.",
            ));
        }
        match (&self.tls_cert_path, &self.tls_key_path) {
            (Some(_), None) => v.push(FieldError::new(
                "tls_key_path",
                "A certificate needs its private key as well.",
            )),
            (None, Some(_)) => v.push(FieldError::new(
                "tls_cert_path",
                "A private key needs its certificate as well.",
            )),
            _ => {}
        }
        if self.is_default_tls && self.tls_cert_path.is_none() {
            v.push(FieldError::new(
                "is_default_tls",
                "Only a website that has its own certificate can be the fallback.",
            ));
        }
        if let Some(key) = &self.json_api_key {
            if !key.bytes().all(|b| b.is_ascii_graphic()) {
                v.push(FieldError::new(
                    "json_api_key",
                    "Use letters, digits and punctuation only, with no spaces.",
                ));
            } else if key.len() > JSON_API_KEY_MAX {
                v.push(FieldError::new(
                    "json_api_key",
                    format!("Keep the key to {JSON_API_KEY_MAX} characters or fewer."),
                ));
            }
        }
        if let Some(units) = &self.units {
            v.extend(units.problems());
        }
        v
    }
}

impl StorageInput {
    fn problems(&self) -> Vec<FieldError> {
        // The column's own `GLOB`. The message names both spellings because `libpq` accepts
        // both and an operator who pasted one from somewhere else should not have to guess.
        if !(self.url.starts_with("postgres://") || self.url.starts_with("postgresql://")) {
            return vec![FieldError::new(
                "url",
                "Enter a connection address starting `postgres://` or `postgresql://`.",
            )];
        }
        Vec::new()
    }
}

impl ServiceInput {
    fn problems(&self, service: &str) -> Vec<FieldError> {
        let mut v = Vec::new();
        if !is_key(&self.name) {
            v.push(FieldError::new(
                "name",
                "Use a short identifier: lower-case letters, digits, `-` and `_`.",
            ));
        }
        if let Some(s) = self.interval_seconds {
            if s <= 0 {
                v.push(FieldError::new(
                    "interval_seconds",
                    "Enter how many seconds to wait between uploads.",
                ));
            }
        }
        for (field, value) in [
            ("aprs_symbol_table", &self.aprs_symbol_table),
            ("aprs_symbol_code", &self.aprs_symbol_code),
        ] {
            if let Some(c) = value {
                if c.chars().count() != 1 {
                    v.push(FieldError::new(field, "Enter a single character."));
                }
            }
        }
        if service == "aprs" {
            match self.aprs_transport.as_deref() {
                None if self.enabled => v.push(FieldError::new(
                    "aprs_transport",
                    "Choose how to send: APRS-IS, a KISS TNC on a serial port, or KISS over TCP.",
                )),
                Some("kiss-serial") => {
                    if self.aprs_kiss_serial_device.is_none() {
                        v.push(FieldError::new(
                            "aprs_kiss_serial_device",
                            "Choose the serial port the TNC is on.",
                        ));
                    }
                    if self.aprs_kiss_serial_baud.is_none() {
                        v.push(FieldError::new(
                            "aprs_kiss_serial_baud",
                            "Choose the baud rate the TNC uses.",
                        ));
                    }
                }
                Some("kiss-tcp") => {
                    if self.aprs_kiss_tcp_address.is_none() {
                        v.push(FieldError::new(
                            "aprs_kiss_tcp_address",
                            "Enter the address of the KISS TNC.",
                        ));
                    }
                }
                Some("aprs-is") | None => {}
                Some(_) => v.push(FieldError::new(
                    "aprs_transport",
                    "Choose one of: aprs-is, kiss-serial, kiss-tcp.",
                )),
            }
        }
        // D5 and D6, stated on the field rather than left to the plan's refusal, which names
        // a component the operator has never seen. D6 is also checked across accounts by
        // the plan; there is only one APRS account per node today.
        if service == "aprs" {
            let radio = matches!(
                self.aprs_transport.as_deref(),
                Some("kiss-serial" | "kiss-tcp")
            );
            if radio && self.stations.len() > 1 {
                v.push(FieldError::new(
                    "stations",
                    "A radio can send one station. Use APRS-IS for more.",
                ));
            }
            let mut seen = std::collections::HashSet::new();
            for (i, p) in self.stations.iter().enumerate() {
                let field = format!("stations[{i}].remote_station_id");
                match p
                    .remote_station_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    None => v.push(FieldError::new(
                        field,
                        "Enter this station's call sign, e.g. NW5W-13.",
                    )),
                    Some(text) => match mw_aprs::Callsign::parse(text) {
                        Err(_) => v.push(FieldError::new(field, "Enter a call sign like NW5W-13.")),
                        Ok(c) if !seen.insert(c.to_string()) => v.push(FieldError::new(
                            field,
                            "Another station already uses this call sign. Give each one its \
                             own SSID.",
                        )),
                        Ok(_) => {}
                    },
                }
            }
        }
        for (i, p) in self.stations.iter().enumerate() {
            if p.station_key.trim().is_empty() {
                v.push(FieldError::new(
                    format!("stations[{i}].station_key"),
                    "Choose a station.",
                ));
            }
            // Weather Underground and PWS Weather both key uploads by a remote station id,
            // and an upload with none is accepted by this daemon and rejected by theirs --
            // §8.5's own worked example of an error that blocks rather than warns.
            if matches!(service, "wunderground" | "pwsweather")
                && p.remote_station_id
                    .as_deref()
                    .is_none_or(|s| s.trim().is_empty())
            {
                v.push(FieldError::new(
                    format!("stations[{i}].remote_station_id"),
                    "Enter the station ID this service gave you.",
                ));
            }
        }
        v
    }
}

impl ForecastsInput {
    fn problems(&self) -> Vec<FieldError> {
        let mut v = Vec::new();
        // The `aeris_account` table's own `CHECK`, which its migration argues for: an
        // enabled account with no credential is a component that fails every tick forever
        // with a 401, and W2a Decision 30 forbids giving up on it.
        if self.enabled
            && self
                .client_id
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
        {
            v.push(FieldError::new(
                "client_id",
                "Enter the client ID from your forecast account.",
            ));
        }
        if let Some(s) = self.refresh_interval_seconds {
            if s <= 0 {
                v.push(FieldError::new(
                    "refresh_interval_seconds",
                    "Enter how many seconds to wait between refreshes.",
                ));
            }
        }
        v
    }
}

impl ListenerInput {
    fn problems(&self) -> Vec<FieldError> {
        let mut v = Vec::new();
        for (field, addr) in [
            ("listen_addr", &self.listen_addr),
            ("management_listen_addr", &self.management_listen_addr),
        ] {
            if addr.parse::<std::net::IpAddr>().is_err() {
                v.push(FieldError::new(
                    field,
                    "Enter an IP address to listen on, such as 0.0.0.0 or 127.0.0.1.",
                ));
            }
        }
        // The `listener` row's own cross-column `CHECK`: the four ports must differ.
        // Stated here because the constraint's message names none of them.
        let mut seen: Vec<(&str, u16)> = vec![
            ("http_port", self.http_port),
            ("grpc_port", self.grpc_port),
            ("management_port", self.management_port),
        ];
        if let Some(p) = self.https_port {
            seen.push(("https_port", p));
        }
        for (i, (field, port)) in seen.iter().enumerate() {
            if *port == 0 {
                v.push(FieldError::new(*field, "Enter a port between 1 and 65535."));
            }
            if seen[..i].iter().any(|(_, other)| other == port) {
                v.push(FieldError::new(
                    *field,
                    "Each port has to be different from the others.",
                ));
            }
        }
        match (
            &self.management_tls_cert_path,
            &self.management_tls_key_path,
        ) {
            (Some(_), None) => v.push(FieldError::new(
                "management_tls_key_path",
                "A certificate needs its private key as well.",
            )),
            (None, Some(_)) => v.push(FieldError::new(
                "management_tls_cert_path",
                "A private key needs its certificate as well.",
            )),
            _ => {}
        }
        v
    }
}

#[cfg(test)]
mod tests {
    /// The defect this test exists for made three of the six station types the schema
    /// admits -- `weatherlink-live`, `airgradient` and `snowgauge`, all `http_out` --
    /// impossible to create or edit through this API: omitting `streaming` was a `422` and
    /// supplying it was the configuration database's `CHECK (transport_streaming IS NULL OR
    /// COALESCE(transport_kind, '') = 'grpc_out')` failing with SQLite's own wording.
    ///
    /// W2a §4a.3 is the authority and is unambiguous: `HttpOut { auth }` has no streaming
    /// field and `GrpcOut { streaming: bool }` does.
    #[test]
    fn streaming_belongs_to_grpc_out_and_not_to_http_out() {
        let polled = TransportInput {
            kind: Some("http_out".to_string()),
            url: Some("http://192.168.1.51".to_string()),
            ..TransportInput::default()
        };
        assert!(
            polled.problems().is_empty(),
            "an http_out station with a url is storable: {:?}",
            polled.problems()
        );

        let with_streaming = TransportInput {
            streaming: Some(false),
            ..polled.clone()
        };
        let problems = with_streaming.problems();
        let fields: Vec<&str> = problems.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            vec!["transport.streaming"],
            "an http_out station carrying `streaming` is refused HERE, with a sentence, \
             rather than by the CHECK with a constraint name"
        );

        // And the converse: `grpc_out` still requires it, which is what §4a.3's
        // trigger-implication table reads at plan time.
        let grpc = TransportInput {
            kind: Some("grpc_out".to_string()),
            url: Some("https://peer.example:443".to_string()),
            ..TransportInput::default()
        };
        let problems = grpc.problems();
        let fields: Vec<&str> = problems.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, vec!["transport.streaming"]);
        let grpc = TransportInput {
            streaming: Some(true),
            ..grpc
        };
        assert!(grpc.problems().is_empty());
    }

    use super::*;

    fn station() -> StationInput {
        StationInput {
            key: Some("backyard".into()),
            name: "Backyard".into(),
            kind: "davis".into(),
            identity_kind: "fixed".into(),
            collecting: true,
            transport: TransportInput {
                kind: Some("serial".into()),
                device: Some("/dev/ttyS0".into()),
                baud: Some(19200),
                ..TransportInput::default()
            },
            ..StationInput::default()
        }
    }

    /// Nothing wrong with a complete form, which is the case every other assertion is a
    /// deviation from.
    #[test]
    fn a_complete_station_has_no_problems() {
        let c = Change::PutStation {
            key: None,
            station: station(),
        };
        assert_eq!(c.problems(), Vec::new());
    }

    /// A gauge's reference thermometer is a station and one of its outdoor temperature
    /// readings. What can be checked without the configuration is checked here.
    #[test]
    fn a_reference_thermometer_is_a_station_and_a_temperature_reading() {
        let fields = |chosen: Option<Option<&str>>, metric: Option<&str>| -> Vec<String> {
            Change::PutStation {
                key: None,
                station: StationInput {
                    snow_reference_temp_station: chosen.map(|s| s.map(str::to_string)),
                    snow_reference_temp_metric: metric.map(str::to_string),
                    ..station()
                },
            }
            .problems()
            .into_iter()
            .map(|p| {
                assert!(p.message.ends_with('.'), "{p:?}");
                p.field
            })
            .collect()
        };

        assert_eq!(
            fields(Some(Some("csi")), Some("wind_speed")),
            ["snow_reference_temp_metric"]
        );
        assert_eq!(
            fields(None, Some("out_temp")),
            ["snow_reference_temp_station"]
        );
        assert_eq!(
            fields(Some(None), Some("out_temp")),
            ["snow_reference_temp_station"]
        );
        assert_eq!(
            fields(Some(Some("")), Some("out_temp")),
            ["snow_reference_temp_station"]
        );
        assert!(fields(Some(Some("csi")), Some("out_temp")).is_empty());
        // The reading defaults to `out_temp`, so a station alone is complete.
        assert!(fields(Some(Some("csi")), None).is_empty());
        assert!(fields(Some(None), None).is_empty());
        assert!(fields(None, None).is_empty());
    }

    /// The list the form offers and the list the save accepts are one rule.
    #[test]
    fn the_reference_readings_are_the_outdoor_air_temperatures() {
        for ok in ["out_temp", "extra_temp1", "extra_temp7", "temp1", "temp10"] {
            assert!(is_reference_temperature(ok), "{ok}");
        }
        for not in [
            "in_temp",
            "soil_temp1",
            "leaf_temp1",
            "heat_index",
            "wind_speed",
            "extra_temp0",
            "extra_temp8",
            "temp11",
            "temp01",
            "temp",
            "",
        ] {
            assert!(!is_reference_temperature(not), "{not}");
        }
    }

    /// Absent and `null` are different answers: one keeps the stored thermometer and the
    /// other removes it.
    #[test]
    fn an_omitted_reference_thermometer_is_not_a_cleared_one() {
        let body = |extra: &str| -> StationInput {
            serde_json::from_str(&format!(
                r#"{{"name":"G","kind":"snowgauge","identity_kind":"fixed"{extra}}}"#
            ))
            .expect("the body parses")
        };
        assert_eq!(body("").snow_reference_temp_station, None);
        assert_eq!(
            body(r#","snow_reference_temp_station":null"#).snow_reference_temp_station,
            Some(None)
        );
        assert_eq!(
            body(r#","snow_reference_temp_station":"wx""#).snow_reference_temp_station,
            Some(Some("wx".to_string()))
        );
    }

    /// §8.5: every message says **what to type**, and lands on the field. The assertion is
    /// on the field path, because that is the half a banner cannot do.
    #[test]
    fn a_serial_station_with_no_port_names_the_port_field() {
        let mut s = station();
        s.transport.device = None;
        s.transport.baud = None;
        let problems = Change::PutStation {
            key: None,
            station: s,
        }
        .problems();
        let fields: Vec<&str> = problems.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(fields, ["transport.device", "transport.baud"]);
        assert!(problems[0].message.ends_with('.'), "{:?}", problems[0]);
    }

    /// The hostname's three stored-shape rules are three different typos and get three
    /// different sentences — a single "invalid hostname" would leave the operator guessing
    /// which of the three they made.
    #[test]
    fn each_hostname_rule_has_its_own_sentence() {
        let w = |hostname: &str| {
            Change::PutWebsite {
                id: Some(1),
                website: WebsiteInput {
                    name: "Home".into(),
                    hostname: hostname.into(),
                    ..WebsiteInput::default()
                },
            }
            .problems()
        };
        assert!(w("weather.example.com").is_empty());
        assert!(w("Weather.example.com")[0].message.contains("lower case"));
        assert!(w("weather.example.com:8080")[0].message.contains("port"));
        assert!(w("weather.example.com.")[0]
            .message
            .contains("trailing dot"));
    }

    /// A credential field is **omitted to keep**, never "sent empty to keep": `null` and a
    /// missing key both deserialise to `None`, and an empty string is a real new value the
    /// operator typed. Asserted because getting this backwards erases a working credential
    /// on every save of the page that holds it.
    #[test]
    fn an_omitted_credential_deserialises_as_absent() {
        let p: PairingInput =
            serde_json::from_str(r#"{"station_key":"backyard"}"#).expect("the body parses");
        assert_eq!(p.remote_station_key, None);
        let p: PairingInput =
            serde_json::from_str(r#"{"station_key":"backyard","remote_station_key":""}"#)
                .expect("the body parses");
        assert_eq!(p.remote_station_key.as_deref(), Some(""));
    }

    fn aprs(transport: &str, stations: &[(&str, &str)]) -> ServiceInput {
        ServiceInput {
            name: "aprs".into(),
            enabled: true,
            aprs_transport: Some(transport.into()),
            aprs_kiss_tcp_address: Some("tnc.lan:8001".into()),
            stations: stations
                .iter()
                .map(|(k, c)| PairingInput {
                    station_key: (*k).into(),
                    remote_station_id: Some((*c).into()),
                    remote_station_key: None,
                })
                .collect(),
            ..ServiceInput::default()
        }
    }

    #[test]
    fn two_aprs_is_stations_are_accepted() {
        let p = aprs("aprs-is", &[("a", "NW5W-12"), ("b", "NW5W-13")]).problems("aprs");
        assert!(p.is_empty(), "{p:?}");
    }

    #[test]
    fn a_radio_with_two_stations_names_the_stations_field() {
        let p = aprs("kiss-tcp", &[("a", "NW5W-12"), ("b", "NW5W-13")]).problems("aprs");
        assert!(p.iter().any(|e| e.field == "stations"), "{p:?}");
    }

    #[test]
    fn the_same_callsign_twice_names_the_second_row() {
        let p = aprs("aprs-is", &[("a", "NW5W-12"), ("b", "nw5w-12")]).problems("aprs");
        assert!(
            p.iter().any(|e| e.field == "stations[1].remote_station_id"),
            "{p:?}"
        );
    }

    #[test]
    fn an_aprs_station_needs_a_callsign() {
        let p = aprs("aprs-is", &[("a", "")]).problems("aprs");
        assert!(
            p.iter().any(|e| e.field == "stations[0].remote_station_id"),
            "{p:?}"
        );
        let p = aprs("aprs-is", &[("a", "not a call")]).problems("aprs");
        assert!(
            p.iter().any(|e| e.field == "stations[0].remote_station_id"),
            "{p:?}"
        );
    }

    #[test]
    fn two_wu_stations_on_one_account_are_accepted() {
        let s = ServiceInput {
            name: "wu".into(),
            enabled: true,
            stations: vec![
                PairingInput {
                    station_key: "a".into(),
                    remote_station_id: Some("KWA1".into()),
                    remote_station_key: Some("k1".into()),
                },
                PairingInput {
                    station_key: "b".into(),
                    remote_station_id: Some("KWA2".into()),
                    remote_station_key: None,
                },
            ],
            ..ServiceInput::default()
        };
        assert!(s.problems("wunderground").is_empty());
    }

    /// §2.4's own warning, and the thing that makes it a warning: it does not appear among
    /// the problems, so it cannot block the save.
    #[test]
    fn a_short_upload_interval_warns_and_does_not_block() {
        let c = Change::PutService {
            service: "wunderground".into(),
            settings: ServiceInput {
                name: "backyard".into(),
                enabled: true,
                interval_seconds: Some(30),
                stations: vec![PairingInput {
                    station_key: "backyard".into(),
                    remote_station_id: Some("KSTATION1".into()),
                    remote_station_key: None,
                }],
                ..ServiceInput::default()
            },
        };
        assert_eq!(c.problems(), Vec::new());
        assert_eq!(c.warnings().len(), 1);
        assert!(c.warnings()[0].contains("one upload a minute"));
    }

    /// The change union is discriminated on `change`, which is what lets the generated
    /// TypeScript be a narrowable union rather than an object with every field optional.
    #[test]
    fn the_union_round_trips_through_its_discriminant() {
        let body = r#"{"change":"delete_station","key":"backyard"}"#;
        let c: Change = serde_json::from_str(body).expect("the body parses");
        assert_eq!(c.as_str(), "delete_station");
        assert_eq!(serde_json::to_string(&c).expect("serialises"), body);
    }

    /// The four ports have to differ, and the refusal names the field rather than the
    /// constraint — `listener`'s cross-column `CHECK` mentions none of them.
    #[test]
    fn two_equal_ports_name_the_second_one() {
        let c = Change::PutListener {
            listener: ListenerInput {
                listen_addr: "0.0.0.0".into(),
                http_port: 8080,
                https_port: None,
                grpc_port: 50051,
                management_listen_addr: "127.0.0.1".into(),
                management_port: 8080,
                management_tls_cert_path: None,
                management_tls_key_path: None,
            },
        };
        let problems = c.problems();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].field, "management_port");
    }

    fn units_problems(units: UnitsInput) -> Vec<FieldError> {
        Change::PutWebsite {
            id: Some(1),
            website: WebsiteInput {
                name: "home".into(),
                units: Some(units),
                ..Default::default()
            },
        }
        .problems()
    }

    #[test]
    fn a_website_takes_a_preset_and_overrides() {
        let problems = units_problems(UnitsInput {
            preset: "metric".into(),
            speed: Some("kn".into()),
            ..Default::default()
        });
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn an_unknown_preset_is_a_field_error() {
        let problems = units_problems(UnitsInput {
            preset: "imperial".into(),
            ..Default::default()
        });
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].field, "units.preset");
        assert_eq!(
            problems[0].message,
            mw_types::units::UnitError::UnknownPreset("imperial".into()).to_string()
        );
    }

    #[test]
    fn a_unit_from_another_quantity_is_a_field_error() {
        let problems = units_problems(UnitsInput {
            preset: "us".into(),
            speed: Some("degC".into()),
            ..Default::default()
        });
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].field, "units.speed");
        assert_eq!(
            problems[0].message,
            "speed cannot be degC. Use one of: mph, km/h, m/s, kn."
        );
    }

    fn key_problems(key: &str) -> Vec<FieldError> {
        Change::PutWebsite {
            id: Some(1),
            website: WebsiteInput {
                name: "home".into(),
                json_api_key: Some(key.into()),
                ..Default::default()
            },
        }
        .problems()
    }

    #[test]
    fn a_json_api_key_is_empty_or_printable_ascii_up_to_the_limit() {
        for ok in ["", "abc-DEF_123", &"k".repeat(JSON_API_KEY_MAX), "a.b~c!"] {
            assert!(key_problems(ok).is_empty(), "{ok:?}");
        }
        for bad in [" abc", "abc ", "a b", "a\tb", "a\u{7f}b", "café"] {
            let problems = key_problems(bad);
            assert_eq!(problems.len(), 1, "{bad:?}");
            assert_eq!(problems[0].field, "json_api_key");
            assert_eq!(
                problems[0].message,
                "Use letters, digits and punctuation only, with no spaces."
            );
        }
        let problems = key_problems(&"k".repeat(JSON_API_KEY_MAX + 1));
        assert_eq!(problems.len(), 1);
        assert_eq!(
            problems[0].message,
            "Keep the key to 128 characters or fewer."
        );
    }

    #[test]
    fn leaving_units_out_is_not_a_problem() {
        let problems = Change::PutWebsite {
            id: None,
            website: WebsiteInput {
                name: "home".into(),
                ..Default::default()
            },
        }
        .problems();
        assert!(problems.is_empty(), "{problems:?}");
    }

    /// The migration's `CHECK` lists and the API's validation must admit the same codes, or a
    /// value one accepts is one the other refuses.
    #[test]
    fn every_unit_the_schema_allows_is_one_the_api_accepts() {
        let sql = include_str!("../../../migrations/config/20261214120000_data_api_v2.sql");
        let list = |column: &str| -> Vec<String> {
            let line = sql
                .lines()
                .find(|l| l.contains(&format!("{column} IN (")))
                .unwrap_or_else(|| panic!("a CHECK for {column}"));
            let inner = line
                .split_once(" IN (")
                .and_then(|(_, rest)| rest.split_once(')'))
                .map(|(inner, _)| inner)
                .expect("an IN list");
            inner
                .split(',')
                .map(|c| c.trim().trim_matches('\'').to_string())
                .collect()
        };

        let presets: Vec<String> = mw_types::units::Preset::ALL
            .iter()
            .map(|p| p.code().to_string())
            .collect();
        assert_eq!(list("unit_preset"), presets);
        for q in mw_types::QUANTITIES.iter() {
            let choices: Vec<String> = q.choices.iter().map(|c| c.to_string()).collect();
            assert_eq!(list(&format!("unit_{}", q.name)), choices, "{}", q.name);
        }
    }
}
