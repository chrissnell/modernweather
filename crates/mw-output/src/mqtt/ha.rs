//! The registry's units and keys in Home Assistant's terms.

/// How a registry unit is published.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// A number, with Home Assistant's unit string, or `None` for a plain number.
    Number(Option<&'static str>),
    /// Text or a time. Not published.
    NotNumeric,
}

/// Every registry unit (`metrics/registry.toml`'s `[unit.*]` tables).
///
/// `None` is a unit nobody has mapped yet, and `every_registry_unit_is_mapped` fails on it,
/// so a new unit cannot be published wrongly by default.
pub fn unit(name: &str) -> Option<Unit> {
    Some(match name {
        "degF" => Unit::Number(Some("°F")),
        "mph" => Unit::Number(Some("mph")),
        "in" => Unit::Number(Some("in")),
        "inHg" => Unit::Number(Some("inHg")),
        "in_per_hour" => Unit::Number(Some("in/h")),
        "percent" => Unit::Number(Some("%")),
        "deg" => Unit::Number(Some("°")),
        "W_per_m2" => Unit::Number(Some("W/m²")),
        "J_per_m2" => Unit::Number(Some("J/m²")),
        "mm" => Unit::Number(Some("mm")),
        "mi" => Unit::Number(Some("mi")),
        "ppm" => Unit::Number(Some("ppm")),
        "ug_per_m3" => Unit::Number(Some("µg/m³")),
        "V" => Unit::Number(Some("V")),
        "cbar" => Unit::Number(Some("cbar")),
        "degree_days" => Unit::Number(Some("°F·d")),
        // Conversion targets (and `m`, station altitude): no metric is stored in them today.
        "degC" => Unit::Number(Some("°C")),
        "degree_days_c" => Unit::Number(Some("°C·d")),
        "km/h" => Unit::Number(Some("km/h")),
        "m/s" => Unit::Number(Some("m/s")),
        "kn" => Unit::Number(Some("kn")),
        "hPa" => Unit::Number(Some("hPa")),
        "kPa" => Unit::Number(Some("kPa")),
        "mmHg" => Unit::Number(Some("mmHg")),
        "cm" => Unit::Number(Some("cm")),
        "mm_per_hour" => Unit::Number(Some("mm/h")),
        "cm_per_hour" => Unit::Number(Some("cm/h")),
        "km" => Unit::Number(Some("km")),
        "m" => Unit::Number(Some("m")),
        "ft" => Unit::Number(Some("ft")),
        "aqi" | "count" | "code" | "index" | "unitless" | "state" => Unit::Number(None),
        "text" | "timestamp" | "ms_epoch" => Unit::NotNumeric,
        _ => return None,
    })
}

/// Home Assistant's `device_class`. With one set, Home Assistant converts to the owner's
/// preferred units, which is why millimetres and inches of snow show the same way.
pub fn device_class(unit: &str, key: &str) -> Option<&'static str> {
    match unit {
        "degF" => Some("temperature"),
        "percent" if key.starts_with("soil_hum") => Some("moisture"),
        "percent" if key.contains("hum") => Some("humidity"),
        "inHg" => Some("atmospheric_pressure"),
        "mph" => Some("wind_speed"),
        "in" if key.ends_with("_rain") => Some("precipitation"),
        "in_per_hour" => Some("precipitation_intensity"),
        "W_per_m2" => Some("irradiance"),
        "mm" | "mi" => Some("distance"),
        "V" => Some("voltage"),
        "ppm" if key.starts_with("co2") => Some("carbon_dioxide"),
        "ug_per_m3" if key.starts_with("pm25") => Some("pm25"),
        "ug_per_m3" if key.starts_with("pm10") => Some("pm10"),
        "aqi" => Some("aqi"),
        _ => None,
    }
}

/// Home Assistant's `state_class`: `total` for what accumulates through a day, a storm or a
/// year, `measurement` for the rest, and none for codes, which are not statistics.
pub fn state_class(unit: &str, key: &str) -> Option<&'static str> {
    match unit {
        "state" | "code" => None,
        "in" if key.ends_with("_rain") || key.ends_with("_et") => Some("total"),
        _ => Some("measurement"),
    }
}

/// `suggested_display_precision`. The registry has no precision of its own (plan,
/// departure 7).
pub fn precision(unit: &str) -> u8 {
    match unit {
        "percent" | "deg" | "aqi" | "ppm" | "count" | "state" | "code" | "index" | "mm"
        | "J_per_m2" => 0,
        "in" | "inHg" | "in_per_hour" | "V" => 2,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mw_types::{METRICS, UNITS};

    #[test]
    fn every_registry_unit_is_mapped() {
        let missing: Vec<&str> = UNITS
            .iter()
            .map(|u| u.name)
            .filter(|name| unit(name).is_none())
            .collect();
        assert!(
            missing.is_empty(),
            "registry units with no Home Assistant mapping: {missing:?}"
        );
    }

    #[test]
    fn every_metric_unit_is_a_registry_unit() {
        for m in METRICS.iter() {
            assert!(
                unit(m.unit).is_some(),
                "{} has unit {} with no mapping",
                m.name,
                m.unit
            );
        }
    }

    #[test]
    fn text_and_times_are_not_numbers() {
        assert_eq!(unit("text"), Some(Unit::NotNumeric));
        assert_eq!(unit("timestamp"), Some(Unit::NotNumeric));
        assert_eq!(unit("ms_epoch"), Some(Unit::NotNumeric));
    }

    #[test]
    fn device_classes_follow_unit_and_key() {
        assert_eq!(device_class("degF", "out_temp"), Some("temperature"));
        assert_eq!(device_class("percent", "out_humidity"), Some("humidity"));
        assert_eq!(device_class("percent", "soil_hum3"), Some("moisture"));
        assert_eq!(
            device_class("inHg", "barometer"),
            Some("atmospheric_pressure")
        );
        assert_eq!(device_class("in", "day_rain"), Some("precipitation"));
        assert_eq!(device_class("in", "day_et"), None);
        assert_eq!(
            device_class("in_per_hour", "rain_rate"),
            Some("precipitation_intensity")
        );
        assert_eq!(device_class("mm", "snow_depth"), Some("distance"));
        assert_eq!(device_class("ppm", "co2"), Some("carbon_dioxide"));
        assert_eq!(device_class("ug_per_m3", "pm25_in"), Some("pm25"));
        assert_eq!(device_class("ug_per_m3", "pm10_in_aqin"), Some("pm10"));
        assert_eq!(device_class("deg", "wind_dir"), None);
    }

    #[test]
    fn totals_and_codes() {
        assert_eq!(state_class("in", "day_rain"), Some("total"));
        assert_eq!(state_class("in", "year_et"), Some("total"));
        assert_eq!(state_class("degF", "out_temp"), Some("measurement"));
        assert_eq!(state_class("state", "batt_out"), None);
        assert_eq!(state_class("code", "forecast_icon"), None);
    }

    #[test]
    fn precision_by_unit() {
        assert_eq!(precision("percent"), 0);
        assert_eq!(precision("inHg"), 2);
        assert_eq!(precision("degF"), 1);
    }
}
