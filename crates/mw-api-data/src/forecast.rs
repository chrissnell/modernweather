//! `GET /data/v2/stations/{station}/forecast`: the stored Aeris periods, under v2's names,
//! in the units asked for.

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::Response;
use chrono::{DateTime, NaiveDate, Utc};
use mw_component::ForecastQuery;
use mw_types::units::UnitChoice;
use mw_types::{weather_code, Quantity, Unit};
use serde::{Serialize, Serializer};
use serde_json::Value as Json;

use crate::component::{Ask, Handlers};
use crate::config::{StationView, WebsiteView};
use crate::error::ApiError;
use crate::reading::{optional_time, Value};
use crate::reply::{self, Tag};

const UNAVAILABLE: &str = "The forecast is unavailable right now.";
const MM_PER_INCH: f64 = 25.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
#[schema(rename_all = "lowercase")]
pub enum Span {
    Daily,
    Hourly,
}

impl Span {
    pub fn parse(raw: Option<&str>) -> Result<Self, ApiError> {
        match raw {
            None | Some("daily") => Ok(Self::Daily),
            Some("hourly") => Ok(Self::Hourly),
            Some(other) => Err(ApiError::BadRequest(format!(
                "There is no forecast span called '{other}'. Use daily or hourly."
            ))),
        }
    }

    /// The stored forecast this span reads, as `/forecast/{span}` names it.
    pub fn hours(self) -> u32 {
        match self {
            Self::Daily => 240,
            Self::Hourly => 24,
        }
    }
}

/// One day or hour. Anything the forecast provider did not give is `null`.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct Period {
    /// The period's calendar date where the forecast is, as the provider wrote it.
    #[serde(serialize_with = "optional_date")]
    #[schema(value_type = Option<String>, format = Date, required)]
    pub date: Option<NaiveDate>,
    #[serde(serialize_with = "optional_time")]
    #[schema(required)]
    pub time: Option<DateTime<Utc>>,
    #[schema(value_type = Option<f64>, required)]
    pub high_temp: Value,
    #[schema(value_type = Option<f64>, required)]
    pub low_temp: Value,
    #[schema(value_type = Option<f64>, required)]
    pub temp: Value,
    #[schema(value_type = Option<f64>, required)]
    pub feels_like_high: Value,
    #[schema(value_type = Option<f64>, required)]
    pub feels_like_low: Value,
    /// Chance of precipitation, %.
    #[schema(value_type = Option<f64>, required)]
    pub pop: Value,
    #[schema(value_type = Option<f64>, required)]
    pub precipitation: Value,
    #[schema(value_type = Option<f64>, required)]
    pub ice: Value,
    #[schema(value_type = Option<f64>, required)]
    pub snow: Value,
    #[schema(value_type = Option<f64>, required)]
    pub wind_speed: Value,
    #[schema(value_type = Option<f64>, required)]
    pub wind_gust: Value,
    #[schema(value_type = Option<f64>, required)]
    pub wind_dir: Value,
    /// In words, such as `Snow Showers`.
    #[schema(value_type = Option<String>, required)]
    pub weather: Value,
    /// The provider's coded weather, such as `S:R:S`.
    #[schema(value_type = Option<String>, required)]
    pub weather_code: Value,
    /// The Weather Icons glyph for the weather.
    #[schema(value_type = Option<String>, required)]
    pub icon: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
#[schema(as = Forecast)]
pub struct ForecastBody {
    /// The station's id.
    pub station: i64,
    /// When the forecast was fetched.
    #[serde(serialize_with = "optional_time")]
    #[schema(required)]
    pub updated: Option<DateTime<Utc>>,
    /// Each period field's unit code.
    #[schema(value_type = BTreeMap<String, String>)]
    pub units: BTreeMap<&'static str, &'static str>,
    pub periods: Vec<Period>,
}

fn optional_date<S: Serializer>(v: &Option<NaiveDate>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(d) => s.collect_str(&d.format("%Y-%m-%d")),
        None => s.serialize_none(),
    }
}

/// How each numeric field is stored by the Aeris fetcher, and what it is served as.
struct Field {
    name: &'static str,
    source: &'static str,
    stored: Unit,
    quantity: Option<Quantity>,
    /// Applied before conversion: snow is stored in inches and converted as a snow depth.
    scale: f64,
}

const fn field(
    name: &'static str,
    source: &'static str,
    stored: Unit,
    quantity: Option<Quantity>,
) -> Field {
    Field {
        name,
        source,
        stored,
        quantity,
        scale: 1.0,
    }
}

const FIELDS: [Field; 12] = [
    field(
        "high_temp",
        "maxTempF",
        Unit::DegF,
        Some(Quantity::Temperature),
    ),
    field(
        "low_temp",
        "minTempF",
        Unit::DegF,
        Some(Quantity::Temperature),
    ),
    field("temp", "avgTempF", Unit::DegF, Some(Quantity::Temperature)),
    field(
        "feels_like_high",
        "maxFeelslikeF",
        Unit::DegF,
        Some(Quantity::Temperature),
    ),
    field(
        "feels_like_low",
        "minFeelslikeF",
        Unit::DegF,
        Some(Quantity::Temperature),
    ),
    field("pop", "pop", Unit::Percent, None),
    field("precipitation", "precipIN", Unit::In, Some(Quantity::Rain)),
    field("ice", "iceaccumIN", Unit::In, Some(Quantity::Rain)),
    Field {
        scale: MM_PER_INCH,
        ..field("snow", "snowIN", Unit::Mm, Some(Quantity::Snow))
    },
    field(
        "wind_speed",
        "windSpeedMPH",
        Unit::Mph,
        Some(Quantity::Speed),
    ),
    field(
        "wind_gust",
        "windSpeedMaxMPH",
        Unit::Mph,
        Some(Quantity::Speed),
    ),
    field("wind_dir", "windDirDEG", Unit::Deg, None),
];

fn units(choice: &UnitChoice) -> BTreeMap<&'static str, &'static str> {
    FIELDS
        .iter()
        .map(|f| (f.name, choice.target(f.stored, f.quantity).code()))
        .collect()
}

fn period(p: &Json, choice: &UnitChoice) -> Period {
    let num = |name: &str| -> Value {
        let Some(f) = FIELDS.iter().find(|f| f.name == name) else {
            return Value::Null;
        };
        match p.get(f.source).and_then(Json::as_f64) {
            Some(v) => Value::Number(choice.convert(f.stored, f.quantity, None, v * f.scale).1),
            None => Value::Null,
        }
    };
    let text = |key: &str| match p.get(key).and_then(Json::as_str) {
        Some(s) if !s.is_empty() => Value::Text(s.to_owned()),
        _ => Value::Null,
    };
    let iso = p.get("dateTimeISO").and_then(Json::as_str);
    Period {
        date: iso
            .and_then(|s| s.get(..10))
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()),
        time: iso
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|t| t.with_timezone(&Utc)),
        high_temp: num("high_temp"),
        low_temp: num("low_temp"),
        temp: num("temp"),
        feels_like_high: num("feels_like_high"),
        feels_like_low: num("feels_like_low"),
        pop: num("pop"),
        precipitation: num("precipitation"),
        ice: num("ice"),
        snow: num("snow"),
        wind_speed: num("wind_speed"),
        wind_gust: num("wind_gust"),
        wind_dir: num("wind_dir"),
        weather: text("weather"),
        weather_code: text("weatherPrimaryCoded"),
        icon: match glyph(p) {
            Some(g) => Value::Text(g.to_owned()),
            None => text("weatherIcon"),
        },
    }
}

/// The Weather Icons glyph for the period's coded weather. A forecast stored before the
/// fetcher wrote glyphs carries the vendor's image name (`snow.png`) as its icon instead.
fn glyph(p: &Json) -> Option<&'static str> {
    let coded = p.get("weatherPrimaryCoded")?.as_str()?;
    weather_code(coded.split(':').nth(2)?).map(|(glyph, _)| glyph)
}

/// A station's stored forecast for `span`, in `choice`'s units.
pub async fn forecast(
    h: &Handlers,
    station: &StationView,
    span: Span,
    choice: &UnitChoice,
) -> Result<ForecastBody, ApiError> {
    let store = h
        .forecasts
        .load()
        .ok_or_else(|| ApiError::Unavailable(UNAVAILABLE.into()))?;
    let row = store
        .forecast(ForecastQuery {
            station: Some(station.key.clone()),
            span_hours: span.hours(),
        })
        .await
        .map_err(|e| {
            tracing::warn!(err = %mw_types::DisplayChain(&e), "the forecast could not be read");
            ApiError::Unavailable(UNAVAILABLE.into())
        })?;
    let (updated, periods) = match row {
        Some(row) => {
            let data: Json = serde_json::from_str(&row.data).unwrap_or(Json::Null);
            let periods = data
                .as_array()
                .map(|a| a.iter().map(|p| period(p, choice)).collect())
                .unwrap_or_default();
            (Some(row.updated_at), periods)
        }
        None => (None, Vec::new()),
    };
    Ok(ForecastBody {
        station: station.id,
        updated,
        units: units(choice),
        periods,
    })
}

pub async fn handle(ask: &Ask<'_>, raw: &str) -> Result<Response<Body>, ApiError> {
    let station = ask.h.station(ask.website, raw)?;
    let choice = crate::params::units(&ask.query, ask.website.units)?;
    let span = Span::parse(ask.query.get("span"))?;
    let body = forecast(ask.h, station, span, &choice).await?;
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
    use mw_component::Forecast;
    use mw_types::units::Preset;
    use mw_types::StationKey;
    use serde_json::json;

    const RECORDED: &str = include_str!("testdata/forecast-240.json");

    fn world(db: Option<Db>) -> World {
        World {
            websites: vec![WebsiteView {
                primary_station: Some(StationKey::new("backyard")),
                ..site(1, "backyard.test")
            }],
            stations: vec![station(2, "backyard", Some((39.7, -105.0)))],
            snapshots: Vec::new(),
            db,
        }
    }

    fn with_forecast(span: u32, data: &str) -> Db {
        let mut db = Db::default();
        db.forecasts.insert(
            (StationKey::new("backyard"), span),
            Forecast {
                updated_at: "2026-10-28T15:45:12Z".parse().expect("an instant"),
                data: data.to_owned(),
            },
        );
        db
    }

    fn dated(iso: &str) -> Period {
        period(
            &json!({ "dateTimeISO": iso }),
            &UnitChoice::from_preset(Preset::Us),
        )
    }

    #[test]
    fn a_period_keeps_the_providers_local_date() {
        let west = dated("2026-10-30T00:00:00-06:00");
        assert_eq!(west.date, NaiveDate::from_ymd_opt(2026, 10, 30));
        assert_eq!(west.time, "2026-10-30T06:00:00Z".parse().ok());
        // East of UTC, the instant falls on the previous UTC day.
        let east = dated("2026-10-30T00:00:00+10:00");
        assert_eq!(east.date, NaiveDate::from_ymd_opt(2026, 10, 30));
        assert_eq!(east.time, "2026-10-29T14:00:00Z".parse().ok());
    }

    #[test]
    fn a_missing_or_malformed_date_is_none() {
        assert_eq!(dated("garbage").date, None);
        assert_eq!(dated("2026-13-01T00:00:00-06:00").date, None);
        let p = period(&json!({}), &UnitChoice::from_preset(Preset::Us));
        assert_eq!(p.date, None);
    }

    #[tokio::test]
    async fn each_served_period_starts_with_its_date() {
        let h = world(Some(with_forecast(240, RECORDED))).handlers();
        let (_, _, body) = get(&h, "backyard.test", "/data/v2/stations/2/forecast", &[]).await;
        for p in body["periods"].as_array().expect("a list") {
            let first = p.as_object().expect("a period").keys().next();
            assert_eq!(first.map(String::as_str), Some("date"));
            assert!(p["date"].as_str().expect("a date").starts_with("2026-"));
        }
    }

    #[tokio::test]
    async fn a_recorded_forecast_is_reshaped_and_converted() {
        let h = world(Some(with_forecast(240, RECORDED))).handlers();
        let (status, _, body) = get(&h, "backyard.test", "/data/v2/stations/2/forecast", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["updated"], json!("2026-10-28T15:45:12Z"));
        assert_eq!(body["periods"].as_array().expect("a list").len(), 10);
        assert_eq!(
            body["periods"][2],
            json!({"date": "2026-10-30", "time": "2026-10-30T06:00:00Z", "high_temp": 46, "low_temp": 22, "temp": 34,
                   "feels_like_high": 43, "feels_like_low": 17, "pop": 70,
                   "precipitation": 0.31, "ice": 0, "snow": 3.5, "wind_speed": 9,
                   "wind_gust": 16, "wind_dir": 45, "weather": "Snow Showers",
                   "weather_code": "S:R:S", "icon": "\u{f01b}"})
        );
        assert_eq!(body["units"]["snow"], json!("in"));
        assert_eq!(body["units"]["wind_dir"], json!("deg"));

        let (_, _, body) = get(
            &h,
            "backyard.test",
            "/data/v2/stations/2/forecast?units=metric",
            &[],
        )
        .await;
        let p = &body["periods"][2];
        assert_eq!(p["high_temp"], json!(7.8));
        assert_eq!(p["precipitation"], json!(7.9));
        assert_eq!(p["snow"], json!(8.9));
        assert_eq!(p["wind_speed"], json!(14.5));
        assert_eq!(body["units"]["high_temp"], json!("degC"));
        assert_eq!(body["units"]["precipitation"], json!("mm"));
        assert_eq!(body["units"]["snow"], json!("cm"));
        assert_eq!(body["units"]["wind_gust"], json!("km/h"));
    }

    #[tokio::test]
    async fn hourly_reads_the_24_hour_forecast_and_a_missing_field_is_null() {
        let h = world(Some(with_forecast(24, r#"[{"pop": 5, "weather": ""}]"#))).handlers();
        let (_, _, body) = get(
            &h,
            "backyard.test",
            "/data/v2/stations/2/forecast?span=hourly",
            &[],
        )
        .await;
        let p = &body["periods"][0];
        assert_eq!(p["pop"], json!(5));
        assert_eq!(p["time"], json!(null));
        assert_eq!(p["date"], json!(null));
        assert_eq!(p["high_temp"], json!(null));
        assert_eq!(p["weather"], json!(null));
    }

    #[tokio::test]
    async fn no_forecast_row_is_an_empty_list() {
        let h = world(Some(Db::default())).handlers();
        let (status, _, body) = get(&h, "backyard.test", "/data/v2/stations/2/forecast", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["updated"], json!(null));
        assert_eq!(body["periods"], json!([]));
        assert_eq!(body["station"], json!(2));
    }

    #[tokio::test]
    async fn a_bad_span_is_400_and_no_store_is_503() {
        let h = world(Some(Db::default())).handlers();
        let (status, _, body) = get(
            &h,
            "backyard.test",
            "/data/v2/stations/2/forecast?span=weekly",
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            body["summary"],
            json!("There is no forecast span called 'weekly'. Use daily or hourly.")
        );
        let h = world(None).handlers();
        let (status, _, body) = get(&h, "backyard.test", "/data/v2/stations/2/forecast", &[]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["summary"], json!(UNAVAILABLE));
        let down = Db {
            down: true,
            ..Db::default()
        };
        let h = world(Some(down)).handlers();
        let (status, _, _) = get(&h, "backyard.test", "/data/v2/stations/2/forecast", &[]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }
}
