//! SpiderCleaner's adapter for Windows.
//!
//! The design is in `docs/architecture.md`, section 13.
//!
//! - [`ports`]: what the logic needs from Windows, as a trait ([`WinSystem`]): the uninstall
//!   entries of the registry, the MSIX packages, a look at a folder, for whom Windows Installer
//!   has an MSI product, and the start of an uninstaller.
//! - [`command`]: from an uninstall string to one program and its arguments, or to a refusal.
//! - [`adapter`]: [`WindowsAdapter`], the logic. Plain code over the trait. It builds on every
//!   system and is tested in debug builds with a made-up `WinSystem`.
//! - [`deny`]: what is never offered, as data.
//! - `real`: the binding to the real system. Compiled only into a release build for Windows.
//! - `look`: what a folder is on the disk, for a comparison. Reads only. In a release build
//!   for Windows and in the tests on Windows.
//!
//! What it does not do: MSIX packages are not listed yet (the binding answers "not present"),
//! and nothing is ever uninstalled silently. The uninstaller's own windows run.
//!
//! The test below is that rule. In a debug build, and on every other system, it must fail to
//! compile. In a release build for Windows the same lines must compile.
#![cfg_attr(not(spidercleaner_real_docs), doc = "```compile_fail")]
#![cfg_attr(spidercleaner_real_docs, doc = "```")]
//! // A debug build cannot name the binding to the real system.
//! #[allow(unused_imports)]
//! use spidercleaner_adapter_windows::real;
//! ```
//!
//! This one compiles in every build. It shows that the failure above comes from the missing
//! module and not from a mistake in the test itself.
//!
//! ```
//! #[allow(unused_imports)]
//! use spidercleaner_adapter_windows::adapter;
//! ```

pub mod adapter;
pub mod command;
pub mod deny;
pub mod ports;

/// What a folder is on the disk, for a comparison. In a release build for Windows and in the
/// tests on Windows only.
#[cfg(all(target_os = "windows", any(test, not(debug_assertions))))]
mod look;

/// The binding to real Windows. Release builds for Windows only.
#[cfg(all(not(debug_assertions), target_os = "windows"))]
pub mod real;

// Two dependencies of every build for Windows that only `real` uses (and `look`, in a test),
// and `real` is not in a debug build. These lines say so to the compiler.
#[cfg(all(target_os = "windows", debug_assertions, not(test)))]
use spidercleaner_winsys as _;
#[cfg(all(target_os = "windows", debug_assertions))]
use windows_registry as _;

pub use adapter::WindowsAdapter;
pub use ports::{
    DirState, EntryKey, Hive, Launch, LaunchError, MsiInstance, MsixPackage, PathLook, RawEntry,
    RunState, RunningUninstall, WaitLimits, WinSystem,
};
