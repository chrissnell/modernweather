//! The public website: the station page, the portal, embedded assets and `/config.json`.
//!
//! The station page is a Svelte app built in `web/` and embedded from `web/build/`
//! ([`station`]); it reads the data API (`modernweather.data.v2`) like the iOS app does.
//! Only its `<head>` differs per website, rendered from `templates/station-head.html`.
//!
//! Templates are compile-time checked, so a missing field is a build error rather than a
//! request-time one (A-W3-1). No template under `templates/` may use the `safe` filter or
//! `escape("none")` -- `cargo xtask gate layout` fails the build on either (**D-81**). The
//! same gate pins `askama.toml`'s escaper to [`GoHtmlEscaper`], because reassigning the
//! `html` escaper would turn escaping off globally with no filter appearing anywhere.
//!
//! Forbidden to depend on `mw-store`, `mw-proto` or `mw-api-legacy`.
//!
//! # What this crate serves
//!
//! | Path | Scope | Answer |
//! |---|---|---|
//! | `/` | per website | the station page (`no-cache`), or the portal page for a portal website |
//! | `/portal` | per portal website | the portal page; a non-portal website does not declare it, so it 404s |
//! | `/config.json` | per website | **additive** (**D-79**): nine values describing the website |
//! | `/privacy`, `/support` | every host | the two static pages, which bypass the website check (§6.3) |
//! | `/web/*` | every host, catch-all | the station page's hashed files, immutable |
//! | everything else | every host, **catch-all** | the embedded asset tree, or `404 page not found\n` |
//!
//! The mime table for the asset tree is a hard-coded `const` (**D-76**), asserted against a
//! capture of Go's own file server; [`assets`] has why a mime crate gets it "right".

pub mod assets;
pub mod component;
pub mod config;
pub mod escape;
pub mod gojs;
pub mod page;
pub mod station;

pub use component::{
    register, site_table, static_table, tables, SiteState, WebConfig, WebPlanError, SITE_PREFIX,
    STATIC_ID,
};
pub use config::{config_json, SiteView};
pub use escape::GoHtmlEscaper;
pub use page::{weather_station, RenderError};
