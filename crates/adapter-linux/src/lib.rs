//! SpiderCleaner's adapter for Linux.
//!
//! **Status: written.** The logic lists Debian packages that have a desktop file, Flatpak
//! applications and snaps. It asks `apt-get` what the removal of a package would take along,
//! removes that one package with `dpkg` through the system's password prompt, and removes a
//! Flatpak of the user's own installation with `flatpak`. Snaps and Flatpaks for all users
//! are listed only. The design is in `docs/architecture.md`, section 13, and what was tested
//! how is in this crate's `README.md`.
//!
//! - [`ports`]: what the logic needs from Linux: opened roots, a command runner and the fixed
//!   paths of the system's tools ([`LinuxPorts`]).
//! - [`adapter`]: [`LinuxAdapter`], the logic. Plain code over the ports. It builds on every
//!   system and is tested in debug builds with a scripted runner and sandbox folders.
//! - `parse`: reads what the tools print. Pure functions over text.
//! - [`deny`]: what is never offered, as data.
//! - [`icons`]: where the picture of an application can be. Pure functions over text.
//! - `real`: the binding to the real system. Compiled only into a release build for Linux.
//!
//! The test below is that rule. In a debug build, and on every other system, it must fail to
//! compile. In a release build for Linux the same lines must compile.
#![cfg_attr(not(spidercleaner_real_docs), doc = "```compile_fail")]
#![cfg_attr(spidercleaner_real_docs, doc = "```")]
//! // A debug build cannot name the binding to the real system.
//! #[allow(unused_imports)]
//! use spidercleaner_adapter_linux::real;
//! ```
//!
//! This one compiles in every build. It shows that the failure above comes from the missing
//! module and not from a mistake in the test itself.
//!
//! ```
//! #[allow(unused_imports)]
//! use spidercleaner_adapter_linux::adapter;
//! ```

pub mod adapter;
pub mod deny;
pub mod icons;
mod parse;
pub mod ports;

/// The binding to real Linux. Release builds for Linux only.
#[cfg(all(not(debug_assertions), target_os = "linux"))]
pub mod real;

pub use adapter::LinuxAdapter;
pub use ports::{IconFiles, LinuxPorts, ToolPaths};
