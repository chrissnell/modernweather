//! The `rumqttc` side: connection options, what a failure means to the owner, and how long
//! to wait before trying again.

use std::time::Duration;

use rumqttc::{
    AsyncClient, ConnectReturnCode, ConnectionError, Event, EventLoop, LastWill, MqttOptions,
    Outgoing, QoS, TlsConfiguration, Transport,
};
use secrecy::ExposeSecret;

use super::settings::{MqttSettings, Topics};

/// How long to wait after the broker refuses the credentials. Fixing the account in Home
/// Assistant then fixes ModernWeather within five minutes, with no change here.
pub const CREDENTIALS_RETRY: Duration = Duration::from_secs(300);
const BACKOFF_CAP: Duration = Duration::from_secs(60);
const KEEP_ALIVE: Duration = Duration::from_secs(30);
/// The largest MQTT packet sent or accepted. rumqttc's 10 KiB default is smaller than a
/// Davis station's discovery message.
pub const MAX_PACKET: usize = 1024 * 1024;

/// Why the broker could not be used, in terms the owner can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Trouble {
    /// No answer at that address and port.
    #[error("can't reach the MQTT broker")]
    Unreachable,
    /// MQTT return code 4.
    #[error("the MQTT broker rejected the username or password")]
    Rejected,
    /// MQTT return code 5. Mosquitto's answer to a wrong password, too.
    #[error("the MQTT broker refused the connection (not authorised)")]
    NotAuthorised,
    /// The TLS handshake failed.
    #[error("the secure connection to the MQTT broker failed")]
    Tls,
    /// Any other refusal.
    #[error("the MQTT broker refused the connection")]
    Refused,
    /// A message was over the packet size limit, ours or the broker's.
    #[error("a message was too large for the MQTT broker")]
    TooLarge,
    /// The connection was up and then broke, or the broker answered out of turn.
    #[error("the connection to the MQTT broker dropped")]
    Dropped,
}

impl Trouble {
    /// Whether retrying with the same credentials can help.
    pub fn is_credentials(self) -> bool {
        matches!(self, Trouble::Rejected | Trouble::NotAuthorised)
    }

    /// What the Test button says.
    pub fn sentence(self, host: &str) -> String {
        match self {
            Trouble::Unreachable => format!("Can't reach {host}. Check the address and port."),
            Trouble::Rejected => "Wrong username or password.".to_string(),
            Trouble::NotAuthorised => {
                "The broker refused this username and password (not authorised).".to_string()
            }
            Trouble::Tls => format!(
                "The secure connection to {host} failed. Check the port, or turn off the \
                 secure connection."
            ),
            Trouble::Refused => format!("{host} refused the connection."),
            Trouble::TooLarge => format!("A message was too large for the broker at {host}."),
            Trouble::Dropped => format!(
                "The connection to {host} dropped. Check that this is the MQTT broker's port."
            ),
        }
    }

    /// What the status line says while the publisher retries.
    pub fn status_sentence(self, host: &str) -> String {
        match self {
            Trouble::Unreachable => format!("Can't reach {host}, retrying."),
            Trouble::Rejected | Trouble::NotAuthorised => {
                "Broker rejected the username or password.".to_string()
            }
            Trouble::Tls => format!("The secure connection to {host} failed, retrying."),
            Trouble::Refused => format!("{host} refused the connection, retrying."),
            Trouble::TooLarge => {
                format!("A message was too large for the broker at {host}, retrying.")
            }
            Trouble::Dropped => format!("The connection to {host} dropped, retrying."),
        }
    }
}

/// What a `rumqttc` failure means. `tls` is whether TLS was asked for: a plain broker
/// answers a TLS hello by hanging up, which arrives as an end-of-file.
pub fn classify(error: &ConnectionError, tls: bool) -> Trouble {
    use rumqttc::{Error as Codec, StateError};
    use std::io::ErrorKind;
    match error {
        ConnectionError::MqttState(StateError::Deserialization(
            Codec::OutgoingPacketTooLarge { .. } | Codec::PayloadSizeLimitExceeded(_),
        )) => Trouble::TooLarge,
        ConnectionError::MqttState(_) => Trouble::Dropped,
        ConnectionError::ConnectionRefused(ConnectReturnCode::BadUserNamePassword) => {
            Trouble::Rejected
        }
        ConnectionError::ConnectionRefused(ConnectReturnCode::NotAuthorized) => {
            Trouble::NotAuthorised
        }
        ConnectionError::ConnectionRefused(_) => Trouble::Refused,
        ConnectionError::Tls(_) => Trouble::Tls,
        ConnectionError::Io(io)
            if tls
                && matches!(
                    io.kind(),
                    ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset | ErrorKind::InvalidData
                ) =>
        {
            Trouble::Tls
        }
        _ => Trouble::Unreachable,
    }
}

/// How long to wait before the next attempt: 1 s doubling to 60 s, or five minutes after a
/// credentials refusal.
pub fn retry_delay(trouble: Trouble, failures: u32) -> Duration {
    if trouble.is_credentials() {
        return CREDENTIALS_RETRY;
    }
    Duration::from_secs(1u64 << failures.min(6)).min(BACKOFF_CAP)
}

/// Connection options. `role` makes the client id (`<prefix>-publisher`, `-cleanup`,
/// `-test`) so the three never kick each other off the broker. `will` sets the last will:
/// `offline` on the status topic, retained, which is what makes every sensor unavailable when
/// ModernWeather stops without saying goodbye.
pub fn options(settings: &MqttSettings, role: &str, will: bool) -> MqttOptions {
    let id = format!("{}-{role}", settings.topics.prefix.replace('/', "-"));
    let mut o = MqttOptions::new(id, settings.host.clone(), settings.port);
    o.set_keep_alive(KEEP_ALIVE);
    o.set_max_packet_size(MAX_PACKET, MAX_PACKET);
    o.set_clean_session(true);
    if let Some(user) = &settings.username {
        let password = settings
            .password
            .as_ref()
            .map(|p| p.expose_secret().to_string())
            .unwrap_or_default();
        o.set_credentials(user.clone(), password);
    }
    if will {
        o.set_last_will(LastWill::new(
            settings.topics.status(),
            "offline",
            QoS::AtLeastOnce,
            true,
        ));
    }
    if settings.tls {
        o.set_transport(Transport::tls_with_config(TlsConfiguration::Rustls(
            crate::https::tls_config(),
        )));
    }
    o
}

/// How long a clean disconnect may take.
pub const GOODBYE: Duration = Duration::from_secs(2);

/// Ask for a clean disconnect and run the event loop until it has gone out, for up to
/// [`GOODBYE`], so the broker sees a goodbye rather than a dropped connection.
pub async fn disconnect(client: &AsyncClient, events: &mut EventLoop) {
    if client.try_disconnect().is_err() {
        return;
    }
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

/// The retained topics one station leaves on the broker.
pub fn station_topics(topics: &Topics, station: i64) -> [String; 3] {
    [
        topics.discovery(station),
        topics.state(station),
        topics.availability(station),
    ]
}

/// Remove one station from Home Assistant: an empty retained payload deletes the device, and
/// the state and availability topics are cleared with it. Returns how many were queued.
pub fn clear_station(client: &AsyncClient, topics: &Topics, station: i64) -> u64 {
    let mut queued = 0;
    for topic in station_topics(topics, station) {
        if client
            .try_publish(topic, QoS::AtLeastOnce, true, Vec::<u8>::new())
            .is_ok()
        {
            queued += 1;
        }
    }
    queued
}

#[cfg(test)]
mod tests {
    use super::*;
    use rumqttc::ConnectReturnCode;

    #[test]
    fn refusals() {
        let bad = ConnectionError::ConnectionRefused(ConnectReturnCode::BadUserNamePassword);
        assert_eq!(classify(&bad, false), Trouble::Rejected);
        let denied = ConnectionError::ConnectionRefused(ConnectReturnCode::NotAuthorized);
        assert_eq!(classify(&denied, false), Trouble::NotAuthorised);
        let other = ConnectionError::ConnectionRefused(ConnectReturnCode::ServiceUnavailable);
        assert_eq!(classify(&other, false), Trouble::Refused);
    }

    #[test]
    fn network_failures() {
        let refused =
            ConnectionError::Io(std::io::Error::from(std::io::ErrorKind::ConnectionRefused));
        assert_eq!(classify(&refused, false), Trouble::Unreachable);
        assert_eq!(
            classify(&ConnectionError::NetworkTimeout, false),
            Trouble::Unreachable
        );
        let eof = ConnectionError::Io(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
        assert_eq!(
            classify(&eof, true),
            Trouble::Tls,
            "a plain broker hangs up on a TLS hello"
        );
        assert_eq!(classify(&eof, false), Trouble::Unreachable);
    }

    #[test]
    fn packets_up_to_the_limit_go_both_ways() {
        let settings =
            super::super::settings::MqttSettings::from_raw(super::super::settings::RawSettings {
                host: "broker".into(),
                ..Default::default()
            });
        let o = options(&settings, "test", false);
        // rumqttc reads back only the incoming limit; both are set in one call.
        assert_eq!(o.max_packet_size(), MAX_PACKET);
    }

    #[test]
    fn a_message_too_large_is_not_an_unreachable_broker() {
        let big = ConnectionError::MqttState(rumqttc::StateError::Deserialization(
            rumqttc::Error::OutgoingPacketTooLarge {
                pkt_size: 12_000,
                max: 10_240,
            },
        ));
        assert_eq!(classify(&big, false), Trouble::TooLarge);
        let incoming = ConnectionError::MqttState(rumqttc::StateError::Deserialization(
            rumqttc::Error::PayloadSizeLimitExceeded(20_000),
        ));
        assert_eq!(classify(&incoming, false), Trouble::TooLarge);
        assert_eq!(
            Trouble::TooLarge.status_sentence("ha.local"),
            "A message was too large for the broker at ha.local, retrying."
        );
    }

    #[test]
    fn a_dropped_connection_is_not_an_unreachable_broker() {
        for e in [
            rumqttc::StateError::ConnectionAborted,
            rumqttc::StateError::AwaitPingResp,
            rumqttc::StateError::WrongPacket,
        ] {
            assert_eq!(
                classify(&ConnectionError::MqttState(e), false),
                Trouble::Dropped
            );
        }
        let io = ConnectionError::MqttState(rumqttc::StateError::Io(std::io::Error::from(
            std::io::ErrorKind::ConnectionReset,
        )));
        assert_eq!(classify(&io, false), Trouble::Dropped);
        assert_eq!(
            Trouble::Dropped.status_sentence("ha.local"),
            "The connection to ha.local dropped, retrying."
        );
    }

    #[test]
    fn retry_delays() {
        let waits: Vec<u64> = (0..8)
            .map(|n| retry_delay(Trouble::Unreachable, n).as_secs())
            .collect();
        assert_eq!(waits, vec![1, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(retry_delay(Trouble::Rejected, 0), Duration::from_secs(300));
        assert_eq!(
            retry_delay(Trouble::NotAuthorised, 9),
            Duration::from_secs(300)
        );
    }

    #[test]
    fn sentences_name_the_host() {
        assert_eq!(
            Trouble::Unreachable.status_sentence("ha.local"),
            "Can't reach ha.local, retrying."
        );
        assert_eq!(
            Trouble::Rejected.status_sentence("ha.local"),
            "Broker rejected the username or password."
        );
        assert_eq!(
            Trouble::Rejected.sentence("ha.local"),
            "Wrong username or password."
        );
    }
}
