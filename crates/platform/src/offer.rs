//! What an adapter for a real system can say about an application beyond the engine's own
//! record: why it is listed read-only, how it would be uninstalled, what an uninstall would take
//! along, and which permission of the system is missing.
//!
//! These values go to the app layer, which shows them and writes the native confirmation from
//! them. The engine does not read them. All are `Serialize` only: the window can be shown them
//! and can never send one back.

use serde::Serialize;
use spidercleaner_core::exact_id::OutsideLeftover;
use spidercleaner_core::{AppKey, BlockReason, InstalledFor, RelPath};

/// The system's own way to uninstall, one per kind this version offers. An application whose
/// kind is not here is listed read-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UninstallMethod {
    /// macOS: the bundle is moved to the user's Trash with the system's interface.
    MacTrash,
    /// Linux, a Debian package: apt is asked what a removal would take along, then
    /// `dpkg --remove` (or `--purge`) for the one package runs through the system's password
    /// prompt. The name is from the first design, in which apt did both.
    AptRemove,
    /// Linux: `flatpak uninstall --user`. No password.
    FlatpakUser,
    /// Windows: the program the registry entry names as its uninstaller, with its own windows.
    WindowsUninstaller,
    /// Windows: `msiexec /x {product code}`.
    WindowsMsi,
}

/// Why an application is in the list and cannot be uninstalled from here. Finer than
/// [`BlockReason`], which is what the engine records. [`ReadOnlyReason::block_reason`] is the
/// mapping, so the two never disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReadOnlyReason {
    /// SpiderCleaner, the runtime it runs on, a part of the system or a security product.
    Denied(BlockReason),
    /// macOS: installed from the App Store. The system manages it.
    AppStore,
    /// macOS: the bundle belongs to root or to another user.
    NotOwnedByUser,
    /// macOS: an installer package put it there and may have put files elsewhere too.
    InstalledByPackage,
    /// macOS: Homebrew manages it.
    Homebrew,
    /// macOS: the bundle holds a system extension. The system removes that only when the
    /// application is removed in Finder or by its own uninstaller.
    SystemExtension,
    /// The same identifier is installed more than once. Which copy is meant cannot be told.
    Duplicate,
    /// Linux: snaps are listed only.
    Snap,
    /// Linux: a Flatpak installed for all users.
    FlatpakSystemWide,
    /// Linux: the package is essential, protected, or of a priority the system needs.
    EssentialPackage,
    /// Linux: the package is on hold in the package system.
    HeldPackage,
    /// Linux: removing it would take other packages along that are not its own unused
    /// dependencies.
    WouldRemoveOthers,
    /// Windows: an MSIX package. Listed only.
    Msix,
    /// Windows: the entry names no uninstaller.
    NoUninstaller,
    /// Windows: the uninstall command could not be read safely (a shell, a script host, a
    /// relative path, a variable). It is not run.
    UnsafeUninstallCommand,
    /// Windows: SpiderCleaner itself runs with administrator rights, and the entry is one of
    /// the current user. Any program of that user can write such an entry, so its uninstaller
    /// is never started with more rights than the user has.
    ElevatedProcess,
    /// Windows: the entry is an MSI product, and Windows Installer has no such product for all
    /// users or for the user SpiderCleaner runs as. It belongs to another user of the
    /// computer, or its record is left over. Windows Installer would answer "unknown product"
    /// (1605), so nothing is started.
    NotInstalledForThisUser,
    /// The application is running. It is not closed for the user.
    Running,
}

impl ReadOnlyReason {
    /// The blocker the engine records for this reason.
    pub const fn block_reason(self) -> BlockReason {
        match self {
            ReadOnlyReason::Denied(reason) => reason,
            ReadOnlyReason::AppStore | ReadOnlyReason::NotOwnedByUser => BlockReason::NeedsAdmin,
            ReadOnlyReason::EssentialPackage => BlockReason::SystemComponent,
            ReadOnlyReason::Running => BlockReason::Running,
            ReadOnlyReason::InstalledByPackage
            | ReadOnlyReason::Homebrew
            | ReadOnlyReason::SystemExtension
            | ReadOnlyReason::HeldPackage
            | ReadOnlyReason::ElevatedProcess
            | ReadOnlyReason::NotInstalledForThisUser
            | ReadOnlyReason::Duplicate
            | ReadOnlyReason::Snap
            | ReadOnlyReason::FlatpakSystemWide
            | ReadOnlyReason::WouldRemoveOthers
            | ReadOnlyReason::Msix
            | ReadOnlyReason::NoUninstaller
            | ReadOnlyReason::UnsafeUninstallCommand => BlockReason::UnsupportedSource,
        }
    }
}

/// One application, as the adapter can describe it for its detail panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDetail {
    pub key: AppKey,
    /// Empty: it can be uninstalled with `method`.
    pub read_only: Vec<ReadOnlyReason>,
    /// How it would be uninstalled. `None` when it is read-only.
    pub method: Option<UninstallMethod>,
    /// Where it is installed, for showing only. Never used as a path to act on.
    pub location: Option<String>,
}

/// What the user chose for one uninstall, besides the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallOptions {
    /// Linux, apt: also remove the package's system-wide settings (`purge`). Settings in the
    /// user's home folder are not touched by it.
    pub remove_system_settings: bool,
}

/// Whether the system will ask for a password or a confirmation of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Elevation {
    None,
    /// The system's own prompt appears once (polkit on Linux). SpiderCleaner never sees the
    /// password.
    SystemPrompt,
    /// The uninstaller may ask by itself (UAC on Windows). SpiderCleaner does not elevate.
    UninstallerMayAsk,
}

/// What one uninstall will do, worked out by the adapter right before the confirmation. The
/// native dialog is written from this. The adapter keeps its own copy and compares again right
/// before it acts: an uninstall that no longer matches its preview is not started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallPreview {
    pub app: AppKey,
    pub method: UninstallMethod,
    pub options: UninstallOptions,
    /// Everything the system says it will remove, by its native name, the application itself
    /// first. For apt this is the exact list of the simulation.
    pub removes: Vec<String>,
    pub elevation: Elevation,
    /// For whom the application is installed, where the system's own records say something
    /// else than `app.scope`. `None`: for whom `app.scope` says. The confirmation names it.
    pub installed_for: Option<InstalledFor>,
    /// Windows: the program that will be started, with its arguments, as one line for the
    /// confirmation. For showing only: nothing is ever started from this text. `None` where
    /// the method itself says what runs.
    pub command: Option<String>,
}

/// A permission of the system that SpiderCleaner does not have. It is never asked for before it
/// is needed: the app explains it where the gap shows, with a button that opens the system's
/// settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccessGap {
    /// macOS "App Management": without it the system refuses to move another developer's
    /// application.
    MacAppManagement,
    /// macOS "Full Disk Access": without it `~/Library/Containers` cannot be read.
    MacFullDiskAccess,
}

impl AccessGap {
    /// The address that opens the right page of the system's settings. A fixed text: nothing
    /// from outside is ever put into it.
    pub const fn settings_url(self) -> &'static str {
        match self {
            AccessGap::MacAppManagement => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_AppBundles"
            }
            AccessGap::MacFullDiskAccess => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"
            }
        }
    }
}

/// What an adapter wrote down about an application at the moment before it started the
/// uninstall, for the leftover scan afterwards. Only a system without identifiers that name
/// folders needs this (Windows). It lives in memory, as the proof of a removal does: after a
/// restart of the program there is no record, and so nothing of it can be chosen.
///
/// The engine reads it, so it is not `Serialize`: it never goes to the window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecordedTraces {
    /// The folder the application named as its install folder, when that folder is worth a
    /// word: it is still there, and it is one the adapter may speak about.
    pub install_dir: Option<RecordedDir>,
    /// The names the application was known by: its own and its publisher's. A folder called
    /// like one of them is shown and can never be chosen.
    pub names: Vec<String>,
}

/// Where a recorded install folder lies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedDir {
    /// Below the adapter's root, as a path the engine can look at by handle.
    Below {
        path: RelPath,
        /// The folder is not proven to belong to the removed application alone: another
        /// installed entry names it, something in it or a folder around it, or the removed
        /// entry's own uninstaller did not lie in it, or that could not be found out. The
        /// folder is then shown and cannot be chosen.
        other_owner: bool,
    },
    /// Outside the root. Only told to the person.
    Outside(OutsideLeftover),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_read_only_reason_has_a_blocker_and_a_stable_name() {
        use ReadOnlyReason::*;
        let all = [
            Denied(BlockReason::SelfOrRuntime),
            AppStore,
            NotOwnedByUser,
            InstalledByPackage,
            Homebrew,
            SystemExtension,
            HeldPackage,
            ElevatedProcess,
            NotInstalledForThisUser,
            Duplicate,
            Snap,
            FlatpakSystemWide,
            EssentialPackage,
            WouldRemoveOthers,
            Msix,
            NoUninstaller,
            UnsafeUninstallCommand,
            Running,
        ];
        assert_eq!(
            Denied(BlockReason::SecurityProduct).block_reason(),
            BlockReason::SecurityProduct
        );
        assert_eq!(AppStore.block_reason(), BlockReason::NeedsAdmin);
        assert_eq!(Running.block_reason(), BlockReason::Running);
        assert_eq!(
            EssentialPackage.block_reason(),
            BlockReason::SystemComponent
        );
        for reason in all {
            // No reason maps to "nothing stands in the way".
            let _ = reason.block_reason();
        }
        assert_eq!(
            serde_json::to_string(&WouldRemoveOthers).unwrap(),
            "\"would-remove-others\""
        );
        assert_eq!(
            serde_json::to_string(&Denied(BlockReason::SelfOrRuntime)).unwrap(),
            r#"{"denied":"self-or-runtime"}"#
        );
    }

    #[test]
    fn the_settings_addresses_are_fixed_and_open_the_system_settings() {
        for gap in [AccessGap::MacAppManagement, AccessGap::MacFullDiskAccess] {
            assert!(
                gap.settings_url()
                    .starts_with("x-apple.systempreferences:com.apple.preference.security?")
            );
        }
        assert_ne!(
            AccessGap::MacAppManagement.settings_url(),
            AccessGap::MacFullDiskAccess.settings_url()
        );
        assert_eq!(
            serde_json::to_string(&AccessGap::MacFullDiskAccess).unwrap(),
            "\"mac-full-disk-access\""
        );
    }

    #[test]
    fn the_default_options_remove_no_system_settings() {
        assert!(!UninstallOptions::default().remove_system_settings);
    }
}
