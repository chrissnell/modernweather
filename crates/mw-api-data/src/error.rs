//! The one error shape both ways in report: the management API's body, with `detail`
//! always written.

use axum::body::Body;
use axum::http::{header, HeaderValue, Response, StatusCode};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Unavailable(String),
    /// Too many open live streams: `503` with `Retry-After`.
    #[error("{0}")]
    Busy(String),
    /// The listener's own plain `404`, as if the route did not exist: a JSON request without
    /// the website's key.
    #[error("not found")]
    NoRoute,
}

/// An error: a status and a short message meant for a person. The management API's shape.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[schema(as = Error)]
pub struct ErrorBody<'a> {
    /// What went wrong, and what to use instead where there is a fix.
    #[schema(value_type = String)]
    pub summary: &'a str,
    /// Always `null` here; the management API fills it.
    #[schema(value_type = Option<String>, required)]
    pub detail: Option<&'a str>,
}

pub const NO_WEBSITE: &str = "This server has no website set up yet.";

/// Seconds a [`ApiError::Busy`] client waits before trying again.
pub(crate) const BUSY_RETRY_AFTER: &str = "30";

impl ApiError {
    pub fn no_station(id: impl std::fmt::Display) -> Self {
        Self::NotFound(format!("No station {id} on this website."))
    }

    pub fn summary(&self) -> &str {
        match self {
            Self::BadRequest(s) | Self::NotFound(s) | Self::Unavailable(s) | Self::Busy(s) => s,
            Self::NoRoute => "Not found.",
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::NotFound(_) | Self::NoRoute => StatusCode::NOT_FOUND,
            Self::Unavailable(_) | Self::Busy(_) => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    pub fn to_status(&self) -> tonic::Status {
        let code = match self {
            Self::BadRequest(_) => tonic::Code::InvalidArgument,
            Self::NotFound(_) | Self::NoRoute => tonic::Code::NotFound,
            Self::Unavailable(_) | Self::Busy(_) => tonic::Code::Unavailable,
        };
        tonic::Status::new(code, self.summary())
    }

    pub fn into_response(self) -> Response<Body> {
        if matches!(self, Self::NoRoute) {
            return mw_http::not_found();
        }
        let body = serde_json::to_vec(&ErrorBody {
            summary: self.summary(),
            detail: None,
        })
        .unwrap_or_else(|_| b"{\"summary\":\"\",\"detail\":null}".to_vec());
        let mut response = Response::new(Body::from(body));
        *response.status_mut() = self.status();
        let headers = response.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if matches!(self, Self::Busy(_)) {
            headers.insert(
                header::RETRY_AFTER,
                HeaderValue::from_static(BUSY_RETRY_AFTER),
            );
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_body_is_the_management_apis_with_detail_null() {
        let r = ApiError::no_station(7).into_response();
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
        assert_eq!(r.headers()[header::CONTENT_TYPE], "application/json");
        assert_eq!(r.headers()[header::CACHE_CONTROL], "no-store");
        let bytes = axum::body::to_bytes(r.into_body(), 1024)
            .await
            .expect("a body");
        assert_eq!(
            &bytes[..],
            br#"{"summary":"No station 7 on this website.","detail":null}"#
        );
    }

    #[test]
    fn each_error_has_a_grpc_code() {
        assert_eq!(
            ApiError::BadRequest("x".into()).to_status().code(),
            tonic::Code::InvalidArgument
        );
        assert_eq!(
            ApiError::NotFound("x".into()).to_status().code(),
            tonic::Code::NotFound
        );
        let s = ApiError::Unavailable("down".into()).to_status();
        assert_eq!(s.code(), tonic::Code::Unavailable);
        assert_eq!(s.message(), "down");
    }
}
