//! The Windows logic: the list from the uninstall entries and the MSIX packages, the choice of
//! what may be started, the wait, and the look afterwards. Plain code over [`WinSystem`].
//!
//! What this file never does: delete, move or write anything. The one changing step is the
//! start of an entry's own uninstaller through [`WinSystem::launch`], once. When that does not
//! remove the application, the answer says so. There is no second method.
//!
//! **What stays behind.** Right before an uninstaller is started, the adapter writes down what
//! the entry said: its install folder, its name and its publisher. After a verified removal
//! the engine asks for that record ([`PlatformAdapter::recorded_traces`]). The record is the
//! only way the folder of an application can become a leftover that may be chosen, and only
//! under the conditions of `recorded_dir` below.

use crate::command::{self, CommandRefusal, LookPath};
use crate::deny::WINDOWS_RULES;
use crate::ports::{
    DirState, EntryKey, Hive, Launch, LaunchError, MsiInstance, MsixPackage, PathLook, RawEntry,
    RunState, RunningUninstall, WaitLimits, WinSystem,
};
use spidercleaner_core::exact_id::{OutsideLeftover, OutsideReason};
use spidercleaner_core::{
    AppId, AppKey, AppRecord, BlockReason, CancelToken, Clock, InstallSource, InstalledFor,
    InstalledWhen, Inventory, MutationPermit, NativeOutcome, PLAN_TTL_MS, PermitScope, Platform,
    Preflight, RelPath, Scope,
};
use spidercleaner_fsops::{FsRoot, RootMode};
use spidercleaner_platform::deny::{SELF_RULES, denied};
use spidercleaner_platform::{
    AccessGap, AdapterKind, AppDetail, AppIcon, AppSize, Elevation, PlatformAdapter, PlatformError,
    QueryError, ReadOnlyReason, RecordedDir, RecordedTraces, UninstallMethod, UninstallOptions,
    UninstallPreview,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The view of the 32-bit programs in the name of an entry. An entry of the 64-bit view and
/// one of the 32-bit view can have the same key name, so the second gets this in front.
pub const WOW64_PREFIX: &str = "WOW6432Node\\";

/// The longest name, version or publisher that is shown. The registry sets no useful limit.
const MAX_SHOWN_CHARS: usize = 256;
/// The longest message of an outcome.
const MAX_MESSAGE_CHARS: usize = 2000;
/// The width and height an icon is asked for, in points of the picture.
const ICON_PIXELS: u32 = 128;

/// Exit codes of Windows Installer and of installers that follow it.
const EXIT_USER_CANCELLED: i32 = 1602;
const EXIT_RESTART_REQUIRED: i32 = 3010;
const EXIT_RESTART_STARTED: i32 = 1641;

/// The adapter for Windows. Made with [`WindowsAdapter::new`]: a made-up system in a test, the
/// real one from `real::open` in a release build.
pub struct WindowsAdapter {
    /// The user's profile folder. The root the engine works in.
    profile: Arc<FsRoot>,
    home: RelPath,
    system: Arc<dyn WinSystem>,
    clock: Arc<dyn Clock>,
    generation: AtomicU64,
    limits: WaitLimits,
    /// What `prepare_uninstall` said would be started, per application, and when. An
    /// uninstall starts only what was shown and confirmed, and each answer is used once.
    prepared: Mutex<HashMap<AppKey, (Shown, u64)>>,
    /// What each entry said about itself right before its uninstaller was started. Kept in
    /// memory only, like the proof of a removal.
    recorded: Mutex<HashMap<AppKey, Record>>,
    /// Where the icon of each listed application is: a file and the number of the icon in
    /// it. Written new with every `inventory`, in memory only. `icon` reads it and never
    /// reads the registry again.
    icons: Mutex<HashMap<AppKey, (String, i32)>>,
    /// The size each listed entry states for its program. Written new with every
    /// `inventory`, in memory only. `size` reads it and never reads the registry again.
    sizes: Mutex<HashMap<AppKey, AppSize>>,
}

/// What a confirmation showed about one uninstall: what is started, for whom the application
/// is installed, and whether the uninstaller may ask for administrator rights. The run
/// compares all three with what the system says then. A product that was shown as this user's
/// and is one for all users at the run is not removed on the strength of the older answer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    launch: Launch,
    elevation: Elevation,
    installed_for: Option<InstalledFor>,
}

/// What an entry said about itself when its uninstaller was started.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Record {
    /// `InstallLocation`, read into a path that may be looked at.
    look: LookPath,
    /// The name and the publisher, as they were shown.
    names: Vec<String>,
    /// The program that was started as its uninstaller. `None` for an MSI product, which is
    /// removed by Windows Installer and names no program of its own.
    uninstaller: Option<String>,
}

/// The folder below the user's profile that holds programs installed for that user alone.
const USER_PROGRAMS: [&str; 3] = ["AppData", "Local", "Programs"];

/// The names of a path `X:\a\b` as [`command::look_path`] writes it: the drive first.
fn parts(path: &str) -> Vec<String> {
    path.split('\\')
        .filter(|part| !part.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The names of `path` after `base`, when `path` lies in `base` and is not `base` itself.
/// Compared name by name without letter case, as Windows does.
fn below<'a>(path: &'a [String], base: &[String]) -> Option<&'a [String]> {
    (path.len() > base.len() && path[..base.len()] == *base).then(|| &path[base.len()..])
}

/// Whether two folders are the same, or one lies in the other. By their text.
fn overlap(a: &[String], b: &[String]) -> bool {
    let shared = a.len().min(b.len());
    a[..shared] == b[..shared]
}

/// For whom Windows Installer itself has an MSI product whose entry lies in the list of the
/// machine. Windows Installer writes the entry of a product for one user there too, so the
/// place of the entry (`Scope::Machine`) does not say it.
///
/// **This is a fact for the wording and for the offer. It is not a second scope.** The rules
/// about rights go by the place of the entry and never read it: whether the uninstaller may
/// ask for rights by itself, the rule that nothing of the current user's own list is run
/// while SpiderCleaner is elevated, and the rule about an entry of the current user under the
/// product code of a product of the machine. So it cannot change what is started, and it can
/// only take an application out of the offer, never put one in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum MsiOwner {
    /// Windows Installer did not say, or its records disagree, or nobody asked. Everything
    /// stays as the place of the entry says: the cautious side.
    #[default]
    Unknown,
    /// For all users. The same as `Unknown` in every effect.
    Machine,
    /// For the user SpiderCleaner runs as, and not for all.
    ThisUser {
        /// Installed with the rights of the system through an administrator's policy. What
        /// its removal asks for is not known here, so the hint about rights stays.
        managed: bool,
    },
    /// Neither for all users nor for this one: it belongs to another user of the computer, or
    /// its record is left over. Windows Installer would answer 1605 to `msiexec /x`.
    NotThisUser,
}

impl MsiOwner {
    /// Reads the answer of Windows Installer. Exactly one instance is an answer, none is an
    /// answer, and everything else (an error, or the product for the machine and for the
    /// user at once) is "unknown".
    fn of(answer: &Result<Vec<MsiInstance>, QueryError>) -> Self {
        match answer.as_deref() {
            Ok([]) => MsiOwner::NotThisUser,
            Ok([MsiInstance::Machine]) => MsiOwner::Machine,
            Ok([MsiInstance::UserUnmanaged]) => MsiOwner::ThisUser { managed: false },
            Ok([MsiInstance::UserManaged]) => MsiOwner::ThisUser { managed: true },
            Ok(_) | Err(_) => MsiOwner::Unknown,
        }
    }

    /// What the window is told, where it differs from the place of the entry.
    fn installed_for(self) -> Option<InstalledFor> {
        match self {
            MsiOwner::Unknown | MsiOwner::Machine => None,
            MsiOwner::ThisUser { .. } => Some(InstalledFor::ThisUser),
            MsiOwner::NotThisUser => Some(InstalledFor::NotThisUser),
        }
    }
}

/// What one reading knows beyond the entry it looks at.
#[derive(Debug, Clone, Default)]
struct Context {
    /// SpiderCleaner itself runs with administrator rights, or that could not be found out.
    elevated: bool,
    /// The key names of every entry of the machine, in both views, hidden ones too, in lower
    /// case. A product code that is in here names a product for all users.
    machine_keys: BTreeSet<String>,
    /// What Windows Installer said about each shown MSI product of the machine's list, by its
    /// product code in lower case. A code that is not in here was not asked about.
    msi_owners: BTreeMap<String, MsiOwner>,
}

impl Context {
    fn of(entries: &[RawEntry], elevated: bool, system: &dyn WinSystem) -> Self {
        Self {
            elevated,
            machine_keys: entries
                .iter()
                .filter(|e| e.key.hive != Hive::CurrentUser)
                .map(|e| e.key.name.to_ascii_lowercase())
                .collect(),
            msi_owners: entries
                .iter()
                .filter(|e| e.key.hive != Hive::CurrentUser && is_msi(e) && !hidden(e))
                .map(|e| {
                    (
                        e.key.name.to_ascii_lowercase(),
                        MsiOwner::of(&system.msi_instances(&e.key.name)),
                    )
                })
                .collect(),
        }
    }

    /// `Unknown` for a product nobody asked about.
    fn msi_owner(&self, product_code: &str) -> MsiOwner {
        self.msi_owners
            .get(&product_code.to_ascii_lowercase())
            .copied()
            .unwrap_or_default()
    }
}

/// What the registry itself marks as not for the list: parts of the system, parts of another
/// entry and updates.
fn hidden(entry: &RawEntry) -> bool {
    entry.system_component
        || has_text(entry.parent_key_name.as_deref())
        || has_text(entry.release_type.as_deref())
}

/// An MSI product: the entry says so and its key name is a product code.
fn is_msi(entry: &RawEntry) -> bool {
    entry.windows_installer && command::is_product_code(&entry.key.name)
}

/// One application of the list with everything the logic worked out about it.
#[derive(Debug, Clone)]
struct Listed {
    record: AppRecord,
    /// The registry key behind it. `None` for an MSIX package.
    entry: Option<EntryKey>,
    read_only: Vec<ReadOnlyReason>,
    /// What an uninstall would start. `None` when it is read-only.
    launch: Option<Launch>,
    /// `InstallLocation` as the entry wrote it, for showing.
    location: Option<String>,
    /// The file that holds the application's icon and the number of the icon in it. Only
    /// ever read for the picture. `None`: shown without a picture.
    icon: Option<(String, i32)>,
    /// The size the entry states for its program. `None`: not known.
    size: Option<AppSize>,
    look: LookPath,
    /// For an MSI product of the machine's list: for whom Windows Installer has it. `Unknown`
    /// for everything else. Read for the wording only.
    msi_owner: MsiOwner,
}

impl Listed {
    fn method(&self) -> Option<UninstallMethod> {
        if !self.read_only.is_empty() {
            return None;
        }
        match self.launch {
            Some(Launch::Msi { .. }) => Some(UninstallMethod::WindowsMsi),
            Some(Launch::Program { .. }) => Some(UninstallMethod::WindowsUninstaller),
            None => None,
        }
    }

    /// What the person is told to expect. An MSI product that Windows Installer has for this
    /// user alone, installed with the user's own rights, is removed with those rights: no
    /// hint. Everything else in the machine's list keeps the hint, also when Windows
    /// Installer did not say. Wording only: what a start may ask for goes by the place of
    /// the entry.
    fn elevation(&self) -> Elevation {
        match (self.record.key.scope, self.msi_owner) {
            (Scope::CurrentUser, _) | (Scope::Machine, MsiOwner::ThisUser { managed: false }) => {
                Elevation::None
            }
            (Scope::Machine, _) => Elevation::UninstallerMayAsk,
        }
    }

    /// What a confirmation shows, and what the run compares. `None` when nothing may start.
    fn shown(&self) -> Option<Shown> {
        Some(Shown {
            launch: self.launch.clone()?,
            elevation: self.elevation(),
            installed_for: self.record.installed_for,
        })
    }
}

struct Reading {
    apps: Vec<Listed>,
    complete: bool,
}

/// Text from the registry in a form that can be shown: no control character, no white space
/// around it, not endless. `None` when nothing is left.
fn shown(text: Option<&str>) -> Option<String> {
    let cleaned: String = text?
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let cleaned: String = cleaned.trim().chars().take(MAX_SHOWN_CHARS).collect();
    let cleaned = cleaned.trim_end().to_owned();
    (!cleaned.is_empty()).then_some(cleaned)
}

fn has_text(text: Option<&str>) -> bool {
    text.is_some_and(|t| !t.trim().is_empty())
}

fn push_once<T: PartialEq>(list: &mut Vec<T>, value: T) {
    if !list.contains(&value) {
        list.push(value);
    }
}

fn message(text: String) -> String {
    text.chars().take(MAX_MESSAGE_CHARS).collect()
}

/// Reads one visible entry into an application. `None` for an entry that is not shown, and
/// `Err(())` for one that cannot be named, which makes the list incomplete.
fn listed_entry(entry: &RawEntry, context: &Context) -> Option<Result<Listed, ()>> {
    // What the registry itself marks as not for the list, and entries without a name.
    if hidden(entry) {
        return None;
    }
    let name = shown(entry.display_name.as_deref())?;
    let is_msi = is_msi(entry);
    let (source, id) = if is_msi {
        (InstallSource::Msi, entry.key.name.clone())
    } else if entry.key.hive == Hive::LocalMachine32 {
        (
            InstallSource::UninstallEntry,
            format!("{WOW64_PREFIX}{}", entry.key.name),
        )
    } else {
        (InstallSource::UninstallEntry, entry.key.name.clone())
    };
    let scope = match entry.key.hive {
        Hive::LocalMachine64 | Hive::LocalMachine32 => Scope::Machine,
        Hive::CurrentUser => Scope::CurrentUser,
    };
    let Ok(id) = AppId::new(id) else {
        return Some(Err(()));
    };
    // Only asked for a product whose entry lies in the machine's list. An entry of the
    // current user is text that any program of that user can write: what Windows Installer
    // says about its code changes nothing for it.
    let msi_owner = if is_msi && scope == Scope::Machine {
        context.msi_owner(&entry.key.name)
    } else {
        MsiOwner::Unknown
    };
    let publisher = shown(entry.publisher.as_deref());
    let mut read_only: Vec<ReadOnlyReason> = denied(
        &[SELF_RULES, WINDOWS_RULES],
        &entry.key.name,
        &name,
        publisher.as_deref(),
    )
    .into_iter()
    .map(ReadOnlyReason::Denied)
    .collect();
    let launch = if is_msi
        && scope == Scope::CurrentUser
        && context
            .machine_keys
            .contains(&entry.key.name.to_ascii_lowercase())
    {
        // An entry of the current user under the product code of a product for all users.
        // Windows Installer would remove that product, whatever this entry is called, and it
        // would ask for administrator rights by itself. Any program of the user can write
        // such an entry, so it is never run.
        read_only.push(ReadOnlyReason::UnsafeUninstallCommand);
        None
    } else if is_msi {
        // An MSI product is always removed by its product code, whatever its string says.
        Some(Launch::Msi {
            product_code: entry.key.name.clone(),
        })
    } else {
        match entry.uninstall_string.as_deref() {
            None => {
                read_only.push(ReadOnlyReason::NoUninstaller);
                None
            }
            Some(text) => match command::parse_uninstall_string(text) {
                // An entry that is no MSI product itself and hands its removal to Windows
                // Installer by a product code. Which product that code names is not what
                // this entry says: its name, its publisher, its scope and the deny list would
                // all be checked against the wrong thing. It is listed only. If Windows lists
                // the product itself, that entry is the one to uninstall.
                Ok(Launch::Msi { .. }) => {
                    read_only.push(ReadOnlyReason::UnsafeUninstallCommand);
                    None
                }
                Ok(launch) => Some(launch),
                Err(CommandRefusal::Empty) => {
                    read_only.push(ReadOnlyReason::NoUninstaller);
                    None
                }
                Err(_) => {
                    read_only.push(ReadOnlyReason::UnsafeUninstallCommand);
                    None
                }
            },
        }
    };
    // Windows Installer has this product neither for all users nor for this one. Its entry is
    // in the machine's list all the same, where every user sees it. `msiexec /x` would answer
    // "unknown product" (1605), so it is listed only.
    if msi_owner == MsiOwner::NotThisUser {
        read_only.push(ReadOnlyReason::NotInstalledForThisUser);
    }
    // A program SpiderCleaner starts gets SpiderCleaner's own rights. An entry of the current
    // user is text that any program of that user can write, so while SpiderCleaner runs with
    // administrator rights no such entry is run. This goes by the place of the entry, never
    // by what Windows Installer says about the product.
    if scope == Scope::CurrentUser && context.elevated {
        read_only.push(ReadOnlyReason::ElevatedProcess);
    }
    // The picture: the file `DisplayIcon` names, else the uninstaller's own program. An MSI
    // product names no program of its own, so without `DisplayIcon` it has no picture. This
    // is asked before the reasons above take the launch away: an application that is only
    // listed is shown with its picture too, and a picture starts nothing.
    let icon = entry
        .display_icon
        .as_deref()
        .and_then(command::icon_source)
        .or_else(|| match &launch {
            Some(Launch::Program { program, .. }) => {
                command::icon_source(&format!("\"{program}\""))
            }
            Some(Launch::Msi { .. }) | None => None,
        });
    let launch = if read_only.is_empty() { launch } else { None };
    let mut blockers = Vec::new();
    for reason in &read_only {
        push_once(&mut blockers, reason.block_reason());
    }
    Some(Ok(Listed {
        record: AppRecord {
            key: AppKey { source, scope, id },
            name,
            version: shown(entry.display_version.as_deref()),
            publisher,
            blockers,
            installed_for: msi_owner.installed_for(),
            installed: entry
                .install_date
                .as_deref()
                .and_then(InstalledWhen::from_yyyymmdd),
        },
        entry: Some(entry.key.clone()),
        read_only,
        launch,
        location: shown(entry.install_location.as_deref()),
        icon,
        size: stated_size(entry.estimated_size_kib),
        look: command::look_path(entry.install_location.as_deref()),
        msi_owner,
    }))
}

/// `EstimatedSize` of an entry, in kibibytes, as a size in bytes. Nothing and all bits set are
/// what installers write when they do not know: both mean "not known", never a number.
fn stated_size(kib: Option<u32>) -> Option<AppSize> {
    match kib {
        None | Some(0 | u32::MAX) => None,
        Some(kib) => Some(AppSize {
            bytes: u64::from(kib) * 1024,
            // The installer's own statement about the whole program. Nothing was measured.
            complete: true,
        }),
    }
}

/// Reads one MSIX package into an application that is listed and never offered.
fn listed_package(package: &MsixPackage) -> Option<Result<Listed, ()>> {
    if package.framework || package.non_removable {
        return None;
    }
    let Ok(id) = AppId::new(package.family_name.clone()) else {
        return Some(Err(()));
    };
    let name =
        shown(package.display_name.as_deref()).unwrap_or_else(|| package.family_name.clone());
    let publisher = shown(package.publisher.as_deref());
    let mut read_only: Vec<ReadOnlyReason> = denied(
        &[SELF_RULES, WINDOWS_RULES],
        &package.family_name,
        &name,
        publisher.as_deref(),
    )
    .into_iter()
    .map(ReadOnlyReason::Denied)
    .collect();
    read_only.push(ReadOnlyReason::Msix);
    let mut blockers = Vec::new();
    for reason in &read_only {
        push_once(&mut blockers, reason.block_reason());
    }
    Some(Ok(Listed {
        record: AppRecord {
            key: AppKey {
                source: InstallSource::Msix,
                scope: Scope::CurrentUser,
                id,
            },
            name,
            version: shown(package.version.as_deref()),
            publisher,
            blockers,
            installed_for: None,
            installed: None,
        },
        entry: None,
        read_only,
        launch: None,
        location: None,
        icon: None,
        // A package has no uninstall entry, so nothing states its size.
        size: None,
        look: LookPath::None,
        msi_owner: MsiOwner::Unknown,
    }))
}

impl WindowsAdapter {
    /// `home` is the user's profile folder inside `profile`: empty for a real root.
    pub fn new(
        profile: Arc<FsRoot>,
        home: RelPath,
        system: Arc<dyn WinSystem>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            profile,
            home,
            system,
            clock,
            generation: AtomicU64::new(0),
            limits: WaitLimits::STANDARD,
            prepared: Mutex::new(HashMap::new()),
            recorded: Mutex::new(HashMap::new()),
            icons: Mutex::new(HashMap::new()),
            sizes: Mutex::new(HashMap::new()),
        }
    }

    /// The recorded install folder of an application that is gone, if it is worth a word.
    ///
    /// It can be chosen later only when all of this holds, and each point is checked again
    /// every time this is asked:
    ///
    /// - the entry named it as `InstallLocation` when its uninstaller was started, as a full
    ///   path on a drive without a variable, `.` or `..`;
    /// - it lies below `AppData\Local\Programs` of the user's profile, and is not that
    ///   folder itself. So it is never a drive, the folder of Windows, the profile or a
    ///   folder for all users;
    /// - the entry's own uninstaller, the program that was started, lay inside that folder.
    ///   An entry of the current user is text that any program of the user can write, and
    ///   `InstallLocation` alone could name the folder of something else. An entry whose
    ///   uninstaller lies elsewhere, and an MSI product, keep their folder shown and not
    ///   selectable;
    /// - no entry that is installed now, hidden ones included, has anything to do with the
    ///   folder (`another_entry_claims`): its `InstallLocation` is the folder, one inside it
    ///   or one around it, or its uninstaller, its icon or another program it names lies in
    ///   the folder. Compared by the text and by what the folders are on the disk, through
    ///   short names, links and junctions, also above the profile. What cannot be read counts
    ///   as "another one does".
    ///
    /// **What this still cannot see:** an installed program that names no path at all in its
    /// entry (an MSI product without `InstallLocation` and without an icon), or whose entry
    /// names only files in another place while it keeps more files here.
    ///
    /// That it is a real folder and no link is checked by the engine, which reaches it by
    /// handle from the profile, one name at a time.
    ///
    /// A folder anywhere else is only named, with the reason, and only while it holds
    /// something: for all users below `Program Files` (it needs administrator rights, and
    /// SpiderCleaner never asks for them), or in another place.
    fn recorded_dir(&self, record: &Record) -> Option<RecordedDir> {
        let LookPath::Folder(text) = &record.look else {
            return None;
        };
        let path = parts(text);
        let profile = parts(&self.profile.display_path(&self.home).to_string_lossy());
        let mut user_programs = profile.clone();
        user_programs.extend(USER_PROGRAMS.iter().map(|name| name.to_lowercase()));
        let Some(rest) = below(&path, &user_programs) else {
            // Outside the one place that can be cleaned. Told only while something is there,
            // and never for a folder that cannot be "the folder of one application": the
            // folder of the user's programs or a folder around it (the profile is one), a
            // folder directly on a drive (`C:\Windows`), and the folders for all users
            // themselves.
            let program_files: Vec<Vec<String>> = self
                .system
                .program_files_dirs()
                .iter()
                .map(|dir| parts(dir))
                .collect();
            if overlap(&path, &user_programs) && path.len() <= user_programs.len()
                || path.len() < 3
                || program_files.contains(&path)
                || self.system.dir_state(text) != DirState::NotEmpty
            {
                return None;
            }
            let for_all_users = program_files.iter().any(|dir| below(&path, dir).is_some());
            return Some(RecordedDir::Outside(OutsideLeftover {
                display_path: text.clone(),
                reason: if for_all_users {
                    OutsideReason::NeedsAdministrator
                } else {
                    OutsideReason::OtherLocation
                },
            }));
        };
        // The same folder as a path below the root. The names are taken as the entry wrote
        // them. Whether they lead anywhere is for the engine to find out, by handle.
        let written: Vec<&str> = text.split('\\').filter(|part| !part.is_empty()).collect();
        let tail = &written[written.len() - rest.len()..];
        let mut rel = self.home.clone();
        for name in USER_PROGRAMS.iter().copied().chain(tail.iter().copied()) {
            rel = rel.join(name).ok()?;
        }
        // The entry's own uninstaller must have lain in the folder it named.
        let own = record
            .uninstaller
            .as_deref()
            .is_some_and(|program| below(&parts(program), &path).is_some());
        // The end of the folder's path as any text would have to write it, whatever it
        // calls the folders above: `\programs\vendor\app`.
        let needle = format!("\\{}", path[user_programs.len() - 1..].join("\\"));
        let other_owner = !own || self.another_entry_claims(text, &path, &rel, &needle);
        Some(RecordedDir::Below {
            path: rel,
            other_owner,
        })
    }

    /// Whether an entry that is installed now has anything to do with the folder `text` (the
    /// same folder as `path` in names and as `rel` below the root). True when that cannot be
    /// found out.
    ///
    /// What counts, for every entry, hidden ones included:
    ///
    /// 1. Its `InstallLocation` is the folder, one inside it or one around it.
    /// 2. A file it names lies in the folder: the program of its `UninstallString`, and the
    ///    files of `DisplayIcon`, `QuietUninstallString` and `ModifyPath`. Most entries of a
    ///    real Windows name no `InstallLocation` at all, so this is what protects them.
    /// 3. Any of those values holds the end of the folder's path as text (`needle`), also
    ///    behind a variable or inside an argument.
    ///
    /// 1 and 2 are asked by the text and by what the folders are on the disk
    /// ([`WinSystem::folder_chain`]): a short name (`LUMAVA~1`), a junction or a link is the
    /// same folder under another text, below the profile and above it
    /// (`C:\Documents and Settings` is a junction to `C:\Users` on every Windows).
    fn another_entry_claims(
        &self,
        text: &str,
        path: &[String],
        rel: &RelPath,
        needle: &str,
    ) -> bool {
        let Ok(entries) = self.system.uninstall_entries() else {
            return true;
        };
        // Our folder, by handle from the root and by its path. Both must be the same folder,
        // or nobody knows which one the entries are compared with.
        let Ok(by_handle) = self.profile.identities_on_path(rel) else {
            return true;
        };
        let PathLook::Found {
            chain: by_path,
            whole: true,
        } = self.system.folder_chain(text)
        else {
            return true;
        };
        let (Some(ours), Some(same)) = (by_handle.last().copied(), by_path.last()) else {
            return true;
        };
        if ours != *same {
            return true;
        }
        // Each folder is asked once, however many entries name it.
        let mut asked: BTreeMap<String, PathLook> = BTreeMap::new();
        let mut look = |folder: &str| -> PathLook {
            asked
                .entry(folder.to_lowercase())
                .or_insert_with(|| self.system.folder_chain(folder))
                .clone()
        };
        for entry in &entries {
            match command::look_path(entry.install_location.as_deref()) {
                LookPath::None => {}
                // An install folder that cannot be read as a path could be anywhere.
                LookPath::Unusable => return true,
                LookPath::Folder(other) => {
                    if overlap(path, &parts(&other)) {
                        return true;
                    }
                    match look(&other) {
                        PathLook::Unknown => return true,
                        PathLook::Found { chain, whole } => {
                            // Ours is the other folder or lies on the way to it.
                            if chain.contains(&ours) {
                                return true;
                            }
                            // The other folder is there and ours lies in it.
                            if whole && chain.last().is_some_and(|last| by_path.contains(last)) {
                                return true;
                            }
                        }
                    }
                }
            }
            let values = entry
                .uninstall_string
                .iter()
                .chain(entry.other_paths.iter());
            for value in values {
                if command::text_names_folder(value, needle) {
                    return true;
                }
                let Some(file) = command::named_file(value) else {
                    continue;
                };
                let file_parts = parts(&file);
                if below(&file_parts, path).is_some() {
                    return true;
                }
                // The folder the file lies in. A file directly on a drive lies in no folder
                // that could be ours.
                let Some((folder, _)) = file.rsplit_once('\\') else {
                    continue;
                };
                if file_parts.len() < 3 {
                    continue;
                }
                match look(folder) {
                    PathLook::Unknown => return true,
                    PathLook::Found { chain, .. } => {
                        if chain.contains(&ours) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// The same adapter with other waiting times. For tests, which do not want to count to
    /// 30 minutes.
    pub fn with_limits(mut self, limits: WaitLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Reads everything again. An error of the registry is an error here: a list without the
    /// registry would be an empty list, and that would say "nothing is installed".
    fn read(&self) -> Result<Reading, QueryError> {
        let entries = self.system.uninstall_entries()?;
        // "Cannot say" counts as elevated: nothing of the current user is run then.
        let elevated = !matches!(self.system.is_elevated(), Ok(false));
        let context = Context::of(&entries, elevated, self.system.as_ref());
        let mut complete = true;
        let mut by_key: BTreeMap<AppKey, Listed> = BTreeMap::new();
        let mut add = |found: Option<Result<Listed, ()>>, complete: &mut bool| match found {
            None => {}
            Some(Err(())) => *complete = false,
            Some(Ok(listed)) => {
                if let Some(first) = by_key.get_mut(&listed.record.key) {
                    // The same source, scope and identifier twice: which copy is meant cannot
                    // be told, so the one record that stands for both is read-only.
                    push_once(&mut first.read_only, ReadOnlyReason::Duplicate);
                    push_once(
                        &mut first.record.blockers,
                        ReadOnlyReason::Duplicate.block_reason(),
                    );
                } else {
                    by_key.insert(listed.record.key.clone(), listed);
                }
            }
        };
        for entry in &entries {
            add(listed_entry(entry, &context), &mut complete);
        }
        match self.system.msix_packages() {
            Ok(packages) => {
                for package in &packages {
                    add(listed_package(package), &mut complete);
                }
            }
            // An answer: this build or this machine has no list of MSIX packages.
            Err(QueryError::NotPresent) => {}
            Err(_) => complete = false,
        }
        Ok(Reading {
            apps: by_key.into_values().collect(),
            complete,
        })
    }

    fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn find(&self, app: &AppKey) -> Result<Listed, PlatformError> {
        self.read()?
            .apps
            .into_iter()
            .find(|listed| &listed.record.key == app)
            .ok_or(PlatformError::NotFound)
    }

    fn check_permit(&self, permit: &MutationPermit) -> Result<(), PlatformError> {
        match (self.profile.mode(), permit.scope()) {
            (RootMode::Sandbox, PermitScope::Sandbox)
            | (RootMode::Real, PermitScope::RealRoots) => Ok(()),
            (RootMode::Sandbox, PermitScope::RealRoots)
            | (RootMode::Real, PermitScope::Sandbox) => Err(PlatformError::PermitMismatch),
        }
    }

    /// Waits for a started uninstaller and says how it went. See `WaitLimits`.
    fn wait_and_judge(
        &self,
        mut running: Box<dyn RunningUninstall>,
        entry: &EntryKey,
        look: &LookPath,
        cancel: &CancelToken,
    ) -> NativeOutcome {
        let limits = self.limits;
        let poll_ms = limits.poll_ms.max(1);
        let mut elapsed: u64 = 0;
        // The first program's exit code, whether everything was watched, and when it ended.
        let mut ended: Option<(Option<i32>, bool, u64)> = None;
        let mut gone_since: Option<u64> = None;
        let mut wait_stopped = false;
        let (exists, dir) = loop {
            if ended.is_none()
                && let RunState::Ended {
                    exit_code,
                    saw_everything,
                } = running.poll()
            {
                ended = Some((exit_code, saw_everything, elapsed));
            }
            let exists = self.system.entry_exists(entry);
            match exists {
                Ok(false) => {
                    gone_since.get_or_insert(elapsed);
                }
                Ok(true) | Err(_) => gone_since = None,
            }
            let dir = match (look, gone_since) {
                (LookPath::Folder(path), Some(_)) => Some(self.system.dir_state(path)),
                _ => None,
            };
            let done = match (ended, gone_since) {
                // Ended and gone. Files may still be on their way out for a moment.
                (Some((_, _, ended_at)), Some(gone_at)) => {
                    dir != Some(DirState::NotEmpty)
                        || elapsed.saturating_sub(ended_at.max(gone_at)) >= limits.settle_ms
                }
                // Ended and still listed. If the first program said it failed, nothing more
                // will happen. If it ended well and everything it started was watched and has
                // ended too, it may have handed the work to a program that was already
                // running: that gets a longer, separate time. If only the first program
                // could be watched and it ended well, a copy of it may still be at work, and
                // only the whole limit ends the wait.
                (Some((exit_code, saw_everything, ended_at)), None) => {
                    let since = elapsed.saturating_sub(ended_at);
                    if ended_with_an_error(exit_code) {
                        since >= limits.settle_ms
                    } else {
                        saw_everything && since >= limits.settle_ms.max(limits.handoff_ms)
                    }
                }
                // Gone and still running: the uninstaller may be removing files, or showing
                // its last window until someone closes it. It gets a moment to end.
                (None, Some(gone_at)) => elapsed.saturating_sub(gone_at) >= limits.settle_ms,
                (None, None) => false,
            };
            if done || elapsed >= limits.limit_ms {
                break (exists, dir);
            }
            if cancel.is_cancelled() {
                // The wait ends. The uninstaller is not stopped.
                wait_stopped = true;
                break (exists, dir);
            }
            self.system.sleep_ms(poll_ms);
            elapsed = elapsed.saturating_add(poll_ms);
        };

        let exit_code = ended.and_then(|(code, _, _)| code);
        let exists = match exists {
            Ok(exists) => exists,
            Err(e) => {
                return NativeOutcome::Failed {
                    exit_code,
                    message: message(format!(
                        "The registry could not be read after the uninstaller ran ({e}). Not verified."
                    )),
                };
            }
        };
        if matches!(
            exit_code,
            Some(EXIT_RESTART_REQUIRED | EXIT_RESTART_STARTED)
        ) {
            return NativeOutcome::NeedsRestart;
        }
        // The entry is gone. The entry is the system's own record of the application, so that
        // it is gone is what "removed" means on Windows, and the window says so. A folder the
        // entry named got the settle time to go away. If it still holds something, it is not
        // a reason to call the uninstall failed: it is what the application left behind, and
        // the leftover scan shows it (`recorded_traces`). A folder that cannot be read at all
        // is another matter: then nobody knows, and the answer says so.
        if !exists {
            return match (look, dir) {
                (LookPath::None, _)
                | (
                    LookPath::Folder(_),
                    Some(DirState::Gone | DirState::Empty | DirState::NotEmpty),
                ) => NativeOutcome::Succeeded,
                (LookPath::Folder(path), _) => NativeOutcome::Failed {
                    exit_code,
                    message: message(format!(
                        "The uninstaller removed its entry, and {path} could not be read. Not verified as removed."
                    )),
                },
                (LookPath::Unusable, _) => NativeOutcome::Failed {
                    exit_code,
                    message: "The uninstaller removed its entry. The entry named an install folder that cannot be checked. Not verified as removed.".to_owned(),
                },
            };
        }
        if exit_code == Some(EXIT_USER_CANCELLED) {
            return NativeOutcome::Cancelled;
        }
        match ended {
            None if wait_stopped => NativeOutcome::Failed {
                exit_code: None,
                message: "The wait was stopped. The uninstaller was not stopped and may still be running. Not verified.".to_owned(),
            },
            None => NativeOutcome::Failed {
                exit_code: None,
                message: message(format!(
                    "The uninstaller was still running after {} minutes. It was not stopped. Not verified.",
                    limits.limit_ms / 60_000
                )),
            },
            Some((code, saw_everything, _)) => {
                let how = match code {
                    Some(code) => format!("The uninstaller ended with code {code}"),
                    None => "The uninstaller ended".to_owned(),
                };
                let hint = if ended_with_an_error(code) {
                    "It may have been cancelled."
                } else if saw_everything {
                    "It may have been cancelled, or it handed the work to another program. \
                     Look again later."
                } else {
                    "A part of it may still be running."
                };
                let stopped = if wait_stopped {
                    " The wait was stopped."
                } else {
                    ""
                };
                NativeOutcome::Failed {
                    exit_code: code,
                    message: message(format!(
                        "{how}, and the application is still in the list. {hint}{stopped}"
                    )),
                }
            }
        }
    }
}

/// True for an exit code that is not zero. No exit code at all says nothing, and is not an
/// error.
fn ended_with_an_error(exit_code: Option<i32>) -> bool {
    exit_code.is_some_and(|code| code != 0)
}

impl PlatformAdapter for WindowsAdapter {
    fn kind(&self) -> AdapterKind {
        AdapterKind::System
    }

    fn platform(&self) -> Platform {
        Platform::Windows
    }

    fn root(&self) -> &Arc<FsRoot> {
        &self.profile
    }

    fn home(&self) -> &RelPath {
        &self.home
    }

    fn inventory(&self) -> Result<Inventory, PlatformError> {
        let generation = self.next_generation();
        let taken_at_ms = self.clock.now_unix_ms();
        let reading = self.read();
        // Where the icons are, as this reading says. An application that is not in the list
        // any more has no picture, and a list that could not be read has none at all.
        let icons = reading.as_ref().map_or_else(
            |_| HashMap::new(),
            |reading| {
                reading
                    .apps
                    .iter()
                    .filter_map(|l| Some((l.record.key.clone(), l.icon.clone()?)))
                    .collect()
            },
        );
        *self
            .icons
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = icons;
        // The sizes the entries state, by the same rule: only what this reading lists.
        let sizes = reading.as_ref().map_or_else(
            |_| HashMap::new(),
            |reading| {
                reading
                    .apps
                    .iter()
                    .filter_map(|l| Some((l.record.key.clone(), l.size?)))
                    .collect()
            },
        );
        *self
            .sizes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = sizes;
        match reading {
            Ok(reading) => Ok(Inventory {
                generation,
                taken_at_ms,
                complete: reading.complete,
                apps: reading.apps.into_iter().map(|l| l.record).collect(),
            }),
            Err(QueryError::NotImplemented) => Err(PlatformError::NotImplemented),
            // The registry could not be read. That is not "nothing is installed": the list
            // is empty and says that it proves nothing.
            Err(_) => Ok(Inventory {
                generation,
                taken_at_ms,
                complete: false,
                apps: Vec::new(),
            }),
        }
    }

    /// The application's own picture, from the file the last `inventory` found for it. It
    /// reads only that one file, never the registry, and it changes nothing. No picture is
    /// an answer and never an error: the application is then shown without one.
    fn icon(&self, app: &AppKey) -> Result<Option<AppIcon>, PlatformError> {
        let place = self
            .icons
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(app)
            .cloned();
        let Some((path, index)) = place else {
            return Ok(None);
        };
        Ok(self
            .system
            .icon_rgba(&path, index, ICON_PIXELS)
            .and_then(|(width, height, rgba)| AppIcon::from_rgba(width, height, &rgba)))
    }

    /// The size the application's uninstall entry states (`EstimatedSize`), as the last
    /// `inventory` read it. It reads nothing, measures no folder and changes nothing. The
    /// number is the installer's own statement, written at the install: it can be rough or
    /// out of date, and it is given as complete because nothing was left out by this
    /// adapter. An entry without the value, with 0 or with all bits set, an MSIX package and
    /// an application the last list did not have: `None`, which is shown as "not known".
    fn size(&self, app: &AppKey) -> Result<Option<AppSize>, PlatformError> {
        Ok(self
            .sizes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(app)
            .copied())
    }

    fn preflight(&self, app: &AppKey) -> Result<Preflight, PlatformError> {
        let listed = self.find(app)?;
        Ok(Preflight {
            blockers: listed.record.blockers.clone(),
            app: listed.record,
            inventory_generation: self.next_generation(),
        })
    }

    fn native_uninstall(
        &self,
        permit: &MutationPermit,
        app: &AppRecord,
        cancel: &CancelToken,
    ) -> Result<NativeOutcome, PlatformError> {
        self.check_permit(permit)?;
        if cancel.is_cancelled() {
            return Ok(NativeOutcome::Cancelled);
        }
        // The list is read again here. What the handed record says about blockers is not
        // trusted: only what the registry says now counts.
        let listed = self.find(&app.key)?;
        if let Some(reason) = listed.read_only.first() {
            return Err(PlatformError::Blocked(reason.block_reason()));
        }
        let (Some(launch), Some(entry)) = (&listed.launch, &listed.entry) else {
            return Err(PlatformError::Blocked(BlockReason::UnsupportedSource));
        };
        // Only what was shown and confirmed is started. The answer of `prepare_uninstall` is
        // used once, is good for as long as a plan lives, and must be what the system says
        // now: an entry whose command changed since is not run, and neither is a product
        // that Windows Installer now has for someone else than the confirmation named.
        let kept = self
            .prepared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&app.key);
        let (shown, made_at_ms) = kept.ok_or(PlatformError::NotPrepared)?;
        if self.clock.now_unix_ms().saturating_sub(made_at_ms) > PLAN_TTL_MS {
            return Err(PlatformError::NotPrepared);
        }
        if Some(&shown) != listed.shown().as_ref() {
            return Err(PlatformError::PreviewChanged);
        }
        // An entry of the machine may let its uninstaller ask for administrator rights. An
        // entry of the current user may not. This goes by the place of the entry alone. For
        // whom Windows Installer has a product is not read here.
        let may_ask_for_rights = listed.record.key.scope == Scope::Machine;
        // What the entry says about itself now, before anything is started: afterwards the
        // entry is gone and nobody can ask it.
        let names = [Some(&listed.record.name), listed.record.publisher.as_ref()]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        self.recorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                app.key.clone(),
                Record {
                    look: listed.look.clone(),
                    names,
                    uninstaller: match launch {
                        Launch::Program { program, .. } => Some(program.clone()),
                        Launch::Msi { .. } => None,
                    },
                },
            );
        let running = match self
            .system
            .launch(permit, launch, may_ask_for_rights, cancel)
        {
            Ok(running) => running,
            Err(LaunchError::Cancelled) => return Ok(NativeOutcome::Cancelled),
            Err(LaunchError::PermitMismatch) => return Err(PlatformError::PermitMismatch),
            Err(LaunchError::NotImplemented) => return Err(PlatformError::NotImplemented),
            Err(e) => {
                let exit_code = match e {
                    LaunchError::Os(code) => i32::try_from(code).ok(),
                    _ => None,
                };
                return Ok(NativeOutcome::Failed {
                    exit_code,
                    message: message(format!("Nothing was started: {e}.")),
                });
            }
        };
        Ok(self.wait_and_judge(running, entry, &listed.look, cancel))
    }

    fn detail(&self, app: &AppKey) -> Result<AppDetail, PlatformError> {
        let listed = self.find(app)?;
        Ok(AppDetail {
            method: listed.method(),
            key: listed.record.key,
            read_only: listed.read_only,
            location: listed.location,
        })
    }

    fn prepare_uninstall(
        &self,
        app: &AppKey,
        options: &UninstallOptions,
    ) -> Result<UninstallPreview, PlatformError> {
        // An older answer for this application never outlives a new question.
        self.prepared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(app);
        let listed = self.find(app)?;
        if let Some(reason) = listed.read_only.first() {
            return Err(PlatformError::Blocked(reason.block_reason()));
        }
        let method = listed
            .method()
            .ok_or(PlatformError::Blocked(BlockReason::UnsupportedSource))?;
        let shown = listed
            .shown()
            .ok_or(PlatformError::Blocked(BlockReason::UnsupportedSource))?;
        let command = command::shown_command(&shown.launch);
        let elevation = shown.elevation;
        self.prepared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(app.clone(), (shown, self.clock.now_unix_ms()));
        Ok(UninstallPreview {
            app: listed.record.key.clone(),
            method,
            options: *options,
            // Windows cannot say beforehand what an uninstaller will remove. The one thing
            // known is which application's uninstaller is started.
            removes: vec![listed.record.name.clone()],
            elevation,
            installed_for: listed.record.installed_for,
            command: Some(command),
        })
    }

    fn access_gaps(&self) -> Vec<AccessGap> {
        Vec::new()
    }

    fn recorded_traces(&self, app: &AppKey) -> Result<RecordedTraces, PlatformError> {
        let record = self
            .recorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(app)
            .cloned();
        let Some(record) = record else {
            return Ok(RecordedTraces::default());
        };
        // An application that is listed again has no leftovers: it is installed.
        if self.read()?.apps.iter().any(|l| &l.record.key == app) {
            return Ok(RecordedTraces::default());
        }
        Ok(RecordedTraces {
            install_dir: self.recorded_dir(&record),
            names: record.names,
        })
    }
}

#[cfg(test)]
mod tests;
