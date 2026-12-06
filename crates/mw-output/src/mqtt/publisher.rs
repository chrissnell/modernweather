//! `mqtt:publish`: owns the broker connection and sends on the interval.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use mw_component::{
    BoxFuture, ComponentError, ComponentId, Cx, Deferred, Extremum, LatestQuery, RawExtremeQuery,
    Serve, SnowCache, SnowTotals, Store, WindowedView, Zone,
};
use mw_types::{Agg, MetricKey, StationKey, Window};
use rumqttc::{AsyncClient, Event, EventLoop, Outgoing, Packet, Publish, QoS};
use tokio::time::Instant;
use tracing::{info, warn};

use super::board::{local_date, start_of_day, Tick};
use super::client;
use super::discovery::{self, Device};
use super::fields::{self, Field};
use super::settings::MqttSettings;
use super::state::{self, Values};
use super::Shared;
use crate::metrics as m;

/// `rumqttc`'s request queue. Sends use `try_publish`, so a full queue drops rather than
/// blocks: delivery is Lossy.
const QUEUE: usize = 256;
const DAY_RAIN: (MetricKey, Window, Agg) = (MetricKey::RainIncremental, Window::Day, Agg::Sum);
const SEED_LOOKBACK_DAYS: i64 = 30;
const GOODBYE: Duration = Duration::from_secs(2);

/// One station the output sends.
#[derive(Debug, Clone)]
pub struct MqttStation {
    /// `config.stations.station_key`.
    pub key: StationKey,
    /// `config.stations.id`, which is what the topics use.
    pub id: i64,
    /// The station's name.
    pub name: String,
    /// Its type, e.g. `davis`.
    pub model: String,
    /// Its time zone; `None` is UTC.
    pub zone: Option<Zone>,
    /// Its public web page, if a website shows it.
    pub page: Option<String>,
}

/// What a publisher is built from.
pub struct PublisherParts {
    /// The component id.
    pub id: ComponentId,
    /// The settings.
    pub settings: MqttSettings,
    /// The stations to send.
    pub stations: Vec<MqttStation>,
    /// What `mqtt:fold` writes.
    pub shared: Arc<Shared>,
    /// The window rollup, for `day_rain` on stations that report increments.
    pub windows: Option<Arc<dyn WindowedView>>,
    /// ModernWeather's version.
    pub version: &'static str,
}

impl std::fmt::Debug for PublisherParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PublisherParts")
            .field("id", &self.id)
            .field("settings", &self.settings)
            .field("stations", &self.stations)
            .finish_non_exhaustive()
    }
}

/// The `mqtt:publish` body.
pub struct Publisher {
    parts: PublisherParts,
    store: Option<Deferred<Arc<dyn Store>>>,
    snow: Option<Deferred<Arc<dyn SnowCache>>>,
}

impl std::fmt::Debug for Publisher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Publisher")
            .field("parts", &self.parts)
            .finish_non_exhaustive()
    }
}

/// What this connection has told the broker.
#[derive(Debug, Default)]
struct Session {
    connected: bool,
    announced: BTreeMap<i64, Vec<&'static str>>,
    online: BTreeMap<i64, bool>,
}

/// Whether a station's discovery message must go out on this tick.
fn needs_discovery(session: &Session, station: i64, names: &[&'static str], force: bool) -> bool {
    force || session.announced.get(&station).map(Vec::as_slice) != Some(names)
}

/// One station's figures for one tick, taken under the lock and used after it.
struct Snapshot {
    seen: BTreeSet<&'static str>,
    tick: Tick,
    stale: bool,
}

/// One station ready to send: its fields, figures, snow totals and window `day_rain`.
type Prepared<'a> = (
    &'a MqttStation,
    Vec<Field>,
    Snapshot,
    Option<SnowTotals>,
    Option<f64>,
);

impl Publisher {
    /// A publisher with no database: nothing is seeded and no snow totals are sent. The
    /// planner adds the database with [`Publisher::with_stores`].
    pub fn new(parts: PublisherParts) -> Self {
        Self {
            parts,
            store: None,
            snow: None,
        }
    }

    pub(crate) fn with_stores(
        mut self,
        store: Deferred<Arc<dyn Store>>,
        snow: Deferred<Arc<dyn SnowCache>>,
    ) -> Self {
        self.store = Some(store);
        self.snow = Some(snow);
        self
    }

    fn id(&self) -> &ComponentId {
        &self.parts.id
    }

    fn settings(&self) -> &MqttSettings {
        &self.parts.settings
    }

    async fn run(self: Box<Self>, cx: Cx) -> Result<(), ComponentError> {
        self.seed().await;
        let settings = self.settings().clone();
        let (client, mut events) =
            AsyncClient::new(client::options(&settings, "publisher", true), QUEUE);
        let mut session = Session::default();
        let mut failures: u32 = 0;
        let mut next_tick = Instant::now() + settings.interval;
        self.parts.shared.status_mut().starting(&settings.host);
        m::mqtt_arm(self.id());
        loop {
            tokio::select! {
                () = cx.cancelled() => {
                    self.goodbye(&client, &mut events, &session).await;
                    return Ok(());
                }
                event = events.poll() => match event {
                    Ok(Event::Incoming(Packet::ConnAck(_))) => {
                        failures = 0;
                        session = Session { connected: true, ..Session::default() };
                        m::mqtt_connected(self.id(), true);
                        self.parts.shared.status_mut().connected();
                        info!(broker = %settings.host, port = settings.port,
                            "connected to the MQTT broker at {}:{}", settings.host, settings.port);
                        self.on_connect(&client, &mut session).await;
                    }
                    Ok(Event::Incoming(Packet::Publish(p))) => {
                        self.on_message(&client, &mut session, &p).await;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        let trouble = client::classify(&e, settings.tls);
                        if session.connected {
                            m::mqtt_reconnect(self.id());
                        }
                        if session.connected || failures == 0 {
                            warn!(broker = %settings.host, error = %e, "{}",
                                trouble.status_sentence(&settings.host));
                        }
                        session.connected = false;
                        m::mqtt_connected(self.id(), false);
                        self.parts.shared.status_mut().lost(trouble, Utc::now());
                        let wait = client::retry_delay(trouble, failures);
                        failures = failures.saturating_add(1);
                        tokio::select! {
                            () = cx.cancelled() => {
                                self.parts.shared.status_mut().stopped();
                                return Ok(());
                            }
                            () = tokio::time::sleep(wait) => {}
                        }
                    }
                },
                () = tokio::time::sleep_until(next_tick) => {
                    next_tick = Instant::now() + settings.interval;
                    self.tick(&client, &mut session, false).await;
                }
            }
        }
    }

    /// Subscribe, then discovery, `online` and the latest state, in that order.
    async fn on_connect(&self, client: &AsyncClient, session: &mut Session) {
        let t = &self.settings().topics;
        for topic in [t.home_assistant_status(), t.discovery_wildcard()] {
            if client.try_subscribe(topic, QoS::AtLeastOnce).is_err() {
                m::mqtt_dropped(self.id(), 1);
            }
        }
        self.tick(client, session, true).await;
    }

    async fn on_message(&self, client: &AsyncClient, session: &mut Session, p: &Publish) {
        let t = &self.settings().topics;
        if p.topic == t.home_assistant_status() {
            if p.payload.as_ref() == b"online" {
                info!("Home Assistant came online; sending the device list again");
                self.tick(client, session, true).await;
            }
            return;
        }
        let Some(station) = t.station_of_discovery(&p.topic) else {
            return;
        };
        if p.payload.is_empty() || self.parts.stations.iter().any(|s| s.id == station) {
            return;
        }
        let queued = client::clear_station(client, t, station);
        for _ in 0..queued {
            m::mqtt_published(self.id(), "clear");
        }
        info!(
            station,
            "removed station {station} from Home Assistant: it is no longer sent"
        );
    }

    /// One tick. `force` re-sends every discovery message and `online`, which is what a new
    /// connection and a Home Assistant restart need.
    async fn tick(&self, client: &AsyncClient, session: &mut Session, force: bool) {
        if !session.connected {
            // Leave the boards alone: the gust keeps building until it can be sent, and the
            // day rolls over on the first tick that is sent.
            let waiting = self.sendable();
            m::mqtt_dropped(self.id(), u64::try_from(waiting).unwrap_or(u64::MAX));
            return;
        }
        let now = Utc::now();
        let t = self.settings().topics.clone();
        let mut out: Vec<Prepared<'_>> = Vec::new();
        for (station, snap) in self.snapshot(now) {
            let fields = fields::advertised(&snap.seen);
            if fields.is_empty() {
                continue;
            }
            let snow = if snap.seen.contains("snow_depth") {
                self.snow_totals(&station.key).await
            } else {
                None
            };
            let day_rain = self.day_rain(&station.key);
            out.push((station, fields, snap, snow, day_rain));
        }
        for (station, fields, ..) in &out {
            let names: Vec<&'static str> = fields.iter().map(|f| f.name).collect();
            if needs_discovery(session, station.id, &names, force) {
                let device = Device {
                    id: station.id,
                    name: &station.name,
                    model: &station.model,
                    page: station.page.as_deref(),
                    version: self.parts.version,
                };
                let payload = discovery::message(&t, &device, fields).to_string();
                self.send(client, t.discovery(station.id), payload, "discovery");
                session.announced.insert(station.id, names);
            }
        }
        if force {
            self.send(client, t.status(), "online", "status");
        }
        for (station, fields, snap, snow, day_rain) in &out {
            let values = Values {
                tick: &snap.tick,
                day_rain_window: *day_rain,
                snow: snow.as_ref(),
            };
            self.send(
                client,
                t.state(station.id),
                state::message(fields, &values).to_string(),
                "state",
            );
            let online = !snap.stale;
            if force || session.online.get(&station.id) != Some(&online) {
                let word = if online { "online" } else { "offline" };
                self.send(client, t.availability(station.id), word, "availability");
                session.online.insert(station.id, online);
            }
        }
        self.parts.shared.status_mut().sent(now);
    }

    /// How many stations a tick would send.
    fn sendable(&self) -> usize {
        let boards = self.parts.shared.boards();
        self.parts
            .stations
            .iter()
            .filter(|s| {
                boards
                    .get(&s.key)
                    .is_some_and(|b| !fields::advertised(b.seen()).is_empty())
            })
            .count()
    }

    fn snapshot(&self, now: DateTime<Utc>) -> Vec<(&MqttStation, Snapshot)> {
        let stale_after = self.settings().stale_after;
        let mut boards = self.parts.shared.boards();
        self.parts
            .stations
            .iter()
            .filter_map(|s| {
                let board = boards.get_mut(&s.key)?;
                Some((
                    s,
                    Snapshot {
                        seen: board.seen().clone(),
                        tick: board.take_tick(now, s.zone),
                        stale: board.is_stale(now, stale_after),
                    },
                ))
            })
            .collect()
    }

    fn send(
        &self,
        client: &AsyncClient,
        topic: String,
        payload: impl Into<Vec<u8>>,
        kind: &'static str,
    ) {
        match client.try_publish(topic, QoS::AtLeastOnce, true, payload) {
            Ok(()) => m::mqtt_published(self.id(), kind),
            Err(_) => m::mqtt_dropped(self.id(), 1),
        }
    }

    fn day_rain(&self, key: &StationKey) -> Option<f64> {
        let windows = self.parts.windows.as_ref()?;
        windows
            .resolve(key, &[DAY_RAIN])
            .ok()?
            .value(DAY_RAIN)
            .ok()?
    }

    async fn snow_totals(&self, key: &StationKey) -> Option<SnowTotals> {
        let cache = self.snow.as_ref()?.load()?;
        match cache.totals(key).await {
            Ok(totals) => totals,
            Err(e) => {
                warn!(station = %key, error = %e, "could not read the snow totals for Home Assistant");
                None
            }
        }
    }

    /// Start each station from the database: its latest reading, and today's high, low and
    /// peak gust. Best effort: a failure is logged and the figures build up from live
    /// readings instead.
    async fn seed(&self) {
        let Some(store) = self.store.as_ref().and_then(Deferred::load) else {
            return;
        };
        let now = Utc::now();
        for station in &self.parts.stations {
            let latest = store
                .latest(LatestQuery {
                    station: station.key.clone(),
                    since: now - chrono::Duration::days(SEED_LOOKBACK_DAYS),
                })
                .await;
            let midnight = start_of_day(station.zone, now);
            let high = extreme(
                &*store,
                &station.key,
                MetricKey::OutTemp,
                midnight,
                now,
                Extremum::Greatest,
            )
            .await;
            let low = extreme(
                &*store,
                &station.key,
                MetricKey::OutTemp,
                midnight,
                now,
                Extremum::Least,
            )
            .await;
            let gust = extreme(
                &*store,
                &station.key,
                MetricKey::WindSpeed,
                midnight,
                now,
                Extremum::Greatest,
            )
            .await;
            {
                let mut boards = self.parts.shared.boards();
                let board = boards.entry(station.key.clone()).or_default();
                match latest {
                    Ok(Some(reading)) => board.seed_latest(reading),
                    Ok(None) => {}
                    Err(e) => warn!(station = %station.key, error = %e,
                        "could not read the latest stored reading for Home Assistant"),
                }
                board.seed_today(local_date(station.zone, now), high, low, gust);
            }
        }
    }

    /// Say goodbye: `offline` on the status topic, then a clean disconnect.
    async fn goodbye(&self, client: &AsyncClient, events: &mut EventLoop, session: &Session) {
        if session.connected {
            self.send(client, self.settings().topics.status(), "offline", "status");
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
        }
        m::mqtt_connected(self.id(), false);
        self.parts.shared.status_mut().stopped();
    }
}

async fn extreme(
    store: &dyn Store,
    station: &StationKey,
    metric: MetricKey,
    since: DateTime<Utc>,
    until: DateTime<Utc>,
    direction: Extremum,
) -> Option<f64> {
    let query = RawExtremeQuery {
        station: station.clone(),
        metric,
        since,
        until,
        direction,
        positive_only: false,
    };
    match store.raw_extreme(query).await {
        Ok(found) => found.map(|e| e.value),
        Err(e) => {
            warn!(%station, error = %e, "could not read today's figures from the database for Home Assistant");
            None
        }
    }
}

impl Serve for Publisher {
    fn serve(self: Box<Self>, cx: Cx) -> BoxFuture<'static, Result<(), ComponentError>> {
        Box::pin(self.run(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mqtt::settings::RawSettings;
    use mw_types::Reading;

    #[tokio::test]
    async fn the_gust_waits_for_the_connection() {
        let key = StationKey::new("backyard");
        let shared = Shared::new();
        let now = Utc::now();
        let gusty = Arc::new(Reading {
            time: now,
            wind_speed: Some(18.0),
            ..Reading::default()
        });
        shared.fold(&key, &gusty, now, None);
        let calm = Arc::new(Reading {
            time: now,
            wind_speed: Some(4.0),
            ..Reading::default()
        });
        shared.fold(&key, &calm, now, None);
        let settings = MqttSettings::from_raw(RawSettings {
            host: "broker".into(),
            ..RawSettings::default()
        });
        let publisher = Publisher::new(PublisherParts {
            id: ComponentId::new("mqtt:publish").expect("valid"),
            settings: settings.clone(),
            stations: vec![MqttStation {
                key: key.clone(),
                id: 3,
                name: "Backyard".into(),
                model: "davis".into(),
                zone: None,
                page: None,
            }],
            shared: Arc::clone(&shared),
            windows: None,
            version: "test",
        });
        let (client, _events) = AsyncClient::new(client::options(&settings, "publisher", true), 8);
        let mut session = Session::default();
        publisher.tick(&client, &mut session, false).await;
        let tick = shared
            .boards()
            .get_mut(&key)
            .expect("a board")
            .take_tick(now, None);
        assert_eq!(tick.gust, Some(18.0), "the gust from while disconnected");
    }

    #[test]
    fn discovery_is_resent_when_forced_new_or_changed() {
        let mut s = Session::default();
        assert!(
            needs_discovery(&s, 3, &["out_temp"], false),
            "never announced"
        );
        s.announced.insert(3, vec!["out_temp"]);
        assert!(!needs_discovery(&s, 3, &["out_temp"], false));
        assert!(
            needs_discovery(&s, 3, &["out_temp", "rain_rate"], false),
            "a new measurement"
        );
        assert!(
            needs_discovery(&s, 3, &["out_temp"], true),
            "Home Assistant restarted"
        );
    }
}
