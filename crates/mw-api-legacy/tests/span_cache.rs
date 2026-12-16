//! **D-54's cache, against a store that records what it was asked for.**
//!
//! `/span` answers from a 60-second cache that holds the **materialised prefix only**, and
//! before this file nothing executed that path. `tests/degraded.rs` builds a `SpanCache` and
//! then leaves the store slot empty, so `span::handle` returns before touching it; the unit
//! tests in `span.rs` drive `SpanCache::get`/`put` directly and never the handler; and the
//! conformance runner replays each fixture exactly once, so a hit never happens there.
//!
//! The two properties that were therefore unguarded:
//!
//! 1. **A hit asks for the tail alone.** The handler rewrites `query.since` to `tail_start`,
//!    which makes the prefix range empty by construction. Dropping that line would serve the
//!    prefix twice and no test would have said so.
//! 2. **An incomplete prefix is not cached.** The key does not move until the bucket does,
//!    so caching a prefix the continuous aggregate had not caught up to pinned the gap for
//!    the whole TTL -- a hole one element before the live point, on every chart, renewed
//!    every minute.
//!
//! `mw_component::Span::buckets()` is the footgun the second property is about: it
//! concatenates all three fields, and rendering the cached prefix from it would put the
//! trailing bucket in the cache.

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use mw_api_legacy::config::{Directory, Listener, StationView, WebsiteView};
use mw_api_legacy::{Handlers, RouteState, SpanCache};
use mw_component::{
    AlertReader, BoxFuture, BuildCx, Capability, CapabilityAccess, CapabilityPublisher,
    CapabilitySlot, ComponentId, Cx, ForecastStore, Generation, LatestSnapshot, Need, Snapshot,
    SnapshotKey, SnapshotTable, SnowCache, Span, SpanBucket, SpanQuery, Store, StoreError,
};
use mw_types::{StationKey, WebsiteId};
use tower::ServiceExt as _;

/// A store that records every `SpanQuery` and answers from a script.
#[derive(Debug)]
struct Recording {
    seen: Mutex<Vec<SpanQuery>>,
    answer: Mutex<Span>,
}

impl Recording {
    fn new(answer: Span) -> Arc<Self> {
        Arc::new(Self {
            seen: Mutex::new(Vec::new()),
            answer: Mutex::new(answer),
        })
    }

    fn queries(&self) -> Vec<SpanQuery> {
        self.seen.lock().expect("not poisoned").clone()
    }

    fn gone<T>() -> BoxFuture<'static, Result<T, StoreError>>
    where
        T: Send + 'static,
    {
        Box::pin(async {
            Err(StoreError::unavailable(std::io::Error::other(
                "this test only drives `span`",
            )))
        })
    }
}

impl mw_component::ReadingSink for Recording {
    fn store<'a>(
        &'a self,
        _batch: &'a [mw_types::Envelope],
    ) -> BoxFuture<'a, Result<mw_component::Stored, StoreError>> {
        Self::gone()
    }
}

impl mw_component::ReadingStore for Recording {
    fn buckets<'a>(
        &'a self,
        _q: mw_component::BucketQuery,
    ) -> BoxFuture<'a, Result<Vec<mw_component::Bucket>, StoreError>> {
        Self::gone()
    }
    fn totals<'a>(
        &'a self,
        _q: mw_component::TotalsQuery,
    ) -> BoxFuture<'a, Result<Vec<Option<f64>>, StoreError>> {
        Self::gone()
    }
    fn series<'a>(
        &'a self,
        _q: mw_component::SeriesQuery,
    ) -> BoxFuture<'a, Result<Vec<mw_component::Bucketed>, StoreError>> {
        Self::gone()
    }
    fn mean_series<'a>(
        &'a self,
        _q: mw_component::MeanSeriesQuery,
    ) -> BoxFuture<'a, Result<Vec<mw_component::MeanBucket>, StoreError>> {
        Self::gone()
    }
    fn latest<'a>(
        &'a self,
        _q: mw_component::LatestQuery,
    ) -> BoxFuture<'a, Result<Option<mw_types::Reading>, StoreError>> {
        Self::gone()
    }
    fn span<'a>(&'a self, q: SpanQuery) -> BoxFuture<'a, Result<Span, StoreError>> {
        self.seen.lock().expect("not poisoned").push(q);
        let answer = self.answer.lock().expect("not poisoned").clone();
        Box::pin(async move { Ok(answer) })
    }
    fn range<'a>(
        &'a self,
        _q: mw_component::RangeQuery,
    ) -> BoxFuture<'a, Result<mw_component::Range, StoreError>> {
        Self::gone()
    }
    fn almanac<'a>(
        &'a self,
        _q: mw_component::AlmanacQuery,
    ) -> BoxFuture<'a, Result<Vec<mw_component::AlmanacRecord>, StoreError>> {
        Self::gone()
    }
    fn extreme<'a>(
        &'a self,
        _q: mw_component::ExtremeQuery,
    ) -> BoxFuture<'a, Result<Option<mw_component::ExtremeBucket>, StoreError>> {
        Self::gone()
    }
    fn raw_extreme<'a>(
        &'a self,
        _q: mw_component::RawExtremeQuery,
    ) -> BoxFuture<'a, Result<Option<mw_component::RawExtreme>, StoreError>> {
        Self::gone()
    }
}

/// One `estimate_series` call: the range and the width it asked for.
type EstimateQuery = (
    chrono::DateTime<chrono::Utc>,
    chrono::DateTime<chrono::Utc>,
    std::time::Duration,
);

/// A snow cache that answers `estimate_series` from a list and records what it was asked.
#[derive(Debug, Default)]
struct Estimates {
    rows: Vec<mw_component::DepthEstimate>,
    asked: Mutex<Vec<EstimateQuery>>,
    broken: bool,
}

impl Estimates {
    fn of(rows: Vec<(chrono::DateTime<chrono::Utc>, f32)>) -> Arc<Self> {
        Arc::new(Self {
            rows: rows
                .into_iter()
                .map(|(bucket, depth_in)| mw_component::DepthEstimate { bucket, depth_in })
                .collect(),
            ..Self::default()
        })
    }

    fn asked(&self) -> Vec<EstimateQuery> {
        self.asked.lock().expect("not poisoned").clone()
    }
}

impl SnowCache for Estimates {
    fn totals<'a>(
        &'a self,
        _station: &'a StationKey,
    ) -> BoxFuture<'a, Result<Option<mw_component::SnowTotals>, StoreError>> {
        Recording::gone()
    }
    fn store_totals<'a>(
        &'a self,
        _station: &'a StationKey,
        _patch: mw_component::SnowPatch,
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        Recording::gone()
    }
    fn replace_estimates<'a>(
        &'a self,
        _station: &'a StationKey,
        _from: chrono::DateTime<chrono::Utc>,
        _until: Option<chrono::DateTime<chrono::Utc>>,
        _rows: &'a [mw_component::DepthEstimate],
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        Recording::gone()
    }
    fn estimate_series<'a>(
        &'a self,
        _station: &'a StationKey,
        from: chrono::DateTime<chrono::Utc>,
        until: chrono::DateTime<chrono::Utc>,
        width: std::time::Duration,
    ) -> BoxFuture<'a, Result<Vec<mw_component::DepthEstimate>, StoreError>> {
        self.asked
            .lock()
            .expect("not poisoned")
            .push((from, until, width));
        if self.broken {
            return Recording::gone();
        }
        // The rows are seeded on the grid the test asks at, so the range is the whole of
        // the bucketing.
        let rows: Vec<_> = self
            .rows
            .iter()
            .filter(|r| r.bucket >= from && r.bucket < until)
            .copied()
            .collect();
        Box::pin(async move { Ok(rows) })
    }
    fn walk_checkpoint<'a>(
        &'a self,
        _station: &'a StationKey,
    ) -> BoxFuture<'a, Result<Option<mw_component::WalkCheckpoint>, StoreError>> {
        Recording::gone()
    }
    fn replace_increments<'a>(
        &'a self,
        _station: &'a StationKey,
        _after: chrono::DateTime<chrono::Utc>,
        _rows: &'a [mw_component::SnowIncrement],
        _checkpoint: mw_component::WalkCheckpoint,
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        Recording::gone()
    }
    fn increments_since<'a>(
        &'a self,
        _station: &'a StationKey,
        _from: chrono::DateTime<chrono::Utc>,
    ) -> BoxFuture<'a, Result<Vec<mw_component::SnowIncrement>, StoreError>> {
        Recording::gone()
    }
    fn replace_events<'a>(
        &'a self,
        _station: &'a StationKey,
        _hours: u32,
        _events: &'a [mw_component::SnowEvent],
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        Recording::gone()
    }
}

#[derive(Debug)]
struct Nowhere;

impl CapabilityPublisher for Nowhere {
    fn publish(
        &self,
        _provider: &ComponentId,
        _capability: Capability,
        _handle: Arc<dyn std::any::Any + Send + Sync>,
    ) {
    }
    fn revoke(&self, _provider: &ComponentId, _capability: Capability) {}
}

#[derive(Debug)]
struct NoSnapshots(Arc<SnapshotTable>);

impl LatestSnapshot for NoSnapshots {
    fn get(&self, _key: &SnapshotKey) -> Option<Arc<Snapshot>> {
        None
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

fn slot(
    capability: Capability,
    provider: Option<mw_component::Published>,
) -> (
    Capability,
    tokio::sync::watch::Receiver<Arc<CapabilitySlot>>,
) {
    let (tx, rx) = tokio::sync::watch::channel(Arc::new(CapabilitySlot {
        providers: provider.into_iter().collect(),
    }));
    std::mem::forget(tx);
    (capability, rx)
}

fn published(handle: Arc<dyn std::any::Any + Send + Sync>) -> mw_component::Published {
    mw_component::Published {
        provider: ComponentId::new("db:postgres").expect("a valid id"),
        handle,
    }
}

fn website() -> WebsiteView {
    WebsiteView {
        id: WebsiteId::new(1),
        name: "Suncrest Live Weather".into(),
        hostname: "localhost".into(),
        page_title: "Suncrest Live Weather".into(),
        about_text: String::new(),
        primary_station: Some(StationKey::new("davis-full")),
        snow_enabled: false,
        snow_station: None,
        air_quality_enabled: false,
        air_quality_station: None,
        is_portal: false,
        radar_enabled: false,
        radar_token: String::new(),
    }
}

fn station() -> StationView {
    StationView {
        id: 1,
        key: StationKey::new("davis-full"),
        name: "davis-full".into(),
        kind: "davis".into(),
        enabled: true,
        latitude: Some(39.9),
        longitude: Some(-105.5),
        timezone: Some("America/Denver".into()),
    }
}

/// The snow gauge, by its configured type.
fn snow_gauge() -> StationView {
    StationView {
        id: 2,
        key: StationKey::new("snowgauge"),
        name: "snowgauge".into(),
        kind: "snowgauge".into(),
        ..station()
    }
}

fn handlers(store: Arc<Recording>) -> Arc<Handlers> {
    handlers_with(store, None)
}

fn handlers_with(store: Arc<Recording>, snow: Option<Arc<Estimates>>) -> Arc<Handlers> {
    let access = CapabilityAccess::new(
        Arc::from(vec![
            Need::hard(Capability::LatestSnapshot),
            Need::soft(Capability::ReadingStore),
            Need::soft(Capability::ForecastStore),
            Need::soft(Capability::AlertReader),
            Need::soft(Capability::SnowCache),
        ]),
        Arc::from(Vec::<Capability>::new()),
        vec![
            slot(
                Capability::LatestSnapshot,
                Some(published(Arc::new(
                    Arc::new(NoSnapshots(Arc::new(SnapshotTable::default())))
                        as Arc<dyn LatestSnapshot>,
                ))),
            ),
            slot(
                Capability::ReadingStore,
                Some(published(Arc::new(store as Arc<dyn Store>))),
            ),
            slot(Capability::ForecastStore, None),
            slot(Capability::AlertReader, None),
            slot(
                Capability::SnowCache,
                snow.map(|s| published(Arc::new(s as Arc<dyn SnowCache>))),
            ),
        ],
        Arc::new(Nowhere) as Arc<dyn CapabilityPublisher>,
    );
    let (tx, generations) = tokio::sync::watch::channel(Generation::ZERO);
    std::mem::forget(tx);
    let build = BuildCx::new(
        Cx::new(
            ComponentId::new("api:legacy").expect("a valid id"),
            tokio_util::sync::CancellationToken::new(),
            Generation::ZERO,
            generations,
        ),
        access,
    );
    Arc::new(Handlers {
        directory: Arc::new(Directory::new(
            vec![website()],
            vec![station(), snow_gauge()],
            Listener {
                port: 18080,
                tls: false,
            },
        )),
        renderer: Arc::new(mw_api_legacy::Renderer::default()),
        snapshot: build
            .hard::<Arc<dyn LatestSnapshot>>()
            .expect("the hard slot is populated"),
        store: build.deferred::<Arc<dyn Store>>().expect("declared soft"),
        forecasts: build
            .deferred::<Arc<dyn ForecastStore>>()
            .expect("declared soft"),
        alerts: build
            .deferred::<Arc<dyn AlertReader>>()
            .expect("declared soft"),
        snow: build
            .deferred::<Arc<dyn SnowCache>>()
            .expect("declared soft"),
        span_cache: SpanCache::new(),
    })
}

async fn get(handlers: &Arc<Handlers>, path: &str) -> (StatusCode, String) {
    let state = Arc::new(RouteState::new());
    state.install_for_test(Arc::clone(handlers));
    let router = mw_api_legacy::routes(state);
    let response = router
        .oneshot(
            Request::builder()
                .uri(path)
                .header(header::HOST, "localhost")
                .body(Body::empty())
                .expect("a valid request"),
        )
        .await
        .expect("the router is infallible");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("a small body");
    (status, String::from_utf8(bytes.to_vec()).expect("utf-8"))
}

/// A bucket whose `outtemp` is `temp`, in `SPAN_COLUMNS` order. Only the first column is
/// read by these assertions; the rest are absent, which the zero-fill handles.
fn bucket(minutes_ago: i64, temp: f64, width: i64) -> SpanBucket {
    let now = chrono::Utc::now().timestamp();
    let floored = now - now.rem_euclid(width);
    SpanBucket {
        bucket: chrono::DateTime::from_timestamp(floored - minutes_ago * width, 0)
            .expect("a real instant"),
        values: vec![Some(temp)],
    }
}

/// **A hit asks for the tail alone, and the prefix comes back byte-identical.**
#[tokio::test]
async fn a_cache_hit_asks_for_the_tail_and_reuses_the_prefix() {
    // A complete prefix: three closed buckets and nothing the aggregate has missed.
    let store = Recording::new(Span {
        prefix: vec![
            bucket(3, 10.0, 60),
            bucket(2, 11.0, 60),
            bucket(1, 12.0, 60),
        ],
        backfill: Vec::new(),
        tail: None,
    });
    let h = handlers(Arc::clone(&store));

    let (status, first) = get(&h, "/span/1h?station=davis-full").await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (_, second) = get(&h, "/span/1h?station=davis-full").await;

    let queries = store.queries();
    assert_eq!(queries.len(), 2, "both requests reached the store");
    assert!(
        queries[0].since < queries[0].tail_start,
        "the miss asks for the prefix and the tail"
    );
    assert_eq!(
        queries[1].since, queries[1].tail_start,
        "**the hit asks for the tail alone** -- `since == tail_start` is what makes the \
         prefix range empty by construction (D-54). Dropping that rewrite would serve the \
         prefix twice and nothing else in the tree would have said so."
    );
    assert_eq!(
        first, second,
        "the cached prefix is reused byte for byte, which is the point of caching the text"
    );
    assert_eq!(first.matches("\"stationname\"").count(), 3, "{first}");
}

/// **An incomplete prefix is not cached.**
///
/// A non-empty `backfill` is exactly "the continuous aggregate has not caught up", and the
/// cache key does not move until the bucket does -- so caching it pinned the gap for the
/// whole 60-second TTL. Uncached, the next request sees the hole close as soon as the
/// refresh policy runs.
#[tokio::test]
async fn a_prefix_the_aggregate_has_not_caught_up_to_is_not_cached() {
    let store = Recording::new(Span {
        prefix: vec![bucket(3, 10.0, 60)],
        // One closed bucket the view does not hold yet.
        backfill: vec![bucket(2, 11.0, 60)],
        tail: Some(bucket(1, 12.0, 60)),
    });
    let h = handlers(Arc::clone(&store));

    let (status, body) = get(&h, "/span/1h?station=davis-full").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // All three are in the response: the hole the backfill closes is the whole reason it
    // exists.
    assert_eq!(body.matches("\"stationname\"").count(), 3, "{body}");

    let (_, again) = get(&h, "/span/1h?station=davis-full").await;
    assert_eq!(again.matches("\"stationname\"").count(), 3, "{again}");

    let queries = store.queries();
    assert_eq!(queries.len(), 2);
    assert!(
        queries[1].since < queries[1].tail_start,
        "the second request must MISS, because the first prefix was incomplete: caching it \
         would serve the same hole for the whole TTL"
    );
}

/// **A zero or negative span is an empty array, and the store is not asked.**
///
/// Go's predicate is `bucket > now - span` (`controller.go:890`), so a zero span asks for
/// buckets strictly after *now* and finds none. Here it made `since == tail_start`, which is
/// `SpanQuery`'s cache-hit sentinel -- the prefix was skipped and the still-filling bucket
/// appended anyway, so `/span/0` answered a one-element array. `parse_go_duration` maps a
/// negative Go duration to zero, so `/span/-1h` is the same request.
#[tokio::test]
async fn a_zero_span_is_an_empty_array() {
    let store = Recording::new(Span {
        prefix: vec![bucket(1, 10.0, 60)],
        backfill: Vec::new(),
        tail: Some(bucket(0, 11.0, 60)),
    });
    let h = handlers(Arc::clone(&store));

    for path in ["/span/0?station=davis-full", "/span/-1h?station=davis-full"] {
        let (status, body) = get(&h, path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        assert_eq!(body, "[]\n", "{path}");
    }
    assert!(
        store.queries().is_empty(),
        "an empty window needs no query, and asking for one is how the sentinel got \
         confused with a real range"
    );
}

/// The instant `bucket(n, .., width)` is at.
fn bucket_at(buckets_ago: i64, width: i64) -> chrono::DateTime<chrono::Utc> {
    bucket(buckets_ago, 0.0, width).bucket
}

/// A bucket whose own `extrafloat1` column is `own`.
fn bucket_with_float1(buckets_ago: i64, own: f64, width: i64) -> SpanBucket {
    let column = mw_api_legacy::span::SPAN_COLUMNS
        .iter()
        .position(|c| *c == (mw_types::MetricKey::ExtraFloat1, mw_types::Agg::Mean))
        .expect("declared");
    let mut values = vec![None; column + 1];
    values[column] = Some(own);
    SpanBucket {
        bucket: bucket_at(buckets_ago, width),
        values,
    }
}

/// Every element's `extrafloat1`, in order.
fn float1s(body: &str) -> Vec<f64> {
    let elements: Vec<serde_json::Value> = serde_json::from_str(body).expect("a JSON array");
    elements
        .iter()
        .map(|e| e["extrafloat1"].as_f64().expect("a number"))
        .collect()
}

/// **Q-7: a snow gauge's `extrafloat1` is the estimated depth for the element's bucket**,
/// in inches, on the closed buckets and the still-filling one alike.
#[tokio::test]
async fn a_snow_gauges_span_carries_the_estimate_in_extrafloat1() {
    // Twelve hours is the 5-minute band.
    let store = Recording::new(Span {
        prefix: vec![
            bucket_with_float1(3, 9.0, 300),
            bucket_with_float1(2, 9.0, 300),
        ],
        backfill: vec![bucket_with_float1(1, 9.0, 300)],
        tail: Some(bucket_with_float1(0, 9.0, 300)),
    });
    let snow = Estimates::of(vec![
        (bucket_at(3, 300), 7.4803),
        // No estimate for the second bucket.
        (bucket_at(1, 300), 7.52),
        (bucket_at(0, 300), 0.04),
    ]);
    let h = handlers_with(Arc::clone(&store), Some(Arc::clone(&snow)));

    let (status, body) = get(&h, "/span/12h?station=snowgauge").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        float1s(&body),
        vec![7.5, 0.0, 7.5, 0.0],
        "tenths of an inch; nothing where there is no estimate or under a tenth; and \
         never the gauge's own column: {body}"
    );
    let asked = snow.asked();
    assert_eq!(asked.len(), 1, "one read for the whole range");
    assert_eq!(asked[0].2, std::time::Duration::from_secs(300));
    assert_eq!(
        asked[0].0,
        store.queries()[0].since,
        "from the first bucket"
    );
    assert!(asked[0].1 > bucket_at(0, 300), "through the filling one");
}

/// **Every other station's `extrafloat1` is its own reading**, and the estimates are not
/// read for it: on an AirGradient that key is PM1.0.
#[tokio::test]
async fn a_station_that_is_not_a_snow_gauge_keeps_its_own_extrafloat1() {
    let store = Recording::new(Span {
        prefix: vec![bucket_with_float1(1, 3.5, 300)],
        backfill: Vec::new(),
        tail: Some(bucket_with_float1(0, 4.25, 300)),
    });
    let snow = Estimates::of(vec![(bucket_at(1, 300), 7.5), (bucket_at(0, 300), 7.5)]);
    let h = handlers_with(Arc::clone(&store), Some(Arc::clone(&snow)));

    let (status, body) = get(&h, "/span/12h?station=davis-full").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(float1s(&body), vec![3.5, 4.25], "{body}");
    assert!(snow.asked().is_empty(), "nothing to join");

    // And the bytes are the ones served with no snow cache at all.
    let bare = handlers(Arc::clone(&store));
    let (_, without) = get(&bare, "/span/12h?station=davis-full").await;
    assert_eq!(body, without);
}

/// A snow gauge with no estimates serves `0` there, which the chart does not draw.
#[tokio::test]
async fn a_snow_gauge_with_no_estimates_serves_zero() {
    let store = Recording::new(Span {
        prefix: vec![bucket_with_float1(1, 9.0, 300)],
        backfill: Vec::new(),
        tail: Some(bucket_with_float1(0, 9.0, 300)),
    });
    let h = handlers_with(Arc::clone(&store), Some(Estimates::of(Vec::new())));
    let (status, body) = get(&h, "/span/12h?station=snowgauge").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(float1s(&body), vec![0.0, 0.0], "{body}");
}

/// The 1-minute band is finer than the estimates, so each minute takes the estimate of the
/// 5-minute bucket it falls in.
#[tokio::test]
async fn a_one_minute_span_reads_the_five_minute_estimate_it_falls_in() {
    let store = Recording::new(Span {
        prefix: (1..=6).rev().map(|n| bucket(n, 10.0, 60)).collect(),
        backfill: Vec::new(),
        tail: None,
    });
    let floor5 = |at: chrono::DateTime<chrono::Utc>| {
        let s = at.timestamp();
        chrono::DateTime::from_timestamp(s - s.rem_euclid(300), 0).expect("a real instant")
    };
    // An estimate for the 5-minute bucket the newest closed minute is in, and none before.
    let newest = floor5(bucket_at(1, 60));
    let snow = Estimates::of(vec![(newest, 7.5)]);
    let h = handlers_with(Arc::clone(&store), Some(Arc::clone(&snow)));

    let (status, body) = get(&h, "/span/1h?station=snowgauge").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let expected: Vec<f64> = (1..=6)
        .rev()
        .map(|n| {
            if floor5(bucket_at(n, 60)) == newest {
                7.5
            } else {
                0.0
            }
        })
        .collect();
    assert_eq!(float1s(&body), expected, "{body}");
    let asked = snow.asked();
    assert_eq!(asked[0].2, std::time::Duration::from_secs(300));
    assert_eq!(asked[0].0, floor5(asked[0].0), "from a 5-minute boundary");
    assert!(asked[0].0 <= store.queries()[0].since);
}

/// **A cached prefix carries its estimates, and a hit reads them for the tail alone.**
#[tokio::test]
async fn a_cache_hit_reads_the_estimates_for_what_follows_the_prefix() {
    let store = Recording::new(Span {
        prefix: vec![bucket(2, 10.0, 300), bucket(1, 11.0, 300)],
        backfill: Vec::new(),
        tail: Some(bucket(0, 12.0, 300)),
    });
    let snow = Estimates::of(vec![
        (bucket_at(2, 300), 7.5),
        (bucket_at(1, 300), 7.5),
        (bucket_at(0, 300), 7.6),
    ]);
    let h = handlers_with(Arc::clone(&store), Some(Arc::clone(&snow)));

    let (_, first) = get(&h, "/span/12h?station=snowgauge").await;
    let (_, second) = get(&h, "/span/12h?station=snowgauge").await;
    assert_eq!(float1s(&first), vec![7.5, 7.5, 7.6], "{first}");
    assert_eq!(first, second);
    let queries = store.queries();
    assert_eq!(
        queries[1].since, queries[1].tail_start,
        "the second was a hit"
    );
    let asked = snow.asked();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].0, bucket_at(0, 300), "the tail's bucket alone");
}

/// **A prefix rendered while the estimates could not be read is not cached**, so the line
/// comes back on the next request rather than after the TTL. The response is still a `200`
/// with the rest of the element intact (**D-48**).
#[tokio::test]
async fn a_prefix_rendered_without_the_estimates_is_not_cached() {
    let span = || Span {
        prefix: vec![bucket(2, 10.0, 300), bucket(1, 11.0, 300)],
        backfill: Vec::new(),
        tail: None,
    };
    let broken = Arc::new(Estimates {
        broken: true,
        ..Estimates::default()
    });
    for snow in [None, Some(broken)] {
        let store = Recording::new(span());
        let h = handlers_with(Arc::clone(&store), snow);
        for _ in 0..2 {
            let (status, body) = get(&h, "/span/12h?station=snowgauge").await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(float1s(&body), vec![0.0, 0.0], "{body}");
            assert!(body.contains("\"otemp\":10"), "{body}");
        }
        let queries = store.queries();
        assert!(
            queries[1].since < queries[1].tail_start,
            "the second request must miss"
        );
    }
}
