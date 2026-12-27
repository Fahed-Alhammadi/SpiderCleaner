//! The binding to real Windows. **Compiled only into a release build for Windows.**
//!
//! [`RealSystem`] is [`WinSystem`] over the real machine: the registry (both views of
//! `HKEY_LOCAL_MACHINE` and `HKEY_CURRENT_USER`) through the `windows-registry` crate, a look at
//! a folder through the standard library, and the start of an uninstaller through
//! `spidercleaner-winsys`. No decision is made here: every rule is in `adapter` and `command`.
//!
//! For whom an MSI product is installed is asked from Windows Installer itself, through
//! `spidercleaner-winsys` (`msi_instances`): the place of an uninstall entry does not say it.
//!
//! The picture of an application is read from the one file the logic names, through
//! `spidercleaner-winsys` (`icon_rgba`): the file is read as data and never run.
//!
//! What it does not do: it lists no MSIX packages (`msix_packages` answers `NotPresent`), it
//! writes nothing to the registry, and it deletes nothing.
//!
//! Its tests are in `tests/real_windows.rs`, and for one Windows Installer product in
//! `tests/real_windows_msi.rs`. They exist only in a release test build, install
//! and remove only dummy applications they make themselves, and run on the Windows test
//! machine. They never run on a developer's own computer.

use crate::WindowsAdapter;
use crate::command;
use crate::ports::{
    DirState, EntryKey, Hive, Launch, LaunchError, MsiInstance, MsixPackage, PathLook, RawEntry,
    RunState, RunningUninstall, WinSystem,
};
use spidercleaner_core::{CancelToken, Clock, MutationPermit, PermitScope, RelPath};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::{PlatformAdapter, PlatformError, QueryError};
use spidercleaner_winsys::{MsiContext, Progress, StartError, Started};
use std::sync::Arc;
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type};

/// Where the uninstall entries are, below each of the three places.
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

/// Where Windows names its folders for programs of all users.
const WINDOWS_CURRENT_VERSION: &str = r"Software\Microsoft\Windows\CurrentVersion";

/// What Windows answers, as a result code, for "not there" and "not allowed".
const NOT_FOUND: i32 = 0x8007_0002_u32 as i32;
const PATH_NOT_FOUND: i32 = 0x8007_0003_u32 as i32;
const ACCESS_DENIED: i32 = 0x8007_0005_u32 as i32;
/// The error number for "a parameter is not right", used when a text cannot be handed over.
const ERROR_INVALID_PARAMETER: u32 = 87;

/// Opens the adapter for this machine. `profile` is the user's profile folder, opened as a real
/// root. `PermitMismatch` unless the permit is a `RealRoots` permit and `profile` is a real
/// root.
pub fn open(
    profile: Arc<FsRoot>,
    permit: &MutationPermit,
    clock: Arc<dyn Clock>,
) -> Result<Arc<dyn PlatformAdapter>, PlatformError> {
    if permit.scope() != PermitScope::RealRoots
        || profile.mode() != spidercleaner_fsops::RootMode::Real
    {
        return Err(PlatformError::PermitMismatch);
    }
    Ok(Arc::new(WindowsAdapter::new(
        profile,
        RelPath::root(),
        Arc::new(RealSystem::new(permit)?),
        clock,
    )))
}

/// Windows itself. Made only with a `RealRoots` permit.
#[derive(Debug)]
pub struct RealSystem {
    _made_with_a_real_permit: (),
}

impl RealSystem {
    pub fn new(permit: &MutationPermit) -> Result<Self, PlatformError> {
        if permit.scope() != PermitScope::RealRoots {
            return Err(PlatformError::PermitMismatch);
        }
        Ok(Self {
            _made_with_a_real_permit: (),
        })
    }
}

fn query_error(what: &str, code: i32) -> QueryError {
    match code {
        ACCESS_DENIED => QueryError::PermissionDenied,
        code => QueryError::Failed(format!("{what}: result code {code:#010x}")),
    }
}

fn is_not_found(code: i32) -> bool {
    matches!(code, NOT_FOUND | PATH_NOT_FOUND)
}

/// Opens a key below one of the three places for reading, in the right view. The error is the
/// result code of Windows.
fn open_key(hive: Hive, path: &str) -> Result<Key, i32> {
    match hive {
        Hive::LocalMachine64 => LOCAL_MACHINE.options().read().wow64_64().open(path),
        Hive::LocalMachine32 => LOCAL_MACHINE.options().read().wow64_32().open(path),
        Hive::CurrentUser => CURRENT_USER.options().read().open(path),
    }
    .map_err(|e| e.code().0)
}

/// A text value. `None` when it is not there or is not text.
fn text(key: &Key, name: &str) -> Option<String> {
    key.get_string(name).ok()
}

/// A value that means "yes" when it is the number 1. Some installers write the text "1".
fn flag(key: &Key, name: &str) -> bool {
    match key.get_u32(name) {
        Ok(value) => value == 1,
        Err(_) => text(key, name).is_some_and(|t| t.trim() == "1"),
    }
}

/// A number of 32 bits (`REG_DWORD`). `None` when the value is not there or is of any other
/// type: a text or a number of 64 bits is not read as one, whatever it holds.
fn dword(key: &Key, name: &str) -> Option<u32> {
    let value = key.get_value(name).ok()?;
    if value.ty() != Type::U32 {
        return None;
    }
    u32::try_from(value).ok()
}

fn read_hive(hive: Hive, out: &mut Vec<RawEntry>) -> Result<(), QueryError> {
    let parent = match open_key(hive, UNINSTALL) {
        Ok(parent) => parent,
        // A profile that never had a per-user install has no such key. That is an answer.
        Err(e) if is_not_found(e) => return Ok(()),
        Err(e) => return Err(query_error("the uninstall key could not be opened", e)),
    };
    let names: Vec<String> = parent
        .keys()
        .map_err(|e| query_error("the uninstall key could not be listed", e.code().0))?
        .collect();
    for name in names {
        let path = format!("{UNINSTALL}\\{name}");
        let key = match open_key(hive, &path) {
            Ok(key) => key,
            // Removed since the listing.
            Err(e) if is_not_found(e) => continue,
            Err(e) => return Err(query_error("an uninstall entry could not be opened", e)),
        };
        out.push(RawEntry {
            key: EntryKey { hive, name },
            display_name: text(&key, "DisplayName"),
            display_version: text(&key, "DisplayVersion"),
            publisher: text(&key, "Publisher"),
            uninstall_string: text(&key, "UninstallString"),
            install_location: text(&key, "InstallLocation"),
            system_component: flag(&key, "SystemComponent"),
            parent_key_name: text(&key, "ParentKeyName"),
            windows_installer: flag(&key, "WindowsInstaller"),
            release_type: text(&key, "ReleaseType"),
            other_paths: ["DisplayIcon", "QuietUninstallString", "ModifyPath"]
                .into_iter()
                .filter_map(|value| text(&key, value))
                .collect(),
            display_icon: text(&key, "DisplayIcon"),
            estimated_size_kib: dword(&key, "EstimatedSize"),
            install_date: text(&key, "InstallDate"),
        });
    }
    Ok(())
}

struct RealRunning(Started);

impl RunningUninstall for RealRunning {
    fn poll(&mut self) -> RunState {
        match self.0.poll() {
            Progress::Running => RunState::Running,
            Progress::Ended { exit_code } => RunState::Ended {
                // Windows gives an unsigned number. Installers mean it signed.
                exit_code: exit_code.map(|code| code as i32),
                saw_everything: self.0.sees_children(),
            },
        }
    }
}

impl WinSystem for RealSystem {
    fn uninstall_entries(&self) -> Result<Vec<RawEntry>, QueryError> {
        let mut out = Vec::new();
        // `HKEY_CURRENT_USER` has one view, so it is read once.
        for hive in [
            Hive::LocalMachine64,
            Hive::LocalMachine32,
            Hive::CurrentUser,
        ] {
            read_hive(hive, &mut out)?;
        }
        Ok(out)
    }

    fn entry_exists(&self, key: &EntryKey) -> Result<bool, QueryError> {
        // A key name cannot hold a backslash. One that does would name another key.
        if key.name.is_empty() || key.name.contains('\\') {
            return Err(QueryError::BadAnswer("not a key name".into()));
        }
        match open_key(key.hive, &format!("{UNINSTALL}\\{}", key.name)) {
            Ok(_) => Ok(true),
            Err(e) if is_not_found(e) => Ok(false),
            Err(e) => Err(query_error("the uninstall entry could not be opened", e)),
        }
    }

    fn msix_packages(&self) -> Result<Vec<MsixPackage>, QueryError> {
        // Not built: listing needs the package manager of Windows. "Not present" is the honest
        // answer, and the logic lists no MSIX package then.
        Err(QueryError::NotPresent)
    }

    fn dir_state(&self, path: &str) -> DirState {
        // The logic passes only a checked path. It is checked once more, because this
        // function is public through the trait.
        if command::look_path(Some(path)) != command::LookPath::Folder(path.to_owned()) {
            return DirState::Unknown;
        }
        match std::fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return DirState::Gone,
            Err(_) => return DirState::Unknown,
            // A link or a file under that name is not the folder that was meant.
            Ok(meta) if !meta.is_dir() || meta.file_type().is_symlink() => {
                return DirState::Unknown;
            }
            Ok(_) => {}
        }
        match std::fs::read_dir(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => DirState::Gone,
            Err(_) => DirState::Unknown,
            Ok(mut entries) => match entries.next() {
                None => DirState::Empty,
                Some(Ok(_)) => DirState::NotEmpty,
                Some(Err(_)) => DirState::Unknown,
            },
        }
    }

    fn folder_chain(&self, path: &str) -> PathLook {
        // A drive letter that stands for a network share: its numbers say nothing about a
        // folder of this computer, and asking would talk to another computer.
        if spidercleaner_winsys::drive_is_remote(path) {
            return PathLook::Unknown;
        }
        crate::look::folder_chain(path)
    }

    fn launch(
        &self,
        permit: &MutationPermit,
        launch: &Launch,
        may_ask_for_rights: bool,
        cancel: &CancelToken,
    ) -> Result<Box<dyn RunningUninstall>, LaunchError> {
        if permit.scope() != PermitScope::RealRoots {
            return Err(LaunchError::PermitMismatch);
        }
        if cancel.is_cancelled() {
            return Err(LaunchError::Cancelled);
        }
        let started = match launch {
            Launch::Msi { product_code } => {
                if !command::is_product_code(product_code) {
                    return Err(LaunchError::Os(ERROR_INVALID_PARAMETER));
                }
                let system =
                    spidercleaner_winsys::system_directory().ok_or(LaunchError::NotFound)?;
                // The installer's own windows run: no quiet switch.
                spidercleaner_winsys::start(
                    permit,
                    &format!("{system}\\msiexec.exe"),
                    &["/x".to_owned(), product_code.clone()],
                    may_ask_for_rights,
                )
            }
            Launch::Program { program, args } => {
                // The form is checked once more: a `Launch` can be made by hand.
                let checked = command::parse_uninstall_string(&format!("\"{program}\""));
                if !matches!(&checked, Ok(Launch::Program { program: p, .. }) if p == program) {
                    return Err(LaunchError::Os(ERROR_INVALID_PARAMETER));
                }
                // A drive letter that stands for a network share: what is there can be
                // changed from another computer between the check and the start.
                if spidercleaner_winsys::drive_is_remote(program) {
                    return Err(LaunchError::NetworkDrive);
                }
                spidercleaner_winsys::start(permit, program, args, may_ask_for_rights)
            }
        };
        match started {
            Ok(started) => Ok(Box::new(RealRunning(started))),
            Err(StartError::BadInput) => Err(LaunchError::Os(ERROR_INVALID_PARAMETER)),
            Err(StartError::NoPermit) => Err(LaunchError::PermitMismatch),
            Err(StartError::NotFound) => Err(LaunchError::NotFound),
            Err(StartError::AccessDenied) => Err(LaunchError::PermissionDenied),
            Err(StartError::NeedsMoreRights) => Err(LaunchError::NeedsMoreRights),
            Err(StartError::Refused) => Err(LaunchError::Cancelled),
            Err(StartError::Os(code)) => Err(LaunchError::Os(code)),
        }
    }

    fn is_elevated(&self) -> Result<bool, QueryError> {
        spidercleaner_winsys::is_elevated().ok_or_else(|| {
            QueryError::Failed("Windows did not say whether this program is elevated".into())
        })
    }

    fn sleep_ms(&self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }

    fn msi_instances(&self, product_code: &str) -> Result<Vec<MsiInstance>, QueryError> {
        // The logic passes only the name of a key that has the form of a product code. It is
        // checked once more, because this function is public through the trait.
        if !command::is_product_code(product_code) {
            return Err(QueryError::BadAnswer("not a product code".into()));
        }
        // Windows Installer writes product codes in upper case. A key name may not.
        let asked = spidercleaner_winsys::msi_contexts(&product_code.to_ascii_uppercase())
            .map_err(|code| {
                QueryError::Failed(format!(
                    "Windows Installer did not say where the product is installed (error {code})"
                ))
            })?;
        Ok(asked
            .into_iter()
            .map(|context| match context {
                MsiContext::Machine => MsiInstance::Machine,
                MsiContext::UserUnmanaged => MsiInstance::UserUnmanaged,
                MsiContext::UserManaged => MsiInstance::UserManaged,
            })
            .collect())
    }

    fn icon_rgba(&self, path: &str, index: i32, pixels: u32) -> Option<(u32, u32, Vec<u8>)> {
        // The logic passes only what `icon_source` gave. It is checked once more, because
        // this function is public through the trait.
        if command::icon_source(&format!("\"{path}\"")) != Some((path.to_owned(), 0)) {
            return None;
        }
        // A drive letter that stands for a network share: asking would talk to another
        // computer.
        if spidercleaner_winsys::drive_is_remote(path) {
            return None;
        }
        // Where the file really is, after every link and junction on the way. A picture is
        // read only from a plain file on a drive of this computer, so a link that leads to a
        // share or a device gives none. The path Windows is handed is that resolved one.
        let resolved = std::fs::canonicalize(path).ok()?;
        let resolved = resolved.to_str()?.strip_prefix(r"\\?\")?.to_owned();
        if command::look_path(Some(&resolved)) != command::LookPath::Folder(resolved.clone())
            || spidercleaner_winsys::drive_is_remote(&resolved)
            || !std::fs::metadata(&resolved).is_ok_and(|meta| meta.is_file())
        {
            return None;
        }
        spidercleaner_winsys::icon_rgba(&resolved, index, pixels)
    }

    fn program_files_dirs(&self) -> Vec<String> {
        // Where Windows itself keeps these names. A program without administrator rights
        // cannot change them, unlike the environment variables of the same meaning.
        let Ok(key) = open_key(Hive::LocalMachine64, WINDOWS_CURRENT_VERSION) else {
            return Vec::new();
        };
        [
            "ProgramFilesDir",
            "ProgramFilesDir (x86)",
            "ProgramW6432Dir",
        ]
        .into_iter()
        .filter_map(|name| text(&key, name))
        .collect()
    }
}
