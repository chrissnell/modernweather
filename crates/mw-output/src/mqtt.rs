//! The MQTT output to Home Assistant.
//!
//! docs/superpowers/specs/2026-12-05-mqtt-home-assistant-design.md is the design, and
//! docs/reconciliation.md A-MQTT-1 explains why it lives here and is three components:
//! `mqtt:fold` folds readings into [`Shared`], `mqtt:publish` sends from it on the interval,
//! and `mqtt:retire` removes the devices from Home Assistant while the output is off.

pub mod board;
pub mod client;
pub mod discovery;
pub mod fields;
pub mod fold;
pub mod ha;
pub mod plan;
pub mod probe;
pub mod publisher;
pub mod retire;
pub mod settings;
pub mod state;
pub mod status;

pub use client::{options as client_options, Trouble};
pub use plan::{register, MqttConfig, MqttOutput, MqttPlanError, FOLD_ID, PUBLISH_ID, RETIRE_ID};
pub use probe::{find_home_assistant, test_connection};
pub use publisher::{MqttStation, Publisher, PublisherParts};
pub use retire::Retire;
pub use settings::{MqttSettings, RawSettings, Topics};
pub use status::{Light, Status, StatusView};

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, Utc};
use mw_component::Zone;
use mw_types::{Reading, StationKey};

use self::board::StationBoard;

/// What `mqtt:fold` writes and `mqtt:publish` reads. The binary keeps one for the life of
/// the process (`boot::Slots`), so a re-plan does not lose today's figures.
#[derive(Debug, Default)]
pub struct Shared {
    boards: Mutex<BTreeMap<StationKey, StationBoard>>,
    status: Status,
}

impl Shared {
    /// A fresh one.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Take in one reading for one station.
    pub fn fold(
        &self,
        station: &StationKey,
        reading: &Arc<Reading>,
        received_at: DateTime<Utc>,
        zone: Option<Zone>,
    ) {
        self.boards()
            .entry(station.clone())
            .or_default()
            .fold(reading, received_at, zone);
    }

    /// The light and sentence for the management page.
    pub fn status(&self, now: DateTime<Utc>) -> StatusView {
        self.status.view(now)
    }

    pub(crate) fn status_mut(&self) -> &Status {
        &self.status
    }

    pub(crate) fn boards(&self) -> MutexGuard<'_, BTreeMap<StationKey, StationBoard>> {
        self.boards.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
