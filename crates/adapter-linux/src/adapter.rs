//! The Linux logic: the list of applications from dpkg, Flatpak and snap, the simulation before
//! the removal of a package, the removal itself and the look afterwards. Plain code over
//! [`LinuxPorts`].
//!
//! The picture of an application is found by name: the `Icon=` of a package's desktop file, or
//! the ID of a Flatpak application. The names are remembered at every list, and
//! [`LinuxAdapter::icon`] asks `ports.icons` for the files `icons::candidates` names. A snap
//! has no picture in this step.
//!
//! The size of an application is what the same two lists say: the `Installed-Size` of a
//! package, the `size` column of flatpak. It is remembered at every list too, and
//! [`LinuxAdapter::size`] answers from that memory alone. A snap has no size.
//!
//! What this file never does: delete, move or write a file. The only changing steps are the two
//! commands built in [`LinuxAdapter::dpkg_command`] and [`LinuxAdapter::flatpak_command`], and
//! both go through `CommandRunner::act` with the permit.
//!
//! **apt answers, dpkg acts.** apt is asked, without rights, what a removal would take along.
//! The removal itself is `dpkg --remove` (or `--purge`) for the one package. dpkg cannot take
//! a second package along: when another package needs this one, it refuses and changes
//! nothing. So whatever happens to the system while the password prompt is open, the command
//! that runs as root removes the named package or nothing.

use crate::deny::{LINUX_RULES, SYSTEM_PRIORITIES};
use crate::icons;
use crate::parse::{self, DpkgRow, FlatpakRow};
use crate::ports::LinuxPorts;
use spidercleaner_core::{
    AppId, AppKey, AppRecord, BlockReason, CancelToken, Clock, InstallSource, InstalledWhen,
    Inventory, MutationPermit, NativeOutcome, PLAN_TTL_MS, PermitScope, Platform, Preflight,
    RelPath, Scope,
};
use spidercleaner_fsops::{FsError, FsRoot, RootMode};
use spidercleaner_platform::deny::{SELF_RULES, denied};
use spidercleaner_platform::{
    AccessGap, AdapterKind, AppDetail, AppIcon, AppSize, CommandEnd, CommandError, CommandOutput,
    CommandSpec, Elevation, ICON_MAX_BYTES, PlatformAdapter, PlatformError, QueryError,
    ReadOnlyReason, UninstallMethod, UninstallOptions, UninstallPreview,
};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The most bytes read of one desktop file.
const MAX_DESKTOP_FILE_BYTES: u64 = 256 * 1024;
/// How long a simulation may take. It reads the package lists and can be slow on a full system.
const SIMULATION_TIMEOUT_MS: u64 = 120_000;
/// The option that keeps the simulation from counting unused dependencies. dpkg, which does
/// the removal, never takes them.
const NO_AUTO_REMOVE: &str = "APT::Get::AutomaticRemove=false";
/// The option that makes a simulated `remove` a plain remove, whatever apt's settings say:
/// `dpkg --remove` keeps the settings of the package too.
const NO_PURGE: &str = "APT::Get::Purge=false";

/// The locale `flatpak` runs in. See [`LinuxAdapter::flatpak_spec`].
const FLATPAK_LOCALE: &str = "C.UTF-8";
/// What pkexec itself ends with. Its manual: 126 when the person dismissed the password prompt,
/// 127 when the authorization could not be obtained or an error occurred. Every other code is
/// the code of the program it started. dpkg ends with 0, 1 or 2 only.
const PKEXEC_DISMISSED: i32 = 126;
const PKEXEC_NOT_AUTHORIZED: i32 = 127;

/// How one listed application would be uninstalled, with what the command needs.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Deb {
        package: String,
        version: String,
        desktop_file: String,
    },
    Flatpak {
        reference: String,
        user: bool,
    },
    Snap,
}

struct Entry {
    record: AppRecord,
    /// Why it is read-only, from what the system says about it now. The remembered answer of
    /// an older simulation is not in here: it is only in the record's blockers, and every new
    /// preview or detail asks apt again.
    reasons: Vec<ReadOnlyReason>,
    kind: Kind,
    /// What its picture is called: the `Icon=` of a package's desktop file, the ID of a
    /// Flatpak application. `None` for a package without `Icon=` and for a snap.
    icon: Option<String>,
    /// How much room it takes, as the list it came from says. `None` when the list does not
    /// say, and for a snap.
    size: Option<AppSize>,
}

/// One reading of the system. An error of a source is kept: it makes the list incomplete, and
/// it is the answer for an application of that source that is not in the list.
struct Reading {
    entries: Vec<Entry>,
    /// Every installed package with its version, also those that are no application.
    packages: HashMap<String, String>,
    /// What dpkg said about every installed package: its status letters and its version, as
    /// written. This is the "before" a later answer of dpkg is compared with.
    states: HashMap<String, PackageState>,
    deb: Option<QueryError>,
    flatpak: Option<QueryError>,
    snap: Option<QueryError>,
}

impl Reading {
    fn complete(&self) -> bool {
        self.deb.is_none() && self.flatpak.is_none() && self.snap.is_none()
    }

    /// The application, `NotFound` when its source was read and does not have it, and the
    /// source's error when the source could not be read.
    fn find(&self, key: &AppKey) -> Result<&Entry, PlatformError> {
        if let Some(entry) = self.entries.iter().find(|e| &e.record.key == key) {
            return Ok(entry);
        }
        let error = match key.source {
            InstallSource::Deb => &self.deb,
            InstallSource::Flatpak => &self.flatpak,
            InstallSource::Snap => &self.snap,
            _ => &None,
        };
        Err(error
            .clone()
            .map_or(PlatformError::NotFound, PlatformError::Query))
    }
}

/// What a simulation said about removing one package.
enum Simulated {
    /// Exactly this package and nothing else: the name as apt wrote it.
    OnlyThis(String),
    /// Not offered: it would take something else along (another package, an install, a
    /// configure step), or apt itself warns that the package is needed or on hold.
    No(ReadOnlyReason),
}

/// What dpkg says about one package: in the list, and when asked again after a run.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PackageState {
    /// Not installed any more (its settings may be left).
    Gone,
    /// On the system. `status`: dpkg's status letters as written, without the space at the
    /// end (what is wanted, what is there, the error mark). `version`: as dpkg wrote it.
    /// Two of these are equal only when every letter and the whole version are equal.
    Installed { status: String, version: String },
}

impl PackageState {
    /// dpkg remembers that the removal of the package was asked for: the first letter of its
    /// status is `r` or `p`.
    fn removal_noted(&self) -> bool {
        matches!(self, Self::Installed { status, .. } if status.starts_with(['r', 'p']))
    }
}

/// The format of the question about one package: status letters, a tab, the version.
const DPKG_STATE_FORMAT: &str = "${db:Status-Abbrev}\\t${Version}\\n";

struct Kept {
    preview: UninstallPreview,
    /// The version the preview was made for.
    version: Option<String>,
    made_at_ms: u64,
}

#[derive(Default)]
struct State {
    /// The previews of `prepare_uninstall`, one per application, each used once.
    previews: HashMap<AppKey, Kept>,
    /// Packages whose last simulation said no, with the version it was for and the reason.
    /// The list shows them as blocked until a later simulation says otherwise. A simulation
    /// is made for every detail and every preview, so an old answer never decides.
    removes_more: HashMap<AppKey, (Option<String>, ReadOnlyReason)>,
    /// What the picture of each application of the last list is called: the name of an icon
    /// or the path of a file. Written anew by every `inventory`, read by `icon`.
    icons: HashMap<AppKey, String>,
    /// How much room each application of the last list takes, where the list said so.
    /// Written anew by every `inventory`, read by `size`.
    sizes: HashMap<AppKey, AppSize>,
}

/// The adapter for Linux. Made with [`LinuxAdapter::new`] from its ports: sandbox roots and a
/// scripted runner in a test, real ones from `real::open` in a release build.
pub struct LinuxAdapter {
    ports: LinuxPorts,
    home: RelPath,
    clock: Arc<dyn Clock>,
    generation: AtomicU64,
    state: Mutex<State>,
    /// One uninstall at a time.
    busy: Mutex<()>,
}

impl LinuxAdapter {
    /// `home` is the user's home folder inside `ports.home`: empty for a real root, the made-up
    /// home folder for a sandbox. Both roots must have the same mode: `PermitMismatch`
    /// otherwise. Every tool must be named by an absolute path.
    pub fn new(
        ports: LinuxPorts,
        home: RelPath,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, PlatformError> {
        let mode = ports.home.mode();
        if ports.desktop_files.iter().any(|root| root.mode() != mode) {
            return Err(PlatformError::PermitMismatch);
        }
        if ports
            .tools
            .all()
            .iter()
            .any(|tool| !tool.is_absolute() || tool.to_str().is_none())
        {
            return Err(PlatformError::Command(CommandError::NotAbsolute));
        }
        Ok(Self {
            ports,
            home,
            clock,
            generation: AtomicU64::new(0),
            state: Mutex::new(State::default()),
            busy: Mutex::new(()),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs a reading command. A tool that is not there is `NotPresent`. Output that was cut
    /// off is not an answer.
    fn ask(&self, spec: &CommandSpec) -> Result<CommandOutput, QueryError> {
        let output = self.ports.runner.query(spec)?;
        if output.truncated {
            return Err(QueryError::BadAnswer(
                "the answer was longer than the limit".to_owned(),
            ));
        }
        Ok(output)
    }

    /// A command for `flatpak` or `snap`, which need to know the user.
    fn user_command(&self, program: &Path, args: &[&str]) -> CommandSpec {
        let mut spec = CommandSpec::new(program, args.iter().copied());
        for (name, value) in &self.ports.user_env {
            if name != "LC_ALL" {
                spec = spec.env(name, value);
            }
        }
        spec
    }

    /// A command for `flatpak`. flatpak writes through GLib, which turns every letter the
    /// locale's character set does not have into `?`. With `LC_ALL=C` that set is ASCII, and
    /// an application called "Café" arrived as "Caf?" (seen with flatpak 1.16 on Debian 13 and
    /// 1.14 on Ubuntu 24.04). `C.UTF-8` keeps the fixed English form of the output and the
    /// letters. glibc has had it built in since 2.35, older than every system we support.
    fn flatpak_spec(&self, args: &[&str]) -> CommandSpec {
        self.user_command(&self.ports.tools.flatpak, args)
            .env("LC_ALL", FLATPAK_LOCALE)
    }

    // ---- reading ----

    fn read(&self) -> Reading {
        let removes_more = self.state().removes_more.clone();
        let mut reading = Reading {
            entries: Vec::new(),
            packages: HashMap::new(),
            states: HashMap::new(),
            deb: None,
            flatpak: None,
            snap: None,
        };
        reading.deb = self.read_debs(&mut reading, &removes_more).err();
        reading.flatpak = self.read_flatpaks(&mut reading).err();
        reading.snap = self.read_snaps(&mut reading).err();
        reading
    }

    fn read_debs(
        &self,
        reading: &mut Reading,
        removes_more: &HashMap<AppKey, (Option<String>, ReadOnlyReason)>,
    ) -> Result<(), QueryError> {
        let tool = &self.ports.tools.dpkg_query;
        let list = match self.ask(&CommandSpec::new(
            tool,
            ["-W", "-f", parse::DPKG_LIST_FORMAT],
        )) {
            Ok(list) => list,
            // No dpkg on this system: there are no packages of this kind.
            Err(QueryError::NotPresent) => return Ok(()),
            Err(e) => return Err(e),
        };
        if !list.succeeded() {
            return Err(failed("dpkg-query", &list));
        }
        let rows: BTreeMap<String, DpkgRow> = parse::dpkg_list(&list.stdout_text())?
            .into_iter()
            .map(|row| (row.package.clone(), row))
            .collect();
        reading.packages = rows
            .iter()
            .map(|(name, row)| (name.clone(), row.version.clone()))
            .collect();

        reading.states = rows
            .iter()
            .map(|(name, row)| {
                let state = PackageState::Installed {
                    status: row.status.clone(),
                    version: row.raw_version.clone(),
                };
                (name.clone(), state)
            })
            .collect();

        let owned = self.ask(&CommandSpec::new(tool, ["-S", parse::DESKTOP_PATTERN]))?;
        let owners = if owned.succeeded() {
            parse::desktop_owners(&owned.stdout_text())
        } else if owned.end == CommandEnd::Exited(1)
            && owned.stdout.is_empty()
            && owned
                .stderr_text()
                .contains("no path found matching pattern")
        {
            // dpkg's way to say that no package owns such a file.
            Vec::new()
        } else {
            return Err(failed("dpkg-query", &owned));
        };

        // `owners` is sorted, so the first file of a package is its first by name.
        let mut first_error = None;
        let mut names: BTreeMap<&str, (String, String, Option<String>)> = BTreeMap::new();
        for (package, file) in &owners {
            if names.contains_key(package.as_str()) || !rows.contains_key(package) {
                continue;
            }
            match self.read_desktop_file(file) {
                Ok(Some(entry)) => {
                    names.insert(
                        package,
                        (
                            entry.name.unwrap_or_else(|| package.clone()),
                            file.clone(),
                            entry.icon,
                        ),
                    );
                }
                Ok(None) => {}
                // The other packages are still listed. The list is incomplete.
                Err(e) => first_error = first_error.or(Some(e)),
            }
        }

        let dates = if names.is_empty() {
            HashMap::new()
        } else {
            self.package_dates()
        };
        for (package, (name, desktop_file, icon)) in names {
            let row = &rows[package];
            let Ok(id) = AppId::new(package) else {
                continue;
            };
            let key = AppKey {
                source: InstallSource::Deb,
                scope: Scope::Machine,
                id,
            };
            let mut reasons = Vec::new();
            if row.essential || row.protected || SYSTEM_PRIORITIES.contains(&row.priority.as_str())
            {
                reasons.push(ReadOnlyReason::EssentialPackage);
            }
            // apt refuses to change a package on hold, and the hold is the owner's own word.
            if row.held {
                reasons.push(ReadOnlyReason::HeldPackage);
            }
            reasons.extend(deny_reasons(
                parse::bare_package(package),
                &name,
                row.maintainer.as_deref(),
            ));
            let mut shown = reasons.clone();
            if let Some((version, reason)) = removes_more.get(&key)
                && version.as_deref() == Some(row.version.as_str())
                && !shown.contains(reason)
            {
                shown.push(*reason);
            }
            reading.entries.push(Entry {
                record: AppRecord {
                    key,
                    name,
                    version: Some(row.version.clone()),
                    publisher: row.maintainer.clone(),
                    blockers: blockers(&shown),
                    installed_for: None,
                    installed: dates.get(package).copied(),
                },
                reasons,
                kind: Kind::Deb {
                    package: package.to_owned(),
                    version: row.version.clone(),
                    desktop_file,
                },
                icon,
                // The package's own estimate, in whole units of 1024 bytes.
                size: row.installed_bytes.map(|bytes| AppSize {
                    bytes,
                    complete: true,
                }),
            });
        }
        first_error.map_or(Ok(()), Err)
    }

    /// `Ok(Some(entry))`: a shown application, with its name and the name of its icon if it
    /// has them. `Ok(None)`: the file does not count (not an application, hidden, gone, or a
    /// link, which is not followed). An error: the file could not be read, and nobody knows
    /// what it says.
    fn read_desktop_file(&self, file: &str) -> Result<Option<parse::DesktopEntry>, QueryError> {
        let Some(root) = &self.ports.desktop_files else {
            return Err(QueryError::Failed(
                "the folder of the desktop files could not be opened".to_owned(),
            ));
        };
        let Ok(path) = RelPath::new([file]) else {
            return Ok(None);
        };
        match root.read_file(&path, MAX_DESKTOP_FILE_BYTES) {
            Ok(bytes) => Ok(parse::desktop_entry(&bytes).filter(|entry| entry.shown_application)),
            Err(FsError::NotFound | FsError::SymlinkInPath) => Ok(None),
            Err(FsError::PermissionDenied) => Err(QueryError::PermissionDenied),
            Err(e) => Err(QueryError::Failed(format!(
                "a desktop file could not be read: {e}"
            ))),
        }
    }

    fn flatpak_rows(&self) -> Result<Vec<FlatpakRow>, QueryError> {
        let spec = self.flatpak_spec(&["list", "--app", parse::FLATPAK_COLUMNS]);
        let list = match self.ask(&spec) {
            Ok(list) => list,
            Err(QueryError::NotPresent) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        if !list.succeeded() {
            return Err(failed("flatpak", &list));
        }
        parse::flatpak_list(&list.stdout_text())
    }

    fn read_flatpaks(&self, reading: &mut Reading) -> Result<(), QueryError> {
        let mut by_key: BTreeMap<AppKey, Vec<FlatpakRow>> = BTreeMap::new();
        for row in self.flatpak_rows()? {
            let Ok(id) = AppId::new(row.id.clone()) else {
                continue;
            };
            let scope = if row.user {
                Scope::CurrentUser
            } else {
                Scope::Machine
            };
            let key = AppKey {
                source: InstallSource::Flatpak,
                scope,
                id,
            };
            by_key.entry(key).or_default().push(row);
        }
        for (key, rows) in by_key {
            let row = &rows[0];
            let name = row.name.clone().unwrap_or_else(|| row.id.clone());
            let mut reasons = Vec::new();
            if !row.user {
                reasons.push(ReadOnlyReason::FlatpakSystemWide);
            }
            if rows.len() > 1 {
                // Two branches or architectures of one ID: which one is meant cannot be told.
                reasons.push(ReadOnlyReason::Duplicate);
            }
            reasons.extend(deny_reasons(&row.id, &name, None));
            reading.entries.push(Entry {
                record: AppRecord {
                    key,
                    name,
                    version: row.version.clone(),
                    publisher: None,
                    blockers: blockers(&reasons),
                    installed_for: None,
                    installed: None,
                },
                reasons,
                kind: Kind::Flatpak {
                    reference: row.reference(),
                    user: row.user,
                },
                // Flatpak exports the icons of an application under its ID.
                icon: Some(row.id.clone()),
                size: flatpak_size(&rows),
            });
        }
        Ok(())
    }

    fn read_snaps(&self, reading: &mut Reading) -> Result<(), QueryError> {
        let spec = self.user_command(
            &self.ports.tools.snap,
            &["list", "--color=never", "--unicode=never"],
        );
        let list = match self.ask(&spec) {
            Ok(list) => list,
            Err(QueryError::NotPresent) => return Ok(()),
            Err(e) => return Err(e),
        };
        if !list.succeeded() {
            return Err(failed("snap", &list));
        }
        for row in parse::snap_list(&list.stdout_text())? {
            let Ok(id) = AppId::new(row.name.clone()) else {
                continue;
            };
            let mut reasons = vec![ReadOnlyReason::Snap];
            reasons.extend(deny_reasons(&row.name, &row.name, row.publisher.as_deref()));
            reading.entries.push(Entry {
                record: AppRecord {
                    key: AppKey {
                        source: InstallSource::Snap,
                        scope: Scope::Machine,
                        id,
                    },
                    name: row.name,
                    version: row.version,
                    publisher: row.publisher,
                    blockers: blockers(&reasons),
                    installed_for: None,
                    installed: None,
                },
                reasons,
                kind: Kind::Snap,
                icon: None,
                size: None,
            });
        }
        Ok(())
    }

    // ---- apt ----

    fn apt_verb(options: &UninstallOptions) -> &'static str {
        if options.remove_system_settings {
            "purge"
        } else {
            "remove"
        }
    }

    /// Asks apt what removing `package` would do. Needs no rights and changes nothing.
    fn simulate(
        &self,
        reading: &Reading,
        package: &str,
        version: &str,
        options: &UninstallOptions,
    ) -> Result<Simulated, QueryError> {
        let mut args = vec!["-s", "-o", NO_AUTO_REMOVE];
        if !options.remove_system_settings {
            args.extend(["-o", NO_PURGE]);
        }
        args.extend([Self::apt_verb(options), package]);
        let spec = CommandSpec::new(&self.ports.tools.apt_get, args)
            .timeout_ms(Some(SIMULATION_TIMEOUT_MS));
        let output = self.ask(&spec)?;
        if !output.succeeded() {
            return Err(failed("apt-get", &output));
        }
        if parse::simulation_untrusted(&output.stderr_text()) {
            return Err(QueryError::Failed(format!(
                "apt could not read all of its settings without administrator rights, so \
                 what it says a removal would do cannot be relied on: {}",
                parse::shown_message(&output.stderr_text())
                    .chars()
                    .take(300)
                    .collect::<String>()
            )));
        }
        let sim = parse::simulation(&output.stdout_text(), options.remove_system_settings)?;
        if sim.warns_essential {
            return Ok(Simulated::No(ReadOnlyReason::EssentialPackage));
        }
        if sim.warns_held {
            return Ok(Simulated::No(ReadOnlyReason::HeldPackage));
        }
        let [(name, sim_version)] = &sim.removes[..] else {
            return if sim.removes.is_empty() && !sim.does_more {
                Err(QueryError::BadAnswer(
                    "the apt simulation named nothing to remove".to_owned(),
                ))
            } else {
                Ok(Simulated::No(ReadOnlyReason::WouldRemoveOthers))
            };
        };
        // apt leaves the architecture out for the machine's own one. A name without it is this
        // package only if no second architecture of it is installed.
        let bare = parse::bare_package(package);
        let same_package = name == package
            || (name == bare
                && reading
                    .packages
                    .keys()
                    .filter(|p| parse::bare_package(p) == bare)
                    .count()
                    == 1);
        if sim.does_more || !same_package || sim_version != version {
            return Ok(Simulated::No(ReadOnlyReason::WouldRemoveOthers));
        }
        Ok(Simulated::OnlyThis(name.clone()))
    }

    /// Simulates and remembers the answer for the list.
    fn simulate_and_note(
        &self,
        reading: &Reading,
        entry: &Entry,
        options: &UninstallOptions,
    ) -> Result<Simulated, QueryError> {
        let Kind::Deb {
            package, version, ..
        } = &entry.kind
        else {
            return Err(QueryError::Failed("not a package".to_owned()));
        };
        let simulated = self.simulate(reading, package, version, options)?;
        let mut state = self.state();
        match simulated {
            Simulated::No(reason) => {
                state
                    .removes_more
                    .insert(entry.record.key.clone(), (Some(version.clone()), reason));
            }
            Simulated::OnlyThis(_) => {
                state.removes_more.remove(&entry.record.key);
            }
        }
        Ok(simulated)
    }

    /// The one command of this adapter that needs more rights: the system's password prompt
    /// starts `dpkg` for exactly one package. Nothing else is ever run through `pkexec`.
    ///
    /// dpkg and not apt: `dpkg --remove` removes the named package or nothing. It has no
    /// settings that turn a remove into a purge, reads no `+` or `-` at the end of a name, and
    /// refuses when another package needs this one. apt would take that other package along.
    fn dpkg_command(&self, package: &str, options: &UninstallOptions) -> CommandSpec {
        let dpkg = self.ports.tools.dpkg.to_string_lossy().into_owned();
        let verb = if options.remove_system_settings {
            "--purge"
        } else {
            "--remove"
        };
        CommandSpec::new(&self.ports.tools.pkexec, [dpkg.as_str(), verb, package]).timeout_ms(None)
    }

    /// When dpkg last wrote the files of each package: the install or the last update. For
    /// showing only. A dpkg that cannot be asked, fails or answers too much gives no dates, and
    /// the list is as complete as without them.
    fn package_dates(&self) -> HashMap<String, InstalledWhen> {
        let asked = self.ask(&CommandSpec::new(
            &self.ports.tools.dpkg_query,
            ["-W", "-f", parse::DPKG_DATES_FORMAT],
        ));
        match asked {
            Ok(answer) if answer.succeeded() => parse::dpkg_dates(&answer.stdout_text())
                .into_iter()
                .filter_map(|(package, ms)| Some((package, InstalledWhen::at_ms(ms)?)))
                .collect(),
            _ => HashMap::new(),
        }
    }

    /// The names of every package that is on the system now.
    fn package_names(&self) -> Result<Vec<String>, QueryError> {
        let list = self.ask(&CommandSpec::new(
            &self.ports.tools.dpkg_query,
            ["-W", "-f", parse::DPKG_LIST_FORMAT],
        ))?;
        if !list.succeeded() {
            return Err(failed("dpkg-query", &list));
        }
        Ok(parse::dpkg_list(&list.stdout_text())?
            .into_iter()
            .map(|row| row.package)
            .collect())
    }

    /// After a removal that looks done: whether any other package went away since the list was
    /// read before the password prompt. The command that ran cannot have taken one, so this
    /// can only be the work of another program at the same time. It is said all the same, and
    /// such a removal is not called verified.
    fn others_gone(&self, before: &HashMap<String, String>, package: &str) -> NativeOutcome {
        let now = match self.package_names() {
            Ok(now) => now,
            Err(e) => {
                return NativeOutcome::Failed {
                    exit_code: Some(0),
                    message: format!(
                        "The package was removed, but the list of packages could not be read \
                         again: {e}. Not verified."
                    ),
                };
            }
        };
        let mut gone: Vec<&str> = before
            .keys()
            .map(String::as_str)
            .filter(|name| *name != package && !now.iter().any(|n| n == name))
            .collect();
        if gone.is_empty() {
            return NativeOutcome::Succeeded;
        }
        gone.sort_unstable();
        let shown: Vec<&str> = gone.iter().copied().take(20).collect();
        let more = gone.len() - shown.len();
        NativeOutcome::Failed {
            exit_code: Some(0),
            message: parse::shown_message(&format!(
                "The package was removed. While the uninstall ran, other packages went away \
                 too: {}{}. SpiderCleaner asked the system to remove one package only, so \
                 another program did this. Not verified.",
                shown.join(", "),
                if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                }
            )),
        }
    }

    /// Asks dpkg about one package after the uninstall: its three status letters and its
    /// version.
    fn package_state(&self, package: &str) -> Result<PackageState, QueryError> {
        let spec = CommandSpec::new(
            &self.ports.tools.dpkg_query,
            ["-W", "-f", DPKG_STATE_FORMAT, package],
        );
        let output = self.ask(&spec)?;
        if output.end == CommandEnd::Exited(1)
            && output.stdout.is_empty()
            && output.stderr_text().contains("no packages found matching")
        {
            return Ok(PackageState::Gone);
        }
        if !output.succeeded() {
            return Err(failed("dpkg-query", &output));
        }
        let text = output.stdout_text();
        let mut lines = text.lines().filter(|l| !l.is_empty());
        let unreadable =
            || QueryError::BadAnswer("the state of the package could not be read".to_owned());
        // One line, and both fields: anything else is no answer.
        let (Some(line), None) = (lines.next(), lines.next()) else {
            return Err(unreadable());
        };
        let (status, version) = line.split_once('\t').ok_or_else(unreadable)?;
        match status.as_bytes() {
            // Second letter: n = not installed, c = only its settings are left.
            [_, b'n' | b'c', ..] => Ok(PackageState::Gone),
            // An installed package always has a version.
            [_, _, ..] if !version.trim().is_empty() => Ok(PackageState::Installed {
                status: status.trim_end().to_owned(),
                version: version.to_owned(),
            }),
            _ => Err(unreadable()),
        }
    }

    /// The package as the list read at the start of the uninstall had it. An application of
    /// this kind is made from a row of that list, so it is there; if it ever is not, the
    /// answer is an error, which is never "as it was".
    fn state_before(reading: &Reading, package: &str) -> Result<PackageState, QueryError> {
        reading.states.get(package).cloned().ok_or_else(|| {
            QueryError::BadAnswer("the package was not in the list read before".to_owned())
        })
    }

    /// Asks dpkg about the package after a run in which dpkg was not started, and compares
    /// the answer with the list read at the start. See [`seen_after_no_run`].
    fn seen_after_no_run(&self, reading: &Reading, package: &str) -> Option<String> {
        match Self::state_before(reading, package) {
            Ok(before) => seen_after_no_run(&before, self.package_state(package)),
            Err(e) => seen_after_no_run(&PackageState::Gone, Err(e)),
        }
    }

    // ---- flatpak ----

    /// The uninstall of one application of the user's own installation. No password, never
    /// `--delete-data`, never a runtime.
    fn flatpak_command(&self, reference: &str) -> CommandSpec {
        self.flatpak_spec(&["uninstall", "--user", "--noninteractive", "-y", reference])
            .timeout_ms(None)
    }

    // ---- the uninstall ----

    fn take_preview(&self, key: &AppKey) -> Option<Kept> {
        let kept = self.state().previews.remove(key)?;
        let age = self.clock.now_unix_ms().saturating_sub(kept.made_at_ms);
        (age <= PLAN_TTL_MS).then_some(kept)
    }

    fn uninstall(
        &self,
        permit: &MutationPermit,
        key: &AppKey,
        cancel: &CancelToken,
    ) -> Result<NativeOutcome, PlatformError> {
        // The list is read again here, whatever the caller's record says.
        let reading = self.read();
        let entry = reading.find(key)?;
        if let Some(reason) = entry.reasons.first() {
            return Err(PlatformError::Blocked(reason.block_reason()));
        }
        // A preview is used once, also when the uninstall is then refused.
        let kept = self.take_preview(key).ok_or(PlatformError::NotPrepared)?;
        if kept.version != entry.record.version {
            return Err(PlatformError::PreviewChanged);
        }
        let options = kept.preview.options;
        match &entry.kind {
            Kind::Deb { package, .. } => {
                if kept.preview.method != UninstallMethod::AptRemove {
                    return Err(PlatformError::PreviewChanged);
                }
                // The password prompt can stay open for any length of time, and the system can
                // change meanwhile. apt is asked again right before, so that a change that is
                // already there stops here. A change after this point cannot make the command
                // below take more: dpkg removes this one package or refuses.
                match self.simulate_and_note(&reading, entry, &options)? {
                    Simulated::OnlyThis(name) if kept.preview.removes == [name.as_str()] => {}
                    _ => return Err(PlatformError::PreviewChanged),
                }
                let output = match self.ports.runner.act(
                    permit,
                    &self.dpkg_command(package, &options),
                    cancel,
                ) {
                    Ok(output) => output,
                    // pkexec was not started, so SpiderCleaner changed nothing. The sentence
                    // "Nothing was changed" is still said only after dpkg confirmed it, as below.
                    Err(CommandError::NotFound | CommandError::PermissionDenied) => {
                        let seen = self
                            .seen_after_no_run(&reading, package)
                            .unwrap_or_else(|| "Nothing was changed.".to_owned());
                        return Ok(NativeOutcome::Failed {
                            exit_code: None,
                            message: parse::shown_message(&format!(
                                "The system's password prompt (pkexec) is not installed or may \
                                 not be started. {seen}"
                            )),
                        });
                    }
                    Err(e) => return Err(e.into()),
                };
                Ok(match output.end {
                    CommandEnd::Cancelled => NativeOutcome::Cancelled,
                    // pkexec's own two codes: the person pressed Cancel in the password
                    // prompt (126), or pkexec says in its own words why it did not start dpkg
                    // (127). Its word alone is not enough for "nothing was changed": dpkg is
                    // asked whether the package is as it was in the list read above.
                    CommandEnd::Exited(code @ (PKEXEC_DISMISSED | PKEXEC_NOT_AUTHORIZED)) => {
                        let seen = self.seen_after_no_run(&reading, package);
                        pkexec_ended(code, seen, &output)
                    }
                    end => {
                        let state = self.package_state(package);
                        let gone = state.clone().map(|s| s == PackageState::Gone);
                        let noted = state.as_ref().is_ok_and(PackageState::removal_noted);
                        match self.after_run(end, &output, "dpkg", gone) {
                            NativeOutcome::Succeeded => {
                                self.others_gone(&reading.packages, package)
                            }
                            // dpkg refused, and it keeps a note of what it was asked to do.
                            NativeOutcome::Failed { exit_code, message }
                                if matches!(end, CommandEnd::Exited(_)) && noted =>
                            {
                                NativeOutcome::Failed {
                                    exit_code,
                                    message: with_note(&message, REMOVAL_NOTED),
                                }
                            }
                            other => other,
                        }
                    }
                })
            }
            Kind::Flatpak { reference, user } => {
                if !user
                    || kept.preview.method != UninstallMethod::FlatpakUser
                    || kept.preview.removes != [reference.clone()]
                {
                    return Err(PlatformError::PreviewChanged);
                }
                let output =
                    self.ports
                        .runner
                        .act(permit, &self.flatpak_command(reference), cancel)?;
                if output.end == CommandEnd::Cancelled {
                    return Ok(NativeOutcome::Cancelled);
                }
                let gone = self.flatpak_rows().map(|rows| {
                    !rows
                        .iter()
                        .any(|row| row.user && &row.reference() == reference)
                });
                Ok(self.after_run(output.end, &output, "flatpak", gone))
            }
            Kind::Snap => Err(PlatformError::Blocked(ReadOnlyReason::Snap.block_reason())),
        }
    }

    /// What to say after the uninstaller ended, from its exit code and from our own look.
    /// `Succeeded` only when it ended without an error and the application is not installed any
    /// more. It is still a claim: the engine's new list decides.
    fn after_run(
        &self,
        end: CommandEnd,
        output: &CommandOutput,
        tool: &str,
        gone: Result<bool, QueryError>,
    ) -> NativeOutcome {
        match (end, gone) {
            (CommandEnd::Exited(0), Ok(true)) => NativeOutcome::Succeeded,
            (CommandEnd::Exited(0), Ok(false)) => NativeOutcome::Failed {
                exit_code: Some(0),
                message: format!(
                    "{tool} ended without an error, but the application is still installed."
                ),
            },
            (CommandEnd::Exited(0), Err(e)) => NativeOutcome::Failed {
                exit_code: Some(0),
                message: format!(
                    "{tool} ended without an error, but the system could not be asked \
                     whether the application is gone: {e}. Not verified."
                ),
            },
            (CommandEnd::Exited(code), _) => NativeOutcome::Failed {
                exit_code: Some(code),
                message: with_output(&format!("{tool} ended with an error."), output),
            },
            (CommandEnd::Signalled, _) => NativeOutcome::Failed {
                exit_code: None,
                message: with_output(&format!("{tool} was stopped before it ended."), output),
            },
            (CommandEnd::TimedOut, _) => NativeOutcome::Failed {
                exit_code: None,
                message: format!("{tool} may still be running. Not verified."),
            },
            (CommandEnd::Cancelled, _) => NativeOutcome::Cancelled,
        }
    }
}

/// The reasons of the deny lists, SpiderCleaner's own rules first.
fn deny_reasons(id: &str, name: &str, publisher: Option<&str>) -> Vec<ReadOnlyReason> {
    denied(&[SELF_RULES, LINUX_RULES], id, name, publisher)
        .into_iter()
        .map(ReadOnlyReason::Denied)
        .collect()
}

/// The blockers the engine records for these reasons, each once, in order.
fn blockers(reasons: &[ReadOnlyReason]) -> Vec<BlockReason> {
    let mut out = Vec::new();
    for reason in reasons {
        let blocker = reason.block_reason();
        if !out.contains(&blocker) {
            out.push(blocker);
        }
    }
    out
}

/// Said after dpkg refused a removal and left the package installed with the first letter of
/// its state changed (`ri` or `pi`). Seen on real dpkg: the package keeps working and is still
/// listed, and `apt-get upgrade` does not act on the note.
const REMOVAL_NOTED: &str = "The package is still installed. dpkg keeps a note that its removal \
                             was asked for (shown as \"ri\" or \"pi\" by dpkg -l). The note \
                             removes nothing by itself.";

/// Our sentence for pkexec's exit code 127, from what pkexec printed. The three texts are the
/// ones polkit 124 to 127 print on Debian 13, Ubuntu 24.04 and Ubuntu 26.04 (real runs):
/// "Not authorized" after a wrong password, a closed terminal prompt or a rule of the
/// administrator that says no; "authentication agent" when the session has no prompt to show.
/// Whether anything was changed is not said here: see [`pkexec_ended`].
fn pkexec_refusal(stderr: &str) -> &'static str {
    if stderr.contains("Not authorized") {
        "The system did not allow the uninstall: the password was not accepted, or this \
         account may not act as an administrator."
    } else if stderr.contains("authentication agent") {
        "The system has no password prompt to show: no polkit agent is running in this \
         session."
    } else {
        "The system could not show its password prompt, or it refused the request."
    }
}

/// What dpkg says about the package after a run in which dpkg was not started. `None`: the
/// package is as it was in the list read at the start of the uninstall. Otherwise the sentence
/// that says what was seen. A state that could not be read is never "as it was".
///
/// "As it was" means: dpkg's three status letters and the version are the same, letter for
/// letter. So a hold that was set or lifted, a removal note that came or went, an error mark,
/// a half-done state and another version all count as a change. What is not looked at: the
/// files of the package themselves. The engine's new list is read after this in any case.
fn seen_after_no_run(
    before: &PackageState,
    now: Result<PackageState, QueryError>,
) -> Option<String> {
    Some(match now {
        Ok(now) if now == *before => return None,
        Ok(PackageState::Gone) => "But the package is not installed any more. SpiderCleaner \
                                   did not see dpkg run: another program may have removed it. \
                                   Not verified."
            .to_owned(),
        Ok(now) => format!(
            "But dpkg's record of the package changed meanwhile{}. {} Not verified.",
            what_differs(before, &now),
            if now.removal_noted() {
                REMOVAL_NOTED
            } else {
                "The package is still installed."
            }
        ),
        Err(e) => format!(
            "The system could not be asked whether the package is unchanged: {e}. Not \
             verified."
        ),
    })
}

/// In brackets, what is different between two answers of dpkg about an installed package:
/// the status letters, the version, or both. Empty when `before` was not an installed package.
fn what_differs(before: &PackageState, now: &PackageState) -> String {
    let (
        PackageState::Installed {
            status: old_status,
            version: old_version,
        },
        PackageState::Installed { status, version },
    ) = (before, now)
    else {
        return String::new();
    };
    let shown = |text: &str| parse::shown_text(text).unwrap_or_default();
    let mut parts = Vec::new();
    if status != old_status {
        parts.push(format!(
            "its state is \"{}\" now and was \"{}\"",
            shown(status),
            shown(old_status)
        ));
    }
    if version != old_version {
        parts.push(format!(
            "its version is {} now and was {}",
            shown(version),
            shown(old_version)
        ));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", parts.join(", "))
    }
}

/// The answer after pkexec ended with one of its own codes (126 or 127), which say that dpkg
/// was not started. `seen` is the answer of [`seen_after_no_run`]: `None` when dpkg, asked
/// after pkexec ended, says that the package is as it was in the list read at the start.
///
/// Unchanged: a cancel for 126, and for 127 a failure that says "Nothing was changed". Changed
/// or not readable: a failure that says what was seen and never "nothing was changed". The
/// engine then reads its new list as after every uninstall, and nothing is called verified.
fn pkexec_ended(code: i32, seen: Option<String>, output: &CommandOutput) -> NativeOutcome {
    let dismissed = code == PKEXEC_DISMISSED;
    let said = output.stderr_text();
    let first = if dismissed {
        "The password prompt was closed without a yes."
    } else {
        pkexec_refusal(&said)
    };
    let seen = match seen {
        Some(seen) => seen,
        None if dismissed => return NativeOutcome::Cancelled,
        None => "Nothing was changed.".to_owned(),
    };
    NativeOutcome::Failed {
        exit_code: Some(code),
        message: with_output(&format!("{first} {seen}"), output),
    }
}

/// `message` with `note` put after its first line, so that a long output of the program does
/// not push the note out of the 2000 characters.
fn with_note(message: &str, note: &str) -> String {
    let (first, rest) = message.split_once('\n').unwrap_or((message, ""));
    parse::shown_message(&format!("{first} {note}\n{rest}"))
}

fn failed(tool: &str, output: &CommandOutput) -> QueryError {
    let said = parse::shown_message(&output.stderr_text());
    let said: String = said.chars().take(300).collect();
    QueryError::Failed(format!("{tool} ended with {:?}: {said}", output.end))
}

/// A sentence of ours, then what the program printed as its error (or, if that is empty, the
/// end of what it printed at all). At most 2000 characters.
fn with_output(sentence: &str, output: &CommandOutput) -> String {
    let mut said = parse::shown_message(&output.stderr_text());
    if said.is_empty() {
        let text = output.stdout_text();
        let lines: Vec<&str> = text.lines().collect();
        let tail = lines[lines.len().saturating_sub(10)..].join("\n");
        said = parse::shown_message(&tail);
    }
    parse::shown_message(&format!("{sentence}\n{said}"))
}

/// The size of one listed Flatpak application: what its rows say, added up. There is more
/// than one row only for two branches or architectures of one ID, which are all installed.
/// A row whose size could not be read is left out of the sum, and the answer then says that
/// it is not complete. No readable row: not known. Each number was rounded by flatpak
/// (`parse::flatpak_size`), so the sum is an approximation even when it is complete.
fn flatpak_size(rows: &[FlatpakRow]) -> Option<AppSize> {
    let known: Vec<u64> = rows.iter().filter_map(|row| row.size).collect();
    let bytes = known
        .iter()
        .try_fold(0u64, |sum, bytes| sum.checked_add(*bytes))?;
    (!known.is_empty()).then_some(AppSize {
        bytes,
        complete: known.len() == rows.len(),
    })
}

impl PlatformAdapter for LinuxAdapter {
    fn kind(&self) -> AdapterKind {
        AdapterKind::System
    }

    fn platform(&self) -> Platform {
        Platform::Linux
    }

    fn root(&self) -> &Arc<FsRoot> {
        &self.ports.home
    }

    fn home(&self) -> &RelPath {
        &self.home
    }

    fn inventory(&self) -> Result<Inventory, PlatformError> {
        let reading = self.read();
        // Where the pictures are is remembered from this list, so that `icon` never reads the
        // system's lists again. An application that is not in the list has no picture.
        let icons = reading
            .entries
            .iter()
            .filter_map(|e| Some((e.record.key.clone(), e.icon.clone()?)))
            .collect();
        // The sizes too: `size` answers from this memory and never asks the system itself.
        let sizes = reading
            .entries
            .iter()
            .filter_map(|e| Some((e.record.key.clone(), e.size?)))
            .collect();
        {
            let mut state = self.state();
            state.icons = icons;
            state.sizes = sizes;
        }
        Ok(Inventory {
            generation: self.generation.fetch_add(1, Ordering::SeqCst) + 1,
            taken_at_ms: self.clock.now_unix_ms(),
            complete: reading.complete(),
            apps: reading.entries.into_iter().map(|e| e.record).collect(),
        })
    }

    fn preflight(&self, app: &AppKey) -> Result<Preflight, PlatformError> {
        let reading = self.read();
        let record = reading.find(app)?.record.clone();
        Ok(Preflight {
            inventory_generation: self.generation.fetch_add(1, Ordering::SeqCst) + 1,
            blockers: record.blockers.clone(),
            app: record,
        })
    }

    fn native_uninstall(
        &self,
        permit: &MutationPermit,
        app: &AppRecord,
        cancel: &CancelToken,
    ) -> Result<NativeOutcome, PlatformError> {
        // A sandbox root takes only a sandbox permit, a real root only a real-roots permit.
        match (self.ports.home.mode(), permit.scope()) {
            (RootMode::Sandbox, PermitScope::Sandbox)
            | (RootMode::Real, PermitScope::RealRoots) => {}
            _ => return Err(PlatformError::PermitMismatch),
        }
        let _one_at_a_time = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        if cancel.is_cancelled() {
            return Ok(NativeOutcome::Cancelled);
        }
        self.uninstall(permit, &app.key, cancel)
    }

    fn detail(&self, app: &AppKey) -> Result<AppDetail, PlatformError> {
        let reading = self.read();
        let entry = reading.find(app)?;
        let mut read_only = entry.reasons.clone();
        // For a package that looks removable, apt is asked now what a removal would take along.
        if read_only.is_empty()
            && matches!(entry.kind, Kind::Deb { .. })
            && let Simulated::No(reason) =
                self.simulate_and_note(&reading, entry, &UninstallOptions::default())?
        {
            read_only.push(reason);
        }
        let method = match &entry.kind {
            _ if !read_only.is_empty() => None,
            Kind::Deb { .. } => Some(UninstallMethod::AptRemove),
            Kind::Flatpak { .. } => Some(UninstallMethod::FlatpakUser),
            Kind::Snap => None,
        };
        let location = match &entry.kind {
            Kind::Deb { desktop_file, .. } => Some(format!("{}{desktop_file}", parse::DESKTOP_DIR)),
            Kind::Flatpak { .. } | Kind::Snap => None,
        };
        Ok(AppDetail {
            key: app.clone(),
            read_only,
            method,
            location,
        })
    }

    /// The picture of an application of the last list. It runs no tool: the name comes from
    /// the memory of `inventory`, and the files are read through `ports.icons`, which only
    /// reads. The first candidate that is a PNG or an SVG of at most `ICON_MAX_BYTES` is the
    /// answer. A file that is too large, of another kind or not readable is passed over.
    fn icon(&self, app: &AppKey) -> Result<Option<AppIcon>, PlatformError> {
        let Some(files) = &self.ports.icons else {
            return Ok(None);
        };
        let Some(name) = self.state().icons.get(app).cloned() else {
            return Ok(None);
        };
        // A home folder whose path is not text gives no candidates below it.
        let home = self.ports.home.display_path(&self.home);
        let home = home.to_str().unwrap_or_default();
        Ok(icons::candidates(&name, home).into_iter().find_map(|path| {
            files
                .read(&path, ICON_MAX_BYTES)
                .and_then(AppIcon::from_bytes)
        }))
    }

    /// How much room an application of the last list takes: for a package its own
    /// `Installed-Size`, for a Flatpak application what `flatpak list` printed, which is
    /// rounded to one decimal of its unit. It runs no tool and reads no file: the answer is
    /// the memory of `inventory`. `None` for a snap, for an application whose list did not
    /// say a size that could be read, and for one that is not in the last list.
    fn size(&self, app: &AppKey) -> Result<Option<AppSize>, PlatformError> {
        Ok(self.state().sizes.get(app).copied())
    }

    fn prepare_uninstall(
        &self,
        app: &AppKey,
        options: &UninstallOptions,
    ) -> Result<UninstallPreview, PlatformError> {
        let reading = self.read();
        let entry = reading.find(app)?;
        // An older preview for this application never outlives a new question.
        self.state().previews.remove(app);
        if let Some(reason) = entry.reasons.first() {
            return Err(PlatformError::Blocked(reason.block_reason()));
        }
        let preview = match &entry.kind {
            Kind::Deb { .. } => match self.simulate_and_note(&reading, entry, options)? {
                Simulated::OnlyThis(name) => UninstallPreview {
                    app: app.clone(),
                    method: UninstallMethod::AptRemove,
                    options: *options,
                    removes: vec![name],
                    elevation: Elevation::SystemPrompt,
                    installed_for: None,
                    command: None,
                },
                Simulated::No(reason) => {
                    return Err(PlatformError::Blocked(reason.block_reason()));
                }
            },
            Kind::Flatpak { reference, .. } => UninstallPreview {
                app: app.clone(),
                method: UninstallMethod::FlatpakUser,
                // Flatpak has no system settings to remove. The preview says what will happen.
                options: UninstallOptions::default(),
                removes: vec![reference.clone()],
                elevation: Elevation::None,
                installed_for: None,
                command: None,
            },
            Kind::Snap => {
                return Err(PlatformError::Blocked(ReadOnlyReason::Snap.block_reason()));
            }
        };
        self.state().previews.insert(
            app.clone(),
            Kept {
                preview: preview.clone(),
                version: entry.record.version.clone(),
                made_at_ms: self.clock.now_unix_ms(),
            },
        );
        Ok(preview)
    }

    fn access_gaps(&self) -> Vec<AccessGap> {
        // Linux has no permission of this kind: what a user may read is decided by file modes,
        // and the one step that needs more rights asks through the system's own prompt.
        Vec::new()
    }
}
