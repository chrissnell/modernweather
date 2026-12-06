//! The management page's two buttons: Test, and Find Home Assistant.

use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::time::Duration;

use rumqttc::{AsyncClient, Event, Packet};
use tracing::debug;

use super::client::{self, Trouble};
use super::settings::MqttSettings;

const HOME_ASSISTANT: &str = "_home-assistant._tcp.local.";
const TEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Connect with these settings and disconnect again. Nothing is published.
pub async fn test_connection(settings: &MqttSettings) -> Result<(), Trouble> {
    let (client, mut events) = AsyncClient::new(client::options(settings, "test", false), 4);
    let outcome = tokio::time::timeout(TEST_TIMEOUT, async {
        loop {
            match events.poll().await {
                Ok(Event::Incoming(Packet::ConnAck(_))) => return Ok(()),
                Ok(_) => {}
                Err(e) => return Err(client::classify(&e, settings.tls)),
            }
        }
    })
    .await
    .unwrap_or(Err(Trouble::Unreachable));
    if outcome.is_ok() {
        client::disconnect(&client, &mut events).await;
    }
    outcome
}

/// Browse mDNS for Home Assistant for up to `wait`, and return its IPv4 address. `None` is
/// common in Docker or Kubernetes without host networking.
pub async fn find_home_assistant(wait: Duration) -> Option<String> {
    let daemon = match mdns_sd::ServiceDaemon::new() {
        Ok(d) => d,
        Err(e) => {
            debug!(error = %e, "mDNS is not available here");
            return None;
        }
    };
    let found = match daemon.browse(HOME_ASSISTANT) {
        Ok(events) => tokio::time::timeout(wait, async {
            while let Ok(event) = events.recv_async().await {
                if let mdns_sd::ServiceEvent::ServiceResolved(service) = event {
                    if let Some(addr) = pick(&service.get_addresses_v4()) {
                        return Some(addr);
                    }
                }
            }
            None
        })
        .await
        .ok()
        .flatten(),
        Err(e) => {
            debug!(error = %e, "could not browse mDNS for Home Assistant");
            None
        }
    };
    let _ = daemon.shutdown();
    found
}

fn pick(addrs: &HashSet<Ipv4Addr>) -> Option<String> {
    addrs.iter().min().map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn the_lowest_address_is_chosen_so_the_answer_is_stable() {
        let addrs: HashSet<Ipv4Addr> = [Ipv4Addr::new(192, 168, 1, 40), Ipv4Addr::new(10, 0, 0, 5)]
            .into_iter()
            .collect();
        assert_eq!(pick(&addrs), Some("10.0.0.5".to_string()));
        assert_eq!(pick(&HashSet::new()), None);
    }
}
