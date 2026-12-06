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
    let node = topics.object_id(device.id);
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

    /// Every metric `mw_codec::davis::fill` can set. The alarm, battery and forecast bytes
    /// have no "absent" value, so a real console always reports them.
    const DAVIS: &[&str] = &[
        "barometer",
        "in_temp",
        "in_humidity",
        "out_temp",
        "out_humidity",
        "wind_speed",
        "wind_speed10",
        "wind_dir",
        "extra_temp1",
        "extra_temp2",
        "extra_temp3",
        "extra_temp4",
        "extra_temp5",
        "extra_temp6",
        "extra_temp7",
        "soil_temp1",
        "soil_temp2",
        "soil_temp3",
        "soil_temp4",
        "leaf_temp1",
        "leaf_temp2",
        "leaf_temp3",
        "leaf_temp4",
        "extra_humidity1",
        "extra_humidity2",
        "extra_humidity3",
        "extra_humidity4",
        "extra_humidity5",
        "extra_humidity6",
        "extra_humidity7",
        "rain_rate",
        "uv",
        "solar_watts",
        "storm_rain",
        "day_rain",
        "month_rain",
        "year_rain",
        "day_et",
        "month_et",
        "year_et",
        "soil_moisture1",
        "soil_moisture2",
        "soil_moisture3",
        "soil_moisture4",
        "leaf_wetness1",
        "leaf_wetness2",
        "leaf_wetness3",
        "leaf_wetness4",
        "inside_alarm",
        "rain_alarm",
        "outside_alarm1",
        "outside_alarm2",
        "extra_alarm1",
        "extra_alarm2",
        "extra_alarm3",
        "extra_alarm4",
        "extra_alarm5",
        "extra_alarm6",
        "extra_alarm7",
        "extra_alarm8",
        "soil_leaf_alarm1",
        "soil_leaf_alarm2",
        "soil_leaf_alarm3",
        "soil_leaf_alarm4",
        "tx_battery_status",
        "station_battery_voltage",
        "forecast_icon",
        "forecast_rule",
    ];

    #[test]
    fn a_full_davis_station_is_over_rumqttcs_default_limit_but_fits_ours() {
        let seen: BTreeSet<&'static str> = DAVIS.iter().copied().collect();
        let fields = advertised(&seen);
        for name in DAVIS {
            assert!(
                fields.iter().any(|f| f.name == *name),
                "{name} is not advertised; is it still a registry metric?"
            );
        }
        let device = Device {
            id: 12_345,
            name: "A station with a fairly long name, as owners like to give",
            model: "davis",
            page: Some("https://weather.example.org/"),
            version: "1.2.3",
        };
        let t = topics();
        let payload = message(&t, &device, &fields).to_string();
        // Fixed header (5 bytes at most), topic length (2), topic, packet id (2), payload.
        let packet = 5 + 2 + t.discovery(device.id).len() + 2 + payload.len();
        assert!(
            packet > 10 * 1024,
            "{packet} bytes: no longer proves rumqttc's 10 KiB default is too small"
        );
        assert!(packet < crate::mqtt::client::MAX_PACKET, "{packet} bytes");
    }

    #[test]
    fn another_topic_prefix_gives_other_ids() {
        let seen: BTreeSet<&'static str> = ["out_temp"].into_iter().collect();
        let device = Device {
            id: 3,
            name: "Barn",
            model: "davis",
            page: None,
            version: "1.2.3",
        };
        let barn = Topics {
            prefix: "barn/weather".into(),
            discovery: "homeassistant".into(),
        };
        let got = message(&barn, &device, &advertised(&seen));
        assert_eq!(got["device"]["identifiers"], json!(["barn_weather_3"]));
        assert_eq!(
            got["components"]["barn_weather_3_out_temp"]["unique_id"],
            json!("barn_weather_3_out_temp")
        );
        let house = message(&topics(), &device, &advertised(&seen));
        assert_ne!(got["device"]["identifiers"], house["device"]["identifiers"]);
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
