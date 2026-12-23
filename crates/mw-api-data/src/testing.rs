//! Fakes for the handles and a router harness, for this crate's tests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::{Body, BodyDataStream};
use axum::http::{header, HeaderMap, Request, StatusCode};
use chrono::{DateTime, Utc};
use mw_component::{
    Alert, AlertReader, AlmanacQuery, AlmanacRecord, BoxFuture, Bucket, BucketQuery, Bucketed,
    DepthEstimate, ExtremeBucket, ExtremeQuery, Forecast, ForecastQuery, ForecastStore, Generation,
    LatestQuery, LatestSnapshot, MeanBucket, MeanSeriesQuery, Partial, PayloadRev, Range,
    RangeBucket, RangeQuery, RawExtreme, RawExtremeQuery, ReadingSink, ReadingStore, Resolved,
    SeriesQuery, Snapshot, SnapshotKey, SnapshotRender, SnapshotSource, SnapshotTable, SnowCache,
    SnowEvent, SnowIncrement, SnowPatch, SnowTotals, Span, SpanColumn, SpanQuery, Staleness,
    StationMeta, Store, StoreError, Stored, TotalsQuery, WalkCheckpoint,
};
use mw_types::units::{Preset, UnitChoice};
use mw_types::{Envelope, Reading, StationKey, WebsiteId};
use tokio::sync::watch;
use tower::ServiceExt as _;

use crate::component::{Handlers, RouteState, Source};
use crate::config::{Directory, Listener, StationView, WebsiteView};

/// One bucket's state by column, for [`Db::columns`].
pub type KeyedBucket = (DateTime<Utc>, Vec<(SpanColumn, Partial)>);

/// What the fake database holds. `down` makes every call fail as an unreachable pool does.
#[derive(Debug, Default)]
pub struct Db {
    pub down: bool,
    pub latest: HashMap<StationKey, Reading>,
    pub almanac: HashMap<StationKey, Vec<AlmanacRecord>>,
    pub forecasts: HashMap<(StationKey, u32), Forecast>,
    pub alerts: HashMap<StationKey, Vec<Alert>>,
    pub snow: HashMap<StationKey, SnowTotals>,
    /// A snow gauge's dip-erased depths, whatever width is asked.
    pub estimates: HashMap<StationKey, Vec<DepthEstimate>>,
    /// Level buckets `range` answers from, whatever the level asked.
    pub history: HashMap<StationKey, Vec<RangeBucket>>,
    /// Buckets keyed by column, answered with whichever columns a `range` query names.
    /// A station here answers from this, not from `history`.
    pub columns: HashMap<StationKey, Vec<KeyedBucket>>,
    pub asked: Mutex<Vec<String>>,
    /// Every `range` query, shared so a test can read it after `World::handlers`.
    pub ranges: Arc<Mutex<Vec<RangeQuery>>>,
}

impl Db {
    fn answer<T: Send + 'static>(
        &self,
        v: impl FnOnce() -> T,
    ) -> BoxFuture<'_, Result<T, StoreError>> {
        let r = if self.down {
            Err(StoreError::unavailable(std::io::Error::other(
                "the pool is gone",
            )))
        } else {
            Ok(v())
        };
        Box::pin(async move { r })
    }

    fn unused<T: Send + 'static>(&self) -> BoxFuture<'_, Result<T, StoreError>> {
        Box::pin(async { Err(StoreError::unavailable(std::io::Error::other("not faked"))) })
    }
}

impl ReadingSink for Db {
    fn store<'a>(&'a self, _batch: &'a [Envelope]) -> BoxFuture<'a, Result<Stored, StoreError>> {
        self.unused()
    }
}

impl ReadingStore for Db {
    fn buckets<'a>(&'a self, _q: BucketQuery) -> BoxFuture<'a, Result<Vec<Bucket>, StoreError>> {
        self.unused()
    }
    fn totals<'a>(
        &'a self,
        _q: TotalsQuery,
    ) -> BoxFuture<'a, Result<Vec<Option<f64>>, StoreError>> {
        self.unused()
    }
    fn series<'a>(&'a self, _q: SeriesQuery) -> BoxFuture<'a, Result<Vec<Bucketed>, StoreError>> {
        self.unused()
    }
    fn mean_series<'a>(
        &'a self,
        _q: MeanSeriesQuery,
    ) -> BoxFuture<'a, Result<Vec<MeanBucket>, StoreError>> {
        self.unused()
    }
    fn latest<'a>(&'a self, q: LatestQuery) -> BoxFuture<'a, Result<Option<Reading>, StoreError>> {
        self.asked
            .lock()
            .expect("not poisoned")
            .push(format!("latest {}", q.station));
        self.answer(|| {
            self.latest
                .get(&q.station)
                .filter(|r| r.time >= q.since)
                .cloned()
        })
    }
    fn span<'a>(&'a self, _q: SpanQuery) -> BoxFuture<'a, Result<Span, StoreError>> {
        self.unused()
    }
    fn range<'a>(&'a self, q: RangeQuery) -> BoxFuture<'a, Result<Range, StoreError>> {
        self.ranges.lock().expect("not poisoned").push(q.clone());
        self.answer(|| {
            let mut out = Range::default();
            let prefix_end = q.until.min(q.tail_start);
            let keyed = self.columns.get(&q.station).map(|rows| {
                rows.iter()
                    .map(|(bucket, values)| RangeBucket {
                        bucket: *bucket,
                        values: q
                            .columns
                            .iter()
                            .map(|c| values.iter().find(|(k, _)| k == c).map(|(_, p)| *p))
                            .collect(),
                    })
                    .collect::<Vec<_>>()
            });
            let buckets = keyed.or_else(|| self.history.get(&q.station).cloned());
            for b in buckets.into_iter().flatten() {
                if b.bucket >= q.from && b.bucket < prefix_end {
                    out.prefix.push(b.clone());
                } else if b.bucket == q.tail_start && q.until > q.tail_start {
                    out.tail = Some(b.clone());
                }
            }
            out
        })
    }
    fn almanac<'a>(
        &'a self,
        q: AlmanacQuery,
    ) -> BoxFuture<'a, Result<Vec<AlmanacRecord>, StoreError>> {
        self.answer(|| self.almanac.get(&q.station).cloned().unwrap_or_default())
    }
    fn extreme<'a>(
        &'a self,
        _q: ExtremeQuery,
    ) -> BoxFuture<'a, Result<Option<ExtremeBucket>, StoreError>> {
        self.unused()
    }
    fn raw_extreme<'a>(
        &'a self,
        _q: RawExtremeQuery,
    ) -> BoxFuture<'a, Result<Option<RawExtreme>, StoreError>> {
        self.unused()
    }
}

impl ForecastStore for Db {
    fn forecast<'a>(
        &'a self,
        q: ForecastQuery,
    ) -> BoxFuture<'a, Result<Option<Forecast>, StoreError>> {
        self.answer(|| {
            q.station
                .and_then(|s| self.forecasts.get(&(s, q.span_hours)).cloned())
        })
    }
    fn store_forecast<'a>(
        &'a self,
        _station: &'a StationKey,
        _span_hours: u32,
        _data: &'a str,
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        self.unused()
    }
}

impl AlertReader for Db {
    fn current_alerts<'a>(
        &'a self,
        station: &'a StationKey,
        _now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<Vec<Alert>, StoreError>> {
        self.answer(|| self.alerts.get(station).cloned().unwrap_or_default())
    }
}

impl SnowCache for Db {
    fn totals<'a>(
        &'a self,
        station: &'a StationKey,
    ) -> BoxFuture<'a, Result<Option<SnowTotals>, StoreError>> {
        self.answer(|| self.snow.get(station).copied())
    }
    fn store_totals<'a>(
        &'a self,
        _station: &'a StationKey,
        _patch: SnowPatch,
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        self.unused()
    }
    fn replace_estimates<'a>(
        &'a self,
        _station: &'a StationKey,
        _from: DateTime<Utc>,
        _until: Option<DateTime<Utc>>,
        _rows: &'a [DepthEstimate],
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        self.unused()
    }
    fn estimate_series<'a>(
        &'a self,
        station: &'a StationKey,
        from: DateTime<Utc>,
        until: DateTime<Utc>,
        _width: std::time::Duration,
    ) -> BoxFuture<'a, Result<Vec<DepthEstimate>, StoreError>> {
        self.answer(|| {
            self.estimates
                .get(station)
                .into_iter()
                .flatten()
                .filter(|e| e.bucket >= from && e.bucket < until)
                .copied()
                .collect()
        })
    }
    fn walk_checkpoint<'a>(
        &'a self,
        _station: &'a StationKey,
    ) -> BoxFuture<'a, Result<Option<WalkCheckpoint>, StoreError>> {
        self.unused()
    }
    fn replace_increments<'a>(
        &'a self,
        _station: &'a StationKey,
        _after: DateTime<Utc>,
        _rows: &'a [SnowIncrement],
        _checkpoint: WalkCheckpoint,
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        self.unused()
    }
    fn increments_since<'a>(
        &'a self,
        _station: &'a StationKey,
        _from: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<Vec<SnowIncrement>, StoreError>> {
        self.unused()
    }
    fn replace_events<'a>(
        &'a self,
        _station: &'a StationKey,
        _hours: u32,
        _events: &'a [SnowEvent],
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        self.unused()
    }
}

/// Snapshots, and a watch for every configured key that [`Live::publish`] feeds.
#[derive(Debug)]
struct Snapshots {
    table: Arc<SnapshotTable>,
    websites: Vec<WebsiteView>,
    watches: HashMap<SnapshotKey, watch::Sender<Option<Arc<Snapshot>>>>,
}

impl LatestSnapshot for Snapshots {
    fn get(&self, key: &SnapshotKey) -> Option<Arc<Snapshot>> {
        self.table.get(key).map(Arc::clone)
    }
    fn subscribe(&self, key: &SnapshotKey) -> Option<watch::Receiver<Option<Arc<Snapshot>>>> {
        self.watches.get(key).map(watch::Sender::subscribe)
    }
    fn table(&self) -> Arc<SnapshotTable> {
        Arc::clone(&self.table)
    }
}

/// Publishes a new snapshot to the watchers of one key.
#[derive(Debug, Clone)]
pub struct Live(Arc<Snapshots>);

impl Live {
    pub fn publish(&self, website: WebsiteId, station: &str, reading: Reading) {
        let w = self
            .0
            .websites
            .iter()
            .find(|w| w.id == website)
            .expect("a configured website");
        let key = SnapshotKey::new(website, StationKey::new(station));
        self.0.watches[&key].send_replace(Some(render(w, &key.station, reading)));
    }
}

fn render(w: &WebsiteView, station: &StationKey, reading: Reading) -> Arc<Snapshot> {
    let source = SnapshotSource {
        key: SnapshotKey::new(w.id, station.clone()),
        website: mw_component::WebsiteView {
            id: w.id,
            name: w.name.clone(),
            primary_station: w.primary_station.clone(),
            snow_enabled: w.snow_station.is_some(),
            snow_station: w.snow_station.clone(),
        },
        reading,
        meta: StationMeta::default(),
        display_name: None,
        windows: Resolved::new(Utc::now(), []),
    };
    Arc::new(
        Snapshot::render(
            source,
            Staleness::Fresh,
            Utc::now(),
            PayloadRev::of(1, Generation::ZERO),
            Arc::new(NoRender),
        )
        .expect("renders"),
    )
}

#[derive(Debug)]
struct NoRender;

impl SnapshotRender for NoRender {
    fn revision(&self) -> u64 {
        1
    }
    fn encodings(&self) -> &'static [mw_component::Encoding] {
        &[mw_component::Encoding::Json]
    }
    fn render(
        &self,
        _encoding: mw_component::Encoding,
        _source: &SnapshotSource,
    ) -> Result<mw_component::Payload, mw_component::RenderError> {
        Ok(Arc::from(&b"{}"[..]))
    }
}

/// A configuration, the snapshots folded so far and the database behind it.
#[derive(Debug, Default)]
pub struct World {
    pub websites: Vec<WebsiteView>,
    pub stations: Vec<StationView>,
    /// `(station key, reading)`, folded for every website.
    pub snapshots: Vec<(StationKey, Reading)>,
    /// `None`: no database at all.
    pub db: Option<Db>,
}

impl World {
    pub fn handlers(self) -> Arc<Handlers> {
        self.live().0
    }

    /// The handlers, and the means to publish new snapshots to live feeds.
    pub fn live(self) -> (Arc<Handlers>, Live) {
        self.live_with_limit(crate::stream::MAX_STREAMS)
    }

    /// [`World::live`], with at most `limit` open streams per website.
    pub fn live_with_limit(self, limit: usize) -> (Arc<Handlers>, Live) {
        let mut table = SnapshotTable::new();
        for (station, reading) in &self.snapshots {
            for w in &self.websites {
                table.insert(render(w, station, reading.clone()));
            }
        }
        let watches = self
            .websites
            .iter()
            .flat_map(|w| {
                self.stations
                    .iter()
                    .map(|s| SnapshotKey::new(w.id, s.key.clone()))
            })
            .map(|key| {
                let current = table.get(&key).map(Arc::clone);
                (key, watch::Sender::new(current))
            })
            .collect();
        let snapshots = Arc::new(Snapshots {
            table: Arc::new(table),
            websites: self.websites.clone(),
            watches,
        });
        let db = self.db.map(Arc::new);
        let streams = crate::stream::Streams::new(self.websites.iter().map(|w| w.id), limit);
        let handlers = Arc::new(Handlers {
            directory: Arc::new(Directory::new(
                self.websites,
                self.stations,
                Listener {
                    port: 443,
                    tls: true,
                },
            )),
            snapshot: Arc::clone(&snapshots) as Arc<dyn LatestSnapshot>,
            store: Source::Fixed(db.clone().map(|d| d as Arc<dyn Store>)),
            forecasts: Source::Fixed(db.clone().map(|d| d as Arc<dyn ForecastStore>)),
            alerts: Source::Fixed(db.clone().map(|d| d as Arc<dyn AlertReader>)),
            snow: Source::Fixed(db.map(|d| d as Arc<dyn SnowCache>)),
            history_cache: crate::history_cache::HistoryCache::new(),
            stop: tokio_util::sync::CancellationToken::new(),
            streams,
        });
        (handlers, Live(snapshots))
    }
}

pub fn site(id: i64, hostname: &str) -> WebsiteView {
    WebsiteView {
        id: WebsiteId::new(id),
        name: format!("Site {id}"),
        hostname: hostname.into(),
        page_title: format!("Site {id} Weather"),
        is_portal: false,
        primary_station: None,
        snow_station: None,
        air_quality_station: None,
        units: UnitChoice::from_preset(Preset::Us),
        snow_enabled: false,
        air_quality_enabled: false,
        radar_enabled: false,
        radar_token: String::new(),
        json_api_key: API_KEY.into(),
        about_html: String::new(),
    }
}

pub fn station(id: i64, key: &str, at: Option<(f64, f64)>) -> StationView {
    StationView {
        id,
        key: StationKey::new(key),
        name: key.into(),
        device_type: "davis".into(),
        enabled: true,
        latitude: at.map(|p| p.0),
        longitude: at.map(|p| p.1),
        altitude_m: None,
        timezone: Some("America/Denver".into()),
    }
}

pub fn reading(station: &str, ago_minutes: i64) -> Reading {
    Reading {
        time: Utc::now() - chrono::Duration::minutes(ago_minutes),
        station_id: station.into(),
        ..Reading::default()
    }
}

/// The key [`site`] gives every website, which the request helpers send by default.
pub const API_KEY: &str = "test-json-api-key";

/// A request to `path` on `host`, with [`API_KEY`] unless `request` names `X-API-Key` itself.
fn request_to(
    host: &str,
    path: &str,
    request: &[(header::HeaderName, &str)],
) -> axum::http::request::Builder {
    let mut builder = Request::builder().uri(path).header(header::HOST, host);
    if !request
        .iter()
        .any(|(name, _)| name == crate::component::API_KEY_HEADER)
    {
        builder = builder.header(crate::component::API_KEY_HEADER, API_KEY);
    }
    for (name, value) in request {
        builder = builder.header(name, *value);
    }
    builder
}

/// `GET path` with `Host: host`, through the real router.
pub async fn get(
    h: &Arc<Handlers>,
    host: &str,
    path: &str,
    request: &[(header::HeaderName, &str)],
) -> (StatusCode, HeaderMap, serde_json::Value) {
    let (status, headers, bytes) = get_bytes(h, host, path, request).await;
    let json = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("json")
    };
    (status, headers, json)
}

/// [`get`], with the body as sent.
pub async fn get_bytes(
    h: &Arc<Handlers>,
    host: &str,
    path: &str,
    request: &[(header::HeaderName, &str)],
) -> (StatusCode, HeaderMap, axum::body::Bytes) {
    let state = Arc::new(RouteState::new());
    state.install(Arc::clone(h));
    let builder = request_to(host, path, request);
    let response = crate::routes(state)
        .oneshot(builder.body(Body::empty()).expect("a request"))
        .await
        .expect("infallible");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .expect("a body");
    (status, headers, bytes)
}

/// `GET path` through the real router, with the body left open as a stream of chunks.
pub async fn open(
    h: &Arc<Handlers>,
    host: &str,
    path: &str,
    request: &[(header::HeaderName, &str)],
) -> (StatusCode, HeaderMap, BodyDataStream) {
    let state = Arc::new(RouteState::new());
    state.install(Arc::clone(h));
    let builder = request_to(host, path, request);
    let response = crate::routes(state)
        .oneshot(builder.body(Body::empty()).expect("a request"))
        .await
        .expect("infallible");
    (
        response.status(),
        response.headers().clone(),
        response.into_body().into_data_stream(),
    )
}

/// One gRPC call through the real router, with `host` as the request's authority.
pub struct Call {
    body: Body,
    data: Vec<u8>,
    status: Option<tonic::Status>,
}

impl std::fmt::Debug for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Call")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

pub async fn call(
    h: &Arc<Handlers>,
    host: &str,
    path: &str,
    message: &impl prost::Message,
) -> Call {
    let state = Arc::new(RouteState::new());
    state.install(Arc::clone(h));
    let bytes = message.encode_to_vec();
    let mut framed = vec![0];
    framed.extend_from_slice(&u32::try_from(bytes.len()).expect("small").to_be_bytes());
    framed.extend_from_slice(&bytes);
    let request = Request::post(format!("http://{host}{path}"))
        .header(header::CONTENT_TYPE, "application/grpc")
        .header(header::TE, "trailers")
        .body(Body::from(framed))
        .expect("a request");
    let response = crate::routes(state)
        .oneshot(request)
        .await
        .expect("infallible");
    assert_eq!(response.status(), StatusCode::OK, "gRPC answers 200");
    Call {
        status: tonic::Status::from_header_map(response.headers()),
        body: response.into_body(),
        data: Vec::new(),
    }
}

impl Call {
    /// The next message, or `None` once the stream has ended.
    pub async fn message<M: prost::Message + Default>(&mut self) -> Option<M> {
        use axum::body::HttpBody as _;
        loop {
            if let Some(len) = self.data.get(1..5) {
                let len = u32::from_be_bytes(len.try_into().expect("four bytes")) as usize;
                if self.data.len() >= 5 + len {
                    let m = M::decode(&self.data[5..5 + len]).expect("decodes");
                    self.data.drain(..5 + len);
                    return Some(m);
                }
            }
            let frame =
                std::future::poll_fn(|cx| std::pin::Pin::new(&mut self.body).poll_frame(cx)).await;
            match frame {
                None => return None,
                Some(frame) => {
                    let frame = frame.expect("a frame");
                    match frame.into_data() {
                        Ok(data) => self.data.extend_from_slice(&data),
                        Err(frame) => {
                            if let Ok(trailers) = frame.into_trailers() {
                                self.status = tonic::Status::from_header_map(&trailers);
                            }
                        }
                    }
                }
            }
        }
    }

    /// The one message of a unary call that succeeded.
    pub async fn ok<M: prost::Message + Default>(mut self) -> M {
        let m = self.message().await;
        assert_eq!(self.code().await, tonic::Code::Ok, "{:?}", self.status);
        m.expect("a message")
    }

    /// The call's final status, read to the end.
    pub async fn code(&mut self) -> tonic::Code {
        while self.status.is_none() && self.message::<()>().await.is_some() {}
        self.status
            .as_ref()
            .map_or(tonic::Code::Unknown, tonic::Status::code)
    }

    pub fn summary(&self) -> &str {
        self.status.as_ref().map_or("", tonic::Status::message)
    }
}
