//! Fakes for the handles and a router harness, for this crate's tests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, HeaderMap, Request, StatusCode};
use chrono::{DateTime, Utc};
use mw_component::{
    Alert, AlertReader, AlmanacQuery, AlmanacRecord, BoxFuture, Bucket, BucketQuery, Bucketed,
    DepthEstimate, ExtremeBucket, ExtremeQuery, Forecast, ForecastQuery, ForecastStore, Generation,
    LatestQuery, LatestSnapshot, MeanBucket, MeanSeriesQuery, PayloadRev, Range, RangeBucket,
    RangeQuery, RawExtreme, RawExtremeQuery, ReadingSink, ReadingStore, Resolved, SeriesQuery,
    Snapshot, SnapshotKey, SnapshotRender, SnapshotSource, SnapshotTable, SnowCache, SnowEvent,
    SnowIncrement, SnowPatch, SnowTotals, Span, SpanQuery, Staleness, StationMeta, Store,
    StoreError, Stored, TotalsQuery, WalkCheckpoint,
};
use mw_types::units::{Preset, UnitChoice};
use mw_types::{Envelope, Reading, StationKey, WebsiteId};
use tower::ServiceExt as _;

use crate::component::{Handlers, RouteState, Source};
use crate::config::{Directory, Listener, StationView, WebsiteView};

/// What the fake database holds. `down` makes every call fail as an unreachable pool does.
#[derive(Debug, Default)]
pub struct Db {
    pub down: bool,
    pub latest: HashMap<StationKey, Reading>,
    pub almanac: HashMap<StationKey, Vec<AlmanacRecord>>,
    pub forecasts: HashMap<(StationKey, u32), Forecast>,
    pub alerts: HashMap<StationKey, Vec<Alert>>,
    pub snow: HashMap<StationKey, SnowTotals>,
    /// Level buckets `range` answers from, whatever the level asked.
    pub history: HashMap<StationKey, Vec<RangeBucket>>,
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
            for b in self.history.get(&q.station).into_iter().flatten() {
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
        _station: &'a StationKey,
        _from: DateTime<Utc>,
        _until: DateTime<Utc>,
        _width: std::time::Duration,
    ) -> BoxFuture<'a, Result<Vec<DepthEstimate>, StoreError>> {
        self.unused()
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

#[derive(Debug)]
struct Snapshots(Arc<SnapshotTable>);

impl LatestSnapshot for Snapshots {
    fn get(&self, key: &SnapshotKey) -> Option<Arc<Snapshot>> {
        self.0.get(key).map(Arc::clone)
    }
    fn subscribe(
        &self,
        _key: &SnapshotKey,
    ) -> Option<tokio::sync::watch::Receiver<Option<Arc<Snapshot>>>> {
        None
    }
    fn table(&self) -> Arc<SnapshotTable> {
        Arc::clone(&self.0)
    }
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
        let mut table = SnapshotTable::new();
        for (station, reading) in &self.snapshots {
            for w in &self.websites {
                let source = SnapshotSource {
                    key: SnapshotKey::new(w.id, station.clone()),
                    website: mw_component::WebsiteView {
                        id: w.id,
                        name: w.name.clone(),
                        primary_station: w.primary_station.clone(),
                        snow_enabled: w.snow_station.is_some(),
                        snow_station: w.snow_station.clone(),
                    },
                    reading: reading.clone(),
                    meta: StationMeta::default(),
                    display_name: None,
                    windows: Resolved::new(Utc::now(), []),
                };
                let snapshot = Snapshot::render(
                    source,
                    Staleness::Fresh,
                    Utc::now(),
                    PayloadRev::of(1, Generation::ZERO),
                    Arc::new(NoRender),
                )
                .expect("renders");
                table.insert(Arc::new(snapshot));
            }
        }
        let db = self.db.map(Arc::new);
        Arc::new(Handlers {
            directory: Arc::new(Directory::new(
                self.websites,
                self.stations,
                Listener {
                    port: 443,
                    tls: true,
                },
            )),
            snapshot: Arc::new(Snapshots(Arc::new(table))),
            store: Source::Fixed(db.clone().map(|d| d as Arc<dyn Store>)),
            forecasts: Source::Fixed(db.clone().map(|d| d as Arc<dyn ForecastStore>)),
            alerts: Source::Fixed(db.clone().map(|d| d as Arc<dyn AlertReader>)),
            snow: Source::Fixed(db.map(|d| d as Arc<dyn SnowCache>)),
            history_cache: crate::history_cache::HistoryCache::new(),
        })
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
    }
}

pub fn station(id: i64, key: &str, at: Option<(f64, f64)>) -> StationView {
    StationView {
        id,
        key: StationKey::new(key),
        name: key.into(),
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

/// `GET path` with `Host: host`, through the real router.
pub async fn get(
    h: &Arc<Handlers>,
    host: &str,
    path: &str,
    request: &[(header::HeaderName, &str)],
) -> (StatusCode, HeaderMap, serde_json::Value) {
    let state = Arc::new(RouteState::new());
    state.install(Arc::clone(h));
    let mut builder = Request::builder().uri(path).header(header::HOST, host);
    for (name, value) in request {
        builder = builder.header(name, *value);
    }
    let response = crate::routes(state)
        .oneshot(builder.body(Body::empty()).expect("a request"))
        .await
        .expect("infallible");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .expect("a body");
    let json = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("json")
    };
    (status, headers, json)
}
