//! `/metrics` on the management socket.
//!
//! The scrape closure is rebuilt on every plan: it captures the snapshot state and the
//! collector slot, and both change when a save is committed. The management router is
//! built once. [`LiveMetrics`] is the seam between them. It is held in `boot::Slots`, so it
//! survives a re-plan, and it is published at the same moment as the route tables.

use std::sync::{Arc, RwLock};

/// The current scrape renderer.
pub(crate) struct LiveMetrics(RwLock<mw_http::Render>);

impl LiveMetrics {
    /// Renders nothing until the first plan publishes.
    pub(crate) fn new() -> Self {
        LiveMetrics(RwLock::new(Arc::new(String::new)))
    }

    /// Swap in the renderer for a configuration that has just been committed.
    pub(crate) fn publish(&self, render: mw_http::Render) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = render;
    }

    /// Render the payload. The lock is released before the closure runs.
    pub(crate) fn render(&self) -> String {
        let render = Arc::clone(&self.0.read().unwrap_or_else(|e| e.into_inner()));
        render()
    }
}

/// The management router with `/metrics` merged in, **outside** its login guard.
///
/// Deliberate: Prometheus cannot sign in, and the management socket is a LAN surface. It
/// binds loopback until an administrator exists, and `listener.management_listen_addr`
/// after that (W5 §3.4). The merge must come after `mw_api_mgmt::router` has applied its
/// guard layer: an axum layer covers only the routes that existed when it was applied.
/// Do not move this route behind the guard. That would break every scraper. It also skips
/// the guard's Host/Origin checks, which is acceptable only because it is read-only.
pub(crate) fn with_metrics(mgmt: axum::Router, live: Arc<LiveMetrics>) -> axum::Router {
    mgmt.merge(mw_http::metrics_router(mw_http::MetricsRoute::new(
        Arc::new(move || live.render()),
        mw_obs::CONTENT_TYPE,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    /// A stand-in for `mw_api_mgmt::router`: an API wrapped in a guard that refuses
    /// everything, plus a fallback. That is the shape the real one has.
    fn guarded() -> axum::Router {
        axum::Router::new()
            .route("/api/v1/config", axum::routing::get(|| async { "secret" }))
            .layer(axum::middleware::from_fn(
                |_req: axum::extract::Request, _next: axum::middleware::Next| async {
                    StatusCode::UNAUTHORIZED
                },
            ))
            .fallback(|| async { "the bundle" })
    }

    async fn get(router: axum::Router, path: &str) -> (StatusCode, String) {
        let resp = router
            .oneshot(
                Request::builder()
                    .uri(path)
                    .body(Body::empty())
                    .expect("legal"),
            )
            .await
            .expect("infallible");
        let status = resp.status();
        let body = axum::body::to_bytes(resp.into_body(), 1 << 16)
            .await
            .expect("readable");
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn metrics_is_served_without_a_session_and_the_api_is_not() {
        let live = Arc::new(LiveMetrics::new());
        live.publish(Arc::new(|| "mw_up 1\n".to_string()));
        let router = with_metrics(guarded(), Arc::clone(&live));

        let (status, body) = get(router.clone(), "/metrics").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "mw_up 1\n");

        let (status, _) = get(router, "/api/v1/config").await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "the guard still covers the API"
        );
    }

    #[tokio::test]
    async fn a_published_renderer_replaces_the_previous_one() {
        let live = Arc::new(LiveMetrics::new());
        let router = with_metrics(guarded(), Arc::clone(&live));
        assert_eq!(
            get(router.clone(), "/metrics").await.1,
            "",
            "empty before the first plan"
        );

        live.publish(Arc::new(|| "first\n".to_string()));
        assert_eq!(get(router.clone(), "/metrics").await.1, "first\n");
        live.publish(Arc::new(|| "second\n".to_string()));
        assert_eq!(get(router, "/metrics").await.1, "second\n");
    }
}
