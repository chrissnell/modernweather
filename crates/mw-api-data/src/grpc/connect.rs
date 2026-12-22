//! The browser's ways into `WeatherData`: gRPC-web, and the Connect protocol for unary calls.
//!
//! gRPC-web is translated in front of the gRPC route by `tonic-web`, so it is gRPC in all but
//! framing. Connect unary is the raw message in and out, and its `GET` form puts the request
//! in the URL, which lets a cache in front (Cloudflare) answer repeats with the same
//! `Cache-Control` and `ETag` the JSON route for the same data sends. Every unary method here
//! only reads, so every one answers `GET`. Only `application/proto` is spoken: prost has no
//! JSON form of these messages, and the station page sends binary.

use std::convert::Infallible;
use std::future::Future;

use axum::body::Bytes;
use axum::body::{to_bytes, Body};
use axum::extract::Request;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;
use tonic::Code;
use tower::{Layer as _, ServiceExt as _};

use super::MAX_REQUEST;
use crate::error::ApiError;
use crate::params::Query;
use crate::reply::{self, Tag};

const PROTO: &str = "application/proto";

/// How a request to a method path is spoken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Grpc,
    GrpcWeb,
    Connect,
}

impl Protocol {
    pub fn of(headers: &HeaderMap) -> Self {
        let ct = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if ct.starts_with("application/grpc-web") {
            Self::GrpcWeb
        } else if ct.starts_with("application/grpc") {
            Self::Grpc
        } else {
            Self::Connect
        }
    }
}

/// `request` through `tonic-web`'s translation into gRPC, answered by `grpc`, and the answer
/// translated back.
pub async fn grpc_web<G, Fut>(request: Request, grpc: G) -> Response
where
    G: FnOnce(Request) -> Fut + Send + 'static,
    Fut: Future<Output = Response> + Send + 'static,
{
    let mut grpc = Some(grpc);
    let inner = tower::service_fn(move |r: axum::http::Request<tonic::body::Body>| {
        let grpc = grpc.take();
        async move {
            let response = match grpc {
                Some(grpc) => grpc(r.map(Body::new)).await,
                None => error(Code::Internal, "The call was answered twice."),
            };
            Ok::<_, Infallible>(response)
        }
    });
    match tonic_web::GrpcWebLayer::new()
        .layer(inner)
        .oneshot(request)
        .await
    {
        Ok(response) => response.map(Body::new),
        Err(never) => match never {},
    }
}

/// Why a request message could not be read: a Connect code and a sentence, made into the
/// error response by [`Refused::into_response`] at the one place that sends it.
#[derive(Debug)]
pub struct Refused {
    code: Code,
    message: String,
    /// `415` rather than the code's own status, for a body that is not protobuf.
    media: bool,
}

impl Refused {
    fn new(code: Code, message: impl Into<String>) -> Self {
        Refused {
            code,
            message: message.into(),
            media: false,
        }
    }

    pub fn into_response(self) -> Response {
        let mut r = error(self.code, &self.message);
        if self.media {
            *r.status_mut() = StatusCode::UNSUPPORTED_MEDIA_TYPE;
        }
        r
    }
}

/// The request message of a Connect unary call, from the body of a `POST` or the query of a
/// `GET`.
pub async fn message<Req: prost::Message + Default>(request: Request) -> Result<Req, Refused> {
    let bytes = if request.method() == Method::GET {
        from_query(request.uri().query())?
    } else {
        from_body(request).await?
    };
    Req::decode(bytes).map_err(|e| {
        Refused::new(
            Code::InvalidArgument,
            format!("The request message could not be read: {e}"),
        )
    })
}

fn from_query(raw: Option<&str>) -> Result<Bytes, Refused> {
    let q = Query::parse(raw);
    match q.get("encoding") {
        Some("proto") => {}
        Some(other) => return Err(unsupported(other)),
        None => {
            return Err(Refused::new(
                Code::InvalidArgument,
                "A GET call needs encoding=proto.",
            ))
        }
    }
    if let Some(c) = q.get("compression").filter(|c| *c != "identity") {
        return Err(Refused::new(
            Code::Unimplemented,
            format!("Compression {c} is not supported; send the message uncompressed."),
        ));
    }
    let Some(text) = q.get("message") else {
        return Ok(Bytes::new());
    };
    if text.len() > MAX_REQUEST * 4 / 3 + 4 {
        return Err(Refused::new(
            Code::ResourceExhausted,
            "The request is too large.",
        ));
    }
    if q.get("base64") != Some("1") {
        // `Query` decodes to a `String`, which would replace bytes that are not UTF-8.
        return Ok(raw.map(percent_message).unwrap_or_default());
    }
    URL_SAFE_NO_PAD
        .decode(text.trim_end_matches('='))
        .or_else(|_| URL_SAFE.decode(text))
        .map(Bytes::from)
        .map_err(|_| Refused::new(Code::InvalidArgument, "The message is not valid base64url."))
}

/// The first `message` value of `raw`, percent-decoded to bytes, as a binary message sent
/// without `base64=1` is.
fn percent_message(raw: &str) -> Bytes {
    let Some(value) = raw
        .split('&')
        .filter_map(|p| p.split_once('='))
        .find(|(k, v)| *k == "message" && !v.is_empty())
        .map(|(_, v)| v.as_bytes())
    else {
        return Bytes::new();
    };
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(value.len());
    let mut i = 0;
    while i < value.len() {
        match value[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < value.len() => match (hex(value[i + 1]), hex(value[i + 2])) {
                (Some(hi), Some(lo)) => {
                    out.push(hi << 4 | lo);
                    i += 3;
                    continue;
                }
                _ => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    Bytes::from(out)
}

async fn from_body(request: Request) -> Result<Bytes, Refused> {
    let ct = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let media = ct.split(';').next().unwrap_or("").trim();
    if media != PROTO {
        return Err(unsupported(media));
    }
    if let Some(enc) = request
        .headers()
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .filter(|e| *e != "identity")
    {
        return Err(Refused::new(
            Code::Unimplemented,
            format!("Content-Encoding {enc} is not supported; send the message uncompressed."),
        ));
    }
    to_bytes(request.into_body(), MAX_REQUEST)
        .await
        .map_err(|_| Refused::new(Code::ResourceExhausted, "The request is too large."))
}

fn unsupported(media: &str) -> Refused {
    Refused {
        media: true,
        ..Refused::new(
            Code::Unimplemented,
            format!("Only application/proto is spoken here, not {media:?}."),
        )
    }
}

/// The answer to a Connect unary call: the message with `cache` and an `ETag` over the
/// website, the units and the bytes, or `304` when the request already holds that tag.
pub fn answer(
    body: &impl prost::Message,
    cache: &'static str,
    mut tag: Tag,
    request: &HeaderMap,
) -> Response {
    let bytes = body.encode_to_vec();
    let etag = tag.add(&bytes).finish();
    let mut r = if reply::matches(&etag, request) {
        let mut r = Response::new(Body::empty());
        *r.status_mut() = StatusCode::NOT_MODIFIED;
        r
    } else {
        let mut r = Response::new(Body::from(bytes));
        r.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(PROTO));
        r
    };
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if let Ok(v) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, v);
    }
    r
}

pub fn failure(e: &ApiError) -> Response {
    let status = e.to_status();
    let mut r = error(status.code(), status.message());
    if matches!(e, ApiError::Busy(_)) {
        r.headers_mut().insert(
            header::RETRY_AFTER,
            HeaderValue::from_static(crate::error::BUSY_RETRY_AFTER),
        );
    }
    r
}

/// A Connect error: the code's HTTP status and `{"code", "message"}`, never cached.
pub fn error(code: Code, message: &str) -> Response {
    let body = serde_json::json!({ "code": name(code), "message": message });
    let mut r = Response::new(Body::from(body.to_string()));
    *r.status_mut() = http_status(code);
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

fn name(code: Code) -> &'static str {
    match code {
        Code::Ok => "ok",
        Code::Cancelled => "canceled",
        Code::Unknown => "unknown",
        Code::InvalidArgument => "invalid_argument",
        Code::DeadlineExceeded => "deadline_exceeded",
        Code::NotFound => "not_found",
        Code::AlreadyExists => "already_exists",
        Code::PermissionDenied => "permission_denied",
        Code::ResourceExhausted => "resource_exhausted",
        Code::FailedPrecondition => "failed_precondition",
        Code::Aborted => "aborted",
        Code::OutOfRange => "out_of_range",
        Code::Unimplemented => "unimplemented",
        Code::Internal => "internal",
        Code::Unavailable => "unavailable",
        Code::DataLoss => "data_loss",
        Code::Unauthenticated => "unauthenticated",
    }
}

/// The Connect protocol's table of HTTP statuses.
fn http_status(code: Code) -> StatusCode {
    match code {
        Code::Ok => StatusCode::OK,
        Code::Cancelled => StatusCode::from_u16(499).unwrap_or(StatusCode::BAD_REQUEST),
        Code::InvalidArgument | Code::FailedPrecondition | Code::OutOfRange => {
            StatusCode::BAD_REQUEST
        }
        Code::DeadlineExceeded => StatusCode::GATEWAY_TIMEOUT,
        Code::NotFound => StatusCode::NOT_FOUND,
        Code::AlreadyExists | Code::Aborted => StatusCode::CONFLICT,
        Code::PermissionDenied => StatusCode::FORBIDDEN,
        Code::ResourceExhausted => StatusCode::TOO_MANY_REQUESTS,
        Code::Unimplemented => StatusCode::NOT_IMPLEMENTED,
        Code::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        Code::Unauthenticated => StatusCode::UNAUTHORIZED,
        Code::Unknown | Code::Internal | Code::DataLoss => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_content_type_picks_the_protocol() {
        let of = |ct: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::CONTENT_TYPE, HeaderValue::from_str(ct).unwrap());
            Protocol::of(&h)
        };
        assert_eq!(of("application/grpc"), Protocol::Grpc);
        assert_eq!(of("application/grpc+proto"), Protocol::Grpc);
        assert_eq!(of("application/grpc-web+proto"), Protocol::GrpcWeb);
        assert_eq!(of("application/grpc-web-text"), Protocol::GrpcWeb);
        assert_eq!(of("application/proto"), Protocol::Connect);
        assert_eq!(Protocol::of(&HeaderMap::new()), Protocol::Connect);
    }

    #[test]
    fn a_get_message_is_base64url_with_or_without_padding() {
        let raw = [8u8, 2, 0xfb, 0xff];
        let unpadded = URL_SAFE_NO_PAD.encode(raw);
        let padded = URL_SAFE.encode(raw);
        for text in [unpadded, padded] {
            let q = format!("connect=v1&encoding=proto&base64=1&message={text}");
            assert_eq!(&from_query(Some(&q)).unwrap()[..], &raw);
        }
    }

    #[test]
    fn a_percent_encoded_message_keeps_bytes_that_are_not_utf8() {
        // station 200 is the varint c8 01: c8 alone is not UTF-8.
        let raw = [8u8, 0xc8, 0x01, b' ', b'%'];
        let q = "connect=v1&encoding=proto&message=%08%C8%01+%25";
        assert_eq!(&from_query(Some(q)).unwrap()[..], &raw);
    }

    #[test]
    fn a_get_without_a_message_is_the_empty_message() {
        let got = from_query(Some("encoding=proto")).unwrap();
        assert!(got.is_empty());
    }

    #[test]
    fn json_and_compression_are_refused_by_name() {
        let r = from_query(Some("encoding=json&message=%7B%7D"))
            .unwrap_err()
            .into_response();
        assert_eq!(r.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
        let r = from_query(Some("encoding=proto&compression=gzip&message=AA"))
            .unwrap_err()
            .into_response();
        assert_eq!(r.status(), StatusCode::NOT_IMPLEMENTED);
        let r = from_query(Some("message=AA")).unwrap_err().into_response();
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn an_error_is_never_cached_and_carries_connects_code_name() {
        let r = error(Code::NotFound, "No such station.");
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
        assert_eq!(r.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(r.headers()[header::CONTENT_TYPE], "application/json");
        assert_eq!(name(Code::Cancelled), "canceled");
        assert_eq!(
            http_status(Code::Unavailable),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
}
