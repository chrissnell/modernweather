//! What a station advertises to Home Assistant: one [`Field`] per sensor.

use std::collections::BTreeSet;

use mw_types::{MetricKey, MetricMeta, METRICS};

use super::ha;

/// Registry metrics that are never sensors: a per-reading increment that `day_rain`
/// replaces, and two bookkeeping fields.
const EXCLUDED: &[&str] = &["rain_incremental", "date_utc", "tz"];

/// One sensor in the discovery message and one key in the state message.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Field {
    /// The state message key, and the tail of `unique_id`. A registry key for a
    /// measurement, so Home Assistant's history survives upgrades.
    pub name: &'static str,
    /// The sensor's name in Home Assistant.
    pub label: &'static str,
    /// Home Assistant's unit string.
    pub unit: Option<&'static str>,
    /// Home Assistant's `device_class`.
    pub device_class: Option<&'static str>,
    /// Home Assistant's `state_class`.
    pub state_class: Option<&'static str>,
    /// `suggested_display_precision`.
    pub precision: u8,
    /// `enabled_by_default`. Only `snow_distance` starts disabled.
    pub enabled: bool,
    /// Where the value comes from.
    pub source: Source,
}

/// Where a field's value comes from on each tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The latest reading.
    Metric(MetricKey),
    /// The day-window rain sum if there is one, else the station's own `day_rain`.
    DayRain,
    /// The highest wind speed since the previous tick.
    WindGust,
    /// Today's highest outside temperature.
    TempHighToday,
    /// Today's lowest outside temperature.
    TempLowToday,
    /// Today's highest wind speed.
    WindGustToday,
    /// A `snow_totals_cache` figure, in inches.
    Snow(SnowPart),
}

/// The seven `snow_totals_cache` figures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnowPart {
    /// `snowdepth`.
    Depth,
    /// `snowtoday`.
    Today,
    /// `snowlast24`.
    Last24,
    /// `snowlast72`.
    Last72,
    /// `snowstorm`.
    Storm,
    /// `snowseason`.
    Season,
    /// `snowfallrate`.
    Rate,
}

const fn derived(
    name: &'static str,
    label: &'static str,
    unit: &'static str,
    device_class: &'static str,
    state_class: &'static str,
    precision: u8,
    source: Source,
) -> Field {
    Field {
        name,
        label,
        unit: Some(unit),
        device_class: Some(device_class),
        state_class: Some(state_class),
        precision,
        enabled: true,
        source,
    }
}

const WIND_GUST: Field = derived(
    "wind_gust",
    "Wind gust",
    "mph",
    "wind_speed",
    "measurement",
    1,
    Source::WindGust,
);
const TEMP_HIGH_TODAY: Field = derived(
    "temp_high_today",
    "High temperature today",
    "°F",
    "temperature",
    "measurement",
    1,
    Source::TempHighToday,
);
const TEMP_LOW_TODAY: Field = derived(
    "temp_low_today",
    "Low temperature today",
    "°F",
    "temperature",
    "measurement",
    1,
    Source::TempLowToday,
);
const WIND_GUST_TODAY: Field = derived(
    "wind_gust_today",
    "Peak gust today",
    "mph",
    "wind_speed",
    "measurement",
    1,
    Source::WindGustToday,
);

const SNOW_TOTALS: [Field; 7] = [
    derived(
        "snow_depth_total",
        "Snow depth (reported)",
        "in",
        "distance",
        "measurement",
        1,
        Source::Snow(SnowPart::Depth),
    ),
    derived(
        "snow_today",
        "Snowfall today",
        "in",
        "precipitation",
        "total",
        1,
        Source::Snow(SnowPart::Today),
    ),
    derived(
        "snow_last24",
        "Snowfall, last 24 hours",
        "in",
        "precipitation",
        "total",
        1,
        Source::Snow(SnowPart::Last24),
    ),
    derived(
        "snow_last72",
        "Snowfall, last 72 hours",
        "in",
        "precipitation",
        "total",
        1,
        Source::Snow(SnowPart::Last72),
    ),
    derived(
        "snow_storm",
        "Snowfall this storm",
        "in",
        "precipitation",
        "total",
        1,
        Source::Snow(SnowPart::Storm),
    ),
    derived(
        "snow_season",
        "Snowfall this season",
        "in",
        "precipitation",
        "total",
        1,
        Source::Snow(SnowPart::Season),
    ),
    derived(
        "snowfall_rate",
        "Snowfall rate",
        "in/h",
        "precipitation_intensity",
        "measurement",
        1,
        Source::Snow(SnowPart::Rate),
    ),
];

/// A registry metric as a sensor, or `None` if it is never published.
pub fn measurement(meta: &'static MetricMeta) -> Option<Field> {
    if EXCLUDED.contains(&meta.name) {
        return None;
    }
    let ha::Unit::Number(unit) = ha::unit(meta.unit)? else {
        return None;
    };
    let source = if meta.name == "day_rain" {
        Source::DayRain
    } else {
        Source::Metric(meta.key)
    };
    Some(Field {
        name: meta.name,
        label: meta.label,
        unit,
        device_class: ha::device_class(meta.unit, meta.name),
        state_class: ha::state_class(meta.unit, meta.name),
        precision: ha::precision(meta.unit),
        enabled: meta.name != "snow_distance",
        source,
    })
}

/// Every field a station with these reported metrics advertises, measurements in registry
/// order and then the derived fields.
pub fn advertised(seen: &BTreeSet<&'static str>) -> Vec<Field> {
    let has = |key: &str| seen.contains(key);
    let mut out: Vec<Field> = METRICS
        .iter()
        .filter(|m| has(m.name))
        .filter_map(measurement)
        .collect();
    if has("rain_incremental") && !has("day_rain") {
        out.extend(
            METRICS
                .iter()
                .filter(|m| m.name == "day_rain")
                .filter_map(measurement),
        );
    }
    if has("wind_speed") {
        out.push(WIND_GUST);
    }
    if has("out_temp") {
        out.push(TEMP_HIGH_TODAY);
        out.push(TEMP_LOW_TODAY);
    }
    if has("wind_speed") {
        out.push(WIND_GUST_TODAY);
    }
    if has("snow_depth") {
        out.extend(SNOW_TOTALS);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn seen(keys: &[&'static str]) -> BTreeSet<&'static str> {
        keys.iter().copied().collect()
    }

    fn names(fields: &[Field]) -> Vec<&'static str> {
        fields.iter().map(|f| f.name).collect()
    }

    #[test]
    fn a_davis_style_station() {
        let fields = advertised(&seen(&[
            "out_temp",
            "out_humidity",
            "wind_speed",
            "day_rain",
        ]));
        let names = names(&fields);
        for want in [
            "out_temp",
            "out_humidity",
            "wind_speed",
            "day_rain",
            "wind_gust",
            "temp_high_today",
            "temp_low_today",
            "wind_gust_today",
        ] {
            assert!(names.contains(&want), "{want} missing from {names:?}");
        }
        assert!(!names.iter().any(|n| n.starts_with("snow")));
    }

    #[test]
    fn rain_incremental_alone_still_gives_day_rain() {
        let names = names(&advertised(&seen(&["rain_incremental"])));
        assert_eq!(names, vec!["day_rain"]);
    }

    #[test]
    fn a_snow_gauge_gets_the_totals_and_a_disabled_distance() {
        let fields = advertised(&seen(&["snow_depth", "snow_distance"]));
        let names = names(&fields);
        for want in [
            "snow_depth",
            "snow_distance",
            "snow_depth_total",
            "snow_today",
            "snow_last24",
            "snow_last72",
            "snow_storm",
            "snow_season",
            "snowfall_rate",
        ] {
            assert!(names.contains(&want), "{want} missing from {names:?}");
        }
        let disabled: Vec<_> = fields
            .iter()
            .filter(|f| !f.enabled)
            .map(|f| f.name)
            .collect();
        assert_eq!(disabled, vec!["snow_distance"]);
    }

    #[test]
    fn text_and_internal_metrics_are_never_advertised() {
        let names = names(&advertised(&seen(&["extra_text1", "tz", "date_utc"])));
        assert!(names.is_empty(), "{names:?}");
    }

    #[test]
    fn a_new_measurement_changes_the_advertised_set() {
        let before = names(&advertised(&seen(&["out_temp"])));
        let after = names(&advertised(&seen(&["out_temp", "rain_rate"])));
        assert_ne!(before, after);
    }
}
