//! `GET /data/v2/metrics`: every unit's label and every metric's label, quantity, decimals
//! and aggregates, built once from the registry.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use axum::body::{Body, Bytes};
use axum::http::{header, HeaderMap, Response, StatusCode};
use mw_types::{
    Quantity, Strategy, Unit, CONVERSIONS, DERIVED, LEVELS, METRICS, QUANTITIES, UNIT_INFO,
};
use serde::Serialize;

use crate::history::derived_has_history;
use crate::params::{aggregate_name, AGGREGATES};
use crate::reply::{bytes_response, matches, Tag, DAY};

/// `GET /data/v2/metrics`. Changes only when the software does.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Catalogue {
    /// By unit code, as `units` objects name them.
    #[schema(value_type = BTreeMap<String, UnitEntry>)]
    pub units: BTreeMap<&'static str, UnitEntry>,
    /// By metric name.
    #[schema(value_type = BTreeMap<String, MetricEntry>)]
    pub metrics: BTreeMap<&'static str, MetricEntry>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UnitEntry {
    /// What to show a person, such as `°C` or `mm/h`.
    #[schema(value_type = String)]
    pub label: &'static str,
    /// The quantities (`temperature`, `speed`, …) a request can choose this unit for.
    #[schema(value_type = Vec<String>)]
    pub quantities: Vec<&'static str>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MetricEntry {
    #[schema(value_type = String)]
    pub label: &'static str,
    /// The unit override that converts it (`temperature`, `speed`, …); left out for a
    /// metric whose unit never changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = String)]
    pub quantity: Option<&'static str>,
    /// Its own rounding, where it overrides its unit's.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = u8)]
    pub decimals: Option<u8>,
    /// The summaries its history keeps; left out when it has no history.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schema(value_type = Vec<crate::openapi::Aggregate>)]
    pub aggregates: Vec<&'static str>,
    /// `true` for a value the server works out; left out otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[schema(value_type = bool)]
    pub derived: bool,
}

/// Every metric served, stored and derived: `(key, stored unit, quantity, own decimals)`.
fn served() -> impl Iterator<Item = (&'static str, Option<Unit>, Option<Quantity>, Option<u8>)> {
    METRICS
        .iter()
        .map(|m| (m.name, Unit::from_code(m.unit), m.quantity, m.decimals))
        .chain(
            DERIVED
                .iter()
                .map(|d| (d.name, Some(d.unit), d.quantity, d.decimals)),
        )
}

pub fn build() -> Catalogue {
    let units = UNIT_INFO
        .iter()
        .map(|info| {
            let quantities = QUANTITIES
                .iter()
                .filter(|q| {
                    served().any(|(_, stored, quantity, _)| {
                        quantity == Some(q.quantity)
                            && stored.is_some_and(|s| {
                                s == info.unit
                                    || CONVERSIONS.iter().any(|c| c.from == s && c.to == info.unit)
                            })
                    })
                })
                .map(|q| q.name)
                .collect();
            (
                info.name,
                UnitEntry {
                    label: info.label,
                    quantities,
                },
            )
        })
        .collect();

    let mut metrics = BTreeMap::new();
    for m in &METRICS {
        let aggregates = AGGREGATES
            .into_iter()
            .filter(|s| {
                LEVELS[0]
                    .columns
                    .iter()
                    .any(|c| c.metric == m.key && c.strategy == *s)
            })
            .map(aggregate_name)
            .collect();
        let unit = Unit::from_code(m.unit);
        metrics.insert(
            m.name,
            MetricEntry {
                label: m.label,
                quantity: m.quantity.map(Quantity::code),
                decimals: m.decimals.or(unit.and_then(|u| u.info().decimals)),
                aggregates,
                derived: false,
            },
        );
    }
    for d in &DERIVED {
        metrics.insert(
            d.name,
            MetricEntry {
                label: d.label,
                quantity: d.quantity.map(Quantity::code),
                decimals: d.decimals.or(d.unit.info().decimals),
                aggregates: if derived_has_history(d.name) {
                    vec![aggregate_name(Strategy::Mean)]
                } else {
                    Vec::new()
                },
                derived: true,
            },
        );
    }
    Catalogue { units, metrics }
}

/// The serialised catalogue, built on first use.
pub fn bytes() -> Arc<[u8]> {
    static BYTES: LazyLock<Arc<[u8]>> = LazyLock::new(|| {
        serde_json::to_vec(&build())
            .map(Arc::from)
            .unwrap_or_else(|_| Arc::from(&b"{}"[..]))
    });
    Arc::clone(&BYTES)
}

/// The catalogue, tagged by a hash of its bytes.
pub fn respond(request: &HeaderMap) -> Response<Body> {
    static TAG: LazyLock<String> = LazyLock::new(|| {
        let mut tag = Tag::new();
        tag.add(&bytes()[..]);
        tag.finish()
    });
    if matches(&TAG, request) {
        let mut r = bytes_response(Body::empty(), DAY, Some(&TAG));
        *r.status_mut() = StatusCode::NOT_MODIFIED;
        r.headers_mut().remove(header::CONTENT_TYPE);
        return r;
    }
    bytes_response(Body::from(Bytes::from_owner(bytes())), DAY, Some(&TAG))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn catalogue() -> Value {
        serde_json::from_slice(&bytes()).expect("json")
    }

    #[test]
    fn entries_look_as_the_spec_shows() {
        let c = catalogue();
        assert_eq!(
            c["metrics"]["out_temp"],
            json!({"label": "Temperature", "quantity": "temperature", "decimals": 1,
                   "aggregates": ["mean", "min", "max"]})
        );
        assert_eq!(
            c["metrics"]["snow_24h"],
            json!({"label": "Snow, last 24 hours", "quantity": "snow", "decimals": 1,
                   "derived": true})
        );
        assert_eq!(
            c["metrics"]["dew_point"],
            json!({"label": "Dew point", "quantity": "temperature", "decimals": 1,
                   "aggregates": ["mean"], "derived": true})
        );
        assert_eq!(
            c["units"]["degC"],
            json!({"label": "°C", "quantities": ["temperature"]})
        );
        assert_eq!(
            c["units"]["in"],
            json!({"label": "in", "quantities": ["rain", "snow"]})
        );
        assert_eq!(
            c["units"]["mm_per_hour"]["quantities"],
            json!(["rain", "snow"])
        );
        assert_eq!(c["units"]["cm_per_hour"]["quantities"], json!(["snow"]));
    }

    #[test]
    fn no_metric_is_missing() {
        let c = catalogue();
        let metrics = c["metrics"].as_object().expect("an object");
        assert_eq!(metrics.len(), METRICS.len() + DERIVED.len());
        for m in &METRICS {
            assert!(metrics.contains_key(m.name), "{}", m.name);
        }
        for d in &DERIVED {
            assert_eq!(metrics[d.name]["derived"], json!(true), "{}", d.name);
        }
        assert_eq!(
            c["units"].as_object().expect("an object").len(),
            UNIT_INFO.len()
        );
        assert!(metrics["extra_text1"].get("aggregates").is_none());
        assert!(metrics["extra_text1"].get("quantity").is_none());
    }
}
