//! What the macOS logic needs from the system.
//!
//! Folders are read through opened roots ([`MacRoots`]): the same handle-based, no-link reading
//! as everywhere else. Everything that is not a file read is a method of [`MacSystem`]. A test
//! implements the trait with fixed answers. The real implementation is in `real`.

use spidercleaner_core::{FileIdentity, MutationPermit, RelPath};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::QueryError;
use std::sync::Arc;

/// The two folders that hold applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AppFolder {
    /// `/Applications`. Scope `Machine`.
    System,
    /// `~/Applications`. Scope `CurrentUser`.
    User,
}

/// Where one bundle lies: one or two names below an application folder (the folder itself, or
/// one subfolder of it). The last name ends in `.app`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BundlePlace {
    pub folder: AppFolder,
    pub path: RelPath,
}

/// The opened roots of one adapter. All have the same mode: all sandbox roots (a test) or all
/// real roots (a release build).
#[derive(Debug, Clone)]
pub struct MacRoots {
    /// The user's home folder. The root the engine works in.
    pub home: Arc<FsRoot>,
    /// `/Applications`. `None`: it could not be opened, and the inventory is incomplete.
    pub applications: Option<Arc<FsRoot>>,
    /// `~/Applications`, opened as its own root. `None`: the folder does not exist, which is
    /// usual and leaves the inventory complete, unless `user_applications_unreadable` says
    /// otherwise.
    pub user_applications: Option<Arc<FsRoot>>,
    /// `~/Applications` is there and could not be opened (a link, no permission). The
    /// inventory is then incomplete. Always false when `user_applications` is `Some`.
    pub user_applications_unreadable: bool,
}

impl MacRoots {
    pub fn folder(&self, folder: AppFolder) -> Option<&Arc<FsRoot>> {
        match folder {
            AppFolder::System => self.applications.as_ref(),
            AppFolder::User => self.user_applications.as_ref(),
        }
    }
}

/// One running application, as the system lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningApp {
    pub bundle_id: Option<String>,
    /// The absolute path of its bundle, as the system gives it. For comparing only.
    pub bundle_path: Option<String>,
}

/// Why a bundle did not go to the Trash.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TrashError {
    /// The system refused the move. For another developer's application this is the missing
    /// "App Management" permission.
    #[error("the system refused the move")]
    PermissionDenied,
    #[error("the bundle is not there")]
    NotFound,
    /// The object at the place is not the one that was checked. Nothing was moved.
    #[error("the bundle is not the one that was checked")]
    IdentityChanged,
    /// The move happened, and the object that is in the Trash now is not the one that was
    /// checked: another object was put at the place in the instant between the last check and
    /// the system's move. `trash_path` is where the system put it, for the message. Nothing is
    /// lost: it can be put back.
    #[error("another object was moved to the Trash: {trash_path}")]
    TrashedOther { trash_path: String },
    /// The volume has no Trash, or the system gave another error. `code` and `domain` are the
    /// system's own.
    #[error("the system could not move it to the Trash ({domain} {code})")]
    Other { domain: String, code: i64 },
    #[error("not implemented yet")]
    NotImplemented,
}

/// The questions and the one action that are not file reads.
pub trait MacSystem: Send + Sync {
    /// The user this process runs as.
    fn current_uid(&self) -> u32;

    /// The applications that are running now. An error means "unknown", and an application
    /// whose state is unknown is treated as running: it is not uninstalled.
    fn running_apps(&self) -> Result<Vec<RunningApp>, QueryError>;

    /// Whether an installer package put this bundle there, by the system's own receipts
    /// (`pkgutil --file-info`). Asked only for a bundle that would otherwise be offered, and
    /// once per bundle: the logic keeps a clear answer while the bundle is the same object at
    /// the same place, and asks anew for the one application it shows alone or acts on. An
    /// error is treated as yes: a bundle that cannot be shown to be free of a package is
    /// read-only, because a package may have put files elsewhere too. An error is never kept,
    /// and it does not change the key of the application.
    fn installed_by_package(&self, place: &BundlePlace) -> Result<bool, QueryError>;

    /// The file names (`Name.app`) of the applications Homebrew casks installed. `NotPresent`:
    /// no Homebrew.
    fn cask_app_names(&self) -> Result<Vec<String>, QueryError>;

    /// The absolute paths of the bundles the system's own register of applications (Launch
    /// Services) names for this bundle identifier and that are there now, wherever they lie.
    /// The logic asks this for an application that is gone from the two Applications folders,
    /// to learn of a second copy in a place it does not read. An error means "unknown", and
    /// unknown counts as "there is another copy". The system's own question has no error, so the
    /// real implementation asks a control question with it and answers with an error when the
    /// register did not answer that one either.
    fn bundles_with_identifier(&self, bundle_id: &str) -> Result<Vec<String>, QueryError>;

    /// The icon the system shows for this bundle, as width, height and pixels: four bytes for
    /// each, red, green, blue, alpha, row by row from the top. Of the sizes the system has, it
    /// is the smallest whose longer side is at least `pixels`, and the largest when none is
    /// that large. `None`: no picture. That is never an error: the window then shows a letter.
    ///
    /// A read only. It changes nothing, takes no permit and runs nothing from the bundle. The
    /// system answers with its general picture for an application that brings no icon.
    fn icon_rgba(&self, _place: &BundlePlace, _pixels: u32) -> Option<(u32, u32, Vec<u8>)> {
        None
    }

    /// When this bundle was put into the folder it lies in, in milliseconds since 1970: what
    /// Finder shows as "Date Added". The system sets it anew when an update replaces the bundle.
    /// `None`: the system does not say. That is never an error: the window then shows a dash.
    ///
    /// A read only. It changes nothing, takes no permit and opens nothing inside the bundle.
    fn added_ms(&self, _place: &BundlePlace) -> Option<u64> {
        None
    }

    /// Moves one bundle to the user's Trash with the system's own interface. This is the
    /// uninstall of macOS. It never deletes, and it never falls back to anything else.
    ///
    /// `expect` is the identity the logic read for the bundle. The implementation checks it
    /// again right before the move and returns `IdentityChanged` when it differs. Where it can
    /// read the object at the address the system moved it to, it compares that too and returns
    /// `TrashedOther` when it differs. The permit must fit the roots.
    fn trash_bundle(
        &self,
        permit: &MutationPermit,
        place: &BundlePlace,
        expect: FileIdentity,
    ) -> Result<(), TrashError>;
}
