//! `GET /data/v2/readings/stream`: the [`live`](crate::live) feed as Server-Sent Events.
//!
//! One `data:` event per reading, each the object `GET /data/v2/readings` gives for that
//! station, and a keepalive comment whenever 15 seconds pass without one. The stream ends
//! when the component stops, which is how a settings change reaches an open panel: it
//! reconnects to the new handler set.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, HeaderName, HeaderValue, Response};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse as _;
use mw_types::WebsiteId;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_stream::StreamExt as _;
use tracing::warn;

use crate::component::{Ask, Handlers};
use crate::error::ApiError;
use crate::{live, params};

/// At most this many open streams per website: panels and, later, website visitors.
pub const MAX_STREAMS: usize = 256;

/// The longest a client waits between two chunks while nothing changes.
const KEEPALIVE: Duration = Duration::from_secs(15);

const BUSY: &str =
    "Too many live streams are open on this website. Poll /data/v2/readings and try again shortly.";

/// One semaphore per website, built with the handler set.
#[derive(Debug)]
pub struct Streams(BTreeMap<WebsiteId, Arc<Semaphore>>);

impl Streams {
    pub fn new(websites: impl IntoIterator<Item = WebsiteId>, limit: usize) -> Self {
        Self(
            websites
                .into_iter()
                .map(|id| (id, Arc::new(Semaphore::new(limit))))
                .collect(),
        )
    }

    /// A place for one more stream on `website`, held until the stream is dropped.
    pub fn try_open(&self, website: WebsiteId) -> Option<OwnedSemaphorePermit> {
        Arc::clone(self.0.get(&website)?).try_acquire_owned().ok()
    }
}

pub fn handle(h: &Arc<Handlers>, ask: &Ask<'_>) -> Result<Response<Body>, ApiError> {
    let choice = params::units(&ask.query, ask.website.units)?;
    let only = params::metrics(&ask.query)?;
    let units_map = params::units_map(&ask.query)?;
    let ids = params::stations(&ask.query)?;
    let permit = h
        .streams
        .try_open(ask.website.id)
        .ok_or_else(|| ApiError::Busy(BUSY.into()))?;
    let feed = live::start(h, ask.website, choice, only, ids.as_deref(), units_map)?;
    let events = feed.filter_map(move |body| {
        // The stream owns the permit, so a client going away frees its place.
        let _held = &permit;
        match serde_json::to_string(&body) {
            Ok(json) => Some(Ok::<_, Infallible>(Event::default().data(json))),
            Err(e) => {
                warn!(station = body.station, error = %e, "a live reading did not encode");
                None
            }
        }
    });
    let mut response = Sse::new(events)
        .keep_alive(KeepAlive::new().interval(KEEPALIVE).text("keepalive"))
        .into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::body::{Body, BodyDataStream};
    use axum::http::{header, Request, StatusCode};
    use mw_types::{StationKey, WebsiteId};
    use serde_json::Value;
    use tokio::time::{timeout, Duration, Instant};
    use tokio_stream::StreamExt as _;
    use tower::ServiceExt as _;

    use crate::component::{Handlers, RouteState};
    use crate::config::WebsiteView;
    use crate::testing::{get, open, reading, site, station, Db, Live, World};

    const PATH: &str = "/data/v2/readings/stream";

    fn world() -> World {
        let backyard = StationKey::new("backyard");
        let gauge = StationKey::new("gauge");
        let mut r = reading("backyard", 1);
        r.out_temp = Some(50.0);
        r.out_humidity = Some(40.0);
        let mut g = reading("gauge", 2);
        g.out_temp = Some(31.0);
        let roles = |id, host| WebsiteView {
            primary_station: Some(backyard.clone()),
            snow_station: Some(gauge.clone()),
            ..site(id, host)
        };
        World {
            websites: vec![roles(1, "backyard.test"), roles(2, "other.test")],
            stations: vec![
                station(2, "backyard", Some((39.7, -105.0))),
                station(3, "gauge", None),
            ],
            snapshots: vec![(backyard.clone(), r), (gauge.clone(), g)],
            db: Some(Db::default()),
        }
    }

    async fn chunk(body: &mut BodyDataStream) -> Option<String> {
        body.next()
            .await
            .map(|c| String::from_utf8(c.expect("a chunk").to_vec()).expect("utf-8"))
    }

    /// One `data:` event's JSON.
    fn event(chunk: &str) -> Value {
        let json = chunk
            .strip_prefix("data: ")
            .and_then(|c| c.strip_suffix("\n\n"))
            .unwrap_or_else(|| panic!("not one data event: {chunk:?}"));
        assert!(!json.contains('\n'), "one line: {chunk:?}");
        serde_json::from_str(json).expect("json")
    }

    async fn next_event(body: &mut BodyDataStream) -> Value {
        event(&chunk(body).await.expect("an event"))
    }

    fn published(live: &Live, out_temp: f32) {
        let mut next = reading("backyard", 0);
        next.out_temp = Some(out_temp);
        live.publish(WebsiteId::new(1), "backyard", next);
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_events_are_each_stations_current_reading() {
        let h = world().handlers();
        let (status, _, mut body) = open(&h, "backyard.test", PATH, &[]).await;
        assert_eq!(status, StatusCode::OK);
        let mut events = vec![next_event(&mut body).await, next_event(&mut body).await];
        events.sort_by_key(|e| e["station"].as_i64());
        let (_, _, readings) = get(&h, "backyard.test", "/data/v2/readings", &[]).await;
        assert_eq!(Value::Array(events), readings["readings"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_published_reading_is_the_next_event() {
        let (h, live) = world().live();
        let (_, _, mut body) = open(&h, "backyard.test", PATH, &[]).await;
        next_event(&mut body).await;
        next_event(&mut body).await;
        published(&live, 61.5);
        let e = next_event(&mut body).await;
        assert_eq!(e["station"], 2);
        assert_eq!(e["values"]["out_temp"], 61.5);
    }

    #[tokio::test(start_paused = true)]
    async fn a_keepalive_comes_at_most_fifteen_seconds_after_the_last_chunk() {
        let (h, live) = world().live();
        let (_, _, mut body) = open(&h, "backyard.test", PATH, &[]).await;
        next_event(&mut body).await;
        next_event(&mut body).await;
        let start = Instant::now();

        assert!(
            timeout(Duration::from_secs(14), body.next()).await.is_err(),
            "nothing within 14 s"
        );
        let keepalive = chunk(&mut body).await.expect("a keepalive");
        assert!(keepalive.starts_with(':'), "{keepalive:?}");
        assert_eq!(start.elapsed(), Duration::from_secs(15));

        tokio::time::sleep(Duration::from_secs(5)).await;
        published(&live, 61.5);
        assert_eq!(next_event(&mut body).await["station"], 2);
        let at = Instant::now();
        // Neither station's reading is sent again: the next two chunks are keepalives,
        // each 15 s after the one before.
        for n in 1..=2 {
            let c = chunk(&mut body).await.expect("a keepalive");
            assert_eq!(c, ": keepalive\n\n");
            assert_eq!(at.elapsed(), Duration::from_secs(15 * n));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn units_map_and_metrics_apply_to_each_event() {
        let (h, live) = world().live();
        let (_, _, mut body) = open(
            &h,
            "backyard.test",
            &format!("{PATH}?stations=2&units_map=false&metrics=out_temp"),
            &[],
        )
        .await;
        published(&live, 61.5);
        for _ in 0..2 {
            let e = next_event(&mut body).await;
            assert!(e.get("units").is_none(), "{e}");
            let values = e["values"].as_object().expect("values");
            assert_eq!(values.keys().collect::<Vec<_>>(), ["out_temp"]);
            if values["out_temp"] == 61.5 {
                return;
            }
        }
        panic!("the published reading never came");
    }

    #[tokio::test(start_paused = true)]
    async fn the_headers_keep_proxies_from_buffering_and_there_is_no_etag() {
        let h = world().handlers();
        let (_, headers, _body) = open(&h, "backyard.test", PATH, &[]).await;
        assert_eq!(headers[header::CONTENT_TYPE], "text/event-stream");
        assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
        assert_eq!(headers["x-accel-buffering"], "no");
        assert!(headers.get(header::ETAG).is_none());
    }

    /// Compression would buffer events until a block filled, so the real layer must skip it.
    #[tokio::test(start_paused = true)]
    async fn the_mounted_router_does_not_compress_the_stream() {
        let h = world().handlers();
        let state = Arc::new(RouteState::new());
        state.install(Arc::clone(&h));
        let (mount, _) = mw_http::Mount::new(
            vec![crate::route_table(state).expect("a table")],
            mw_http::HostTable::new([("backyard.test".to_string(), WebsiteId::new(1))]),
        )
        .expect("mounts");
        let response = mount
            .router()
            .oneshot(
                Request::get(PATH)
                    .header(header::HOST, "backyard.test")
                    .header(crate::component::API_KEY_HEADER, crate::testing::API_KEY)
                    .header(header::ACCEPT_ENCODING, "gzip")
                    .body(Body::empty())
                    .expect("a request"),
            )
            .await
            .expect("infallible");
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers().get(header::CONTENT_ENCODING).is_none());
        let mut body = response.into_body().into_data_stream();
        next_event(&mut body).await;

        // The same layer does compress an ordinary answer, so the check above means something.
        let response = mount
            .router()
            .oneshot(
                Request::get("/data/v2/metrics")
                    .header(header::HOST, "backyard.test")
                    .header(crate::component::API_KEY_HEADER, crate::testing::API_KEY)
                    .header(header::ACCEPT_ENCODING, "gzip")
                    .body(Body::empty())
                    .expect("a request"),
            )
            .await
            .expect("infallible");
        assert_eq!(response.headers()[header::CONTENT_ENCODING], "gzip");
    }

    #[tokio::test(start_paused = true)]
    async fn a_bad_request_is_a_json_error_before_any_stream() {
        let h = world().handlers();
        for (path, want) in [
            (format!("{PATH}?stations=99"), StatusCode::NOT_FOUND),
            (format!("{PATH}?units=imperial"), StatusCode::BAD_REQUEST),
        ] {
            let (status, headers, body) = get(&h, "backyard.test", &path, &[]).await;
            assert_eq!(status, want, "{path}");
            assert_eq!(headers[header::CONTENT_TYPE], "application/json");
            assert!(body["summary"].is_string(), "{body}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_the_component_ends_the_stream() {
        let h = world().handlers();
        let (_, _, mut body) = open(&h, "backyard.test", PATH, &[]).await;
        next_event(&mut body).await;
        next_event(&mut body).await;
        h.stop.cancel();
        assert_eq!(chunk(&mut body).await, None);
    }

    fn limited(limit: usize) -> Arc<Handlers> {
        world().live_with_limit(limit).0
    }

    #[tokio::test(start_paused = true)]
    async fn past_the_limit_is_busy_until_a_stream_closes() {
        let h = limited(2);
        let (_, _, first) = open(&h, "backyard.test", PATH, &[]).await;
        let (_, _, _second) = open(&h, "backyard.test", PATH, &[]).await;

        let (status, headers, body) = get(&h, "backyard.test", PATH, &[]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(headers[header::RETRY_AFTER], "30");
        assert_eq!(
            body,
            serde_json::json!({
                "summary": "Too many live streams are open on this website. Poll /data/v2/readings and try again shortly.",
                "detail": null,
            })
        );

        // The client going away drops the body, and with it the stream's place.
        drop(first);
        let (status, _, _third) = open(&h, "backyard.test", PATH, &[]).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test(start_paused = true)]
    async fn another_websites_streams_do_not_count() {
        let h = limited(1);
        let (_, _, _one) = open(&h, "backyard.test", PATH, &[]).await;
        let (status, _, _two) = open(&h, "other.test", PATH, &[]).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _, _) = open(&h, "backyard.test", PATH, &[]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }
}
