//! `mqtt:retire`: while the output is off, remove ModernWeather's devices from Home
//! Assistant. Runs once per plan.

use std::collections::BTreeSet;
use std::time::Duration;

use mw_component::{BoxFuture, ComponentError, ComponentId, Cx, Tick};
use rumqttc::{AsyncClient, Event, Outgoing, Packet, QoS};
use tokio::time::Instant;
use tracing::info;

use super::client::{self, Trouble};
use super::settings::MqttSettings;
use crate::metrics as m;

/// How long to collect retained discovery messages after subscribing.
const SWEEP: Duration = Duration::from_secs(3);
const GOODBYE: Duration = Duration::from_secs(2);

/// The `mqtt:retire` body.
#[derive(Debug)]
pub struct Retire {
    id: ComponentId,
    settings: MqttSettings,
}

impl Retire {
    /// Remove the devices these settings would have published.
    pub fn new(id: ComponentId, settings: MqttSettings) -> Self {
        Self { id, settings }
    }

    async fn run(&self, cx: &Cx) -> Result<(), ComponentError> {
        let t = &self.settings.topics;
        let (client, mut events) =
            AsyncClient::new(client::options(&self.settings, "cleanup", false), 64);
        let mut found = BTreeSet::new();
        let mut sweep_ends: Option<Instant> = None;
        loop {
            let wait =
                sweep_ends.map_or(SWEEP, |end| end.saturating_duration_since(Instant::now()));
            tokio::select! {
                () = cx.cancelled() => return Err(ComponentError::Cancelled),
                () = tokio::time::sleep(wait), if sweep_ends.is_some() => break,
                event = events.poll() => match event {
                    Ok(Event::Incoming(Packet::ConnAck(_))) => {
                        client
                            .try_subscribe(t.discovery_wildcard(), QoS::AtLeastOnce)
                            .map_err(|_| ComponentError::tick(
                                "subscribe to Home Assistant's device list", Trouble::Unreachable))?;
                    }
                    Ok(Event::Incoming(Packet::SubAck(_))) => sweep_ends = Some(Instant::now() + SWEEP),
                    Ok(Event::Incoming(Packet::Publish(p))) if !p.payload.is_empty() => {
                        if let Some(station) = t.station_of_discovery(&p.topic) {
                            found.insert(station);
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        return Err(ComponentError::tick(
                            format!("connect to the MQTT broker at {}", self.settings.host),
                            client::classify(&e, self.settings.tls),
                        ));
                    }
                },
            }
        }
        for station in &found {
            for _ in 0..client::clear_station(&client, t, *station) {
                m::mqtt_published(&self.id, "clear");
            }
        }
        if client
            .try_publish(t.status(), QoS::AtLeastOnce, true, Vec::<u8>::new())
            .is_ok()
        {
            m::mqtt_published(&self.id, "clear");
        }
        if client.try_disconnect().is_ok() {
            let _ = tokio::time::timeout(GOODBYE, async {
                loop {
                    match events.poll().await {
                        Ok(Event::Outgoing(Outgoing::Disconnect)) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
            })
            .await;
        }
        info!(
            stations = found.len(),
            "the MQTT output is off: removed {} station(s) from Home Assistant",
            found.len()
        );
        Ok(())
    }
}

impl Tick for Retire {
    fn tick<'a>(&'a mut self, cx: &'a Cx) -> BoxFuture<'a, Result<(), ComponentError>> {
        Box::pin(self.run(cx))
    }
}
