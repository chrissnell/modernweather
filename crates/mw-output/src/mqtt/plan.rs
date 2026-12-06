//! Declares the MQTT components from the configuration.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use mw_component::{
    Builder, Capability, ComponentId, ComponentIdError, ComponentSpec, ConfigDigest, Need,
    ReadingFilter, ReadingPolicy, SnowCache, Store, Trigger, WindowedView, Zone,
};
use mw_types::StationKey;
use secrecy::ExposeSecret;
use tracing::warn;

use super::fold::Fold;
use super::publisher::{MqttStation, Publisher, PublisherParts};
use super::retire::Retire;
use super::settings::MqttSettings;
use super::Shared;

/// The fold component's id.
pub const FOLD_ID: &str = "mqtt:fold";
/// The publisher's id.
pub const PUBLISH_ID: &str = "mqtt:publish";
/// The cleanup component's id.
pub const RETIRE_ID: &str = "mqtt:retire";

/// The status sentence when the output is on but this server has no readings to send.
pub const NO_READINGS: &str = "On, but not sending: this server has no station readings to send.";

const FOLD_DEADLINE: Duration = Duration::from_secs(5);
const RETIRE_DEADLINE: Duration = Duration::from_secs(30);

/// The `mqtt_output` row.
#[derive(Debug, Clone)]
pub struct MqttOutput {
    /// The page's switch.
    pub enabled: bool,
    /// The settings, defaults applied.
    pub settings: MqttSettings,
}

/// What the planner needs from the configuration. The binary implements it (§1.3 rule 1).
pub trait MqttConfig {
    /// The `mqtt_output` row, or `None` if the output was never set up.
    fn mqtt_output(&self) -> Option<MqttOutput>;
    /// The stations to send: every station, or the chosen ones.
    fn mqtt_stations(&self) -> Vec<MqttStation>;
    /// The state shared by `mqtt:fold` and `mqtt:publish`, kept across re-plans.
    fn mqtt_shared(&self) -> Option<&Arc<Shared>>;
    /// The window rollup, if this node has one.
    fn mqtt_windows(&self) -> Option<&Arc<dyn WindowedView>>;
    /// Whether this node has a reading pipeline to subscribe to.
    fn has_reading_stream(&self) -> bool;
    /// ModernWeather's version, for the device's `sw_version`.
    fn software_version(&self) -> &'static str;
}

/// Why the MQTT components could not be planned.
#[derive(Debug, thiserror::Error)]
pub enum MqttPlanError {
    /// A component id did not parse; a bug in this file.
    #[error(transparent)]
    Id(#[from] ComponentIdError),
    /// The binary did not attach [`Shared`].
    #[error(
        "the MQTT output has no shared state to publish from (a wiring mistake in the binary)"
    )]
    NoSharedState,
}

/// Declare the MQTT components.
pub fn register<C: MqttConfig + ?Sized>(
    cfg: &C,
    out: &mut Vec<ComponentSpec>,
) -> Result<(), MqttPlanError> {
    let idle = |reason: Option<&str>| {
        if let Some(shared) = cfg.mqtt_shared() {
            shared.status_mut().idle(reason);
        }
    };
    let Some(output) = cfg.mqtt_output() else {
        idle(None);
        return Ok(());
    };
    if !output.enabled {
        idle(None);
        out.push(retire_spec(output.settings)?);
        return Ok(());
    }
    let shared = cfg
        .mqtt_shared()
        .cloned()
        .ok_or(MqttPlanError::NoSharedState)?;
    if !cfg.has_reading_stream() {
        warn!(
            "the MQTT output is on, but this node has no reading pipeline, so there is \
             nothing to send to Home Assistant"
        );
        shared.status_mut().idle(Some(NO_READINGS));
        return Ok(());
    }
    let stations = cfg.mqtt_stations();
    out.push(fold_spec(&stations, &shared)?);
    out.push(publish_spec(
        output.settings,
        stations,
        shared,
        cfg.mqtt_windows().cloned(),
        cfg.software_version(),
    )?);
    Ok(())
}

/// Everything that should restart the publisher when it changes, password included.
fn settings_digest(s: &MqttSettings) -> impl std::hash::Hash {
    (
        s.host.clone(),
        s.port,
        s.tls,
        s.username.clone(),
        s.password.as_ref().map(|p| p.expose_secret().to_string()),
        s.interval.as_secs(),
        s.stale_after.as_secs(),
        s.topics.clone(),
    )
}

/// Key, id, name, model, zone and page: what restarts the components when it changes.
type StationDigest = (
    String,
    i64,
    String,
    String,
    Option<&'static str>,
    Option<String>,
);

fn stations_digest(stations: &[MqttStation]) -> Vec<StationDigest> {
    stations
        .iter()
        .map(|s| {
            (
                s.key.to_string(),
                s.id,
                s.name.clone(),
                s.model.clone(),
                s.zone.map(Zone::name),
                s.page.clone(),
            )
        })
        .collect()
}

fn fold_spec(
    stations: &[MqttStation],
    shared: &Arc<Shared>,
) -> Result<ComponentSpec, MqttPlanError> {
    let id = ComponentId::new(FOLD_ID)?;
    let zones: BTreeMap<StationKey, Option<Zone>> =
        stations.iter().map(|s| (s.key.clone(), s.zone)).collect();
    let digest = ConfigDigest::of(&stations_digest(stations));
    let shared = Arc::clone(shared);
    Ok(ComponentSpec::new(
        id,
        Trigger::OnReading {
            filter: ReadingFilter::All,
            policy: ReadingPolicy::Lossy,
            deadline: FOLD_DEADLINE,
        },
        Builder::on_reading(move |_cx| {
            let fold = Fold::new(Arc::clone(&shared), zones.clone());
            async move { Ok(fold) }
        }),
    )
    .config_digest(digest))
}

fn publish_spec(
    settings: MqttSettings,
    stations: Vec<MqttStation>,
    shared: Arc<Shared>,
    windows: Option<Arc<dyn WindowedView>>,
    version: &'static str,
) -> Result<ComponentSpec, MqttPlanError> {
    let id = ComponentId::new(PUBLISH_ID)?;
    let digest = ConfigDigest::of(&(
        settings_digest(&settings),
        stations_digest(&stations),
        version,
    ));
    let spec_id = id.clone();
    Ok(ComponentSpec::new(
        spec_id,
        Trigger::Service,
        Builder::serve(move |cx| {
            let parts = PublisherParts {
                id: id.clone(),
                settings: settings.clone(),
                stations: stations.clone(),
                shared: Arc::clone(&shared),
                windows: windows.clone(),
                version,
            };
            async move {
                let store = cx.deferred::<Arc<dyn Store>>()?;
                let snow = cx.deferred::<Arc<dyn SnowCache>>()?;
                Ok(Publisher::new(parts).with_stores(store, snow))
            }
        }),
    )
    .requires([
        Need::soft(Capability::ReadingStore),
        Need::soft(Capability::SnowCache),
    ])
    .config_digest(digest))
}

fn retire_spec(settings: MqttSettings) -> Result<ComponentSpec, MqttPlanError> {
    let id = ComponentId::new(RETIRE_ID)?;
    let digest = ConfigDigest::of(&settings_digest(&settings));
    let body_id = id.clone();
    Ok(ComponentSpec::new(
        id,
        Trigger::OnStartup {
            deadline: RETIRE_DEADLINE,
        },
        Builder::tick(move |_cx| {
            let retire = Retire::new(body_id.clone(), settings.clone());
            async move { Ok(retire) }
        }),
    )
    .config_digest(digest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mqtt::RawSettings;

    struct Fake {
        output: Option<MqttOutput>,
        shared: Option<Arc<Shared>>,
        stream: bool,
    }

    impl MqttConfig for Fake {
        fn mqtt_output(&self) -> Option<MqttOutput> {
            self.output.clone()
        }
        fn mqtt_stations(&self) -> Vec<MqttStation> {
            vec![MqttStation {
                key: StationKey::new("backyard"),
                id: 3,
                name: "Backyard".into(),
                model: "davis".into(),
                zone: None,
                page: None,
            }]
        }
        fn mqtt_shared(&self) -> Option<&Arc<Shared>> {
            self.shared.as_ref()
        }
        fn mqtt_windows(&self) -> Option<&Arc<dyn WindowedView>> {
            None
        }
        fn has_reading_stream(&self) -> bool {
            self.stream
        }
        fn software_version(&self) -> &'static str {
            "test"
        }
    }

    fn output(enabled: bool) -> Option<MqttOutput> {
        Some(MqttOutput {
            enabled,
            settings: MqttSettings::from_raw(RawSettings {
                host: "ha.local".into(),
                ..RawSettings::default()
            }),
        })
    }

    fn ids(cfg: &Fake) -> Vec<String> {
        let mut out = Vec::new();
        register(cfg, &mut out).expect("plans");
        out.iter().map(|s| s.id.to_string()).collect()
    }

    #[test]
    fn nothing_without_a_row() {
        assert!(ids(&Fake {
            output: None,
            shared: Some(Shared::new()),
            stream: true
        })
        .is_empty());
    }

    #[test]
    fn on_plans_fold_and_publish() {
        let cfg = Fake {
            output: output(true),
            shared: Some(Shared::new()),
            stream: true,
        };
        assert_eq!(ids(&cfg), vec![FOLD_ID.to_string(), PUBLISH_ID.to_string()]);
        let mut out = Vec::new();
        register(&cfg, &mut out).expect("plans");
        assert!(matches!(
            out[0].trigger,
            Trigger::OnReading {
                filter: ReadingFilter::All,
                policy: ReadingPolicy::Lossy,
                ..
            }
        ));
        assert!(matches!(out[1].trigger, Trigger::Service));
    }

    #[test]
    fn off_plans_the_cleanup() {
        let cfg = Fake {
            output: output(false),
            shared: Some(Shared::new()),
            stream: true,
        };
        assert_eq!(ids(&cfg), vec![RETIRE_ID.to_string()]);
    }

    #[test]
    fn no_reading_pipeline_plans_nothing_and_says_why() {
        let shared = Shared::new();
        let cfg = Fake {
            output: output(true),
            shared: Some(Arc::clone(&shared)),
            stream: false,
        };
        assert!(ids(&cfg).is_empty());
        let now = chrono::Utc::now();
        let v = shared.status(now);
        assert_eq!(v.light, crate::mqtt::Light::Off);
        assert_eq!(v.sentence, NO_READINGS);

        let off = Fake {
            output: output(false),
            ..cfg
        };
        ids(&off);
        assert_eq!(shared.status(now).sentence, "Off.");
    }

    #[test]
    fn a_changed_password_changes_the_publishers_digest() {
        let digest = |password: &str| {
            let mut o = output(true).expect("some");
            o.settings.username = Some("mw".into());
            o.settings.password = Some(secrecy::SecretString::from(password.to_string()));
            let cfg = Fake {
                output: Some(o),
                shared: Some(Shared::new()),
                stream: true,
            };
            let mut out = Vec::new();
            register(&cfg, &mut out).expect("plans");
            out[1].config_digest
        };
        assert_ne!(digest("a"), digest("b"));
    }
}
