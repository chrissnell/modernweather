//! `modernweather.data.v2.WeatherData`: the v2 API over gRPC, answered by the same query
//! layer as the JSON routes.
//!
//! Written out over `tonic::server::Grpc` and mounted as `POST` routes on the shared
//! listener, as `mw-collector` serves `collector.v1.Collector`: `mw-proto` generates the
//! messages and no service. The request's `:authority` selects the website, as an HTTP
//! `Host` does.

pub mod convert;
mod watch;

use std::future::Future;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::routing::post;
use axum::Router;
use chrono::Utc;
use mw_component::BoxFuture;
use mw_proto::wire::modernweather::data::v2 as pb;
use tonic::server::{Grpc, UnaryService};
use tonic::Status;

use crate::component::{Handlers, RouteState};
use crate::config::WebsiteView;
use crate::error::ApiError;
use crate::{alerts, almanac, catalogue, forecast, history, reading, site, station};

pub const SERVICE: &str = "modernweather.data.v2.WeatherData";

pub const GET_SITE: &str = "/modernweather.data.v2.WeatherData/GetSite";
pub const LIST_STATIONS: &str = "/modernweather.data.v2.WeatherData/ListStations";
pub const GET_STATION: &str = "/modernweather.data.v2.WeatherData/GetStation";
pub const GET_READING: &str = "/modernweather.data.v2.WeatherData/GetReading";
pub const GET_READINGS: &str = "/modernweather.data.v2.WeatherData/GetReadings";
pub const GET_HISTORY: &str = "/modernweather.data.v2.WeatherData/GetHistory";
pub const GET_FORECAST: &str = "/modernweather.data.v2.WeatherData/GetForecast";
pub const GET_ALERTS: &str = "/modernweather.data.v2.WeatherData/GetAlerts";
pub const GET_ALMANAC: &str = "/modernweather.data.v2.WeatherData/GetAlmanac";
pub const GET_CATALOG: &str = "/modernweather.data.v2.WeatherData/GetCatalog";
/// The largest request body decoded. No request in this service needs more than a few KB;
/// a station list long enough to cost real work is refused before it is read.
pub const MAX_REQUEST: usize = 64 * 1024;

pub const WATCH_READINGS: &str = "/modernweather.data.v2.WeatherData/WatchReadings";

pub const PATHS: [&str; 11] = [
    GET_SITE,
    LIST_STATIONS,
    GET_STATION,
    GET_READING,
    GET_READINGS,
    GET_HISTORY,
    GET_FORECAST,
    GET_ALERTS,
    GET_ALMANAC,
    GET_CATALOG,
    WATCH_READINGS,
];

pub fn routes() -> Router<Arc<RouteState>> {
    Router::new()
        .route(GET_SITE, rpc(get_site))
        .route(LIST_STATIONS, rpc(list_stations))
        .route(GET_STATION, rpc(get_station))
        .route(GET_READING, rpc(get_reading))
        .route(GET_READINGS, rpc(get_readings))
        .route(GET_HISTORY, rpc(get_history))
        .route(GET_FORECAST, rpc(get_forecast))
        .route(GET_ALERTS, rpc(get_alerts))
        .route(GET_ALMANAC, rpc(get_almanac))
        .route(GET_CATALOG, rpc(get_catalog))
        .route(WATCH_READINGS, post(watch::handle))
}

/// The handler set and the website the request's authority names.
fn resolve(state: &RouteState, request: &Request) -> Result<(Arc<Handlers>, WebsiteView), Status> {
    let h = state
        .handlers()
        .ok_or_else(|| Status::unavailable("Weather data is not available yet."))?;
    let host = mw_http::host::of_request(request.uri(), request.headers());
    let website = h.website(&host).map_err(|e| e.to_status())?.clone();
    Ok((h, website))
}

/// A unary method as a `POST` route: `f` answers the decoded request for the website.
fn rpc<Req, Resp, F, Fut>(f: F) -> axum::routing::MethodRouter<Arc<RouteState>>
where
    Req: prost::Message + Default + Send + 'static,
    Resp: prost::Message + Send + 'static,
    F: Fn(Arc<Handlers>, WebsiteView, Req) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<Resp, ApiError>> + Send + 'static,
{
    post(
        move |State(state): State<Arc<RouteState>>, request: Request| {
            let f = f.clone();
            async move {
                let (h, website) = match resolve(&state, &request) {
                    Ok(r) => r,
                    Err(status) => return status.into_http::<Body>(),
                };
                let mut grpc = Grpc::new(tonic_prost::ProstCodec::<Resp, Req>::default())
                    .max_decoding_message_size(MAX_REQUEST);
                grpc.unary(Unary { f, h, website }, request)
                    .await
                    .map(Body::new)
            }
        },
    )
}

struct Unary<F> {
    f: F,
    h: Arc<Handlers>,
    website: WebsiteView,
}

impl<Req, Resp, F, Fut> UnaryService<Req> for Unary<F>
where
    F: Fn(Arc<Handlers>, WebsiteView, Req) -> Fut,
    Fut: Future<Output = Result<Resp, ApiError>> + Send + 'static,
{
    type Response = Resp;
    type Future = BoxFuture<'static, Result<tonic::Response<Resp>, Status>>;

    fn call(&mut self, request: tonic::Request<Req>) -> Self::Future {
        let answer = (self.f)(
            Arc::clone(&self.h),
            self.website.clone(),
            request.into_inner(),
        );
        Box::pin(async move {
            answer
                .await
                .map(tonic::Response::new)
                .map_err(|e| e.to_status())
        })
    }
}

async fn get_site(
    h: Arc<Handlers>,
    website: WebsiteView,
    req: pb::GetSiteRequest,
) -> Result<pb::Site, ApiError> {
    let choice = convert::units(&website, req.units.as_ref())?;
    Ok(convert::site(site::site(&h, &website, &choice, Utc::now())))
}

async fn list_stations(
    h: Arc<Handlers>,
    website: WebsiteView,
    req: pb::ListStationsRequest,
) -> Result<pb::ListStationsResponse, ApiError> {
    let choice = convert::units(&website, req.units.as_ref())?;
    let stations = station::list(&h, &website, &choice).await;
    Ok(pb::ListStationsResponse {
        stations: stations.into_iter().map(convert::station).collect(),
    })
}

async fn get_station(
    h: Arc<Handlers>,
    website: WebsiteView,
    req: pb::GetStationRequest,
) -> Result<pb::Station, ApiError> {
    let s = h.station_by_id(&website, req.station)?;
    let choice = convert::units(&website, req.units.as_ref())?;
    let body = station::describe(&h, &website, s, &choice, Utc::now()).await;
    Ok(convert::station(body))
}

async fn get_reading(
    h: Arc<Handlers>,
    website: WebsiteView,
    req: pb::GetReadingRequest,
) -> Result<pb::Reading, ApiError> {
    let s = h.station_by_id(&website, req.station)?;
    let choice = convert::units(&website, req.units.as_ref())?;
    let only = convert::metrics(&req.metrics)?;
    let body = reading::reading(&h, &website, s, &choice, only.as_deref(), true).await;
    Ok(convert::reading(body))
}

async fn get_readings(
    h: Arc<Handlers>,
    website: WebsiteView,
    req: pb::GetReadingsRequest,
) -> Result<pb::GetReadingsResponse, ApiError> {
    let choice = convert::units(&website, req.units.as_ref())?;
    let only = convert::metrics(&req.metrics)?;
    let ids = convert::station_ids(&req.stations)?;
    let mut readings = Vec::new();
    for s in reading::named(&h, &website, ids.as_deref())? {
        let body = reading::reading(&h, &website, s, &choice, only.as_deref(), true).await;
        readings.push(convert::reading(body));
    }
    Ok(pb::GetReadingsResponse { readings })
}

async fn get_history(
    h: Arc<Handlers>,
    website: WebsiteView,
    req: pb::GetHistoryRequest,
) -> Result<pb::History, ApiError> {
    let s = h.station_by_id(&website, req.station)?;
    let choice = convert::units(&website, req.units.as_ref())?;
    let request = convert::history_request(&req)?;
    let plan = history::plan(&h, s, &request, Utc::now())?;
    let body = history::read(&h, &plan, &choice).await?;
    Ok(convert::history(body))
}

async fn get_forecast(
    h: Arc<Handlers>,
    website: WebsiteView,
    req: pb::GetForecastRequest,
) -> Result<pb::Forecast, ApiError> {
    let s = h.station_by_id(&website, req.station)?;
    let choice = convert::units(&website, req.units.as_ref())?;
    let span = convert::span(req.span)?;
    let body = forecast::forecast(&h, s, span, &choice).await?;
    Ok(convert::forecast(body))
}

async fn get_alerts(
    h: Arc<Handlers>,
    website: WebsiteView,
    req: pb::GetAlertsRequest,
) -> Result<pb::GetAlertsResponse, ApiError> {
    let s = h.station_by_id(&website, req.station)?;
    Ok(convert::alerts(alerts::alerts(&h, s).await?))
}

async fn get_almanac(
    h: Arc<Handlers>,
    website: WebsiteView,
    req: pb::GetAlmanacRequest,
) -> Result<pb::Almanac, ApiError> {
    let s = h.station_by_id(&website, req.station)?;
    let choice = convert::units(&website, req.units.as_ref())?;
    let body = almanac::almanac(&h, s, &choice, Utc::now()).await?;
    Ok(convert::almanac(body))
}

async fn get_catalog(
    _h: Arc<Handlers>,
    _website: WebsiteView,
    _req: pb::GetCatalogRequest,
) -> Result<pb::Catalog, ApiError> {
    Ok(convert::catalog(catalogue::build()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{call, get, reading as at, site, station, Db, World};
    use mw_types::units::{Preset, UnitChoice};
    use mw_types::{StationKey, WebsiteId};
    use tonic::Code;

    #[test]
    fn each_method_path_is_the_schemas_package_service_and_method() {
        assert_eq!(SERVICE, "modernweather.data.v2.WeatherData");
        let names = [
            "GetSite",
            "ListStations",
            "GetStation",
            "GetReading",
            "GetReadings",
            "GetHistory",
            "GetForecast",
            "GetAlerts",
            "GetAlmanac",
            "GetCatalog",
            "WatchReadings",
        ];
        for (path, name) in PATHS.iter().zip(names) {
            assert_eq!(*path, format!("/{SERVICE}/{name}"));
        }
        assert_eq!(GET_READING, "/modernweather.data.v2.WeatherData/GetReading");
        assert_eq!(
            WATCH_READINGS,
            "/modernweather.data.v2.WeatherData/WatchReadings"
        );
    }

    fn world() -> World {
        World {
            websites: vec![
                WebsiteView {
                    primary_station: Some(StationKey::new("backyard")),
                    ..site(1, "backyard.test")
                },
                WebsiteView {
                    primary_station: Some(StationKey::new("backyard")),
                    units: UnitChoice::from_preset(Preset::Metric),
                    ..site(2, "metric.test")
                },
            ],
            stations: vec![
                station(2, "backyard", Some((39.7, -105.0))),
                station(3, "gauge", Some((39.6, -105.9))),
            ],
            snapshots: vec![(StationKey::new("backyard"), {
                let mut r = at("backyard", 1);
                r.out_temp = Some(28.4);
                r.out_humidity = Some(80.0);
                r.wind_speed = Some(10.0);
                r.tz = Some("America/Denver".into());
                r
            })],
            db: Some(Db::default()),
        }
    }

    fn ask(station: i64) -> pb::GetReadingRequest {
        pb::GetReadingRequest {
            station,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn a_reading_is_the_json_readings_numbers_in_the_websites_units() {
        let h = world().handlers();
        let (_, _, json) = get(&h, "metric.test", "/data/v2/stations/2/reading", &[]).await;
        let r: pb::Reading = call(&h, "metric.test", GET_READING, &ask(2))
            .await
            .ok()
            .await;
        let values = r.values.expect("values");
        assert_eq!(r.station, 2);
        assert!(r.time.is_some());
        for (key, got) in [
            ("out_temp", values.out_temp),
            ("wind_speed", values.wind_speed),
            ("dew_point", values.dew_point),
            ("feels_like", values.feels_like),
        ] {
            let want = json["values"][key].as_f64().expect(key) as f32;
            assert_eq!(got, Some(want), "{key}");
        }
        assert_eq!(values.tz.as_deref(), Some("America/Denver"));
        assert_eq!(r.units["out_temp"], pb::Unit::DegC as i32);
        assert_eq!(r.units["wind_speed"], pb::Unit::KmPerH as i32);
        assert_eq!(r.units["tz"], pb::Unit::Text as i32);
    }

    #[tokio::test]
    async fn a_unit_choice_overrides_the_website_and_a_misfit_is_invalid_argument() {
        let h = world().handlers();
        let mut req = ask(2);
        req.units = Some(pb::UnitChoice {
            preset: pb::UnitPreset::Us as i32,
            speed: Some(pb::Unit::Kn as i32),
            ..Default::default()
        });
        let r: pb::Reading = call(&h, "metric.test", GET_READING, &req).await.ok().await;
        assert_eq!(r.units["out_temp"], pb::Unit::DegF as i32);
        assert_eq!(r.units["wind_speed"], pb::Unit::Kn as i32);

        req.units = Some(pb::UnitChoice {
            speed: Some(pb::Unit::DegC as i32),
            ..Default::default()
        });
        let mut c = call(&h, "metric.test", GET_READING, &req).await;
        assert_eq!(c.code().await, Code::InvalidArgument);
        assert_eq!(
            c.summary(),
            "speed cannot be degC. Use one of: mph, km/h, m/s, kn."
        );
    }

    #[tokio::test]
    async fn a_station_out_of_scope_or_an_unknown_host_is_refused() {
        let h = World {
            stations: vec![station(2, "backyard", None), station(5, "other", None)],
            ..world()
        }
        .handlers();
        let mut c = call(&h, "backyard.test", GET_READING, &ask(5)).await;
        assert_eq!(c.code().await, Code::NotFound);
        assert_eq!(c.summary(), "No station 5 on this website.");
        let mut c = call(
            &h,
            "backyard.test",
            GET_STATION,
            &pb::GetStationRequest {
                station: 99,
                ..Default::default()
            },
        )
        .await;
        assert_eq!(c.code().await, Code::NotFound);
    }

    #[tokio::test]
    async fn stations_and_readings_follow_the_scope() {
        let mut portal = site(9, "portal.test");
        portal.is_portal = true;
        let h = World {
            websites: vec![portal],
            ..world()
        }
        .handlers();
        let list: pb::ListStationsResponse = call(
            &h,
            "portal.test",
            LIST_STATIONS,
            &pb::ListStationsRequest::default(),
        )
        .await
        .ok()
        .await;
        let ids: Vec<i64> = list.stations.iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![2, 3]);
        assert_eq!(list.stations[0].status, pb::StationStatus::Online as i32);
        assert_eq!(list.stations[0].device_type, "davis");
        assert_eq!(list.stations[1].status, pb::StationStatus::Offline as i32);

        let many: pb::GetReadingsResponse = call(
            &h,
            "portal.test",
            GET_READINGS,
            &pb::GetReadingsRequest {
                stations: vec![3, 3],
                metrics: vec!["out_temp".into()],
                ..Default::default()
            },
        )
        .await
        .ok()
        .await;
        assert_eq!(many.readings.len(), 1);
        assert_eq!(many.readings[0].station, 3);
    }

    #[tokio::test]
    async fn an_unknown_metric_or_aggregate_is_invalid_argument() {
        let h = world().handlers();
        let mut req = ask(2);
        req.metrics = vec!["nope".into()];
        let mut c = call(&h, "backyard.test", GET_READING, &req).await;
        assert_eq!(c.code().await, Code::InvalidArgument);
        assert_eq!(c.summary(), "There is no metric called 'nope'.");

        let mut c = call(
            &h,
            "backyard.test",
            GET_HISTORY,
            &pb::GetHistoryRequest {
                station: 2,
                aggregates: vec!["median".into()],
                ..Default::default()
            },
        )
        .await;
        assert_eq!(c.code().await, Code::InvalidArgument);
    }

    #[tokio::test]
    async fn the_database_down_is_unavailable() {
        let h = World {
            db: Some(Db {
                down: true,
                ..Db::default()
            }),
            ..world()
        }
        .handlers();
        let mut c = call(
            &h,
            "backyard.test",
            GET_ALMANAC,
            &pb::GetAlmanacRequest {
                station: 2,
                ..Default::default()
            },
        )
        .await;
        assert_eq!(c.code().await, Code::Unavailable);
    }

    #[tokio::test]
    async fn a_forecast_period_carries_its_local_date() {
        let mut db = Db::default();
        db.forecasts.insert(
            (StationKey::new("backyard"), 240),
            mw_component::Forecast {
                updated_at: "2026-10-28T15:45:12Z".parse().expect("an instant"),
                data: r#"[{"dateTimeISO": "2026-10-30T00:00:00+10:00", "maxTempF": 46},
                          {"maxTempF": 40}]"#
                    .into(),
            },
        );
        let h = World {
            db: Some(db),
            ..world()
        }
        .handlers();
        let f: pb::Forecast = call(
            &h,
            "backyard.test",
            GET_FORECAST,
            &pb::GetForecastRequest {
                station: 2,
                ..Default::default()
            },
        )
        .await
        .ok()
        .await;
        assert_eq!(f.periods[0].date.as_deref(), Some("2026-10-30"));
        assert_eq!(f.periods[0].high_temp, Some(46.0));
        assert_eq!(f.periods[1].date, None);
    }

    #[tokio::test]
    async fn the_catalog_lists_units_and_metrics() {
        let h = world().handlers();
        let c: pb::Catalog = call(&h, "backyard.test", GET_CATALOG, &pb::GetCatalogRequest {})
            .await
            .ok()
            .await;
        assert_eq!(c.units["km/h"].label, "km/h");
        assert_eq!(c.units["km/h"].quantities, vec!["speed"]);
        assert!(c.metrics["dew_point"].derived);
        assert_eq!(
            c.metrics["out_temp"].quantity.as_deref(),
            Some("temperature")
        );
    }

    #[tokio::test]
    async fn watching_sends_the_current_reading_then_each_new_one() {
        let (h, live) = world().live();
        let mut c = call(
            &h,
            "backyard.test",
            WATCH_READINGS,
            &pb::WatchReadingsRequest {
                stations: vec![2],
                ..Default::default()
            },
        )
        .await;
        let first: pb::Reading = c.message().await.expect("the current reading");
        assert_eq!(first.values.expect("values").out_temp, Some(28.4));

        let mut next = at("backyard", 0);
        next.out_temp = Some(30.1);
        live.publish(WebsiteId::new(1), "backyard", next);
        let second: pb::Reading = c.message().await.expect("the new reading");
        assert_eq!(second.station, 2);
        assert_eq!(second.values.expect("values").out_temp, Some(30.1));

        h.stop.cancel();
        assert_eq!(c.code().await, Code::Unavailable);
    }

    #[tokio::test]
    async fn watching_every_station_starts_with_each_ones_current_reading() {
        let mut portal = site(9, "portal.test");
        portal.is_portal = true;
        let h = World {
            websites: vec![portal],
            ..world()
        }
        .handlers();
        let mut c = call(
            &h,
            "portal.test",
            WATCH_READINGS,
            &pb::WatchReadingsRequest::default(),
        )
        .await;
        let mut seen = Vec::new();
        for _ in 0..2 {
            let r: pb::Reading = c.message().await.expect("a current reading");
            seen.push((r.station, r.time.is_some()));
        }
        seen.sort_unstable();
        assert_eq!(seen, vec![(2, true), (3, false)]);
    }

    #[tokio::test]
    async fn watching_a_station_out_of_scope_is_not_found_before_the_stream() {
        let h = world().handlers();
        let mut c = call(
            &h,
            "backyard.test",
            WATCH_READINGS,
            &pb::WatchReadingsRequest {
                stations: vec![2, 7],
                ..Default::default()
            },
        )
        .await;
        assert_eq!(c.code().await, Code::NotFound);
        assert_eq!(c.summary(), "No station 7 on this website.");
    }

    #[tokio::test]
    async fn more_than_a_hundred_stations_is_invalid_argument() {
        let mut portal = site(9, "portal.test");
        portal.is_portal = true;
        let h = World {
            websites: vec![portal],
            ..world()
        }
        .handlers();
        let stations: Vec<i64> = (1..=101).collect();
        let mut c = call(
            &h,
            "portal.test",
            GET_READINGS,
            &pb::GetReadingsRequest {
                stations: stations.clone(),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(c.code().await, Code::InvalidArgument);
        assert_eq!(c.summary(), "Ask for at most 100 stations at once.");
        let mut c = call(
            &h,
            "portal.test",
            WATCH_READINGS,
            &pb::WatchReadingsRequest {
                stations,
                ..Default::default()
            },
        )
        .await;
        assert_eq!(c.code().await, Code::InvalidArgument);
    }

    /// tonic answers a body over the decode limit with OUT_OF_RANGE.
    #[tokio::test]
    async fn a_request_over_the_size_limit_is_refused_before_it_is_read() {
        let h = world().handlers();
        let stations: Vec<i64> = (0..20_000).map(|i| i64::MAX - i).collect();
        let mut c = call(
            &h,
            "backyard.test",
            GET_READINGS,
            &pb::GetReadingsRequest {
                stations: stations.clone(),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(c.code().await, Code::OutOfRange);
        let mut c = call(
            &h,
            "backyard.test",
            WATCH_READINGS,
            &pb::WatchReadingsRequest {
                stations,
                ..Default::default()
            },
        )
        .await;
        assert_eq!(c.code().await, Code::OutOfRange);
    }

    #[tokio::test]
    async fn a_site_is_the_json_sites_roles_location_and_radar() {
        let mut backyard = station(2, "backyard", Some((39.7, -105.0)));
        backyard.altitude_m = Some(1609.0);
        let mut w = World {
            stations: vec![
                backyard,
                station(3, "gauge", Some((39.6, -105.9))),
                station(4, "air", None),
            ],
            ..world()
        };
        w.websites[1] = WebsiteView {
            snow_station: Some(StationKey::new("gauge")),
            snow_enabled: true,
            air_quality_station: Some(StationKey::new("air")),
            radar_enabled: true,
            radar_token: "abc".into(),
            about_html: "<p>Hi</p>".into(),
            ..w.websites[1].clone()
        };
        let h = w.handlers();
        let (_, _, json) = get(&h, "metric.test", "/data/v2/site", &[]).await;
        let s: pb::Site = call(&h, "metric.test", GET_SITE, &pb::GetSiteRequest::default())
            .await
            .ok()
            .await;
        assert_eq!(s.title, json["title"].as_str().expect("a title"));
        let roles = s.stations.expect("roles");
        assert_eq!(roles.weather, Some(2));
        assert_eq!(roles.snow, Some(3));
        assert_eq!(roles.air_quality, None);
        let radar = s.radar.expect("radar");
        assert!(radar.enabled);
        assert_eq!(radar.token, "abc");
        assert_eq!(s.about_html, "<p>Hi</p>");
        assert_eq!(s.timezone.as_deref(), Some("America/Denver"));
        assert_eq!(
            s.utc_offset_minutes.map(i64::from),
            json["utc_offset_minutes"].as_i64()
        );
        let location = s.location.expect("a location");
        assert_eq!(location.altitude, json["location"]["altitude"].as_f64());
        assert_eq!(s.units["altitude"], pb::Unit::M as i32);
    }
}
