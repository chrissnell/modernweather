//! The v2 read API: any station's readings, forecast, alerts and almanac, in the units the
//! client or the website chooses, under registry names, with `null` for no value and
//! RFC 3339 times.
//!
//! One query layer, served as JSON at `/data/v2` and as the gRPC `WeatherData` service
//! ([`grpc`]). Each endpoint's module has a function that answers with a typed body
//! (`station::describe`, `reading::reading`, `forecast::forecast`, `history::plan` and
//! `history::read`, …) and a thin JSON handler over it; the gRPC methods convert the same
//! bodies.

pub mod alerts;
pub mod almanac;
pub mod catalogue;
pub mod component;
pub mod config;
pub mod error;
pub mod forecast;
pub mod grpc;
pub mod history;
pub mod history_cache;
pub mod live;
pub mod openapi;
pub mod params;
pub mod reading;
pub mod reply;
pub mod site;
pub mod station;
pub mod stream;
#[cfg(test)]
mod testing;

pub use component::{
    manifest, register, route_table, routes, Ask, DataPlanError, Handlers, RouteState, Source, ID,
};
pub use config::{units_from, DataConfig, Directory, Listener, StationView, WebsiteView};
pub use error::ApiError;
