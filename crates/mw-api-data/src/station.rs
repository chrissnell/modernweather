//! `GET /data/v2/stations` and `GET /data/v2/stations/{station}`.

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::Response;
use chrono::{DateTime, Duration, Utc};
use mw_types::units::UnitChoice;
use serde::Serialize;

use crate::component::{Ask, Handlers};
use crate::config::{StationView, WebsiteView};
use crate::error::ApiError;
use crate::reading::{current, optional_number, optional_time, present};
use crate::reply::{self, Tag};

/// `online`: a reading in the last 10 minutes; `stale`: in the last 24 hours; `offline`:
/// older, or never.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Online,
    Stale,
    Offline,
}

/// `online` within 10 minutes of the last reading, `stale` within 24 hours, else `offline`.
pub fn status(last: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Status {
    match last.map(|t| now.signed_duration_since(t)) {
        Some(age) if age <= Duration::minutes(10) => Status::Online,
        Some(age) if age <= Duration::hours(24) => Status::Stale,
        _ => Status::Offline,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct Location {
    /// Degrees north.
    pub latitude: f64,
    /// Degrees east.
    pub longitude: f64,
    /// In the unit `units.altitude` names: feet for `us`, otherwise metres.
    #[serde(serialize_with = "optional_number")]
    #[schema(required)]
    pub altitude: Option<f64>,
}

/// The station's own website.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct SiteLink {
    /// The website's page title, or its name.
    pub title: String,
    pub url: String,
}

/// One station as a website sees it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
#[schema(as = Station)]
pub struct StationBody {
    /// Never changes and is never reused.
    pub id: i64,
    /// The station's name, as set in the admin UI.
    pub name: String,
    /// The device type chosen in the admin UI, such as `davis`, `campbellscientific` or
    /// `snowgauge`.
    pub device_type: String,
    /// `null` when the station has no location set.
    #[schema(required)]
    pub location: Option<Location>,
    /// An IANA zone such as `America/Denver`; `null` when not set.
    #[schema(required)]
    pub timezone: Option<String>,
    /// `false` when the station is switched off in the admin UI.
    pub enabled: bool,
    pub status: Status,
    /// The latest reading's time; `null` when there is none.
    #[serde(serialize_with = "optional_time")]
    #[schema(required)]
    pub last_reading: Option<DateTime<Utc>>,
    /// What the station reports, plus what the server works out from it.
    #[schema(value_type = Vec<crate::openapi::MetricName>)]
    pub metrics: Vec<&'static str>,
    /// Left out when the station has no website of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = SiteLink)]
    pub website: Option<SiteLink>,
    /// `altitude`'s unit code. Left out when there is no location.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[schema(value_type = BTreeMap<String, String>)]
    pub units: BTreeMap<&'static str, &'static str>,
}

/// The website's page title, or its name.
pub(crate) fn title(website: &WebsiteView) -> String {
    if website.page_title.is_empty() {
        website.name.clone()
    } else {
        website.page_title.clone()
    }
}

/// The station's location in `choice`'s altitude unit, and the `units` object naming it:
/// empty when there is no location or no altitude.
pub(crate) fn location(
    station: &StationView,
    choice: &UnitChoice,
) -> (Option<Location>, BTreeMap<&'static str, &'static str>) {
    let mut units = BTreeMap::new();
    let location = station.position().map(|(latitude, longitude)| Location {
        latitude,
        longitude,
        altitude: station.altitude_m.map(|m| {
            let (unit, v) = choice.altitude(m);
            units.insert("altitude", unit.code());
            v
        }),
    });
    (location, units)
}

/// One station as a website sees it.
pub async fn describe(
    h: &Handlers,
    website: &WebsiteView,
    station: &StationView,
    choice: &UnitChoice,
    now: DateTime<Utc>,
) -> StationBody {
    let cur = current(h, website, station).await;
    let (location, units) = location(station, choice);
    let website_link = h.directory.website_of_station(station).map(|w| SiteLink {
        title: title(w),
        url: h.directory.url_of(w),
    });
    StationBody {
        id: station.id,
        name: station.name.clone(),
        device_type: station.device_type.clone(),
        location,
        timezone: station.timezone.clone(),
        enabled: station.enabled,
        status: status(cur.time, now),
        last_reading: cur.time,
        metrics: present(&cur),
        website: website_link,
        units,
    }
}

/// Every station in this website's scope, in id order.
pub async fn list(h: &Handlers, website: &WebsiteView, choice: &UnitChoice) -> Vec<StationBody> {
    let now = Utc::now();
    let mut out = Vec::new();
    for s in h.directory.in_scope(website) {
        out.push(describe(h, website, s, choice, now).await);
    }
    out
}

pub(crate) fn tag(website: &WebsiteView, choice: &UnitChoice) -> Tag {
    let mut t = Tag::new();
    t.add(website.id.get()).add(choice.key());
    t
}

/// `GET /data/v2/stations`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Stations {
    /// In id order.
    pub stations: Vec<StationBody>,
}

pub async fn handle_list(ask: &Ask<'_>) -> Result<Response<Body>, ApiError> {
    let choice = crate::params::units(&ask.query, ask.website.units)?;
    let body = Stations {
        stations: list(ask.h, ask.website, &choice).await,
    };
    Ok(reply::json(
        &body,
        reply::SHORT,
        tag(ask.website, &choice),
        ask.headers,
    ))
}

pub async fn handle_one(ask: &Ask<'_>, raw: &str) -> Result<Response<Body>, ApiError> {
    let station = ask.h.station(ask.website, raw)?;
    let choice = crate::params::units(&ask.query, ask.website.units)?;
    let body = describe(ask.h, ask.website, station, &choice, Utc::now()).await;
    Ok(reply::json(
        &body,
        reply::SHORT,
        tag(ask.website, &choice),
        ask.headers,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> Option<DateTime<Utc>> {
        Some(now() - Duration::minutes(minutes))
    }

    fn now() -> DateTime<Utc> {
        "2026-12-14T17:05:00Z".parse().expect("an instant")
    }

    #[test]
    fn status_thresholds() {
        assert_eq!(status(at(9), now()), Status::Online);
        assert_eq!(status(at(10), now()), Status::Online);
        assert_eq!(status(at(11), now()), Status::Stale);
        assert_eq!(status(at(23 * 60), now()), Status::Stale);
        assert_eq!(status(at(25 * 60), now()), Status::Offline);
        assert_eq!(status(None, now()), Status::Offline);
    }

    use crate::testing::{get, reading, site, station, Db, World};
    use axum::http::{header, StatusCode};
    use mw_types::StationKey;
    use serde_json::json;

    fn backyard() -> World {
        let mut primary = station(2, "backyard", Some((39.74, -104.99)));
        primary.altitude_m = Some(1609.0);
        let mut portal = site(9, "portal.test");
        portal.is_portal = true;
        let mut disabled = station(5, "retired", Some((40.0, -105.0)));
        disabled.enabled = false;
        let mut gauge = station(3, "gauge", None);
        gauge.device_type = "snowgauge".into();
        World {
            websites: vec![
                WebsiteView {
                    primary_station: Some(StationKey::new("backyard")),
                    snow_station: Some(StationKey::new("gauge")),
                    ..site(1, "backyard.test")
                },
                portal,
            ],
            stations: vec![primary, gauge, disabled, station(7, "nowhere", None)],
            snapshots: vec![(StationKey::new("backyard"), {
                let mut r = reading("backyard", 1);
                r.out_temp = Some(28.4);
                r
            })],
            db: None,
        }
    }

    #[tokio::test]
    async fn a_station_website_lists_exactly_its_stations() {
        let h = backyard().handlers();
        let (status, headers, body) = get(&h, "backyard.test", "/data/v2/stations", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CACHE_CONTROL], "public, max-age=15");
        let ids: Vec<i64> = body["stations"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|s| s["id"].as_i64().expect("an id"))
            .collect();
        assert_eq!(ids, vec![2, 3]);
        let s = &body["stations"][0];
        assert_eq!(s["status"], json!("online"));
        assert_eq!(s["device_type"], json!("davis"));
        assert_eq!(
            s["location"],
            json!({"latitude": 39.74, "longitude": -104.99, "altitude": 5279})
        );
        assert_eq!(s["units"], json!({"altitude": "ft"}));
        assert_eq!(s["timezone"], json!("America/Denver"));
        assert_eq!(
            s["website"],
            json!({"title": "Site 1 Weather", "url": "https://backyard.test"})
        );
        assert!(s["metrics"]
            .as_array()
            .expect("a list")
            .contains(&json!("out_temp")));
        assert!(s["metrics"]
            .as_array()
            .expect("a list")
            .contains(&json!("feels_like")));
        let gauge = &body["stations"][1];
        assert_eq!(gauge["device_type"], json!("snowgauge"));
        assert_eq!(gauge["location"], json!(null));
        assert_eq!(gauge["status"], json!("offline"));
        assert_eq!(gauge["last_reading"], json!(null));
        assert_eq!(gauge["metrics"], json!([]));
        assert!(gauge.get("website").is_none());
        assert!(gauge.get("units").is_none());
    }

    #[tokio::test]
    async fn a_portal_includes_a_disabled_located_station_and_not_an_unlocated_one() {
        let h = backyard().handlers();
        let (_, _, body) = get(&h, "portal.test", "/data/v2/stations?units=metric", &[]).await;
        let stations = body["stations"].as_array().expect("a list");
        let ids: Vec<i64> = stations
            .iter()
            .map(|s| s["id"].as_i64().expect("id"))
            .collect();
        assert_eq!(ids, vec![2, 5]);
        assert_eq!(stations[1]["enabled"], json!(false));
        assert_eq!(stations[0]["location"]["altitude"], json!(1609));
        assert_eq!(stations[0]["units"], json!({"altitude": "m"}));
    }

    #[tokio::test]
    async fn a_station_outside_the_scope_or_not_a_number_is_404() {
        let h = backyard().handlers();
        let (status, headers, body) = get(&h, "backyard.test", "/data/v2/stations/7", &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(headers[header::CONTENT_TYPE], "application/json");
        assert_eq!(
            body,
            json!({"summary": "No station 7 on this website.", "detail": null})
        );
        let (status, _, body) = get(&h, "backyard.test", "/data/v2/stations/abc", &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["summary"], json!("No station abc on this website."));
        let (status, _, body) = get(&h, "backyard.test", "/data/v2/stations/2", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["id"], json!(2));
    }

    #[tokio::test]
    async fn a_station_with_no_snapshot_reads_the_stores_newest_reading() {
        let mut world = backyard();
        let mut db = Db::default();
        let mut r = reading("gauge", 11);
        r.snow_depth = Some(300.0);
        db.latest.insert(StationKey::new("gauge"), r);
        world.db = Some(db);
        let h = world.handlers();
        let (_, _, body) = get(&h, "backyard.test", "/data/v2/stations/3", &[]).await;
        assert_eq!(body["status"], json!("stale"));
        assert_eq!(body["metrics"], json!(["snow_depth"]));
    }

    #[tokio::test]
    async fn a_matching_etag_is_304_and_other_units_are_a_different_tag() {
        let h = backyard().handlers();
        let (_, headers, _) = get(&h, "backyard.test", "/data/v2/stations", &[]).await;
        let tag = headers[header::ETAG].to_str().expect("ascii").to_owned();
        let (_, again, _) = get(&h, "backyard.test", "/data/v2/stations", &[]).await;
        assert_eq!(again[header::ETAG], tag.as_str());
        let (status, _, body) = get(
            &h,
            "backyard.test",
            "/data/v2/stations",
            &[(header::IF_NONE_MATCH, tag.as_str())],
        )
        .await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert_eq!(body, json!(null));
        let (_, metric, _) = get(&h, "backyard.test", "/data/v2/stations?units=metric", &[]).await;
        assert_ne!(metric[header::ETAG], tag.as_str());
    }

    #[tokio::test]
    async fn no_handler_set_or_no_website_is_503() {
        let h = World::default().handlers();
        let (status, _, body) = get(&h, "x.test", "/data/v2/stations", &[]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            body["summary"],
            json!("This server has no website set up yet.")
        );
    }
}
