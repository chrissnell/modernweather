//! The query layer's bodies as the v2 schema's messages, and the schema's requests as the
//! query layer's parameters.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Datelike, Utc};
use mw_pipeline::alerts::text::Level;
use mw_proto::wire::modernweather::data::v2 as pb;
use mw_proto::wire::Timestamp;
use mw_types::units::{Preset, UnitChoice};
use mw_types::{Quantity, Unit, DERIVED, METRICS, UNIT_INFO};
use prost::Message as _;

use crate::alerts::AlertsBody;
use crate::almanac::AlmanacBody;
use crate::catalogue::Catalogue;
use crate::config::WebsiteView;
use crate::error::ApiError;
use crate::forecast::{ForecastBody, Period, Span};
use crate::history::{self, History, Series, StepUnit};
use crate::params;
use crate::reading::{ReadingBody, Value};
use crate::site::SiteBody;
use crate::station::{Location, StationBody, Status};

fn bad(summary: String) -> ApiError {
    ApiError::BadRequest(summary)
}

/// The units a request is served in. An unset preset is the website's; a unit left at
/// `UNIT_UNSPECIFIED` follows the preset.
pub fn units(
    website: &WebsiteView,
    asked: Option<&pb::UnitChoice>,
) -> Result<UnitChoice, ApiError> {
    let Some(asked) = asked else {
        return Ok(website.units);
    };
    let preset = match pb::UnitPreset::try_from(asked.preset) {
        Ok(pb::UnitPreset::Unspecified) => None,
        Ok(pb::UnitPreset::Us) => Some(Preset::Us),
        Ok(pb::UnitPreset::Metric) => Some(Preset::Metric),
        Ok(pb::UnitPreset::Uk) => Some(Preset::Uk),
        Ok(pb::UnitPreset::Canada) => Some(Preset::Canada),
        Ok(pb::UnitPreset::MetricMs) => Some(Preset::MetricMs),
        Err(_) => {
            return Err(bad(format!(
                "There is no unit preset numbered {}.",
                asked.preset
            )))
        }
    };
    let mut overrides = Vec::new();
    for (quantity, unit) in [
        (Quantity::Temperature, asked.temperature),
        (Quantity::Speed, asked.speed),
        (Quantity::Pressure, asked.pressure),
        (Quantity::Rain, asked.rain),
        (Quantity::Snow, asked.snow),
        (Quantity::Distance, asked.distance),
    ] {
        if let Some(code) = unit.filter(|n| *n != 0).map(unit_code).transpose()? {
            overrides.push((quantity.code(), code));
        }
    }
    params::resolve_units(website.units, preset.map(Preset::code), &overrides)
}

fn unit_code(number: i32) -> Result<&'static str, ApiError> {
    let wanted = u32::try_from(number).ok();
    UNIT_INFO
        .iter()
        .find(|i| i.number.is_some() && i.number == wanted)
        .map(|i| i.name)
        .ok_or_else(|| bad(format!("There is no unit numbered {number}.")))
}

/// A unit code as the schema's `Unit`; `UNIT_UNSPECIFIED` for one it does not number.
pub fn unit(code: &str) -> i32 {
    Unit::from_code(code)
        .and_then(|u| u.info().number)
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(0)
}

pub fn unit_map(units: &BTreeMap<&'static str, &'static str>) -> HashMap<String, i32> {
    units
        .iter()
        .map(|(k, code)| ((*k).to_owned(), unit(code)))
        .collect()
}

pub fn metrics(names: &[String]) -> Result<Option<Vec<&'static str>>, ApiError> {
    if names.is_empty() {
        return Ok(None);
    }
    params::metric_list(names.iter().map(String::as_str)).map(Some)
}

/// Station ids without repeats, in the order asked; none is every station in scope.
pub fn station_ids(ids: &[i64]) -> Result<Option<Vec<i64>>, ApiError> {
    if ids.is_empty() {
        return Ok(None);
    }
    params::unique_stations(ids).map(Some)
}

pub fn timestamp(t: DateTime<Utc>) -> Timestamp {
    Timestamp {
        seconds: t.timestamp(),
        nanos: i32::try_from(t.timestamp_subsec_nanos()).unwrap_or(0),
    }
}

/// A time in years 0000 to 9999, the range RFC 3339 and so the JSON routes accept.
fn instant(t: &Timestamp, name: &str) -> Result<DateTime<Utc>, ApiError> {
    u32::try_from(t.nanos)
        .ok()
        .and_then(|nanos| DateTime::from_timestamp(t.seconds, nanos))
        .filter(|t| (0..=9999).contains(&t.year()))
        .ok_or_else(|| bad(format!("{name} is not a time that can be read.")))
}

fn rfc3339(s: Option<&str>) -> Option<Timestamp> {
    s.and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|t| timestamp(t.with_timezone(&Utc)))
}

/// Values by registry key, each set on the `Values` field its registry field number names.
///
/// `Values` is generated from the registry with every metric, stored and derived, under
/// its registry field number, so each value is written as that one field and merged in. A
/// value the schema would not accept is left unset rather than failing the reading.
pub fn values(v: &BTreeMap<&'static str, Value>) -> pb::Values {
    let mut out = pb::Values::default();
    let mut field = Vec::new();
    for (key, value) in v {
        let Some(number) = field_number(key) else {
            continue;
        };
        field.clear();
        match value {
            Value::Null => continue,
            Value::Number(n) => {
                varint(u64::from(number) << 3 | 5, &mut field);
                field.extend_from_slice(&(*n as f32).to_le_bytes());
            }
            Value::Text(t) => length_delimited(number, t.as_bytes(), &mut field),
            Value::Time(t) => length_delimited(number, &timestamp(*t).encode_to_vec(), &mut field),
        }
        if let Err(e) = out.merge(field.as_slice()) {
            tracing::warn!(metric = key, err = %e, "a value does not fit its field in the v2 schema");
        }
    }
    out
}

fn field_number(key: &str) -> Option<u32> {
    METRICS
        .iter()
        .find(|m| m.name == key)
        .map(|m| m.field_number)
        .or_else(|| {
            DERIVED
                .iter()
                .find(|d| d.name == key)
                .map(|d| d.field_number)
        })
}

fn length_delimited(number: u32, bytes: &[u8], out: &mut Vec<u8>) {
    varint(u64::from(number) << 3 | 2, out);
    varint(bytes.len() as u64, out);
    out.extend_from_slice(bytes);
}

fn varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

pub fn reading(body: ReadingBody) -> pb::Reading {
    pb::Reading {
        station: body.station,
        time: body.time.map(timestamp),
        units: unit_map(&body.units.unwrap_or_default()),
        values: Some(values(&body.values)),
    }
}

fn location(l: Location) -> pb::Location {
    pb::Location {
        latitude: l.latitude,
        longitude: l.longitude,
        altitude: l.altitude,
    }
}

pub fn site(body: SiteBody) -> pb::Site {
    pb::Site {
        title: body.title,
        location: body.location.map(location),
        timezone: body.timezone,
        utc_offset_minutes: body.utc_offset_minutes,
        stations: Some(pb::Roles {
            weather: body.stations.weather,
            snow: body.stations.snow,
            air_quality: body.stations.air_quality,
        }),
        radar: Some(pb::Radar {
            enabled: body.radar.enabled,
            token: body.radar.token,
        }),
        units: unit_map(&body.units),
        about_html: body.about_html,
    }
}

pub fn station(body: StationBody) -> pb::Station {
    pb::Station {
        id: body.id,
        name: body.name,
        device_type: body.device_type,
        location: body.location.map(location),
        timezone: body.timezone,
        enabled: body.enabled,
        status: match body.status {
            Status::Online => pb::StationStatus::Online,
            Status::Stale => pb::StationStatus::Stale,
            Status::Offline => pb::StationStatus::Offline,
        } as i32,
        last_reading: body.last_reading.map(timestamp),
        metrics: body.metrics.into_iter().map(str::to_owned).collect(),
        website: body.website.map(|w| pb::StationWebsite {
            title: w.title,
            url: w.url,
        }),
        units: unit_map(&body.units),
    }
}

fn step(s: &pb::Step, name: &str) -> Result<chrono::Duration, ApiError> {
    let unit = match pb::StepUnit::try_from(s.unit) {
        Ok(pb::StepUnit::Minute) => StepUnit::Minute,
        Ok(pb::StepUnit::Hour) => StepUnit::Hour,
        Ok(pb::StepUnit::Day) => StepUnit::Day,
        Ok(pb::StepUnit::Unspecified) | Err(_) => {
            return Err(bad(format!("{name} needs a unit: minutes, hours or days.")))
        }
    };
    if s.count == 0 {
        return Err(bad(format!("{name} must be at least 1.")));
    }
    Ok(history::Step {
        count: s.count,
        unit,
    }
    .duration())
}

pub fn history_request(req: &pb::GetHistoryRequest) -> Result<history::Request, ApiError> {
    Ok(history::Request {
        from: req.from.as_ref().map(|t| instant(t, "from")).transpose()?,
        to: req.to.as_ref().map(|t| instant(t, "to")).transpose()?,
        range: req.range.as_ref().map(|s| step(s, "range")).transpose()?,
        step: req.step.as_ref().map(|s| step(s, "step")).transpose()?,
        metrics: metrics(&req.metrics)?,
        aggregates: if req.aggregates.is_empty() {
            None
        } else {
            Some(params::aggregate_list(
                req.aggregates.iter().map(String::as_str),
            )?)
        },
    })
}

pub fn history(body: History) -> pb::History {
    pb::History {
        station: body.station,
        from: Some(timestamp(body.from)),
        to: Some(timestamp(body.to)),
        step: Some(pb::Step {
            count: body.step.count,
            unit: match body.step.unit {
                StepUnit::Minute => pb::StepUnit::Minute,
                StepUnit::Hour => pb::StepUnit::Hour,
                StepUnit::Day => pb::StepUnit::Day,
            } as i32,
        }),
        units: unit_map(&body.units),
        time: body.time.into_iter().map(timestamp).collect(),
        series: body
            .series
            .into_iter()
            .map(|(k, s)| (k.to_owned(), series(s)))
            .collect(),
    }
}

/// Each kept list with an empty bucket's slot at 0, and every such slot's index in
/// `missing`.
fn series(s: Series) -> pb::Series {
    let mut missing = Vec::new();
    let mut list = |values: Option<Vec<Option<f64>>>| -> Vec<f32> {
        values
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                v.map_or_else(
                    || {
                        missing.push(u32::try_from(i).unwrap_or(u32::MAX));
                        0.0
                    },
                    |v| v as f32,
                )
            })
            .collect()
    };
    let mut out = pb::Series {
        mean: list(s.mean),
        min: list(s.min),
        max: list(s.max),
        total: list(s.total),
        circular_mean: list(s.circular_mean),
        missing: Vec::new(),
    };
    missing.sort_unstable();
    missing.dedup();
    out.missing = missing;
    out
}

pub fn span(raw: i32) -> Result<Span, ApiError> {
    match pb::ForecastSpan::try_from(raw) {
        Ok(pb::ForecastSpan::Daily) => Ok(Span::Daily),
        Ok(pb::ForecastSpan::Hourly) => Ok(Span::Hourly),
        Err(_) => Err(bad(format!(
            "There is no forecast span numbered {raw}. Use daily or hourly."
        ))),
    }
}

fn number(v: &Value) -> Option<f32> {
    match v {
        Value::Number(n) => Some(*n as f32),
        _ => None,
    }
}

fn text(v: Value) -> Option<String> {
    match v {
        Value::Text(t) => Some(t),
        _ => None,
    }
}

fn period(p: Period) -> pb::ForecastPeriod {
    pb::ForecastPeriod {
        time: p.time.map(timestamp),
        high_temp: number(&p.high_temp),
        low_temp: number(&p.low_temp),
        temp: number(&p.temp),
        feels_like_high: number(&p.feels_like_high),
        feels_like_low: number(&p.feels_like_low),
        pop: number(&p.pop),
        precipitation: number(&p.precipitation),
        ice: number(&p.ice),
        snow: number(&p.snow),
        wind_speed: number(&p.wind_speed),
        wind_gust: number(&p.wind_gust),
        wind_dir: number(&p.wind_dir),
        weather: text(p.weather),
        weather_code: text(p.weather_code),
        icon: text(p.icon),
        date: p.date.map(|d| d.format("%Y-%m-%d").to_string()),
    }
}

pub fn forecast(body: ForecastBody) -> pb::Forecast {
    pb::Forecast {
        station: body.station,
        updated: body.updated.map(timestamp),
        units: unit_map(&body.units),
        periods: body.periods.into_iter().map(period).collect(),
    }
}

pub fn alerts(body: AlertsBody) -> pb::GetAlertsResponse {
    pb::GetAlertsResponse {
        station: body.station,
        alerts: body
            .alerts
            .into_iter()
            .map(|a| pb::Alert {
                level: match a.level {
                    Level::Warning => "warning",
                    Level::Watch => "watch",
                    Level::Advisory => "advisory",
                    Level::Statement => "statement",
                }
                .to_owned(),
                begins_at: rfc3339(a.begins_at.as_deref()),
                expires_at: rfc3339(a.expires_at.as_deref()),
                issued_at: rfc3339(a.issued_at.as_deref()),
                sections: Some(pb::AlertSections {
                    what: a.sections.what,
                    r#where: a.sections.where_,
                    when: a.sections.when,
                    impacts: a.sections.impacts,
                    actions: a.sections.actions,
                }),
                id: a.id,
                name: a.name,
                office: a.office,
                summary: a.summary,
                full_text: a.full_text,
            })
            .collect(),
    }
}

pub fn almanac(body: AlmanacBody) -> pb::Almanac {
    pb::Almanac {
        station: body.station,
        units: unit_map(&body.units),
        sunrise: body.sun.sunrise.map(timestamp),
        sunset: body.sun.sunset.map(timestamp),
        moon_phase: body.moon.phase.to_owned(),
        moon_illumination: body.moon.illumination as f32,
        moon_age_days: body.moon.age_days as f32,
        moon_crescent_angle: body.moon.crescent_angle as f32,
        records: body
            .records
            .into_iter()
            .map(|(k, r)| {
                let record = pb::AlmanacRecord {
                    value: r.value as f32,
                    time: r.time.map(timestamp),
                    wind_dir: r.wind_dir.map(|d| d as f32),
                };
                (k.to_owned(), record)
            })
            .collect(),
    }
}

pub fn catalog(c: Catalogue) -> pb::Catalog {
    pb::Catalog {
        units: c
            .units
            .into_iter()
            .map(|(code, u)| {
                let entry = pb::UnitEntry {
                    code: code.to_owned(),
                    label: u.label.to_owned(),
                    quantities: u.quantities.into_iter().map(str::to_owned).collect(),
                };
                (code.to_owned(), entry)
            })
            .collect(),
        metrics: c
            .metrics
            .into_iter()
            .map(|(key, m)| {
                let entry = pb::MetricEntry {
                    label: m.label.to_owned(),
                    quantity: m.quantity.map(str::to_owned),
                    decimals: m.decimals.map(u32::from),
                    aggregates: m.aggregates.into_iter().map(str::to_owned).collect(),
                    derived: m.derived,
                };
                (key.to_owned(), entry)
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::site;

    fn read_varint(bytes: &[u8]) -> (u64, usize) {
        let mut v = 0;
        for (i, b) in bytes.iter().enumerate() {
            v |= u64::from(b & 0x7f) << (7 * i);
            if b & 0x80 == 0 {
                return (v, i + 1);
            }
        }
        panic!("a truncated varint")
    }

    /// The value `reading::values` serves for a metric in this unit.
    fn sample(unit: &str) -> Value {
        match unit {
            "text" => Value::Text("x".into()),
            "timestamp" | "ms_epoch" => {
                Value::Time(DateTime::from_timestamp(1_765_731_900, 0).expect("a time"))
            }
            _ => Value::Number(1.5),
        }
    }

    #[test]
    fn station_ids_keep_their_first_order() {
        assert_eq!(
            station_ids(&[3, 2, 3, 1, 2]).expect("valid"),
            Some(vec![3, 2, 1])
        );
        assert_eq!(station_ids(&[]).expect("valid"), None);
    }

    #[test]
    fn an_instant_outside_years_0000_to_9999_is_refused() {
        let year = |y: i32| {
            let t = chrono::NaiveDate::from_ymd_opt(y, 1, 1)
                .expect("a date")
                .and_hms_opt(0, 0, 0)
                .expect("a time")
                .and_utc();
            Timestamp {
                seconds: t.timestamp(),
                nanos: 0,
            }
        };
        assert!(instant(&year(10000), "to").is_err());
        assert!(instant(&year(-1), "to").is_err());
        assert!(instant(&year(9999), "to").is_ok());
        assert!(instant(&year(0), "to").is_ok());
    }
    #[test]
    fn every_stored_and_derived_metric_lands_in_its_own_values_field() {
        let served = METRICS
            .iter()
            .map(|m| (m.name, m.unit, m.field_number))
            .chain(
                DERIVED
                    .iter()
                    .map(|d| (d.name, d.unit.code(), d.field_number)),
            );
        for (key, unit, number) in served {
            let bytes = values(&[(key, sample(unit))].into()).encode_to_vec();
            assert!(!bytes.is_empty(), "{key} has no field in Values");
            let (tag, _) = read_varint(&bytes);
            assert_eq!(tag >> 3, u64::from(number), "{key}");
        }
    }

    #[test]
    fn a_null_is_an_unset_field() {
        let out = values(
            &[
                ("out_temp", Value::Null),
                ("wind_speed", Value::Number(3.25)),
            ]
            .into(),
        );
        assert_eq!(out.out_temp, None);
        assert_eq!(out.wind_speed, Some(3.25));
    }

    #[test]
    fn an_empty_bucket_is_zero_and_listed_as_missing() {
        let s = series(Series {
            mean: Some(vec![Some(1.0), None, Some(3.0), None]),
            max: Some(vec![Some(2.0), None, Some(4.0), None]),
            ..Series::default()
        });
        assert_eq!(s.mean, vec![1.0, 0.0, 3.0, 0.0]);
        assert_eq!(s.max, vec![2.0, 0.0, 4.0, 0.0]);
        assert!(s.min.is_empty() && s.total.is_empty() && s.circular_mean.is_empty());
        assert_eq!(s.missing, vec![1, 3]);
    }

    #[test]
    fn no_choice_is_the_websites_and_an_unset_unit_follows_the_preset() {
        let w = WebsiteView {
            units: UnitChoice::from_preset(Preset::Metric),
            ..site(1, "a.test")
        };
        assert_eq!(units(&w, None), Ok(w.units));
        let asked = pb::UnitChoice {
            preset: pb::UnitPreset::Uk as i32,
            speed: Some(0),
            ..Default::default()
        };
        assert_eq!(
            units(&w, Some(&asked)),
            Ok(UnitChoice::from_preset(Preset::Uk))
        );
    }

    #[test]
    fn an_unknown_preset_or_unit_number_is_refused() {
        let w = site(1, "a.test");
        let preset = pb::UnitChoice {
            preset: 42,
            ..Default::default()
        };
        assert_eq!(
            units(&w, Some(&preset)),
            Err(ApiError::BadRequest(
                "There is no unit preset numbered 42.".into()
            ))
        );
        let unit = pb::UnitChoice {
            rain: Some(999),
            ..Default::default()
        };
        assert_eq!(
            units(&w, Some(&unit)),
            Err(ApiError::BadRequest(
                "There is no unit numbered 999.".into()
            ))
        );
        let wrong = pb::UnitChoice {
            rain: Some(pb::Unit::MmPerHour as i32),
            ..Default::default()
        };
        assert!(
            units(&w, Some(&wrong)).is_err(),
            "mm/h is not a rain choice"
        );
    }

    #[test]
    fn a_history_step_needs_a_unit_and_a_count() {
        let req = |step: pb::Step| pb::GetHistoryRequest {
            step: Some(step),
            ..Default::default()
        };
        let ok = history_request(&req(pb::Step {
            count: 15,
            unit: pb::StepUnit::Minute as i32,
        }))
        .expect("a request");
        assert_eq!(ok.step, Some(chrono::Duration::minutes(15)));
        assert!(history_request(&req(pb::Step {
            count: 0,
            unit: pb::StepUnit::Hour as i32,
        }))
        .is_err());
        assert!(history_request(&req(pb::Step { count: 1, unit: 0 })).is_err());
    }

    #[test]
    fn a_history_keeps_its_step_times_and_units() {
        let from = DateTime::from_timestamp(1_765_670_400, 0).expect("a time");
        let h = history(History {
            station: 2,
            from,
            to: from + chrono::Duration::hours(1),
            step: history::Step {
                count: 15,
                unit: StepUnit::Minute,
            },
            units: [("out_temp", "degC")].into(),
            time: vec![from],
            series: [("out_temp", Series::default())].into(),
        });
        assert_eq!(
            h.step,
            Some(pb::Step {
                count: 15,
                unit: pb::StepUnit::Minute as i32
            })
        );
        assert_eq!(h.time, vec![timestamp(from)]);
        assert_eq!(h.units["out_temp"], pb::Unit::DegC as i32);
        assert!(h.series.contains_key("out_temp"));
    }
}
