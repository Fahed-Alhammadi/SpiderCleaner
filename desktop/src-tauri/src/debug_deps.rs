//! The crates that only `system_mode.rs` uses. That file is not part of a debug build, so
//! cargo would call these dependencies unused there. `as _` gives them no name: nothing in a
//! debug build can reach anything in them through this file.

use spidercleaner_fsops as _;

#[cfg(target_os = "linux")]
use spidercleaner_adapter_linux as _;
#[cfg(target_os = "macos")]
use spidercleaner_adapter_macos as _;
#[cfg(target_os = "windows")]
use spidercleaner_adapter_windows as _;
