//! What the Windows logic needs from the system, as one trait. A test implements it with fixed
//! answers. The real implementation is in `real`.
//!
//! Nothing here is trusted because the registry says it. An uninstall string is text that any
//! program could have written: the logic reads it into a [`Launch`] or refuses it, and a folder
//! named by the registry is only ever looked at, never acted on.

use spidercleaner_core::{CancelToken, FileIdentity, MutationPermit};
use spidercleaner_platform::QueryError;

/// The three places uninstall entries are read from. `HKEY_CURRENT_USER` has one view only, so
/// it is read once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Hive {
    /// `HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall`, the 64-bit view.
    LocalMachine64,
    /// The same key in the 32-bit view (`WOW6432Node`).
    LocalMachine32,
    /// `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall`.
    CurrentUser,
}

/// What names one uninstall entry: where it is and the name of its key.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryKey {
    pub hive: Hive,
    pub name: String,
}

/// One uninstall entry exactly as the registry holds it. The logic decides what is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawEntry {
    pub key: EntryKey,
    pub display_name: Option<String>,
    pub display_version: Option<String>,
    pub publisher: Option<String>,
    pub uninstall_string: Option<String>,
    /// For showing, and for the look after an uninstall. Never a path to act on.
    pub install_location: Option<String>,
    /// `SystemComponent = 1`.
    pub system_component: bool,
    pub parent_key_name: Option<String>,
    /// `WindowsInstaller = 1`: an MSI product. Its key name is the product code.
    pub windows_installer: bool,
    /// `ReleaseType`, set for updates and hotfixes.
    pub release_type: Option<String>,
    /// Other values of the entry that usually name a file of the program: `DisplayIcon`,
    /// `QuietUninstallString`, `ModifyPath`. Never run and never shown. Read only to see
    /// whether an installed program has files in a folder that is about to be offered.
    pub other_paths: Vec<String>,
    /// `DisplayIcon` as the entry wrote it (it is in `other_paths` too, for the rule above).
    /// Read only to show the application's picture: see [`crate::command::icon_source`].
    pub display_icon: Option<String>,
    /// `EstimatedSize` as the entry wrote it: the size of the program in kibibytes, a number
    /// of 32 bits (`REG_DWORD`). `None` when the value is not there or is of another type.
    /// The installer wrote it once: it can be rough or out of date. Only ever shown.
    pub estimated_size_kib: Option<u32>,
    /// `InstallDate` as the installer wrote it, if it wrote one. The usual form is the eight
    /// digits `YYYYMMDD`. Anything else is "not known". For showing only.
    pub install_date: Option<String>,
}

/// One instance of an MSI product in the records of Windows Installer itself: for whom it is
/// installed. See [`WinSystem::msi_instances`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsiInstance {
    /// For all users of the machine.
    Machine,
    /// For the user SpiderCleaner runs as, installed with that user's own rights.
    UserUnmanaged,
    /// For the user SpiderCleaner runs as, installed with the rights of the system through an
    /// administrator's policy.
    UserManaged,
}

/// What a folder named by an entry is on the disk, for a comparison. See
/// [`WinSystem::folder_chain`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathLook {
    /// `chain`: the identity of the nearest folder on the path that is there, after every
    /// link, junction and short name was resolved, and of every folder above it, the top of
    /// the drive first. Empty when nothing of the path is there. `whole`: the path itself is
    /// there, not only a folder above it.
    Found {
        chain: Vec<FileIdentity>,
        whole: bool,
    },
    /// It could not be read, or it does not lie on a local drive. Never "another folder".
    Unknown,
}

/// One MSIX package of the current user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsixPackage {
    pub family_name: String,
    pub full_name: String,
    pub display_name: Option<String>,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub framework: bool,
    pub non_removable: bool,
}

/// What a look at a folder found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirState {
    Gone,
    Empty,
    NotEmpty,
    /// It could not be read, or the text is no usable path. Never treated as gone.
    Unknown,
}

/// The one thing that is started for an uninstall. Made by the logic from an entry, never taken
/// from the registry as it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    /// `msiexec.exe /x {product code}` with the installer's own windows. The implementation
    /// uses the fixed path of `msiexec.exe` in the system folder.
    Msi { product_code: String },
    /// The entry's own uninstaller: an absolute path to an `.exe` and its arguments, each one
    /// already separated. No shell, no script host.
    Program { program: String, args: Vec<String> },
}

/// How long the logic waits for an uninstall, counted in the milliseconds it asked
/// [`WinSystem::sleep_ms`] for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaitLimits {
    /// The pause between two looks.
    pub poll_ms: u64,
    /// The longest wait in all. A person may be reading the uninstaller's windows.
    pub limit_ms: u64,
    /// How long to go on looking after the first sign of an end (the entry is gone, or the
    /// uninstaller has ended), so that files still being removed are not reported as left.
    pub settle_ms: u64,
    /// How long to go on looking when the uninstaller and everything it started have ended
    /// without an error and the entry is still there. An uninstaller can hand its work to a
    /// program that was already running (a launcher, a service), and that work is not seen.
    pub handoff_ms: u64,
}

impl WaitLimits {
    /// Half a second between looks, 30 minutes in all, 15 seconds to settle, 3 minutes for
    /// work that was handed on.
    pub const STANDARD: WaitLimits = WaitLimits {
        poll_ms: 500,
        limit_ms: 30 * 60 * 1000,
        settle_ms: 15_000,
        handoff_ms: 3 * 60 * 1000,
    };
}

/// What one look at a started uninstaller found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    /// It, or something it started, is still running.
    Running,
    /// Everything that could be watched has ended.
    Ended {
        /// The exit code of the program that was started. `None` when the system gave none.
        exit_code: Option<i32>,
        /// True when the programs it started were watched too. False when only the first
        /// program could be watched (it was started with more rights than SpiderCleaner has):
        /// a copy it left running is then not seen, and only the registry says how it went.
        saw_everything: bool,
    },
}

/// A started uninstaller. Dropping it stops nothing.
pub trait RunningUninstall: Send {
    /// Looks once, without waiting.
    fn poll(&mut self) -> RunState;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LaunchError {
    #[error("the uninstaller is not there")]
    NotFound,
    #[error("the system refused to start the uninstaller")]
    PermissionDenied,
    #[error("this permit does not fit")]
    PermitMismatch,
    /// The cancel request was seen before the start, or the person said no to the system's
    /// own question (UAC, error 1223). Nothing was started.
    #[error("nothing was started")]
    Cancelled,
    /// The uninstaller needs administrator rights and the entry is one of the current user.
    /// SpiderCleaner does not let such an entry ask for them. Nothing was started.
    #[error("the uninstaller of a per-user entry asked for administrator rights")]
    NeedsMoreRights,
    /// The uninstaller lies on a drive letter that stands for a network share. What is there
    /// can change from outside this computer. Nothing was started.
    #[error("the uninstaller is on a network drive")]
    NetworkDrive,
    #[error("the uninstaller could not be started (system error {0})")]
    Os(u32),
    #[error("not implemented yet")]
    NotImplemented,
}

pub trait WinSystem: Send + Sync {
    /// Every entry of the three uninstall keys. An error for one hive is an error for the
    /// whole call: a partial list would look complete.
    fn uninstall_entries(&self) -> Result<Vec<RawEntry>, QueryError>;

    /// Whether the key of one entry exists now.
    fn entry_exists(&self, key: &EntryKey) -> Result<bool, QueryError>;

    /// The MSIX packages of the current user. `NotPresent` is an answer: this build does not
    /// list them.
    fn msix_packages(&self) -> Result<Vec<MsixPackage>, QueryError>;

    /// A look at a folder named by an entry. The logic passes only a path it has checked: an
    /// absolute path on a drive, no network path, no variable. The look reads only, and it
    /// never follows the text anywhere but to that one folder.
    fn dir_state(&self, path: &str) -> DirState;

    /// Starts one uninstaller and returns at once. The uninstaller's own windows run.
    ///
    /// SpiderCleaner never asks for more rights here. `may_ask_for_rights` says whether an
    /// uninstaller that needs them may ask by itself through the system's own prompt: true
    /// for an entry of the machine, false for an entry of the current user.
    ///
    /// `cancel` is read once, before the start. A started uninstaller is never stopped.
    fn launch(
        &self,
        permit: &MutationPermit,
        launch: &Launch,
        may_ask_for_rights: bool,
        cancel: &CancelToken,
    ) -> Result<Box<dyn RunningUninstall>, LaunchError>;

    /// Whether SpiderCleaner itself runs with administrator rights. A program it starts gets
    /// the same rights, so while this is true no entry of the current user is offered: any
    /// program of the user can write such an entry. An error means "unknown" and counts as
    /// yes.
    fn is_elevated(&self) -> Result<bool, QueryError>;

    /// Waits. A test returns at once.
    fn sleep_ms(&self, ms: u64);

    /// What the folder `path` is on the disk: see [`PathLook`]. The logic passes only a path
    /// it has checked (a full path on a drive). The look reads only and, unlike everything
    /// that changes something, it follows links: it is asked to learn whether two texts name
    /// the same folder, and a link is one way they can.
    fn folder_chain(&self, path: &str) -> PathLook;

    /// Where Windows Installer itself has the product `product_code`: every instance for the
    /// machine and for the user SpiderCleaner runs as. Other users are not asked about.
    ///
    /// Why it is asked: Windows Installer writes the uninstall entry of a product for one user
    /// into the list of the machine, so the place of an entry does not say for whom the
    /// product is installed. An empty list is an answer: no such product for the machine or
    /// for this user. An error means "unknown", and the logic then says nothing new.
    ///
    /// The answer is used for the wording and to keep a product of another user from being
    /// offered. It never decides what is started or with which rights.
    fn msi_instances(&self, product_code: &str) -> Result<Vec<MsiInstance>, QueryError>;

    /// The folders for programs of all users (`C:\Program Files`, `C:\Program Files (x86)`), as
    /// Windows itself names them, not as an environment variable says. Only used to tell a
    /// person why a folder that stayed behind cannot be chosen. Empty when unknown.
    fn program_files_dirs(&self) -> Vec<String> {
        Vec::new()
    }

    /// The picture of icon number `index` in the file `path`, about `pixels` wide and high:
    /// width, height, and the points as red, green, blue and alpha, the top row first. The
    /// logic passes only what [`crate::command::icon_source`] gave: a full path on a drive to
    /// a file with the ending of an icon file. The file is read and never run, and nothing is
    /// written. `None` when there is no such picture or it cannot be read: an application
    /// then shows without one.
    fn icon_rgba(&self, _path: &str, _index: i32, _pixels: u32) -> Option<(u32, u32, Vec<u8>)> {
        None
    }
}
