//! A station's current reading and the values served from it, stored and derived, in the
//! units asked for.

use std::collections::BTreeMap;
use std::sync::Arc;

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use mw_component::{LatestQuery, Resolved, Snapshot, SnapshotKey, SnowTotals};
use mw_pipeline::derived::{derive, Derived};
use mw_types::units::UnitChoice;
use mw_types::{MetricValue, Reading, Unit, DERIVED, METRICS};
use serde::{Serialize, Serializer};
use tracing::debug;

use axum::body::Body;
use axum::http::Response;

use crate::component::{Ask, Handlers};
use crate::config::{StationView, WebsiteView};
use crate::error::ApiError;
use crate::params;
use crate::reply::{self, Tag};

/// How far back a station with no snapshot is looked for in the store.
pub const STORE_LOOKBACK: Duration = Duration::hours(24);

/// A station's newest reading and what is derived from it.
#[derive(Debug, Clone, Default)]
pub struct Current {
    pub time: Option<DateTime<Utc>>,
    pub reading: Option<Reading>,
    pub derived: Derived,
    /// Whether snow totals were read, which is what makes the snow keys present.
    pub snow: bool,
}

/// The newest reading: the snapshot when there is one, else the store's newest within
/// [`STORE_LOOKBACK`]. A store that cannot be reached reads as no reading.
pub async fn current(h: &Handlers, website: &WebsiteView, station: &StationView) -> Current {
    let snapshot = h
        .snapshot
        .get(&SnapshotKey::new(website.id, station.key.clone()));
    from_snapshot(h, station, snapshot).await
}

/// [`current`] from a snapshot already in hand, as a live feed receives it. `None` reads
/// the store.
pub async fn from_snapshot(
    h: &Handlers,
    station: &StationView,
    snapshot: Option<Arc<Snapshot>>,
) -> Current {
    let now = Utc::now();
    let (time, reading, windows) = match snapshot {
        Some(s) => (
            Some(s.observed_at()),
            Some(s.source().reading.clone()),
            s.source().windows.clone(),
        ),
        None => {
            let reading = latest(h, station, now).await;
            (
                reading.as_ref().map(|r| r.time),
                reading,
                Resolved::new(now, []),
            )
        }
    };
    let Some(reading) = reading else {
        return Current::default();
    };
    let snow = if reading.snow_depth.is_some() || h.directory.is_snow_station(station) {
        snow_totals(h, station).await
    } else {
        None
    };
    Current {
        time,
        derived: derive(&reading, &windows, snow.as_ref()),
        snow: snow.is_some(),
        reading: Some(reading),
    }
}

async fn latest(h: &Handlers, station: &StationView, now: DateTime<Utc>) -> Option<Reading> {
    let store = h.reading_store()?;
    let q = LatestQuery {
        station: station.key.clone(),
        since: now - STORE_LOOKBACK,
    };
    match store.latest(q).await {
        Ok(r) => r,
        Err(e) => {
            debug!(err = %mw_types::DisplayChain(&e), station = %station.key, "no stored reading");
            None
        }
    }
}

async fn snow_totals(h: &Handlers, station: &StationView) -> Option<SnowTotals> {
    let cache = h.snow.load()?;
    match cache.totals(&station.key).await {
        Ok(t) => t,
        Err(e) => {
            debug!(err = %mw_types::DisplayChain(&e), station = %station.key, "no snow totals");
            None
        }
    }
}

/// One served value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Number(f64),
    Text(String),
    Time(DateTime<Utc>),
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Value::Null => s.serialize_none(),
            Value::Number(v) => number(*v, s),
            Value::Text(t) => s.serialize_str(t),
            Value::Time(t) => s.serialize_str(&rfc3339(*t)),
        }
    }
}

/// A whole number is written without a fraction (`11`, not `11.0`); a non-finite one as
/// `null`.
pub fn number<S: Serializer>(v: f64, s: S) -> Result<S::Ok, S::Error> {
    const EXACT: f64 = 9_007_199_254_740_992.0;
    if !v.is_finite() {
        s.serialize_none()
    } else if v.fract() == 0.0 && v.abs() < EXACT {
        s.serialize_i64(v as i64)
    } else {
        s.serialize_f64(v)
    }
}

pub fn optional_number<S: Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(v) => number(*v, s),
        None => s.serialize_none(),
    }
}

pub fn rfc3339(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Values keyed by registry key, and each one's unit code.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Values {
    pub units: BTreeMap<&'static str, &'static str>,
    pub values: BTreeMap<&'static str, Value>,
}

/// Which reading fields a derived value is computed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inputs {
    Wind,
    Rain,
    Snow,
    TempAndHumidity,
    Temp,
    Pm25,
    Pm10,
}

fn inputs(key: &str) -> Option<Inputs> {
    Some(match key {
        "wind_gust" => Inputs::Wind,
        "rain_today" | "rain_24h" | "rain_48h" | "rain_72h" | "rain_storm_total" => Inputs::Rain,
        "snow_today"
        | "snow_24h"
        | "snow_72h"
        | "snow_storm_total"
        | "snow_season_total"
        | "snow_depth_corrected"
        | "snowfall_rate" => Inputs::Snow,
        "dew_point" => Inputs::TempAndHumidity,
        "feels_like" => Inputs::Temp,
        "aqi_pm25" => Inputs::Pm25,
        "aqi_pm10" => Inputs::Pm10,
        _ => return None,
    })
}

fn derived_present(key: &str, r: &Reading, snow: bool) -> bool {
    match inputs(key) {
        Some(Inputs::Wind) => r.wind_speed.is_some(),
        Some(Inputs::Rain) => r.rain_incremental.is_some(),
        Some(Inputs::Snow) => snow,
        Some(Inputs::TempAndHumidity) => r.out_temp.is_some() && r.out_humidity.is_some(),
        Some(Inputs::Temp) => r.out_temp.is_some(),
        Some(Inputs::Pm25) => r.aqi_pm25_aqin.is_some() || r.pm25.is_some(),
        Some(Inputs::Pm10) => r.aqi_pm10_aqin.is_some() || r.pm10_in_aqin.is_some(),
        None => false,
    }
}

/// Every key the reading would serve, in registry field order: each stored metric it
/// carries, and each derived one whose inputs it carries.
pub fn present(cur: &Current) -> Vec<&'static str> {
    let Some(r) = &cur.reading else {
        return Vec::new();
    };
    let mut keys: Vec<(u32, &'static str)> = METRICS
        .iter()
        .filter(|m| r.value(m.key).is_some())
        .map(|m| (m.field_number, m.name))
        .chain(
            DERIVED
                .iter()
                .filter(|d| derived_present(d.name, r, cur.snow))
                .map(|d| (d.field_number, d.name)),
        )
        .collect();
    keys.sort_unstable();
    keys.into_iter().map(|(_, k)| k).collect()
}

/// The reading's values in `choice`'s units, narrowed to `only` when given.
pub fn values(cur: &Current, choice: &UnitChoice, only: Option<&[&'static str]>) -> Values {
    let mut out = Values::default();
    let Some(r) = &cur.reading else {
        return out;
    };
    let wanted = |k: &str| only.is_none_or(|o| o.contains(&k));
    for m in METRICS.iter().filter(|m| wanted(m.name)) {
        let Some(v) = r.value(m.key) else { continue };
        let stored = Unit::from_code(m.unit);
        let (unit, value) = match v {
            MetricValue::Text(t) => (m.unit, Value::Text(t.to_owned())),
            MetricValue::Time(t) => (Unit::Timestamp.code(), Value::Time(t)),
            MetricValue::BigInt(ms) if stored == Some(Unit::MsEpoch) => {
                match DateTime::from_timestamp_millis(ms) {
                    Some(t) => (Unit::Timestamp.code(), Value::Time(t)),
                    None => (Unit::Timestamp.code(), Value::Null),
                }
            }
            MetricValue::Float(f) => numeric(choice, stored, m, f64::from(f)),
            MetricValue::Int(i) => numeric(choice, stored, m, f64::from(i)),
            MetricValue::BigInt(i) => numeric(choice, stored, m, i as f64),
        };
        out.units.insert(m.name, unit);
        out.values.insert(m.name, value);
    }
    for d in DERIVED
        .iter()
        .filter(|d| wanted(d.name) && derived_present(d.name, r, cur.snow))
    {
        let (unit, value) = match cur.derived.get(d.name).flatten() {
            Some(v) => {
                let (unit, v) = choice.convert(d.unit, d.quantity, d.decimals, v);
                (unit, Value::Number(v))
            }
            None => (choice.target(d.unit, d.quantity), Value::Null),
        };
        out.units.insert(d.name, unit.code());
        out.values.insert(d.name, value);
    }
    out
}

fn numeric(
    choice: &UnitChoice,
    stored: Option<Unit>,
    m: &mw_types::MetricMeta,
    v: f64,
) -> (&'static str, Value) {
    match stored {
        Some(stored) => {
            let (unit, v) = choice.convert(stored, m.quantity, m.decimals, v);
            (unit.code(), Value::Number(v))
        }
        None => (m.unit, Value::Number(v)),
    }
}

/// One station's reading as served.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
#[schema(as = Reading)]
pub struct ReadingBody {
    /// The station's id.
    pub station: i64,
    /// `null` when the station has not reported for 24 hours.
    #[serde(serialize_with = "optional_time")]
    #[schema(required)]
    pub time: Option<DateTime<Utc>>,
    /// Each value's unit code, keyed as `values` is. `GET /data/v2/metrics` gives each
    /// code's label. Left out with `units_map=false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = BTreeMap<String, String>, required = false)]
    pub units: Option<BTreeMap<&'static str, &'static str>>,
    /// By metric name; `null` when the station reports the metric but has no current value.
    #[schema(value_type = BTreeMap<String, crate::openapi::ServedValue>)]
    pub values: BTreeMap<&'static str, Value>,
}

pub fn optional_time<S: Serializer>(v: &Option<DateTime<Utc>>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(t) => s.serialize_str(&rfc3339(*t)),
        None => s.serialize_none(),
    }
}

/// A station's current reading in `choice`'s units, narrowed to `only` when given.
pub async fn reading(
    h: &Handlers,
    website: &WebsiteView,
    station: &StationView,
    choice: &UnitChoice,
    only: Option<&[&'static str]>,
    units_map: bool,
) -> ReadingBody {
    body(
        station,
        &current(h, website, station).await,
        choice,
        only,
        units_map,
    )
}

/// `cur` as `station`'s served reading, with its unit codes unless `units_map` is false.
pub fn body(
    station: &StationView,
    cur: &Current,
    choice: &UnitChoice,
    only: Option<&[&'static str]>,
    units_map: bool,
) -> ReadingBody {
    let Values { units, values } = values(cur, choice, only);
    ReadingBody {
        station: station.id,
        time: cur.time,
        units: units_map.then_some(units),
        values,
    }
}

/// The stations a `/readings` request names, or every one in scope. A named station
/// outside the scope is `404`, as it is on its own.
pub fn named<'a>(
    h: &'a Handlers,
    website: &WebsiteView,
    ids: Option<&[i64]>,
) -> Result<Vec<&'a StationView>, ApiError> {
    match ids {
        None => Ok(h.directory.in_scope(website)),
        Some(ids) => ids
            .iter()
            .map(|id| {
                h.directory
                    .station_in_scope(website, *id)
                    .ok_or_else(|| ApiError::no_station(id))
            })
            .collect(),
    }
}

fn tag(website: &WebsiteView, choice: &UnitChoice) -> Tag {
    let mut t = Tag::new();
    t.add(website.id.get()).add(choice.key());
    t
}

pub async fn handle_one(ask: &Ask<'_>, raw: &str) -> Result<Response<Body>, ApiError> {
    let station = ask.h.station(ask.website, raw)?;
    let choice = params::units(&ask.query, ask.website.units)?;
    let only = params::metrics(&ask.query)?;
    let units_map = params::units_map(&ask.query)?;
    let body = reading(
        ask.h,
        ask.website,
        station,
        &choice,
        only.as_deref(),
        units_map,
    )
    .await;
    Ok(reply::json(
        &body,
        reply::LIVE,
        tag(ask.website, &choice),
        ask.headers,
    ))
}

/// `GET /data/v2/readings`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Readings {
    /// In the order `stations=` names them, or id order.
    pub readings: Vec<ReadingBody>,
}

pub async fn handle_many(ask: &Ask<'_>) -> Result<Response<Body>, ApiError> {
    let choice = params::units(&ask.query, ask.website.units)?;
    let only = params::metrics(&ask.query)?;
    let units_map = params::units_map(&ask.query)?;
    let ids = params::stations(&ask.query)?;
    let mut readings = Vec::new();
    for station in named(ask.h, ask.website, ids.as_deref())? {
        readings.push(
            reading(
                ask.h,
                ask.website,
                station,
                &choice,
                only.as_deref(),
                units_map,
            )
            .await,
        );
    }
    Ok(reply::json(
        &Readings { readings },
        reply::LIVE,
        tag(ask.website, &choice),
        ask.headers,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mw_types::units::Preset;
    use serde_json::json;

    fn us() -> UnitChoice {
        UnitChoice::from_preset(Preset::Us)
    }

    fn metric() -> UnitChoice {
        UnitChoice::from_preset(Preset::Metric)
    }

    fn weather() -> Current {
        let reading = Reading {
            out_temp: Some(28.4),
            out_humidity: Some(80.0),
            wind_speed: Some(7.0),
            wind_dir: Some(248.0),
            rain_incremental: Some(0.0),
            ..Reading::default()
        };
        Current {
            time: Some(Utc::now()),
            derived: Derived {
                rain_today: Some(0.12),
                ..derive(&reading, &Resolved::new(Utc::now(), []), None)
            },
            reading: Some(reading),
            snow: false,
        }
    }

    fn gauge() -> Current {
        let reading = Reading {
            snow_depth: Some(312.0),
            snow_distance: Some(1500.0),
            ..Reading::default()
        };
        let totals = SnowTotals {
            computed_at: Utc::now(),
            depth: 12.3,
            today: 1.0,
            last24: 1.6,
            last72: 3.0,
            storm: 2.0,
            season: 30.0,
            fall_rate: 0.5,
        };
        Current {
            time: Some(Utc::now()),
            derived: derive(&reading, &Resolved::new(Utc::now(), []), Some(&totals)),
            reading: Some(reading),
            snow: true,
        }
    }

    fn json_of(v: &Values) -> serde_json::Value {
        serde_json::to_value(v).expect("json")
    }

    #[test]
    fn every_derived_metric_names_its_inputs() {
        for d in &DERIVED {
            assert!(inputs(d.name).is_some(), "{} has no inputs", d.name);
        }
    }

    #[test]
    fn a_weather_station_serves_weather_and_no_snow() {
        let v = values(&weather(), &us(), None);
        assert_eq!(v.values["out_temp"], Value::Number(28.4));
        assert_eq!(v.units["out_temp"], "degF");
        assert!(!v.values.contains_key("snow_depth"));
        assert!(!v.values.contains_key("snow_24h"));
        assert!(
            !v.values.contains_key("day_rain"),
            "only when the station sends it"
        );
        assert_eq!(v.values["rain_today"], Value::Number(0.12));
        assert!(v.values.contains_key("dew_point"));
        assert!(v.values.contains_key("feels_like"));
        assert_eq!(
            v.units.keys().collect::<Vec<_>>(),
            v.values.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_present_key_with_no_current_value_is_null() {
        let v = values(&weather(), &metric(), None);
        assert_eq!(v.values["wind_gust"], Value::Null);
        assert_eq!(v.units["wind_gust"], "km/h");
        assert_eq!(json_of(&v)["values"]["wind_gust"], json!(null));
    }

    #[test]
    fn a_snow_gauge_serves_snow_and_no_temperature() {
        let v = values(&gauge(), &metric(), None);
        assert!(!v.values.contains_key("out_temp"));
        assert_eq!(v.values["snow_depth"], Value::Number(31.2));
        assert_eq!(v.units["snow_depth"], "cm");
        assert_eq!(v.values["snow_24h"], Value::Number(4.1));
        assert_eq!(v.units["snow_24h"], "cm");
        assert_eq!(
            v.units["snow_distance"], "mm",
            "a sensor diagnostic stays as stored"
        );
    }

    #[test]
    fn a_snow_gauge_serves_the_depth_and_rate_snow_serves() {
        let inches = values(&gauge(), &us(), None);
        assert_eq!(inches.values["snow_depth_corrected"], Value::Number(12.3));
        assert_eq!(inches.units["snow_depth_corrected"], "in");
        assert_eq!(inches.values["snowfall_rate"], Value::Number(0.5));
        assert_eq!(inches.units["snowfall_rate"], "in_per_hour");
        let cm = values(&gauge(), &metric(), None);
        assert_eq!(cm.values["snow_depth_corrected"], Value::Number(31.2));
        assert_eq!(cm.units["snowfall_rate"], "cm_per_hour");
        assert_eq!(cm.values["snowfall_rate"], Value::Number(1.3));
        assert!(!values(&weather(), &us(), None)
            .values
            .contains_key("snowfall_rate"));
    }

    #[test]
    fn air_quality_indexes_are_served_where_particulates_are_measured() {
        let reading = Reading {
            pm25: Some(35.4),
            ..Reading::default()
        };
        let cur = Current {
            derived: derive(&reading, &Resolved::new(Utc::now(), []), None),
            reading: Some(reading),
            ..Current::default()
        };
        let v = values(&cur, &us(), None);
        let want = mw_pipeline::enrich::aqi_pm25(35.4)
            .map(f64::from)
            .expect("in range");
        assert_eq!(v.values["aqi_pm25"], Value::Number(want));
        assert_eq!(v.units["aqi_pm25"], "aqi");
        assert!(!v.values.contains_key("aqi_pm10"));
        assert!(!values(&weather(), &us(), None)
            .values
            .contains_key("aqi_pm25"));
    }

    #[test]
    fn metric_units_convert_and_round() {
        let v = values(&weather(), &metric(), None);
        assert_eq!(v.values["out_temp"], Value::Number(-2.0));
        assert_eq!(v.units["out_temp"], "degC");
        assert_eq!(v.values["wind_speed"], Value::Number(11.3));
        assert_eq!(json_of(&v)["values"]["wind_dir"], json!(248));
        assert_eq!(json_of(&v)["values"]["out_temp"], json!(-2));
    }

    #[test]
    fn only_narrows_values_and_units() {
        let v = values(&weather(), &us(), Some(&["out_temp", "snow_24h"]));
        assert_eq!(v.values.keys().collect::<Vec<_>>(), vec![&"out_temp"]);
        assert_eq!(v.units.keys().collect::<Vec<_>>(), vec![&"out_temp"]);
    }

    #[test]
    fn text_and_times_are_strings() {
        let at: DateTime<Utc> = "2026-12-14T17:05:00Z".parse().expect("an instant");
        let cur = Current {
            reading: Some(Reading {
                extra_text1: Some("hello".into()),
                sunrise: Some(at),
                date_utc: Some(at.timestamp_millis()),
                ..Reading::default()
            }),
            ..Current::default()
        };
        let j = json_of(&values(&cur, &us(), None));
        assert_eq!(j["values"]["extra_text1"], json!("hello"));
        assert_eq!(j["units"]["extra_text1"], json!("text"));
        assert_eq!(j["values"]["sunrise"], json!("2026-12-14T17:05:00Z"));
        assert_eq!(j["values"]["date_utc"], json!("2026-12-14T17:05:00Z"));
        assert_eq!(j["units"]["date_utc"], json!("timestamp"));
    }

    #[test]
    fn present_keys_are_in_field_order() {
        let keys = present(&weather());
        let pos = |k| keys.iter().position(|x| *x == k).expect("present");
        assert!(pos("out_temp") < pos("wind_speed"));
        assert!(
            pos("wind_dir") < pos("wind_gust"),
            "derived metrics come after stored"
        );
        assert!(present(&Current::default()).is_empty());
    }

    use crate::testing::{get, get_bytes, reading as at, site, station, Db, World};
    use serde_json::Value as Json;

    /// Requests whose default answers are pinned in `testdata/readings-served.txt`.
    const GOLDEN: [(&str, &str); 4] = [
        ("backyard.test", "/data/v2/stations/2/reading"),
        ("metric.test", "/data/v2/stations/2/reading"),
        ("backyard.test", "/data/v2/readings?stations=2,3"),
        (
            "portal.test",
            "/data/v2/readings?metrics=out_temp,snow_depth",
        ),
    ];

    /// `body` with each reading's time, which moves with the clock, written as `<time>`.
    fn masked(body: &[u8]) -> String {
        let text = std::str::from_utf8(body).expect("utf-8");
        let mut out = String::new();
        let mut rest = text;
        while let Some(i) = rest.find(r#""time":""#) {
            let start = i + r#""time":""#.len();
            out.push_str(&rest[..start]);
            let end = start + rest[start..].find('"').expect("a closing quote");
            out.push_str("<time>");
            rest = &rest[end..];
        }
        out.push_str(rest);
        out
    }
    use axum::http::StatusCode;
    use mw_types::StationKey;

    fn world() -> World {
        let mut portal = site(9, "portal.test");
        portal.is_portal = true;
        let mut snow = Db::default();
        snow.snow.insert(
            StationKey::new("gauge"),
            SnowTotals {
                last24: 1.6,
                ..SnowTotals::default()
            },
        );
        World {
            websites: vec![
                WebsiteView {
                    primary_station: Some(StationKey::new("backyard")),
                    snow_station: Some(StationKey::new("gauge")),
                    ..site(1, "backyard.test")
                },
                WebsiteView {
                    primary_station: Some(StationKey::new("backyard")),
                    units: UnitChoice::from_preset(Preset::Metric),
                    ..site(2, "metric.test")
                },
                portal,
            ],
            stations: vec![
                station(2, "backyard", Some((39.7, -105.0))),
                station(3, "gauge", Some((39.6, -105.9))),
                station(4, "nowhere", None),
            ],
            snapshots: vec![
                (StationKey::new("backyard"), {
                    let mut r = at("backyard", 1);
                    r.out_temp = Some(28.4);
                    r.wind_speed = Some(10.0);
                    r
                }),
                (StationKey::new("gauge"), {
                    let mut r = at("gauge", 1);
                    r.snow_depth = Some(312.0);
                    r
                }),
            ],
            db: Some(snow),
        }
    }

    /// What the website gets: each default answer, byte for byte as it was served before
    /// `units_map` existed.
    #[tokio::test]
    async fn the_default_readings_are_unchanged() {
        let h = world().handlers();
        let served = include_str!("testdata/readings-served.txt");
        for ((host, path), want) in GOLDEN.iter().zip(served.lines()) {
            let (status, _, bytes) = get_bytes(&h, host, path, &[]).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert_eq!(masked(&bytes), want, "{host}{path}");
        }
        assert_eq!(served.lines().count(), GOLDEN.len());
    }

    #[tokio::test]
    async fn each_station_has_only_the_metrics_its_reading_carries() {
        let mut w = world();
        w.stations.push(station(5, "air", Some((39.8, -105.1))));
        w.snapshots.push((StationKey::new("air"), {
            let mut r = at("air", 1);
            r.pm25 = Some(8.0);
            r
        }));
        let h = w.handlers();
        let (status, _, body) = get(
            &h,
            "portal.test",
            "/data/v2/readings?stations=2,3,5&metrics=out_temp,snow_depth,snow_24h,pm25",
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let keys = |i: usize, part: &str| -> Vec<String> {
            body["readings"][i][part]
                .as_object()
                .expect(part)
                .keys()
                .cloned()
                .collect()
        };
        for part in ["values", "units"] {
            assert_eq!(keys(0, part), ["out_temp"], "{part}");
            assert_eq!(keys(1, part), ["snow_24h", "snow_depth"], "{part}");
            assert_eq!(keys(2, part), ["pm25"], "{part}");
        }
    }

    #[tokio::test]
    async fn units_map_false_leaves_the_units_out() {
        let h = world().handlers();
        for path in [
            "/data/v2/stations/2/reading",
            "/data/v2/readings?stations=2,3",
        ] {
            let (_, with_headers, with) = get(&h, "backyard.test", path, &[]).await;
            let sep = if path.contains('?') { '&' } else { '?' };
            let (status, without_headers, without) = get(
                &h,
                "backyard.test",
                &format!("{path}{sep}units_map=false"),
                &[],
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            let pairs: Vec<(&Json, &Json)> = match with.get("readings") {
                Some(list) => list
                    .as_array()
                    .expect("a list")
                    .iter()
                    .zip(without["readings"].as_array().expect("a list"))
                    .collect(),
                None => vec![(&with, &without)],
            };
            for (w, wo) in pairs {
                assert!(w.get("units").is_some());
                assert!(wo.get("units").is_none(), "{path}: {wo}");
                assert_eq!(w["values"], wo["values"]);
            }
            assert_ne!(
                with_headers[axum::http::header::ETAG],
                without_headers[axum::http::header::ETAG]
            );

            let (_, _, explicit) = get_bytes(
                &h,
                "backyard.test",
                &format!("{path}{sep}units_map=true"),
                &[],
            )
            .await;
            let (_, _, absent) = get_bytes(&h, "backyard.test", path, &[]).await;
            assert_eq!(masked(&explicit), masked(&absent));
        }
    }

    #[tokio::test]
    async fn units_map_is_true_or_false() {
        let h = world().handlers();
        for path in [
            "/data/v2/stations/2/reading?units_map=no",
            "/data/v2/readings?units_map=no",
        ] {
            let (status, _, body) = get(&h, "backyard.test", path, &[]).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(
                body["summary"],
                json!("'no' is not a units_map choice. Use true or false.")
            );
        }
    }

    #[tokio::test]
    async fn a_reading_is_revalidated_on_every_poll_and_unchanged_is_304() {
        let h = world().handlers();
        for path in ["/data/v2/stations/2/reading", "/data/v2/readings"] {
            let (status, headers, _) = get(&h, "backyard.test", path, &[]).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(headers[axum::http::header::CACHE_CONTROL], "no-cache");
            let etag = headers[axum::http::header::ETAG]
                .to_str()
                .expect("ascii")
                .to_owned();
            let (status, _, _) = get(
                &h,
                "backyard.test",
                path,
                &[(axum::http::header::IF_NONE_MATCH, etag.as_str())],
            )
            .await;
            assert_eq!(status, StatusCode::NOT_MODIFIED, "{path}");
        }
    }

    #[tokio::test]
    async fn metric_units_convert_end_to_end() {
        let h = world().handlers();
        let (status, _, body) = get(
            &h,
            "backyard.test",
            "/data/v2/stations/2/reading?units=metric",
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["station"], json!(2));
        assert!(body["time"].is_string());
        assert_eq!(body["units"]["out_temp"], json!("degC"));
        assert_eq!(body["values"]["out_temp"], json!(-2));
        assert_eq!(body["units"]["wind_speed"], json!("km/h"));
        assert_eq!(body["values"]["wind_speed"], json!(16.1));
    }

    #[tokio::test]
    async fn a_quantity_overrides_the_preset_or_the_websites_setting() {
        let h = world().handlers();
        let (_, _, body) = get(
            &h,
            "backyard.test",
            "/data/v2/stations/2/reading?units=metric&speed=kn",
            &[],
        )
        .await;
        assert_eq!(body["units"]["wind_speed"], json!("kn"));
        assert_eq!(body["values"]["wind_speed"], json!(8.7));
        let (_, _, body) = get(
            &h,
            "metric.test",
            "/data/v2/stations/2/reading?speed=kn",
            &[],
        )
        .await;
        assert_eq!(body["units"]["wind_speed"], json!("kn"));
        assert_eq!(body["units"]["out_temp"], json!("degC"));
        let (_, _, body) = get(&h, "metric.test", "/data/v2/stations/2/reading", &[]).await;
        assert_eq!(body["units"]["wind_speed"], json!("km/h"));
    }

    #[tokio::test]
    async fn an_unknown_preset_is_400_naming_the_presets() {
        let h = world().handlers();
        let (status, _, body) = get(
            &h,
            "backyard.test",
            "/data/v2/stations/2/reading?units=imperial",
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            body,
            json!({"summary": "There is no unit preset called 'imperial'. Use one of: us, metric, uk, canada, metric_ms.",
                   "detail": null})
        );
    }

    #[tokio::test]
    async fn metrics_narrows_values_and_units() {
        let h = world().handlers();
        let (_, _, body) = get(
            &h,
            "backyard.test",
            "/data/v2/stations/2/reading?metrics=out_temp",
            &[],
        )
        .await;
        assert_eq!(body["values"], json!({"out_temp": 28.4}));
        assert_eq!(body["units"], json!({"out_temp": "degF"}));
        let (status, _, _) = get(
            &h,
            "backyard.test",
            "/data/v2/stations/2/reading?metrics=otemp",
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_snow_gauges_reading_is_in_cm_under_metric() {
        let h = world().handlers();
        let (_, _, body) = get(
            &h,
            "backyard.test",
            "/data/v2/stations/3/reading?units=metric",
            &[],
        )
        .await;
        assert_eq!(body["values"]["snow_depth"], json!(31.2));
        assert_eq!(body["units"]["snow_depth"], json!("cm"));
        assert_eq!(body["values"]["snow_24h"], json!(4.1));
        assert_eq!(body["units"]["snow_24h"], json!("cm"));
        assert!(body["values"].get("out_temp").is_none());
    }

    #[tokio::test]
    async fn readings_on_a_portal_has_one_element_per_located_station() {
        let h = world().handlers();
        let (status, _, body) = get(&h, "portal.test", "/data/v2/readings", &[]).await;
        assert_eq!(status, StatusCode::OK);
        let stations: Vec<i64> = body["readings"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|r| r["station"].as_i64().expect("an id"))
            .collect();
        assert_eq!(stations, vec![2, 3]);
        let (_, _, body) = get(&h, "portal.test", "/data/v2/readings?stations=3", &[]).await;
        assert_eq!(body["readings"].as_array().expect("a list").len(), 1);
        let (status, _, body) = get(&h, "portal.test", "/data/v2/readings?stations=3,4", &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["summary"], json!("No station 4 on this website."));
    }

    #[tokio::test]
    async fn a_station_with_no_reading_has_null_time_and_empty_values() {
        let mut w = world();
        w.snapshots.clear();
        let h = w.handlers();
        let (status, _, body) = get(&h, "backyard.test", "/data/v2/stations/2/reading", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            json!({"station": 2, "time": null, "units": {}, "values": {}})
        );
    }
}
