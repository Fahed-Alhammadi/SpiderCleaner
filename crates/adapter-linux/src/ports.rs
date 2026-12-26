//! What the Linux logic needs from the system: two opened roots, a way to run the system's
//! tools, and where those tools are.
//!
//! Everything the adapter learns about packages comes from the output of `dpkg-query`,
//! `apt-get -s`, `flatpak` and `snap`, read through the
//! [`CommandRunner`](spidercleaner_platform::CommandRunner). A test scripts those outputs. The
//! real runner is `spidercleaner_platform::system::RealCommandRunner`, made in `real`.

use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::CommandRunner;
use std::path::PathBuf;
use std::sync::Arc;

/// The absolute paths of the tools. Fixed: nothing is ever looked up in `PATH`, so a program
/// with the same name in a folder the user can write is never started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolPaths {
    pub dpkg_query: PathBuf,
    /// Asked only what a removal would take along (`-s`). It never runs with more rights.
    pub apt_get: PathBuf,
    /// Removes exactly one package. The only program ever started through `pkexec`.
    pub dpkg: PathBuf,
    pub flatpak: PathBuf,
    pub snap: PathBuf,
    /// The system's own password prompt (polkit). The only way this adapter ever gets more
    /// rights, and only for `dpkg`.
    pub pkexec: PathBuf,
}

impl ToolPaths {
    /// All of them, in a fixed order.
    pub fn all(&self) -> [&PathBuf; 6] {
        [
            &self.dpkg_query,
            &self.apt_get,
            &self.dpkg,
            &self.flatpak,
            &self.snap,
            &self.pkexec,
        ]
    }

    /// Where Debian and Ubuntu install them.
    pub fn standard() -> Self {
        Self {
            dpkg_query: PathBuf::from("/usr/bin/dpkg-query"),
            apt_get: PathBuf::from("/usr/bin/apt-get"),
            dpkg: PathBuf::from("/usr/bin/dpkg"),
            flatpak: PathBuf::from("/usr/bin/flatpak"),
            snap: PathBuf::from("/usr/bin/snap"),
            pkexec: PathBuf::from("/usr/bin/pkexec"),
        }
    }
}

/// Reads the picture files of applications. The one way the logic ever looks at an icon.
///
/// `read` answers with the whole content of the file at the absolute `path`, or `None`: when
/// nothing is there, when it is not a plain file (after links were followed: icon themes are
/// full of links), when it cannot be read, and when it holds more than `max` bytes. It reads
/// only. It never blocks on a pipe or a device, and it never tells why a file was not read: a
/// missing icon is not an error.
///
/// A test gives a map of made-up paths. The binding to the real system is
/// `real::RealIconFiles`, which exists only in a release build for Linux. In a debug build,
/// and on every other system, this must fail to compile:
#[cfg_attr(not(spidercleaner_real_docs), doc = "```compile_fail")]
#[cfg_attr(spidercleaner_real_docs, doc = "```")]
/// // A debug build cannot name the reader of real icon files.
/// #[allow(unused_imports)]
/// use spidercleaner_adapter_linux::real::RealIconFiles;
/// ```
///
/// This one compiles in every build: the failure above comes from the missing binding and not
/// from a mistake in the test.
///
/// ```
/// #[allow(unused_imports)]
/// use spidercleaner_adapter_linux::ports::IconFiles;
/// ```
pub trait IconFiles: Send + Sync {
    fn read(&self, path: &str, max: usize) -> Option<Vec<u8>>;
}

/// Everything one adapter works with. Both roots have the same mode: sandbox roots with a
/// scripted runner (a test), or real roots with the real runner (a release build).
#[derive(Clone)]
pub struct LinuxPorts {
    /// The user's home folder. The root the engine works in.
    pub home: Arc<FsRoot>,
    /// `/usr/share/applications`, for the names in the `.desktop` files. `None`: it could not
    /// be opened, and the inventory is incomplete.
    pub desktop_files: Option<Arc<FsRoot>>,
    pub runner: Arc<dyn CommandRunner>,
    pub tools: ToolPaths,
    /// What `flatpak` and `snap` get besides their locale (`LC_ALL=C` for snap, `C.UTF-8` for
    /// flatpak, which would print other letters as question marks), so that they find the user's own
    /// installation: `HOME` and the like, read once by `real`. `dpkg-query`, `apt-get`, `dpkg`
    /// and `pkexec` never get it.
    pub user_env: Vec<(String, String)>,
    /// Reads icon files. `None`: no application gets a picture.
    pub icons: Option<Arc<dyn IconFiles>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_named_by_an_absolute_path_below_usr_bin() {
        let tools = ToolPaths::standard();
        for path in tools.all() {
            assert!(path.starts_with("/usr/bin/"), "{path:?}");
        }
    }
}
