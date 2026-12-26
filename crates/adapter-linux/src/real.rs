//! The binding to real Linux. **Compiled only into a release build for Linux.**
//!
//! What is here: opening `/usr/share/applications` with `FsRoot::open_real`, making the
//! `RealCommandRunner`, naming the fixed tool paths and reading the few variables `flatpak` and
//! `snap` need to find the user, and reading one icon file ([`RealIconFiles`]). No decision is
//! made here: every rule is in `adapter`.
//!
//! Its tests (`tests/real_linux.rs`) exist only in a release test build, install and remove
//! only dummy packages they build themselves, and run in throwaway containers on the test
//! machine. They never run on a developer's own computer.

use crate::adapter::LinuxAdapter;
use crate::ports::{IconFiles, LinuxPorts, ToolPaths};
use spidercleaner_core::{Clock, MutationPermit, PermitScope, RelPath};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::system::RealCommandRunner;
use spidercleaner_platform::{PlatformAdapter, PlatformError};
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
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

/// `O_NONBLOCK | O_NOCTTY` as Linux numbers them on x86-64 and 64-bit ARM (the kernel's
/// generic values, octal 4000 and 400). With them an open never waits for the other end of a
/// pipe and never takes a terminal. Written out here because the standard library does not
/// name them and this crate has no other use for a system library. Other processors number
/// them differently: there the open is plain, and the look before it is the only guard.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
const NEVER_WAIT: i32 = 0o4000 | 0o400;

/// Reads the icon files of the real system. A reader only: it has nothing that could write,
/// so it needs no permit.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealIconFiles;

impl IconFiles for RealIconFiles {
    /// Links are followed by the system, as icon themes need it: a loop or a link to nothing
    /// is "not there". Only a plain file is read, and never more than `max + 1` bytes of it,
    /// whatever its size says.
    fn read(&self, path: &str, max: usize) -> Option<Vec<u8>> {
        let path = Path::new(path);
        if !path.is_absolute() {
            return None;
        }
        let limit = u64::try_from(max).ok()?;
        // First by path, so that a pipe or a device is never opened at all. What is there can
        // change before the open: that is why the open does not wait (on the processors named
        // above; elsewhere this small gap stays) and why the opened file is asked again.
        if !std::fs::metadata(path).ok()?.is_file() {
            return None;
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        options.custom_flags(NEVER_WAIT);
        let file = options.open(path).ok()?;
        // The opened file itself, not the path: nothing can be swapped in after this.
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() > limit {
            return None;
        }
        // A file can say it is empty and still give bytes without end (`/proc`): count them.
        let mut bytes = Vec::new();
        file.take(limit.checked_add(1)?)
            .read_to_end(&mut bytes)
            .ok()?;
        (bytes.len() <= max).then_some(bytes)
    }
}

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
        icons: Some(Arc::new(RealIconFiles)),
    };
    Ok(Arc::new(LinuxAdapter::new(ports, RelPath::root(), clock)?))
}
