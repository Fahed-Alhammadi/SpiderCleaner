//! Tells the documentation tests which kind of build they belong to.
//!
//! The safety gate does not depend on this file. The module of the real adapters is behind
//! `#[cfg(not(debug_assertions))]`, which the compiler decides alone. But `rustdoc` reads the
//! documentation with debug assertions on, also under `cargo test --release`, so the test
//! "a debug build cannot name the real adapters" would then run against a release build and
//! fail. This script passes the real answer on as `spidercleaner_release_docs`, and the
//! documentation in `lib.rs` picks the right test with it.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(spidercleaner_release_docs)");
    if std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_none() {
        println!("cargo::rustc-cfg=spidercleaner_release_docs");
    }
}
