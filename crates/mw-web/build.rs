//! Rebuild when the station page is rebuilt.
//!
//! `rust-embed` tells cargo only about the files that existed when this crate was last
//! compiled. A tree built before `web/build` held a page (a fresh clone has only
//! `.gitkeep`) would otherwise keep serving the "not built" page after `cargo xtask web`,
//! and `cargo xtask dist` could ship it. A directory here makes cargo watch everything
//! under it, so a page added, replaced or removed rebuilds the crate.

fn main() {
    println!("cargo::rerun-if-changed=../../web/build");
}
