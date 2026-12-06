//! `mqtt:retire`: while the output is off, remove ModernWeather's devices from Home
//! Assistant. Runs once per plan.

use std::collections::BTreeSet;
use std::time::Duration;

use mw_component::{BoxFuture, ComponentError, ComponentId, Cx, Tick};
use rumqttc::{AsyncClient, Event, Outgoing, Packet, QoS};
use tokio::time::Instant;
use tracing::{info, warn};

use super::client::{self, Trouble};
use super::settings::MqttSettings;
use crate::metrics as m;

/// How long to collect retained discovery messages after subscribing.
const SWEEP: Duration = Duration::from_secs(3);
/// How long the clears and the goodbye may take.
const CLEAR: Duration = Duration::from_secs(10);
/// `rumqttc`'s request queue. Clears wait for room, so this only sets how far ahead they run.
const QUEUE: usize = 64;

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
            AsyncClient::new(client::options(&self.settings, "cleanup", false), QUEUE);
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
        // Wait for room in the request queue rather than dropping: there are three clears
        // per station, and the event loop drains the queue while they are sent.
        let wanted = found.len() * 3 + 1;
        let mut sent = 0usize;
        let clearing = async {
            for station in &found {
                for topic in client::station_topics(t, *station) {
                    if client
                        .publish(topic, QoS::AtLeastOnce, true, Vec::<u8>::new())
                        .await
                        .is_err()
                    {
                        return;
                    }
                    sent += 1;
                }
            }
            if client
                .publish(t.status(), QoS::AtLeastOnce, true, Vec::<u8>::new())
                .await
                .is_ok()
            {
                sent += 1;
            }
            let _ = client.disconnect().await;
        };
        let draining = async {
            loop {
                match events.poll().await {
                    Ok(Event::Outgoing(Outgoing::Disconnect)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        };
        let _ = tokio::time::timeout(CLEAR, async { tokio::join!(clearing, draining) }).await;
        for _ in 0..sent {
            m::mqtt_published(&self.id, "clear");
        }
        if sent < wanted {
            m::mqtt_dropped(&self.id, u64::try_from(wanted - sent).unwrap_or(u64::MAX));
            warn!(
                sent,
                wanted,
                "could not remove every station from Home Assistant; try switching off again"
            );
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
