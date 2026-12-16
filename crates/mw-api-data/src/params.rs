//! Query parameters, each parsed into the type the query layer takes, with an error a person
//! can act on.

use std::collections::HashSet;
use std::ops::RangeInclusive;

use chrono::{DateTime, Duration, Utc};
use mw_types::units::{Preset, UnitChoice};
use mw_types::{Strategy, DERIVED, METRICS, QUANTITIES};

use crate::error::ApiError;
use crate::forecast::Period;

/// A decoded query string. An empty value reads as absent.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Query(Vec<(String, String)>);

impl Query {
    pub fn parse(raw: Option<&str>) -> Self {
        let Some(raw) = raw else {
            return Self::default();
        };
        let pairs = raw
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|pair| {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                (decode(k), decode(v))
            })
            .collect();
        Self(pairs)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    }
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(hi), Some(lo)) => {
                    out.push(hi << 4 | lo);
                    i += 3;
                    continue;
                }
                _ => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// The units a request is served in: the website's setting, or the named preset, with
/// any per-quantity overrides on top.
pub fn resolve_units(
    website: UnitChoice,
    preset: Option<&str>,
    overrides: &[(&str, &str)],
) -> Result<UnitChoice, ApiError> {
    let mut choice = match preset {
        Some(code) => UnitChoice::from_preset(Preset::parse(code).map_err(|e| bad(e.to_string()))?),
        None => website,
    };
    for (quantity, code) in overrides {
        choice = choice
            .with(quantity, code)
            .map_err(|e| bad(e.to_string()))?;
    }
    Ok(choice)
}

/// `units` and the six quantity overrides.
pub fn units(q: &Query, website: UnitChoice) -> Result<UnitChoice, ApiError> {
    let overrides: Vec<(&str, &str)> = QUANTITIES
        .iter()
        .filter_map(|info| q.get(info.name).map(|code| (info.name, code)))
        .collect();
    resolve_units(website, q.get("units"), &overrides)
}

/// A registry key a value can be served under: a stored or a derived metric.
pub fn metric_key(name: &str) -> Result<&'static str, ApiError> {
    METRICS
        .iter()
        .map(|m| m.name)
        .chain(DERIVED.iter().map(|d| d.name))
        .find(|k| *k == name)
        .ok_or_else(|| bad(format!("There is no metric called '{name}'.")))
}

/// `metrics`, a comma list of registry keys.
pub fn metrics(q: &Query) -> Result<Option<Vec<&'static str>>, ApiError> {
    q.get("metrics")
        .map(|raw| metric_list(comma(raw)))
        .transpose()
}

/// Registry keys, each checked, without repeats.
pub fn metric_list<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<&'static str>, ApiError> {
    let mut out: Vec<&'static str> = Vec::new();
    for name in names {
        let key = metric_key(name)?;
        if !out.contains(&key) {
            out.push(key);
        }
    }
    Ok(out)
}

fn comma(raw: &str) -> impl Iterator<Item = &str> {
    raw.split(',').map(str::trim).filter(|s| !s.is_empty())
}

/// The most station ids one request may name; no install has anywhere near this many.
pub const MAX_STATIONS: usize = 100;

/// `ids` without repeats, in the order first named, or a bad request past [`MAX_STATIONS`].
pub fn unique_stations(ids: &[i64]) -> Result<Vec<i64>, ApiError> {
    if ids.len() > MAX_STATIONS {
        return Err(too_many_stations());
    }
    let mut seen = HashSet::with_capacity(ids.len());
    Ok(ids.iter().copied().filter(|id| seen.insert(*id)).collect())
}

fn too_many_stations() -> ApiError {
    bad(format!("Ask for at most {MAX_STATIONS} stations at once."))
}

/// `stations`, a comma list of station ids.
pub fn stations(q: &Query) -> Result<Option<Vec<i64>>, ApiError> {
    let Some(raw) = q.get("stations") else {
        return Ok(None);
    };
    let mut ids = Vec::new();
    for part in comma(raw) {
        if ids.len() == MAX_STATIONS {
            return Err(too_many_stations());
        }
        ids.push(part.parse::<i64>().map_err(|_| {
            bad(format!(
                "'{part}' is not a station id. Use numbers, such as stations=2,5."
            ))
        })?);
    }
    unique_stations(&ids).map(Some)
}

/// A `{station}` path segment. One that is not a number is a station that does not exist.
pub fn station_id(raw: &str) -> Result<i64, ApiError> {
    raw.parse::<i64>().map_err(|_| ApiError::no_station(raw))
}

/// An RFC 3339 instant, also accepted to the minute (`2026-12-13T00:00Z`).
pub fn instant(q: &Query, name: &str) -> Result<Option<DateTime<Utc>>, ApiError> {
    let Some(raw) = q.get(name) else {
        return Ok(None);
    };
    parse_instant(raw)
        .map(Some)
        .ok_or_else(|| bad(format!("{name} must be a time such as 2026-12-13T00:00Z.")))
}

fn parse_instant(raw: &str) -> Option<DateTime<Utc>> {
    if let Ok(t) = DateTime::parse_from_rfc3339(raw) {
        return Some(t.with_timezone(&Utc));
    }
    let (minute, zone) = (raw.get(..16)?, raw.get(16..)?);
    if minute.as_bytes().get(13) != Some(&b':') || !zone.starts_with(['Z', 'z', '+', '-']) {
        return None;
    }
    DateTime::parse_from_rfc3339(&format!("{minute}:00{zone}"))
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// A length of time written `<n>m`, `<n>h` or `<n>d`, with `n` at least 1.
pub fn duration(q: &Query, name: &str) -> Result<Option<Duration>, ApiError> {
    let Some(raw) = q.get(name) else {
        return Ok(None);
    };
    parse_duration(raw).map(Some).ok_or_else(|| {
        bad(format!(
            "{name} must be a whole number of minutes, hours or days, such as 15m, 6h or 7d."
        ))
    })
}

fn parse_duration(raw: &str) -> Option<Duration> {
    let unit = raw.chars().last()?;
    let n = &raw[..raw.len() - unit.len_utf8()];
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: i64 = n.parse().ok().filter(|n| *n >= 1)?;
    match unit {
        'm' => Duration::try_minutes(n),
        'h' => Duration::try_hours(n),
        'd' => Duration::try_days(n),
        _ => None,
    }
}

/// Every aggregate, in the order the catalogue lists them.
pub const AGGREGATES: [Strategy; 5] = [
    Strategy::Mean,
    Strategy::Min,
    Strategy::Max,
    Strategy::Total,
    Strategy::CircularMean,
];

pub fn aggregate_name(s: Strategy) -> &'static str {
    match s {
        Strategy::Mean => "mean",
        Strategy::Min => "min",
        Strategy::Max => "max",
        Strategy::Total => "total",
        Strategy::CircularMean => "circular_mean",
    }
}

/// `aggregates`, a comma list drawn from [`AGGREGATES`].
pub fn aggregates(q: &Query) -> Result<Option<Vec<Strategy>>, ApiError> {
    q.get("aggregates")
        .map(|raw| aggregate_list(comma(raw)))
        .transpose()
}

/// Aggregate names, each checked, without repeats.
pub fn aggregate_list<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<Strategy>, ApiError> {
    let mut out = Vec::new();
    for name in names {
        let s = AGGREGATES
            .into_iter()
            .find(|s| aggregate_name(*s) == name)
            .ok_or_else(|| {
                let names: Vec<&str> = AGGREGATES.into_iter().map(aggregate_name).collect();
                bad(format!(
                    "There is no aggregate called '{name}'. Use one of: {}.",
                    names.join(", ")
                ))
            })?;
        if !out.contains(&s) {
            out.push(s);
        }
    }
    Ok(out)
}

/// `units_map`: whether readings carry their unit codes. Without it, they do.
pub fn units_map(q: &Query) -> Result<bool, ApiError> {
    match q.get("units_map") {
        None | Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(other) => Err(bad(format!(
            "'{other}' is not a units_map choice. Use true or false."
        ))),
    }
}

/// A count named `name`, such as `days=7`, within `range`.
pub fn count(
    q: &Query,
    name: &str,
    range: RangeInclusive<usize>,
) -> Result<Option<usize>, ApiError> {
    let Some(raw) = q.get(name) else {
        return Ok(None);
    };
    raw.parse::<usize>()
        .ok()
        .filter(|n| range.contains(n))
        .map(Some)
        .ok_or_else(|| {
            bad(format!(
                "'{raw}' is not a number of {name} the forecast has. Use {name} between {} and {}.",
                range.start(),
                range.end()
            ))
        })
}

/// `fields`, a comma list of forecast period keys, without repeats.
pub fn fields(q: &Query) -> Result<Option<Vec<&'static str>>, ApiError> {
    let Some(raw) = q.get("fields") else {
        return Ok(None);
    };
    let valid = &Period::FIELDS;
    let mut out = Vec::new();
    for name in comma(raw) {
        let key = valid.iter().find(|k| **k == name).ok_or_else(|| {
            bad(format!(
                "There is no forecast field called '{name}'. Use one of: {}.",
                valid.join(", ")
            ))
        })?;
        if !out.contains(key) {
            out.push(*key);
        }
    }
    Ok(Some(out))
}

fn bad(summary: String) -> ApiError {
    ApiError::BadRequest(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(raw: &str) -> Query {
        Query::parse(Some(raw))
    }

    fn us() -> UnitChoice {
        UnitChoice::from_preset(Preset::Us)
    }

    fn summary<T: std::fmt::Debug>(r: Result<T, ApiError>) -> String {
        r.expect_err("an error").summary().to_owned()
    }

    #[test]
    fn a_query_is_percent_decoded_and_an_empty_value_is_absent() {
        let p = q("speed=km%2Fh&units=&metrics=out_temp,wind_speed&x=a+b&bad=%zz");
        assert_eq!(p.get("speed"), Some("km/h"));
        assert_eq!(p.get("units"), None);
        assert_eq!(p.get("x"), Some("a b"));
        assert_eq!(p.get("bad"), Some("%zz"));
        assert_eq!(Query::parse(None).get("x"), None);
    }

    #[test]
    fn units_start_from_the_website_and_take_overrides() {
        let metric = UnitChoice::from_preset(Preset::Metric);
        let c = units(&q("speed=kn"), metric).expect("valid");
        assert_eq!((c.temperature, c.speed), ("degC", "kn"));
        let c = units(&q("units=us&pressure=hPa"), metric).expect("valid");
        assert_eq!((c.temperature, c.pressure), ("degF", "hPa"));
        assert_eq!(units(&q(""), metric).expect("valid"), metric);
        let c = units(&q("speed=km/h"), us()).expect("valid");
        assert_eq!(c.speed, "km/h");
    }

    #[test]
    fn a_bad_unit_names_what_would_work() {
        assert_eq!(
            summary(units(&q("units=imperial"), us())),
            "There is no unit preset called 'imperial'. Use one of: us, metric, uk, canada, metric_ms."
        );
        assert_eq!(
            summary(units(&q("speed=degC"), us())),
            "speed cannot be degC. Use one of: mph, km/h, m/s, kn."
        );
    }

    #[test]
    fn metrics_are_registry_keys_stored_or_derived() {
        assert_eq!(
            metrics(&q("metrics=out_temp,snow_24h,out_temp")).expect("valid"),
            Some(vec!["out_temp", "snow_24h"])
        );
        assert_eq!(metrics(&q("")).expect("valid"), None);
        assert_eq!(
            summary(metrics(&q("metrics=out_temp,otemp"))),
            "There is no metric called 'otemp'."
        );
    }

    #[test]
    fn stations_keep_their_first_order_and_are_capped_at_a_hundred() {
        assert_eq!(
            stations(&q("stations=3,2,3,1,2")).expect("valid"),
            Some(vec![3, 2, 1])
        );
        let many: Vec<String> = (1..=101).map(|i| i.to_string()).collect();
        assert_eq!(
            summary(stations(&q(&format!("stations={}", many.join(","))))),
            "Ask for at most 100 stations at once."
        );
        let hundred: Vec<String> = (1..=100).map(|i| i.to_string()).collect();
        assert!(stations(&q(&format!("stations={}", hundred.join(",")))).is_ok());
    }

    #[test]
    fn stations_are_ids() {
        assert_eq!(
            stations(&q("stations=2,5")).expect("valid"),
            Some(vec![2, 5])
        );
        assert_eq!(
            summary(stations(&q("stations=2,abc"))),
            "'abc' is not a station id. Use numbers, such as stations=2,5."
        );
        assert_eq!(
            summary(station_id("abc")),
            "No station abc on this website."
        );
        assert_eq!(station_id("7"), Ok(7));
    }

    #[test]
    fn instants_are_rfc_3339_or_to_the_minute() {
        let want: DateTime<Utc> = "2026-12-13T00:00:00Z".parse().expect("an instant");
        assert_eq!(
            instant(&q("from=2026-12-13T00:00Z"), "from"),
            Ok(Some(want))
        );
        assert_eq!(
            instant(&q("from=2026-12-13T00:00:00Z"), "from"),
            Ok(Some(want))
        );
        assert_eq!(
            instant(&q("from=2026-12-12T17:00-07:00"), "from"),
            Ok(Some(want))
        );
        assert_eq!(
            instant(&q("from=2026-12-12T17:00:00%2B00:00"), "from")
                .expect("valid")
                .map(|t| t.to_rfc3339()),
            Some("2026-12-12T17:00:00+00:00".to_owned())
        );
        assert_eq!(
            summary(instant(&q("to=yesterday"), "to")),
            "to must be a time such as 2026-12-13T00:00Z."
        );
    }

    #[test]
    fn durations_are_minutes_hours_or_days() {
        assert_eq!(
            duration(&q("step=15m"), "step"),
            Ok(Some(Duration::minutes(15)))
        );
        assert_eq!(
            duration(&q("range=6h"), "range"),
            Ok(Some(Duration::hours(6)))
        );
        assert_eq!(
            duration(&q("range=7d"), "range"),
            Ok(Some(Duration::days(7)))
        );
        for bad in [
            "0m", "m", "15", "1w", "-1h", "1.5h", "1é", "1%C3%A9", "%FF", "1%FF",
        ] {
            assert_eq!(
                summary(duration(&q(&format!("step={bad}")), "step")),
                "step must be a whole number of minutes, hours or days, such as 15m, 6h or 7d.",
                "{bad}"
            );
        }
    }

    #[test]
    fn aggregates_are_the_catalogues_names() {
        assert_eq!(
            aggregates(&q("aggregates=max,mean")).expect("valid"),
            Some(vec![Strategy::Max, Strategy::Mean])
        );
        assert_eq!(
            summary(aggregates(&q("aggregates=avg"))),
            "There is no aggregate called 'avg'. Use one of: mean, min, max, total, circular_mean."
        );
    }
}
