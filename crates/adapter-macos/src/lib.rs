//! SpiderCleaner's adapter for macOS.
//!
//! It lists the application bundles in `/Applications` and `~/Applications` (and one level of
//! folders below each), says for each one whether it can be uninstalled from here and why not,
//! and uninstalls the way macOS does: the bundle is moved to the user's Trash by the system's
//! own interface. Nothing is deleted, and nothing else is tried when the move fails. The design
//! is in `docs/architecture.md`, section 13.
//!
//! - [`ports`]: what the logic needs from macOS, as a trait ([`MacSystem`]) and a set of opened
//!   roots ([`MacRoots`]).
//! - [`adapter`]: [`MacAdapter`], the logic. Plain code over the trait and the roots. It builds
//!   on every system and is tested in debug builds with a made-up `MacSystem` and sandbox
//!   folders.
//! - [`info`]: reads a bundle's `Info.plist`.
//! - [`icon`]: picks one size out of the icon the system hands out and turns it into pixels.
//! - [`queries`]: the plain parts of the questions to the system: how `pkgutil` is asked and
//!   read, how Homebrew's casks are found, what an error of the Trash means.
//! - [`deny`]: what is never offered, as data.
//! - `real`: the binding to the real system. Compiled only into a release build for macOS.
//!
//! **What was run and what was not.** The logic is tested on every system. The tests of the
//! binding run only on GitHub-hosted macOS runners, since 2026-12-25, with dummy applications
//! (`tests/real_macos.rs`, the steps "Real macOS: ..." of the macOS test job of
//! `.github/workflows/ci.yml`, which were the job `real-macos` until 2026-12-26), never on a Mac
//! in daily use. Inside the released app the binding ran on one such Mac: the author's test by
//! hand of version 0.1.0 (`docs/architecture.md`, 13.25).
//!
//! The test below is that rule. In a debug build, and on every other system, it must fail to
//! compile. In a release build for macOS the same lines must compile.
#![cfg_attr(not(spidercleaner_real_docs), doc = "```compile_fail")]
#![cfg_attr(spidercleaner_real_docs, doc = "```")]
//! // A debug build cannot name the binding to the real system.
//! #[allow(unused_imports)]
//! use spidercleaner_adapter_macos::real;
//! ```
//!
//! This one compiles in every build. It shows that the failure above comes from the missing
//! module and not from a mistake in the test itself.
//!
//! ```
//! #[allow(unused_imports)]
//! use spidercleaner_adapter_macos::adapter;
//! ```

// `real` is the only user of these crates, and a debug build has no `real`. Naming them here
// tells the build that they are not forgotten.
#[cfg(all(target_os = "macos", debug_assertions))]
use {objc2 as _, objc2_app_kit as _, objc2_foundation as _, rustix as _};

pub mod adapter;
pub mod deny;
pub mod icon;
pub mod info;
pub mod ports;
pub mod queries;
mod scan;

/// The binding to real macOS. Release builds for macOS only.
#[cfg(all(not(debug_assertions), target_os = "macos"))]
pub mod real;

pub use adapter::MacAdapter;
pub use ports::{AppFolder, BundlePlace, MacRoots, MacSystem, RunningApp, TrashError};
