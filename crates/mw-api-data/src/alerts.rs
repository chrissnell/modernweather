//! `GET /data/v2/stations/{station}/alerts`: the active alerts for a station's location, as
//! the weather page reads them.

use axum::body::Body;
use axum::http::Response;
use chrono::Utc;
use mw_pipeline::alerts::{to_dtos, AlertDto};
use serde::Serialize;

use crate::component::{Ask, Handlers};
use crate::config::StationView;
use crate::error::ApiError;
use crate::reply::{self, Tag};

const UNAVAILABLE: &str = "Weather alerts are unavailable right now.";

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[schema(as = Alerts)]
pub struct AlertsBody {
    /// The station's id.
    pub station: i64,
    /// Most serious first; empty when there are none.
    pub alerts: Vec<AlertDto>,
}

pub async fn alerts(h: &Handlers, station: &StationView) -> Result<AlertsBody, ApiError> {
    let reader = h
        .alerts
        .load()
        .ok_or_else(|| ApiError::Unavailable(UNAVAILABLE.into()))?;
    let rows = reader
        .current_alerts(&station.key, Utc::now())
        .await
        .map_err(|e| {
            tracing::warn!(err = %mw_types::DisplayChain(&e), "the current alerts could not be read");
            ApiError::Unavailable(UNAVAILABLE.into())
        })?;
    Ok(AlertsBody {
        station: station.id,
        alerts: to_dtos(rows),
    })
}

pub async fn handle(ask: &Ask<'_>, raw: &str) -> Result<Response<Body>, ApiError> {
    let station = ask.h.station(ask.website, raw)?;
    let body = alerts(ask.h, station).await?;
    let mut tag = Tag::new();
    tag.add(ask.website.id.get());
    Ok(reply::json(&body, reply::MINUTE, tag, ask.headers))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::WebsiteView;
    use crate::testing::{get, site, station, Db, World};
    use axum::http::StatusCode;
    use mw_component::Alert;
    use mw_types::StationKey;
    use serde_json::json;

    fn world(db: Option<Db>) -> World {
        World {
            websites: vec![WebsiteView {
                primary_station: Some(StationKey::new("backyard")),
                ..site(1, "backyard.test")
            }],
            stations: vec![station(2, "backyard", Some((39.7, -105.0)))],
            snapshots: Vec::new(),
            db,
        }
    }

    fn warning() -> Alert {
        Alert {
            alert_id: "a1".into(),
            issued_at: None,
            begins_at: Some("2026-12-14T17:00:00Z".parse().expect("an instant")),
            expires_at: None,
            name: "WINTER STORM WARNING".into(),
            color: String::new(),
            body: "* WHAT...Snow.".into(),
            body_full: "URGENT\nNational Weather Service Boulder CO\n".into(),
            data: r#"{"id":"a1","details":{"type":"WS.W"}}"#.into(),
        }
    }

    #[tokio::test]
    async fn alerts_are_the_pages_shape_under_the_station() {
        let mut db = Db::default();
        db.alerts
            .insert(StationKey::new("backyard"), vec![warning()]);
        let h = world(Some(db)).handlers();
        let (status, _, body) = get(&h, "backyard.test", "/data/v2/stations/2/alerts", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["station"], json!(2));
        let a = &body["alerts"][0];
        assert_eq!(a["id"], json!("a1"));
        assert_eq!(a["name"], json!("Winter Storm Warning"));
        assert_eq!(a["begins_at"], json!("2026-12-14T17:00:00Z"));
        assert_eq!(a["expires_at"], json!(null));
    }

    #[tokio::test]
    async fn the_grpc_alerts_are_the_same_alerts() {
        use mw_proto::wire::modernweather::data::v2 as pb;
        let mut db = Db::default();
        db.alerts
            .insert(StationKey::new("backyard"), vec![warning()]);
        let h = world(Some(db)).handlers();
        let r: pb::GetAlertsResponse = crate::testing::call(
            &h,
            "backyard.test",
            crate::grpc::GET_ALERTS,
            &pb::GetAlertsRequest { station: 2 },
        )
        .await
        .ok()
        .await;
        assert_eq!(r.station, 2);
        let a = &r.alerts[0];
        assert_eq!((a.id.as_str(), a.level.as_str()), ("a1", "warning"));
        assert_eq!(a.name, "Winter Storm Warning");
        let begins: chrono::DateTime<Utc> = "2026-12-14T17:00:00Z".parse().expect("an instant");
        assert_eq!(a.begins_at.map(|t| t.seconds), Some(begins.timestamp()));
        assert_eq!(a.expires_at, None);
        assert_eq!(
            a.sections.as_ref().and_then(|s| s.what.as_deref()),
            Some("Snow.")
        );
    }

    #[tokio::test]
    async fn no_reader_or_a_failing_one_is_503() {
        let h = world(None).handlers();
        let (status, _, body) = get(&h, "backyard.test", "/data/v2/stations/2/alerts", &[]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["summary"], json!(UNAVAILABLE));
        let h = world(Some(Db {
            down: true,
            ..Db::default()
        }))
        .handlers();
        let (status, _, _) = get(&h, "backyard.test", "/data/v2/stations/2/alerts", &[]).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }
}
