//! The public listener's request record, handed to the management API.
//!
//! `mw-api-mgmt` declares [`TrafficSource`] and this binary implements it over
//! `mw_http::traffic::Recorder`, for [`crate::live`]'s reason: the management API names
//! nothing of the listener's.

use std::pin::Pin;
use std::sync::Arc;

use mw_api_mgmt::host::{TrafficEntry, TrafficEvent, TrafficKind, TrafficSource};
use mw_http::traffic::{Entry, Event, Kind, Recorder};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::{Stream, StreamExt as _};

/// The recorder, as the management API sees it.
pub struct Traffic(pub Arc<Recorder>);

fn entry(e: Entry) -> TrafficEntry {
    TrafficEntry {
        id: e.id,
        ts: e.time.into(),
        ip: e.ip.to_string(),
        via: e.via.map(|v| v.to_string()),
        host: e.host.map(|h| h.to_string()),
        kind: match e.kind {
            Kind::Web => TrafficKind::Web,
            Kind::Rest => TrafficKind::Rest,
            Kind::Grpc => TrafficKind::Grpc,
        },
        method: e.method,
        path: e.path,
        status: e.status,
        grpc_status: e.grpc_status,
        duration_ms: e.duration_ms,
        site: e.site,
        user_agent: e.user_agent,
    }
}

fn event(e: Event) -> TrafficEvent {
    match e {
        Event::Request(e) => TrafficEvent::Request(entry(e)),
        Event::Finished {
            id,
            duration_ms,
            grpc_status,
        } => TrafficEvent::Finished {
            id,
            duration_ms,
            grpc_status,
        },
        Event::Named { ip, host } => TrafficEvent::Named {
            ip: ip.to_string(),
            host: host.to_string(),
        },
    }
}

impl TrafficSource for Traffic {
    fn recent(&self) -> Vec<TrafficEntry> {
        self.0.recent().into_iter().map(entry).collect()
    }

    fn follow(&self) -> Pin<Box<dyn Stream<Item = TrafficEvent> + Send>> {
        // A lag is the hub falling behind a burst of requests. The rows it missed are
        // still in the ring, so it is answered with a resync: every page re-reads the ring.
        Box::pin(BroadcastStream::new(self.0.subscribe()).map(|e| match e {
            Ok(e) => event(e),
            Err(_) => TrafficEvent::Resync,
        }))
    }
}
