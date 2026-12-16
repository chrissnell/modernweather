//! `WatchReadings`: each station's current reading, then one more every time its snapshot
//! changes.
//!
//! **No task of its own.** Every task in the process belongs to `mw_supervisor::task`
//! (§3.2), so the response stream does the waiting itself: one `WatchStream` per station,
//! merged, read and turned into a reading each time the client asks for the next one. A
//! watch keeps only the newest snapshot, so a slow client skips readings rather than
//! queueing them, and a client that goes away drops the whole thing. A closed watch or the
//! component stopping ends the stream with `UNAVAILABLE`, so the client watches again.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::response::Response;
use mw_component::{BoxFuture, Snapshot, SnapshotKey};
use mw_proto::wire::modernweather::data::v2 as pb;
use mw_types::units::UnitChoice;
use tokio_stream::wrappers::WatchStream;
use tokio_stream::{StreamExt as _, StreamMap};
use tonic::server::{Grpc, ServerStreamingService};
use tonic::Status;

use super::convert;
use crate::component::{Handlers, RouteState};
use crate::config::{StationView, WebsiteView};
use crate::error::ApiError;
use crate::reading;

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
        Box::pin(async move {
            started
                .map(|w| tonic::Response::new(Readings::new(w)))
                .map_err(|e| e.to_status())
        })
    }
}

/// Resolves every station and subscribes to each before the stream starts, so a station
/// out of scope is `NOT_FOUND` rather than a stream that never speaks.
fn start(
    h: &Arc<Handlers>,
    website: &WebsiteView,
    req: pb::WatchReadingsRequest,
) -> Result<Watching, ApiError> {
    let choice = convert::units(website, req.units.as_ref())?;
    let only = convert::metrics(&req.metrics)?;
    let ids = convert::station_ids(&req.stations)?;
    let mut stations = Vec::new();
    let mut changes = StreamMap::new();
    for (i, station) in reading::named(h, website, ids.as_deref())?
        .into_iter()
        .enumerate()
    {
        let rx = h
            .snapshot
            .subscribe(&SnapshotKey::new(website.id, station.key.clone()))
            .ok_or_else(|| ApiError::no_station(station.id))?;
        // The watch's value as it stands comes first, which is the current reading.
        changes.insert(i, WatchStream::new(rx));
        stations.push(station.clone());
    }
    Ok(Watching {
        h: Arc::clone(h),
        stations,
        choice,
        only,
        changes,
    })
}

struct Watching {
    h: Arc<Handlers>,
    stations: Vec<StationView>,
    choice: UnitChoice,
    only: Option<Vec<&'static str>>,
    changes: StreamMap<usize, WatchStream<Option<Arc<Snapshot>>>>,
}

/// A reading or the error that ends the stream, and the state to read the next one from.
type Step = (Result<pb::Reading, Status>, Option<Watching>);

impl Watching {
    async fn step(mut self) -> Step {
        let next = tokio::select! {
            () = self.h.stop.cancelled() => None,
            next = self.changes.next() => next,
        };
        let Some((i, snapshot)) = next else {
            return (Err(Status::unavailable(STOPPED)), None);
        };
        let station = &self.stations[i];
        let cur = reading::from_snapshot(&self.h, station, snapshot).await;
        let body = reading::body(station, &cur, &self.choice, self.only.as_deref(), true);
        (Ok(convert::reading(body)), Some(self))
    }
}

/// The response stream, driven by [`Watching::step`] as `mw-collector`'s `AckStream` is
/// driven by its session.
pub struct Readings {
    next: Option<Pin<Box<dyn Future<Output = Step> + Send>>>,
    watching: Option<Watching>,
}

impl fmt::Debug for Readings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Readings")
            .field("open", &(self.watching.is_some() || self.next.is_some()))
            .finish_non_exhaustive()
    }
}

impl Readings {
    /// Nothing to watch is a stream that ends at once.
    fn new(watching: Watching) -> Self {
        Self {
            next: None,
            watching: (!watching.stations.is_empty()).then_some(watching),
        }
    }
}

impl tonic::codegen::tokio_stream::Stream for Readings {
    type Item = Result<pb::Reading, Status>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.next.is_none() {
            let Some(watching) = self.watching.take() else {
                return Poll::Ready(None);
            };
            self.next = Some(Box::pin(watching.step()));
        }
        let Some(future) = self.next.as_mut() else {
            return Poll::Ready(None);
        };
        match future.as_mut().poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready((item, watching)) => {
                self.next = None;
                self.watching = watching;
                Poll::Ready(Some(item))
            }
        }
    }
}
