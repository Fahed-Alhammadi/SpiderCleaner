//! Tells the documentation tests whether the calls to Windows are part of this build.
//!
//! The safety gate does not depend on this file. `sys` is behind
//! `#[cfg(all(not(debug_assertions), target_os = "windows"))]`, which the compiler decides alone.
//! But `rustdoc` reads the documentation with debug assertions on, also under
//! `cargo test --release`, so the test "this build cannot name the start of a program" would then run
//! against a release build and fail. This script passes the real answer on as
//! `spidercleaner_real_docs`, and the documentation in `lib.rs` picks the right test with it.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(spidercleaner_real_docs)");
    let release = std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_none();
    let here = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    if release && here {
        println!("cargo::rustc-cfg=spidercleaner_real_docs");
    }
}
