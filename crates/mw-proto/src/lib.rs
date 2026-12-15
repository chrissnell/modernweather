//! The **wire** types, and exactly two conversions.
//!
//! `prost` + `pbjson` over `generated/proto/reading.proto`, plus one
//! `TryFrom<&wire> for Reading` and one `From<&Reading> for wire`. One schema for
//! REST-JSON and gRPC-protobuf replaces the 591 hand-written mapping lines the Go version
//! carries across two conversion files (DESIGN.md D-32).
//!
//! This is the one exception to "generated output is committed": the build script runs
//! `protox` + `prost-build` into `OUT_DIR` rather than into `generated/`, because
//! `generated/proto/reading.proto` is itself drift-gated, so the prost output is a pure
//! function of a gated input and a second drift check would carry no new information
//! (docs/service-architecture.md §1.6). `protox` is a pure-Rust parser, so no `protoc`
//! binary is needed on any of the four cross targets or on a Pi.
//!
//! `protox` and `prost-build` are this crate's `[build-dependencies]`, pinned in
//! `[workspace.dependencies]`. `pbjson-build` is **not yet**: the protobuf JSON mapping has
//! no consumer until a REST surface needs it (implementation-plan.md M4-2's legacy
//! adapter, M6-4's `POST /v1/ingest`), and the item that writes those is the item that
//! knows which packages it wants `Serialize` on. What this crate carries today is the
//! binary encoding, because that is what the spool record's payload is (W7 D-11).
//!
//! # What is here
//!
//! - [`wire`] — the generated messages: `modernweather.v1.Reading` from the registry, and
//!   `collector.v1.Envelope` from `proto/collector.proto`.
//! - [`Reading`](mw_types::Reading) conversions — `reading.rs`, one list driving the
//!   encoder, the decoder and a test that fails when a registry metric is unmapped.
//! - [`Envelope`](mw_types::Envelope) conversions — `envelope.rs`, which is where a
//!   decoded provenance is re-sealed and a forged path is refused.

mod envelope;
mod reading;
pub mod wire;

pub use envelope::{EnvelopeError, MAX_STATION_KEY};
pub use reading::WireError;

#[cfg(test)]
mod tests {
    use crate::wire::modernweather::data::v2 as pb;
    use prost::Message as _;

    #[test]
    fn values_start_empty() {
        assert!(pb::Values::default().out_temp.is_none());
    }

    #[test]
    fn a_reading_round_trips() {
        let reading = pb::Reading {
            station: 7,
            time: Some(prost_types::Timestamp {
                seconds: 1_765_731_900,
                nanos: 0,
            }),
            units: [("out_temp".to_owned(), pb::Unit::DegC as i32)].into(),
            values: Some(pb::Values {
                out_temp: Some(21.5),
                tz: Some("America/Denver".into()),
                ..pb::Values::default()
            }),
        };
        let decoded = pb::Reading::decode(reading.encode_to_vec().as_slice()).expect("decodes");
        assert_eq!(decoded, reading);
    }

    #[test]
    fn dew_point_is_field_232() {
        let bytes = pb::Values {
            dew_point: Some(1.0),
            ..pb::Values::default()
        }
        .encode_to_vec();
        // Field 232, wire type 5 (fixed 32-bit), as a varint: (232 << 3) | 5 = 1861.
        assert_eq!(&bytes[..2], &[0xC5, 0x0E]);
        assert_eq!(bytes.len(), 6);
    }
}
