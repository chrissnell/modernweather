//! The public listener's request record, for the management UI's Traffic page.
//!
//! ```text
//!   request ──▶ [ Traffic ] ──▶ Dispatch ──▶ a route table, which tags the response
//!                   │                         with its owner (`RouteOwner`)
//!                   └── on the body's drop: one `Entry` into the ring and the broadcast
//! ```
//!
//! **What is recorded is decided by who answered, not by the path.** Every mounted table
//! tags its responses with its owner (`mount::build`), so the website, the data APIs and
//! the station uploads are told apart by the component that served them rather than by a
//! path list that would drift from the route tables. Uploads (`station:*`, `ingest:*`) and
//! the listener's own `/healthz` are not recorded.
//!
//! **Nothing here is on the request's critical path beyond a ring push.** The visitor's
//! name is looked up afterwards by [`Recorder::resolve`], a process-level future, and
//! reaches the page as a patch ([`Event::Named`]).
//!
//! **The address is for display only.** [`client_addr`] believes a forwarding header from
//! a private peer (a tunnel, a reverse proxy, an ingress), which is the right call for
//! showing an operator who is visiting and the wrong one for anything that decides access.
//! Nothing else reads it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::convert::Infallible;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime};

use axum::body::{Body, Bytes};
use axum::extract::ConnectInfo;
use http::{header, HeaderMap, Request, Response};
use http_body::{Frame, SizeHint};
use tokio::sync::{broadcast, mpsc};
use tower::{Layer, Service};

use crate::socket::PeerCerts;

/// How many requests the ring keeps: what the page shows on open.
pub const CAPACITY: usize = 500;

/// How many lookups may be in flight at once.
const LOOKUPS_IN_FLIGHT: usize = 32;

/// How many addresses may wait for a lookup. Full means the row stays unnamed.
const LOOKUP_QUEUE: usize = 256;

/// One lookup's budget, after which the address is cached as nameless.
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(2);

/// How long a name is believed.
const NAME_TTL: Duration = Duration::from_secs(60 * 60);

/// How long "no name" is believed: shorter, because a timeout is also cached as one.
const MISS_TTL: Duration = Duration::from_secs(10 * 60);

/// How many addresses the name cache holds.
const NAME_CACHE: usize = 4_096;

/// The longest `User-Agent` kept.
const USER_AGENT_MAX: usize = 200;

/// The longest path kept. A URI may be ~64 KB and anyone can send one; 500 of those in the
/// ring, copied into every snapshot, is memory a small host does not have.
const PATH_MAX: usize = 512;

/// The longest `Host` kept: the longest a DNS name can be.
const SITE_MAX: usize = 253;

/// At most `max` characters of `s`, with an ellipsis when it was cut.
fn clip(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        None => s.to_string(),
        Some((end, _)) => format!("{}…", &s[..end]),
    }
}

/// The response extension a mounted table stamps: which component answered.
#[derive(Debug, Clone)]
pub(crate) struct RouteOwner(pub(crate) Arc<str>);

/// What kind of traffic a request was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A page, an asset, or a path nothing claimed.
    Web,
    /// The REST data APIs: `/data/v2/…` and the legacy paths.
    Rest,
    /// A gRPC call to a read service.
    Grpc,
}

/// One request.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Increasing, so a patch can name the row.
    pub id: u64,
    /// When the request arrived.
    pub time: SystemTime,
    /// The visitor, after [`client_addr`].
    pub ip: IpAddr,
    /// The peer the connection came from, when it is not [`Entry::ip`].
    pub via: Option<IpAddr>,
    /// The visitor's name, once looked up.
    pub host: Option<Arc<str>>,
    /// What kind of request.
    pub kind: Kind,
    /// The HTTP method.
    pub method: String,
    /// The path, **without the query string**, which can carry an API key.
    pub path: String,
    /// The HTTP status.
    pub status: u16,
    /// gRPC's own status, from the trailers or a trailers-only response.
    pub grpc_status: Option<u32>,
    /// `None` while the response is still streaming.
    pub duration_ms: Option<u64>,
    /// The `Host` the request named.
    pub site: Option<String>,
    /// The client's `User-Agent`, truncated.
    pub user_agent: Option<String>,
}

/// What the recorder broadcasts.
#[derive(Debug, Clone)]
pub enum Event {
    /// A new row. A streaming response arrives with no duration and is finished later.
    Request(Entry),
    /// A streaming response ended.
    Finished {
        /// The row.
        id: u64,
        /// How long it was open.
        duration_ms: u64,
        /// gRPC's status, if the trailers carried one.
        grpc_status: Option<u32>,
    },
    /// An address now has a name; every row from it should show it.
    Named {
        /// The address.
        ip: IpAddr,
        /// Its name.
        host: Arc<str>,
    },
}

/// A reverse lookup, so the resolver loop can be tested without a network.
pub trait ReverseLookup: Send + Sync {
    /// The name for `ip`, or `None`.
    fn reverse(&self, ip: IpAddr) -> Pin<Box<dyn Future<Output = Option<String>> + Send + '_>>;
}

/// No resolver: every address is nameless. What runs where the system has no resolver
/// configuration, so addresses still leave the pending set and are cached as misses.
#[derive(Debug, Clone, Copy)]
pub struct NoLookup;

impl ReverseLookup for NoLookup {
    fn reverse(&self, _ip: IpAddr) -> Pin<Box<dyn Future<Output = Option<String>> + Send + '_>> {
        Box::pin(std::future::ready(None))
    }
}

/// The system's resolver, as configured in `/etc/resolv.conf`.
pub struct SystemLookup(hickory_resolver::TokioResolver);

impl std::fmt::Debug for SystemLookup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SystemLookup")
    }
}

impl SystemLookup {
    /// Read the system configuration. Fails where there is none to read.
    pub fn new() -> Result<Self, hickory_resolver::net::NetError> {
        let mut builder = hickory_resolver::TokioResolver::builder_tokio()?;
        // One attempt within our own budget: a lookup that has not answered in two seconds
        // is not going to, and a second attempt is a slot held for nothing.
        builder.options_mut().timeout = LOOKUP_TIMEOUT;
        builder.options_mut().attempts = 1;
        Ok(Self(builder.build()?))
    }
}

impl ReverseLookup for SystemLookup {
    fn reverse(&self, ip: IpAddr) -> Pin<Box<dyn Future<Output = Option<String>> + Send + '_>> {
        Box::pin(async move {
            let lookup = self
                .0
                .reverse_lookup(hickory_resolver::proto::rr::Name::from(ip))
                .await
                .ok()?;
            lookup
                .answers()
                .iter()
                .find_map(|record| match &record.data {
                    hickory_resolver::proto::rr::RData::PTR(ptr) => {
                        let name = ptr.to_utf8();
                        let name = name.trim_end_matches('.');
                        (!name.is_empty()).then(|| name.to_string())
                    }
                    _ => None,
                })
        })
    }
}

#[derive(Debug)]
struct Cached {
    host: Option<Arc<str>>,
    until: Instant,
}

#[derive(Debug, Default)]
struct Names {
    cache: HashMap<IpAddr, Cached>,
    /// Queued or in flight, so a busy visitor is looked up once.
    pending: HashSet<IpAddr>,
}

/// One reverse lookup in flight: the address and what it found.
type Lookup<'a> = Pin<Box<dyn Future<Output = (IpAddr, Option<String>)> + Send + 'a>>;

/// The ring, the broadcast and the name cache.
#[derive(Debug)]
pub struct Recorder {
    ring: Mutex<VecDeque<Entry>>,
    tx: broadcast::Sender<Event>,
    next_id: AtomicU64,
    names: Mutex<Names>,
    lookups: mpsc::Sender<IpAddr>,
    queue: Mutex<Option<mpsc::Receiver<IpAddr>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Recorder {
    /// An empty recorder. Names are looked up only once [`Recorder::resolve`] runs.
    pub fn new() -> Arc<Self> {
        let (tx, _) = broadcast::channel(1_024);
        let (lookups, queue) = mpsc::channel(LOOKUP_QUEUE);
        Arc::new(Self {
            ring: Mutex::new(VecDeque::with_capacity(CAPACITY)),
            tx,
            next_id: AtomicU64::new(1),
            names: Mutex::new(Names::default()),
            lookups,
            queue: Mutex::new(Some(queue)),
        })
    }

    /// The ring, oldest first.
    pub fn recent(&self) -> Vec<Entry> {
        lock(&self.ring).iter().cloned().collect()
    }

    /// Every event from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }

    fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// A cached name for `ip`, without queueing anything.
    fn cached_name(&self, ip: IpAddr) -> Option<Arc<str>> {
        let names = lock(&self.names);
        names
            .cache
            .get(&ip)
            .filter(|c| c.until > Instant::now())
            .and_then(|c| c.host.clone())
    }

    /// A cached name for `ip`, or queue a lookup for it.
    fn name_for(&self, ip: IpAddr) -> Option<Arc<str>> {
        if is_private(ip) {
            return None;
        }
        let mut names = lock(&self.names);
        if let Some(cached) = names.cache.get(&ip) {
            if cached.until > Instant::now() {
                return cached.host.clone();
            }
        }
        if names.pending.insert(ip) && self.lookups.try_send(ip).is_err() {
            // Full, or nothing is resolving: the row stays unnamed, and the next request
            // from this address tries again.
            names.pending.remove(&ip);
        }
        None
    }

    fn push(&self, entry: Entry) {
        {
            let mut ring = lock(&self.ring);
            if ring.len() == CAPACITY {
                ring.pop_front();
            }
            ring.push_back(entry.clone());
        }
        let _ = self.tx.send(Event::Request(entry));
    }

    fn finish(&self, id: u64, duration_ms: u64, grpc_status: Option<u32>) {
        if let Some(entry) = lock(&self.ring).iter_mut().rev().find(|e| e.id == id) {
            entry.duration_ms = Some(duration_ms);
            if grpc_status.is_some() {
                entry.grpc_status = grpc_status;
            }
        }
        let _ = self.tx.send(Event::Finished {
            id,
            duration_ms,
            grpc_status,
        });
    }

    fn named(&self, ip: IpAddr, host: Option<String>) {
        let host: Option<Arc<str>> = host.map(Arc::from);
        {
            let mut names = lock(&self.names);
            names.pending.remove(&ip);
            let now = Instant::now();
            if names.cache.len() >= NAME_CACHE {
                names.cache.retain(|_, c| c.until > now);
            }
            if names.cache.len() >= NAME_CACHE {
                // Still full of live entries: drop the oldest tenth in one pass, so the
                // scan happens once per few hundred inserts rather than on every one.
                let mut untils: Vec<Instant> = names.cache.values().map(|c| c.until).collect();
                let cut = NAME_CACHE / 10;
                let (_, cutoff, _) = untils.select_nth_unstable(cut);
                let cutoff = *cutoff;
                names.cache.retain(|_, c| c.until > cutoff);
            }
            let ttl = if host.is_some() { NAME_TTL } else { MISS_TTL };
            names.cache.insert(
                ip,
                Cached {
                    host: host.clone(),
                    until: now + ttl,
                },
            );
        }
        let Some(host) = host else { return };
        for entry in lock(&self.ring).iter_mut().filter(|e| e.ip == ip) {
            entry.host = Some(Arc::clone(&host));
        }
        let _ = self.tx.send(Event::Named { ip, host });
    }

    /// Look up queued addresses until `cancel` resolves.
    ///
    /// A process-level future rather than a task, like the management UI's `observe`:
    /// `clippy.toml` keeps spawning to `mw_supervisor::task`. The in-flight lookups are
    /// polled here directly, at most [`LOOKUPS_IN_FLIGHT`] of them. Runs once; a second call
    /// finds the queue taken and only waits for `cancel`.
    pub async fn resolve(
        self: Arc<Self>,
        lookup: impl ReverseLookup,
        cancel: impl Future<Output = ()>,
    ) {
        let Some(mut queue) = lock(&self.queue).take() else {
            cancel.await;
            return;
        };
        let lookup = &lookup;
        let one = |ip: IpAddr| async move {
            let host = tokio::time::timeout(LOOKUP_TIMEOUT, lookup.reverse(ip))
                .await
                .ok()
                .flatten();
            (ip, host)
        };
        let mut in_flight: Vec<Lookup<'_>> = Vec::new();
        let mut cancel = std::pin::pin!(cancel);
        let mut closed = false;
        std::future::poll_fn(|cx| {
            if cancel.as_mut().poll(cx).is_ready() {
                return Poll::Ready(());
            }
            // Until neither side makes progress: a finished lookup frees a slot that a queued
            // address can take, and that address's receive has to be polled to register.
            loop {
                let mut progressed = false;
                while !closed && in_flight.len() < LOOKUPS_IN_FLIGHT {
                    match queue.poll_recv(cx) {
                        Poll::Ready(Some(ip)) => {
                            in_flight.push(Box::pin(one(ip)));
                            progressed = true;
                        }
                        Poll::Ready(None) => closed = true,
                        Poll::Pending => break,
                    }
                }
                let mut i = 0;
                while i < in_flight.len() {
                    if let Poll::Ready((ip, host)) = in_flight[i].as_mut().poll(cx) {
                        drop(in_flight.swap_remove(i));
                        self.named(ip, host);
                        progressed = true;
                    } else {
                        i += 1;
                    }
                }
                if closed && in_flight.is_empty() {
                    return Poll::Ready(());
                }
                if !progressed {
                    return Poll::Pending;
                }
            }
        })
        .await;
    }
}

/// Whether `ip` is loopback, private, CGNAT, link-local or ULA: a peer on the operator's
/// own network, which is where a tunnel or a reverse proxy is.
pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
        }
    }
}

/// An address as a proxy writes one: bare, `a.b.c.d:port`, `[v6]` or `[v6]:port`, and an
/// IPv4-mapped IPv6 address as plain IPv4.
fn parse_ip(s: &str) -> Option<IpAddr> {
    let s = s.trim();
    let ip = s.parse::<IpAddr>().ok().or_else(|| {
        if let Some(rest) = s.strip_prefix('[') {
            return rest.split(']').next()?.parse().ok();
        }
        // One colon is `v4:port`; more is a bare IPv6 address, which already failed.
        let (host, port) = s.rsplit_once(':')?;
        (!host.contains(':') && port.parse::<u16>().is_ok())
            .then(|| host.parse().ok())
            .flatten()
    })?;
    Some(ip.to_canonical())
}

fn header_ip(headers: &HeaderMap, name: &str) -> Option<IpAddr> {
    parse_ip(headers.get(name)?.to_str().ok()?)
}

/// The visitor's address: the peer, unless the peer is private and names one.
///
/// `CF-Connecting-IP` (Cloudflare, tunnel included), then `True-Client-IP`, then the
/// right-most public entry of `X-Forwarded-For` (the one the nearest proxy of ours saw,
/// which a client cannot forge by prepending), then `X-Real-IP`. From a public peer every
/// one of these is ignored.
///
/// **Only as honest as the proxy in front.** Cloudflare overwrites `CF-Connecting-IP`, so
/// behind it the address is the visitor's. Behind a proxy that passes those headers through
/// untouched (an nginx or Traefik ingress with no Cloudflare), a visitor can send its own
/// `CF-Connecting-IP` and be shown as anyone. That is acceptable for a display; it is why
/// nothing else may read this address.
pub fn client_addr(peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    // A dual-stack socket reports IPv4 visitors as `::ffff:a.b.c.d`; shown and looked up as
    // IPv4, or no IPv4 visitor would ever be named.
    let peer = peer.to_canonical();
    if !is_private(peer) {
        return peer;
    }
    header_ip(headers, "cf-connecting-ip")
        .or_else(|| header_ip(headers, "true-client-ip"))
        .or_else(|| {
            headers
                .get_all("x-forwarded-for")
                .iter()
                .filter_map(|v| v.to_str().ok())
                .flat_map(|v| v.split(','))
                .filter_map(parse_ip)
                .rfind(|ip| !is_private(*ip))
        })
        .or_else(|| header_ip(headers, "x-real-ip"))
        .unwrap_or(peer)
}

/// What a response's owner makes it, or `None` for traffic the page does not show.
fn classify(owner: Option<&str>, grpc: bool) -> Option<Kind> {
    match owner {
        Some(o)
            if o == "http:listener" || o.starts_with("station:") || o.starts_with("ingest:") =>
        {
            None
        }
        _ if grpc => Some(Kind::Grpc),
        Some(o) if o.starts_with("api:") => Some(Kind::Rest),
        _ => Some(Kind::Web),
    }
}

/// gRPC, gRPC-web (`application/grpc-web…`), or Connect, which names itself in a header on
/// a `POST` and with `connect=v1` in the query of a `GET`.
fn is_grpc(headers: &HeaderMap, query: Option<&str>) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("application/grpc"))
        || headers.contains_key("connect-protocol-version")
        || query.is_some_and(|q| q.split('&').any(|p| p == "connect=v1"))
}

fn grpc_status(headers: &HeaderMap) -> Option<u32> {
    headers.get("grpc-status")?.to_str().ok()?.parse().ok()
}

fn peer_of<B>(req: &Request<B>) -> Option<IpAddr> {
    let ext = req.extensions();
    ext.get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
        .or_else(|| {
            ext.get::<ConnectInfo<PeerCerts>>()
                .map(|c| c.0.remote().ip())
        })
}

/// The layer [`crate::Mount::router`] installs.
#[derive(Debug, Clone)]
pub struct TrafficLayer(pub(crate) Arc<Recorder>);

impl<S> Layer<S> for TrafficLayer {
    type Service = Traffic<S>;
    fn layer(&self, inner: S) -> Self::Service {
        Traffic {
            inner,
            recorder: Arc::clone(&self.0),
        }
    }
}

/// See [`TrafficLayer`].
#[derive(Debug, Clone)]
pub struct Traffic<S> {
    inner: S,
    recorder: Arc<Recorder>,
}

/// What the request said, kept until the response says who answered.
struct Seen {
    start: Instant,
    time: SystemTime,
    peer: Option<IpAddr>,
    ip: Option<IpAddr>,
    method: String,
    path: String,
    site: Option<String>,
    user_agent: Option<String>,
    grpc: bool,
}

impl<S> Service<Request<Body>> for Traffic<S>
where
    S: Service<Request<Body>, Response = Response<Body>, Error = Infallible> + Send + 'static,
    S::Future: Send + 'static,
{
    type Response = Response<Body>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response<Body>, Infallible>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request<Body>) -> Self::Future {
        let peer = peer_of(&req).map(|p| p.to_canonical());
        let headers = req.headers();
        let seen = Seen {
            start: Instant::now(),
            time: SystemTime::now(),
            peer,
            ip: peer.map(|p| client_addr(p, headers)),
            method: req.method().as_str().to_string(),
            path: clip(req.uri().path(), PATH_MAX),
            site: {
                let host = crate::host::of_request(req.uri(), headers);
                (!host.is_empty()).then(|| clip(&host, SITE_MAX))
            },
            user_agent: headers
                .get(header::USER_AGENT)
                .and_then(|v| v.to_str().ok())
                .map(|ua| ua.chars().take(USER_AGENT_MAX).collect()),
            grpc: is_grpc(headers, req.uri().query()),
        };
        let recorder = Arc::clone(&self.recorder);
        let fut = self.inner.call(req);
        Box::pin(async move {
            let res = fut.await?;
            Ok(track(recorder, seen, res))
        })
    }
}

fn track(recorder: Arc<Recorder>, seen: Seen, res: Response<Body>) -> Response<Body> {
    let owner = res
        .extensions()
        .get::<RouteOwner>()
        .map(|o| Arc::clone(&o.0));
    // No peer is a request that did not come through a socket (a `oneshot` test).
    let (Some(kind), Some(ip)) = (classify(owner.as_deref(), seen.grpc), seen.ip) else {
        return res;
    };
    let entry = Entry {
        id: recorder.next_id(),
        time: seen.time,
        ip,
        via: seen.peer.filter(|p| *p != ip),
        host: recorder.name_for(ip),
        kind,
        method: seen.method,
        path: seen.path,
        status: res.status().as_u16(),
        grpc_status: grpc_status(res.headers()),
        duration_ms: None,
        site: seen.site,
        user_agent: seen.user_agent,
    };
    // gRPC-web carries its trailers in the body, so the status is read from the last frame.
    let web = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            ct.starts_with("application/grpc-web") && !ct.starts_with("application/grpc-web-text")
        })
        .then(WebFrames::default);
    let (parts, body) = res.into_parts();
    // A body of known length is over as soon as it is written, so it is recorded once, on
    // drop, complete. One that streams (gRPC, SSE) is shown now as open and finished later.
    let announced = http_body::Body::size_hint(&body).exact().is_none();
    if announced {
        recorder.push(entry.clone());
    }
    Response::from_parts(
        parts,
        Body::new(Tracked {
            inner: body,
            web,
            done: Some(Done {
                recorder,
                entry,
                start: seen.start,
                announced,
            }),
        }),
    )
}

struct Done {
    recorder: Arc<Recorder>,
    entry: Entry,
    start: Instant,
    announced: bool,
}

/// The response body, watched for its trailers and its end.
struct Tracked {
    inner: Body,
    web: Option<WebFrames>,
    done: Option<Done>,
}

impl http_body::Body for Tracked {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let this = &mut *self;
        let polled = Pin::new(&mut this.inner).poll_frame(cx);
        if let Poll::Ready(Some(Ok(frame))) = &polled {
            if let (Some(trailers), Some(done)) = (frame.trailers_ref(), this.done.as_mut()) {
                if let Some(status) = grpc_status(trailers) {
                    done.entry.grpc_status = Some(status);
                }
            }
            if let (Some(data), Some(web), Some(done)) =
                (frame.data_ref(), this.web.as_mut(), this.done.as_mut())
            {
                if let Some(status) = web.feed(data) {
                    done.entry.grpc_status = Some(status);
                }
            }
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

/// A gRPC-web body read for its trailer frame: a 5-byte head (flags, then a big-endian
/// length) before each payload, the trailer frame flagged `0x80`.
#[derive(Debug, Default)]
struct WebFrames {
    head: Vec<u8>,
    /// Bytes of the current payload still to come; `None` while reading a head.
    left: Option<usize>,
    trailer: bool,
    text: Vec<u8>,
}

impl WebFrames {
    /// The largest trailer block kept; `grpc-status` comes first in tonic's.
    const TEXT_MAX: usize = 4096;

    /// `grpc-status` once a trailer frame has been read whole.
    fn feed(&mut self, mut data: &[u8]) -> Option<u32> {
        let mut status = None;
        while !data.is_empty() || self.left == Some(0) {
            match self.left {
                None => {
                    let n = (5 - self.head.len()).min(data.len());
                    self.head.extend_from_slice(&data[..n]);
                    data = &data[n..];
                    if self.head.len() == 5 {
                        self.trailer = self.head[0] & 0x80 != 0;
                        let len = u32::from_be_bytes([
                            self.head[1],
                            self.head[2],
                            self.head[3],
                            self.head[4],
                        ]);
                        self.left = Some(usize::try_from(len).unwrap_or(usize::MAX));
                        self.head.clear();
                        self.text.clear();
                    }
                }
                Some(0) => {
                    self.left = None;
                    if self.trailer {
                        status = trailer_status(&self.text).or(status);
                    }
                }
                Some(left) => {
                    let n = left.min(data.len());
                    if self.trailer {
                        let keep = n.min(Self::TEXT_MAX.saturating_sub(self.text.len()));
                        self.text.extend_from_slice(&data[..keep]);
                    }
                    data = &data[n..];
                    self.left = Some(left - n);
                }
            }
        }
        status
    }
}

/// `grpc-status` from a gRPC-web trailer block of `name:value` lines.
fn trailer_status(text: &[u8]) -> Option<u32> {
    std::str::from_utf8(text)
        .ok()?
        .split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("grpc-status"))?
        .1
        .trim()
        .parse()
        .ok()
}

impl Drop for Tracked {
    /// Sent, or abandoned by the client: either way the request is over.
    fn drop(&mut self) {
        let Some(mut done) = self.done.take() else {
            return;
        };
        let ms = u64::try_from(done.start.elapsed().as_millis()).unwrap_or(u64::MAX);
        if done.announced {
            done.recorder
                .finish(done.entry.id, ms, done.entry.grpc_status);
        } else {
            done.entry.duration_ms = Some(ms);
            // A slow download can outlast the lookup it queued at the headers, and that
            // name's patch went out before this row existed.
            if done.entry.host.is_none() {
                done.entry.host = done.recorder.cached_name(done.entry.ip);
            }
            done.recorder.push(done.entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderValue;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(*k, HeaderValue::from_str(v).expect("a legal value"));
        }
        h
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().expect("an address")
    }

    #[test]
    fn a_public_peer_cannot_name_its_own_address() {
        let h = headers(&[
            ("cf-connecting-ip", "198.51.100.7"),
            ("x-forwarded-for", "198.51.100.8"),
        ]);
        assert_eq!(client_addr(ip("203.0.113.9"), &h), ip("203.0.113.9"));
    }

    #[test]
    fn a_private_peer_is_believed_and_cloudflare_wins() {
        let h = headers(&[
            ("x-forwarded-for", "198.51.100.8"),
            ("cf-connecting-ip", "198.51.100.7"),
        ]);
        assert_eq!(client_addr(ip("10.42.0.17"), &h), ip("198.51.100.7"));
    }

    #[test]
    fn forwarded_for_takes_the_rightmost_public_hop() {
        // A client prepends whatever it likes; the proxies append. The right-most public
        // entry is the one our own proxy saw.
        let h = headers(&[("x-forwarded-for", "1.2.3.4, 198.51.100.8, 10.0.0.5")]);
        assert_eq!(client_addr(ip("10.42.0.17"), &h), ip("198.51.100.8"));
    }

    #[test]
    fn a_private_peer_with_nothing_to_say_is_itself() {
        assert_eq!(
            client_addr(ip("192.168.1.20"), &HeaderMap::new()),
            ip("192.168.1.20")
        );
        let junk = headers(&[("cf-connecting-ip", "not an address")]);
        assert_eq!(client_addr(ip("::1"), &junk), ip("::1"));
    }

    #[test]
    fn private_ranges() {
        for p in [
            "10.1.2.3",
            "172.16.0.1",
            "192.168.0.1",
            "127.0.0.1",
            "100.64.0.1",
            "169.254.1.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
        ] {
            assert!(is_private(ip(p)), "{p}");
        }
        for p in [
            "8.8.8.8",
            "100.128.0.1",
            "172.32.0.1",
            "2001:db8::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!is_private(ip(p)), "{p}");
        }
    }

    #[test]
    fn classification_is_by_owner() {
        assert_eq!(classify(Some("api:data"), false), Some(Kind::Rest));
        assert_eq!(classify(Some("api:legacy"), false), Some(Kind::Rest));
        assert_eq!(classify(Some("api:data"), true), Some(Kind::Grpc));
        assert_eq!(classify(Some("web:site:3"), false), Some(Kind::Web));
        assert_eq!(classify(None, false), Some(Kind::Web));
        assert_eq!(classify(Some("station:ambient"), false), None);
        assert_eq!(classify(Some("station:grpcrx"), true), None);
        assert_eq!(classify(Some("ingest:grpc"), true), None);
        assert_eq!(classify(Some("http:listener"), false), None);
    }

    fn entry(recorder: &Recorder, addr: &str) -> Entry {
        Entry {
            id: recorder.next_id(),
            time: SystemTime::now(),
            ip: ip(addr),
            via: None,
            host: None,
            kind: Kind::Web,
            method: "GET".into(),
            path: "/".into(),
            status: 200,
            grpc_status: None,
            duration_ms: Some(1),
            site: None,
            user_agent: None,
        }
    }

    #[test]
    fn the_ring_keeps_the_newest() {
        let r = Recorder::new();
        for _ in 0..CAPACITY + 7 {
            r.push(entry(&r, "198.51.100.1"));
        }
        let recent = r.recent();
        assert_eq!(recent.len(), CAPACITY);
        assert_eq!(recent[0].id, 8);
        assert_eq!(recent[CAPACITY - 1].id, (CAPACITY + 7) as u64);
    }

    struct Fake(HashMap<IpAddr, &'static str>);

    impl ReverseLookup for Fake {
        fn reverse(&self, ip: IpAddr) -> Pin<Box<dyn Future<Output = Option<String>> + Send + '_>> {
            let name = self.0.get(&ip).map(|s| (*s).to_string());
            Box::pin(async move { name })
        }
    }

    #[tokio::test]
    async fn a_name_patches_the_ring_and_is_cached() {
        let r = Recorder::new();
        let visitor = ip("198.51.100.1");
        assert_eq!(r.name_for(visitor), None, "queued, not yet known");
        assert_eq!(r.name_for(visitor), None, "queued once");
        r.push(entry(&r, "198.51.100.1"));
        let mut rx = r.subscribe();

        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let fake = Fake(HashMap::from([(visitor, "wx-bot.example.net")]));
        let run = Arc::clone(&r).resolve(fake, async {
            let _ = stopped.await;
        });
        let check = async {
            match rx.recv().await.expect("an event") {
                Event::Named { ip, host } => {
                    assert_eq!(ip, visitor);
                    assert_eq!(&*host, "wx-bot.example.net");
                }
                other => panic!("expected a name, got {other:?}"),
            }
            let _ = stop.send(());
        };
        tokio::join!(run, check);

        assert_eq!(r.recent()[0].host.as_deref(), Some("wx-bot.example.net"));
        assert_eq!(r.name_for(visitor).as_deref(), Some("wx-bot.example.net"));
        assert!(lock(&r.names).pending.is_empty());
    }

    #[test]
    fn a_private_address_is_never_looked_up() {
        let r = Recorder::new();
        assert_eq!(r.name_for(ip("10.0.0.5")), None);
        assert!(lock(&r.names).pending.is_empty());
    }

    #[test]
    fn a_full_queue_leaves_the_row_unnamed_and_retries_later() {
        let r = Recorder::new();
        for i in 0..LOOKUP_QUEUE {
            let a = IpAddr::from([198, 51, (i / 256) as u8, (i % 256) as u8]);
            let _ = r.name_for(a);
        }
        let over = ip("203.0.113.200");
        assert_eq!(r.name_for(over), None);
        assert!(
            !lock(&r.names).pending.contains(&over),
            "not pending, so it can be retried"
        );
    }

    #[test]
    fn a_miss_is_cached_too() {
        let r = Recorder::new();
        let a = ip("198.51.100.9");
        let _ = r.name_for(a);
        r.named(a, None);
        assert_eq!(r.name_for(a), None);
        assert!(
            !lock(&r.names).pending.contains(&a),
            "a cached miss is not queued again"
        );
    }

    #[test]
    fn forwarded_addresses_with_ports_and_mapped_ipv4_parse() {
        assert_eq!(parse_ip("198.51.100.8:4431"), Some(ip("198.51.100.8")));
        assert_eq!(parse_ip("[2001:db8::7]:443"), Some(ip("2001:db8::7")));
        assert_eq!(parse_ip("[2001:db8::7]"), Some(ip("2001:db8::7")));
        assert_eq!(parse_ip(" 2001:db8::7 "), Some(ip("2001:db8::7")));
        assert_eq!(parse_ip("::ffff:198.51.100.8"), Some(ip("198.51.100.8")));
        assert_eq!(parse_ip("unknown"), None);
        let h = headers(&[("x-forwarded-for", "198.51.100.8:5000, 10.0.0.5")]);
        assert_eq!(client_addr(ip("10.42.0.17"), &h), ip("198.51.100.8"));
    }

    #[test]
    fn a_dual_stack_peer_is_shown_as_ipv4() {
        assert_eq!(
            client_addr(ip("::ffff:203.0.113.9"), &HeaderMap::new()),
            ip("203.0.113.9")
        );
        // And a mapped private peer is still a private peer.
        let h = headers(&[("cf-connecting-ip", "198.51.100.7")]);
        assert_eq!(client_addr(ip("::ffff:10.42.0.17"), &h), ip("198.51.100.7"));
    }

    #[test]
    fn long_values_are_clipped() {
        assert_eq!(clip("abc", 3), "abc");
        assert_eq!(clip("abcd", 3), "abc…");
        assert_eq!(clip("ééé", 2), "éé…");
    }

    #[tokio::test]
    async fn no_resolver_still_clears_the_pending_set() {
        let r = Recorder::new();
        let a = ip("198.51.100.9");
        let _ = r.name_for(a);
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let run = Arc::clone(&r).resolve(NoLookup, async {
            let _ = stopped.await;
        });
        let check = async {
            for _ in 0..100 {
                if lock(&r.names).pending.is_empty() {
                    break;
                }
                tokio::task::yield_now().await;
            }
            let _ = stop.send(());
        };
        tokio::join!(run, check);
        assert!(lock(&r.names).pending.is_empty());
        assert!(lock(&r.names).cache.contains_key(&a), "cached as a miss");
    }

    struct Counting {
        now: std::sync::atomic::AtomicUsize,
        most: Arc<std::sync::atomic::AtomicUsize>,
        stuck: IpAddr,
    }

    impl ReverseLookup for Counting {
        fn reverse(&self, ip: IpAddr) -> Pin<Box<dyn Future<Output = Option<String>> + Send + '_>> {
            Box::pin(async move {
                let n = self.now.fetch_add(1, Ordering::SeqCst) + 1;
                self.most.fetch_max(n, Ordering::SeqCst);
                if ip == self.stuck {
                    std::future::pending::<()>().await;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
                self.now.fetch_sub(1, Ordering::SeqCst);
                Some(format!("h{ip}"))
            })
        }
    }

    #[tokio::test]
    async fn lookups_are_capped_in_flight_and_a_stuck_one_times_out() {
        let r = Recorder::new();
        let stuck = ip("203.0.113.250");
        let addrs: Vec<IpAddr> = (0..100u8)
            .map(|i| IpAddr::from([198, 51, 100, i]))
            .collect();
        let _ = r.name_for(stuck);
        for a in &addrs {
            let _ = r.name_for(*a);
        }
        let most = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let lookup = Counting {
            now: Default::default(),
            most: Arc::clone(&most),
            stuck,
        };
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let run = Arc::clone(&r).resolve(lookup, async {
            let _ = stopped.await;
        });
        let check = async {
            let deadline = Instant::now() + LOOKUP_TIMEOUT + Duration::from_secs(3);
            while Instant::now() < deadline && !lock(&r.names).pending.is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let _ = stop.send(());
        };
        tokio::join!(run, check);
        let most = most.load(Ordering::SeqCst);
        assert!(
            (2..=LOOKUPS_IN_FLIGHT).contains(&most),
            "{most} in flight at once"
        );
        let names = lock(&r.names);
        assert!(
            names.pending.is_empty(),
            "the stuck lookup timed out and left"
        );
        assert!(addrs
            .iter()
            .all(|a| names.cache.get(a).and_then(|c| c.host.clone()).is_some()));
        assert!(
            names.cache.get(&stuck).is_some_and(|c| c.host.is_none()),
            "cached as a miss"
        );
    }

    #[test]
    fn a_full_name_cache_evicts_a_tenth_at_once() {
        let r = Recorder::new();
        for i in 0..NAME_CACHE as u32 {
            r.named(IpAddr::from(i.to_be_bytes()), Some("x".into()));
        }
        assert_eq!(lock(&r.names).cache.len(), NAME_CACHE);
        r.named(ip("203.0.113.1"), Some("y".into()));
        let len = lock(&r.names).cache.len();
        assert!(len <= NAME_CACHE - NAME_CACHE / 10 + 1, "{len}");
        assert!(lock(&r.names).cache.contains_key(&ip("203.0.113.1")));
    }

    mod through_the_mount {
        use super::*;
        use crate::{HostTable, Mount, RouteTable};
        use axum::routing::{get, post};
        use mw_component::{ComponentId, Methods, RouteEntry, RouteManifest, Scope};
        use tower::ServiceExt as _;

        fn table(owner: &str, path: &'static str, router: axum::Router) -> RouteTable {
            RouteTable::new(
                ComponentId::new(owner).expect("a legal id"),
                RouteManifest::new(Scope::Any, vec![RouteEntry::exact(path, Methods::ANY)]),
                router,
            )
        }

        fn mount() -> Mount {
            let grpc_body = || {
                // A trailers-only gRPC failure: status in the headers, no body.
                Response::builder()
                    .header(header::CONTENT_TYPE, "application/grpc")
                    .header("grpc-status", "5")
                    .body(Body::empty())
                    .expect("a legal response")
            };
            let streaming = || {
                let chunks = tokio_stream::iter(vec![Ok::<_, Infallible>(Bytes::from_static(
                    b"data: 1\n\n",
                ))]);
                Body::from_stream(chunks)
            };
            let tables = vec![
                table(
                    "api:data",
                    "/data/v2/site",
                    axum::Router::new().route("/data/v2/site", get(|| async { "{}" })),
                ),
                table(
                    "api:legacy",
                    "/stream",
                    axum::Router::new().route("/stream", get(move || async move { streaming() })),
                ),
                table(
                    "web:site",
                    "/",
                    axum::Router::new().route("/", get(|| async { "<html>" })),
                ),
                table(
                    "station:ambient",
                    "/ingest/ambient",
                    axum::Router::new().route("/ingest/ambient", get(|| async { "success" })),
                ),
                table(
                    "ingest:grpc",
                    "/collector.v1.Collector/Ingest",
                    axum::Router::new().route(
                        "/collector.v1.Collector/Ingest",
                        post(move || async move { grpc_body() }),
                    ),
                ),
                table(
                    "api:grpc",
                    "/modernweather.data.v2.WeatherData/GetStation",
                    axum::Router::new().route(
                        "/modernweather.data.v2.WeatherData/GetStation",
                        post(move || async move { grpc_body() }),
                    ),
                ),
                crate::health_table(),
            ];
            Mount::new(tables, HostTable::default()).expect("mounts").0
        }

        async fn call(m: &Mount, method: &str, uri: &str, grpc: bool) -> Response<Body> {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::HOST, "wx.example.com")
                .header("cf-connecting-ip", "198.51.100.7");
            if grpc {
                req = req.header(header::CONTENT_TYPE, "application/grpc");
            }
            let mut req = req.body(Body::empty()).expect("a legal request");
            req.extensions_mut()
                .insert(ConnectInfo(SocketAddr::from(([10, 42, 0, 17], 41000))));
            m.router().oneshot(req).await.expect("infallible")
        }

        async fn drain(res: Response<Body>) {
            let _ = axum::body::to_bytes(res.into_body(), 1 << 16).await;
        }

        /// A body that sends one data frame, then gRPC's trailers.
        struct WithTrailers(u8);

        impl http_body::Body for WithTrailers {
            type Data = Bytes;
            type Error = Infallible;
            fn poll_frame(
                mut self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
            ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
                self.0 += 1;
                Poll::Ready(match self.0 {
                    1 => Some(Ok(Frame::data(Bytes::from_static(b"\0\0\0\0\0")))),
                    2 => {
                        let mut t = HeaderMap::new();
                        t.insert("grpc-status", http::HeaderValue::from_static("14"));
                        Some(Ok(Frame::trailers(t)))
                    }
                    _ => None,
                })
            }
        }

        #[tokio::test]
        async fn grpc_status_is_read_from_the_trailers() {
            let router = axum::Router::new().route(
                "/modernweather.data.v2.WeatherData/GetSite",
                post(|| async {
                    Response::builder()
                        .header(header::CONTENT_TYPE, "application/grpc")
                        .body(Body::new(WithTrailers(0)))
                        .expect("a legal response")
                }),
            );
            let m = Mount::new(
                vec![table(
                    "api:data",
                    "/modernweather.data.v2.WeatherData/GetSite",
                    router,
                )],
                HostTable::default(),
            )
            .expect("mounts")
            .0;
            drain(
                call(
                    &m,
                    "POST",
                    "/modernweather.data.v2.WeatherData/GetSite",
                    true,
                )
                .await,
            )
            .await;
            let rows = m.traffic().recent();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].kind, Kind::Grpc);
            assert_eq!(rows[0].grpc_status, Some(14));
            assert!(rows[0].duration_ms.is_some());
        }

        #[tokio::test]
        async fn the_catch_all_and_a_website_table_are_website_traffic() {
            let site = RouteTable::new(
                ComponentId::new("web:site:1").expect("a legal id"),
                RouteManifest::new(
                    Scope::Site(mw_types::WebsiteId::new(1)),
                    vec![RouteEntry::exact("/", Methods::READ)],
                ),
                axum::Router::new().route("/", get(|| async { "home" })),
            );
            let assets = table(
                "web:static",
                "/",
                axum::Router::new().fallback(|| async { "asset" }),
            )
            .catch_all();
            let data = table(
                "api:data",
                "/data/v2/site",
                axum::Router::new().route("/data/v2/site", get(|| async { "{}" })),
            );
            let hosts =
                HostTable::new([("wx.example.com".to_string(), mw_types::WebsiteId::new(1))]);
            let m = Mount::new(vec![site, assets, data], hosts)
                .expect("mounts")
                .0;
            drain(call(&m, "GET", "/", false).await).await;
            drain(call(&m, "GET", "/style.css", false).await).await;
            // Through the website's router, falling back to the shared one.
            drain(call(&m, "GET", "/data/v2/site", false).await).await;
            let kinds: Vec<(Kind, String)> = m
                .traffic()
                .recent()
                .into_iter()
                .map(|e| (e.kind, e.path))
                .collect();
            assert_eq!(
                kinds,
                vec![
                    (Kind::Web, "/".to_string()),
                    (Kind::Web, "/style.css".to_string()),
                    (Kind::Rest, "/data/v2/site".to_string()),
                ]
            );
        }

        #[tokio::test]
        async fn a_long_path_is_clipped() {
            let m = mount();
            let long = format!("/{}", "a".repeat(5_000));
            drain(call(&m, "GET", &long, false).await).await;
            let path = &m.traffic().recent()[0].path;
            assert_eq!(path.chars().count(), PATH_MAX + 1);
            assert!(path.ends_with('…'));
        }

        #[tokio::test]
        async fn a_name_found_during_a_slow_download_still_lands_on_its_row() {
            let m = mount();
            let res = call(&m, "GET", "/data/v2/site", false).await;
            // The lookup queued at the headers answers before the body is done.
            m.traffic()
                .named(ip("198.51.100.7"), Some("wx-bot.example.net".into()));
            assert!(
                m.traffic().recent().is_empty(),
                "not written until the body ends"
            );
            drain(res).await;
            assert_eq!(
                m.traffic().recent()[0].host.as_deref(),
                Some("wx-bot.example.net")
            );
        }

        #[tokio::test]
        async fn each_kind_is_recorded_and_uploads_are_not() {
            let m = mount();
            drain(call(&m, "GET", "/data/v2/site?key=secret", false).await).await;
            drain(call(&m, "GET", "/", false).await).await;
            drain(call(&m, "GET", "/no/such/page", false).await).await;
            drain(call(&m, "GET", "/ingest/ambient?PASSWORD=x", false).await).await;
            drain(call(&m, "GET", "/healthz", false).await).await;
            drain(call(&m, "POST", "/collector.v1.Collector/Ingest", true).await).await;
            drain(
                call(
                    &m,
                    "POST",
                    "/modernweather.data.v2.WeatherData/GetStation",
                    true,
                )
                .await,
            )
            .await;

            let rows = m.traffic().recent();
            let seen: Vec<(Kind, &str, u16)> = rows
                .iter()
                .map(|e| (e.kind, e.path.as_str(), e.status))
                .collect();
            assert_eq!(
                seen,
                vec![
                    (Kind::Rest, "/data/v2/site", 200),
                    (Kind::Web, "/", 200),
                    (Kind::Web, "/no/such/page", 404),
                    (
                        Kind::Grpc,
                        "/modernweather.data.v2.WeatherData/GetStation",
                        200
                    ),
                ]
            );
            let rest = &rows[0];
            assert_eq!(rest.ip, ip("198.51.100.7"));
            assert_eq!(rest.via, Some(ip("10.42.0.17")));
            assert_eq!(rest.site.as_deref(), Some("wx.example.com"));
            assert!(rest.duration_ms.is_some());
            assert_eq!(rows[3].grpc_status, Some(5));
        }

        #[tokio::test]
        async fn a_stream_is_shown_open_then_finished() {
            let m = mount();
            let mut rx = m.traffic().subscribe();
            let res = call(&m, "GET", "/stream", false).await;
            let Event::Request(open) = rx.recv().await.expect("an event") else {
                panic!("expected the open row first");
            };
            assert_eq!(open.duration_ms, None);
            assert_eq!(m.traffic().recent()[0].duration_ms, None);
            drain(res).await;
            match rx.recv().await.expect("an event") {
                Event::Finished { id, .. } => assert_eq!(id, open.id),
                other => panic!("expected the finish, got {other:?}"),
            }
            assert!(m.traffic().recent()[0].duration_ms.is_some());
        }

        #[tokio::test]
        async fn a_request_with_no_socket_is_not_recorded() {
            let m = mount();
            let req = Request::builder()
                .uri("/")
                .body(Body::empty())
                .expect("a legal request");
            drain(m.router().oneshot(req).await.expect("infallible")).await;
            assert!(m.traffic().recent().is_empty());
        }
    }
}

#[cfg(test)]
mod browser_protocols {
    use super::*;

    #[test]
    fn grpc_web_and_connect_count_as_grpc() {
        let with = |name: &'static str, value: &'static str| {
            let mut h = HeaderMap::new();
            h.insert(name, header::HeaderValue::from_static(value));
            h
        };
        assert!(is_grpc(&with("content-type", "application/grpc"), None));
        assert!(is_grpc(
            &with("content-type", "application/grpc-web+proto"),
            None
        ));
        assert!(is_grpc(&with("connect-protocol-version", "1"), None));
        assert!(is_grpc(
            &HeaderMap::new(),
            Some("connect=v1&encoding=proto")
        ));
        assert!(!is_grpc(&HeaderMap::new(), Some("connect=v2")));
        assert!(!is_grpc(&with("content-type", "application/json"), None));
    }

    #[test]
    fn a_grpc_web_status_is_read_from_the_trailer_frame_across_chunks() {
        let mut body = vec![0, 0, 0, 0, 3, 1, 2, 3];
        let trailer = b"grpc-status:14\r\ngrpc-message:Watch again.\r\n";
        body.push(0x80);
        body.extend_from_slice(&u32::try_from(trailer.len()).unwrap().to_be_bytes());
        body.extend_from_slice(trailer);
        for split in 0..body.len() {
            let mut web = WebFrames::default();
            let first = web.feed(&body[..split]);
            let second = web.feed(&body[split..]);
            assert_eq!(first.or(second), Some(14), "split at {split}");
        }
        let mut web = WebFrames::default();
        assert_eq!(web.feed(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 9]), None);
    }
}
