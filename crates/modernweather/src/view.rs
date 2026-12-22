//! The two translations between the management API's types and the configuration
//! database's, in the one crate allowed to name both.
//!
//! `mw-api-mgmt` owns what a request body is and may not name `mw-store`; `mw-store` owns
//! what a column is and may not name a route. The copy between them is the same one
//! [`crate::config`] already makes column-into-field for every registrar, and it buys the
//! same property: the API cannot grow a query and the store cannot grow a route.
//!
//! # The direction that matters more
//!
//! [`of`] is the read, and the rule it enforces is **D-67**'s: a credential is reported as
//! *whether* and never as *what*. There is no redaction anywhere in this file, because a
//! redacted field is a value a client can round-trip back into a `PUT` -- which is how
//! `"********"` becomes a stored password eight asterisks long.
//!
//! [`into_store_change`] is the write, and its rule is the mirror: an **omitted** credential
//! means "keep the stored one", never "clear it". That is why no `PUT` can erase a secret and
//! why clearing one is an action of its own.

use chrono::{Datelike as _, Utc};
use std::collections::{BTreeMap, BTreeSet};

use mw_api_mgmt::change::{Change as ApiChange, ServiceInput, StationInput};
use mw_api_mgmt::view::{
    ConfigView, Credential, ForecastsView, ListenerView, NodeView, PairingView, ServiceView,
    StationView, StorageView, TransportView, UnitsView, WebsiteView,
};
use mw_api_mgmt::FieldError;
use mw_store::{ReferenceTempWrite, SeasonAdjustmentWrite};
use secrecy::ExposeSecret;
use sqlx::SqlitePool;

use crate::config::Config;

/// What a station's hardware type is called on screen (W5 §0.2).
///
/// The left column is the `stations.type` column's own `CHECK` list, which is the frozen
/// contract's spelling; the right is what an operator reads. A type this build does not know
/// renders as itself rather than as a blank -- a station whose kind came from a newer
/// migration should still be listable.
fn kind_display(kind: &str) -> String {
    match kind {
        "campbellscientific" => "Campbell Scientific station",
        "davis" => "Davis station",
        "snowgauge" => "Snow depth sensor",
        "ambient-customized" => "Ambient Weather station (sends to us)",
        "airgradient" => "AirGradient air-quality sensor",
        "weatherlink-live" => "WeatherLink Live station",
        other => other,
    }
    .to_string()
}

/// What an upload service is called on screen (W5 §0.2).
fn service_display(kind: &str) -> String {
    match kind {
        "wunderground" => "Weather Underground",
        "pwsweather" => "PWS Weather",
        // Kept verbatim (§0.3): the audience holds a callsign.
        "aprs" => "APRS / CWOP",
        other => other,
    }
    .to_string()
}

/// The configuration, as a read returns it — **every secret omitted**.
pub fn of(cfg: &Config, generation: u64) -> ConfigView {
    let services = services(cfg);
    let forecasts = forecasts(cfg);
    // One clock read for the whole document, so two stations in the same zone cannot be
    // labelled with two different seasons by a view that straddled 1 October.
    let now = Utc::now();

    // Which services each station's readings go to, for the station page's read-only
    // "Shared with:" line. Computed once here rather than per station, which is also what
    // keeps it consistent with the per-service pages: one source, two renderings.
    let mut shared: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for s in &services {
        for p in &s.stations {
            shared
                .entry(p.station_key.as_str())
                .or_default()
                .insert(s.service.as_str());
        }
    }
    if let Some(f) = &forecasts {
        for key in &f.stations {
            shared.entry(key.as_str()).or_default().insert("forecasts");
        }
    }

    ConfigView {
        generation,
        node: cfg.node.as_ref().map(|n| NodeView {
            name: n.node_name.clone(),
            // Hyphenated, because that is how the owner will paste it into a peer's
            // configuration. The column is 16 raw bytes; a hex blob is not an identifier a
            // person can compare by eye.
            node_id: uuid_string(&n.node_id),
            timezone: n.timezone.clone(),
            spool_path: n.spool_path.clone(),
            spool_ceiling_bytes: n.spool_ceiling_bytes,
            spool_max_lag_seconds: n.spool_max_lag_seconds,
        }),
        listener: ListenerView {
            listen_addr: cfg.listener.listen_addr.clone(),
            http_port: cfg.listener.http_port,
            https_port: cfg.listener.https_port,
            grpc_port: cfg.listener.grpc_port,
            management_listen_addr: cfg.listener.management_listen_addr.clone(),
            // What the socket is actually on, which differs from the configured address
            // until M7-2 gives this API something to authenticate.
            management_bound_addr: cfg
                .management_addr()
                .map(|a| a.ip().to_string())
                .unwrap_or_else(|_| cfg.listener.management_listen_addr.clone()),
            management_port: cfg.listener.management_port,
            management_tls_cert_path: cfg.listener.management_tls_cert_path.clone(),
            management_tls_key_path: cfg.listener.management_tls_key_path.clone(),
        },
        stations: cfg
            .stations
            .iter()
            .map(|r| StationView {
                key: r.station_key.clone(),
                id: r.id,
                name: r.name.clone(),
                kind: r.kind.clone(),
                kind_display: kind_display(&r.kind),
                collecting: r.enabled,
                identity_kind: r.identity_kind.clone(),
                presented_key: r.presented_key.clone(),
                protocol_secret: Credential::of(r.ingest_secret_hash.as_ref()),
                latitude: r.latitude,
                longitude: r.longitude,
                altitude_m: r.altitude_m,
                timezone: r.timezone.clone(),
                wind_dir_correction_degrees: r.wind_dir_correction_degrees,
                snow_base_distance_mm: r.snow_base_distance_mm,
                snow_season_adjustment_in: r.snow_season_adjustment_mm.map(inches_of),
                snow_season_adjustment_season: season_adjustment_label(
                    r.snow_season_adjustment_mm,
                    r.snow_season_adjustment_set_at,
                    r.timezone.as_deref(),
                    now,
                ),
                snow_reference_temp_station: r.snow_reference_temp_station.clone(),
                snow_reference_temp_metric: r.snow_reference_temp_metric.clone(),
                transport: TransportView {
                    kind: r.transport_kind.clone(),
                    device: r.transport_dev.clone(),
                    baud: r.transport_baud,
                    host: r.transport_host.clone(),
                    port: r.transport_port,
                    url: r.transport_url.clone(),
                    method: r.transport_method.clone(),
                    streaming: r.transport_streaming,
                    topic: r.transport_topic.clone(),
                    mount: r.transport_mount.clone(),
                    group: r.transport_group.clone(),
                    tls_ca_path: r.transport_tls_ca_path.clone(),
                    tls_cert_path: r.transport_tls_cert_path.clone(),
                    tls_key_path: r.transport_tls_key_path.clone(),
                    credential: Credential::of(r.transport_auth.as_ref()),
                },
                sensor_mapping: r.wll_sensor_mapping.clone(),
                poll_interval_seconds: r.wll_poll_interval_seconds,
                shared_with: shared
                    .get(r.station_key.as_str())
                    .map(|set| set.iter().map(|s| (*s).to_string()).collect())
                    .unwrap_or_default(),
            })
            .collect(),
        websites: cfg
            .websites
            .iter()
            .map(|w| WebsiteView {
                id: w.id,
                name: w.name.clone(),
                hostname: w.hostname.clone(),
                page_title: w.page_title.clone(),
                about_station_html: w.about_station_html.clone(),
                primary_station_key: w.primary_station_key.clone(),
                snow_enabled: w.snow_enabled,
                snow_station_key: w.snow_station_key.clone(),
                air_quality_enabled: w.air_quality_enabled,
                air_quality_station_key: w.air_quality_station_key.clone(),
                is_portal: w.is_portal,
                apple_app_id: w.apple_app_id.clone(),
                radar_enabled: w.radar_enabled,
                // **Not the token** (§1.5): the screen shows "Registered on …" and a
                // Re-register action. `radar_registered_at` is not on the row this crate
                // reads, so the presence of a token is what says it is registered -- which
                // is the same fact the column's own `CHECK` ties them together with.
                radar_registered_at: None,
                json_api_key: w.json_api_key.clone(),
                tls_cert_path: w.tls_cert_path.clone(),
                tls_key_path: w.tls_key_path.clone(),
                is_default_tls: w.is_default_tls,
                units: UnitsView {
                    preset: w.units.preset.clone(),
                    temperature: w.units.temperature.clone(),
                    speed: w.units.speed.clone(),
                    pressure: w.units.pressure.clone(),
                    rain: w.units.rain.clone(),
                    snow: w.units.snow.clone(),
                    distance: w.units.distance.clone(),
                },
            })
            .collect(),
        storage: cfg.weather_database.as_ref().map(|db| {
            let (host, database) = split_pg_url(db.url.expose_secret());
            StorageView {
                id: 1,
                host,
                database,
                connection: Credential { is_set: true },
            }
        }),
        services,
        forecasts,
        mqtt: mqtt(cfg),
    }
}

/// The upload services, one entry per `uploader` row.
///
/// Built from `cfg.declared_uploaders`, which is **one row per pairing** -- so the rows are
/// folded back by service here. The fold is by `kind` rather than by `name`, because `kind`
/// is the path segment.
fn services(cfg: &Config) -> Vec<ServiceView> {
    let mut by_kind: BTreeMap<String, ServiceView> = BTreeMap::new();
    for row in &cfg.services {
        let kind = row.kind.as_str().to_string();
        let entry = by_kind.entry(kind.clone()).or_insert_with(|| ServiceView {
            service: kind.clone(),
            display: service_display(&kind),
            name: row.name.clone(),
            enabled: row.enabled,
            interval_seconds: row.interval_seconds,
            api_endpoint: row.api_endpoint.clone(),
            aprs_symbol_table: row.aprs_symbol_table.clone(),
            aprs_symbol_code: row.aprs_symbol_code.clone(),
            aprs_comment: row.aprs_comment.clone(),
            aprs_server: row.aprs_server.clone(),
            aprs_transport: row.aprs_transport.clone(),
            aprs_kiss_serial_device: row.aprs_kiss_serial_device.clone(),
            aprs_kiss_serial_baud: row.aprs_kiss_serial_baud,
            aprs_kiss_tcp_address: row.aprs_kiss_tcp_address.clone(),
            aprs_kiss_path: row.aprs_kiss_path.clone(),
            aprs_kiss_destination: row.aprs_kiss_destination.clone(),
            stations: Vec::new(),
        });
        if let Some(station) = &row.station_key {
            entry.stations.push(PairingView {
                station_key: station.clone(),
                remote_station_id: row.remote_station_id.clone(),
                remote_station_key: Credential::of(row.remote_station_key.as_ref()),
            });
        }
    }
    by_kind.into_values().collect()
}

/// Forecasts and alerts, from the `aeris_account` row and its pairings.
fn forecasts(cfg: &Config) -> Option<ForecastsView> {
    let row = cfg.aeris_account.as_ref()?;
    Some(ForecastsView {
        enabled: row.enabled,
        client_id: row.client_id.clone(),
        client_secret: Credential::of(row.client_secret.as_ref()),
        api_endpoint: row.api_endpoint.clone(),
        refresh_interval_seconds: row.refresh_interval_seconds,
        stations: cfg
            .declared_aeris
            .iter()
            .map(|s| s.key.as_str().to_string())
            .collect(),
    })
}

/// The MQTT output, from the `mqtt_output` row and its stations.
fn mqtt(cfg: &Config) -> Option<mw_api_mgmt::mqtt::MqttView> {
    let row = cfg.mqtt_output.as_ref()?;
    Some(mw_api_mgmt::mqtt::MqttView {
        enabled: row.enabled,
        host: row.host.clone(),
        port: row.port,
        tls: row.tls,
        username: row.username.clone(),
        password: Credential::of(row.password.as_ref()),
        interval_seconds: row.interval_seconds,
        stale_after_seconds: row.stale_after_seconds,
        all_stations: row.all_stations,
        stations: row.stations.clone(),
        topic_prefix: row.topic_prefix.clone(),
        discovery_prefix: row.discovery_prefix.clone(),
    })
}

/// `node.node_id`'s 16 bytes as a hyphenated UUID.
///
/// By hand rather than through a `uuid` crate, because adding one to `[workspace.dependencies]`
/// would be a **D-32** amendment for a sixteen-byte string format -- and `UUIDv7`'s layout is
/// already assumed by the column's own `CHECK (length(node_id) = 16)`.
fn uuid_string(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(36);
    for (i, b) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            s.push('-');
        }
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// The host and the database name out of a PostgreSQL URL, with the credential left behind.
///
/// Parsed by hand rather than with a URL crate, for [`uuid_string`]'s reason and one more:
/// this has to be **incapable** of returning the password, and the way to guarantee that is
/// to take only the two substrings that are wanted.
fn split_pg_url(url: &str) -> (String, String) {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    // Everything before the last `@` is `user:password`, and the last one is what separates
    // them: a password may legitimately contain one.
    let authority = rest.rsplit_once('@').map(|(_, a)| a).unwrap_or(rest);
    let (hostport, tail) = authority.split_once('/').unwrap_or((authority, ""));
    let database = tail.split(['?', '#']).next().unwrap_or("").to_string();
    (hostport.to_string(), database)
}

/// A management API change, as the statements that apply it.
///
/// Fallible because two of them need something the body does not carry: a new station needs
/// the node's identity to own it, and a protocol secret has to be **hashed** before it is
/// stored. Both are reported as field errors rather than as internal failures, because both
/// are things the operator can act on -- a node that has never started has no identity to
/// own a station, and that is a sentence rather than a `500`.
pub async fn into_store_change(
    change: &ApiChange,
    pool: &SqlitePool,
) -> Result<mw_store::Change, Vec<FieldError>> {
    Ok(match change {
        ApiChange::PutStation { key, station } => {
            let key = key
                .clone()
                .or_else(|| station.key.clone())
                .unwrap_or_default();
            mw_store::Change::PutStation(station_write(key, station, pool).await?)
        }
        ApiChange::DeleteStation { key } => mw_store::Change::DeleteStation(key.clone()),
        ApiChange::ClearStationSecret { key } => mw_store::Change::ClearIngestSecret(key.clone()),
        ApiChange::PutWebsite { id, website } => {
            // Both are "leave out to keep", so an edit that does not mention them reads
            // what is stored.
            let stored = match id {
                Some(id) if website.units.is_none() || website.json_api_key.is_none() => {
                    stored_website(*id, pool).await
                }
                _ => None,
            };
            mw_store::Change::PutWebsite(mw_store::WebsiteWrite {
                id: *id,
                name: website.name.clone(),
                hostname: website.hostname.clone(),
                page_title: website.page_title.clone(),
                about_station_html: website.about_station_html.clone(),
                primary_station_key: blank_to_none(&website.primary_station_key),
                snow_enabled: website.snow_enabled,
                snow_station_key: blank_to_none(&website.snow_station_key),
                air_quality_enabled: website.air_quality_enabled,
                air_quality_station_key: blank_to_none(&website.air_quality_station_key),
                is_portal: website.is_portal,
                apple_app_id: website.apple_app_id.clone(),
                tls_cert_path: blank_to_none(&website.tls_cert_path),
                tls_key_path: blank_to_none(&website.tls_key_path),
                is_default_tls: website.is_default_tls,
                json_api_key: match &website.json_api_key {
                    Some(key) => key.clone(),
                    None => stored
                        .as_ref()
                        .map(|w| w.json_api_key.clone())
                        .unwrap_or_default(),
                },
                units: match (&website.units, id) {
                    (None, Some(_)) => website_units(None, stored.map(|w| w.units)),
                    (units, _) => website_units(units.as_ref(), None),
                },
            })
        }
        ApiChange::DeleteWebsite { id } => mw_store::Change::DeleteWebsite(*id),
        ApiChange::RegisterRadar { id, radar } => mw_store::Change::RegisterRadar {
            website: *id,
            token: radar.token.clone(),
        },
        ApiChange::UnregisterRadar { id } => mw_store::Change::UnregisterRadar(*id),
        ApiChange::PutStorage { storage } => {
            mw_store::Change::PutWeatherDatabase(storage.url.clone())
        }
        ApiChange::DeleteStorage => mw_store::Change::DeleteWeatherDatabase,
        ApiChange::PutService { service, settings } => {
            mw_store::Change::PutService(service_write(service, settings))
        }
        ApiChange::DeleteService { service } => mw_store::Change::DeleteService(service.clone()),
        ApiChange::PutForecasts { forecasts } => mw_store::Change::PutAeris(mw_store::AerisWrite {
            enabled: forecasts.enabled,
            client_id: blank_to_none(&forecasts.client_id),
            // `.filter`, like `remote_station_key` and `protocol_secret`: for a
            // credential `None` means "keep" and `Some("")` would mean "store an empty
            // secret", and `config_admin`'s `.or(kept)` reads the latter as a write. An
            // API client sending `"client_secret": ""` destroyed a working account.
            client_secret: forecasts.client_secret.clone().filter(|v| !v.is_empty()),
            api_endpoint: blank_to_none(&forecasts.api_endpoint),
            refresh_interval_seconds: forecasts.refresh_interval_seconds,
            stations: forecasts.stations.clone(),
        }),
        ApiChange::DeleteForecasts => mw_store::Change::DeleteAeris,
        ApiChange::PutMqtt { mqtt } => mw_store::Change::PutMqtt(mw_store::MqttWrite {
            enabled: mqtt.enabled,
            host: mqtt.host.trim().to_string(),
            port: mqtt.port,
            tls: mqtt.tls,
            username: blank_to_none(&mqtt.username),
            // Secret: an empty box means "keep the stored one".
            password: mqtt.password.clone().filter(|v| !v.is_empty()),
            interval_seconds: mqtt.interval_seconds,
            stale_after_seconds: mqtt.stale_after_seconds,
            all_stations: mqtt.all_stations,
            stations: mqtt.stations.clone(),
            topic_prefix: blank_to_none(&mqtt.topic_prefix),
            discovery_prefix: blank_to_none(&mqtt.discovery_prefix),
        }),
        ApiChange::DeleteMqtt => mw_store::Change::DeleteMqtt,
        ApiChange::PutListener { listener } => {
            mw_store::Change::PutListener(mw_store::ListenerWrite {
                listen_addr: listener.listen_addr.clone(),
                http_port: i64::from(listener.http_port),
                https_port: listener.https_port.map(i64::from),
                grpc_port: i64::from(listener.grpc_port),
                management_listen_addr: listener.management_listen_addr.clone(),
                management_port: i64::from(listener.management_port),
                management_tls_cert_path: blank_to_none(&listener.management_tls_cert_path),
                management_tls_key_path: blank_to_none(&listener.management_tls_key_path),
            })
        }
    })
}

/// An empty string is an operator clearing a field, which the column stores as NULL.
///
/// `Some("")` and `None` are the same intention on a text input and have to become the same
/// column value: a `primary_station_key` of `""` would be a foreign key to a station that
/// cannot exist, and the `CHECK`s that pair a certificate with its key read `IS NULL`.
///
/// **The exception is a credential**, which is why this is not applied to one: an omitted
/// credential keeps the stored value, so `None` and `Some("")` have to stay distinguishable
/// there.
/// The units a website write stores: the body's, else the edited row's, else the default.
fn website_units(
    input: Option<&mw_api_mgmt::change::UnitsInput>,
    stored: Option<mw_store::WebsiteUnits>,
) -> mw_store::WebsiteUnits {
    match input {
        Some(u) => mw_store::WebsiteUnits {
            preset: u.preset.clone(),
            temperature: blank_to_none(&u.temperature),
            speed: blank_to_none(&u.speed),
            pressure: blank_to_none(&u.pressure),
            rain: blank_to_none(&u.rain),
            snow: blank_to_none(&u.snow),
            distance: blank_to_none(&u.distance),
        },
        None => stored.unwrap_or_default(),
    }
}

/// The units website `id` has stored, if it exists.
async fn stored_website(id: i64, pool: &SqlitePool) -> Option<mw_store::config_db::WebsiteRow> {
    mw_store::config_db::websites(pool)
        .await
        .ok()?
        .into_iter()
        .find(|w| w.id == id)
}

fn blank_to_none(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Which snow season an adjustment is counting toward, for the operator to read.
///
/// **This exists because the operator never typed a date.** The amount is scoped to the
/// season it was entered in, and that inference has one case it gets wrong: an amount
/// entered in early October for a storm from the previous winter lands on the new season.
/// Printing the season makes that visible and correctable rather than a silent surprise in
/// a total.
///
/// `"ended"` for an adjustment whose season has rolled over. It is no longer counting
/// toward anything — which is the whole point of scoping it — and the operator's cue to
/// clear it or enter it again.
///
/// The season boundary is computed in the **station's** zone, which is D-24's rule that
/// every calendar quantity is the station's. A station with no usable zone gets no label
/// rather than a wrong one: such a station has no snow components planned either
/// (`mw_pipeline::snow::register` refuses it by name), so there is no total for the
/// adjustment to be counting toward in the first place.
fn season_adjustment_label(
    amount_mm: Option<f64>,
    set_at: Option<i64>,
    timezone: Option<&str>,
    now: chrono::DateTime<Utc>,
) -> Option<String> {
    let (_, set_at) = amount_mm.zip(set_at)?;
    let set_at = chrono::DateTime::from_timestamp_secs(set_at)?;
    let zone = mw_component::Zone::new(timezone?).ok()?;
    let entered_in = mw_pipeline::snow::units::season_start(set_at, zone)?;
    let current = mw_pipeline::snow::units::season_start(now, zone)?;
    if entered_in != current {
        return Some("ended".to_string());
    }
    // `2025-26`, from the October the season began in.
    let year = entered_in.with_timezone(&chrono::Utc).year();
    Some(format!("{year}-{:02}", (year + 1) % 100))
}

/// The amount an operator typed, as the decision a save makes about the two columns.
///
/// **The stamp moves exactly when an amount is entered.** That is the rule the owner signed
/// off on 2026-11-22, and both halves of it are load-bearing. Stamping on *every* save would
/// be a bug with a year's fuse on it: it would push last winter's correction into this
/// winter the next time somebody renamed the station or moved its coordinates. Stamping only
/// when the amount *differs* from the stored one — which is how this was first written — has
/// the opposite failure, and it is the one an operator hits: miss a storm of the same size
/// two winters running, type the same number, and nothing moves, so the correction silently
/// counts toward a season that has ended.
///
/// So the field is three-state and the stored value is not consulted at all.
/// [`ApiChange`]'s own field documents the three; what they mean here:
///
/// * absent → [`SeasonAdjustmentWrite::Keep`], resolved against the stored row inside
///   `mw_store` by the same read that keeps an un-retyped credential.
/// * `null`, or a number that is not a usable amount → [`SeasonAdjustmentWrite::Clear`]. The
///   season goes with the amount: an amount with no season has nothing to belong to.
/// * a usable amount → [`SeasonAdjustmentWrite::Set`], in the column's millimetres, stamped
///   `now`.
///
/// A zero, a negative and a non-finite are all `Clear` rather than a stored value: the
/// request never reaches here with one (`StationInput::problems` refuses them on the field,
/// and the column's `CHECK` is `> 0`), and of the two readings of "the operator submitted
/// something that is not an amount", "they want no adjustment" is the one that cannot
/// invent a season total.
fn season_adjustment_write(entered: Option<Option<f64>>, now: i64) -> SeasonAdjustmentWrite {
    match entered {
        None => SeasonAdjustmentWrite::Keep,
        Some(supplied) => match supplied.filter(|v| v.is_finite() && *v > 0.0) {
            Some(inches) => SeasonAdjustmentWrite::Set {
                amount_mm: inches * mw_pipeline::snow::units::MM_PER_INCH,
                set_at: now,
            },
            None => SeasonAdjustmentWrite::Clear,
        },
    }
}

/// Millimetres back into the inches the operator typed, rounded to what they can type.
///
/// `12 * 25.4 / 25.4` is `11.999999999999998` in binary floating point, and that is what
/// the form would put back in the box — a sixteen-digit number on the field they entered
/// `12` into. Two decimals is a thousandth of an inch, which is below the resolution of any
/// storm report and four orders of magnitude above the noise.
fn inches_of(mm: f64) -> f64 {
    (mm / mw_pipeline::snow::units::MM_PER_INCH * 100.0).round() / 100.0
}

/// The thermometer a gauge's form named, as the decision a save makes about the two columns.
///
/// * the station field absent → [`ReferenceTempWrite::Keep`]: a body that does not mention
///   the setting leaves the stored one alone.
/// * `null` or blank → none.
/// * a key → that station and the named reading, `out_temp` when none is named.
///
/// A station that is not a snow gauge has no totals to consult anything, so it stores none
/// whatever it sent.
fn reference_temp_write(station: &StationInput) -> ReferenceTempWrite {
    if station.kind != SNOW_GAUGE {
        return ReferenceTempWrite::Set(None);
    }
    match &station.snow_reference_temp_station {
        None => ReferenceTempWrite::Keep,
        Some(chosen) => ReferenceTempWrite::Set(
            chosen
                .as_deref()
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .map(|k| {
                    let metric = station
                        .snow_reference_temp_metric
                        .as_deref()
                        .filter(|m| !m.is_empty())
                        .unwrap_or("out_temp");
                    (k.to_string(), metric.to_string())
                }),
        ),
    }
}

/// `stations.type` for a snow depth sensor.
const SNOW_GAUGE: &str = "snowgauge";

async fn station_write(
    key: String,
    station: &StationInput,
    pool: &SqlitePool,
) -> Result<mw_store::StationWrite, Vec<FieldError>> {
    // Hashed here, by the function that lives beside the one that verifies it -- which is
    // the only arrangement in which the two cannot disagree about the algorithm
    // (`mw_store::registry::hash_ingest_secret`'s own note).
    let ingest_secret_hash = match station.protocol_secret.as_deref().filter(|s| !s.is_empty()) {
        Some(secret) => Some(
            mw_store::hash_ingest_secret(&secrecy::SecretString::from(secret.to_string()))
                .map_err(|_| {
                    vec![FieldError::new(
                        "protocol_secret",
                        "That secret could not be stored. Try a different one.",
                    )]
                })?,
        ),
        None => None,
    };

    // The two things about a gauge's thermometer that need the configuration: it is
    // another station, and that station exists. Not a foreign key in the schema (its
    // migration has why), so this is where a stale or mistyped key is refused.
    let snow_reference_temp = reference_temp_write(station);
    if let ReferenceTempWrite::Set(Some((other, _))) = &snow_reference_temp {
        if *other == key {
            return Err(vec![FieldError::new(
                "snow_reference_temp_station",
                "Pick a different station.",
            )]);
        }
        if !station_exists(other, pool).await {
            return Err(vec![FieldError::new(
                "snow_reference_temp_station",
                "That station no longer exists.",
            )]);
        }
    }

    // Only an insert needs an owner, and only a node that has started has one to give.
    let owning_node_id = match station_exists(&key, pool).await {
        true => None,
        false => {
            let mut conn = pool.acquire().await.map_err(|_| {
                vec![FieldError::new(
                    "",
                    "The configuration database could not be read.",
                )]
            })?;
            let node = mw_store::config_db::node(&mut *conn).await.map_err(|_| {
                vec![FieldError::new(
                    "",
                    "The configuration database could not be read.",
                )]
            })?;
            Some(
                node.ok_or_else(|| {
                    vec![FieldError::new(
                        "",
                        "This daemon has no identity yet, so it cannot own a station. Start \
                         it once to create one.",
                    )]
                })?
                .node_id,
            )
        }
    };

    Ok(mw_store::StationWrite {
        station_key: key,
        id: None,
        name: station.name.clone(),
        kind: station.kind.clone(),
        enabled: station.collecting,
        owning_node_id,
        identity_kind: station.identity_kind.clone(),
        presented_key: blank_to_none(&station.presented_key),
        ingest_secret_hash,
        latitude: station.latitude,
        longitude: station.longitude,
        altitude_m: station.altitude_m,
        timezone: blank_to_none(&station.timezone),
        wind_dir_correction_degrees: station.wind_dir_correction_degrees,
        snow_base_distance_mm: station.snow_base_distance_mm,
        season_adjustment: season_adjustment_write(
            station.snow_season_adjustment_in,
            Utc::now().timestamp(),
        ),
        snow_reference_temp,
        transport_kind: blank_to_none(&station.transport.kind),
        transport_dev: blank_to_none(&station.transport.device),
        transport_baud: station.transport.baud,
        transport_host: blank_to_none(&station.transport.host),
        transport_port: station.transport.port,
        transport_url: blank_to_none(&station.transport.url),
        transport_method: blank_to_none(&station.transport.method),
        transport_auth: station
            .transport
            .credential
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        transport_streaming: station.transport.streaming,
        transport_mount: blank_to_none(&station.transport.mount),
        transport_group: blank_to_none(&station.transport.group),
        transport_topic: blank_to_none(&station.transport.topic),
        transport_tls_ca_path: blank_to_none(&station.transport.tls_ca_path),
        transport_tls_cert_path: blank_to_none(&station.transport.tls_cert_path),
        transport_tls_key_path: blank_to_none(&station.transport.tls_key_path),
        wll_sensor_mapping: blank_to_none(&station.sensor_mapping),
        wll_poll_interval_seconds: station.poll_interval_seconds,
    })
}

/// Whether a station with this key is already stored.
///
/// A read outside the write transaction, which is safe for exactly one reason: all it
/// decides is whether to *offer* an owning node id, and `apply` re-reads the row inside the
/// transaction to choose between `INSERT` and `UPDATE`. A concurrent create would make this
/// answer `false` and the insert collide, which the key's `UNIQUE` refuses by name.
async fn station_exists(key: &str, pool: &SqlitePool) -> bool {
    sqlx::query("SELECT 1 FROM stations WHERE station_key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .is_some()
}

fn service_write(service: &str, s: &ServiceInput) -> mw_store::ServiceWrite {
    mw_store::ServiceWrite {
        kind: service.to_string(),
        id: None,
        name: s.name.clone(),
        enabled: s.enabled,
        interval_seconds: s.interval_seconds,
        api_endpoint: blank_to_none(&s.api_endpoint),
        aprs_symbol_table: blank_to_none(&s.aprs_symbol_table),
        aprs_symbol_code: blank_to_none(&s.aprs_symbol_code),
        aprs_comment: blank_to_none(&s.aprs_comment),
        aprs_server: blank_to_none(&s.aprs_server),
        aprs_transport: blank_to_none(&s.aprs_transport),
        aprs_kiss_serial_device: blank_to_none(&s.aprs_kiss_serial_device),
        aprs_kiss_serial_baud: s.aprs_kiss_serial_baud,
        aprs_kiss_tcp_address: blank_to_none(&s.aprs_kiss_tcp_address),
        aprs_kiss_path: blank_to_none(&s.aprs_kiss_path),
        aprs_kiss_destination: blank_to_none(&s.aprs_kiss_destination),
        pairings: s
            .stations
            .iter()
            .map(|p| mw_store::Pairing {
                station_key: p.station_key.clone(),
                remote_station_id: blank_to_none(&p.remote_station_id),
                remote_station_key: p.remote_station_key.clone().filter(|v| !v.is_empty()),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {

    /// A form that sends units stores them; one that leaves them out keeps what an edited
    /// website had, and gives a new one the column default.
    #[test]
    fn a_website_write_carries_the_units_the_body_states() {
        use mw_api_mgmt::change::UnitsInput;
        use mw_store::WebsiteUnits;
        let metric_knots = UnitsInput {
            preset: "metric".into(),
            speed: Some("kn".into()),
            rain: Some(String::new()),
            ..Default::default()
        };
        let stored = WebsiteUnits {
            preset: "uk".into(),
            pressure: Some("mmHg".into()),
            ..Default::default()
        };

        assert_eq!(
            super::website_units(Some(&metric_knots), Some(stored.clone())),
            WebsiteUnits {
                preset: "metric".into(),
                speed: Some("kn".into()),
                ..Default::default()
            },
            "an empty override follows the preset"
        );
        assert_eq!(super::website_units(None, Some(stored.clone())), stored);
        assert_eq!(super::website_units(None, None), WebsiteUnits::default());
    }

    /// **The rule the owner signed off on 2026-11-22**: the season stamp records when an
    /// amount was entered, so it moves when one is entered and at no other time.
    ///
    /// Both halves have a year-long fuse on them. Stamping every save would re-stamp last
    /// winter's correction into this winter the next time somebody renamed the station.
    /// Stamping only when the amount *differs* from the stored one — which is how this was
    /// first written — fails the operator who misses a same-sized storm two winters running:
    /// they type the same number and the correction stays stamped in a season that has
    /// ended. Neither is visible on the form, so the distinction lives in the request.
    #[test]
    fn an_amount_is_stamped_when_it_is_entered_and_an_absent_field_is_not() {
        const NOV_2026: i64 = 1_795_000_000;
        let twelve_in_mm = 12.0 * mw_pipeline::snow::units::MM_PER_INCH;

        // The field was not supplied: an edit to some other field on the station. Nothing
        // here knows or asks what is stored -- `mw_store` keeps it, by the same read that
        // keeps a credential the form did not retype.
        assert_eq!(
            super::season_adjustment_write(None, NOV_2026),
            SeasonAdjustmentWrite::Keep
        );

        // The operator entered twelve inches. Stamped now, and in millimetres.
        assert_eq!(
            super::season_adjustment_write(Some(Some(12.0)), NOV_2026),
            SeasonAdjustmentWrite::Set {
                amount_mm: twelve_in_mm,
                set_at: NOV_2026,
            },
            "the same twelve inches a year later is still an entry made now"
        );

        // A correction to eighteen, which is the same case: an amount entered now.
        assert_eq!(
            super::season_adjustment_write(Some(Some(18.0)), NOV_2026),
            SeasonAdjustmentWrite::Set {
                amount_mm: 18.0 * mw_pipeline::snow::units::MM_PER_INCH,
                set_at: NOV_2026,
            }
        );
    }

    /// The form states the thermometer on every save; a body that does not mention it keeps
    /// the stored one; and only a snow gauge has one.
    #[test]
    fn a_thermometer_is_written_when_the_body_states_it() {
        let gauge = |station: Option<Option<&str>>, metric: Option<&str>| {
            super::reference_temp_write(&mw_api_mgmt::change::StationInput {
                kind: "snowgauge".into(),
                snow_reference_temp_station: station.map(|s| s.map(str::to_string)),
                snow_reference_temp_metric: metric.map(str::to_string),
                ..Default::default()
            })
        };
        let set = |s: &str, m: &str| ReferenceTempWrite::Set(Some((s.into(), m.into())));

        assert_eq!(gauge(None, None), ReferenceTempWrite::Keep);
        assert_eq!(gauge(Some(None), None), ReferenceTempWrite::Set(None));
        assert_eq!(gauge(Some(Some("")), None), ReferenceTempWrite::Set(None));
        assert_eq!(
            gauge(Some(Some("wx")), Some("extra_temp2")),
            set("wx", "extra_temp2")
        );
        assert_eq!(
            gauge(Some(Some("wx")), None),
            set("wx", "out_temp"),
            "the reading defaults to the outdoor temperature"
        );

        let weather = super::reference_temp_write(&mw_api_mgmt::change::StationInput {
            kind: "davis".into(),
            snow_reference_temp_station: Some(Some("wx".into())),
            ..Default::default()
        });
        assert_eq!(
            weather,
            ReferenceTempWrite::Set(None),
            "a station that is not a snow gauge stores none"
        );
    }

    /// Clearing the box clears the season with it: an amount with no season has nothing to
    /// belong to, and a season with no amount means nothing.
    #[test]
    fn clearing_the_amount_clears_the_season_stamp() {
        assert_eq!(
            super::season_adjustment_write(Some(None), 1_795_000_000),
            SeasonAdjustmentWrite::Clear,
            "an emptied box is supplied, and it is supplied as nothing"
        );
        // And so is a value that is not a quantity of snow, which the API refuses with a
        // sentence before it gets here -- asserted because this function is what the
        // database sees and it must not depend on that check having run.
        for bad in [0.0, -5.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                super::season_adjustment_write(Some(Some(bad)), 1_795_000_000),
                SeasonAdjustmentWrite::Clear,
                "{bad}"
            );
        }
    }

    /// The operator reads back the number they typed, not the float they typed it into.
    ///
    /// `12 in` is stored as `304.79999999999995 mm`, and dividing that back gives
    /// `11.999999999999998`, which is what the form would put in the box.
    #[test]
    fn the_amount_round_trips_as_the_inches_the_operator_typed() {
        for inches in [0.1, 1.0, 7.3, 12.0, 18.75, 99.9, 1200.0] {
            let stored_mm = inches * mw_pipeline::snow::units::MM_PER_INCH;
            assert_eq!(
                super::inches_of(stored_mm),
                inches,
                "{inches} in, stored as {stored_mm} mm"
            );
        }
    }

    /// The label is what makes the scoping visible, since the operator never typed a date.
    ///
    /// `now` is injected, so both branches are asserted at a known date rather than
    /// whichever one the clock happens to be in when the suite runs.
    #[test]
    fn the_season_label_names_the_season_or_says_it_ended() {
        /// 2025-12-06, which is the 2025-26 season in Denver.
        const DEC_2025: i64 = 1_765_000_000;
        let at = |unix: i64| chrono::DateTime::from_timestamp_secs(unix).expect("a real instant");
        let label = |set_at, now| {
            super::season_adjustment_label(Some(304.8), Some(set_at), Some("America/Denver"), now)
        };

        // Read during the season it was entered in.
        assert_eq!(
            label(DEC_2025, at(DEC_2025 + 86_400)),
            Some("2025-26".to_string())
        );
        // And read a year later, after 1 October rolled the season over.
        assert_eq!(
            label(DEC_2025, at(1_795_000_000)),
            Some("ended".to_string()),
            "2026-11-17 is the 2026-27 season"
        );

        // **The boundary, in the station's own zone**: the 2026-27 season begins at local
        // midnight on 1 October 2026, which is 06:00 UTC in Denver. One minute either side
        // of it is a different season, and an adjustment entered in the old one has ended.
        let boundary = 1_790_834_400; // 2026-10-01T06:00:00Z == 2026-10-01T00:00 MDT
        assert_eq!(
            label(boundary - 60, at(boundary + 60)),
            Some("ended".to_string()),
            "entered a minute before the new season opened"
        );
        assert_eq!(
            label(boundary + 60, at(boundary + 60)),
            Some("2026-27".to_string()),
            "entered a minute after"
        );
        // And the old season's own label is still its own name while it is running.
        assert_eq!(
            label(boundary - 60, at(boundary - 30)),
            Some("2025-26".to_string())
        );

        let now = at(1_795_000_000);
        // No adjustment, no label.
        assert_eq!(
            super::season_adjustment_label(None, None, Some("America/Denver"), now),
            None
        );
        // An amount with no stamp is a half-written pair, which has no season.
        assert_eq!(
            super::season_adjustment_label(Some(304.8), None, Some("America/Denver"), now),
            None
        );
        // A station with no usable zone gets no label rather than a wrong one. It has no
        // snow components planned either, so there is no total to be counting toward.
        assert_eq!(
            super::season_adjustment_label(Some(304.8), Some(DEC_2025), None, now),
            None
        );
        assert_eq!(
            super::season_adjustment_label(Some(304.8), Some(DEC_2025), Some("Mars/Olympus"), now),
            None
        );
    }

    use super::*;

    /// **The password never leaves this function.** The storage screen shows the host and
    /// the database name, and `StorageView::connection` says only whether a URL is stored --
    /// so the parse has to take the two substrings it wants rather than return a structure
    /// the password is reachable through.
    #[test]
    fn the_storage_view_cannot_carry_the_password() {
        let (host, db) = split_pg_url("postgres://mw:s3cr3t@db.example.com:5432/weather");
        assert_eq!(host, "db.example.com:5432");
        assert_eq!(db, "weather");
        // A password with an `@` in it, which is why the split is from the right.
        let (host, db) = split_pg_url("postgresql://mw:p@ss@10.0.0.5/weather?sslmode=disable");
        assert_eq!(host, "10.0.0.5");
        assert_eq!(db, "weather");
        // No credential at all, which is the local-socket form.
        let (host, db) = split_pg_url("postgres://localhost/weather");
        assert_eq!(host, "localhost");
        assert_eq!(db, "weather");
    }

    /// An empty text input is a cleared field, and a cleared `primary_station_key` has to be
    /// NULL rather than `""` -- which would be a foreign key to a station that cannot exist.
    #[test]
    fn a_blank_field_becomes_null() {
        assert_eq!(blank_to_none(&Some(String::new())), None);
        assert_eq!(blank_to_none(&Some("  ".to_string())), None);
        assert_eq!(blank_to_none(&None), None);
        assert_eq!(
            blank_to_none(&Some(" backyard ".to_string())),
            Some("backyard".to_string())
        );
    }

    /// The node id is hyphenated, because the owner pastes it into a peer's configuration
    /// and a 32-character hex run is not something a person compares by eye.
    #[test]
    fn the_node_id_renders_as_a_uuid() {
        let bytes: Vec<u8> = (0u8..16).collect();
        assert_eq!(uuid_string(&bytes), "00010203-0405-0607-0809-0a0b0c0d0e0f");
    }
}
