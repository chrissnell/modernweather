//! `mqtt:fold`: takes each reading into [`Shared`]. No I/O, so the Lossy subscription's
//! five-second deadline is never at risk.

use std::collections::BTreeMap;
use std::sync::Arc;

use mw_component::{BoxFuture, ComponentError, Cx, OnReading, ReadingBatch, Zone};
use mw_types::StationKey;

use super::Shared;

/// The `mqtt:fold` body.
#[derive(Debug)]
pub struct Fold {
    shared: Arc<Shared>,
    zones: BTreeMap<StationKey, Option<Zone>>,
}

impl Fold {
    /// Fold the stations in `zones`, each in its own zone.
    pub fn new(shared: Arc<Shared>, zones: BTreeMap<StationKey, Option<Zone>>) -> Self {
        Self { shared, zones }
    }
}

impl OnReading for Fold {
    fn readings<'a>(
        &'a mut self,
        batch: ReadingBatch,
        _cx: &'a Cx,
    ) -> BoxFuture<'a, Result<(), ComponentError>> {
        Box::pin(async move {
            for envelope in batch.envelopes() {
                if let Some(zone) = self.zones.get(&envelope.station) {
                    self.shared.fold(
                        &envelope.station,
                        &envelope.reading,
                        envelope.received_at,
                        *zone,
                    );
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use mw_component::{ComponentId, Generation, ReadingBatch};
    use mw_types::{Envelope, OriginId, Provenance, Reading, Seq};

    fn cx() -> Cx {
        let (_tx, rx) = tokio::sync::watch::channel(Generation::ZERO);
        Cx::new(
            ComponentId::new("mqtt:fold").expect("valid"),
            tokio_util::sync::CancellationToken::new(),
            Generation::ZERO,
            rx,
        )
    }

    fn envelope(station: &str, temp: f32) -> Envelope {
        let now = Utc::now();
        Envelope {
            station: StationKey::new(station),
            observed_at: now,
            received_at: now,
            provenance: Provenance::admitted(OriginId::new([1; 16]), Seq::new(1)),
            reading: Arc::new(Reading {
                time: now,
                out_temp: Some(temp),
                ..Reading::default()
            }),
        }
    }

    #[tokio::test]
    async fn folds_configured_stations_and_ignores_the_rest() {
        let shared = Shared::new();
        let zones = [(StationKey::new("backyard"), None)].into_iter().collect();
        let mut fold = Fold::new(Arc::clone(&shared), zones);
        let batch = ReadingBatch::new(vec![envelope("backyard", 41.0), envelope("elsewhere", 9.0)]);
        fold.readings(batch, &cx()).await.expect("folds");
        let boards = shared.boards();
        assert!(boards
            .get(&StationKey::new("backyard"))
            .is_some_and(|b| b.seen().contains("out_temp")));
        assert!(boards.get(&StationKey::new("elsewhere")).is_none());
    }
}
