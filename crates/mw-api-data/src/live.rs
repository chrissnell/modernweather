//! The live reading feed: each station's current reading, then one more every time its
//! snapshot changes. gRPC's `WatchReadings` and the SSE `/data/v2/readings/stream` both
//! serve it.
//!
//! **No task of its own.** Every task in the process belongs to `mw_supervisor::task`
//! (§3.2), so the response stream does the waiting itself: one `WatchStream` per station,
//! merged, read and turned into a reading each time the client asks for the next one. A
//! watch keeps only the newest snapshot, so a slow client skips readings rather than
//! queueing them, and a client that goes away drops the whole thing. A closed watch or the
//! component stopping ends the feed, so the client watches again.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use mw_component::{Snapshot, SnapshotKey};
use mw_types::units::UnitChoice;
use tokio_stream::wrappers::WatchStream;
use tokio_stream::{Stream, StreamExt as _, StreamMap};

use crate::component::Handlers;
use crate::config::{StationView, WebsiteView};
use crate::error::ApiError;
use crate::reading::{self, ReadingBody};

/// Resolves every station and subscribes to each before anything is sent, so a station
/// out of scope is an error rather than a feed that never speaks.
pub fn start(
    h: &Arc<Handlers>,
    website: &WebsiteView,
    choice: UnitChoice,
    only: Option<Vec<&'static str>>,
    ids: Option<&[i64]>,
    units_map: bool,
) -> Result<Feed, ApiError> {
    let mut stations = Vec::new();
    let mut changes = StreamMap::new();
    for (i, station) in reading::named(h, website, ids)?.into_iter().enumerate() {
        let rx = h
            .snapshot
            .subscribe(&SnapshotKey::new(website.id, station.key.clone()))
            .ok_or_else(|| ApiError::no_station(station.id))?;
        // The watch's value as it stands comes first, which is the current reading.
        changes.insert(i, WatchStream::new(rx));
        stations.push(station.clone());
    }
    Ok(Feed::new(Watching {
        h: Arc::clone(h),
        stations,
        choice,
        only,
        units_map,
        changes,
    }))
}

struct Watching {
    h: Arc<Handlers>,
    stations: Vec<StationView>,
    choice: UnitChoice,
    only: Option<Vec<&'static str>>,
    units_map: bool,
    changes: StreamMap<usize, WatchStream<Option<Arc<Snapshot>>>>,
}

/// The next reading, or `None` when the feed is over, and the state to read the one after.
type Step = Option<(ReadingBody, Watching)>;

impl Watching {
    async fn step(mut self) -> Step {
        let next = tokio::select! {
            () = self.h.stop.cancelled() => None,
            next = self.changes.next() => next,
        };
        let (i, snapshot) = next?;
        let station = &self.stations[i];
        let cur = reading::from_snapshot(&self.h, station, snapshot).await;
        let body = reading::body(
            station,
            &cur,
            &self.choice,
            self.only.as_deref(),
            self.units_map,
        );
        Some((body, self))
    }
}

/// The feed, driven by [`Watching::step`] as `mw-collector`'s `AckStream` is driven by its
/// session. It ends when the component stops or the watches close.
pub struct Feed {
    next: Option<Pin<Box<dyn Future<Output = Step> + Send>>>,
    watching: Option<Watching>,
}

impl fmt::Debug for Feed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Feed")
            .field("open", &self.is_open())
            .finish_non_exhaustive()
    }
}

impl Feed {
    /// Nothing to watch is a feed that ends at once.
    fn new(watching: Watching) -> Self {
        Self {
            next: None,
            watching: (!watching.stations.is_empty()).then_some(watching),
        }
    }

    /// Whether the feed may still yield, which is false at once when it watches nothing.
    pub fn is_open(&self) -> bool {
        self.watching.is_some() || self.next.is_some()
    }
}

impl Stream for Feed {
    type Item = ReadingBody;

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
            Poll::Ready(step) => {
                self.next = None;
                Poll::Ready(step.map(|(body, watching)| {
                    self.watching = Some(watching);
                    body
                }))
            }
        }
    }
}
