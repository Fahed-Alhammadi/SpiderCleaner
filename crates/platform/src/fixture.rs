//! The fixture adapter: a made-up system inside a test sandbox.
//!
//! Nothing here knows a real application or a real folder. The whole system is a folder that
//! holds the sandbox marker of `spidercleaner-fsops`:
//!
//! ```text
//! <sandbox>/
//!   .spidercleaner-sandbox      marker of fsops
//!   fixture/                    the made-up system's own records
//!     .spidercleaner-fixture    marker, first line "spidercleaner-fixture v1"
//!     system.json               which system is played
//!     apps/<n>.json             one installed application: its record, its uninstaller's script
//!     pending/<n>               an uninstall that waits for a restart
//!     removed/                  where an uninstalled application's files pass through
//!     incomplete                present when the list of applications cannot be read completely
//!   home/                       the made-up user's home folder
//!   data/                       empty. For the engine's own data folder.
//!   Applications/, usr/, ...    made-up system folders, as far as an application needs them
//! ```
//!
//! "Uninstalling" removes the application's files and its record. Every change goes through
//! `spidercleaner-fsops` with a permit, so it cannot leave the sandbox.
//!
//! Build a sandbox with [`FixtureBuilder`], open one with [`FixtureAdapter::open`].

mod builder;
mod icons;
mod sample;

pub use builder::{AppSpec, Fixture, FixtureBuilder, HomeEntry};

use crate::{
    AdapterKind, AppIcon, AppSize, PlatformAdapter, PlatformError, RecordedDir, RecordedTraces,
};
use serde::{Deserialize, Serialize};
use spidercleaner_core::exact_id::{OutsideLeftover, OutsideReason};
use spidercleaner_core::{
    AppKey, AppRecord, BlockReason, CancelToken, Clock, Inventory, MutationPermit, NativeOutcome,
    PermitScope, Platform, Preflight, RelPath, Scope,
};
use spidercleaner_fsops::{FsError, FsRoot, PrivateDir, RootMode};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The folder of the fixture's own records, below the sandbox root.
pub const FIXTURE_DIR: &str = "fixture";
/// The file that marks [`FIXTURE_DIR`]. Its first line is [`FIXTURE_MARKER_LINE`].
pub const FIXTURE_MARKER: &str = ".spidercleaner-fixture";
pub const FIXTURE_MARKER_LINE: &str = "spidercleaner-fixture v1";
/// The made-up user's home folder, below the sandbox root.
pub const HOME_DIR: &str = "home";
/// An empty folder for the engine's own data, below the sandbox root.
pub const DATA_DIR: &str = "data";

const FORMAT: u32 = 1;
const APPS: &str = "apps";
const PENDING: &str = "pending";
const REMOVED: &str = "removed";
const INCOMPLETE: &str = "incomplete";
const SYSTEM_FILE: &str = "system.json";
/// No record file of the fixture is larger than this.
const MAX_RECORD_BYTES: u64 = 64 * 1024;
/// How long the made-up uninstaller sleeps between two looks at the cancel request.
const SLICE: Duration = Duration::from_millis(5);

/// What the made-up uninstaller of one application does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Behaviour {
    /// Removes the application and says so.
    Succeeds,
    /// Changes nothing and ends with this exit code.
    Fails { exit_code: i32 },
    /// The user closed the uninstaller's own question. Nothing changes.
    Cancelled,
    /// Says it succeeded, but the application is still installed.
    SaysDoneButStays,
    /// Says a restart is needed. The application stays until [`FixtureAdapter::restart`].
    NeedsRestart,
    /// Removes the application, but from then on the list of applications cannot be read
    /// completely.
    InventoryIncomplete,
}

/// One application of the fixture with everything the fixture knows about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureApp {
    pub record: AppRecord,
    pub behaviour: Behaviour,
    /// How long the uninstaller runs, in milliseconds.
    pub delay_ms: u64,
    /// Whether the uninstaller stops when asked while it runs. A request made before it starts
    /// is always honoured.
    pub cancellable: bool,
    /// What the uninstaller removes: paths below the sandbox root.
    pub install: Vec<RelPath>,
    /// True after a `NeedsRestart` uninstall, until the restart.
    #[serde(skip)]
    pub restart_pending: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppFile {
    v: u32,
    #[serde(flatten)]
    app: FixtureApp,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SystemFile {
    v: u32,
    platform: Platform,
}

struct SystemClock;

impl Clock for SystemClock {
    fn now_unix_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0)
    }
}

fn bad(text: impl std::fmt::Display) -> PlatformError {
    PlatformError::BadFixture(text.to_string())
}

/// A path below the sandbox root, from names that are known to be good.
fn rel(parts: &[&str]) -> Result<RelPath, PlatformError> {
    RelPath::new(parts.iter().copied()).map_err(bad)
}

fn fixture_path(parts: &[&str]) -> Result<RelPath, PlatformError> {
    let mut all = vec![FIXTURE_DIR];
    all.extend_from_slice(parts);
    rel(&all)
}

/// The adapter for the made-up system. The only adapter a debug build has.
pub struct FixtureAdapter {
    root: Arc<FsRoot>,
    platform: Platform,
    home: RelPath,
    clock: Arc<dyn Clock>,
    generation: AtomicU64,
    /// One uninstall at a time.
    busy: Mutex<()>,
    /// Windows only: what an entry said about itself when its made-up uninstaller ran. The
    /// install folder and the names it was known by. In memory, like the real adapter's.
    recorded: Mutex<HashMap<AppKey, (RelPath, Vec<String>)>>,
}

impl std::fmt::Debug for FixtureAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FixtureAdapter")
            .field("platform", &self.platform)
            .field("root", &self.root.display_path(&RelPath::root()))
            .finish_non_exhaustive()
    }
}

impl FixtureAdapter {
    /// Opens the fixture in `root`. Refuses a root that is not a sandbox (`NotASandbox`), a
    /// sandbox that holds no fixture, and a fixture that plays another system (`BadFixture`).
    pub fn open(root: Arc<FsRoot>, platform: Platform) -> Result<FixtureAdapter, PlatformError> {
        if root.mode() != RootMode::Sandbox {
            return Err(PlatformError::NotASandbox);
        }
        let marker = match root.read_file(&fixture_path(&[FIXTURE_MARKER])?, 256) {
            Ok(bytes) => bytes,
            Err(FsError::NotFound) => return Err(bad("the sandbox holds no fixture")),
            Err(e) => return Err(e.into()),
        };
        if String::from_utf8_lossy(&marker).lines().next() != Some(FIXTURE_MARKER_LINE) {
            return Err(bad("the fixture marker has an unknown first line"));
        }
        let system = root.read_file(&fixture_path(&[SYSTEM_FILE])?, MAX_RECORD_BYTES)?;
        let system: SystemFile = serde_json::from_slice(&system)
            .map_err(|e| bad(format!("{SYSTEM_FILE} cannot be read: {e}")))?;
        if system.v != FORMAT {
            return Err(bad(format!("{SYSTEM_FILE} has an unknown format")));
        }
        if system.platform != platform {
            return Err(bad(format!(
                "the fixture plays {:?}, not {platform:?}",
                system.platform
            )));
        }
        Ok(FixtureAdapter {
            root,
            platform,
            home: rel(&[HOME_DIR])?,
            clock: Arc::new(SystemClock),
            generation: AtomicU64::new(0),
            busy: Mutex::new(()),
            recorded: Mutex::new(HashMap::new()),
        })
    }

    /// Opens the sandbox folder `dir` and the fixture in it. `NotASandbox` when the folder
    /// does not hold the sandbox marker.
    pub fn open_dir(dir: &Path, platform: Platform) -> Result<FixtureAdapter, PlatformError> {
        let root = FsRoot::open_sandbox(dir)?;
        Self::open(Arc::new(root), platform)
    }

    /// Uses `clock` for the time of an inventory. Without it the system's clock is read.
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// The empty folder kept for the engine's own data.
    pub fn data_dir(&self) -> Result<RelPath, PlatformError> {
        rel(&[DATA_DIR])
    }

    /// Everything the fixture knows about one application. `NotFound` when it is not installed.
    pub fn inspect(&self, app: &AppKey) -> Result<FixtureApp, PlatformError> {
        self.find(app).map(|(_, found)| found)
    }

    /// Plays a restart of the made-up machine: every uninstall that waited for one is finished.
    /// Returns how many applications were removed.
    pub fn restart(&self, permit: &MutationPermit) -> Result<u32, PlatformError> {
        check_permit(permit)?;
        let _guard = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        let private = self.private(permit)?;
        let mut removed = 0;
        for (file, app) in self.load()? {
            if app.restart_pending {
                self.remove_app(permit, &private, &file, &app)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    fn private(&self, permit: &MutationPermit) -> Result<PrivateDir, PlatformError> {
        Ok(self
            .root
            .open_private_dir(permit, &rel(&[FIXTURE_DIR])?, FIXTURE_MARKER)?)
    }

    fn exists(&self, path: &RelPath) -> Result<bool, PlatformError> {
        match self.root.stat(path) {
            Ok(_) => Ok(true),
            Err(FsError::NotFound) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// Every record file with its name, sorted by the application's key.
    fn load(&self) -> Result<Vec<(String, FixtureApp)>, PlatformError> {
        let mut out = Vec::new();
        for (name, stat) in self.root.list_dir(&fixture_path(&[APPS])?)? {
            let Some(stem) = name.strip_suffix(".json") else {
                return Err(bad(format!("{APPS}/{name} is not a record file")));
            };
            if stat.kind != spidercleaner_core::ObjectKind::File {
                return Err(bad(format!("{APPS}/{name} is not a file")));
            }
            let bytes = self
                .root
                .read_file(&fixture_path(&[APPS, &name])?, MAX_RECORD_BYTES)?;
            let file: AppFile = serde_json::from_slice(&bytes)
                .map_err(|e| bad(format!("{APPS}/{name} cannot be read: {e}")))?;
            if file.v != FORMAT {
                return Err(bad(format!("{APPS}/{name} has an unknown format")));
            }
            let mut app = file.app;
            if app.record.key.source.platform() != self.platform {
                return Err(bad(format!("{APPS}/{name} is from another system")));
            }
            app.restart_pending = self.exists(&fixture_path(&[PENDING, stem])?)?;
            out.push((name, app));
        }
        out.sort_by(|a, b| a.1.record.key.cmp(&b.1.record.key));
        if out
            .windows(2)
            .any(|w| w[0].1.record.key == w[1].1.record.key)
        {
            return Err(bad("two records name the same application"));
        }
        Ok(out)
    }

    fn find(&self, key: &AppKey) -> Result<(String, FixtureApp), PlatformError> {
        self.load()?
            .into_iter()
            .find(|(_, app)| &app.record.key == key)
            .ok_or(PlatformError::NotFound)
    }

    /// Takes the application's files and its record out of the made-up system.
    fn remove_app(
        &self,
        permit: &MutationPermit,
        private: &PrivateDir,
        file: &str,
        app: &FixtureApp,
    ) -> Result<(), PlatformError> {
        let stem = file.strip_suffix(".json").unwrap_or(file);
        for (index, path) in app.install.iter().enumerate() {
            let stat = match self.root.stat(path) {
                Ok(stat) => stat,
                Err(FsError::NotFound) => continue,
                Err(e) => return Err(e.into()),
            };
            // A root cannot delete. The object is moved into the fixture's own folder first,
            // and removed there.
            let slot = format!("{stem}-{index}");
            let inside = rel(&[REMOVED, &slot])?;
            remove_if_there(private, permit, &inside)?;
            self.root.rename_noreplace(
                permit,
                path,
                &fixture_path(&[REMOVED, &slot])?,
                stat.identity,
            )?;
            private.remove_tree(permit, &inside)?;
        }
        remove_if_there(private, permit, &rel(&[PENDING, stem])?)?;
        private.remove_tree(permit, &rel(&[APPS, file])?)?;
        Ok(())
    }

    /// Lets the time of the made-up uninstaller pass. False when it was stopped.
    fn run_for(&self, app: &FixtureApp, cancel: &CancelToken) -> bool {
        let mut left = Duration::from_millis(app.delay_ms);
        while !left.is_zero() {
            if app.cancellable && cancel.is_cancelled() {
                return false;
            }
            let step = left.min(SLICE);
            std::thread::sleep(step);
            left -= step;
        }
        !(app.cancellable && cancel.is_cancelled())
    }
}

fn check_permit(permit: &MutationPermit) -> Result<(), PlatformError> {
    match permit.scope() {
        PermitScope::Sandbox => Ok(()),
        PermitScope::RealRoots => Err(PlatformError::Fs(FsError::PermitMismatch)),
    }
}

fn remove_if_there(
    private: &PrivateDir,
    permit: &MutationPermit,
    below: &RelPath,
) -> Result<(), PlatformError> {
    match private.remove_tree(permit, below) {
        Ok(()) | Err(FsError::NotFound) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

impl PlatformAdapter for FixtureAdapter {
    fn kind(&self) -> AdapterKind {
        AdapterKind::Fixture
    }

    fn platform(&self) -> Platform {
        self.platform
    }

    fn root(&self) -> &Arc<FsRoot> {
        &self.root
    }

    fn home(&self) -> &RelPath {
        &self.home
    }

    fn inventory(&self) -> Result<Inventory, PlatformError> {
        let apps = self
            .load()?
            .into_iter()
            .map(|(_, app)| app.record)
            .collect();
        let complete = !self.exists(&fixture_path(&[INCOMPLETE])?)?;
        Ok(Inventory {
            generation: self.generation.fetch_add(1, Ordering::SeqCst) + 1,
            taken_at_ms: self.clock.now_unix_ms(),
            complete,
            apps,
        })
    }

    fn preflight(&self, app: &AppKey) -> Result<Preflight, PlatformError> {
        let inventory = self.inventory()?;
        let record = inventory.find(app).ok_or(PlatformError::NotFound)?.clone();
        let mut blockers = record.blockers.clone();
        // A source the played system does not have cannot be uninstalled by it. `load` refuses
        // such a record already, so this only guards a later change.
        if record.key.source.platform() != self.platform
            && !blockers.contains(&BlockReason::UnsupportedSource)
        {
            blockers.push(BlockReason::UnsupportedSource);
        }
        Ok(Preflight {
            app: record,
            inventory_generation: inventory.generation,
            blockers,
        })
    }

    fn native_uninstall(
        &self,
        permit: &MutationPermit,
        app: &AppRecord,
        cancel: &CancelToken,
    ) -> Result<NativeOutcome, PlatformError> {
        check_permit(permit)?;
        let _guard = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        let (file, found) = self.find(&app.key)?;
        if let Some(blocker) = found.record.blockers.first() {
            return Err(PlatformError::Blocked(*blocker));
        }
        if found.restart_pending {
            // The uninstaller already ran. It has nothing more to do before the restart.
            return Ok(NativeOutcome::NeedsRestart);
        }
        if cancel.is_cancelled() {
            return Ok(NativeOutcome::Cancelled);
        }
        if !self.run_for(&found, cancel) {
            return Ok(NativeOutcome::Cancelled);
        }
        if builder::registry_entry(app.key.source) {
            let dir = builder::windows_install_dir(&self.home, app.key.scope, &found.record.name)?;
            let names = [Some(&found.record.name), found.record.publisher.as_ref()]
                .into_iter()
                .flatten()
                .cloned()
                .collect();
            self.recorded
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(app.key.clone(), (dir, names));
        }
        match found.behaviour {
            Behaviour::Succeeds => {
                let private = self.private(permit)?;
                self.remove_app(permit, &private, &file, &found)?;
                Ok(NativeOutcome::Succeeded)
            }
            Behaviour::Fails { exit_code } => Ok(NativeOutcome::Failed {
                exit_code: Some(exit_code),
                message: format!("The uninstaller ended with code {exit_code}."),
            }),
            Behaviour::Cancelled => Ok(NativeOutcome::Cancelled),
            Behaviour::SaysDoneButStays => Ok(NativeOutcome::Succeeded),
            Behaviour::NeedsRestart => {
                let stem = file.strip_suffix(".json").unwrap_or(&file);
                self.root
                    .write_new_file(permit, &fixture_path(&[PENDING, stem])?, b"")?;
                Ok(NativeOutcome::NeedsRestart)
            }
            Behaviour::InventoryIncomplete => {
                let private = self.private(permit)?;
                self.remove_app(permit, &private, &file, &found)?;
                match self
                    .root
                    .write_new_file(permit, &fixture_path(&[INCOMPLETE])?, b"")
                {
                    Ok(()) | Err(FsError::AlreadyExists) => {}
                    Err(e) => return Err(e.into()),
                }
                Ok(NativeOutcome::Succeeded)
            }
        }
    }

    /// The made-up Windows keeps the same kind of record as the real adapter: the folder a
    /// program was installed into and its names. A folder of the user is a path below the
    /// root, and it is claimed by another owner when another installed program's folder is
    /// the same, lies in it or holds it. A folder for all users is only named.
    fn recorded_traces(&self, app: &AppKey) -> Result<RecordedTraces, PlatformError> {
        let record = self
            .recorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(app)
            .cloned();
        let Some((dir, names)) = record else {
            return Ok(RecordedTraces::default());
        };
        let installed = self.load()?;
        if installed.iter().any(|(_, other)| &other.record.key == app) {
            return Ok(RecordedTraces::default());
        }
        let install_dir = match app.scope {
            Scope::CurrentUser => {
                let mut other_owner = false;
                for (_, other) in &installed {
                    let key = &other.record.key;
                    if builder::registry_entry(key.source) {
                        let theirs = builder::windows_install_dir(
                            &self.home,
                            key.scope,
                            &other.record.name,
                        )?;
                        other_owner |= theirs.starts_with(&dir) || dir.starts_with(&theirs);
                    }
                }
                Some(RecordedDir::Below {
                    path: dir,
                    other_owner,
                })
            }
            Scope::Machine => match self.root.stat(&dir) {
                Ok(_) => Some(RecordedDir::Outside(OutsideLeftover {
                    display_path: self.root.display_path(&dir).to_string_lossy().into_owned(),
                    reason: OutsideReason::NeedsAdministrator,
                })),
                Err(_) => None,
            },
        };
        Ok(RecordedTraces { install_dir, names })
    }

    /// The made-up system draws a picture from the identifier of an installed application.
    /// Nothing is stored: a record file stays as small as it was. One application of the
    /// sample system has no picture, so that the window's tile with a letter is seen too.
    fn icon(&self, app: &AppKey) -> Result<Option<AppIcon>, PlatformError> {
        match self.find(app) {
            Ok(_) => Ok(icons::icon_for(self.platform, app.id.as_str())),
            Err(PlatformError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The made-up system says a made-up size for each sample application: a fixed number
    /// from the table of the sample system, as a real system reads one from its records.
    /// Nothing is measured: the files in the test folder are a few kilobytes each. `None`
    /// for an application that is not installed (also right after its uninstall), for the
    /// one sample application that has no size, and for an application that is not of the
    /// sample system. One sample application always answers "more than", so that the
    /// window's wording for it is seen too.
    fn size(&self, app: &AppKey) -> Result<Option<AppSize>, PlatformError> {
        match self.find(app) {
            Ok(_) => {}
            Err(PlatformError::NotFound) => return Ok(None),
            Err(e) => return Err(e),
        }
        let id = app.id.as_str();
        Ok(sample::size(self.platform, id).map(|bytes| AppSize {
            bytes,
            complete: id != sample::size_incomplete(self.platform),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_json_are_stable() {
        let json = |b: Behaviour| serde_json::to_string(&b).unwrap();
        assert_eq!(json(Behaviour::Succeeds), r#"{"kind":"succeeds"}"#);
        assert_eq!(
            json(Behaviour::Fails { exit_code: 3 }),
            r#"{"kind":"fails","exitCode":3}"#
        );
        assert_eq!(
            json(Behaviour::SaysDoneButStays),
            r#"{"kind":"says-done-but-stays"}"#
        );
        for behaviour in [
            Behaviour::Succeeds,
            Behaviour::Fails { exit_code: -1 },
            Behaviour::Cancelled,
            Behaviour::SaysDoneButStays,
            Behaviour::NeedsRestart,
            Behaviour::InventoryIncomplete,
        ] {
            let text = json(behaviour);
            assert_eq!(serde_json::from_str::<Behaviour>(&text).unwrap(), behaviour);
        }
    }

    #[test]
    fn a_record_file_holds_the_record_and_the_script() {
        let text = r#"{"v":1,"record":{"key":{"source":"flatpak","scope":"current-user",
            "id":"org.example.Reader"},"name":"Reader","version":null,"publisher":null,
            "blockers":["running"]},"behaviour":{"kind":"needs-restart"},"delayMs":5,
            "cancellable":false,"install":[["home","x"]]}"#;
        let file: AppFile = serde_json::from_str(text).unwrap();
        assert_eq!(file.v, 1);
        assert_eq!(file.app.behaviour, Behaviour::NeedsRestart);
        assert_eq!(file.app.delay_ms, 5);
        assert!(!file.app.cancellable);
        assert!(!file.app.restart_pending);
        assert_eq!(file.app.install[0].to_string(), "home/x");
        // What is written can be read again.
        let again: AppFile = serde_json::from_slice(&serde_json::to_vec(&file).unwrap()).unwrap();
        assert_eq!(again.app, file.app);
        // A path that leaves the sandbox cannot even be read.
        assert!(serde_json::from_str::<AppFile>(&text.replace("\"x\"", "\"..\"")).is_err());
    }

    #[test]
    fn the_system_clock_is_not_zero() {
        assert!(SystemClock.now_unix_ms() > 1_700_000_000_000);
    }
}
