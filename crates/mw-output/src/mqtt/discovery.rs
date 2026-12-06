//! The device discovery message: one per station, Home Assistant's device-based format.

use serde_json::{json, Map, Value};

use super::fields::Field;
use super::settings::Topics;

const SUPPORT_URL: &str = "https://github.com/chrissnell/modernweather";

/// What Home Assistant shows about the station itself.
#[derive(Debug, Clone, Copy)]
pub struct Device<'a> {
    /// `config.stations.id`.
    pub id: i64,
    /// The station's name.
    pub name: &'a str,
    /// The station type, e.g. `davis`.
    pub model: &'a str,
    /// The station's public web page, if a website shows it.
    pub page: Option<&'a str>,
    /// ModernWeather's version.
    pub version: &'a str,
}

/// The discovery message for one station.
pub fn message(topics: &Topics, device: &Device<'_>, fields: &[Field]) -> Value {
    let node = format!("modernweather_{}", device.id);
    let mut components = Map::new();
    for field in fields {
        let id = format!("{node}_{}", field.name);
        let mut c = json!({
            "platform": "sensor",
            "unique_id": id,
            "name": field.label,
            "suggested_display_precision": field.precision,
            "value_template": format!("{{{{ value_json.{} }}}}", field.name),
        });
        if let Some(unit) = field.unit {
            c["unit_of_measurement"] = json!(unit);
        }
        if let Some(class) = field.device_class {
            c["device_class"] = json!(class);
        }
        if let Some(class) = field.state_class {
            c["state_class"] = json!(class);
        }
        if !field.enabled {
            c["enabled_by_default"] = json!(false);
        }
        components.insert(id, c);
    }
    let mut dev = json!({
        "identifiers": [node],
        "name": device.name,
        "manufacturer": "ModernWeather",
        "model": device.model,
        "sw_version": device.version,
    });
    if let Some(page) = device.page {
        dev["configuration_url"] = json!(page);
    }
    json!({
        "device": dev,
        "origin": {
            "name": "ModernWeather",
            "sw_version": device.version,
            "support_url": SUPPORT_URL,
        },
        "state_topic": topics.state(device.id),
        "availability": [
            { "topic": topics.status() },
            { "topic": topics.availability(device.id) },
        ],
        "availability_mode": "all",
        "qos": 1,
        "components": components,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    use crate::mqtt::fields::advertised;

    fn topics() -> Topics {
        Topics {
            prefix: "modernweather".into(),
            discovery: "homeassistant".into(),
        }
    }

    fn golden(text: &str) -> Value {
        serde_json::from_str(text).expect("the fixture is JSON")
    }

    #[test]
    fn a_davis_style_station() {
        let seen: BTreeSet<&'static str> = [
            "out_temp",
            "out_humidity",
            "barometer",
            "wind_speed",
            "wind_dir",
            "rain_rate",
            "day_rain",
        ]
        .into_iter()
        .collect();
        let device = Device {
            id: 3,
            name: "Backyard",
            model: "davis",
            page: None,
            version: "1.2.3",
        };
        let got = message(&topics(), &device, &advertised(&seen));
        assert_eq!(got, golden(include_str!("fixtures/discovery-davis.json")));
    }

    #[test]
    fn a_snow_gauge() {
        let seen: BTreeSet<&'static str> = ["snow_depth", "snow_distance"].into_iter().collect();
        let device = Device {
            id: 7,
            name: "Summit snow stake",
            model: "snowgauge",
            page: Some("https://snow.example.org/"),
            version: "1.2.3",
        };
        let got = message(&topics(), &device, &advertised(&seen));
        assert_eq!(
            got,
            golden(include_str!("fixtures/discovery-snowgauge.json"))
        );
    }
}
