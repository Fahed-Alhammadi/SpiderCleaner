//! The door between the engine and an operating system.
//!
//! [`PlatformAdapter`] is what the engine asks: which applications are installed, may this one
//! be uninstalled, and run the system's own uninstaller for it. An adapter never decides who
//! owns a leftover. It only reports.
//!
//! Two kinds of adapter are planned:
//!
//! - [`fixture`]: a made-up system that lives in a test folder. It exists in every build and
//!   refuses any root that is not a test sandbox.
//! - The adapters for real macOS, Linux and Windows. Each has its own crate
//!   (`spidercleaner-adapter-macos`, `-linux`, `-windows`). Its logic is plain code over the
//!   traits of [`ports`] and over opened roots, so it is tested in debug builds against scripts
//!   and sandbox folders. Its binding to the real system is the crate's `real` module, and the
//!   binding all three share is `system` in this crate. Both are compiled only into release
//!   builds (`#[cfg(not(debug_assertions))]`), so a development build has no way to name one.
//!
//! The test below is that rule. In a debug build it must fail to compile. In a release build
//! the same lines must compile. (`build.rs` says which of the two this is. `rustdoc` itself
//! always reads this text with debug assertions on.)
#![cfg_attr(not(spidercleaner_release_docs), doc = "```compile_fail")]
#![cfg_attr(spidercleaner_release_docs, doc = "```")]
//! // A debug build cannot name the module of the real adapters.
//! #[allow(unused_imports)]
//! use spidercleaner_platform::system;
//! ```
//!
//! This one compiles in every build. It shows that the failure above comes from the missing
//! module and not from a mistake in the test itself.
//!
//! ```
//! #[allow(unused_imports)]
//! use spidercleaner_platform::fixture;
//! ```

use spidercleaner_core::{
    AppKey, AppRecord, BlockReason, CancelToken, Inventory, MutationPermit, NativeOutcome,
    Platform, Preflight, RelPath,
};
use spidercleaner_fsops::{FsError, FsRoot};
use std::sync::Arc;

pub mod deny;
pub mod fixture;
pub mod icon;
pub mod offer;
pub mod ports;

/// Stand-ins for the tests of the adapter crates: a scripted runner and a clock.
#[cfg(any(test, feature = "test-support"))]
pub mod scripted;

/// The binding to the real system that every adapter shares. Compiled only into release builds.
#[cfg(not(debug_assertions))]
pub mod system;

pub use icon::{AppIcon, ICON_MAX_BYTES, IconFormat};
pub use offer::{
    AccessGap, AppDetail, Elevation, ReadOnlyReason, RecordedDir, RecordedTraces, UninstallMethod,
    UninstallOptions, UninstallPreview,
};
pub use ports::{CommandEnd, CommandError, CommandOutput, CommandRunner, CommandSpec, QueryError};

pub use fixture::{
    AppSpec, Behaviour, Fixture, FixtureAdapter, FixtureApp, FixtureBuilder, HomeEntry,
};

/// What an adapter talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdapterKind {
    /// The made-up system in a test folder.
    Fixture,
    /// A real operating system.
    System,
}

/// The kinds of adapter this build contains. A debug build has only the fixture adapter.
pub fn adapter_kinds() -> &'static [AdapterKind] {
    #[cfg(debug_assertions)]
    {
        &[AdapterKind::Fixture]
    }
    #[cfg(not(debug_assertions))]
    {
        system::KINDS
    }
}

/// How much room an installed application takes, as far as the system says or the adapter
/// could count. For display only: nothing is decided from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AppSize {
    /// Bytes. A lower bound when `complete` is false.
    pub bytes: u64,
    /// False when a part could not be counted: the window then says "more than".
    pub complete: bool,
}

/// What the engine asks of a system.
pub trait PlatformAdapter: Send + Sync {
    fn kind(&self) -> AdapterKind;

    /// The system this adapter plays or talks to.
    fn platform(&self) -> Platform;

    /// The tree that holds the user's folders.
    fn root(&self) -> &Arc<FsRoot>;

    /// The home folder inside that tree. Empty for a real root.
    fn home(&self) -> &RelPath;

    /// Reads the list of installed applications. Every reading has a higher generation.
    fn inventory(&self) -> Result<Inventory, PlatformError>;

    /// Reads the list again and says what stands in the way of uninstalling `app`.
    /// `NotFound` when it is not installed.
    fn preflight(&self, app: &AppKey) -> Result<Preflight, PlatformError>;

    /// Runs the system's own uninstaller and reports what it said. The answer is a claim: only
    /// a new inventory proves a removal.
    ///
    /// `cancel` is read before the uninstaller starts. Whether it is read afterwards depends on
    /// the uninstaller. An application with a blocker is refused with `Blocked`.
    fn native_uninstall(
        &self,
        permit: &MutationPermit,
        app: &AppRecord,
        cancel: &CancelToken,
    ) -> Result<NativeOutcome, PlatformError>;

    /// What the adapter can say about one application beyond its record: why it is read-only,
    /// how it would be uninstalled, where it is. `Unsupported` from an adapter that has nothing
    /// to add (the fixture).
    fn detail(&self, _app: &AppKey) -> Result<AppDetail, PlatformError> {
        Err(PlatformError::Unsupported)
    }

    /// Works out what an uninstall of `app` with `options` will do, and keeps that answer. The
    /// app layer calls this right before it asks the user, and writes the confirmation from the
    /// result.
    ///
    /// An adapter whose uninstall depends on the answer (apt: the exact list of packages)
    /// starts [`native_uninstall`](Self::native_uninstall) only for an application it has a
    /// kept preview for, works the answer out again right before it acts, and refuses with
    /// [`PlatformError::PreviewChanged`] when the two differ. `Unsupported` from an adapter
    /// without previews.
    fn prepare_uninstall(
        &self,
        _app: &AppKey,
        _options: &UninstallOptions,
    ) -> Result<UninstallPreview, PlatformError> {
        Err(PlatformError::Unsupported)
    }

    /// The permissions of the system the adapter found missing while it worked: a place it
    /// could not read, a move the system refused. Empty when it met none. It reports what
    /// happened and never probes ahead of need.
    fn access_gaps(&self) -> Vec<AccessGap> {
        Vec::new()
    }

    /// Whether the system knows an installation with the identifier of `app` that
    /// [`inventory`](Self::inventory) does not list: a second copy of the application in a
    /// folder the list does not read. The engine asks this for an application that is verified
    /// gone, before it lets anything of its leftovers be chosen and again before every move.
    /// `Ok(true)` and every error count as "another owner": the leftovers are then shown and
    /// cannot be chosen. The default is for a system whose list is the whole truth (a package
    /// database, the registry, the fixture).
    fn known_elsewhere(&self, _app: &AppKey) -> Result<bool, PlatformError> {
        Ok(false)
    }

    /// What this adapter wrote down about `app` right before it uninstalled it: the install
    /// folder the application named, and the names it was known by. The engine asks this for
    /// an application that is verified gone: for the leftover scan, again before a cleanup
    /// plan is made, and again before every move, so the answer must be worked out anew each
    /// time (which other entries are installed now). The default is for a system whose
    /// leftovers are found by identifier alone.
    fn recorded_traces(&self, _app: &AppKey) -> Result<RecordedTraces, PlatformError> {
        Ok(RecordedTraces::default())
    }

    /// The picture the system shows for `app`, checked and small enough for the window.
    /// `Ok(None)` when it has none, when it cannot be read or shown, and when the application
    /// is no longer installed: a row without a picture is never an error. A read only: it
    /// changes nothing and runs nothing of the application, so it takes no permit. The default
    /// is for an adapter without pictures.
    fn icon(&self, _app: &AppKey) -> Result<Option<AppIcon>, PlatformError> {
        Ok(None)
    }

    /// How large `app` is. `Ok(None)` when that is not known, when the system gives a number
    /// that cannot be right, and when the application is no longer installed: a row without a
    /// size is never an error, and "not known" is never shown as zero. A read only: it changes
    /// nothing and runs nothing of the application, so it takes no permit. The default is for
    /// an adapter without sizes.
    fn size(&self, _app: &AppKey) -> Result<Option<AppSize>, PlatformError> {
        Ok(None)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlatformError {
    #[error("the application is not installed")]
    NotFound,
    #[error("the application may not be uninstalled: {0:?}")]
    Blocked(BlockReason),
    #[error("the folder is not a test sandbox")]
    NotASandbox,
    #[error("not supported by this adapter")]
    Unsupported,
    #[error(transparent)]
    Fs(FsError),
    #[error("the fixture is not usable: {0}")]
    BadFixture(String),
    /// This part of an adapter for a real system is not written yet. Nothing was read or
    /// changed.
    #[error("this adapter does not do that yet")]
    NotImplemented,
    /// The permit does not fit the root or the runner it was used with.
    #[error("this permit does not fit")]
    PermitMismatch,
    /// The system refused because a permission is missing. The app explains it where it
    /// happened and offers to open the system's settings.
    #[error("the system refused: a permission is missing ({0:?})")]
    Access(AccessGap),
    /// A question to the system failed in a way that is not "nothing is there".
    #[error(transparent)]
    Query(QueryError),
    /// A program of the system could not be started.
    #[error(transparent)]
    Command(CommandError),
    /// An uninstall was asked for without a preview from `prepare_uninstall`.
    #[error("no preview was made for this uninstall")]
    NotPrepared,
    /// What the uninstall would do is no longer what was shown and confirmed. Nothing was
    /// started.
    #[error("what the uninstall would remove has changed since it was confirmed")]
    PreviewChanged,
}

impl From<QueryError> for PlatformError {
    fn from(e: QueryError) -> Self {
        match e {
            QueryError::NotImplemented => PlatformError::NotImplemented,
            other => PlatformError::Query(other),
        }
    }
}

impl From<CommandError> for PlatformError {
    fn from(e: CommandError) -> Self {
        match e {
            CommandError::PermitMismatch => PlatformError::PermitMismatch,
            other => PlatformError::Command(other),
        }
    }
}

impl From<FsError> for PlatformError {
    /// A folder without its marker is `NotASandbox` here too. Everything else stays an `Fs`
    /// error.
    fn from(e: FsError) -> Self {
        match e {
            FsError::NotASandbox => PlatformError::NotASandbox,
            other => PlatformError::Fs(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kinds_of_adapter_follow_the_kind_of_build() {
        // A debug build has only the fixture adapter, by construction. A release build also
        // has the adapters for real systems.
        if cfg!(debug_assertions) {
            assert_eq!(adapter_kinds(), [AdapterKind::Fixture]);
        } else {
            assert_eq!(adapter_kinds(), [AdapterKind::Fixture, AdapterKind::System]);
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_debug_build_never_lists_a_system_adapter() {
        assert!(!adapter_kinds().contains(&AdapterKind::System));
    }

    #[test]
    fn a_missing_marker_is_not_a_sandbox() {
        assert_eq!(
            PlatformError::from(FsError::NotASandbox),
            PlatformError::NotASandbox
        );
        assert_eq!(
            PlatformError::from(FsError::NotFound),
            PlatformError::Fs(FsError::NotFound)
        );
    }

    #[test]
    fn errors_of_the_ports_keep_their_meaning() {
        assert_eq!(
            PlatformError::from(QueryError::NotImplemented),
            PlatformError::NotImplemented
        );
        assert_eq!(
            PlatformError::from(QueryError::PermissionDenied),
            PlatformError::Query(QueryError::PermissionDenied)
        );
        assert_eq!(
            PlatformError::from(CommandError::PermitMismatch),
            PlatformError::PermitMismatch
        );
        assert_eq!(
            PlatformError::from(CommandError::NotFound),
            PlatformError::Command(CommandError::NotFound)
        );
    }

    #[test]
    fn the_adapter_trait_can_be_shared() {
        fn shared<T: Send + Sync + ?Sized>() {}
        shared::<dyn PlatformAdapter>();
        shared::<FixtureAdapter>();
    }
}
