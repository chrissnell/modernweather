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
pub mod ha;
pub mod settings;
pub mod state;
pub mod status;

pub use client::{options as client_options, Trouble};
pub use settings::{MqttSettings, RawSettings, Topics};
pub use status::{Light, Status, StatusView};
