//! The MQTT output's resource: what the page sends and gets back, and the probe the binary
//! implements for Test and Find Home Assistant (this crate may not reach a broker itself).

use mw_component::BoxFuture;

use crate::error::FieldError;
use crate::view::Credential;

fn yes() -> bool {
    true
}

/// What the MQTT page saves, and what Test connects with.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct MqttInput {
    /// The switch.
    #[serde(default)]
    pub enabled: bool,
    /// Broker address.
    #[serde(default)]
    pub host: String,
    /// Broker port. Omit for 1883, or 8883 with `tls`.
    #[serde(default)]
    pub port: Option<i64>,
    /// Use a secure connection.
    #[serde(default)]
    pub tls: bool,
    /// Username.
    #[serde(default)]
    pub username: Option<String>,
    /// A new password. Omit to keep the stored one.
    #[serde(default)]
    pub password: Option<String>,
    /// Seconds between sends. Omit for 30.
    #[serde(default)]
    pub interval_seconds: Option<i64>,
    /// Seconds of silence before a station shows as unavailable. Omit for 300.
    #[serde(default)]
    pub stale_after_seconds: Option<i64>,
    /// Send every station.
    #[serde(default = "yes")]
    pub all_stations: bool,
    /// The chosen stations when `all_stations` is false, by key.
    #[serde(default)]
    pub stations: Vec<String>,
    /// ModernWeather's topic prefix. Omit for `modernweather`.
    #[serde(default)]
    pub topic_prefix: Option<String>,
    /// Home Assistant's discovery prefix. Omit for `homeassistant`.
    #[serde(default)]
    pub discovery_prefix: Option<String>,
}

impl Default for MqttInput {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: None,
            tls: false,
            username: None,
            password: None,
            interval_seconds: None,
            stale_after_seconds: None,
            all_stations: true,
            stations: Vec::new(),
            topic_prefix: None,
            discovery_prefix: None,
        }
    }
}

/// The MQTT output as stored. The password is never returned.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct MqttView {
    /// The switch.
    pub enabled: bool,
    /// Broker address.
    pub host: String,
    /// Broker port, if not the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<i64>,
    /// Secure connection.
    pub tls: bool,
    /// Username.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Whether a password is stored.
    pub password: Credential,
    /// Seconds between sends, if not the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval_seconds: Option<i64>,
    /// Seconds before unavailable, if not the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale_after_seconds: Option<i64>,
    /// Send every station.
    pub all_stations: bool,
    /// The chosen stations.
    pub stations: Vec<String>,
    /// Topic prefix, if not the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topic_prefix: Option<String>,
    /// Discovery prefix, if not the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovery_prefix: Option<String>,
}

/// What Test found.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct MqttTestResult {
    /// Connected.
    pub ok: bool,
    /// One sentence, shown as is.
    pub sentence: String,
}

/// What Find Home Assistant found.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct FoundHomeAssistant {
    /// Its address, or null when nothing answered.
    pub host: Option<String>,
}

/// The page's traffic light.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct MqttStatusView {
    /// `off`, `green`, `amber` or `red`.
    pub light: String,
    /// One sentence, shown as is.
    pub sentence: String,
    /// When the last state message went out.
    pub last_sent: Option<chrono::DateTime<chrono::Utc>>,
}

/// Reaching the broker and the network, which this crate may not do itself. The binary
/// implements it (`crates/modernweather/src/mqtt_probe.rs`).
pub trait MqttProbe: Send + Sync + 'static {
    /// Connect with `input` (the stored password when `input.password` is empty) and report.
    fn test<'a>(&'a self, input: &'a MqttInput) -> BoxFuture<'a, MqttTestResult>;
    /// Browse the local network for Home Assistant for a few seconds.
    fn find_home_assistant(&self) -> BoxFuture<'_, FoundHomeAssistant>;
    /// The publisher's traffic light.
    fn status(&self) -> MqttStatusView;
}

fn bad_prefix(prefix: &Option<String>) -> bool {
    prefix
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .is_some_and(|p| {
            p.starts_with('/')
                || p.ends_with('/')
                || p.contains("//")
                || !p
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/'))
        })
}

impl MqttInput {
    /// Field problems, in the owner's words. Never a connection check: an unreachable
    /// broker must not stop a save.
    pub fn problems(&self) -> Vec<FieldError> {
        let mut out = Vec::new();
        if self.host.trim().is_empty() {
            out.push(FieldError::new(
                "host",
                "Enter the address of your MQTT broker, for example homeassistant.local.",
            ));
        }
        if self.port.is_some_and(|p| !(1..=65_535).contains(&p)) {
            out.push(FieldError::new("port", "Enter a port between 1 and 65535."));
        }
        if self.interval_seconds.is_some_and(|s| s < 5) {
            out.push(FieldError::new(
                "interval_seconds",
                "The shortest interval is 5 seconds.",
            ));
        }
        if self.stale_after_seconds.is_some_and(|s| s < 1) {
            out.push(FieldError::new(
                "stale_after_seconds",
                "Enter a number of seconds above zero.",
            ));
        }
        if bad_prefix(&self.topic_prefix) {
            out.push(FieldError::new(
                "topic_prefix",
                "Use letters, numbers, - and _, with / between parts.",
            ));
        }
        if bad_prefix(&self.discovery_prefix) {
            out.push(FieldError::new(
                "discovery_prefix",
                "Use letters, numbers, - and _, with / between parts.",
            ));
        }
        if !self.all_stations && self.stations.is_empty() {
            out.push(FieldError::new(
                "stations",
                "Choose at least one station, or send all of them.",
            ));
        }
        if self.password.as_deref().is_some_and(|p| !p.is_empty())
            && self.username.as_deref().is_none_or(|u| u.trim().is_empty())
        {
            out.push(FieldError::new(
                "username",
                "Enter the username that goes with this password.",
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> MqttInput {
        MqttInput {
            enabled: true,
            host: "homeassistant.local".into(),
            ..MqttInput::default()
        }
    }

    fn fields(input: &MqttInput) -> Vec<String> {
        input.problems().into_iter().map(|e| e.field).collect()
    }

    #[test]
    fn a_host_is_enough() {
        assert!(good().problems().is_empty());
    }

    #[test]
    fn each_problem_names_its_field() {
        assert_eq!(
            fields(&MqttInput {
                host: " ".into(),
                ..good()
            }),
            vec!["host"]
        );
        assert_eq!(
            fields(&MqttInput {
                port: Some(70000),
                ..good()
            }),
            vec!["port"]
        );
        assert_eq!(
            fields(&MqttInput {
                interval_seconds: Some(2),
                ..good()
            }),
            vec!["interval_seconds"]
        );
        assert_eq!(
            fields(&MqttInput {
                stale_after_seconds: Some(0),
                ..good()
            }),
            vec!["stale_after_seconds"]
        );
        assert_eq!(
            fields(&MqttInput {
                topic_prefix: Some("a/#".into()),
                ..good()
            }),
            vec!["topic_prefix"]
        );
        assert_eq!(
            fields(&MqttInput {
                discovery_prefix: Some("/ha".into()),
                ..good()
            }),
            vec!["discovery_prefix"]
        );
        assert_eq!(
            fields(&MqttInput {
                all_stations: false,
                ..good()
            }),
            vec!["stations"]
        );
        assert_eq!(
            fields(&MqttInput {
                password: Some("x".into()),
                username: None,
                ..good()
            }),
            vec!["username"]
        );
    }
}
