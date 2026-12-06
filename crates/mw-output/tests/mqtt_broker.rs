//! The MQTT output against a real Mosquitto. Run with `ci/mqtt/run-tests.sh`.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use mw_component::{ComponentId, Cx, Generation, Serve, Tick};
use mw_output::mqtt::{
    client_options, test_connection, MqttSettings, MqttStation, Publisher, PublisherParts,
    RawSettings, Retire, Shared, Trouble,
};
use mw_types::{Reading, StationKey};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, Publish, QoS};
use secrecy::SecretString;
use tokio_util::sync::CancellationToken;

const IGNORE: &str = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh";
const USER: &str = "modernweather";
const PASSWORD: &str = "test-password";

fn broker() -> (String, u16) {
    let addr =
        std::env::var("MW_MQTT_TESTS").expect("MW_MQTT_TESTS is not set; run ci/mqtt/run-tests.sh");
    let (host, port) = addr.rsplit_once(':').expect("MW_MQTT_TESTS is host:port");
    (host.to_string(), port.parse().expect("a port"))
}

fn settings(password: &str, test: &str) -> MqttSettings {
    let (host, port) = broker();
    let mut s = MqttSettings::from_raw(RawSettings {
        host,
        port: Some(i64::from(port)),
        username: Some(USER.into()),
        password: Some(SecretString::from(password.to_string())),
        topic_prefix: Some(format!("mw-{test}")),
        discovery_prefix: Some(format!("ha-{test}")),
        ..RawSettings::default()
    });
    s.interval = Duration::from_secs(1);
    s
}

fn cx(id: &str) -> (Cx, CancellationToken) {
    let (_tx, rx) = tokio::sync::watch::channel(Generation::ZERO);
    let token = CancellationToken::new();
    let cx = Cx::new(
        ComponentId::new(id).expect("valid"),
        token.clone(),
        Generation::ZERO,
        rx,
    );
    (cx, token)
}

fn backyard_publisher(s: &MqttSettings) -> Box<Publisher> {
    let shared = Shared::new();
    let reading = Arc::new(Reading {
        time: Utc::now(),
        out_temp: Some(41.2),
        ..Reading::default()
    });
    shared.fold(&StationKey::new("backyard"), &reading, Utc::now(), None);
    Box::new(Publisher::new(PublisherParts {
        id: ComponentId::new("mqtt:publish").expect("valid"),
        settings: s.clone(),
        stations: vec![MqttStation {
            key: StationKey::new("backyard"),
            id: 3,
            name: "Backyard".into(),
            model: "davis".into(),
            zone: None,
            page: None,
        }],
        shared,
        windows: None,
        version: "test",
    }))
}

fn watcher_options(name: &str) -> MqttOptions {
    let (host, port) = broker();
    let mut o = MqttOptions::new(name.replace('/', "-"), host, port);
    o.set_credentials(USER, PASSWORD);
    o.set_max_packet_size(1024 * 1024, 1024 * 1024);
    o
}

/// Everything published on `topic` within `within`, retained copies first.
async fn watch(topic: String, within: Duration) -> Vec<Publish> {
    let (client, mut events) = AsyncClient::new(watcher_options(&format!("watch-{topic}")), 16);
    let mut got = Vec::new();
    let collect = async {
        loop {
            match events.poll().await {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    client
                        .subscribe(topic.clone(), QoS::AtLeastOnce)
                        .await
                        .expect("subscribes");
                }
                Ok(Event::Incoming(Packet::Publish(p))) => got.push(p),
                Ok(_) => {}
                Err(e) => panic!("the watcher lost the broker: {e}"),
            }
        }
    };
    let _ = tokio::time::timeout(within, collect).await;
    got
}

/// Publish one message and wait for the broker to acknowledge it.
async fn say(topic: String, payload: &'static str, retain: bool) {
    let (client, mut events) = AsyncClient::new(watcher_options(&format!("say-{topic}")), 4);
    let talk = async {
        loop {
            match events.poll().await.expect("connected") {
                Event::Incoming(Packet::ConnAck(_)) => {
                    client
                        .try_publish(topic.clone(), QoS::AtLeastOnce, retain, payload)
                        .expect("queued");
                }
                Event::Incoming(Packet::PubAck(_)) => break,
                _ => {}
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), talk)
        .await
        .expect("acknowledged");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn state_arrives_retained_on_the_interval() {
    let _ = IGNORE;
    let s = settings(PASSWORD, "state");
    let (cx, token) = cx("mqtt:publish");
    let check = async {
        tokio::time::sleep(Duration::from_millis(2500)).await;
        let got = watch(s.topics.state(3), Duration::from_secs(2)).await;
        token.cancel();
        got
    };
    let (served, got) = tokio::join!(backyard_publisher(&s).serve(cx), check);
    served.expect("stops cleanly");
    let first = got.first().expect("a state message");
    assert!(
        first.retain,
        "the first copy a new subscriber gets is the retained one"
    );
    let body: serde_json::Value = serde_json::from_slice(&first.payload).expect("JSON");
    assert_eq!(body["out_temp"], serde_json::json!(41.2));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn a_dropped_connection_publishes_the_last_will() {
    let s = settings(PASSWORD, "will");
    let watching = watch(s.topics.status(), Duration::from_secs(5));
    let dropping = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let (client, mut events) = AsyncClient::new(client_options(&s, "publisher", true), 8);
        loop {
            if let Event::Incoming(Packet::ConnAck(_)) = events.poll().await.expect("connects") {
                break;
            }
        }
        client
            .try_publish(s.topics.status(), QoS::AtLeastOnce, true, "online")
            .expect("queued");
        for _ in 0..3 {
            let _ = tokio::time::timeout(Duration::from_millis(300), events.poll()).await;
        }
        // Closing the socket with no DISCONNECT is what a crash looks like to the broker.
        drop(events);
        drop(client);
    };
    let (got, ()) = tokio::join!(watching, dropping);
    let payloads: Vec<Vec<u8>> = got.iter().map(|p| p.payload.to_vec()).collect();
    assert!(payloads.contains(&b"offline".to_vec()), "{payloads:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn home_assistant_coming_online_resends_discovery() {
    let s = settings(PASSWORD, "restart");
    let (cx, token) = cx("mqtt:publish");
    let check = async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let trigger = async {
            tokio::time::sleep(Duration::from_millis(1000)).await;
            say(s.topics.home_assistant_status(), "online", false).await;
        };
        let (got, ()) = tokio::join!(
            watch(s.topics.discovery(3), Duration::from_secs(4)),
            trigger
        );
        token.cancel();
        got
    };
    let (served, got) = tokio::join!(backyard_publisher(&s).serve(cx), check);
    served.expect("stops cleanly");
    assert!(
        got.iter().any(|p| p.retain),
        "the retained discovery message"
    );
    assert!(
        got.iter().any(|p| !p.retain),
        "a fresh copy after Home Assistant came online"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn a_wrong_password_is_a_credentials_refusal() {
    let outcome = test_connection(&settings("wrong", "auth")).await;
    assert!(
        matches!(outcome, Err(t) if t.is_credentials()),
        "{outcome:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn switching_off_removes_the_device() {
    let s = settings(PASSWORD, "retire");
    let (publish_cx, token) = cx("mqtt:publish");
    let stop = async {
        tokio::time::sleep(Duration::from_millis(2500)).await;
        token.cancel();
    };
    let (served, ()) = tokio::join!(backyard_publisher(&s).serve(publish_cx), stop);
    served.expect("stops cleanly");
    let before = watch(s.topics.discovery(3), Duration::from_secs(1)).await;
    assert!(
        before.iter().any(|p| !p.payload.is_empty()),
        "the device was published"
    );

    let (cx, _token) = cx("mqtt:retire");
    let mut retire = Retire::new(ComponentId::new("mqtt:retire").expect("valid"), s.clone());
    retire.tick(&cx).await.expect("cleans up");

    let after = watch(s.topics.discovery(3), Duration::from_secs(1)).await;
    assert!(
        after.iter().all(|p| p.payload.is_empty()),
        "no device is left: {after:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn test_connection_says_what_went_wrong() {
    assert_eq!(test_connection(&settings(PASSWORD, "ok")).await, Ok(()));

    let mut nowhere = settings(PASSWORD, "nowhere");
    nowhere.port = 1;
    assert_eq!(test_connection(&nowhere).await, Err(Trouble::Unreachable));

    let mut tls_to_plain = settings(PASSWORD, "tls");
    tls_to_plain.tls = true;
    assert_eq!(test_connection(&tls_to_plain).await, Err(Trouble::Tls));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn a_discovery_message_over_ten_kib_goes_through() {
    // A Davis station's discovery message is about 12 KB; rumqttc's default limit is 10 KiB.
    let s = settings(PASSWORD, "large");
    let topic = s.topics.discovery(3);
    let payload = format!("{{\"pad\":\"{}\"}}", "x".repeat(16 * 1024));
    let size = payload.len();
    let sending = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let (client, mut events) = AsyncClient::new(client_options(&s, "publisher", false), 4);
        let sent = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match events.poll().await {
                    Ok(Event::Incoming(Packet::ConnAck(_))) => {
                        client
                            .try_publish(topic.clone(), QoS::AtLeastOnce, true, payload.clone())
                            .expect("queued");
                    }
                    Ok(Event::Incoming(Packet::PubAck(_))) => return Ok(()),
                    Ok(_) => {}
                    Err(e) => return Err(e),
                }
            }
        })
        .await
        .expect("acknowledged in time");
        sent.expect("the broker took the message");
    };
    let (got, ()) = tokio::join!(watch(topic.clone(), Duration::from_secs(3)), sending);
    assert!(
        got.iter().any(|p| p.payload.len() == size),
        "the {size}-byte message arrived: {:?}",
        got.iter().map(|p| p.payload.len()).collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn switching_off_leaves_another_servers_devices_alone() {
    let ours = settings(PASSWORD, "shared");
    let mut theirs = ours.clone();
    theirs.topics.prefix = "mw-shared-barn".into();
    say(ours.topics.discovery(3), "{}", true).await;
    say(theirs.topics.discovery(3), "{}", true).await;

    let (cx, _token) = cx("mqtt:retire");
    let mut retire = Retire::new(
        ComponentId::new("mqtt:retire").expect("valid"),
        ours.clone(),
    );
    retire.tick(&cx).await.expect("cleans up");

    let mine = watch(ours.topics.discovery(3), Duration::from_secs(1)).await;
    assert!(mine.iter().all(|p| p.payload.is_empty()), "{mine:?}");
    let other = watch(theirs.topics.discovery(3), Duration::from_secs(1)).await;
    assert!(
        other.iter().any(|p| !p.payload.is_empty()),
        "the other server's device is still there"
    );
    // Leave the broker as it was.
    say(theirs.topics.discovery(3), "", true).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn switching_off_removes_more_stations_than_the_queue_holds() {
    // 25 stations is 76 clears, more than the cleanup client's queue of 64.
    let s = settings(PASSWORD, "many");
    let stations: Vec<i64> = (1..=25).collect();
    let (client, mut events) = AsyncClient::new(watcher_options("seed-many"), 64);
    let seeding = async {
        let mut acked = 0;
        loop {
            match events.poll().await.expect("connected") {
                Event::Incoming(Packet::ConnAck(_)) => {
                    for station in &stations {
                        client
                            .publish(s.topics.discovery(*station), QoS::AtLeastOnce, true, "{}")
                            .await
                            .expect("queued");
                    }
                }
                Event::Incoming(Packet::PubAck(_)) => {
                    acked += 1;
                    if acked == stations.len() {
                        break;
                    }
                }
                _ => {}
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), seeding)
        .await
        .expect("seeded");

    let (cx, _token) = cx("mqtt:retire");
    let mut retire = Retire::new(ComponentId::new("mqtt:retire").expect("valid"), s.clone());
    retire.tick(&cx).await.expect("cleans up");

    let left = watch(
        format!("{}/device/+/config", s.topics.discovery),
        Duration::from_secs(1),
    )
    .await;
    assert!(
        left.iter().all(|p| p.payload.is_empty()),
        "{} device(s) left",
        left.iter().filter(|p| !p.payload.is_empty()).count()
    );
}
