//! `/api/alerts` through the real router: the response shape, the `station_id` errors
//! `/forecast` gives, `Cache-Control`, and the database-down answer.

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::{DateTime, Utc};
use mw_api_legacy::config::{Directory, Listener, StationView, WebsiteView};
use mw_api_legacy::{Handlers, RouteState, SpanCache};
use mw_component::{
    Alert, AlertReader, BoxFuture, BuildCx, Capability, CapabilityAccess, CapabilityPublisher,
    CapabilitySlot, ComponentId, Cx, ForecastStore, Generation, LatestSnapshot, Need, Snapshot,
    SnapshotKey, SnapshotTable, SnowCache, Store, StoreError,
};
use mw_types::{StationKey, WebsiteId};
use tower::ServiceExt as _;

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

/// Answers a fixed list and records which station was asked for.
#[derive(Debug)]
struct Fixed {
    rows: Vec<Alert>,
    asked: Mutex<Vec<String>>,
}

impl AlertReader for Fixed {
    fn current_alerts<'a>(
        &'a self,
        station: &'a StationKey,
        _now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<Vec<Alert>, StoreError>> {
        self.asked
            .lock()
            .expect("not poisoned")
            .push(station.as_str().to_string());
        let rows = self.rows.clone();
        Box::pin(async move { Ok(rows) })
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

fn station(id: i64, key: &str) -> StationView {
    StationView {
        id,
        key: StationKey::new(key),
        name: key.into(),
        kind: "davis".into(),
        enabled: true,
        latitude: Some(39.9),
        longitude: Some(-105.5),
        timezone: Some("America/Denver".into()),
    }
}

fn winter_storm() -> Alert {
    Alert {
        alert_id: "WSW-1".into(),
        issued_at: Some(DateTime::from_timestamp(1_796_482_800, 0).expect("valid")),
        begins_at: Some(DateTime::from_timestamp(1_796_493_600, 0).expect("valid")),
        expires_at: Some(DateTime::from_timestamp(1_796_562_000, 0).expect("valid")),
        name: "WINTER STORM WARNING".into(),
        color: "FF69B4".into(),
        body: "* WHAT...Heavy snow.\n\n* WHERE...Foothills.\n".into(),
        body_full: "URGENT - WINTER WEATHER MESSAGE\nNational Weather Service Boulder CO\n".into(),
        data: r#"{"id":"WSW-1","details":{"type":"WS.W"}}"#.into(),
    }
}

/// `reader` is `None` for a database that is down.
fn handlers(reader: Option<Arc<Fixed>>) -> Arc<Handlers> {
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
            slot(Capability::ReadingStore, None),
            slot(Capability::ForecastStore, None),
            slot(
                Capability::AlertReader,
                reader.map(|r| published(Arc::new(r as Arc<dyn AlertReader>))),
            ),
            slot(Capability::SnowCache, None),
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
            vec![station(1, "davis-full"), station(2, "backyard")],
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

struct Got {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

async fn get(handlers: &Arc<Handlers>, path: &str) -> Got {
    let state = Arc::new(RouteState::new());
    state.install_for_test(Arc::clone(handlers));
    let response = mw_api_legacy::routes(state)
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
    let headers = response.headers().clone();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("a small body")
        .to_vec();
    Got {
        status,
        headers,
        body,
    }
}

fn fixed(rows: Vec<Alert>) -> Arc<Fixed> {
    Arc::new(Fixed {
        rows,
        asked: Mutex::new(Vec::new()),
    })
}

#[tokio::test]
async fn the_response_has_the_spec_shape_and_is_not_cached() {
    let reader = fixed(vec![winter_storm()]);
    let got = get(
        &handlers(Some(Arc::clone(&reader))),
        "/api/alerts?station_id=2",
    )
    .await;

    assert_eq!(got.status, StatusCode::OK);
    assert_eq!(got.headers[header::CONTENT_TYPE], "application/json");
    let cache = got.headers[header::CACHE_CONTROL].to_str().expect("ascii");
    assert!(cache.contains("no-store"), "{cache}");
    let json: serde_json::Value = serde_json::from_slice(&got.body).expect("JSON");
    assert_eq!(
        json,
        serde_json::json!({
            "alerts": [{
                "id": "WSW-1",
                "level": "warning",
                "name": "Winter Storm Warning",
                "begins_at": "2026-12-05T18:00:00Z",
                "expires_at": "2026-12-06T13:00:00Z",
                "issued_at": "2026-12-05T15:00:00Z",
                "office": "National Weather Service Boulder CO",
                "sections": { "what": "Heavy snow.", "where": "Foothills." },
                "summary": "WHAT...Heavy snow.\n\nWHERE...Foothills.",
                "full_text": "URGENT - WINTER WEATHER MESSAGE\nNational Weather Service Boulder CO\n"
            }]
        })
    );
    assert_eq!(
        *reader.asked.lock().expect("not poisoned"),
        vec!["backyard"]
    );
}

#[tokio::test]
async fn no_alerts_is_an_empty_list() {
    let got = get(
        &handlers(Some(fixed(Vec::new()))),
        "/api/alerts?station_id=1",
    )
    .await;
    assert_eq!(got.status, StatusCode::OK);
    assert_eq!(got.body, b"{\"alerts\":[]}\n");
}

#[tokio::test]
async fn without_a_station_id_the_websites_primary_station_is_used() {
    let reader = fixed(Vec::new());
    let got = get(&handlers(Some(Arc::clone(&reader))), "/api/alerts").await;
    assert_eq!(got.status, StatusCode::OK);
    assert_eq!(
        *reader.asked.lock().expect("not poisoned"),
        vec!["davis-full"]
    );
}

/// The same status, body and content type as `/forecast` for the same bad input.
#[tokio::test]
async fn station_id_errors_match_the_forecast_endpoint() {
    let h = handlers(Some(fixed(Vec::new())));
    for query in ["station_id=abc", "station_id=99"] {
        let alerts = get(&h, &format!("/api/alerts?{query}")).await;
        let forecast = get(&h, &format!("/forecast/24?{query}")).await;
        assert_eq!(alerts.status, forecast.status, "{query}");
        assert_eq!(alerts.body, forecast.body, "{query}");
        assert_eq!(
            alerts.headers.get(header::CONTENT_TYPE),
            forecast.headers.get(header::CONTENT_TYPE),
            "{query}"
        );
    }
}

#[tokio::test]
async fn a_database_that_is_down_is_a_503_with_a_json_error() {
    let got = get(&handlers(None), "/api/alerts?station_id=1").await;
    assert_eq!(got.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(got.headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(
        got.body,
        b"{\"error\":\"Weather alerts are unavailable\"}\n"
    );
}
