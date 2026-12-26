//! `AppCore`, the one state of the app: the gate, the mode, the engine, the plans that wait,
//! the proofs of removal, the job slot and the last report.
//!
//! Everything a command does is a method here. The methods block: the commands call them from
//! a blocking thread. Nothing here knows Tauri, so all of it is tested with a test folder, a
//! consent that answers by itself and events that are only recorded.
//!
//! Three rules:
//!
//! - **The mode is decided once.** A development identifier runs the fixture adapter in a test
//!   folder below its own data folder. A release build under the released identifier runs the
//!   adapter of this computer's system: that is opened in `system_mode.rs`, a file that exists
//!   in release builds only. Every other build has no engine. This file never asks for a permit
//!   for real folders and names no adapter.
//! - **A plan runs only after [`Consent::ask`] said yes in the same call.** The dialog is made
//!   from the plan Rust kept, and the engine is started with the digest of that same copy.
//! - **One job.** Whatever changes something takes the job slot first.

use crate::consent::{
    Consent, JOB_STILL_RUNNING, MAX_LISTED, PromptContext, prompt_for_plan, prompt_for_rebuild,
    prompt_for_reset,
};
use crate::dto::{
    AccessGapId, AppDataView, AppDetailView, AppLabel, AppSizeView, AppStateView, AppsView,
    ConfirmedStateView, DataState, EngineStateView, ErrorCode, HistoryView, IpcError, PlanView,
    RecoverySource, RecoveryView, RemovalsView, RemovedAppView, RunOutcomeView, RunningJobView,
    ScanView, UnavailableReason, UninstallChoice,
};
use crate::events::Events;
use crate::icons::IconCache;
use crate::observer::{JobObserver, SharedSlot, Slot, SlotGuard, lock as lock_slot};
use crate::sample::{self, Opened};
use crate::sizes::{MAX_DATA_MEASUREMENTS, MAX_SIZE_MEASUREMENTS, Measuring, SizeCache, Turns};
use crate::views::{self, Names, Originals, Owners, Paths, ScanContext};
use spidercleaner_core::{
    AppKey, BuildSafety, CancelToken, CandidateId, Clock, ItemId, JobId, PermitScope, Plan,
    PlanAction, PlanId, PlanKind, Platform, RelPath, ScanId, VerifiedRemoval, exact_id,
};
use spidercleaner_engine::{EngineError, EnginePorts, EntryState, RecoveryError, StartupReport};
use spidercleaner_platform::{AppIcon, PlatformError, UninstallOptions, UninstallPreview};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

/// How many plans wait for their confirmation at most. The oldest is discarded for a ninth.
pub const MAX_WAITING_PLANS: usize = 8;
/// The most jobs `list_history` returns.
pub const MAX_HISTORY: u32 = 500;

/// Whether a test folder can be opened here. `spidercleaner-fsops` opens one on Unix and on
/// Windows.
pub const CAN_SANDBOX: bool = cfg!(any(unix, windows));

/// What a build runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeDecision {
    /// Made-up applications in a test folder.
    Sample(Platform),
    /// The real applications of this computer. Only for a build whose gate allows real folders:
    /// a release build under the released identifier.
    System(Platform),
    Unavailable(UnavailableReason),
}

/// The mode of a build. `can_sandbox` is whether this system can open a test folder: every
/// system the app is built for can.
///
/// `real_roots` is the answer of the safety gate (`BuildSafety::may_act_on_real_roots`): only
/// then the real system is used, and then never the sample data.
///
/// Only a development identifier gets the sample data. A released identifier never does,
/// whatever the build kind: it shows the real system or that nothing is available, never
/// sample applications as if they were real.
pub fn decide_mode(
    dev_identifier: bool,
    real_roots: bool,
    platform: Option<Platform>,
    can_sandbox: bool,
) -> ModeDecision {
    if real_roots {
        return match platform {
            Some(platform) => ModeDecision::System(platform),
            None => ModeDecision::Unavailable(UnavailableReason::NoAdapter),
        };
    }
    if !dev_identifier {
        return ModeDecision::Unavailable(UnavailableReason::NoAdapter);
    }
    match platform {
        Some(platform) if can_sandbox => ModeDecision::Sample(platform),
        _ => ModeDecision::Unavailable(UnavailableReason::SampleUnsupported),
    }
}

/// What `AppCore` is made from.
pub struct CoreParts {
    pub safety: BuildSafety,
    /// The app's own data folder. Only read when the identifier is a development one.
    pub app_data_dir: PathBuf,
    /// The user's home folder and the folder for the engine's data on a real system. Only read
    /// by a release build under the released identifier. `None` when the system named none.
    pub system_dirs: Option<SystemDirs>,
    pub consent: Arc<dyn Consent>,
    pub events: Arc<dyn Events>,
    pub clock: Arc<dyn Clock>,
}

/// Where a released build works: see `system_mode.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemDirs {
    /// The user's home folder: the root of the engine.
    pub home: PathBuf,
    /// The folder for `engine.lock`, the database and the recovery folder. It must lie below
    /// `home`.
    pub data: PathBuf,
}

enum EngineState {
    Open(Arc<Opened>),
    Unavailable(UnavailableReason),
}

struct Inner {
    engine: EngineState,
    /// The plans that wait for `run_plan`, oldest first. Rust's own copies.
    plans: VecDeque<Plan>,
    /// The proofs of removal of this run, by the job that made them. In memory only.
    removals: BTreeMap<JobId, VerifiedRemoval>,
    /// What the adapter said an uninstall will do, by the plan it was worked out for. The
    /// native confirmation is written from this copy.
    previews: BTreeMap<PlanId, UninstallPreview>,
    report: StartupReport,
    read_only: bool,
    journal_damaged: Option<u64>,
}

pub struct AppCore {
    safety: BuildSafety,
    app_data_dir: PathBuf,
    system_dirs: Option<SystemDirs>,
    consent: Arc<dyn Consent>,
    events: Arc<dyn Events>,
    clock: Arc<dyn Clock>,
    slot: SharedSlot,
    inner: Mutex<Inner>,
    /// The icons of this run, in memory only. Its own lock: an icon read waits for no job.
    /// Shared with the helper thread that reads an icon before an uninstall.
    icons: Arc<IconCache>,
    /// What the tests see of the reads from the adapter.
    icon_probe: ReadProbe,
    /// The sizes of this run, in memory only. Its own lock: a size waits for no job.
    sizes: SizeCache,
    size_probe: ReadProbe,
    /// At most four sizes are measured at once, whoever asks. A fifth waits its turn.
    size_turns: Turns,
    /// At most two measurements of "data it keeps" at once.
    data_turns: Turns,
    /// The applications whose data is being measured. Nothing of it is kept: the folders
    /// change while the application runs.
    data_measuring: Measuring,
    data_probe: ReadProbe,
    /// Held while a state is read and sent, so the window gets the states in the order they
    /// were true. Without it a thread could read "a job runs", lose the race against the end
    /// of that job, and send its older state last.
    announcing: Mutex<()>,
}

/// How long the start of an uninstall waits for the icon of the application. A read can hang
/// for ever (a Linux desktop file may name a picture on a dead network path), and an
/// uninstall must not wait for a picture.
const ICON_WAIT_BEFORE_UNINSTALL: std::time::Duration = std::time::Duration::from_secs(2);

/// Lets the tests count the reads of one kind (icons, sizes, data) that reach the adapter or
/// the engine, and hold one up. A build that
/// is no test build has nothing in it.
#[derive(Clone, Default)]
struct ReadProbe {
    #[cfg(test)]
    reads: Arc<std::sync::atomic::AtomicUsize>,
    #[cfg(test)]
    before_read: Arc<Mutex<Option<BeforeRead>>>,
}

#[cfg(test)]
type BeforeRead = Arc<dyn Fn(&AppKey) + Send + Sync>;

impl ReadProbe {
    /// Called right before the adapter or the engine is asked about `app`.
    fn before_read(&self, _app: &AppKey) {
        #[cfg(test)]
        {
            self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let hook = self
                .before_read
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(hook) = hook {
                hook(_app);
            }
        }
    }
}

fn refused(code: ErrorCode, message: &str) -> IpcError {
    IpcError::new(code, message)
}

fn job_running() -> IpcError {
    refused(
        ErrorCode::JobRunning,
        "a job is running or a confirmation is open",
    )
}

impl AppCore {
    /// Decides the mode and, for a development identifier, opens or builds the test folder.
    pub fn start(parts: CoreParts) -> Arc<AppCore> {
        let core = AppCore {
            safety: parts.safety,
            app_data_dir: parts.app_data_dir,
            system_dirs: parts.system_dirs,
            consent: parts.consent,
            events: parts.events,
            clock: parts.clock,
            slot: SharedSlot::default(),
            inner: Mutex::new(Inner {
                engine: EngineState::Unavailable(UnavailableReason::NoAdapter),
                plans: VecDeque::new(),
                removals: BTreeMap::new(),
                previews: BTreeMap::new(),
                report: StartupReport::default(),
                read_only: false,
                journal_damaged: None,
            }),
            icons: Arc::new(IconCache::default()),
            icon_probe: ReadProbe::default(),
            sizes: SizeCache::default(),
            size_probe: ReadProbe::default(),
            size_turns: Turns::new(MAX_SIZE_MEASUREMENTS),
            data_turns: Turns::new(MAX_DATA_MEASUREMENTS),
            data_measuring: Measuring::default(),
            data_probe: ReadProbe::default(),
            announcing: Mutex::new(()),
        };
        let engine = core.open_engine();
        core.install(engine);
        Arc::new(core)
    }

    fn ports(&self) -> EnginePorts {
        let mut ports = EnginePorts::system();
        ports.clock = Arc::clone(&self.clock);
        ports.observer = Arc::new(JobObserver {
            slot: Arc::clone(&self.slot),
            events: Arc::clone(&self.events),
        });
        ports
    }

    fn open_engine(&self) -> EngineState {
        let decision = decide_mode(
            self.safety.dev_identifier(),
            self.safety.may_act_on_real_roots(),
            Platform::current(),
            CAN_SANDBOX,
        );
        match decision {
            ModeDecision::Unavailable(reason) => EngineState::Unavailable(reason),
            ModeDecision::System(platform) => self.open_system(platform),
            ModeDecision::Sample(_) => {
                match sample::open(&self.safety, &self.app_data_dir, self.ports()) {
                    Ok(system) => EngineState::Open(Arc::new(system)),
                    Err(reason) => EngineState::Unavailable(reason),
                }
            }
        }
    }

    /// Opens the engine on this computer. The code for it is compiled into release builds
    /// only. A debug build never gets here: its gate never allows real folders.
    #[cfg(not(debug_assertions))]
    fn open_system(&self, platform: Platform) -> EngineState {
        let Some(dirs) = &self.system_dirs else {
            return EngineState::Unavailable(UnavailableReason::OpenFailed);
        };
        match crate::system_mode::open(&self.safety, platform, dirs, self.ports()) {
            Ok(system) => EngineState::Open(Arc::new(system)),
            Err(reason) => EngineState::Unavailable(reason),
        }
    }

    #[cfg(debug_assertions)]
    fn open_system(&self, _platform: Platform) -> EngineState {
        let _ = &self.system_dirs;
        EngineState::Unavailable(UnavailableReason::NoAdapter)
    }

    /// Puts a freshly opened engine in place and forgets what belonged to the one before.
    fn install(&self, engine: EngineState) {
        let mut inner = self.inner();
        inner.plans.clear();
        inner.removals.clear();
        inner.previews.clear();
        self.icons.clear();
        self.sizes.clear();
        match &engine {
            EngineState::Open(system) => {
                let startup = system.engine.startup().clone();
                inner.read_only = startup.read_only;
                inner.journal_damaged = startup.journal_damaged;
                inner.report = startup;
            }
            EngineState::Unavailable(_) => {
                inner.read_only = false;
                inner.journal_damaged = None;
                inner.report = StartupReport::default();
            }
        }
        inner.engine = engine;
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn now(&self) -> u64 {
        self.clock.now_unix_ms()
    }

    /// True while the slot is not free: a job runs, a confirmation is open, or the app is
    /// being replaced by an update.
    pub fn slot_taken(&self) -> bool {
        !matches!(*lock_slot(&self.slot), Slot::Free)
    }

    /// True while a job runs or a confirmation is open. The window and the app do not close
    /// then. An update that is being installed does not keep the app open: it ends in the
    /// restart the person asked for.
    pub fn must_stay_open(&self) -> bool {
        matches!(
            *lock_slot(&self.slot),
            Slot::Confirming | Slot::Running { .. }
        )
    }

    /// Tells the person why the window or the app does not close. Does not wait.
    pub fn tell_job_still_running(&self) {
        self.consent.tell(JOB_STILL_RUNNING);
    }

    /// Takes the job slot for the install of an update and the restart after it. `None` while
    /// a job runs or a confirmation is open. While the returned value lives, no plan, run,
    /// reset or refresh can start.
    pub fn hold_for_restart(&self) -> Option<SlotGuard> {
        SlotGuard::take_for_restart(&self.slot)
    }

    fn take_slot(&self) -> Result<SlotGuard, IpcError> {
        SlotGuard::take(&self.slot).ok_or_else(job_running)
    }

    fn slot_must_be_free(&self) -> Result<(), IpcError> {
        if self.slot_taken() {
            Err(job_running())
        } else {
            Ok(())
        }
    }

    fn system(&self) -> Result<Arc<Opened>, IpcError> {
        match &self.inner().engine {
            EngineState::Open(system) => Ok(Arc::clone(system)),
            EngineState::Unavailable(_) => {
                Err(refused(ErrorCode::Unavailable, "this build has no engine"))
            }
        }
    }

    /// Whether leftovers can be moved on this system. Always in the test folder. On a real
    /// system only where the exact-identifier rule is switched on. The engine asks the same
    /// question again before every plan and every move.
    fn cleanup_available(system: &Opened) -> bool {
        system.sample() || exact_id::cleanup_enabled(PermitScope::RealRoots)
    }

    fn paths(system: &Opened) -> Paths {
        Paths {
            base: system.dir.clone(),
            home: system.adapter.home().clone(),
            backslash: system.platform == Platform::Windows,
        }
    }

    /// The names Rust knows: the removed applications, then the installed ones.
    fn names(system: &Opened) -> Result<Names, IpcError> {
        let mut names = Names::default();
        names.add_removed(&system.engine.removed_apps()?);
        for app in system.engine.inventory()?.apps {
            names.add(&app.key, &app.name, app.version.as_deref());
        }
        Ok(names)
    }

    /// Where each item of the recovery folder came from, and whose it is.
    fn items(system: &Opened) -> Result<(Originals, Owners), IpcError> {
        let mut originals = Originals::new();
        let mut owners = Owners::new();
        for item in system.engine.recovery_items()? {
            owners.insert(item.item, (item.app, item.category));
            originals.insert(item.item, item.original);
        }
        Ok((originals, owners))
    }

    /// Writes into the report which items need a person now, as the journal says. The report
    /// is from the last start, refresh or rebuild. A job since then may have changed the list.
    /// True when it changed.
    fn note_attention(&self, system: &Opened) -> bool {
        let Ok(items) = system.engine.recovery_items() else {
            return false;
        };
        let mut now: Vec<ItemId> = items
            .iter()
            .filter(|item| item.state == EntryState::NeedsAttention)
            .map(|item| item.item)
            .collect();
        now.sort();
        let mut inner = self.inner();
        let mut before = inner.report.needs_attention.clone();
        before.sort();
        if before == now {
            return false;
        }
        inner.report.needs_attention = now;
        true
    }

    fn journal_must_be_whole(&self) -> Result<(), IpcError> {
        match self.inner().journal_damaged {
            Some(line) => Err(refused(
                ErrorCode::JournalDamaged,
                "the journal of the recovery folder is damaged",
            )
            .with_detail(line.to_string())),
            None => Ok(()),
        }
    }

    /// What a job's end says about the lock and the journal.
    fn note<T>(&self, result: &Result<T, EngineError>) {
        let mut inner = self.inner();
        match result {
            Ok(_) => {
                inner.read_only = false;
                inner.journal_damaged = None;
            }
            Err(EngineError::Busy) => inner.read_only = true,
            Err(EngineError::Recovery(RecoveryError::JournalCorrupt { line })) => {
                inner.read_only = false;
                inner.journal_damaged = Some(*line);
            }
            Err(_) => {}
        }
    }

    /// Reads the state and sends it, as one step: see `announcing`.
    fn announce(&self) -> AppStateView {
        let _in_order = self.announcing.lock().unwrap_or_else(|e| e.into_inner());
        let state = self.state();
        self.events.app_state(&state);
        state
    }

    // ---- state ----

    /// `app_state`. Never fails: a build without an engine says so in the view.
    pub fn state(&self) -> AppStateView {
        let engine = {
            let inner = self.inner();
            match &inner.engine {
                EngineState::Open(system) if system.sample() => EngineStateView::Sample {
                    platform: system.platform,
                    read_only: inner.read_only,
                    journal_damaged: inner.journal_damaged,
                    sandbox_path: system.dir.display().to_string(),
                    report: Box::new((&inner.report).into()),
                },
                EngineState::Open(system) => EngineStateView::System {
                    platform: system.platform,
                    read_only: inner.read_only,
                    journal_damaged: inner.journal_damaged,
                    home_path: system.dir.display().to_string(),
                    report: Box::new((&inner.report).into()),
                    cleanup_available: Self::cleanup_available(system),
                },
                EngineState::Unavailable(reason) => EngineStateView::Unavailable {
                    reason: *reason,
                    can_reset_sample: *reason == UnavailableReason::SampleDamaged,
                },
            }
        };
        let job = match &*lock_slot(&self.slot) {
            Slot::Running { view, .. } => Some(view.clone()),
            Slot::Free | Slot::Confirming | Slot::Restarting => None,
        };
        AppStateView { engine, job }
    }

    /// `refresh_state`: takes the lock and brings unfinished work to a known state. A held
    /// lock and a damaged journal are states, not errors.
    pub fn refresh(&self) -> Result<AppStateView, IpcError> {
        let Ok(system) = self.system() else {
            return Ok(self.state());
        };
        let guard = self.take_slot()?;
        let result = system.engine.reconcile();
        self.note(&result);
        let outcome = match result {
            Ok(report) => {
                self.inner().report = report;
                self.note_attention(&system);
                Ok(())
            }
            Err(EngineError::Busy)
            | Err(EngineError::Recovery(RecoveryError::JournalCorrupt { .. })) => Ok(()),
            Err(e) => Err(IpcError::from(e)),
        };
        drop(guard);
        let state = self.announce();
        outcome.map(|()| state)
    }

    // ---- lists ----

    pub fn list_apps(&self) -> Result<AppsView, IpcError> {
        let system = self.system()?;
        let inventory = system.engine.inventory()?;
        // An application that is still listed may have been replaced since its icon was
        // read: it is read anew when the window asks next. The icons of applications that
        // are gone from the list stay, for the result, Recovery and History pages.
        self.icons
            .forget_listed(inventory.apps.iter().map(|app| &app.key));
        // The same for its size: an update makes it larger or smaller.
        self.sizes
            .forget_listed(inventory.apps.iter().map(|app| &app.key));
        Ok(AppsView {
            generation: inventory.generation,
            taken_at_ms: inventory.taken_at_ms,
            complete: inventory.complete,
            sample: system.sample(),
            apps: inventory.apps,
        })
    }

    /// `app_detail`: what the adapter says about one application: why it is read-only, how it
    /// would be uninstalled, where it is. The made-up system has nothing to add.
    pub fn app_detail(&self, app: &AppKey) -> Result<AppDetailView, IpcError> {
        let system = self.system()?;
        match system.adapter.detail(app) {
            Ok(detail) => Ok(AppDetailView {
                key: detail.key,
                read_only: detail.read_only,
                method: detail.method,
                // Below the home folder it is written from `~`, as every other place is. The
                // confirmation still shows the command line as it will run, in full.
                location: detail
                    .location
                    .map(|told| Self::paths(&system).shown_text(&told)),
            }),
            Err(PlatformError::Unsupported) => Ok(AppDetailView {
                key: app.clone(),
                read_only: Vec::new(),
                method: None,
                location: None,
            }),
            Err(e) => Err(IpcError::from(EngineError::from(e))),
        }
    }

    /// `app_icon`: the picture of one application, or `None` for "no icon". Never an error:
    /// a build without an engine, an application the system no longer knows and a read that
    /// failed all have no icon. Reads only.
    ///
    /// SpiderCleaner's own row gets the icon of this build, in every mode. Every other icon
    /// is asked from the adapter and then kept in memory until the list of applications is
    /// read anew with that application still in it. So an application that was uninstalled
    /// in this run still has its picture.
    ///
    /// While one read of an icon runs, a second call for the same application answers "no
    /// icon" at once. So a read that hangs holds one thread and no more.
    pub fn icon(&self, app: &AppKey) -> Option<Arc<AppIcon>> {
        self.icons.get(app, || {
            let system = self.system().ok()?;
            self.icon_probe.before_read(app);
            system.adapter.icon(app).ok().flatten()
        })
    }

    /// The icon of `app` for the pages that follow its uninstall, read while it is still
    /// there. The read runs on a helper thread and is waited for at most `wait`: a read that
    /// hangs must not hold up the uninstall. The helper may end later and keep its answer.
    fn icon_before_uninstall(
        &self,
        system: &Opened,
        app: &AppKey,
        wait: std::time::Duration,
    ) -> Option<Arc<AppIcon>> {
        // The helper holds the adapter only, not the engine: a helper that never ends must
        // not keep the engine's lock on the recovery folder.
        let adapter = Arc::clone(&system.adapter);
        let probe = self.icon_probe.clone();
        let key = app.clone();
        self.icons.get_within(app, wait, move || {
            probe.before_read(&key);
            adapter.icon(&key).ok().flatten()
        })
    }

    #[cfg(test)]
    pub(crate) fn icon_reads(&self) -> usize {
        self.icon_probe
            .reads
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Runs `hook` right before every read of an icon from the adapter, on the reading thread.
    #[cfg(test)]
    pub(crate) fn test_before_icon_read(&self, hook: impl Fn(&AppKey) + Send + Sync + 'static) {
        *self
            .icon_probe
            .before_read
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(hook));
    }

    /// `app_size`: how large one application is. Never an error: a build without an engine,
    /// an application the system no longer knows and a read that failed are all "not known".
    /// Reads only.
    ///
    /// The answer is kept in memory until the list of applications is read anew with that
    /// application still in it. "Not known" is not kept. While one measurement of an
    /// application runs, a second call for it answers "not known" at once.
    ///
    /// At most [`MAX_SIZE_MEASUREMENTS`] measurements run at once. A further one waits on
    /// its own thread until one ends. A size that is in memory is answered without waiting.
    pub fn size(&self, app: &AppKey) -> AppSizeView {
        self.sizes
            .get(app, || {
                // No lock is held here: the memory's lock is free while this runs. Given
                // back at every way out, also when the adapter panics.
                let _turn = self.size_turns.wait();
                let system = self.system().ok()?;
                self.size_probe.before_read(app);
                system.adapter.size(app).ok().flatten()
            })
            .into()
    }

    /// `app_data`: what an installed application keeps under its exact identifier, as text
    /// and numbers for its details. Never an error, and nothing is kept: the folders change
    /// while the application runs. Reads only: it takes no job slot, makes no plan and no
    /// scan, and asks nobody anything.
    ///
    /// While a job runs or a confirmation is open the answer is "busy" and nothing is
    /// measured: the job may be moving the very folders. The same while another call
    /// measures the same application. An application that is not listed any more is "gone".
    /// So is one the engine could not look at: a measurement is never worth an error banner,
    /// and the app keeps no log to write it to.
    ///
    /// At most [`MAX_DATA_MEASUREMENTS`] measurements run at once. A further one waits on
    /// its own thread until one ends, and then asks again whether a job runs.
    pub fn data(&self, app: &AppKey) -> AppDataView {
        let Ok(system) = self.system() else {
            return AppDataView::without_places(DataState::Gone);
        };
        if self.slot_taken() {
            return AppDataView::without_places(DataState::Busy);
        }
        // Dropped at every way out of here, also when the engine panics.
        let Some(_measuring) = self.data_measuring.begin(app) else {
            return AppDataView::without_places(DataState::Busy);
        };
        // No lock is held while this waits. Given back at every way out, also on a panic.
        let _turn = self.data_turns.wait();
        // A job may have begun while this waited for its turn.
        if self.slot_taken() {
            return AppDataView::without_places(DataState::Busy);
        }
        self.data_probe.before_read(app);
        match system.engine.measure_data(app) {
            Ok(measure) => measure.into(),
            Err(_) => AppDataView::without_places(DataState::Gone),
        }
    }

    /// How many measurements run right now: sizes, and data.
    #[cfg(test)]
    pub(crate) fn measurements_running(&self) -> (usize, usize) {
        (self.size_turns.count(), self.data_turns.count())
    }

    #[cfg(test)]
    pub(crate) fn size_reads(&self) -> usize {
        self.size_probe
            .reads
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    #[cfg(test)]
    pub(crate) fn data_reads(&self) -> usize {
        self.data_probe
            .reads
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Runs `hook` right before every size is asked from the adapter, on the asking thread.
    #[cfg(test)]
    pub(crate) fn test_before_size_read(&self, hook: impl Fn(&AppKey) + Send + Sync + 'static) {
        *self
            .size_probe
            .before_read
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(hook));
    }

    /// Runs `hook` right before the engine measures the data of an application.
    #[cfg(test)]
    pub(crate) fn test_before_data_read(&self, hook: impl Fn(&AppKey) + Send + Sync + 'static) {
        *self
            .data_probe
            .before_read
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(hook));
    }

    pub fn list_removals(&self) -> Result<RemovalsView, IpcError> {
        let system = self.system()?;
        let mut rows = system.engine.removed_apps()?;
        rows.sort_by_key(|row| std::cmp::Reverse(row.verified_at_ms));
        let inner = self.inner();
        Ok(RemovalsView {
            removed: rows
                .into_iter()
                .map(|row| RemovedAppView {
                    can_scan: inner.removals.contains_key(&row.job),
                    job: row.job,
                    app: row.app,
                    name: row.name,
                    version: row.version,
                    verified_at_ms: row.verified_at_ms,
                })
                .collect(),
        })
    }

    pub fn list_recovery(&self) -> Result<RecoveryView, IpcError> {
        let system = self.system()?;
        let (damaged, orphans) = {
            let inner = self.inner();
            (
                inner.journal_damaged.is_some(),
                inner.report.orphans.clone(),
            )
        };
        let paths = Self::paths(&system);
        let names = Self::names(&system)?;
        let entries = |items: &[spidercleaner_engine::RecoveryItem]| {
            items
                .iter()
                .map(|item| views::recovery_entry(item, &names, &paths))
                .collect()
        };
        let from_manifests = || -> Result<RecoveryView, IpcError> {
            let index = system.engine.recovery_items_from_manifests()?;
            Ok(RecoveryView {
                source: RecoverySource::Manifests,
                items: entries(&index.items),
                unreadable: index.unreadable,
                orphans: Vec::new(),
            })
        };
        if damaged {
            return from_manifests();
        }
        match system.engine.recovery_items() {
            Ok(items) => {
                // The count beside "Recovery" and this list are the same reading.
                if self.note_attention(&system) {
                    self.announce();
                }
                Ok(RecoveryView {
                    source: RecoverySource::Journal,
                    items: entries(&items),
                    unreadable: Vec::new(),
                    orphans,
                })
            }
            // Damaged since the last look: say so in the state and show what the folders hold.
            Err(EngineError::Recovery(RecoveryError::JournalCorrupt { line })) => {
                self.inner().journal_damaged = Some(line);
                self.announce();
                from_manifests()
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn list_history(&self, limit: u32) -> Result<HistoryView, IpcError> {
        if !(1..=MAX_HISTORY).contains(&limit) {
            return Err(refused(
                ErrorCode::BadArgument,
                "the limit is from 1 to 500",
            ));
        }
        let system = self.system()?;
        let names = Self::names(&system)?;
        let paths = Self::paths(&system);
        let entries = system.engine.history(limit)?;
        // A plan that cannot be read names nothing.
        let plans: Vec<Option<Plan>> = entries
            .iter()
            .map(|entry| {
                let id = entry.job.plan?;
                Some(system.engine.plan(id).ok().flatten()?.0)
            })
            .collect();
        // Where each item came from and whose it is: from what lies in the recovery folder
        // now, and from the plans of these jobs that moved items in. A restore or a purge
        // names only the item.
        let mut origins: BTreeMap<ItemId, (RelPath, AppKey)> = BTreeMap::new();
        if let Ok(items) = system.engine.recovery_items() {
            for item in items {
                origins.insert(item.item, (item.original, item.app));
            }
        }
        for plan in plans.iter().flatten() {
            let Some(app) = &plan.body().app else {
                continue;
            };
            for action in &plan.body().actions {
                if let PlanAction::Quarantine { item, path, .. } = action {
                    origins.insert(*item, (path.clone(), app.clone()));
                }
            }
        }
        let mut jobs = Vec::new();
        for (entry, plan) in entries.iter().zip(&plans) {
            let mut shown: BTreeMap<u32, String> = BTreeMap::new();
            let mut owners: Vec<&AppKey> = Vec::new();
            for (index, row) in &entry.actions {
                let planned = plan.as_ref().and_then(|plan| {
                    plan.body()
                        .actions
                        .get(usize::try_from(*index).unwrap_or(usize::MAX))
                });
                let item = match planned {
                    Some(PlanAction::Restore { item, .. } | PlanAction::Purge { item, .. }) => {
                        Some(*item)
                    }
                    _ => row.item,
                };
                let origin = item.and_then(|item| origins.get(&item));
                let path = match planned {
                    Some(PlanAction::Quarantine { path, .. }) => Some(path),
                    Some(PlanAction::Restore { to, .. }) => Some(to),
                    Some(PlanAction::NativeUninstall { .. }) => None,
                    Some(PlanAction::Purge { .. }) | None => origin.map(|(path, _)| path),
                };
                if let Some(path) = path {
                    shown.insert(*index, paths.shown(path));
                }
                if let Some((_, app)) = origin
                    && !owners.contains(&app)
                {
                    owners.push(app);
                }
            }
            // The application of a job is the one its plan names. A restore or a purge names
            // none: then it is the application of its items, when they all belong to one.
            let app: Option<AppLabel> = plan
                .as_ref()
                .and_then(|plan| plan.body().app.as_ref())
                .or(match owners.as_slice() {
                    [one] => Some(*one),
                    _ => None,
                })
                .map(|key| names.label(key));
            jobs.push(views::history_job(entry, app, &shown));
        }
        Ok(HistoryView { jobs })
    }

    // ---- plans ----

    fn ready_to_plan(&self) -> Result<Arc<Opened>, IpcError> {
        let system = self.system()?;
        self.slot_must_be_free()?;
        self.journal_must_be_whole()?;
        Ok(system)
    }

    /// Keeps Rust's copy of a new plan and returns its review.
    fn keep(
        &self,
        system: &Opened,
        plan: Plan,
        preview: Option<UninstallPreview>,
    ) -> Result<PlanView, IpcError> {
        let view = (|| {
            let names = Self::names(system)?;
            let originals = if plan.body().kind == PlanKind::Purge {
                Self::items(system)?.0
            } else {
                Originals::new()
            };
            views::plan_view(&plan, &names, &originals, &Self::paths(system)).ok_or_else(|| {
                refused(
                    ErrorCode::UnknownItem,
                    "an item of the plan is no longer in the recovery folder",
                )
            })
        })();
        let view = match view {
            Ok(view) => view,
            Err(e) => {
                // A plan that cannot be shown is never run.
                let _ = system.engine.discard_plan(plan.body().id);
                return Err(e);
            }
        };
        let mut view = view;
        view.preview = preview.clone();
        let dropped = {
            let mut inner = self.inner();
            if let Some(preview) = preview {
                inner.previews.insert(plan.body().id, preview);
            }
            inner.plans.push_back(plan);
            let mut dropped = Vec::new();
            while inner.plans.len() > MAX_WAITING_PLANS {
                dropped.extend(inner.plans.pop_front());
            }
            for old in &dropped {
                inner.previews.remove(&old.body().id);
            }
            dropped
        };
        for old in dropped {
            let _ = system.engine.discard_plan(old.body().id);
        }
        Ok(view)
    }

    /// `plan_uninstall`. On a real system the adapter first works out what the uninstall will
    /// do, with what the person chose, and keeps that answer: it starts nothing later that no
    /// longer matches it. The made-up system has no previews.
    pub fn plan_uninstall(
        &self,
        app: &AppKey,
        choice: UninstallChoice,
    ) -> Result<PlanView, IpcError> {
        let system = self.ready_to_plan()?;
        let preview = match system
            .adapter
            .prepare_uninstall(app, &UninstallOptions::from(choice))
        {
            Ok(preview) => Some(preview),
            Err(PlatformError::Unsupported) => None,
            Err(e) => return Err(IpcError::from(EngineError::from(e))),
        };
        let plan = system.engine.plan_uninstall(app)?;
        self.keep(&system, plan, preview)
    }

    /// A fresh scan for the application of that uninstall job. The proof of removal is the
    /// one Rust kept: the window names the job and nothing else.
    pub fn scan_leftovers(&self, removal: JobId) -> Result<ScanView, IpcError> {
        let system = self.system()?;
        self.slot_must_be_free()?;
        let proof = self
            .inner()
            .removals
            .get(&removal)
            .cloned()
            .ok_or_else(|| {
                refused(
                    ErrorCode::RemovalNotOnHand,
                    "the proof of this removal is not in memory any more",
                )
            })?;
        let scan = system.engine.scan_leftovers(&proof)?;
        let removed = system.engine.removed_apps()?;
        let app = removed
            .iter()
            .find(|row| row.job == removal)
            .map(|row| AppLabel {
                key: row.app.clone(),
                name: Some(row.name.clone()),
                version: row.version.clone(),
            })
            .unwrap_or_else(|| AppLabel {
                key: scan.app.clone(),
                name: None,
                version: None,
            });
        let context = if system.sample() {
            ScanContext::SAMPLE
        } else {
            ScanContext {
                cleanup_available: Self::cleanup_available(&system),
                // The places of macOS that cannot be read without it are the containers.
                access_gap: (system.platform == Platform::Macos)
                    .then_some(AccessGapId::MacFullDiskAccess),
            }
        };
        // What the application named as its folder and what lies where nothing is moved:
        // told, never offered. The adapter is asked now, as for the scan.
        let outside = system.engine.remains_outside(&proof)?;
        Ok(views::scan_view(
            &scan,
            removal,
            app,
            &Self::paths(&system),
            context,
            outside,
        ))
    }

    pub fn plan_cleanup(
        &self,
        scan: ScanId,
        candidates: &[CandidateId],
    ) -> Result<PlanView, IpcError> {
        nothing_selected(candidates.is_empty())?;
        let system = self.ready_to_plan()?;
        // Where leftovers are only shown, the engine refuses too. Said here in plain words.
        if !Self::cleanup_available(&system) {
            return Err(refused(
                ErrorCode::NotSelectable,
                "leftovers cannot be moved on this system",
            ));
        }
        let plan = system.engine.plan_cleanup(scan, candidates)?;
        self.keep(&system, plan, None)
    }

    pub fn plan_restore(&self, items: &[ItemId]) -> Result<PlanView, IpcError> {
        nothing_selected(items.is_empty())?;
        let system = self.ready_to_plan()?;
        let plan = system.engine.plan_restore(items)?;
        self.keep(&system, plan, None)
    }

    pub fn plan_purge(&self, items: &[ItemId]) -> Result<PlanView, IpcError> {
        nothing_selected(items.is_empty())?;
        too_many_to_name(items.len())?;
        let system = self.ready_to_plan()?;
        let plan = system.engine.plan_purge(items)?;
        self.keep(&system, plan, None)
    }

    pub fn plan_purge_changed(&self, items: &[ItemId]) -> Result<PlanView, IpcError> {
        nothing_selected(items.is_empty())?;
        too_many_to_name(items.len())?;
        let system = self.ready_to_plan()?;
        let plan = system.engine.plan_purge_changed(items)?;
        self.keep(&system, plan, None)
    }

    /// Forgets a waiting plan. An unknown plan is no error.
    pub fn discard_plan(&self, plan: PlanId) {
        let known = {
            let mut inner = self.inner();
            let before = inner.plans.len();
            inner.plans.retain(|p| p.body().id != plan);
            inner.previews.remove(&plan);
            inner.plans.len() != before
        };
        if known && let Ok(system) = self.system() {
            let _ = system.engine.discard_plan(plan);
        }
    }

    /// The slot as a confirmation takes it. For the tests of the close and exit guards.
    #[cfg(test)]
    pub(crate) fn test_take_slot(&self) -> Option<SlotGuard> {
        self.take_slot().ok()
    }

    /// Lets go of the engine, and with it of every handle into the data folder. For tests
    /// whose app keeps this state alive after the test: Tauri does not give its managed
    /// state back when a test app is dropped, and Windows cannot remove a temp folder while
    /// a handle into it is open.
    #[cfg(test)]
    pub(crate) fn test_close(&self) {
        self.install(EngineState::Unavailable(UnavailableReason::OpenFailed));
    }

    #[cfg(test)]
    pub(crate) fn waiting_plans(&self) -> Vec<PlanId> {
        self.inner().plans.iter().map(|p| p.body().id).collect()
    }

    // ---- jobs ----

    /// `run_plan`: the native confirmation, then the job. The only way a plan is ever run.
    ///
    /// The window names a plan. The text of the dialog and the digest the engine is started
    /// with both come from the copy Rust kept when it made that plan.
    pub fn run_plan(&self, id: PlanId) -> Result<RunOutcomeView, IpcError> {
        let system = self.system()?;
        // 1. Only a plan that waits.
        let waits = |inner: &Inner| inner.plans.iter().any(|p| p.body().id == id);
        if !waits(&self.inner()) {
            return Err(refused(ErrorCode::UnknownPlan, "no such plan is waiting"));
        }
        // 2. The slot. From here every other plan, run, reset and update restart is refused.
        let guard = self.take_slot()?;
        let (plan, preview) = {
            let mut inner = self.inner();
            let at = inner.plans.iter().position(|p| p.body().id == id);
            let plan = at.and_then(|at| inner.plans.remove(at));
            (plan, inner.previews.remove(&id))
        };
        let plan =
            plan.ok_or_else(|| refused(ErrorCode::UnknownPlan, "no such plan is waiting"))?;
        let discard = || {
            let _ = system.engine.discard_plan(id);
        };
        if let Err(e) = self.journal_must_be_whole() {
            discard();
            return Err(e);
        }
        // 3. Past its time.
        if self.now() >= plan.body().expires_at_ms {
            discard();
            return Err(refused(
                ErrorCode::PlanExpired,
                "the plan was not started in time",
            ));
        }
        // A plan that deletes for good is never longer than its dialog can name.
        if plan.body().kind == PlanKind::Purge
            && let Err(e) = too_many_to_name(plan.body().actions.len())
        {
            discard();
            return Err(e);
        }
        // 4. Ask, with what Rust holds.
        let context = (|| {
            let (originals, owners) = match plan.body().kind {
                PlanKind::Purge | PlanKind::Restore => Self::items(&system)?,
                PlanKind::Uninstall | PlanKind::Cleanup => (Originals::new(), Owners::new()),
            };
            Ok::<_, IpcError>(PromptContext {
                names: Self::names(&system)?,
                originals,
                owners,
                paths: Self::paths(&system),
                sample: system.sample(),
                preview: preview.clone(),
            })
        })();
        let context = match context {
            Ok(context) => context,
            Err(e) => {
                discard();
                return Err(e);
            }
        };
        let prompt = prompt_for_plan(&plan, &context);
        // 5. No: the plan can never be started.
        if !self.consent.ask(&prompt) {
            discard();
            return Ok(RunOutcomeView::Declined { plan: id });
        }
        // 6. Yes: run Rust's own copy with its own digest.
        let cancel = CancelToken::new();
        guard.run(
            RunningJobView {
                plan: id,
                kind: plan.body().kind.into(),
                job: None,
                stage: None,
                done: 0,
                total: u32::try_from(plan.body().actions.len()).unwrap_or(u32::MAX),
                cancel_requested: false,
                started_at_ms: self.now(),
            },
            cancel.clone(),
        );
        self.announce();
        let result = if plan.body().kind == PlanKind::Uninstall {
            let label = match plan.body().actions.first() {
                Some(PlanAction::NativeUninstall { app, version }) => {
                    let mut label = context.names.label(app);
                    label.version = version.clone();
                    label
                }
                _ => AppLabel {
                    key: plan.body().app.clone().ok_or_else(|| {
                        refused(ErrorCode::PlanInvalid, "the plan names no application")
                    })?,
                    name: None,
                    version: None,
                },
            };
            // The picture is read now, while the application is still there, and kept for the
            // pages that follow. No icon is no reason to stop, and neither is a read that
            // does not end.
            let icon = self.icon_before_uninstall(&system, &label.key, ICON_WAIT_BEFORE_UNINSTALL);
            let result = system.engine.run_uninstall(id, plan.digest(), &cancel);
            // The window may have read the list anew while the job ran, with the application
            // still in it. That forgot the picture. It is put back for the pages that follow.
            if let Some(icon) = &icon {
                self.icons.keep(&label.key, icon);
            }
            self.note(&result);
            result.map(|summary| {
                // 7. The proof of removal stays in Rust, under the job that made it.
                if let Some(proof) = &summary.removal {
                    self.inner().removals.insert(summary.job, proof.clone());
                }
                views::uninstall_result(&summary, label)
            })
        } else {
            let result = system.engine.apply(id, plan.digest(), &cancel);
            self.note(&result);
            result.map(|summary| views::actions_result(&summary, &context.paths))
        };
        // A start that met a held lock did not use the plan up.
        if matches!(result, Err(EngineError::Busy)) {
            let mut inner = self.inner();
            if let Some(preview) = preview {
                inner.previews.insert(id, preview);
            }
            inner.plans.push_back(plan);
        }
        // What the job left in need of a person, before the window hears that it ended.
        self.note_attention(&system);
        drop(guard);
        self.announce();
        Ok(RunOutcomeView::Finished {
            result: Box::new(result?),
        })
    }

    /// `cancel_job`: asks the running job to stop between two actions. False when none runs.
    pub fn cancel_job(&self) -> bool {
        let asked = match &mut *lock_slot(&self.slot) {
            Slot::Running { view, cancel } => {
                cancel.cancel();
                view.cancel_requested = true;
                true
            }
            Slot::Free | Slot::Confirming | Slot::Restarting => false,
        };
        if asked {
            self.announce();
        }
        asked
    }

    /// `rebuild_journal`: the native confirmation, then a new journal. The only way out of a
    /// damaged journal.
    pub fn rebuild_journal(&self) -> Result<ConfirmedStateView, IpcError> {
        let system = self.system()?;
        let guard = self.take_slot()?;
        let (read_only, damaged) = {
            let inner = self.inner();
            (inner.read_only, inner.journal_damaged)
        };
        if read_only {
            return Err(refused(
                ErrorCode::Busy,
                "another process holds the data folder",
            ));
        }
        let result = match damaged {
            // Nothing is damaged: there is nothing to confirm and nothing to set aside.
            None => system.engine.reconcile(),
            Some(line) => {
                let home = Self::paths(&system).home_shown();
                if !self.consent.ask(&prompt_for_rebuild(line, Some(&home))) {
                    return Ok(ConfirmedStateView::Declined);
                }
                system.engine.rebuild_journal()
            }
        };
        self.note(&result);
        if let Ok(report) = &result {
            self.inner().report = report.clone();
            self.note_attention(&system);
        }
        drop(guard);
        let state = self.announce();
        result?;
        Ok(ConfirmedStateView::Done {
            state: Box::new(state),
        })
    }

    /// True when this build runs on sample data: the test folder is open, or it is damaged and
    /// may be reset. Every other start without an engine is not one, also in a development
    /// build: a full disk (a reset needs room too), a folder that could not be opened, a system
    /// without made-up applications. `reset_sample_data` and `sample_play_restart` then answer
    /// `sample-only`, as the stand-in of the web interface does, and ask nothing.
    fn sample_build(&self) -> bool {
        self.safety.dev_identifier()
            && match &self.inner().engine {
                EngineState::Open(_) => true,
                EngineState::Unavailable(reason) => *reason == UnavailableReason::SampleDamaged,
            }
    }

    fn sample_only() -> IpcError {
        refused(
            ErrorCode::SampleOnly,
            "only a development build has sample data",
        )
    }

    /// `reset_sample_data`: the native confirmation, then a fresh test folder.
    pub fn reset_sample_data(&self) -> Result<ConfirmedStateView, IpcError> {
        if !self.sample_build() {
            return Err(Self::sample_only());
        }
        let guard = self.take_slot()?;
        if self.inner().read_only {
            return Err(refused(
                ErrorCode::Busy,
                "another process holds the data folder",
            ));
        }
        let sandbox = self.app_data_dir.join(sample::SANDBOX_DIR);
        if !self.consent.ask(&prompt_for_reset(&sandbox)) {
            return Ok(ConfirmedStateView::Declined);
        }
        // Drop the engine, the adapter, the waiting plans and the proofs of removal. This
        // closes the database and the lock file.
        let old = {
            let mut inner = self.inner();
            inner.plans.clear();
            inner.removals.clear();
            inner.previews.clear();
            std::mem::replace(
                &mut inner.engine,
                EngineState::Unavailable(UnavailableReason::SampleDamaged),
            )
        };
        if let EngineState::Open(mut system) = old {
            // A list that is being read still holds the engine for a moment.
            for _ in 0..200 {
                match Arc::try_unwrap(system) {
                    Ok(owned) => {
                        drop(owned);
                        break;
                    }
                    Err(shared) => {
                        system = shared;
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                }
            }
        }
        let set_aside = sample::set_aside(&self.safety, &self.app_data_dir, self.now());
        let engine = match set_aside {
            Ok(_) => self.open_engine(),
            Err(_) => EngineState::Unavailable(UnavailableReason::SampleDamaged),
        };
        self.install(engine);
        // The old folder goes last, with every check of `sample::may_remove`.
        sample::remove_old(&self.safety, &self.app_data_dir);
        drop(guard);
        let state = self.announce();
        Ok(ConfirmedStateView::Done {
            state: Box::new(state),
        })
    }

    /// `sample_play_restart`: finishes the uninstalls of the made-up system that wait for a
    /// restart. No dialog: the person confirmed each of them, and only the test folder changes.
    pub fn sample_play_restart(&self) -> Result<u32, IpcError> {
        if !self.sample_build() {
            return Err(Self::sample_only());
        }
        let system = self.system()?;
        let guard = self.take_slot()?;
        if self.inner().read_only {
            return Err(refused(
                ErrorCode::Busy,
                "another process holds the data folder",
            ));
        }
        let Some(fixture) = &system.fixture else {
            return Err(Self::sample_only());
        };
        let removed = fixture
            .restart(&self.safety.sandbox_permit())
            .map_err(|e| IpcError::from(EngineError::from(e)));
        drop(guard);
        removed
    }
}

/// A plan that deletes for good names every item in its dialog, so it takes at most
/// [`MAX_LISTED`] items. The window asks again for the rest: one dialog for each part.
fn too_many_to_name(count: usize) -> Result<(), IpcError> {
    if count > MAX_LISTED {
        Err(refused(
            ErrorCode::TooManyItems,
            "more items than one confirmation can name",
        )
        .with_detail(MAX_LISTED.to_string()))
    } else {
        Ok(())
    }
}

fn nothing_selected(empty: bool) -> Result<(), IpcError> {
    if empty {
        Err(refused(ErrorCode::NothingSelected, "nothing was chosen"))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
