//! `modernweather db`: set up the weather database, and check it
//! (docs/database-provisioning.md §4).
//!
//! These run instead of the daemon and before any subscriber exists, so what they say goes
//! to the console through `mw_obs::console_banner`, as W5 §3.6's recovery commands do.

mod store;
