//! File operations inside one opened root.
//!
//! Nothing here takes an absolute path for an operation. Everything works on a
//! [`RelPath`](spidercleaner_core::RelPath) below an opened [`FsRoot`], one name at a time, by
//! directory handle. A path cannot leave the root because there is no way to write one, not
//! because a text prefix was compared.
//!
//! - **No link is followed.** Each name on the way is checked, opened without following, and
//!   checked again by identity. A link on the way is an error.
//! - **Nothing is replaced.** Files are created exclusively. The only move is one rename on the
//!   same volume that fails when the destination exists. There is no copy.
//! - **Nothing is deleted**, except below a [`PrivateDir`]: a folder of our own that holds its
//!   marker file. Only [`PrivateDir::remove_tree`] deletes a folder with what is in it. It is
//!   for a purge. Everything else uses [`PrivateDir::remove_file`] and
//!   [`PrivateDir::remove_empty_dir`], which cannot take anything along.
//! - **Every change needs a permit** from the safety gate, and the permit must fit the root: a
//!   sandbox root takes only a sandbox permit.
//!
//! A root is opened as a test sandbox with [`FsRoot::open_sandbox`], which needs the marker file
//! [`SANDBOX_MARKER`]. A real root is opened with `FsRoot::open_real`, which is compiled only
//! into release builds and takes only a `RealRoots` permit.
//!
//! ```compile_fail
//! // A root cannot delete. Only a `PrivateDir` can.
//! fn no_delete(root: &spidercleaner_fsops::FsRoot, permit: &spidercleaner_core::MutationPermit) {
//!     let _ = root.remove_tree(permit, &spidercleaner_core::RelPath::root());
//! }
//! ```
//!
//! The next test is the build rule for real roots. In a debug build it must fail to compile.
//! In a release build the same lines must compile. (`build.rs` says which of the two this is:
//! `rustdoc` itself always reads this text with debug assertions on.)
#![cfg_attr(not(spidercleaner_release_docs), doc = "```compile_fail")]
#![cfg_attr(spidercleaner_release_docs, doc = "```")]
//! // A debug build has no way to open a real root.
//! fn real(permit: &spidercleaner_core::MutationPermit) {
//!     let _ = spidercleaner_fsops::FsRoot::open_real(std::path::Path::new("/"), permit);
//! }
//! ```
//!
//! **Windows:** the same operations over the same kind of handles (`windows.rs`). The move
//! and the purge go through `spidercleaner-winsys`, by handle. Only `FsRoot::owner_uid` is
//! `Unsupported` there.

use spidercleaner_core::{FileIdentity, ObjectKind, PermitScope, TreeSummary};

mod tree;

#[cfg(unix)]
mod unix;
#[cfg(all(unix, feature = "test-hooks"))]
pub use unix::hooks as test_hooks;
#[cfg(unix)]
pub use unix::{FsRoot, PrivateDir};

#[cfg(windows)]
mod windows;
#[cfg(all(windows, feature = "test-hooks"))]
pub use windows::hooks as test_hooks;
#[cfg(windows)]
pub use windows::{FsRoot, PrivateDir};

#[cfg(not(any(unix, windows)))]
mod unsupported;
#[cfg(not(any(unix, windows)))]
pub use unsupported::{FsRoot, PrivateDir};

/// What a root was opened as. It decides which permit it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RootMode {
    /// A made-up system in a test folder that holds [`SANDBOX_MARKER`].
    Sandbox,
    /// Real folders of the system. Only `FsRoot::open_real` makes such a root, in a release
    /// build.
    Real,
}

/// The file that marks a folder as a test sandbox. Its first line is [`SANDBOX_MARKER_LINE`].
pub const SANDBOX_MARKER: &str = ".spidercleaner-sandbox";
pub const SANDBOX_MARKER_LINE: &str = "spidercleaner-sandbox v1";

/// The most entries [`FsRoot::list_dir`] returns. A longer folder gives `TooLarge`.
pub const MAX_LIST_ENTRIES: usize = 100_000;
/// The deepest nesting any walk goes, whatever the caller's limit says.
pub const HARD_MAX_DEPTH: u32 = 100;

/// What an object is, read without following a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ObjectStat {
    pub identity: FileIdentity,
    pub kind: ObjectKind,
    /// Bytes, for a file. Zero for anything else.
    pub size: u64,
    /// Last change in nanoseconds since 1970, for a file. Zero for anything else.
    pub mtime_ns: i64,
    /// Number of hard links.
    pub nlink: u64,
}

/// How much of a folder a walk may read before it gives up with `TooLarge`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeLimits {
    /// Entries below the top folder, counted over all levels.
    pub max_entries: u64,
    /// Levels below the top folder. What lies directly in it is level 1. Never more than
    /// [`HARD_MAX_DEPTH`].
    pub max_depth: u32,
}

impl Default for TreeLimits {
    fn default() -> Self {
        Self {
            max_entries: 200_000,
            max_depth: 64,
        }
    }
}

/// A folder's content in short, and what in it needs a second look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeSnapshot {
    pub summary: TreeSummary,
    /// Regular files with more than one hard link.
    pub hard_linked_files: u64,
    /// Entries that are neither file, folder nor link: sockets, pipes, devices.
    pub other_kinds: u64,
}

/// How large a file or a folder is, for display only. Read by [`FsRoot::measure_tree`].
///
/// It is no record of what is there: it has no digest and no identity, so no plan and no move
/// can be made from it. A plan uses [`TreeSnapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TreeMeasure {
    /// The lengths of the regular files that were counted, added up. A link adds nothing.
    pub bytes: u64,
    /// The files, folders, links and other objects that were counted. For a folder: what lies
    /// below it, over all levels, without the folder itself, as in a `TreeSnapshot`. For a
    /// single file: 1.
    pub entries: u64,
    /// False when something was left out: a limit was reached, a folder could not be opened or
    /// went away, a name could not be read, or something lies on another volume. The numbers
    /// are then a lower bound.
    pub complete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FsError {
    /// Also returned when a private folder does not hold its marker file.
    #[error("the folder does not hold its marker file")]
    NotASandbox,
    #[error("this permit does not fit this root")]
    PermitMismatch,
    #[error("not found")]
    NotFound,
    #[error("the destination already exists")]
    AlreadyExists,
    #[error("a link is in the path")]
    SymlinkInPath,
    #[error("not a folder")]
    NotADirectory,
    #[error("the object lies on another volume")]
    CrossVolume,
    #[error("the object is not the one that was checked")]
    IdentityChanged,
    #[error("larger than the limit")]
    TooLarge,
    /// A folder that should be removed empty holds something.
    #[error("the folder is not empty")]
    NotEmpty,
    #[error("permission denied")]
    PermissionDenied,
    /// Windows only: a program is running from a file of the folder, or another program holds
    /// one of its files open, or that could not be found out. Nothing was changed.
    #[error("a program in the folder is running, or one of its files is in use")]
    InUse,
    /// Windows only: a name in the folder that Windows reads differently from how it is
    /// written (a dot or a space at the end, a device name). The folder is there and cannot
    /// be read safely. Never the same as "not found".
    #[error("a name in the folder is not supported")]
    UnsupportedName,
    /// Windows only: the folder that should become a root does not lie on a local drive
    /// (`X:\...`). A network path cannot be worked on by handle.
    #[error("the folder is not on a local drive")]
    NotLocal,
    #[error("not supported on this system or file system")]
    Unsupported,
    #[error("{op} failed: {kind}")]
    Io {
        op: &'static str,
        kind: std::io::ErrorKind,
    },
}

/// A sandbox root takes only a sandbox permit, a real root only a real-roots permit.
// On a system without file operations no root can be opened, so nothing there asks.
#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
pub(crate) fn check_scope(mode: RootMode, scope: PermitScope) -> Result<(), FsError> {
    match (mode, scope) {
        (RootMode::Sandbox, PermitScope::Sandbox) | (RootMode::Real, PermitScope::RealRoots) => {
            Ok(())
        }
        (RootMode::Sandbox, PermitScope::RealRoots) | (RootMode::Real, PermitScope::Sandbox) => {
            Err(FsError::PermitMismatch)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_permit_fits_only_its_own_kind_of_root() {
        assert_eq!(check_scope(RootMode::Sandbox, PermitScope::Sandbox), Ok(()));
        assert_eq!(check_scope(RootMode::Real, PermitScope::RealRoots), Ok(()));
        assert_eq!(
            check_scope(RootMode::Real, PermitScope::Sandbox),
            Err(FsError::PermitMismatch)
        );
        assert_eq!(
            check_scope(RootMode::Sandbox, PermitScope::RealRoots),
            Err(FsError::PermitMismatch)
        );
    }

    #[test]
    fn the_default_limits() {
        let limits = TreeLimits::default();
        assert_eq!(limits.max_entries, 200_000);
        assert_eq!(limits.max_depth, 64);
        assert!(limits.max_depth <= HARD_MAX_DEPTH);
    }
}
