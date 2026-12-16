//! `GET /data/v2/site`: what the website is and which station plays each role.

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::Response;
use chrono::{DateTime, Offset, Utc};
use mw_types::units::UnitChoice;
use mw_types::StationKey;
use serde::Serialize;

use crate::component::{Ask, Handlers};
use crate::config::{StationView, WebsiteView};
use crate::error::ApiError;
use crate::reply;
use crate::station::{location, tag, title, Location};

/// The station id playing each role; `null` when the website has none for it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct Roles {
    /// The website's primary station.
    #[schema(required)]
    pub weather: Option<i64>,
    /// The snow station, when the website shows snow.
    #[schema(required)]
    pub snow: Option<i64>,
    /// The air-quality station, when the website shows air quality.
    #[schema(required)]
    pub air_quality: Option<i64>,
}

/// The website's radar setting.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct Radar {
    pub enabled: bool,
    /// The radar tile provider's token. Public: the website's own pages send it.
    pub token: String,
}

/// What this website is and which station plays each role.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
#[schema(as = Site)]
pub struct SiteBody {
    /// The website's page title, or its name.
    pub title: String,
    /// The primary station's; `null` when it has none, and on a portal.
    #[schema(required)]
    pub location: Option<Location>,
    /// The primary station's IANA zone, such as `America/Denver`; `null` when not set.
    #[schema(required)]
    pub timezone: Option<String>,
    /// `timezone`'s offset from UTC in effect now; `null` without a zone this server knows.
    #[schema(required)]
    pub utc_offset_minutes: Option<i32>,
    pub stations: Roles,
    pub radar: Radar,
    /// The "about this station" text as written in the admin UI. HTML, not plain text;
    /// empty when none is set.
    pub about_html: String,
    /// `altitude`'s unit code. Left out when there is no location.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[schema(value_type = BTreeMap<String, String>)]
    pub units: BTreeMap<&'static str, &'static str>,
}

/// The website as `now` sees it, with altitude in `choice`'s unit. A portal has no roles.
pub fn site(
    h: &Handlers,
    website: &WebsiteView,
    choice: &UnitChoice,
    now: DateTime<Utc>,
) -> SiteBody {
    let role = |key: &Option<StationKey>, on: bool| -> Option<&StationView> {
        if website.is_portal || !on {
            return None;
        }
        key.as_ref().and_then(|k| h.directory.station_by_key(k))
    };
    let primary = role(&website.primary_station, true);
    let (location, units) =
        primary.map_or_else(|| (None, BTreeMap::new()), |s| location(s, choice));
    let timezone = primary.and_then(|s| s.timezone.clone());
    let utc_offset_minutes = timezone
        .as_deref()
        .and_then(|tz| tz.parse::<chrono_tz::Tz>().ok())
        .map(|tz| now.with_timezone(&tz).offset().fix().local_minus_utc() / 60);
    SiteBody {
        title: title(website),
        location,
        timezone,
        utc_offset_minutes,
        stations: Roles {
            weather: primary.map(|s| s.id),
            snow: role(&website.snow_station, website.snow_enabled).map(|s| s.id),
            air_quality: role(&website.air_quality_station, website.air_quality_enabled)
                .map(|s| s.id),
        },
        radar: Radar {
            enabled: website.radar_enabled,
            token: website.radar_token.clone(),
        },
        about_html: website.about_html.clone(),
        units,
    }
}

pub fn handle(ask: &Ask<'_>) -> Result<Response<Body>, ApiError> {
    let choice = crate::params::units(&ask.query, ask.website.units)?;
    let body = site(ask.h, ask.website, &choice, Utc::now());
    Ok(reply::json(
        &body,
        reply::SHORT,
        tag(ask.website, &choice),
        ask.headers,
    ))
}

#[cfg(test)]
mod tests {
    use crate::config::WebsiteView;
    use crate::testing::{get, site, station, World};
    use axum::http::{header, StatusCode};
    use chrono::{Offset, Utc};
    use mw_types::{StationKey, WebsiteId};
    use serde_json::{json, Value};

    fn backyard() -> WebsiteView {
        WebsiteView {
            page_title: "Backyard Weather".into(),
            primary_station: Some(StationKey::new("backyard")),
            snow_station: Some(StationKey::new("gauge")),
            air_quality_station: Some(StationKey::new("air")),
            snow_enabled: true,
            air_quality_enabled: true,
            radar_enabled: true,
            radar_token: "abc".into(),
            about_html: "<p>On the shed roof.</p>".into(),
            ..site(1, "backyard.test")
        }
    }

    fn world() -> World {
        let mut primary = station(2, "backyard", Some((39.74, -104.99)));
        primary.altitude_m = Some(1609.0);
        let mut mars = station(9, "mars", Some((40.0, -105.0)));
        mars.timezone = Some("Mars/Olympus".into());
        let mut portal = site(3, "portal.test");
        portal.is_portal = true;
        World {
            websites: vec![
                backyard(),
                WebsiteView {
                    id: WebsiteId::new(2),
                    hostname: "nosnow.test".into(),
                    snow_enabled: false,
                    ..backyard()
                },
                portal,
                WebsiteView {
                    primary_station: Some(StationKey::new("nowhere")),
                    ..site(4, "nowhere.test")
                },
                WebsiteView {
                    primary_station: Some(StationKey::new("mars")),
                    ..site(5, "mars.test")
                },
            ],
            stations: vec![
                primary,
                station(5, "gauge", None),
                station(7, "air", None),
                station(8, "nowhere", None),
                mars,
            ],
            snapshots: Vec::new(),
            db: None,
        }
    }

    fn denver_offset_now() -> i64 {
        let offset = Utc::now()
            .with_timezone(&chrono_tz::America::Denver)
            .offset()
            .fix()
            .local_minus_utc();
        i64::from(offset / 60)
    }

    async fn body(host: &str, path: &str) -> Value {
        let h = world().handlers();
        let (status, _, body) = get(&h, host, path, &[]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    #[tokio::test]
    async fn a_station_website_names_its_three_roles_location_and_offset() {
        assert_eq!(
            body("backyard.test", "/data/v2/site").await,
            json!({
                "title": "Backyard Weather",
                "location": {"latitude": 39.74, "longitude": -104.99, "altitude": 5279},
                "timezone": "America/Denver",
                "utc_offset_minutes": denver_offset_now(),
                "stations": {"weather": 2, "snow": 5, "air_quality": 7},
                "radar": {"enabled": true, "token": "abc"},
                "about_html": "<p>On the shed roof.</p>",
                "units": {"altitude": "ft"},
            })
        );
    }

    #[tokio::test]
    async fn snow_switched_off_leaves_the_snow_role_null() {
        let b = body("nosnow.test", "/data/v2/site").await;
        assert_eq!(
            b["stations"],
            json!({"weather": 2, "snow": null, "air_quality": 7})
        );
    }

    #[tokio::test]
    async fn a_portal_has_no_roles_location_or_zone() {
        assert_eq!(
            body("portal.test", "/data/v2/site").await,
            json!({
                "title": "Site 3 Weather",
                "location": null,
                "timezone": null,
                "utc_offset_minutes": null,
                "stations": {"weather": null, "snow": null, "air_quality": null},
                "radar": {"enabled": false, "token": ""},
                "about_html": "",
            })
        );
    }

    #[tokio::test]
    async fn a_primary_station_with_no_location_has_no_location_or_units() {
        let b = body("nowhere.test", "/data/v2/site").await;
        assert_eq!(b["location"], json!(null));
        assert!(b.get("units").is_none(), "{b}");
        assert_eq!(b["stations"]["weather"], json!(8));
        assert_eq!(b["timezone"], json!("America/Denver"));
    }

    #[tokio::test]
    async fn an_unknown_zone_is_named_with_no_offset() {
        let b = body("mars.test", "/data/v2/site").await;
        assert_eq!(b["timezone"], json!("Mars/Olympus"));
        assert_eq!(b["utc_offset_minutes"], json!(null));
    }

    #[tokio::test]
    async fn metric_units_give_the_altitude_in_metres() {
        let b = body("backyard.test", "/data/v2/site?units=metric").await;
        assert_eq!(b["location"]["altitude"], json!(1609));
        assert_eq!(b["units"], json!({"altitude": "m"}));
    }

    #[tokio::test]
    async fn the_body_carries_no_credentials() {
        fn keys(v: &Value, out: &mut Vec<String>) {
            match v {
                Value::Object(m) => {
                    for (k, v) in m {
                        out.push(k.clone());
                        keys(v, out);
                    }
                }
                Value::Array(a) => a.iter().for_each(|v| keys(v, out)),
                _ => {}
            }
        }
        for host in ["backyard.test", "portal.test"] {
            let mut found = Vec::new();
            keys(&body(host, "/data/v2/site").await, &mut found);
            for banned in ["mqtt", "username", "password"] {
                assert!(
                    !found.iter().any(|k| k.contains(banned)),
                    "{host}: {banned} in {found:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn an_etag_is_kept_15_seconds_and_a_match_is_304() {
        let h = world().handlers();
        let (status, headers, _) = get(&h, "backyard.test", "/data/v2/site", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CACHE_CONTROL], "public, max-age=15");
        let tag = headers[header::ETAG].to_str().expect("ascii").to_owned();
        let (status, _, body) = get(
            &h,
            "backyard.test",
            "/data/v2/site",
            &[(header::IF_NONE_MATCH, tag.as_str())],
        )
        .await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert_eq!(body, json!(null));
        let (_, metric, _) = get(&h, "backyard.test", "/data/v2/site?units=metric", &[]).await;
        assert_ne!(metric[header::ETAG], tag.as_str());
    }
}
