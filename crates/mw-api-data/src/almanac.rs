//! `GET /data/v2/stations/{station}/almanac`: today's sun and moon at the station, and its
//! records, each in the unit of the metric it measures.

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::Response;
use chrono::{DateTime, Datelike, Duration, Utc};
use mw_component::AlmanacQuery;
use mw_pipeline::enrich::{aqi_pm10, aqi_pm25};
use mw_pipeline::sun::{moon, sunrise_sunset};
use mw_types::units::{round, UnitChoice};
use serde::Serialize;

use crate::component::{Ask, Handlers};
use crate::config::{StationView, WebsiteView};
use crate::error::ApiError;
use crate::reading::{number, optional_number, optional_time};
use crate::reply::{self, Tag};

const UNAVAILABLE: &str = "The almanac is unavailable right now.";

/// Each record and the metric whose unit it is served in.
const RECORDS: [(&str, &str); 14] = [
    ("high_temp", "out_temp"),
    ("low_temp", "out_temp"),
    ("high_wind_speed", "wind_speed"),
    ("max_rain_hour", "rain_incremental"),
    ("max_rain_day", "rain_incremental"),
    ("low_barometer", "barometer"),
    ("low_humidity", "out_humidity"),
    ("high_solar", "solar_watts"),
    ("high_pm25", "pm25"),
    ("high_pm10_in", "pm10_in_aqin"),
    ("high_co2", "co2"),
    ("high_tvoc", "extra_float3"),
    ("high_aqi_pm25", "aqi_pm25_aqin"),
    ("high_aqi_pm10", "aqi_pm10_aqin"),
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sun {
    #[serde(serialize_with = "optional_time")]
    pub sunrise: Option<DateTime<Utc>>,
    #[serde(serialize_with = "optional_time")]
    pub sunset: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Moon {
    pub phase: &'static str,
    #[serde(serialize_with = "number_of")]
    pub illumination: f64,
    #[serde(serialize_with = "number_of")]
    pub age_days: f64,
    /// Degrees clockwise to rotate an upright crescent so its lit side faces the sun.
    #[serde(serialize_with = "number_of")]
    pub crescent_angle: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Record {
    #[serde(serialize_with = "number_of")]
    pub value: f64,
    #[serde(serialize_with = "optional_time")]
    pub time: Option<DateTime<Utc>>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "optional_number"
    )]
    pub wind_dir: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AlmanacBody {
    pub station: i64,
    pub units: BTreeMap<&'static str, &'static str>,
    pub sun: Sun,
    pub moon: Moon,
    pub records: BTreeMap<&'static str, Record>,
}

fn number_of<S: serde::Serializer>(v: &f64, s: S) -> Result<S::Ok, S::Error> {
    number(*v, s)
}

/// Sunrise and sunset on `now`'s UTC date; `None` without a location or on a polar day.
pub fn sun(station: &StationView, now: DateTime<Utc>) -> Sun {
    let times = station
        .position()
        .and_then(|(lat, lon)| sunrise_sunset(now.ordinal(), lat, lon));
    let midnight = now.date_naive().and_time(chrono::NaiveTime::MIN).and_utc();
    let at = |minutes: i32| midnight + Duration::minutes(i64::from(minutes));
    Sun {
        sunrise: times.map(|(rise, _)| at(rise)),
        sunset: times.map(|(_, set)| at(set)),
    }
}

pub fn moon_at(station: &StationView, now: DateTime<Utc>) -> Moon {
    let m = moon(now, station.position());
    Moon {
        phase: m.phase_name,
        illumination: round(m.illumination, 2),
        age_days: round(m.age_days, 1),
        crescent_angle: round(m.crescent_angle, 1),
    }
}

/// The sun, the moon and the station's records, in `choice`'s units.
pub async fn almanac(
    h: &Handlers,
    station: &StationView,
    choice: &UnitChoice,
    now: DateTime<Utc>,
) -> Result<AlmanacBody, ApiError> {
    let store = h
        .reading_store()
        .ok_or_else(|| ApiError::Unavailable(UNAVAILABLE.into()))?;
    let rows = store
        .almanac(AlmanacQuery {
            station: station.key.clone(),
        })
        .await
        .map_err(|e| {
            tracing::warn!(err = %mw_types::DisplayChain(&e), "the almanac could not be read");
            ApiError::Unavailable(UNAVAILABLE.into())
        })?;

    let mut raw: BTreeMap<String, mw_component::AlmanacRecord> =
        rows.into_iter().map(|r| (r.record.clone(), r)).collect();
    // The AQI records are the particulate records read as an index, as `/almanac` does.
    for (aqi, pm, f) in [
        (
            "high_aqi_pm25",
            "high_pm25",
            aqi_pm25 as fn(f32) -> Option<i32>,
        ),
        ("high_aqi_pm10", "high_pm10_in", aqi_pm10),
    ] {
        let derived = raw.get(pm).and_then(|r| {
            f(r.value).map(|v| mw_component::AlmanacRecord {
                record: aqi.to_owned(),
                value: v as f32,
                observed_at: r.observed_at,
                wind_dir: None,
            })
        });
        match derived {
            Some(r) => raw.insert(aqi.to_owned(), r),
            None => raw.remove(aqi),
        };
    }

    let mut units = BTreeMap::new();
    let mut records = BTreeMap::new();
    for (name, metric) in &RECORDS {
        let Some(r) = raw.get(*name) else { continue };
        let Some((unit, value)) = choice.convert_metric(metric, f64::from(r.value)) else {
            continue;
        };
        units.insert(*name, unit.code());
        let wind_dir = r
            .wind_dir
            .and_then(|d| choice.convert_metric("wind_dir", f64::from(d)));
        if let Some((unit, _)) = wind_dir {
            units.insert("wind_dir", unit.code());
        }
        records.insert(
            *name,
            Record {
                value,
                time: Some(r.observed_at),
                wind_dir: wind_dir.map(|(_, v)| v),
            },
        );
    }
    Ok(AlmanacBody {
        station: station.id,
        units,
        sun: sun(station, now),
        moon: moon_at(station, now),
        records,
    })
}

pub async fn handle(ask: &Ask<'_>, raw: &str) -> Result<Response<Body>, ApiError> {
    let station = ask.h.station(ask.website, raw)?;
    let choice = crate::params::units(&ask.query, ask.website.units)?;
    let body = almanac(ask.h, station, &choice, Utc::now()).await?;
    Ok(reply::json(
        &body,
        reply::MINUTE,
        tag(ask.website, &choice),
        ask.headers,
    ))
}

fn tag(website: &WebsiteView, choice: &UnitChoice) -> Tag {
    let mut t = Tag::new();
    t.add(website.id.get()).add(choice.key());
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{get, site, station, Db, World};
    use axum::http::StatusCode;
    use mw_component::AlmanacRecord;
    use mw_types::StationKey;
    use serde_json::json;

    fn record(name: &str, value: f32, wind_dir: Option<f32>) -> AlmanacRecord {
        AlmanacRecord {
            record: name.into(),
            value,
            observed_at: "2025-07-02T21:10:00Z".parse().expect("an instant"),
            wind_dir,
        }
    }

    fn world(db: Option<Db>) -> World {
        World {
            websites: vec![WebsiteView {
                primary_station: Some(StationKey::new("backyard")),
                snow_station: Some(StationKey::new("gauge")),
                ..site(1, "backyard.test")
            }],
            stations: vec![
                station(2, "backyard", Some((39.74, -104.99))),
                station(3, "gauge", None),
            ],
            snapshots: Vec::new(),
            db,
        }
    }

    fn db() -> Db {
        let mut db = Db::default();
        db.almanac.insert(
            StationKey::new("backyard"),
            vec![
                record("high_temp", 102.0, None),
                record("high_wind_speed", 61.0, Some(270.0)),
                record("low_barometer", 29.12, None),
                record("high_pm25", 35.4, None),
                record("high_aqi_pm25", 7.0, None),
                record("deepest_snow", 40.0, None),
            ],
        );
        db
    }

    #[tokio::test]
    async fn records_convert_by_the_metric_they_measure() {
        let h = world(Some(db())).handlers();
        let (status, _, body) = get(
            &h,
            "backyard.test",
            "/data/v2/stations/2/almanac?units=metric",
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["station"], json!(2));
        assert_eq!(
            body["records"]["high_temp"],
            json!({"value": 38.9, "time": "2025-07-02T21:10:00Z"})
        );
        assert_eq!(
            body["records"]["high_wind_speed"],
            json!({"value": 98.2, "time": "2025-07-02T21:10:00Z", "wind_dir": 270})
        );
        assert_eq!(body["records"]["low_barometer"]["value"], json!(986.1));
        assert_eq!(body["units"]["high_temp"], json!("degC"));
        assert_eq!(body["units"]["high_wind_speed"], json!("km/h"));
        assert_eq!(body["units"]["low_barometer"], json!("hPa"));
        assert_eq!(body["units"]["wind_dir"], json!("deg"));
        assert!(
            body["records"].get("deepest_snow").is_none(),
            "not in the table"
        );
        let aqi = aqi_pm25(35.4).expect("in range");
        assert_eq!(body["records"]["high_aqi_pm25"]["value"], json!(aqi));
        assert_eq!(body["units"]["high_aqi_pm25"], json!("aqi"));
    }

    #[tokio::test]
    async fn the_sun_and_moon_are_for_today_and_null_without_a_location() {
        let h = world(Some(db())).handlers();
        let (_, _, body) = get(&h, "backyard.test", "/data/v2/stations/2/almanac", &[]).await;
        assert!(body["sun"]["sunrise"].is_string(), "{body}");
        assert!(body["sun"]["sunset"].is_string());
        assert!(body["moon"]["phase"].is_string());
        assert!(body["moon"]["illumination"].is_number());
        let angle = body["moon"]["crescent_angle"].as_f64().expect("a number");
        let want = mw_pipeline::sun::moon(Utc::now(), Some((39.7, -105.0))).crescent_angle;
        assert!((angle - want).abs() < 1.0, "{angle} against {want}");
        let (_, _, body) = get(&h, "backyard.test", "/data/v2/stations/3/almanac", &[]).await;
        assert_eq!(body["sun"], json!({"sunrise": null, "sunset": null}));
        assert_eq!(body["records"], json!({}));
        assert_eq!(body["units"], json!({}));
    }

    #[test]
    fn every_record_names_a_registry_metric() {
        for (name, metric) in RECORDS {
            assert!(
                UnitChoice::from_preset(mw_types::units::Preset::Us)
                    .convert_metric(metric, 1.0)
                    .is_some(),
                "{name} -> {metric}"
            );
        }
    }

    #[test]
    fn sunrise_is_an_instant_on_the_utc_date() {
        let now: DateTime<Utc> = "2026-12-14T12:00:00Z".parse().expect("an instant");
        let s = sun(&station(2, "backyard", Some((39.74, -104.99))), now);
        let rise = s.sunrise.expect("not polar");
        let set = s.sunset.expect("not polar");
        assert!(rise < set);
        assert_eq!(rise.date_naive(), now.date_naive());
        assert_eq!(rise.format("%H").to_string(), "14", "about 07:12 in Denver");
    }

    #[tokio::test]
    async fn no_store_or_a_failing_one_is_503() {
        let h = world(None).handlers();
        let (status, _, body) = get(&h, "backyard.test", "/data/v2/stations/2/almanac", &[]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["summary"], json!(UNAVAILABLE));
        let h = world(Some(Db {
            down: true,
            ..Db::default()
        }))
        .handlers();
        let (status, _, _) = get(&h, "backyard.test", "/data/v2/stations/2/almanac", &[]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }
}
