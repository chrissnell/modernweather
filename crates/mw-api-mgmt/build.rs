//! Rebuild when the management console is rebuilt.
//!
//! `rust-embed` tells cargo only about the files that existed when this crate was last
//! compiled, so a console built after the crate would never reach the binary. A directory
//! here makes cargo watch everything under it.

fn main() {
    println!("cargo::rerun-if-changed=../../ui/build");
}
