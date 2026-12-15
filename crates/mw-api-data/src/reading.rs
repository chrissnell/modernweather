//! A station's current reading and the values served from it, stored and derived, in the
//! units asked for.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use mw_component::{LatestQuery, Resolved, SnapshotKey, SnowTotals};
use mw_pipeline::derived::{derive, Derived};
use mw_types::units::UnitChoice;
use mw_types::{MetricValue, Reading, Unit, DERIVED, METRICS};
use serde::{Serialize, Serializer};
use tracing::debug;

use crate::component::Handlers;
use crate::config::{StationView, WebsiteView};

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
    let now = Utc::now();
    let (time, reading, windows) = match h
        .snapshot
        .get(&SnapshotKey::new(website.id, station.key.clone()))
    {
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
}

fn inputs(key: &str) -> Option<Inputs> {
    Some(match key {
        "wind_gust" => Inputs::Wind,
        "rain_today" | "rain_24h" | "rain_48h" | "rain_72h" | "rain_storm_total" => Inputs::Rain,
        "snow_today" | "snow_24h" | "snow_72h" | "snow_storm_total" | "snow_season_total" => {
            Inputs::Snow
        }
        "dew_point" => Inputs::TempAndHumidity,
        "feels_like" => Inputs::Temp,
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
            ..SnowTotals::default()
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
}
