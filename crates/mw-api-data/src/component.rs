//! `api:data`: the spec, the `Serve` body, the state slot and the router.
//!
//! The shape is `api:legacy`'s, for its reasons: `LatestSnapshot` is the one hard need, the
//! read stores are soft and read through `Deferred` (this component is built before the
//! database connects), and the binary owns the [`RouteState`] the listener's table points
//! at, so "the table is mounted" and "the component is running" are one fact.

use std::sync::Arc;

use arc_swap::ArcSwapOption;
use axum::body::Body;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, Response, Uri};
use axum::routing::get;
use axum::Router;
use mw_component::{
    AlertReader, Builder, Capability, CapabilityHandle, ComponentError, ComponentId, ComponentSpec,
    ConfigDigest, Cx, Deferred, ForecastStore, LatestSnapshot, Methods, Need, Provision, Publisher,
    ReadingStore, RouteEntry, RouteManifest, RouteProvider, Scope, Serve, SnowCache, Store,
    Trigger,
};
use tokio_util::sync::CancellationToken;
use tracing::info;

use crate::config::{DataConfig, Directory, StationView, WebsiteView};
use crate::error::{ApiError, NO_WEBSITE};
use crate::history_cache::HistoryCache;
use crate::params::Query;
use crate::stream::{Streams, MAX_STREAMS};

pub const ID: &str = "api:data";

/// A soft handle: the component's `Deferred`, or one handed in directly.
#[derive(Debug, Clone)]
pub enum Source<H: CapabilityHandle> {
    Deferred(Deferred<H>),
    Fixed(Option<H>),
}

impl<H: CapabilityHandle> Source<H> {
    pub fn load(&self) -> Option<H> {
        match self {
            Self::Deferred(d) => d.load(),
            Self::Fixed(h) => h.clone(),
        }
    }
}

/// Everything a request is answered from.
pub struct Handlers {
    pub directory: Arc<Directory>,
    pub snapshot: Arc<dyn LatestSnapshot>,
    pub store: Source<Arc<dyn Store>>,
    pub forecasts: Source<Arc<dyn ForecastStore>>,
    pub alerts: Source<Arc<dyn AlertReader>>,
    pub snow: Source<Arc<dyn SnowCache>>,
    pub history_cache: HistoryCache,
    /// Cancelled when the component stops, which ends every live feed it started.
    pub stop: CancellationToken,
    /// Each website's open live streams, counted against [`crate::stream::MAX_STREAMS`].
    pub streams: Streams,
}

impl std::fmt::Debug for Handlers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handlers")
            .field("websites", &self.directory.websites().len())
            .field("stations", &self.directory.stations().len())
            .finish_non_exhaustive()
    }
}

impl Handlers {
    pub fn reading_store(&self) -> Option<Arc<dyn ReadingStore>> {
        self.store.load().map(|s| s as Arc<dyn ReadingStore>)
    }

    /// The website a request's host resolves to.
    pub fn website(&self, host: &str) -> Result<&WebsiteView, ApiError> {
        self.directory
            .website_for_host(host)
            .ok_or_else(|| ApiError::Unavailable(NO_WEBSITE.into()))
    }

    /// A `{station}` path segment, in this website's scope.
    pub fn station(&self, website: &WebsiteView, raw: &str) -> Result<&StationView, ApiError> {
        self.station_by_id(website, crate::params::station_id(raw)?)
    }

    pub fn station_by_id(&self, website: &WebsiteView, id: i64) -> Result<&StationView, ApiError> {
        self.directory
            .station_in_scope(website, id)
            .ok_or_else(|| ApiError::no_station(id))
    }
}

#[derive(Debug, Default)]
pub struct RouteState {
    handlers: ArcSwapOption<Handlers>,
}

impl RouteState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn handlers(&self) -> Option<Arc<Handlers>> {
        self.handlers.load_full()
    }

    pub fn install(&self, handlers: Arc<Handlers>) {
        self.handlers.store(Some(handlers));
    }

    fn clear(&self) {
        self.handlers.store(None);
    }
}

const PATHS: [&str; 11] = [
    "/data/v2/site",
    "/data/v2/stations",
    "/data/v2/stations/{station}",
    "/data/v2/stations/{station}/reading",
    "/data/v2/stations/{station}/forecast",
    "/data/v2/stations/{station}/alerts",
    "/data/v2/stations/{station}/almanac",
    "/data/v2/stations/{station}/history",
    "/data/v2/readings",
    "/data/v2/readings/stream",
    "/data/v2/metrics",
];

pub fn manifest() -> RouteManifest {
    RouteManifest::new(
        Scope::Any,
        PATHS
            .iter()
            .map(|p| RouteEntry::exact(*p, Methods::READ))
            .chain(crate::grpc::PATHS.iter().map(|p| {
                // Unary methods also answer Connect `GET`, so a cache can keep them.
                let methods = if *p == crate::grpc::WATCH_READINGS {
                    Methods::POST
                } else {
                    Methods::POST.union(Methods::GET)
                };
                RouteEntry::exact(*p, methods)
            }))
            .collect(),
    )
}

pub fn routes(state: Arc<RouteState>) -> Router {
    Router::new()
        .route("/data/v2/site", get(site))
        .route("/data/v2/stations", get(stations))
        .route("/data/v2/stations/{station}", get(station))
        .route("/data/v2/stations/{station}/reading", get(reading))
        .route("/data/v2/stations/{station}/forecast", get(forecast))
        .route("/data/v2/stations/{station}/alerts", get(alerts))
        .route("/data/v2/stations/{station}/almanac", get(almanac))
        .route("/data/v2/stations/{station}/history", get(history))
        .route("/data/v2/readings", get(readings))
        .route("/data/v2/readings/stream", get(readings_stream))
        .route("/data/v2/metrics", get(metrics))
        .merge(crate::grpc::routes())
        .with_state(state)
}

pub fn route_table(state: Arc<RouteState>) -> Result<mw_http::RouteTable, DataPlanError> {
    Ok(mw_http::RouteTable::new(
        ComponentId::new(ID)?,
        manifest(),
        routes(state),
    ))
}

/// What one request carries into an endpoint.
pub struct Ask<'a> {
    pub h: &'a Handlers,
    pub website: &'a WebsiteView,
    pub query: Query,
    pub headers: &'a HeaderMap,
}

impl std::fmt::Debug for Ask<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ask")
            .field("website", &self.website.id)
            .field("query", &self.query)
            .finish_non_exhaustive()
    }
}

impl<'a> Ask<'a> {
    pub fn new(
        h: &'a Handlers,
        uri: &Uri,
        headers: &'a HeaderMap,
        query: Option<&str>,
    ) -> Result<Self, ApiError> {
        let website = h.website(&mw_http::host::of_request(uri, headers))?;
        if !key_matches(&website.json_api_key, headers) {
            return Err(ApiError::NoRoute);
        }
        Ok(Self {
            h,
            website,
            query: Query::parse(query),
            headers,
        })
    }
}

/// The header a JSON request carries the website's key in. Never the query string.
pub const API_KEY_HEADER: &str = "x-api-key";

/// Whether the request's key is the website's. An empty key is the JSON API turned off.
fn key_matches(key: &str, headers: &HeaderMap) -> bool {
    use subtle::ConstantTimeEq as _;
    let Some(sent) = headers.get(API_KEY_HEADER) else {
        return false;
    };
    !key.is_empty() && bool::from(sent.as_bytes().ct_eq(key.as_bytes()))
}

fn unmounted() -> Response<Body> {
    ApiError::Unavailable("Weather data is not available yet.".into()).into_response()
}

/// Resolve the handler set and the website, then answer with `$body`, which reads `$ask`.
macro_rules! answer {
    ($state:expr, $uri:expr, $headers:expr, $query:expr, |$ask:ident| $body:expr) => {{
        let Some(h) = $state.handlers() else {
            return unmounted();
        };
        match Ask::new(&h, &$uri, &$headers, $query) {
            Ok($ask) => ($body).unwrap_or_else(ApiError::into_response),
            Err(e) => e.into_response(),
        }
    }};
}

/// Every unit's label and every metric's label, kind and history.
///
/// Use it to label values: `units` objects give codes, and this gives what to show a person.
#[utoipa::path(
    get,
    path = "/data/v2/metrics",
    tag = "catalogue",
    params(),
    responses(
        (status = 200, body = crate::catalogue::Catalogue, headers(("ETag" = String, description = "Send it back as If-None-Match for a 304 until this changes"), ("Cache-Control" = String, description = "public, max-age=86400"))),
        crate::openapi::NotModified,
        (status = 503, description = "The database cannot be reached, or the website is not set up yet.", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn metrics(
    State(state): State<Arc<RouteState>>,
    uri: Uri,
    headers: HeaderMap,
) -> Response<Body> {
    answer!(state, uri, headers, None, |ask| Ok::<_, ApiError>(
        crate::catalogue::respond(ask.headers)
    ))
}

/// What this website is and which station plays each role.
///
/// The bootstrap call for a display: the title, the primary station's location and time zone with the UTC offset in effect now, the station id of the weather, snow and air-quality roles, and the radar setting. The radar token is public, as on the website's own pages. A portal has no roles: every one is `null`, and the client lists `GET /data/v2/stations` instead.
#[utoipa::path(
    get,
    path = "/data/v2/site",
    tag = "stations",
    params(crate::openapi::UnitParams),
    responses(
        (status = 200, body = crate::site::SiteBody, headers(("ETag" = String, description = "Send it back as If-None-Match for a 304 until this changes"), ("Cache-Control" = String, description = "public, max-age=15"))),
        crate::openapi::NotModified,
        (status = 400, description = "A parameter is wrong. The message says what to use instead.", body = crate::error::ErrorBody),
        (status = 503, description = "The database cannot be reached, or the website is not set up yet.", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn site(
    State(state): State<Arc<RouteState>>,
    uri: Uri,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response<Body> {
    answer!(state, uri, headers, query.as_deref(), |ask| {
        crate::site::handle(&ask)
    })
}

/// The stations this website can see.
///
/// A station's own website sees its weather, snow and air-quality stations; a portal sees every station with a location.
#[utoipa::path(
    get,
    path = "/data/v2/stations",
    tag = "stations",
    params(crate::openapi::UnitParams),
    responses(
        (status = 200, body = crate::station::Stations, headers(("ETag" = String, description = "Send it back as If-None-Match for a 304 until this changes"), ("Cache-Control" = String, description = "public, max-age=15"))),
        crate::openapi::NotModified,
        (status = 400, description = "A parameter is wrong. The message says what to use instead.", body = crate::error::ErrorBody),
        (status = 503, description = "The database cannot be reached, or the website is not set up yet.", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn stations(
    State(state): State<Arc<RouteState>>,
    uri: Uri,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response<Body> {
    answer!(state, uri, headers, query.as_deref(), |ask| {
        crate::station::handle_list(&ask).await
    })
}

/// One station.
///
/// The same as one entry of `GET /data/v2/stations`.
#[utoipa::path(
    get,
    path = "/data/v2/stations/{station}",
    tag = "stations",
    params(crate::openapi::StationPath, crate::openapi::UnitParams),
    responses(
        (status = 200, body = crate::station::StationBody, headers(("ETag" = String, description = "Send it back as If-None-Match for a 304 until this changes"), ("Cache-Control" = String, description = "public, max-age=15"))),
        crate::openapi::NotModified,
        (status = 400, description = "A parameter is wrong. The message says what to use instead.", body = crate::error::ErrorBody),
        (status = 404, description = "No such station on this website, or a station id that is not a number.", body = crate::error::ErrorBody),
        (status = 503, description = "The database cannot be reached, or the website is not set up yet.", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn station(
    State(state): State<Arc<RouteState>>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response<Body> {
    answer!(state, uri, headers, query.as_deref(), |ask| {
        crate::station::handle_one(&ask, &id).await
    })
}

/// A station's latest reading.
///
/// What it measured and the values the server works out from it (`dew_point`, `rain_today`, `snow_24h`, …), in one `values` object.
#[utoipa::path(
    get,
    path = "/data/v2/stations/{station}/reading",
    tag = "readings",
    params(
        crate::openapi::StationPath,
        crate::openapi::UnitParams,
        crate::openapi::MetricsParam,
        crate::openapi::UnitsMapParam
    ),
    responses(
        (status = 200, body = crate::reading::ReadingBody, headers(("ETag" = String, description = "Send it back as If-None-Match for a 304 until this changes"), ("Cache-Control" = String, description = "no-cache"))),
        crate::openapi::NotModified,
        (status = 400, description = "A parameter is wrong. The message says what to use instead.", body = crate::error::ErrorBody),
        (status = 404, description = "No such station on this website, or a station id that is not a number.", body = crate::error::ErrorBody),
        (status = 503, description = "The database cannot be reached, or the website is not set up yet.", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn reading(
    State(state): State<Arc<RouteState>>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response<Body> {
    answer!(state, uri, headers, query.as_deref(), |ask| {
        crate::reading::handle_one(&ask, &id).await
    })
}

/// The latest reading of several stations at once.
///
/// Each entry is the same as `GET /data/v2/stations/{station}/reading`.
#[utoipa::path(
    get,
    path = "/data/v2/readings",
    tag = "readings",
    params(
        crate::openapi::StationsParam,
        crate::openapi::UnitParams,
        crate::openapi::MetricsParam,
        crate::openapi::UnitsMapParam
    ),
    responses(
        (status = 200, body = crate::reading::Readings, headers(("ETag" = String, description = "Send it back as If-None-Match for a 304 until this changes"), ("Cache-Control" = String, description = "no-cache"))),
        crate::openapi::NotModified,
        (status = 400, description = "A parameter is wrong. The message says what to use instead.", body = crate::error::ErrorBody),
        (status = 404, description = "No such station on this website, or a station id that is not a number.", body = crate::error::ErrorBody),
        (status = 503, description = "The database cannot be reached, or the website is not set up yet.", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn readings(
    State(state): State<Arc<RouteState>>,
    uri: Uri,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response<Body> {
    answer!(state, uri, headers, query.as_deref(), |ask| {
        crate::reading::handle_many(&ask).await
    })
}

/// Every reading of several stations as it arrives, as Server-Sent Events.
///
/// The stream opens with each station's current reading, then sends one more each time a station reports. Each reading is one `data:` line holding the same object as an entry of `GET /data/v2/readings` (the `Reading` schema), and a `: keepalive` comment comes whenever 15 seconds pass without an event. The stream ends when the website's settings change; reconnect, then read `GET /data/v2/site` again. A station with nothing new sends nothing, and a slow client skips to the newest reading rather than falling behind.
#[utoipa::path(
    get,
    path = "/data/v2/readings/stream",
    tag = "readings",
    params(
        crate::openapi::StationsParam,
        crate::openapi::UnitParams,
        crate::openapi::MetricsParam,
        crate::openapi::UnitsMapParam
    ),
    responses(
        (status = 200, content_type = "text/event-stream", body = String, description = "One `data: {…}` event per reading, each a `Reading`, and a `: keepalive` comment at most 15 seconds after the last chunk. Ends on a settings change.", headers(("Cache-Control" = String, description = "no-cache"), ("X-Accel-Buffering" = String, description = "no"))),
        (status = 400, description = "A parameter is wrong. The message says what to use instead.", body = crate::error::ErrorBody),
        (status = 404, description = "No such station on this website, or a station id that is not a number.", body = crate::error::ErrorBody),
        (status = 503, description = "Too many live streams are open on this website (retry after `Retry-After` seconds, polling `GET /data/v2/readings` meanwhile), or the website is not set up yet.", body = crate::error::ErrorBody, headers(("Retry-After" = String, description = "30, when too many streams are open"))),
    )
)]
pub(crate) async fn readings_stream(
    State(state): State<Arc<RouteState>>,
    uri: Uri,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response<Body> {
    let Some(h) = state.handlers() else {
        return unmounted();
    };
    Ask::new(&h, &uri, &headers, query.as_deref())
        .and_then(|ask| crate::stream::handle(&h, &ask))
        .unwrap_or_else(ApiError::into_response)
}

/// A station's forecast.
///
/// Daily for ten days, or hourly for the next 24 hours.
#[utoipa::path(
    get,
    path = "/data/v2/stations/{station}/forecast",
    tag = "forecast",
    params(
        crate::openapi::StationPath,
        crate::openapi::SpanParam,
        crate::openapi::ForecastParams,
        crate::openapi::UnitParams
    ),
    responses(
        (status = 200, body = crate::openapi::ForecastAnswer, headers(("ETag" = String, description = "Send it back as If-None-Match for a 304 until this changes"), ("Cache-Control" = String, description = "public, max-age=60"))),
        crate::openapi::NotModified,
        (status = 400, description = "A parameter is wrong. The message says what to use instead.", body = crate::error::ErrorBody),
        (status = 404, description = "No such station on this website, or a station id that is not a number.", body = crate::error::ErrorBody),
        (status = 503, description = "The database cannot be reached, or the website is not set up yet.", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn forecast(
    State(state): State<Arc<RouteState>>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response<Body> {
    answer!(state, uri, headers, query.as_deref(), |ask| {
        crate::forecast::handle(&ask, &id).await
    })
}

/// Active weather alerts for a station's location.
///
/// Most serious first.
#[utoipa::path(
    get,
    path = "/data/v2/stations/{station}/alerts",
    tag = "forecast",
    params(crate::openapi::StationPath),
    responses(
        (status = 200, body = crate::alerts::AlertsBody, headers(("ETag" = String, description = "Send it back as If-None-Match for a 304 until this changes"), ("Cache-Control" = String, description = "public, max-age=60"))),
        crate::openapi::NotModified,
        (status = 404, description = "No such station on this website, or a station id that is not a number.", body = crate::error::ErrorBody),
        (status = 503, description = "The database cannot be reached, or the website is not set up yet.", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn alerts(
    State(state): State<Arc<RouteState>>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response<Body> {
    answer!(state, uri, headers, query.as_deref(), |ask| {
        crate::alerts::handle(&ask, &id).await
    })
}

/// Sunrise, sunset, the moon, and the station's records.
///
/// Sun and moon for today at the station; records over everything it has recorded.
#[utoipa::path(
    get,
    path = "/data/v2/stations/{station}/almanac",
    tag = "forecast",
    params(crate::openapi::StationPath, crate::openapi::UnitParams),
    responses(
        (status = 200, body = crate::almanac::AlmanacBody, headers(("ETag" = String, description = "Send it back as If-None-Match for a 304 until this changes"), ("Cache-Control" = String, description = "public, max-age=60"))),
        crate::openapi::NotModified,
        (status = 400, description = "A parameter is wrong. The message says what to use instead.", body = crate::error::ErrorBody),
        (status = 404, description = "No such station on this website, or a station id that is not a number.", body = crate::error::ErrorBody),
        (status = 503, description = "The database cannot be reached, or the website is not set up yet.", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn almanac(
    State(state): State<Arc<RouteState>>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response<Body> {
    answer!(state, uri, headers, query.as_deref(), |ask| {
        crate::almanac::handle(&ask, &id).await
    })
}

/// A station's readings over a time range, for charts.
///
/// One `time` list and, per metric, one list per summary, all the same length; an empty step is `null`. The range's length picks the stored size it reads from (1 minute up to 6 hours, 5 minutes up to 2 days, 1 hour up to 14 days, else 1 day), and the answer is at most 10,000 points.
#[utoipa::path(
    get,
    path = "/data/v2/stations/{station}/history",
    tag = "readings",
    params(crate::openapi::StationPath, crate::openapi::HistoryParams, crate::openapi::UnitParams),
    responses(
        (status = 200, body = crate::history::History, headers(("ETag" = String, description = "Send it back as If-None-Match for a 304 until this changes"), ("Cache-Control" = String, description = "no-cache while the range reaches now; public, max-age=60 once it is past"))),
        crate::openapi::NotModified,
        (status = 400, description = "A parameter is wrong. The message says what to use instead.", body = crate::error::ErrorBody),
        (status = 404, description = "No such station on this website, or a station id that is not a number.", body = crate::error::ErrorBody),
        (status = 503, description = "The database cannot be reached, or the website is not set up yet.", body = crate::error::ErrorBody),
    )
)]
pub(crate) async fn history(
    State(state): State<Arc<RouteState>>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response<Body> {
    answer!(state, uri, headers, query.as_deref(), |ask| {
        crate::history::handle(&ask, &id).await
    })
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DataPlanError {
    #[error("`{ID}` is not a usable component id")]
    Id(#[from] mw_component::ComponentIdError),

    #[error(
        "the v2 route table's state slot was not built, so `{ID}` has nowhere to install \
         its handlers. `crate::boot` builds it beside the listener."
    )]
    NoRouteState,
}

pub fn register<C: DataConfig>(cfg: &C, out: &mut Vec<ComponentSpec>) -> Result<(), DataPlanError> {
    if !cfg.has_latest_snapshot() {
        info!(
            "no component in this configuration provides LatestSnapshot, so `{ID}` is not \
             planned -- its hard need would refuse the whole configuration"
        );
        return Ok(());
    }
    let state = Arc::clone(cfg.data_route_state().ok_or(DataPlanError::NoRouteState)?);
    let id = ComponentId::new(ID)?;
    let websites = cfg.data_websites().to_vec();
    let stations = cfg.data_stations().to_vec();
    let listener = cfg.data_listener();
    let digest = ConfigDigest::of(&digest_input(&websites, &stations, listener));
    let directory = Arc::new(Directory::new(websites, stations, listener));

    out.push(
        ComponentSpec::new(
            id,
            Trigger::Service,
            Builder::serve(move |cx| {
                let state = Arc::clone(&state);
                let directory = Arc::clone(&directory);
                async move {
                    let routes = cx.publisher::<Arc<dyn RouteProvider>>()?;
                    let streams =
                        Streams::new(directory.websites().iter().map(|w| w.id), MAX_STREAMS);
                    let handlers = Handlers {
                        directory,
                        snapshot: cx.hard::<Arc<dyn LatestSnapshot>>()?,
                        store: Source::Deferred(cx.deferred::<Arc<dyn Store>>()?),
                        forecasts: Source::Deferred(cx.deferred::<Arc<dyn ForecastStore>>()?),
                        alerts: Source::Deferred(cx.deferred::<Arc<dyn AlertReader>>()?),
                        snow: Source::Deferred(cx.deferred::<Arc<dyn SnowCache>>()?),
                        history_cache: HistoryCache::new(),
                        stop: CancellationToken::new(),
                        streams,
                    };
                    info!(
                        websites = handlers.directory.websites().len(),
                        stations = handlers.directory.stations().len(),
                        "the v2 data API is mounted"
                    );
                    Ok(Data {
                        state,
                        routes,
                        handlers: Arc::new(handlers),
                    })
                }
            }),
        )
        .requires([
            Need::hard(Capability::LatestSnapshot),
            Need::soft(Capability::ReadingStore),
            Need::soft(Capability::ForecastStore),
            Need::soft(Capability::AlertReader),
            Need::soft(Capability::SnowCache),
        ])
        .provides([Provision::routes(manifest())])
        .config_digest(digest),
    );
    Ok(())
}

fn digest_input(
    websites: &[WebsiteView],
    stations: &[StationView],
    listener: crate::config::Listener,
) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(256 + websites.len() * 192 + stations.len() * 96);
    let _ = write!(out, "listener={}:{}", listener.tls, listener.port);
    for w in websites {
        let _ = write!(
            out,
            "|website={} {} {} {} {} {:?} {:?} {:?} {} {} {} {} {} {:?} {:?}",
            w.id,
            w.name,
            w.hostname,
            w.page_title,
            w.is_portal,
            w.primary_station,
            w.snow_station,
            w.air_quality_station,
            w.units.key(),
            w.snow_enabled,
            w.air_quality_enabled,
            w.radar_enabled,
            w.radar_token,
            w.about_html,
            w.json_api_key,
        );
    }
    for s in stations {
        let _ = write!(
            out,
            "|station={} {} {} {} {} {:?} {:?} {:?} {:?}",
            s.id,
            s.key,
            s.name,
            s.device_type,
            s.enabled,
            s.latitude.map(f64::to_bits),
            s.longitude.map(f64::to_bits),
            s.altitude_m.map(f64::to_bits),
            s.timezone,
        );
    }
    out
}

#[derive(Debug)]
struct Mounted;

impl RouteProvider for Mounted {}

struct Data {
    state: Arc<RouteState>,
    routes: Publisher<Arc<dyn RouteProvider>>,
    handlers: Arc<Handlers>,
}

impl std::fmt::Debug for Data {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Data").finish_non_exhaustive()
    }
}

impl Serve for Data {
    fn serve(
        self: Box<Self>,
        cx: Cx,
    ) -> mw_component::BoxFuture<'static, Result<(), ComponentError>> {
        Box::pin(async move {
            self.state.install(Arc::clone(&self.handlers));
            self.routes
                .publish(Arc::new(Mounted) as Arc<dyn RouteProvider>);
            cx.cancelled().await;
            self.handlers.stop.cancel();
            self.routes.revoke();
            self.state.clear();
            info!("the v2 data API is unmounted");
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests::{station, website};
    use crate::config::Listener;
    use mw_types::units::{Preset, UnitChoice};

    #[derive(Debug)]
    struct Cfg {
        websites: Vec<WebsiteView>,
        stations: Vec<StationView>,
        state: Option<Arc<RouteState>>,
        snapshot: bool,
    }

    impl DataConfig for Cfg {
        fn data_websites(&self) -> &[WebsiteView] {
            &self.websites
        }
        fn data_stations(&self) -> &[StationView] {
            &self.stations
        }
        fn data_listener(&self) -> Listener {
            Listener {
                port: 8080,
                tls: false,
            }
        }
        fn data_route_state(&self) -> Option<&Arc<RouteState>> {
            self.state.as_ref()
        }
        fn has_latest_snapshot(&self) -> bool {
            self.snapshot
        }
    }

    fn cfg() -> Cfg {
        Cfg {
            websites: vec![website(1, "backyard.test")],
            stations: vec![station(1, "davis", Some((39.7, -105.0)))],
            state: Some(Arc::new(RouteState::new())),
            snapshot: true,
        }
    }

    fn plan(cfg: &Cfg) -> Vec<ComponentSpec> {
        let mut out = Vec::new();
        register(cfg, &mut out).expect("plans");
        out
    }

    #[test]
    fn the_hard_need_is_exactly_the_snapshot_and_the_rest_are_soft_reads() {
        let spec = plan(&cfg()).pop().expect("one spec");
        assert_eq!(spec.id.as_str(), ID);
        let hard: Vec<Capability> = spec.hard_needs().map(|n| n.capability).collect();
        assert_eq!(hard, vec![Capability::LatestSnapshot]);
        assert!(spec
            .requires
            .iter()
            .all(|n| n.access == mw_component::Access::Read));
        assert_eq!(
            spec.provides[0].detail,
            mw_component::ProvisionDetail::Routes(manifest())
        );
    }

    #[test]
    fn json_paths_are_read_only_under_data_v2_and_grpc_methods_are_posts_and_unary_gets() {
        let m = manifest();
        assert_eq!(m.scope, Scope::Any);
        assert_eq!(m.entries.len(), PATHS.len() + crate::grpc::PATHS.len());
        for e in &m.entries {
            if e.pattern.starts_with("/data/v2/") {
                assert_eq!(e.methods, Methods::READ, "{}", e.pattern);
            } else {
                assert!(
                    e.pattern.starts_with("/modernweather.data.v2.WeatherData/"),
                    "{}",
                    e.pattern
                );
                let want = if e.pattern == crate::grpc::WATCH_READINGS {
                    Methods::POST
                } else {
                    Methods::POST.union(Methods::GET)
                };
                assert_eq!(e.methods, want, "{}", e.pattern);
            }
        }
        let table = route_table(Arc::new(RouteState::new())).expect("a table");
        assert_eq!(table.owner().as_str(), ID);
        assert!(!table.is_catch_all());
    }

    #[test]
    fn the_digest_follows_the_units_and_every_row() {
        let base = plan(&cfg())[0].config_digest;
        let mut metric = cfg();
        metric.websites[0].units = UnitChoice::from_preset(Preset::Metric);
        assert_ne!(plan(&metric)[0].config_digest, base, "the website's units");
        let mut raised = cfg();
        raised.stations[0].altitude_m = Some(1600.0);
        assert_ne!(
            plan(&raised)[0].config_digest,
            base,
            "the station's altitude"
        );
        let mut retyped = cfg();
        retyped.stations[0].device_type = "snowgauge".into();
        assert_ne!(
            plan(&retyped)[0].config_digest,
            base,
            "the station's device type"
        );
    }

    #[test]
    fn the_digest_follows_the_websites_snow_air_quality_and_radar_settings() {
        let base = plan(&cfg())[0].config_digest;
        type Change = fn(&mut WebsiteView);
        let changes: [(&str, Change); 6] = [
            ("snow_enabled", |w| w.snow_enabled = true),
            ("air_quality_enabled", |w| w.air_quality_enabled = true),
            ("radar_enabled", |w| w.radar_enabled = true),
            ("radar_token", |w| w.radar_token = "abc".into()),
            ("about_html", |w| w.about_html = "<p>Hi</p>".into()),
            ("json_api_key", |w| w.json_api_key = "k".into()),
        ];
        for (field, change) in changes {
            let mut changed = cfg();
            change(&mut changed.websites[0]);
            assert_ne!(plan(&changed)[0].config_digest, base, "{field}");
        }
    }

    #[test]
    fn no_snapshot_provider_plans_nothing_and_no_slot_is_refused() {
        let mut none = cfg();
        none.snapshot = false;
        assert!(plan(&none).is_empty());
        let mut no_slot = cfg();
        no_slot.state = None;
        assert_eq!(
            register(&no_slot, &mut Vec::new()),
            Err(DataPlanError::NoRouteState)
        );
    }
}

#[cfg(test)]
mod api_key_tests {
    use axum::http::{header, HeaderName, StatusCode};
    use mw_types::StationKey;

    use super::API_KEY_HEADER;
    use crate::config::WebsiteView;
    use crate::testing::{get_bytes, open, reading, site, station, Db, World, API_KEY};

    fn world(key: &str) -> World {
        World {
            websites: vec![WebsiteView {
                primary_station: Some(StationKey::new("backyard")),
                json_api_key: key.into(),
                ..site(1, "backyard.test")
            }],
            stations: vec![station(2, "backyard", Some((39.7, -105.0)))],
            snapshots: vec![(StationKey::new("backyard"), reading("backyard", 1))],
            db: Some(Db::default()),
        }
    }

    const STREAM: &str = "/data/v2/readings/stream?stations=2";
    const PATHS: [&str; 3] = ["/data/v2/stations", "/data/v2/stations/2/reading", STREAM];
    const KEY: HeaderName = HeaderName::from_static(API_KEY_HEADER);

    /// The listener's own 404, so the route looks absent.
    async fn assert_hidden(world: World, path: &str, request: &[(HeaderName, &str)]) {
        let h = world.handlers();
        let (status, headers, body) = get_bytes(&h, "backyard.test", path, request).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path} {request:?}");
        assert_eq!(headers[header::CONTENT_TYPE], "text/plain; charset=utf-8");
        assert_eq!(&body[..], mw_http::NOT_FOUND_BODY.as_bytes());
    }

    #[tokio::test(start_paused = true)]
    async fn an_empty_key_is_off_whatever_is_sent() {
        for path in PATHS {
            assert_hidden(world(""), path, &[(KEY, "")]).await;
            assert_hidden(world(""), path, &[(KEY, API_KEY)]).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_wrong_key_is_404() {
        for path in PATHS {
            assert_hidden(world(API_KEY), path, &[(KEY, "nope")]).await;
            assert_hidden(world(API_KEY), path, &[(KEY, "test-json-api-ke")]).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn no_header_another_header_or_the_key_in_the_query_is_404() {
        let h = world(API_KEY).handlers();
        let state = std::sync::Arc::new(crate::component::RouteState::new());
        state.install(h);
        for path in [
            "/data/v2/stations".to_string(),
            format!("/data/v2/stations?x-api-key={API_KEY}&api_key={API_KEY}&key={API_KEY}"),
            format!("{STREAM}&x-api-key={API_KEY}"),
        ] {
            for bearer in [None, Some(format!("Bearer {API_KEY}"))] {
                let mut request =
                    axum::http::Request::get(&path).header(header::HOST, "backyard.test");
                if let Some(b) = &bearer {
                    request = request.header(header::AUTHORIZATION, b);
                }
                let request = request.body(axum::body::Body::empty()).expect("a request");
                let response = tower::ServiceExt::oneshot(crate::routes(state.clone()), request)
                    .await
                    .expect("infallible");
                assert_eq!(
                    response.status(),
                    StatusCode::NOT_FOUND,
                    "{path} {bearer:?}"
                );
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_right_key_is_answered() {
        let h = world("a-different-key").handlers();
        for path in ["/data/v2/stations", "/data/v2/stations/2/reading"] {
            let (status, _, _) =
                get_bytes(&h, "backyard.test", path, &[(KEY, "a-different-key")]).await;
            assert_eq!(status, StatusCode::OK, "{path}");
        }
        let (status, headers, _) =
            open(&h, "backyard.test", STREAM, &[(KEY, "a-different-key")]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CONTENT_TYPE], "text/event-stream");
    }

    #[tokio::test]
    async fn no_website_is_still_the_json_503() {
        let mut w = world(API_KEY);
        w.websites.clear();
        let h = w.handlers();
        let (status, _, body) =
            crate::testing::get(&h, "backyard.test", "/data/v2/stations", &[]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["summary"], crate::error::NO_WEBSITE);
    }
}
