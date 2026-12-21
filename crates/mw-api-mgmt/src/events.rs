//! §5's live data: one SSE endpoint, several channels.
//!
//! # Why one endpoint rather than one per channel
//!
//! HTTP/1.1 caps a browser at six connections per origin, and this UI is served from a
//! Rust binary that may well be on plaintext HTTP/1.1 on a LAN -- so six is enough until
//! the operator opens a second tab. The load-bearing reason is the other one: one
//! connection means **one** reconnect path, **one** backfill path and **one** gap story,
//! instead of three that drift apart.
//!
//! # What replaces the polling
//!
//! The current system runs two three-second polling loops and the management UI must not
//! reintroduce the pattern (§5.6). So nothing on the client asks for status: component
//! state, log records and readings are pushed. The **server** observes its own component
//! set on a tick, which is not the same thing -- an in-process read of
//! [`ComponentControl::components`] costs a lock, and it happens once for every connected
//! browser rather than once per browser per three seconds.
//!
//! Two of the three channels are genuinely event-driven and need no tick at all: log
//! records arrive through [`crate::host::LogSource::tap`] on the emitting thread, and a
//! reading arrives when the station produces one.
//!
//! # Identity, resume and the gap
//!
//! Every live frame carries a monotonic `id:`. On reconnect a browser's `EventSource`
//! sends `Last-Event-ID` automatically; a client that re-creates the connection itself --
//! which the UI does, because `EventSource`'s own reconnect interval is not §5.2's
//! schedule -- passes `?last_event_id=` instead. Both are accepted, and the resume rules
//! are the same either way:
//!
//! | `last_event_id` | What the connection gets |
//! |---|---|
//! | absent | the full backfill of §5.3, then `caught_up` |
//! | known | every frame after it, then `caught_up` |
//! | evicted | a `gap`, then the full backfill, then `caught_up` |
//!
//! **Backfill frames carry no `id:`.** That is deliberate: an id is a position in the live
//! sequence, and giving a replayed snapshot a fresh one would let a client resume from a
//! point that never existed in the stream. A client's resume point therefore only ever
//! advances past frames that were actually broadcast.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use axum::response::sse::{Event, KeepAlive, Sse};
use mw_component::ComponentControl;
use tokio::sync::broadcast;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::{Stream, StreamExt as _};

use crate::admin::ConfigAdmin;
use crate::display::Vocabulary;
use crate::host::{LogEntry, LogSink, LogSource, Readings, Stream as LogStream, TrafficSource};
use crate::runtime::ComponentView;

/// The channels a connection may subscribe to.
///
/// A closed set rather than a free string: a typo in `?channels=` is a connection that
/// silently receives nothing, which is the most expensive possible way to misspell a word.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// §2.3's component state: a snapshot, then deltas.
    Components,
    /// The merged log rings of §1.8.
    Logs,
    /// The latest reading per station, for the Home tiles and §0.7 step 3.
    Readings,
    /// Requests to the public listener, for `System → Traffic`.
    ///
    /// **Not retained for resume.** A busy website would otherwise fill [`REPLAY`] with
    /// requests and evict the log and component frames a reconnecting browser needs. A
    /// connection that subscribes gets the record's own ring as a snapshot instead, on
    /// every open, resume or not.
    Traffic,
}

impl Channel {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "components" => Some(Channel::Components),
            "logs" => Some(Channel::Logs),
            "readings" => Some(Channel::Readings),
            "traffic" => Some(Channel::Traffic),
            _ => None,
        }
    }

    /// Parse a `?channels=a,b` list. An unknown name is an error rather than a silent
    /// drop, for the reason on the type.
    pub fn parse_list(list: &str) -> Result<BTreeSet<Channel>, String> {
        let mut out = BTreeSet::new();
        for part in list.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            match Channel::parse(part) {
                Some(c) => {
                    out.insert(c);
                }
                None => return Err(part.to_string()),
            }
        }
        if out.is_empty() {
            out.insert(Channel::Components);
        }
        Ok(out)
    }
}

/// What a channel change submits.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct ChannelsInput {
    /// The channels this connection should receive from now on.
    pub channels: Vec<String>,
}

/// What a channel change answers with.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct ChannelsView {
    /// The channels now in force, which is what the client asked for when it succeeded.
    pub channels: Vec<String>,
}

/// One frame on the wire.
#[derive(Debug, Clone)]
pub struct Frame {
    /// `None` on a backfill frame, for the reason in the module documentation.
    pub id: Option<u64>,
    /// The SSE `event:` field.
    pub event: &'static str,
    /// The serialised payload.
    pub data: String,
    /// Which channel it belongs to, so a connection can filter without parsing `data`.
    pub channel: Channel,
}

impl Frame {
    fn to_event(&self) -> Event {
        let mut event = Event::default().event(self.event).data(&self.data);
        if let Some(id) = self.id {
            event = event.id(id.to_string());
        }
        event
    }
}

/// How many live frames are kept for `Last-Event-ID` resume.
///
/// Sized against the thing that actually fills it: a daemon logging at a steady few
/// records a second, reconnecting on §5.2's worst case of 15 seconds plus jitter. 2,048 is
/// two orders of magnitude of headroom on that, and the `gap` path exists for the case it
/// is not -- which is the point of having an explicit one rather than a bigger buffer.
const REPLAY: usize = 2_048;

/// The §5.4 record a client gets when its resume point has been evicted.
#[derive(Debug, Clone, serde::Serialize)]
struct Gap {
    kind: &'static str,
    stream: String,
    dropped: u64,
    ts: chrono::DateTime<chrono::Utc>,
}

/// §5.3's boundary marker.
#[derive(Debug, Clone, serde::Serialize)]
struct CaughtUp {
    kind: &'static str,
    ts: chrono::DateTime<chrono::Utc>,
}

/// The first frame on every connection: who the server thinks this connection is.
#[derive(Debug, Clone, serde::Serialize)]
struct Hello {
    stream_id: String,
    generation: u64,
}

/// §5.3's component backfill: a **full snapshot**, so the client never has to reconstruct
/// state from a partial event history.
#[derive(Debug, Clone, serde::Serialize)]
struct ComponentSnapshot<'a> {
    kind: &'static str,
    generation: u64,
    components: &'a [ComponentView],
}

#[derive(Debug, Clone, serde::Serialize)]
struct ComponentDelta<'a> {
    kind: &'static str,
    generation: u64,
    component: &'a ComponentView,
}

#[derive(Debug, Clone, serde::Serialize)]
struct ComponentRemoved {
    kind: &'static str,
    generation: u64,
    id: String,
}

/// The `traffic` frames. One SSE event type with a `kind`, like `component`.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum TrafficFrame<'a> {
    Snapshot {
        entries: &'a [crate::host::TrafficEntry],
    },
    Request {
        entry: &'a crate::host::TrafficEntry,
    },
    Finished {
        id: u64,
        duration_ms: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        grpc_status: Option<u32>,
    },
    Named {
        ip: &'a str,
        host: &'a str,
    },
}

impl TrafficFrame<'_> {
    /// `None` for [`crate::host::TrafficEvent::Resync`], which is answered with a snapshot.
    fn of(event: &crate::host::TrafficEvent) -> Option<TrafficFrame<'_>> {
        use crate::host::TrafficEvent as E;
        Some(match event {
            E::Resync => return None,
            E::Request(entry) => TrafficFrame::Request { entry },
            E::Finished {
                id,
                duration_ms,
                grpc_status,
            } => TrafficFrame::Finished {
                id: *id,
                duration_ms: *duration_ms,
                grpc_status: *grpc_status,
            },
            E::Named { ip, host } => TrafficFrame::Named { ip, host },
        })
    }
}

/// The whole record as one `traffic` frame: what every open, and every catch-up after a
/// lag, sends.
fn traffic_snapshot(source: &dyn TrafficSource) -> Option<Frame> {
    let entries = source.recent();
    let data = serde_json::to_string(&TrafficFrame::Snapshot { entries: &entries }).ok()?;
    Some(Frame {
        id: None,
        event: "traffic",
        data,
        channel: Channel::Traffic,
    })
}

/// How many traffic frames a connection may fall behind before it is resent the snapshot.
const TRAFFIC_BACKLOG: usize = 512;

/// The hub: the broadcast, the replay ring, and the per-connection subscriptions.
pub struct Hub {
    tx: broadcast::Sender<Arc<Frame>>,
    /// Traffic's own broadcast. **Separate so a busy website cannot crowd [`Hub::tx`]**: on
    /// one shared channel, every connection's receiver carries the site's request rate
    /// whether it subscribed or not, and a slow one lags and loses component frames.
    traffic_tx: broadcast::Sender<Arc<Frame>>,
    replay: Mutex<VecDeque<Arc<Frame>>>,
    next_id: AtomicU64,
    /// How many frames the replay ring has evicted, for the `gap` a resume reports.
    evicted: AtomicU64,
    /// Per-connection channel subscriptions, so §5.1's in-stream change needs no reconnect.
    subscriptions: Mutex<BTreeMap<String, BTreeSet<Channel>>>,
    connections: AtomicU64,
    /// Ids handed out, ever. **Separate from `connections`, which goes down.**
    ///
    /// Deriving an id from the open-connection count means two live connections can hold
    /// the same one as soon as a third closes -- and the id keys the subscription map, so
    /// one connection's teardown would silently take the other's channels with it.
    issued: AtomicU64,
    generation: AtomicU64,
    /// Bumped when every open connection should end and reconnect.
    ///
    /// **This is what keeps a save from taking ten seconds.** An SSE response is an
    /// in-flight request that never finishes, and `mw-http`'s graceful shutdown waits for
    /// in-flight requests -- so a configuration change that restarts `http:listener`
    /// (which adding or removing a station does, by M7-1's stated cost) would wait out the
    /// whole drain deadline on a browser that is doing exactly what it was told to do, log
    /// two warnings, and refuse connections for the moment in between.
    ///
    /// So a generation change ends every stream instead. The client's answer to a stream
    /// that ends is already written and already tested: §5.2's one reconnect, a `gap` if
    /// applicable, and an `INFO` line -- because "a server restart is not an error" is the
    /// same situation seen from the other side.
    epoch: AtomicU64,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub")
            .field("connections", &self.connections.load(Ordering::Relaxed))
            .field("generation", &self.generation.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl Hub {
    /// An empty hub. Nothing is observed until [`Hub::observe`] is spawned.
    pub fn new() -> Arc<Self> {
        // The channel is bounded: a browser that stops reading must not be able to grow
        // this process's memory without limit. An overrun is a `RecvError::Lagged` on that
        // one connection, which [`connect`] turns into a `gap` -- the same record an
        // operator would see from a ring overflow, and the same sentence.
        let (tx, _) = broadcast::channel(1_024);
        let (traffic_tx, _) = broadcast::channel(TRAFFIC_BACKLOG);
        Arc::new(Hub {
            tx,
            traffic_tx,
            replay: Mutex::new(VecDeque::with_capacity(REPLAY.min(256))),
            next_id: AtomicU64::new(1),
            evicted: AtomicU64::new(0),
            subscriptions: Mutex::new(BTreeMap::new()),
            connections: AtomicU64::new(0),
            issued: AtomicU64::new(0),
            generation: AtomicU64::new(0),
            epoch: AtomicU64::new(0),
        })
    }

    /// Publish one live frame: assign it an id, keep it for resume, and broadcast it.
    fn publish(&self, event: &'static str, channel: Channel, data: String) {
        let frame = Arc::new(Frame {
            id: Some(self.next_id.fetch_add(1, Ordering::Relaxed)),
            event,
            data,
            channel,
        });
        {
            let mut ring = self.lock_replay();
            if ring.len() == REPLAY {
                ring.pop_front();
                self.evicted.fetch_add(1, Ordering::Relaxed);
            }
            ring.push_back(Arc::clone(&frame));
        }
        // An error here means nobody is connected, which is the ordinary case.
        let _ = self.tx.send(frame);
    }

    /// Broadcast a traffic frame: **not** kept for resume, no id, and on traffic's own
    /// channel. See [`Channel::Traffic`].
    fn send_traffic(&self, frame: Frame) {
        let _ = self.traffic_tx.send(Arc::new(frame));
    }

    /// Whether any open connection wants `channel`, so nothing is serialised for nobody.
    fn wanted(&self, channel: Channel) -> bool {
        self.lock_subs().values().any(|c| c.contains(&channel))
    }

    fn lock_replay(&self) -> std::sync::MutexGuard<'_, VecDeque<Arc<Frame>>> {
        self.replay
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lock_subs(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, BTreeSet<Channel>>> {
        self.subscriptions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Every retained frame strictly after `id`, or `None` if `id` has been evicted.
    fn after(&self, id: u64) -> Option<Vec<Arc<Frame>>> {
        let ring = self.lock_replay();
        let oldest = ring.front().and_then(|f| f.id)?;
        // `id + 1 < oldest` rather than `id < oldest`: resuming from exactly the frame
        // before the oldest retained one loses nothing. Saturating because `id` is
        // whatever the client put in `Last-Event-ID`, and `u64::MAX + 1` is a panic in a
        // request handler under the dev profile's overflow checks -- one the client's
        // `EventSource` would then reconnect and reproduce forever.
        if id.saturating_add(1) < oldest {
            return None;
        }
        Some(
            ring.iter()
                .filter(|f| f.id.is_some_and(|fid| fid > id))
                .cloned()
                .collect(),
        )
    }

    /// The channels one connection currently wants.
    fn channels_for(&self, stream_id: &str) -> BTreeSet<Channel> {
        self.lock_subs().get(stream_id).cloned().unwrap_or_default()
    }

    /// §5.1's in-stream change. `Err` names the channel this build does not know.
    pub fn set_channels(&self, stream_id: &str, wanted: &[String]) -> Result<Vec<String>, String> {
        let mut set = BTreeSet::new();
        for name in wanted {
            match Channel::parse(name) {
                Some(c) => {
                    set.insert(c);
                }
                None => return Err(name.clone()),
            }
        }
        let mut subs = self.lock_subs();
        if !subs.contains_key(stream_id) {
            return Err(String::new());
        }
        let names = set.iter().map(channel_name).map(String::from).collect();
        subs.insert(stream_id.to_string(), set);
        Ok(names)
    }

    /// How many connections are open, for `System → Advanced` and for a test.
    pub fn connection_count(&self) -> u64 {
        self.connections.load(Ordering::Relaxed)
    }

    /// The current epoch. A connection opened on an older one is over.
    fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Relaxed)
    }

    /// End every open stream, so the listener can drain.
    ///
    /// The frame is published **after** the bump so that every connection is woken by it
    /// and then sees that it is stale; publishing first would leave an idle connection
    /// waiting for the next heartbeat, twenty seconds away.
    pub fn close_all(&self) {
        self.epoch.fetch_add(1, Ordering::Relaxed);
        self.publish("reload", Channel::Components, "{}".to_string());
    }
}

fn channel_name(c: &Channel) -> &'static str {
    match c {
        Channel::Components => "components",
        Channel::Logs => "logs",
        Channel::Readings => "readings",
        Channel::Traffic => "traffic",
    }
}

/// The hub's own tap on the log rings.
///
/// Registered once, for the life of the process, rather than per connection: the rings
/// hand a record to every tap, so one tap per browser would mean N conversions of the same
/// record. The conversion happens once here and the fan-out is the broadcast's job.
struct Tap(Arc<Hub>);

impl LogSink for Tap {
    fn entry(&self, entry: LogEntry) {
        // Serialising on the emitting thread is deliberate: the alternative is holding an
        // `Arc<Record>` and rendering per subscriber, which does the same work N times on
        // the connection's thread instead of once here.
        if let Ok(data) = serde_json::to_string(&entry) {
            self.0.publish("log", Channel::Logs, data);
        }
    }
}

/// Everything the observation task needs, so the task owns no router state.
///
/// Four capability handles, none of them `Debug`, so the manual implementation below says
/// what is useful about it in a log line rather than deriving nothing.
pub struct Sources {
    /// The configuration, for the vocabulary a component view is rendered with.
    ///
    /// Re-read on every tick rather than cached, because D-36 puts the translation on the
    /// server: a station renamed through the API must change the name on every connected
    /// browser's badge at the next tick, and a cached vocabulary is how it would not.
    pub admin: Arc<dyn ConfigAdmin>,
    /// Component state, read on the tick.
    pub control: Arc<dyn ComponentControl>,
    /// The log rings, for the tap.
    pub logs: Arc<dyn LogSource>,
    /// The latest reading per station.
    pub readings: Arc<dyn Readings>,
    /// The public listener's request record. `None` in a build with no listener.
    pub traffic: Option<Arc<dyn TrafficSource>>,
}

impl std::fmt::Debug for Sources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sources")
            .field("generation", &self.admin.generation())
            .finish_non_exhaustive()
    }
}

/// What one rendering of the component set needs, gathered once per read.
///
/// A struct rather than four arguments threaded through three functions: the four always
/// travel together and two of them (the vocabulary and the awaited set) are derived from
/// the third.
pub struct Rendering {
    /// The vocabulary, built from the configuration.
    pub vocab: Vocabulary,
    /// Which components the newest change is still waiting on (§2.2).
    pub awaiting: crate::admin::Awaiting,
    /// The newest committed generation.
    pub generation: u64,
}

impl std::fmt::Debug for Rendering {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rendering")
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

/// The retained frames a resuming connection may be sent: its own channels, nothing else.
///
/// Separate from `connect` so it can be tested without a hub, a supervisor and a stream.
fn replayable(frames: Vec<Arc<Frame>>, channels: &BTreeSet<Channel>) -> Vec<Frame> {
    frames
        .into_iter()
        .filter(|f| channels.contains(&f.channel))
        .map(|f| (*f).clone())
        .collect()
}

/// A vocabulary and the generation it was built from.
///
/// `observe` keeps one of these across wakes. See [`Rendering::gather_cached`].
pub type VocabularyCache = Option<(u64, Vocabulary)>;

impl Rendering {
    /// Gather it, reusing a vocabulary already built for this generation.
    ///
    /// [`Self::gather`]'s configuration read is a multi-table load, and `observe` wakes on
    /// **every** supervisor publication and **every** reading -- which on a node with one
    /// two-second station is more database work per second than the polling §5.6 deleted,
    /// with or without a browser attached. The vocabulary is a pure function of the
    /// configuration, so it only has to be rebuilt when the configuration changes.
    ///
    /// **This does not weaken D-36.** Every commit stores a new generation
    /// (`admin.rs`'s `commit`), so a station renamed through the API misses the cache on
    /// the next frame and the new name reaches every connected browser exactly as before.
    /// `awaiting` is still read every time, because it moves as components converge
    /// without the generation changing.
    ///
    /// The generation is read **before** the configuration rather than after: a commit
    /// landing between the two then caches a newer vocabulary under an older generation,
    /// which misses once and corrects itself. Reading it after would cache an older
    /// vocabulary under the newer generation, and that would stick.
    pub async fn gather_cached(
        admin: &dyn ConfigAdmin,
        cache: &mut VocabularyCache,
    ) -> Result<Self, crate::ApiError> {
        let generation = admin.generation().get();
        let vocab = match cache {
            Some((cached, vocab)) if *cached == generation => vocab.clone(),
            _ => {
                let vocab = Vocabulary::new(&admin.read().await?);
                *cache = Some((generation, vocab.clone()));
                vocab
            }
        };
        Ok(Rendering {
            vocab,
            awaiting: admin.awaiting(),
            generation,
        })
    }

    /// Gather it from a [`ConfigAdmin`].
    pub async fn gather(admin: &dyn ConfigAdmin) -> Result<Self, crate::ApiError> {
        let config = admin.read().await?;
        Ok(Rendering {
            vocab: Vocabulary::new(&config),
            awaiting: admin.awaiting(),
            generation: admin.generation().get(),
        })
    }
}

/// §5.2's keep-alive interval.
///
/// A **comment frame**, which is what §5.2 specifies, and it is `axum`'s own
/// `Sse::keep_alive` that emits it -- so an idle proxy does not reap the connection and a
/// black-holed one is detected in bounded time, without this crate owning a timer. §5.1
/// also lists a `heartbeat` event among the frame types; a comment frame is the better
/// reading of the two, because a typed frame would be a log-less record in a stream whose
/// every other frame carries information.
const KEEP_ALIVE: std::time::Duration = std::time::Duration::from_secs(20);

/// Observe the process and publish what changed.
///
/// **There is no tick here, and that is the design rather than an optimisation.** W3 §3.3
/// puts one clock in the whole process and §3.2 puts every task in one table, so a loop of
/// this crate's own with an interval and a `spawn` would be a second clock and an
/// untracked task -- which `clippy.toml` refuses by name. What drives this instead is the
/// two places a change is actually committed:
///
/// * the supervisor's state publication ([`ComponentControl::changes`]), which fires at
///   the instant a component's state is committed rather than up to a tick later;
/// * the reading fan-out ([`Readings::changes`]), which fires when a reading arrives.
///
/// So the stream is strictly more current than a poll would have made it, and the process
/// gains nothing it has to account for. The one timer left in §5 is the client's
/// `Backoff` countdown over a server-supplied absolute instant, which §5.6 names as the
/// stated exception.
///
/// Awaited as a process-level future beside `supervisor.run` rather than spawned, which is
/// how this daemon already runs its other long-lived loops, and returns when `cancel`
/// resolves so that `main`'s join finishes.
pub async fn observe(
    hub: Arc<Hub>,
    sources: Sources,
    cancel: impl std::future::Future<Output = ()>,
) {
    hub.logs_tap(&sources);
    let mut previous: BTreeMap<String, ComponentView> = BTreeMap::new();
    let mut last_reading: BTreeMap<String, chrono::DateTime<chrono::Utc>> = BTreeMap::new();
    let mut vocab_cache: VocabularyCache = None;

    // Taken **once** and held: a receiver created per wait would mark the current version
    // as seen and miss the change it was created to notice.
    let mut component_changes = sources.control.changes();
    let mut reading_changes = sources.readings.changes();
    let mut traffic = sources.traffic.as_ref().map(|t| t.follow());

    // `None` from either is a build that does not publish that kind of change -- a test
    // double, or a node with no spool. The stream then serves the snapshot and the
    // `caught_up` boundary and does not follow, which is visible rather than silent.
    if component_changes.is_none() && reading_changes.is_none() && traffic.is_none() {
        tracing::info!(
            "nothing publishes live changes in this build, so the management UI's stream \
             serves its backfill and then stays quiet"
        );
        cancel.await;
        return;
    }

    let mut cancel = std::pin::pin!(cancel);
    loop {
        enum Woke {
            Components,
            Readings,
            Traffic(Box<crate::host::TrafficEvent>),
            Stop,
        }
        // `select!` over two optional receivers. The `pending` arms are what let one of
        // them be absent without a second copy of this loop.
        let woke = tokio::select! {
            () = &mut cancel => Woke::Stop,
            result = async {
                match component_changes.as_mut() {
                    Some(rx) => rx.changed().await.is_ok(),
                    None => std::future::pending().await,
                }
            } => {
                if result { Woke::Components } else { Woke::Stop }
            }
            result = async {
                match reading_changes.as_mut() {
                    Some(rx) => rx.changed().await.is_ok(),
                    None => std::future::pending().await,
                }
            } => {
                if result { Woke::Readings } else { Woke::Stop }
            }
            event = async {
                match traffic.as_mut() {
                    Some(events) => events.next().await,
                    None => std::future::pending().await,
                }
            } => {
                match event {
                    Some(event) => Woke::Traffic(Box::new(event)),
                    // The record went away, which is a listener being torn down; the rest
                    // of the stream carries on without it.
                    None => {
                        traffic = None;
                        continue;
                    }
                }
            }
        };

        match woke {
            // `close_all` before returning: an SSE response is an in-flight request, and
            // `mw_http`'s drain waits `DRAIN` for those. Without this, a process with one
            // browser attached spends its entire ten-second exit budget every time -- the
            // same failure `Hub::epoch` exists to prevent, reached by a different door.
            Woke::Stop => {
                hub.close_all();
                return;
            }
            Woke::Components => {
                let Ok(rendering) =
                    Rendering::gather_cached(sources.admin.as_ref(), &mut vocab_cache).await
                else {
                    // A configuration read that failed is a database that is unreachable,
                    // and the log already says so through the tap. Keeping the last good
                    // state on screen -- dimmed by the client, because the stream itself
                    // is still up -- beats replacing it with nothing.
                    continue;
                };
                let generation = rendering.generation;
                let before = hub.generation.swap(generation, Ordering::Relaxed);
                // A committed change restarts components, and one that moves a port restarts
                // the listener. Ending the streams here is what lets it stop; see
                // `Hub::epoch`.
                if before != 0 && before != generation {
                    hub.close_all();
                }
                let view = crate::runtime::components(
                    &sources.control.components(),
                    generation,
                    &rendering.awaiting,
                    &rendering.vocab,
                    chrono::Utc::now(),
                );
                let mut seen = BTreeSet::new();
                for component in view.components {
                    seen.insert(component.id.clone());
                    let changed = previous
                        .get(&component.id)
                        .is_none_or(|old| !same(old, &component));
                    if changed {
                        if let Ok(data) = serde_json::to_string(&ComponentDelta {
                            kind: "delta",
                            generation,
                            component: &component,
                        }) {
                            hub.publish("component", Channel::Components, data);
                        }
                        previous.insert(component.id.clone(), component);
                    }
                }
                let gone: Vec<String> = previous
                    .keys()
                    .filter(|id| !seen.contains(*id))
                    .cloned()
                    .collect();
                for id in gone {
                    previous.remove(&id);
                    if let Ok(data) = serde_json::to_string(&ComponentRemoved {
                        kind: "removed",
                        generation,
                        id,
                    }) {
                        hub.publish("component", Channel::Components, data);
                    }
                }
            }
            Woke::Traffic(event) => {
                if !hub.wanted(Channel::Traffic) {
                    continue;
                }
                let frame = match TrafficFrame::of(&event) {
                    Some(frame) => serde_json::to_string(&frame).ok().map(|data| Frame {
                        id: None,
                        event: "traffic",
                        data,
                        channel: Channel::Traffic,
                    }),
                    // This loop fell behind the record: what it missed is in the ring.
                    None => sources.traffic.as_deref().and_then(traffic_snapshot),
                };
                if let Some(frame) = frame {
                    hub.send_traffic(frame);
                }
            }
            Woke::Readings => {
                // The vocabulary, for `station_name`. Cached on the generation rather
                // than re-read: D-36 still holds, because a rename is a commit and a
                // commit is a new generation. See `gather_cached`.
                let rendering = Rendering::gather_cached(sources.admin.as_ref(), &mut vocab_cache)
                    .await
                    .ok();
                for mut reading in sources.readings.latest() {
                    let unchanged = last_reading
                        .get(&reading.station_key)
                        .is_some_and(|ts| *ts == reading.ts);
                    if unchanged {
                        continue;
                    }
                    last_reading.insert(reading.station_key.clone(), reading.ts);
                    if let Some(rendering) = &rendering {
                        reading.station_name = rendering.vocab.station_name(&reading.station_key);
                    }
                    if let Ok(data) = serde_json::to_string(&reading) {
                        hub.publish("reading", Channel::Readings, data);
                    }
                }
            }
        }
    }
}

impl Hub {
    /// Register the log tap exactly once, from [`observe`].
    fn logs_tap(self: &Arc<Self>, sources: &Sources) {
        sources
            .logs
            .tap(Arc::new(Tap(Arc::clone(self))) as Arc<dyn LogSink>);
    }
}

/// Whether two renderings of the same component say the same thing.
///
/// Compared on the **rendered** view rather than on `ComponentStatus`, because the view is
/// what the client holds: a schedule's `next_run` moving is a real change the UI shows,
/// and a counter that only counts up is not worth a frame a second on its own.
fn same(a: &ComponentView, b: &ComponentView) -> bool {
    a.state == b.state
        && a.sentence == b.sentence
        && a.applied_generation == b.applied_generation
        && a.pending == b.pending
        && a.last_error == b.last_error
        && a.notes == b.notes
        && a.degraded == b.degraded
        && a.schedule.last_run == b.schedule.last_run
        && a.schedule.last_outcome == b.schedule.last_outcome
        && a.schedule.next_run == b.schedule.next_run
        && a.counters.runs_total == b.counters.runs_total
        && a.counters.failed_total == b.counters.failed_total
}

/// Removes a connection's subscription when its stream is dropped.
///
/// A `Drop` guard rather than cleanup in the handler, because an SSE connection ends by
/// the client going away: there is no code path on the server that "finishes" it, so the
/// only reliable moment is the stream being dropped.
struct Subscription {
    hub: Arc<Hub>,
    id: String,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.hub.lock_subs().remove(&self.id);
        self.hub.connections.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Everything a request handler needs to open a connection.
///
/// A second struct rather than fields on [`crate::routes::Mgmt`] so that a hub can be
/// absent: a build or a test that does not want live data constructs the router without
/// one, and the route answers `501` rather than the process carrying a tick it never uses.
pub struct Live {
    /// The hub.
    pub hub: Arc<Hub>,
    /// The log rings, for the backfill.
    pub logs: Arc<dyn LogSource>,
    /// The latest reading per station, for the backfill.
    pub readings: Arc<dyn Readings>,
    /// The public request record, for the Traffic snapshot.
    pub traffic: Option<Arc<dyn TrafficSource>>,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live").field("hub", &self.hub).finish()
    }
}

/// The log backfill, read through [`Live`] so the hub owns no source.
pub fn log_backfill(live: &Live, stream: LogStream) -> crate::host::LogsView {
    let mut view = live.logs.read(stream, BACKFILL);
    // Newest last is what §5.3 specifies and what the ring already returns; stated here
    // because the one thing a log view cannot recover from is being handed in the wrong
    // order and told it is right.
    view.entries.sort_by_key(|e| e.ts);
    view
}

/// What one connection asked for.
#[derive(Debug, Clone)]
pub struct Request {
    /// The channels, already parsed.
    pub channels: BTreeSet<Channel>,
    /// Which log ring, for the backfill and the live filter.
    pub log_stream: LogStream,
    /// The resume point, from `Last-Event-ID` or `?last_event_id=`.
    pub last_event_id: Option<u64>,
}

/// How many log records a connection backfills. §5.3's number; the full ring is the paged
/// `GET /api/v1/logs`, which is a different question with a different shape.
const BACKFILL: usize = 500;

/// Open one connection.
///
/// The returned response is an infinite stream: the backfill, then `caught_up`, then every
/// live frame on a subscribed channel.
pub fn connect(
    live: &Live,
    control: &dyn ComponentControl,
    rendering: &Rendering,
    request: Request,
) -> Sse<impl Stream<Item = Result<Event, std::convert::Infallible>>> {
    let generation = rendering.generation;
    let hub = Arc::clone(&live.hub);
    // **Subscribed before the backfill is taken**, not after.
    //
    // A frame published between the snapshot and the subscribe would otherwise be lost --
    // and lost *silently*, because the client's `last_event_id` jumps straight over it and
    // no `gap` is emitted. The receiver buffers from this moment, so the window closes;
    // the cost is that a frame already reflected in the snapshot may arrive again, which
    // is a delta applied twice over the same value and therefore a no-op.
    let live_rx = hub.tx.subscribe();
    // Before the snapshot too, for the same reason. A request in both arrives twice; the
    // client keys rows by id and keeps one.
    let traffic_rx = hub.traffic_tx.subscribe();
    // An opaque, per-connection id. Not a secret and not a UUID: it names one open
    // connection to the client that opened it, so the one property it needs is that two
    // live connections never collide. `issued` only ever goes up, which is what gives
    // that; `connections` goes down as connections close and would not.
    hub.connections.fetch_add(1, Ordering::Relaxed);
    let stream_id = format!(
        "{:x}",
        hub.issued
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(2_654_435_761)
            ^ hub.next_id.load(Ordering::Relaxed)
    );
    hub.lock_subs()
        .insert(stream_id.clone(), request.channels.clone());
    let guard = Subscription {
        hub: Arc::clone(&hub),
        id: stream_id.clone(),
    };

    let mut prologue: Vec<Frame> = Vec::new();
    let hello = serde_json::to_string(&Hello {
        stream_id: stream_id.clone(),
        generation,
    })
    .unwrap_or_else(|_| "{}".to_string());
    prologue.push(Frame {
        id: None,
        event: "hello",
        data: hello,
        channel: Channel::Components,
    });

    // The three resume cases of the module table, in order.
    let replayed = request.last_event_id.and_then(|id| hub.after(id));
    match (request.last_event_id, replayed) {
        (Some(_), Some(frames)) => {
            // Filtered, like `backfill` below and like the live tail. Without this a page
            // holding a `components`-only connection is handed every retained `log` and
            // `reading` frame on each reconnect -- data it did not ask for, and a prologue
            // that grows with the busiest channel rather than with its own.
            prologue.extend(replayable(frames, &request.channels));
        }
        (Some(_), None) => {
            // The resume point is gone. Say so, then start again -- in that order, so the
            // hole is reported before the data that follows it rather than inferred from a
            // jump in the ids.
            let dropped = hub.evicted.load(Ordering::Relaxed);
            prologue.push(gap_frame("live", dropped));
            prologue.extend(backfill(live, control, rendering, &request));
        }
        (None, _) => {
            prologue.extend(backfill(live, control, rendering, &request));
        }
    }

    // Every open, resume or not: traffic frames are not in the replay ring (see
    // `Channel::Traffic`), so the snapshot is the only way a reconnect catches up.
    if request.channels.contains(&Channel::Traffic) {
        if let Some(frame) = live.traffic.as_deref().and_then(traffic_snapshot) {
            prologue.push(frame);
        }
    }

    prologue.push(Frame {
        id: None,
        event: "caught_up",
        data: serde_json::to_string(&CaughtUp {
            kind: "caught_up",
            ts: chrono::Utc::now(),
        })
        .unwrap_or_else(|_| "{}".to_string()),
        channel: Channel::Components,
    });

    let traffic_source = live.traffic.clone();
    enum Tail {
        Hub(Result<Arc<Frame>, BroadcastStreamRecvError>),
        Traffic(Result<Arc<Frame>, BroadcastStreamRecvError>),
    }
    let live = BroadcastStream::new(live_rx)
        .map(Tail::Hub)
        .merge(BroadcastStream::new(traffic_rx).map(Tail::Traffic));
    let hub_for_filter = Arc::clone(&hub);
    let hub_for_filter2 = Arc::clone(&hub);
    let id_for_filter = stream_id;
    let opened_at_epoch = hub.epoch();
    // `take_while` rather than a check inside `filter_map`: the stream has to **end**, not
    // merely stop yielding, or the response stays in flight and the drain still waits.
    let tail = live
        .take_while(move |_| hub_for_filter.epoch() == opened_at_epoch)
        .filter_map(move |item| {
            // Hold the guard inside the stream so the subscription outlives exactly the
            // connection.
            let _ = &guard;
            let wants = |c: Channel| hub_for_filter2.channels_for(&id_for_filter).contains(&c);
            match item {
                Tail::Hub(Ok(frame)) | Tail::Traffic(Ok(frame)) => {
                    wants(frame.channel).then(|| Ok(frame.to_event()))
                }
                // §5.4 again, from the other direction: this browser could not keep up. The
                // same record and the same sentence as a ring overflow, because to the
                // operator it is the same fact.
                Tail::Hub(Err(BroadcastStreamRecvError::Lagged(n))) => {
                    Some(Ok(gap_frame("live", n).to_event()))
                }
                // Behind on traffic only: the record still holds what was missed, so the
                // catch-up is a fresh snapshot rather than a gap in somebody's log.
                Tail::Traffic(Err(BroadcastStreamRecvError::Lagged(_))) => {
                    if !wants(Channel::Traffic) {
                        return None;
                    }
                    traffic_source
                        .as_deref()
                        .and_then(traffic_snapshot)
                        .map(|f| Ok(f.to_event()))
                }
            }
        });

    let head = tokio_stream::iter(
        prologue
            .into_iter()
            .map(|f| Ok(f.to_event()))
            .collect::<Vec<_>>(),
    );

    Sse::new(head.chain(tail)).keep_alive(KeepAlive::new().interval(KEEP_ALIVE))
}

fn gap_frame(stream: &str, dropped: u64) -> Frame {
    Frame {
        id: None,
        event: "gap",
        data: serde_json::to_string(&Gap {
            kind: "gap",
            stream: stream.to_string(),
            dropped,
            ts: chrono::Utc::now(),
        })
        .unwrap_or_else(|_| "{}".to_string()),
        channel: Channel::Logs,
    }
}

/// §5.3's backfill: the component snapshot, then the log ring's current contents.
fn backfill(
    live: &Live,
    control: &dyn ComponentControl,
    rendering: &Rendering,
    request: &Request,
) -> Vec<Frame> {
    let generation = rendering.generation;
    let mut out = Vec::new();
    if request.channels.contains(&Channel::Components) {
        let view = crate::runtime::components(
            &control.components(),
            generation,
            &rendering.awaiting,
            &rendering.vocab,
            chrono::Utc::now(),
        );
        if let Ok(data) = serde_json::to_string(&ComponentSnapshot {
            kind: "snapshot",
            generation,
            components: &view.components,
        }) {
            out.push(Frame {
                id: None,
                event: "component",
                data,
                channel: Channel::Components,
            });
        }
    }
    if request.channels.contains(&Channel::Readings) {
        // Without this, every page load shows "no readings yet" on the Home tiles and on
        // §0.7 step 3 until the *next* reading arrives -- up to a station's whole poll
        // interval of looking at a blank panel, which is exactly the "is this working?"
        // question §2 exists to answer.
        for mut reading in live.readings.latest() {
            reading.station_name = rendering.vocab.station_name(&reading.station_key);
            if let Ok(data) = serde_json::to_string(&reading) {
                out.push(Frame {
                    id: None,
                    event: "reading",
                    data,
                    channel: Channel::Readings,
                });
            }
        }
    }
    if request.channels.contains(&Channel::Logs) {
        let logs = log_backfill(live, request.log_stream);
        if logs.dropped > 0 {
            out.push(gap_frame(log_stream_name(request.log_stream), logs.dropped));
        }
        for entry in logs.entries {
            if let Ok(data) = serde_json::to_string(&entry) {
                out.push(Frame {
                    id: None,
                    event: "log",
                    data,
                    channel: Channel::Logs,
                });
            }
        }
    }
    out
}

fn log_stream_name(stream: LogStream) -> &'static str {
    match stream {
        LogStream::App => "app",
        LogStream::Access => "access",
        LogStream::Both => "both",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A resuming connection is sent its own channels and nothing else.
    ///
    /// The resume path used to push **every** retained frame into the prologue, unlike the
    /// backfill and the live tail, which both filter. Every page holds a
    /// `components`-only connection, so each reconnect handed it the whole retained log --
    /// records the client's own `log` listener then appended to its buffer.
    #[test]
    fn a_resume_replays_only_the_channels_it_asked_for() {
        let frame = |id: u64, channel: Channel| {
            Arc::new(Frame {
                id: Some(id),
                event: "x",
                data: String::new(),
                channel,
            })
        };
        let retained = vec![
            frame(1, Channel::Components),
            frame(2, Channel::Logs),
            frame(3, Channel::Readings),
            frame(4, Channel::Components),
        ];

        let only_components = replayable(retained.clone(), &BTreeSet::from([Channel::Components]));
        assert_eq!(
            only_components
                .iter()
                .map(|f| f.id.expect("a retained frame has an id"))
                .collect::<Vec<_>>(),
            vec![1, 4]
        );

        // And a connection that did ask for logs still gets them.
        let with_logs = replayable(
            retained,
            &BTreeSet::from([Channel::Components, Channel::Logs]),
        );
        assert_eq!(with_logs.len(), 3);
    }

    /// Traffic frames go out live but never into the resume ring, and only while someone
    /// is subscribed.
    #[test]
    fn traffic_is_unretained_and_only_wanted_when_subscribed() {
        let hub = Hub::new();
        assert!(!hub.wanted(Channel::Traffic));
        hub.lock_subs().insert(
            "a".into(),
            BTreeSet::from([Channel::Components, Channel::Traffic]),
        );
        assert!(hub.wanted(Channel::Traffic));

        let mut main = hub.tx.subscribe();
        let mut rx = hub.traffic_tx.subscribe();
        hub.send_traffic(Frame {
            id: None,
            event: "traffic",
            data: "{}".into(),
            channel: Channel::Traffic,
        });
        let frame = rx.try_recv().expect("broadcast");
        assert_eq!(frame.id, None);
        assert_eq!(frame.channel, Channel::Traffic);
        assert!(hub.lock_replay().is_empty(), "not kept for resume");
        assert!(
            main.try_recv().is_err(),
            "not on the shared channel every connection reads"
        );
        assert!(Channel::parse_list("components,traffic").is_ok());
    }

    #[test]
    fn traffic_frames_have_the_shape_the_page_reads() {
        use crate::host::{TrafficEntry, TrafficEvent, TrafficKind};
        let entry = TrafficEntry {
            id: 7,
            ts: chrono::DateTime::from_timestamp(1_766_300_000, 0).expect("a time"),
            ip: "198.51.100.7".into(),
            via: Some("10.42.0.17".into()),
            host: None,
            kind: TrafficKind::Grpc,
            method: "POST".into(),
            path: "/modernweather.data.v2.WeatherData/GetSite".into(),
            status: 200,
            grpc_status: None,
            duration_ms: None,
            site: None,
            user_agent: None,
        };
        let json = |f: Option<TrafficFrame<'_>>| {
            serde_json::to_value(f.expect("a frame")).expect("serialises")
        };
        assert!(
            TrafficFrame::of(&TrafficEvent::Resync).is_none(),
            "answered with a snapshot"
        );
        let request = json(TrafficFrame::of(&TrafficEvent::Request(entry.clone())));
        assert_eq!(request["kind"], "request");
        assert_eq!(request["entry"]["kind"], "grpc");
        assert_eq!(request["entry"]["via"], "10.42.0.17");
        assert!(request["entry"].get("duration_ms").is_none());

        let snapshot = json(Some(TrafficFrame::Snapshot {
            entries: std::slice::from_ref(&entry),
        }));

        struct One(TrafficEntry);
        impl TrafficSource for One {
            fn recent(&self) -> Vec<TrafficEntry> {
                vec![self.0.clone()]
            }
            fn follow(
                &self,
            ) -> std::pin::Pin<Box<dyn tokio_stream::Stream<Item = TrafficEvent> + Send>>
            {
                Box::pin(tokio_stream::empty())
            }
        }
        let frame = traffic_snapshot(&One(entry)).expect("a snapshot frame");
        assert_eq!(
            (frame.event, frame.channel, frame.id),
            ("traffic", Channel::Traffic, None)
        );
        assert!(frame.data.contains(r#""kind":"snapshot""#));
        assert_eq!(snapshot["kind"], "snapshot");
        assert_eq!(snapshot["entries"][0]["id"], 7);

        let finished = json(TrafficFrame::of(&TrafficEvent::Finished {
            id: 7,
            duration_ms: 12,
            grpc_status: Some(0),
        }));
        assert_eq!(
            finished,
            serde_json::json!({"kind": "finished", "id": 7, "duration_ms": 12, "grpc_status": 0})
        );

        let named = json(TrafficFrame::of(&TrafficEvent::Named {
            ip: "198.51.100.7".into(),
            host: "wx-bot.example.net".into(),
        }));
        assert_eq!(
            named,
            serde_json::json!({"kind": "named", "ip": "198.51.100.7", "host": "wx-bot.example.net"})
        );
    }

    #[test]
    fn an_unknown_channel_is_an_error_rather_than_a_silent_drop() {
        assert!(Channel::parse_list("components,logs").is_ok());
        assert_eq!(Channel::parse_list("components,logz").unwrap_err(), "logz");
    }

    /// An empty list is `components`, which is what every page needs: a connection that
    /// asked for nothing is a client bug, and answering it with no frames at all makes the
    /// bug look like a server that stopped.
    #[test]
    fn an_empty_channel_list_is_components() {
        let parsed = Channel::parse_list("").expect("empty parses");
        assert_eq!(
            parsed.into_iter().collect::<Vec<_>>(),
            vec![Channel::Components]
        );
    }

    /// The resume contract: a retained id replays what follows it, and an evicted one is
    /// `None` so the caller emits a gap instead of silently starting from the ring's
    /// oldest frame -- which would look like a successful resume that lost records.
    #[test]
    fn a_resume_point_is_either_replayed_or_reported_as_a_gap() {
        let hub = Hub::new();
        for i in 0..5u64 {
            hub.publish("log", Channel::Logs, format!("{{\"n\":{i}}}"));
        }
        let after = hub.after(2).expect("id 2 is retained");
        assert_eq!(after.len(), 3, "ids 3, 4 and 5 follow id 2");
        assert_eq!(after[0].id, Some(3));

        // Evict everything, then a resume from the start must be a gap.
        for i in 0..REPLAY as u64 {
            hub.publish("log", Channel::Logs, format!("{{\"n\":{i}}}"));
        }
        assert!(hub.after(1).is_none(), "id 1 has been evicted");
    }

    /// Backfill frames carry no id, so a client's resume point never advances past a frame
    /// that was not broadcast.
    #[test]
    fn a_published_frame_has_an_id_and_a_backfill_frame_does_not() {
        let hub = Hub::new();
        hub.publish("log", Channel::Logs, "{}".to_string());
        assert_eq!(hub.lock_replay().front().and_then(|f| f.id), Some(1));
        assert_eq!(gap_frame("app", 3).id, None);
    }

    /// §5.1's in-stream change refuses a channel this build does not know rather than
    /// quietly narrowing the subscription, and refuses an unknown connection rather than
    /// creating one -- a `POST` naming a stream that does not exist is a stale client.
    #[test]
    fn setting_channels_refuses_an_unknown_name_and_an_unknown_connection() {
        let hub = Hub::new();
        hub.lock_subs()
            .insert("abc".to_string(), BTreeSet::from([Channel::Components]));
        assert_eq!(
            hub.set_channels("abc", &["components".into(), "logs".into()])
                .expect("both are known"),
            vec!["components".to_string(), "logs".to_string()]
        );
        assert_eq!(
            hub.set_channels("abc", &["nope".into()]).unwrap_err(),
            "nope"
        );
        assert_eq!(
            hub.set_channels("missing", &["logs".into()]).unwrap_err(),
            ""
        );
    }

    /// The delta filter: a component whose counters merely counted up is not a frame, and
    /// one whose state or sentence changed is.
    #[test]
    fn only_a_visible_change_is_a_frame() {
        let a = view("running", "Running.", 7, 0);
        let mut b = a.clone();
        assert!(same(&a, &b));
        b.counters.lagged_total += 1;
        assert!(
            same(&a, &b),
            "a counter the UI does not render is not a change"
        );
        b.sentence = "Running, but forecasts aren't available.".to_string();
        assert!(!same(&a, &b));
    }

    fn view(state: &str, sentence: &str, generation: u64, failed: u64) -> ComponentView {
        ComponentView {
            id: "wu:backyard".to_string(),
            display: crate::display::Display {
                name: "Weather Underground".to_string(),
                qualifier: Some("Backyard".to_string()),
                section: crate::display::Section::Share,
                href: "/share/weather-underground".to_string(),
            },
            state: state.to_string(),
            badge: crate::display::Badge {
                label: "Running".to_string(),
                tone: "success".to_string(),
            },
            sentence: sentence.to_string(),
            waiting_on: Vec::new(),
            degraded: Vec::new(),
            since: chrono::Utc::now(),
            retry_at: None,
            applied_generation: generation,
            pending: false,
            schedule: crate::runtime::ScheduleView {
                kind: "every".to_string(),
                sentence: None,
                period_s: Some(60),
                last_run: None,
                last_outcome: None,
                next_run: None,
            },
            last_error: None,
            counters: crate::runtime::CountersView {
                runs_total: 1,
                failed_total: failed,
                skipped_total: 0,
                deadline_exceeded_total: 0,
                misfired_total: 0,
                restart_total: 0,
                lagged_total: 0,
                stop_timeout_total: 0,
            },
            notes: Vec::new(),
        }
    }
}
