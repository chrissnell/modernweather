//! The state message: one JSON object per station per tick.

use mw_component::SnowTotals;
use mw_types::MetricKey;
use serde_json::{Map, Value};

use super::board::Tick;
use super::fields::{Field, SnowPart, Source};

/// Everything one station's state message is built from.
#[derive(Debug, Clone, Copy)]
pub struct Values<'a> {
    /// The board's tick.
    pub tick: &'a Tick,
    /// Today's rain from the window rollup, for stations that report increments.
    pub day_rain_window: Option<f64>,
    /// `snow_totals_cache`, for snow gauges.
    pub snow: Option<&'a SnowTotals>,
}

/// Round away `f32`-to-`f64` noise: 41.2_f32 is 41.20000076293945 as an `f64`.
fn tidy(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

fn value(field: &Field, v: &Values<'_>) -> Option<f64> {
    let latest = |key: MetricKey| v.tick.latest.as_ref().and_then(|r| r.get(key));
    match field.source {
        Source::Metric(key) => latest(key),
        Source::DayRain => v.day_rain_window.or_else(|| latest(MetricKey::DayRain)),
        Source::WindGust => v.tick.gust,
        Source::TempHighToday => v.tick.high,
        Source::TempLowToday => v.tick.low,
        Source::WindGustToday => v.tick.gust_today,
        Source::Snow(part) => v.snow.map(|t| {
            f64::from(match part {
                SnowPart::Depth => t.depth,
                SnowPart::Today => t.today,
                SnowPart::Last24 => t.last24,
                SnowPart::Last72 => t.last72,
                SnowPart::Storm => t.storm,
                SnowPart::Season => t.season,
                SnowPart::Rate => t.fall_rate,
            })
        }),
    }
}

/// The state message. Every advertised field is present; a missing value is `null`, which
/// Home Assistant shows as *unknown*.
pub fn message(fields: &[Field], v: &Values<'_>) -> Value {
    let mut map = Map::new();
    for field in fields {
        let x = value(field, v).filter(|x| x.is_finite()).map(tidy);
        map.insert(field.name.to_string(), x.map_or(Value::Null, Value::from));
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use mw_types::Reading;

    use crate::mqtt::fields::advertised;

    fn davis() -> Vec<Field> {
        let seen: BTreeSet<&'static str> = ["out_temp", "out_humidity", "wind_speed", "day_rain"]
            .into_iter()
            .collect();
        advertised(&seen)
    }

    #[test]
    fn exactly_the_advertised_fields_with_null_for_missing() {
        let fields = davis();
        let tick = Tick {
            latest: Some(Arc::new(Reading {
                out_temp: Some(41.2),
                wind_speed: Some(6.0),
                ..Reading::default()
            })),
            gust: Some(18.0),
            high: Some(44.8),
            low: None,
            gust_today: Some(27.0),
        };
        let v = Values {
            tick: &tick,
            day_rain_window: None,
            snow: None,
        };
        let msg = message(&fields, &v);
        let obj = msg.as_object().expect("an object");

        let keys: BTreeSet<&str> = obj.keys().map(String::as_str).collect();
        let want: BTreeSet<&str> = fields.iter().map(|f| f.name).collect();
        assert_eq!(keys, want);

        assert_eq!(
            obj["out_temp"],
            serde_json::json!(41.2),
            "f32 noise is tidied away"
        );
        assert_eq!(obj["wind_gust"], serde_json::json!(18.0));
        assert_eq!(obj["temp_high_today"], serde_json::json!(44.8));
        assert!(obj["out_humidity"].is_null());
        assert!(obj["temp_low_today"].is_null());
        assert!(obj["day_rain"].is_null());
    }

    #[test]
    fn day_rain_prefers_the_window_then_the_reading() {
        let fields = davis();
        let tick = Tick {
            latest: Some(Arc::new(Reading {
                day_rain: Some(0.12),
                ..Reading::default()
            })),
            ..Tick::default()
        };
        let from_reading = message(
            &fields,
            &Values {
                tick: &tick,
                day_rain_window: None,
                snow: None,
            },
        );
        assert_eq!(from_reading["day_rain"], serde_json::json!(0.12));
        let from_window = message(
            &fields,
            &Values {
                tick: &tick,
                day_rain_window: Some(0.3),
                snow: None,
            },
        );
        assert_eq!(from_window["day_rain"], serde_json::json!(0.3));
    }

    #[test]
    fn snow_totals_come_from_the_cache() {
        let seen: BTreeSet<&'static str> = ["snow_depth"].into_iter().collect();
        let fields = advertised(&seen);
        let totals = SnowTotals {
            computed_at: chrono::Utc::now(),
            depth: 4.7,
            today: 1.4,
            last24: 2.1,
            last72: 4.7,
            season: 31.0,
            storm: 4.7,
            fall_rate: 0.3,
        };
        let tick = Tick::default();
        let msg = message(
            &fields,
            &Values {
                tick: &tick,
                day_rain_window: None,
                snow: Some(&totals),
            },
        );
        assert_eq!(msg["snow_today"], serde_json::json!(1.4));
        assert_eq!(msg["snowfall_rate"], serde_json::json!(0.3));
        assert!(msg["snow_depth"].is_null(), "no live reading yet");
    }
}
