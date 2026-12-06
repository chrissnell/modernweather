//! The output's settings, with the spec's defaults applied, and its topic names.

use std::time::Duration;

use secrecy::SecretString;

/// Port without TLS.
pub const DEFAULT_PORT: u16 = 1883;
/// Port with TLS.
pub const DEFAULT_TLS_PORT: u16 = 8883;
/// How often the state is sent.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(30);
/// The shortest interval allowed.
pub const MIN_INTERVAL: Duration = Duration::from_secs(5);
/// Silence before a station is marked offline.
pub const DEFAULT_STALE_AFTER: Duration = Duration::from_secs(300);
/// ModernWeather's own topics.
pub const DEFAULT_TOPIC_PREFIX: &str = "modernweather";
/// Home Assistant's discovery prefix.
pub const DEFAULT_DISCOVERY_PREFIX: &str = "homeassistant";

/// The stored settings as they come out of the configuration, before defaults.
#[derive(Debug, Clone, Default)]
pub struct RawSettings {
    /// `mqtt_output.host`.
    pub host: String,
    /// `mqtt_output.port`.
    pub port: Option<i64>,
    /// `mqtt_output.tls`.
    pub tls: bool,
    /// `mqtt_output.username`.
    pub username: Option<String>,
    /// `mqtt_output.password`.
    pub password: Option<SecretString>,
    /// `mqtt_output.interval_seconds`.
    pub interval_seconds: Option<i64>,
    /// `mqtt_output.stale_after_seconds`.
    pub stale_after_seconds: Option<i64>,
    /// `mqtt_output.topic_prefix`.
    pub topic_prefix: Option<String>,
    /// `mqtt_output.discovery_prefix`.
    pub discovery_prefix: Option<String>,
}

/// Topic names.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Topics {
    /// ModernWeather's prefix.
    pub prefix: String,
    /// Home Assistant's discovery prefix.
    pub discovery: String,
}

impl Topics {
    /// One station's state message.
    pub fn state(&self, station: i64) -> String {
        format!("{}/{station}/state", self.prefix)
    }

    /// One station's `online` / `offline`.
    pub fn availability(&self, station: i64) -> String {
        format!("{}/{station}/availability", self.prefix)
    }

    /// ModernWeather's own `online` / `offline`, and the last will.
    pub fn status(&self) -> String {
        format!("{}/status", self.prefix)
    }

    /// One station's discovery message.
    pub fn discovery(&self, station: i64) -> String {
        format!("{}/device/modernweather_{station}/config", self.discovery)
    }

    /// Every device's discovery message, to find ones to remove.
    pub fn discovery_wildcard(&self) -> String {
        format!("{}/device/+/config", self.discovery)
    }

    /// Home Assistant's own `online` / `offline`.
    pub fn home_assistant_status(&self) -> String {
        format!("{}/status", self.discovery)
    }

    /// The station id in one of ModernWeather's discovery topics.
    pub fn station_of_discovery(&self, topic: &str) -> Option<i64> {
        topic
            .strip_prefix(self.discovery.as_str())?
            .strip_prefix("/device/modernweather_")?
            .strip_suffix("/config")?
            .parse()
            .ok()
    }
}

/// The output's settings, defaults applied.
#[derive(Debug, Clone)]
pub struct MqttSettings {
    /// Broker host.
    pub host: String,
    /// Broker port.
    pub port: u16,
    /// Whether to use TLS.
    pub tls: bool,
    /// Username, if the broker wants one.
    pub username: Option<String>,
    /// Password. Only kept with a username.
    pub password: Option<SecretString>,
    /// How often the state is sent.
    pub interval: Duration,
    /// Silence before a station is marked offline.
    pub stale_after: Duration,
    /// Topic names.
    pub topics: Topics,
}

fn seconds(value: Option<i64>) -> Option<Duration> {
    value
        .and_then(|s| u64::try_from(s).ok())
        .filter(|s| *s > 0)
        .map(Duration::from_secs)
}

fn or_default(value: Option<String>, default: &str) -> String {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

impl MqttSettings {
    /// Apply the defaults.
    pub fn from_raw(raw: RawSettings) -> Self {
        let port = raw
            .port
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p > 0)
            .unwrap_or(if raw.tls {
                DEFAULT_TLS_PORT
            } else {
                DEFAULT_PORT
            });
        let username = raw.username.filter(|u| !u.trim().is_empty());
        let password = if username.is_some() {
            raw.password
        } else {
            None
        };
        Self {
            host: raw.host.trim().to_string(),
            port,
            tls: raw.tls,
            username,
            password,
            interval: seconds(raw.interval_seconds)
                .unwrap_or(DEFAULT_INTERVAL)
                .max(MIN_INTERVAL),
            stale_after: seconds(raw.stale_after_seconds).unwrap_or(DEFAULT_STALE_AFTER),
            topics: Topics {
                prefix: or_default(raw.topic_prefix, DEFAULT_TOPIC_PREFIX),
                discovery: or_default(raw.discovery_prefix, DEFAULT_DISCOVERY_PREFIX),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(host: &str) -> RawSettings {
        RawSettings {
            host: host.to_string(),
            ..RawSettings::default()
        }
    }

    #[test]
    fn defaults() {
        let s = MqttSettings::from_raw(raw(" homeassistant.local "));
        assert_eq!(s.host, "homeassistant.local");
        assert_eq!(s.port, 1883);
        assert_eq!(s.interval, Duration::from_secs(30));
        assert_eq!(s.stale_after, Duration::from_secs(300));
        assert_eq!(s.topics.prefix, "modernweather");
        assert_eq!(s.topics.discovery, "homeassistant");
    }

    #[test]
    fn tls_defaults_to_8883_and_the_interval_has_a_floor() {
        let s = MqttSettings::from_raw(RawSettings {
            tls: true,
            interval_seconds: Some(1),
            ..raw("broker")
        });
        assert_eq!(s.port, 8883);
        assert_eq!(s.interval, Duration::from_secs(5));
    }

    #[test]
    fn a_password_without_a_username_is_dropped() {
        let s = MqttSettings::from_raw(RawSettings {
            username: Some("  ".into()),
            password: Some(SecretString::from("x".to_string())),
            ..raw("broker")
        });
        assert!(s.username.is_none());
        assert!(s.password.is_none());
    }

    #[test]
    fn topics() {
        let t = Topics {
            prefix: "modernweather".into(),
            discovery: "homeassistant".into(),
        };
        assert_eq!(t.state(3), "modernweather/3/state");
        assert_eq!(t.availability(3), "modernweather/3/availability");
        assert_eq!(t.status(), "modernweather/status");
        assert_eq!(
            t.discovery(3),
            "homeassistant/device/modernweather_3/config"
        );
        assert_eq!(t.discovery_wildcard(), "homeassistant/device/+/config");
        assert_eq!(t.home_assistant_status(), "homeassistant/status");
        assert_eq!(
            t.station_of_discovery("homeassistant/device/modernweather_12/config"),
            Some(12)
        );
        assert_eq!(
            t.station_of_discovery("homeassistant/device/other_12/config"),
            None
        );
        assert_eq!(
            t.station_of_discovery("homeassistant/device/modernweather_x/config"),
            None
        );
    }
}
