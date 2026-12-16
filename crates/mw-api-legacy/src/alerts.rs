//! `/api/alerts` -- the weather page's alert pills.
//!
//! **Owned, not frozen.** No Go client calls it and no fixture pins it; it was added for the
//! weather page's alerts (`docs/superpowers/specs/2026-12-05-weather-alerts-display-design.md`).
//! The retired `/alerts` stays retired (**D-69**): its Go shape carries no level.
//!
//! `station_id` errors answer exactly as `/forecast` does for the same input. With no
//! `station_id` the website's primary station is used, the nearest equivalent of
//! `/forecast`'s "any station".

use axum::body::Body;
use axum::http::{Response, StatusCode};
use chrono::Utc;
use mw_pipeline::alerts::{to_dtos, AlertsBody};

use crate::component::Handlers;
use crate::params::Params;
use crate::reply::{self, Cache};

/// No website resolves: `/forecast`'s answer, so the two endpoints the page calls agree.
const NO_WEBSITE: reply::NoWebsite = reply::NO_WEBSITE_FORECAST;

/// The database is unavailable or the read failed.
const UNAVAILABLE: &[u8] = b"{\"error\":\"Weather alerts are unavailable\"}\n";

/// Serve `/api/alerts`.
pub async fn handle(h: &Handlers, host: &str, params: &Params) -> Response<Body> {
    let website = match h.website(host, NO_WEBSITE) {
        Ok(w) => w,
        Err(response) => return *response,
    };
    let station = match params.non_empty("station_id") {
        Some(raw) => match raw.parse::<i64>() {
            Err(_) => {
                return reply::json_as_text(
                    StatusCode::BAD_REQUEST,
                    "{\"error\":\"Invalid station_id parameter\"}",
                )
            }
            Ok(id) => match h.directory.station_by_id(id) {
                Some(s) => s.key.clone(),
                None => return reply::empty(StatusCode::NOT_FOUND),
            },
        },
        None => match &website.primary_station {
            Some(key) => key.clone(),
            None => return reply::empty(StatusCode::NOT_FOUND),
        },
    };

    let Some(reader) = h.alerts.load() else {
        tracing::warn!("the alert reader is unavailable, so /api/alerts answers 503");
        return unavailable();
    };
    let rows = match reader.current_alerts(&station, Utc::now()).await {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(
                err = %mw_types::DisplayChain(&e),
                "the current alerts could not be read, so /api/alerts answers 503"
            );
            return unavailable();
        }
    };
    let body = AlertsBody {
        alerts: to_dtos(rows),
    };
    match serde_json::to_vec(&body) {
        Ok(mut bytes) => {
            bytes.push(b'\n');
            reply::json(StatusCode::OK, Cache::NoStore, bytes)
        }
        Err(e) => {
            tracing::warn!(err = %e, "the alerts could not be encoded, so /api/alerts answers 503");
            unavailable()
        }
    }
}

fn unavailable() -> Response<Body> {
    reply::json(
        StatusCode::SERVICE_UNAVAILABLE,
        Cache::NoStore,
        UNAVAILABLE.to_vec(),
    )
}
