//! The binding to real Linux. **Compiled only into a release build for Linux.**
//!
//! What is here: opening `/usr/share/applications` with `FsRoot::open_real`, making the
//! `RealCommandRunner`, naming the fixed tool paths and reading the few variables `flatpak` and
//! `snap` need to find the user. No decision is made here: every rule is in `adapter`.
//!
//! Its tests (`tests/real_linux.rs`) exist only in a release test build, install and remove
//! only dummy packages they build themselves, and run in throwaway containers on the test
//! machine. They never run on a developer's own computer.

use crate::adapter::LinuxAdapter;
use crate::ports::{LinuxPorts, ToolPaths};
use spidercleaner_core::{Clock, MutationPermit, PermitScope, RelPath};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::system::RealCommandRunner;
use spidercleaner_platform::{PlatformAdapter, PlatformError};
use std::path::Path;
use std::sync::Arc;

/// Where the desktop files of packages are.
const DESKTOP_FILES: &str = "/usr/share/applications";

/// The variables of this process that `flatpak` and `snap` are given, when they are set: where
/// the user's home and data folders are, and how to reach the user's session. Nothing else of
/// the environment reaches any tool, and `pkexec` gets none of these.
const USER_VARIABLES: &[&str] = &[
    "HOME",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// Opens the adapter for this machine. `home` is the user's home folder, opened as a real root.
/// `PermitMismatch` unless the permit is a `RealRoots` permit and `home` is a real root.
pub fn open(
    home: Arc<FsRoot>,
    permit: &MutationPermit,
    clock: Arc<dyn Clock>,
) -> Result<Arc<dyn PlatformAdapter>, PlatformError> {
    if permit.scope() != PermitScope::RealRoots
        || home.mode() != spidercleaner_fsops::RootMode::Real
    {
        return Err(PlatformError::PermitMismatch);
    }
    let ports = LinuxPorts {
        home,
        // A folder that is not there or cannot be opened is `None`. The logic then says the
        // list is incomplete as soon as dpkg names a desktop file it could not look at.
        desktop_files: FsRoot::open_real(Path::new(DESKTOP_FILES), permit)
            .ok()
            .map(Arc::new),
        runner: Arc::new(RealCommandRunner::new(permit)?),
        tools: ToolPaths::standard(),
        user_env: USER_VARIABLES
            .iter()
            .filter_map(|name| Some(((*name).to_owned(), std::env::var(name).ok()?)))
            .filter(|(_, value)| !value.is_empty())
            .collect(),
    };
    Ok(Arc::new(LinuxAdapter::new(ports, RelPath::root(), clock)?))
}
