//! `WatchReadings`: the [`live`] feed in protobuf. Each station's current reading, then one
//! more every time its snapshot changes. A closed watch or the component stopping ends the
//! stream with `UNAVAILABLE`, so the client watches again.

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::response::Response;
use mw_component::BoxFuture;
use mw_proto::wire::modernweather::data::v2 as pb;
use tonic::server::{Grpc, ServerStreamingService};
use tonic::Status;

use super::convert;
use crate::component::{Handlers, RouteState};
use crate::config::WebsiteView;
use crate::error::ApiError;
use crate::live::{self, Feed};

const STOPPED: &str = "The live feed stopped. Watch again.";

pub async fn handle(State(state): State<Arc<RouteState>>, request: Request) -> Response {
    let (h, website) = match super::resolve(&state, &request) {
        Ok(r) => r,
        Err(status) => return status.into_http::<Body>(),
    };
    let mut grpc = Grpc::new(tonic_prost::ProstCodec::<
        pb::Reading,
        pb::WatchReadingsRequest,
    >::default())
    .max_decoding_message_size(super::MAX_REQUEST);
    grpc.server_streaming(Watch { h, website }, request)
        .await
        .map(Body::new)
}

struct Watch {
    h: Arc<Handlers>,
    website: WebsiteView,
}

impl ServerStreamingService<pb::WatchReadingsRequest> for Watch {
    type Response = pb::Reading;
    type ResponseStream = Readings;
    type Future = BoxFuture<'static, Result<tonic::Response<Readings>, Status>>;

    fn call(&mut self, request: tonic::Request<pb::WatchReadingsRequest>) -> Self::Future {
        let started = start(&self.h, &self.website, request.into_inner());
        Box::pin(async move { started.map(tonic::Response::new).map_err(|e| e.to_status()) })
    }
}

/// Every station is resolved and subscribed to before the stream starts, so a station
/// out of scope is `NOT_FOUND` rather than a stream that never speaks.
fn start(
    h: &Arc<Handlers>,
    website: &WebsiteView,
    req: pb::WatchReadingsRequest,
) -> Result<Readings, ApiError> {
    let choice = convert::units(website, req.units.as_ref())?;
    let only = convert::metrics(&req.metrics)?;
    let ids = convert::station_ids(&req.stations)?;
    let feed = live::start(h, website, choice, only, ids.as_deref(), true)?;
    Ok(Readings::new(feed))
}

/// The response stream: the live feed in protobuf, then `UNAVAILABLE` once when it ends.
pub struct Readings {
    feed: Feed,
    stopped: bool,
}

impl fmt::Debug for Readings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Readings")
            .field("feed", &self.feed)
            .finish_non_exhaustive()
    }
}

impl Readings {
    /// Nothing to watch is a stream that ends at once, without `UNAVAILABLE`.
    fn new(feed: Feed) -> Self {
        let stopped = !feed.is_open();
        Self { feed, stopped }
    }
}

impl tonic::codegen::tokio_stream::Stream for Readings {
    type Item = Result<pb::Reading, Status>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.stopped {
            return Poll::Ready(None);
        }
        match Pin::new(&mut self.feed).poll_next(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Some(body)) => Poll::Ready(Some(Ok(convert::reading(body)))),
            Poll::Ready(None) => {
                self.stopped = true;
                Poll::Ready(Some(Err(Status::unavailable(STOPPED))))
            }
        }
    }
}
