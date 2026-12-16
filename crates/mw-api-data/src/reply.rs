//! JSON responses, their `ETag`s and the `304` a matching `If-None-Match` gets.

use std::hash::{DefaultHasher, Hash, Hasher};

use axum::body::Body;
use axum::http::{header, HeaderMap, HeaderValue, Response, StatusCode};
use serde::Serialize;

use crate::error::ApiError;

/// Readings and lists: a client polling with `If-None-Match` gets `304` between readings.
pub const SHORT: &str = "public, max-age=15";
/// Current readings: revalidated on every poll, as fresh as `/latest`, with the `ETag`
/// answering `304` between readings.
pub const LIVE: &str = "no-cache";
/// The catalogue, which changes only with the software.
pub const DAY: &str = "public, max-age=86400";
/// Forecasts, alerts and the almanac.
pub const MINUTE: &str = "public, max-age=60";

/// An `ETag` built from everything a body depends on. `DefaultHasher` is stable within a
/// process, which is all an `ETag` needs.
#[derive(Debug, Default)]
pub struct Tag(DefaultHasher);

impl Tag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, part: impl Hash) -> &mut Self {
        part.hash(&mut self.0);
        self
    }

    pub fn finish(&self) -> String {
        format!("\"v2-{:016x}\"", self.0.finish())
    }
}

/// Whether `If-None-Match` names `etag`: a comma list, weak tags compared as strong, `*`
/// matching anything.
pub fn matches(etag: &str, headers: &HeaderMap) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .any(|t| t == "*" || t.strip_prefix("W/").unwrap_or(t) == etag)
}

/// `body` as JSON with `Cache-Control: cache` and an `ETag` over `tag` and the body's
/// bytes, or `304` when the request already holds that tag.
///
/// `tag` carries what the bytes do not show, such as the website and the units asked for,
/// so two requests share a tag only when they would share a body.
pub fn json<T: Serialize>(
    body: &T,
    cache: &'static str,
    mut tag: Tag,
    request: &HeaderMap,
) -> Response<Body> {
    let bytes = match serde_json::to_vec(body) {
        Ok(bytes) => bytes,
        Err(e) => {
            tracing::warn!(err = %e, "a v2 body could not be encoded");
            return ApiError::Unavailable("The response could not be built.".into())
                .into_response();
        }
    };
    let etag = tag.add(&bytes).finish();
    if matches(&etag, request) {
        return with_headers(
            Response::new(Body::empty()),
            StatusCode::NOT_MODIFIED,
            cache,
            Some(&etag),
        );
    }
    bytes_response(bytes, cache, Some(&etag))
}

/// Bytes already serialised as JSON.
pub fn bytes_response(
    bytes: impl Into<Body>,
    cache: &'static str,
    etag: Option<&str>,
) -> Response<Body> {
    let mut r = with_headers(Response::new(bytes.into()), StatusCode::OK, cache, etag);
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    r
}

fn with_headers(
    mut r: Response<Body>,
    status: StatusCode,
    cache: &'static str,
    etag: Option<&str>,
) -> Response<Body> {
    *r.status_mut() = status;
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if let Some(v) = etag.and_then(|t| HeaderValue::from_str(t).ok()) {
        h.insert(header::ETAG, v);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(parts: &[&str]) -> String {
        let mut t = Tag::new();
        for p in parts {
            t.add(p);
        }
        t.finish()
    }

    #[test]
    fn a_tag_follows_its_inputs() {
        assert_eq!(tag(&["1", "us"]), tag(&["1", "us"]));
        assert_ne!(tag(&["1", "us"]), tag(&["1", "metric"]));
        assert!(tag(&[]).starts_with("\"v2-"));
    }

    #[test]
    fn if_none_match_is_a_comma_list_with_weak_tags() {
        let mut h = HeaderMap::new();
        h.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_static("\"other\", W/\"v2-1\""),
        );
        assert!(matches("\"v2-1\"", &h));
        assert!(!matches("\"v2-2\"", &h));
        assert!(!matches("\"v2-1\"", &HeaderMap::new()));
        h.insert(header::IF_NONE_MATCH, HeaderValue::from_static("*"));
        assert!(matches("\"v2-2\"", &h));
    }

    #[test]
    fn a_matching_request_gets_304_with_the_tag() {
        let body = serde_json::json!({"a": 1});
        let first = json(&body, SHORT, Tag::new(), &HeaderMap::new());
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(first.headers()[header::CONTENT_TYPE], "application/json");
        let etag = first.headers()[header::ETAG].clone();

        let mut h = HeaderMap::new();
        h.insert(header::IF_NONE_MATCH, etag.clone());
        let r = json(&body, SHORT, Tag::new(), &h);
        assert_eq!(r.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(r.headers()[header::ETAG], etag);
        assert_eq!(r.headers()[header::CACHE_CONTROL], SHORT);

        let changed = json(&serde_json::json!({"a": 2}), SHORT, Tag::new(), &h);
        assert_eq!(changed.status(), StatusCode::OK);
        let mut other = Tag::new();
        other.add("metric");
        assert_eq!(json(&body, SHORT, other, &h).status(), StatusCode::OK);
    }
}
