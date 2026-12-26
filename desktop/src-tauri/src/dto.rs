//! The JSON the window gets and sends: one type per shape, and the one error type of every command.
//!
//! The same shapes are in `desktop/src/ipc.ts`. The files in `desktop/contract/` are JSON that both
//! sides test against. The design is in `docs/architecture.md`, section 12. Change all of them
//! together.
//!
//! Three rules shape these types:
//!
//! - **They are views.** Nothing here can be turned back into a plan, a scan or a proof of removal.
//!   The window sends IDs, and Rust acts on its own copies. Only what the window may choose is
//!   `Deserialize`: an [`AppKey`], IDs, [`SettingsChange`], [`LinkId`] and [`DocumentId`].
//! - **No file identity leaves Rust.** Device and inode numbers do not fit a JavaScript number,
//!   and the window has no use for them. A view carries `bytes` and `entries` instead of a
//!   fingerprint.
//! - **Paths come twice.** `path` is the path below the root, name by name, for keys. `displayPath`
//!   is the text for people, made by Rust (`~/Library/Caches/...`). The window never builds a path.

use serde::{Deserialize, Serialize};
use spidercleaner_core::exact_id::OutsideLeftover;
use spidercleaner_core::{
    AppKey, BlockReason, CandidateId, Category, Classification, Evidence, ItemId, JobId,
    JobOutcome, JobState, NativeOutcome, NotRemoved, ObjectKind, PlaceId, PlanDigest, PlanError,
    PlanId, PlanKind, Platform, RelPath, ScanId, SkipReason,
};
use spidercleaner_engine::{
    ActionKind, ActionOutcome, DataMeasure, EngineError, EntryState, JobKind, Progress, Reason,
    RecoveryError, Stage, StartupReport,
};
use spidercleaner_platform::{
    AccessGap, AppSize, PlatformError, ReadOnlyReason, UninstallMethod, UninstallOptions,
    UninstallPreview,
};

// ---- Names ----------------------------------------------------------------------------------

/// Every command the window may call, in the order of `contract/commands.json`. `build.rs` has
/// the same list (a build script cannot read this crate) and `capabilities/main.json` grants
/// each one. A test compares all of them.
pub const COMMANDS: &[&str] = &[
    "app_state",
    "refresh_state",
    "list_apps",
    "list_removals",
    "list_recovery",
    "list_history",
    "app_detail",
    "app_icon",
    "app_size",
    "app_data",
    "plan_uninstall",
    "scan_leftovers",
    "plan_cleanup",
    "plan_restore",
    "plan_purge",
    "plan_purge_changed",
    "discard_plan",
    "run_plan",
    "cancel_job",
    "rebuild_journal",
    "reset_sample_data",
    "sample_play_restart",
    "get_settings",
    "set_settings",
    "about_info",
    "about_document",
    "open_link",
    "open_settings",
    "update_state",
    "update_check",
    "update_download",
    "update_restart",
];

/// Sent with an [`AppStateView`] whenever it changes.
pub const EVENT_APP_STATE: &str = "app-state";
/// Sent with a [`JobProgressView`] between two actions of a job.
pub const EVENT_JOB_PROGRESS: &str = "job-progress";
/// Sent with an [`UpdateStateView`] whenever it changes.
pub const EVENT_UPDATE_STATE: &str = "update-state";

/// Sent with a [`NavigateView`] when a menu item of the app's menu bar was chosen.
pub const EVENT_NAVIGATE: &str = "navigate";

/// The events Rust sends to the main window. The window sends none.
pub const EVENTS: &[&str] = &[
    EVENT_APP_STATE,
    EVENT_JOB_PROGRESS,
    EVENT_UPDATE_STATE,
    EVENT_NAVIGATE,
];

// ---- Errors ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    /// There is no engine in this build or this start.
    Unavailable,
    /// Another process holds the lock of the data folder.
    Busy,
    /// This app is running a job.
    JobRunning,
    JournalDamaged,
    UnknownPlan,
    PlanExpired,
    PlanNotReady,
    PlanInvalid,
    UnknownApp,
    Blocked,
    NotRemoved,
    /// The proof of removal lives in memory only. It is gone after a restart.
    RemovalNotOnHand,
    UnknownScan,
    UnknownCandidate,
    NotSelectable,
    NothingSelected,
    UnknownItem,
    ItemNotReady,
    NotChanged,
    /// More items than one confirmation can name. The detail is the most it takes.
    TooManyItems,
    WrongRoot,
    /// The system refused a step because a permission is missing. The detail names it.
    PermissionNeeded,
    /// What the uninstall would remove is no longer what was confirmed. Nothing was started.
    PreviewChanged,
    /// The uninstall was not prepared, or its preparation is too old. Nothing was started.
    NotPrepared,
    /// A question to the system failed, or a program of the system could not be started.
    SystemFailed,
    BadArgument,
    /// Asked of a build that does not run on sample data.
    SampleOnly,
    /// The safety gate says no: a debug build or a development identifier.
    UpdateUnavailable,
    UpdateNotReady,
    LinkUnavailable,
    DocumentUnavailable,
    /// The disk is full. What was moved before is in the recovery folder, nothing is lost.
    DiskFull,
    Storage,
    Internal,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 34] = [
        ErrorCode::Unavailable,
        ErrorCode::Busy,
        ErrorCode::JobRunning,
        ErrorCode::JournalDamaged,
        ErrorCode::UnknownPlan,
        ErrorCode::PlanExpired,
        ErrorCode::PlanNotReady,
        ErrorCode::PlanInvalid,
        ErrorCode::UnknownApp,
        ErrorCode::Blocked,
        ErrorCode::NotRemoved,
        ErrorCode::RemovalNotOnHand,
        ErrorCode::UnknownScan,
        ErrorCode::UnknownCandidate,
        ErrorCode::NotSelectable,
        ErrorCode::NothingSelected,
        ErrorCode::UnknownItem,
        ErrorCode::ItemNotReady,
        ErrorCode::NotChanged,
        ErrorCode::TooManyItems,
        ErrorCode::WrongRoot,
        ErrorCode::PermissionNeeded,
        ErrorCode::PreviewChanged,
        ErrorCode::NotPrepared,
        ErrorCode::SystemFailed,
        ErrorCode::BadArgument,
        ErrorCode::SampleOnly,
        ErrorCode::UpdateUnavailable,
        ErrorCode::UpdateNotReady,
        ErrorCode::LinkUnavailable,
        ErrorCode::DocumentUnavailable,
        ErrorCode::DiskFull,
        ErrorCode::Storage,
        ErrorCode::Internal,
    ];
}

/// What a refused command rejects with. Every command returns `Result<_, IpcError>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcError {
    pub code: ErrorCode,
    /// Plain English for a log. The window does not show it and does not decide from it.
    pub message: String,
    /// What the code is about, in the stored text of the value: the plan state, the block
    /// reason, why a removal is not verified, the item state, or the damaged line.
    pub detail: Option<String>,
}

impl IpcError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// The stored text of a value that is written as one JSON string (its kebab-case name).
fn text<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(text)) => text,
        _ => String::from("unknown"),
    }
}

impl From<EngineError> for IpcError {
    fn from(e: EngineError) -> Self {
        let message = e.to_string();
        let plain = |code| IpcError::new(code, message.clone());
        match e {
            EngineError::Busy => plain(ErrorCode::Busy),
            EngineError::UnknownPlan => plain(ErrorCode::UnknownPlan),
            EngineError::PlanNotReady(state) => {
                plain(ErrorCode::PlanNotReady).with_detail(text(&state))
            }
            EngineError::Plan(PlanError::Expired) => plain(ErrorCode::PlanExpired),
            EngineError::Plan(_) => plain(ErrorCode::PlanInvalid),
            EngineError::WrongRoot => plain(ErrorCode::WrongRoot),
            EngineError::NotRemoved(reason) => {
                plain(ErrorCode::NotRemoved).with_detail(text(&reason))
            }
            EngineError::Blocked(reason)
            | EngineError::Platform(PlatformError::Blocked(reason)) => {
                plain(ErrorCode::Blocked).with_detail(text(&reason))
            }
            EngineError::UnknownScan => plain(ErrorCode::UnknownScan),
            EngineError::UnknownCandidate => plain(ErrorCode::UnknownCandidate),
            EngineError::NotSelectable => plain(ErrorCode::NotSelectable),
            EngineError::UnknownItem | EngineError::Recovery(RecoveryError::UnknownItem) => {
                plain(ErrorCode::UnknownItem)
            }
            EngineError::ItemNotReady(state)
            | EngineError::Recovery(RecoveryError::WrongState { state }) => {
                plain(ErrorCode::ItemNotReady).with_detail(state.as_str())
            }
            EngineError::NotChanged => plain(ErrorCode::NotChanged),
            EngineError::Recovery(RecoveryError::JournalCorrupt { line }) => {
                plain(ErrorCode::JournalDamaged).with_detail(line.to_string())
            }
            EngineError::Platform(PlatformError::NotFound) => plain(ErrorCode::UnknownApp),
            EngineError::Platform(PlatformError::Access(gap)) => {
                plain(ErrorCode::PermissionNeeded).with_detail(text(&gap))
            }
            EngineError::Platform(PlatformError::PreviewChanged) => {
                plain(ErrorCode::PreviewChanged)
            }
            EngineError::Platform(PlatformError::NotPrepared) => plain(ErrorCode::NotPrepared),
            EngineError::Platform(PlatformError::Query(_) | PlatformError::Command(_)) => {
                plain(ErrorCode::SystemFailed)
            }
            e if e.disk_is_full() => plain(ErrorCode::DiskFull),
            EngineError::BadDataDir
            | EngineError::NotASandbox
            | EngineError::Lock(_)
            | EngineError::Recovery(_)
            | EngineError::Store(_)
            | EngineError::Platform(_)
            | EngineError::Fs(_) => plain(ErrorCode::Storage),
            EngineError::InjectedCrash | EngineError::Stopped => plain(ErrorCode::Internal),
        }
    }
}

// ---- Small values ---------------------------------------------------------------------------

/// An application as Rust knows it by name. `name` is `None` when no record of it is left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppLabel {
    pub key: AppKey,
    pub name: Option<String>,
    pub version: Option<String>,
}

/// What a job does. The engine's `JobKind`, with its stored text as the JSON form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum JobKindView {
    Uninstall,
    Cleanup,
    Restore,
    Purge,
    Reconcile,
}

impl From<JobKind> for JobKindView {
    fn from(kind: JobKind) -> Self {
        match kind {
            JobKind::Uninstall => JobKindView::Uninstall,
            JobKind::Cleanup => JobKindView::Cleanup,
            JobKind::Restore => JobKindView::Restore,
            JobKind::Purge => JobKindView::Purge,
            JobKind::Reconcile => JobKindView::Reconcile,
        }
    }
}

impl From<PlanKind> for JobKindView {
    fn from(kind: PlanKind) -> Self {
        JobKind::from(kind).into()
    }
}

/// Where a job is. The engine's `Stage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StageView {
    Preflight,
    NativeUninstall,
    Verify,
    Quarantine,
    Restore,
    Purge,
}

impl From<Stage> for StageView {
    fn from(stage: Stage) -> Self {
        match stage {
            Stage::Preflight => StageView::Preflight,
            Stage::NativeUninstall => StageView::NativeUninstall,
            Stage::Verify => StageView::Verify,
            Stage::Quarantine => StageView::Quarantine,
            Stage::Restore => StageView::Restore,
            Stage::Purge => StageView::Purge,
        }
    }
}

/// Which kind of action a result belongs to. The engine's `ActionKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ActionKindView {
    NativeUninstall,
    Quarantine,
    Restore,
    Purge,
}

impl From<ActionKind> for ActionKindView {
    fn from(kind: ActionKind) -> Self {
        match kind {
            ActionKind::NativeUninstall => ActionKindView::NativeUninstall,
            ActionKind::Quarantine => ActionKindView::Quarantine,
            ActionKind::Restore => ActionKindView::Restore,
            ActionKind::Purge => ActionKindView::Purge,
        }
    }
}

/// How one action ended. The engine's `ActionOutcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ActionOutcomeView {
    Done,
    Skipped,
    RolledBack,
    Failed,
    Cancelled,
}

impl From<ActionOutcome> for ActionOutcomeView {
    fn from(outcome: ActionOutcome) -> Self {
        match outcome {
            ActionOutcome::Done => ActionOutcomeView::Done,
            ActionOutcome::Skipped => ActionOutcomeView::Skipped,
            ActionOutcome::RolledBack => ActionOutcomeView::RolledBack,
            ActionOutcome::Failed => ActionOutcomeView::Failed,
            ActionOutcome::Cancelled => ActionOutcomeView::Cancelled,
        }
    }
}

/// Why an action did not do what the plan said. JSON: `{"kind":"skip","code":"stale"}`,
/// `{"kind":"needs-attention"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "code", rename_all = "kebab-case")]
pub enum ReasonView {
    Skip(SkipReason),
    NotRemoved(NotRemoved),
    Blocked(BlockReason),
    NeedsAttention,
    /// A restore that was done. The content is not what was moved in.
    ChangedInRecovery,
}

impl From<Reason> for ReasonView {
    fn from(reason: Reason) -> Self {
        match reason {
            Reason::Skip(code) => ReasonView::Skip(code),
            Reason::NotRemoved(code) => ReasonView::NotRemoved(code),
            Reason::Blocked(code) => ReasonView::Blocked(code),
            Reason::NeedsAttention => ReasonView::NeedsAttention,
            Reason::ChangedInRecovery => ReasonView::ChangedInRecovery,
        }
    }
}

// ---- The state of the app -------------------------------------------------------------------

/// What the last look at the data folder found and did. The engine's `StartupReport` without
/// what [`EngineStateView`] says itself.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupView {
    pub interrupted_jobs: u32,
    pub interrupted_plans: u32,
    pub changed_items: u32,
    pub needs_attention: Vec<ItemId>,
    pub orphans: Vec<String>,
    pub adopted: Vec<ItemId>,
    pub expired_plans: u32,
    pub index_rebuilt: bool,
    pub journal_rebuilt: Option<JournalRebuiltView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalRebuiltView {
    /// The first line that could not be used.
    pub line: u64,
    /// The name the damaged file has now, in the recovery folder.
    pub kept_as: String,
}

fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

impl From<&StartupReport> for StartupView {
    fn from(report: &StartupReport) -> Self {
        Self {
            interrupted_jobs: count(report.interrupted_jobs.len()),
            interrupted_plans: count(report.interrupted_plans.len()),
            changed_items: count(report.changed.len()),
            needs_attention: report.needs_attention.clone(),
            orphans: report.orphans.clone(),
            adopted: report.adopted.clone(),
            expired_plans: report.expired_plans,
            index_rebuilt: report.index_rebuilt,
            journal_rebuilt: report
                .journal_rebuilt
                .as_ref()
                .map(|set_aside| JournalRebuiltView {
                    line: set_aside.line,
                    kept_as: set_aside.kept_as.clone(),
                }),
        }
    }
}

/// Why there is no engine in this window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnavailableReason {
    /// A build that may not act on this computer and has no sample data: a release build under
    /// another identifier than the released one, or a system no adapter is written for.
    NoAdapter,
    /// A development build on a system where no test folder can be made (Windows, for now).
    SampleUnsupported,
    /// A development build whose test folder cannot be opened.
    SampleDamaged,
    /// The home folder does not lie on a local drive (Windows: a profile on a network path).
    /// The engine works by handle below the home folder, and that needs a local drive.
    HomeNotLocal,
    /// The disk, or the user's quota, has no room left, so the engine could not open its data.
    /// The window says so, because the cure is another one: free some space and start again.
    DiskFull,
    /// The engine could not be opened for another reason.
    OpenFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "mode",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum EngineStateView {
    /// The engine runs on made-up applications in a test folder.
    Sample {
        platform: Platform,
        read_only: bool,
        journal_damaged: Option<u64>,
        sandbox_path: String,
        report: Box<StartupView>,
    },
    /// The engine runs on this computer: the real applications and the user's own folders.
    /// Only a release build under the released identifier.
    System {
        platform: Platform,
        read_only: bool,
        journal_damaged: Option<u64>,
        /// The user's home folder, for showing.
        home_path: String,
        report: Box<StartupView>,
        /// False where leftovers are only shown and cannot be moved: on Windows, and where the
        /// exact-identifier rule is switched off for real folders.
        cleanup_available: bool,
    },
    Unavailable {
        reason: UnavailableReason,
        can_reset_sample: bool,
    },
}

/// The one job this app is running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningJobView {
    pub plan: PlanId,
    pub kind: JobKindView,
    /// `None` until the engine has started the job.
    pub job: Option<JobId>,
    pub stage: Option<StageView>,
    pub done: u32,
    pub total: u32,
    pub cancel_requested: bool,
    pub started_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStateView {
    pub engine: EngineStateView,
    pub job: Option<RunningJobView>,
}

/// Payload of [`EVENT_JOB_PROGRESS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobProgressView {
    pub job: JobId,
    pub kind: JobKindView,
    pub stage: StageView,
    pub done: u32,
    pub total: u32,
}

impl From<&Progress> for JobProgressView {
    fn from(progress: &Progress) -> Self {
        Self {
            job: progress.job,
            kind: progress.kind.into(),
            stage: progress.stage.into(),
            done: progress.done,
            total: progress.total,
        }
    }
}

/// Where a menu item leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum NavTarget {
    Settings,
    About,
}

/// Payload of [`EVENT_NAVIGATE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigateView {
    pub to: NavTarget,
}

// ---- Applications ---------------------------------------------------------------------------

/// One reading of the list of applications. `apps` are the core's `AppRecord`s as they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppsView {
    pub generation: u64,
    pub taken_at_ms: u64,
    pub complete: bool,
    /// True when these are made-up applications.
    pub sample: bool,
    pub apps: Vec<spidercleaner_core::AppRecord>,
}

/// An application whose removal was verified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovedAppView {
    pub job: JobId,
    pub app: AppKey,
    pub name: String,
    pub version: Option<String>,
    pub verified_at_ms: u64,
    /// True only while this process still holds the proof of removal.
    pub can_scan: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalsView {
    pub removed: Vec<RemovedAppView>,
}

/// What the adapter says about one application for its detail panel. In sample mode the
/// made-up system has nothing to add: `readOnly` is empty and the rest is `null`, and the
/// window goes by the record's blockers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDetailView {
    pub key: AppKey,
    /// Why the application is listed and cannot be uninstalled from here. Empty: it can.
    pub read_only: Vec<ReadOnlyReason>,
    pub method: Option<UninstallMethod>,
    /// Where it is installed, as a text for people. Never a path to act on.
    pub location: Option<String>,
}

/// How large one application is, as its system says or as its files add up. The answer of
/// `app_size`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSizeView {
    /// `null`: not known. The window writes a dash then, never zero.
    pub bytes: Option<u64>,
    /// False: `bytes` is a lower bound ("more than"). True when the size is not known.
    pub complete: bool,
}

impl AppSizeView {
    pub const NOT_KNOWN: AppSizeView = AppSizeView {
        bytes: None,
        complete: true,
    };
}

impl From<Option<AppSize>> for AppSizeView {
    fn from(size: Option<AppSize>) -> Self {
        match size {
            Some(size) => AppSizeView {
                bytes: Some(size.bytes),
                complete: size.complete,
            },
            None => AppSizeView::NOT_KNOWN,
        }
    }
}

/// What `app_data` can say about one application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DataState {
    /// The places were looked at. `places` may be empty: it keeps nothing there.
    Measured,
    /// Nothing can be said for this kind of application: no folder would prove by its name
    /// that it is this application's.
    Unsupported,
    /// Not now: a job runs or a confirmation is open, or the same application is being
    /// measured already.
    Busy,
    /// The application is not in the list any more, or could not be looked at.
    Gone,
}

/// One folder or file an installed application keeps under its exact identifier. Text and
/// numbers for showing: no path to act on, no identity, nothing a plan could name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataPlaceView {
    pub display_path: String,
    /// `null`: it is there and was not measured.
    pub bytes: Option<u64>,
    pub entries: Option<u64>,
}

/// "Data it keeps": the answer of `app_data`. For showing only. Nothing in it can be chosen,
/// planned or moved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDataView {
    pub state: DataState,
    /// In the engine's order. Empty unless `state` is `measured`.
    pub places: Vec<DataPlaceView>,
    /// The known `bytes` of the places added up.
    pub total_bytes: u64,
    /// False: `total_bytes` is a lower bound ("more than").
    pub complete: bool,
}

impl AppDataView {
    /// An answer without numbers.
    pub fn without_places(state: DataState) -> Self {
        AppDataView {
            state,
            places: Vec::new(),
            total_bytes: 0,
            complete: true,
        }
    }
}

impl From<DataMeasure> for AppDataView {
    fn from(measure: DataMeasure) -> Self {
        if !measure.supported {
            return AppDataView::without_places(DataState::Unsupported);
        }
        let places: Vec<DataPlaceView> = measure
            .places
            .into_iter()
            .map(|place| DataPlaceView {
                display_path: place.display_path,
                bytes: place.bytes,
                entries: place.entries,
            })
            .collect();
        AppDataView {
            state: DataState::Measured,
            total_bytes: places
                .iter()
                .filter_map(|place| place.bytes)
                .fold(0, u64::saturating_add),
            places,
            complete: measure.complete,
        }
    }
}

/// What the person chose for one uninstall, besides the application. The argument of
/// `plan_uninstall`. A missing field is "no".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct UninstallChoice {
    /// Linux, apt: also remove the package's settings for the whole system (`purge`).
    pub remove_system_settings: bool,
}

impl From<UninstallChoice> for UninstallOptions {
    fn from(choice: UninstallChoice) -> Self {
        UninstallOptions {
            remove_system_settings: choice.remove_system_settings,
        }
    }
}

/// The name of a permission page of the system's settings. The argument of `open_settings`.
/// Rust holds the address: the window names one of these and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccessGapId {
    MacAppManagement,
    MacFullDiskAccess,
}

impl From<AccessGapId> for AccessGap {
    fn from(id: AccessGapId) -> Self {
        match id {
            AccessGapId::MacAppManagement => AccessGap::MacAppManagement,
            AccessGapId::MacFullDiskAccess => AccessGap::MacFullDiskAccess,
        }
    }
}

impl From<AccessGap> for AccessGapId {
    fn from(gap: AccessGap) -> Self {
        match gap {
            AccessGap::MacAppManagement => AccessGapId::MacAppManagement,
            AccessGap::MacFullDiskAccess => AccessGapId::MacFullDiskAccess,
        }
    }
}

// ---- Leftovers ------------------------------------------------------------------------------

/// A place of the exact-identifier table that is there and could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnreadablePlaceView {
    pub place: PlaceId,
    pub display_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateView {
    pub id: CandidateId,
    pub place: Option<PlaceId>,
    pub path: RelPath,
    pub display_path: String,
    pub kind: ObjectKind,
    pub category: Category,
    pub class: Classification,
    pub evidence: Evidence,
    /// `Candidate::selectable()`, asked by Rust.
    pub selectable: bool,
    /// `Candidate::preselected()`.
    pub preselected: bool,
    pub blocked: Option<SkipReason>,
    pub bytes: Option<u64>,
    pub entries: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanView {
    pub id: ScanId,
    pub removal: JobId,
    pub app: AppLabel,
    pub taken_at_ms: u64,
    pub candidates: Vec<CandidateView>,
    /// Places that could not be read. While this is not empty the window never says that no
    /// leftovers were found.
    pub unreadable: Vec<UnreadablePlaceView>,
    /// The permission of the system that would let these places be read, where there is one.
    pub access_gap: Option<AccessGapId>,
    /// Folders the application named as its own that are still there and lie outside the
    /// places SpiderCleaner works in (Windows: `Program Files`, another drive). They are only
    /// named: none is a candidate, none can be chosen or moved. While this is not empty the
    /// window never says that no leftovers were found.
    pub outside: Vec<OutsideLeftover>,
    /// False where leftovers are only shown: nothing can be chosen and no plan is made.
    pub cleanup_available: bool,
}

// ---- Plans ----------------------------------------------------------------------------------

/// What lies in an item folder now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundObject {
    pub kind: ObjectKind,
    pub bytes: u64,
    pub entries: u64,
}

/// The core's `PurgeContent` without identities. JSON: `{"is":"as-recorded"}` or
/// `{"is":"changed","found":..}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "is", rename_all = "kebab-case")]
pub enum PurgeContentView {
    AsRecorded,
    Changed { found: Option<FoundObject> },
}

/// One action of a plan, for the review. Tagged with `"type"` as the core's `PlanAction` is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum PlanActionView {
    NativeUninstall {
        app: AppKey,
        name: Option<String>,
        version: Option<String>,
    },
    Quarantine {
        item: ItemId,
        path: RelPath,
        display_path: String,
        kind: ObjectKind,
        category: Category,
        class: Classification,
        bytes: u64,
        entries: u64,
    },
    Restore {
        item: ItemId,
        to: RelPath,
        display_path: String,
        kind: ObjectKind,
        bytes: u64,
        entries: u64,
    },
    Purge {
        item: ItemId,
        original: RelPath,
        display_path: String,
        kind: ObjectKind,
        bytes: u64,
        entries: u64,
        content: PurgeContentView,
    },
}

/// A stored plan, for the review in the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanView {
    pub id: PlanId,
    pub kind: PlanKind,
    pub digest: PlanDigest,
    pub created_at_ms: u64,
    pub expires_at_ms: u64,
    pub app: Option<AppLabel>,
    pub actions: Vec<PlanActionView>,
    pub bytes: u64,
    /// For an uninstall on a real system: what the adapter worked out that it will do. The
    /// native confirmation is written from Rust's own copy of it.
    pub preview: Option<UninstallPreview>,
}

// ---- Results --------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResultView {
    pub index: u32,
    pub action: ActionKindView,
    pub item: Option<ItemId>,
    pub path: Option<RelPath>,
    pub display_path: Option<String>,
    pub result: ActionOutcomeView,
    pub reason: Option<ReasonView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallResultView {
    pub job: JobId,
    pub plan: PlanId,
    pub outcome: JobOutcome,
    pub app: AppLabel,
    pub native: Option<NativeOutcome>,
    /// True only when the engine returned a `VerifiedRemoval`.
    pub verified_removed: bool,
    pub verified_at_ms: Option<u64>,
    pub reason: Option<ReasonView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionsResultView {
    pub job: JobId,
    pub plan: PlanId,
    pub outcome: JobOutcome,
    pub actions: Vec<ActionResultView>,
    pub done: u32,
    pub bytes: u64,
    pub needs_attention: Vec<ItemId>,
}

/// The result of a job. JSON: the fields of the result and `"kind"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum JobResultView {
    Uninstall(UninstallResultView),
    Cleanup(ActionsResultView),
    Restore(ActionsResultView),
    Purge(ActionsResultView),
}

/// The answer of `run_plan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum RunOutcomeView {
    /// The person closed the native dialog. The plan is discarded.
    Declined {
        plan: PlanId,
    },
    Finished {
        result: Box<JobResultView>,
    },
}

/// The answer of `rebuild_journal` and `reset_sample_data`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum ConfirmedStateView {
    Declined,
    Done { state: Box<AppStateView> },
}

// ---- Recovery and history -------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryEntryView {
    pub item: ItemId,
    pub state: EntryState,
    pub app: AppKey,
    pub app_name: Option<String>,
    pub category: Category,
    pub original: RelPath,
    pub display_path: String,
    pub kind: ObjectKind,
    pub bytes: u64,
    pub entries: u64,
    pub quarantined_at_ms: u64,
    pub plan: PlanId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RecoverySource {
    Journal,
    /// The journal is damaged. The list was read from the item folders.
    Manifests,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryView {
    pub source: RecoverySource,
    pub items: Vec<RecoveryEntryView>,
    pub unreadable: Vec<String>,
    pub orphans: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryActionView {
    pub index: u32,
    pub action: ActionKindView,
    pub result: ActionOutcomeView,
    pub reason: Option<String>,
    pub item: Option<ItemId>,
    /// What the action was about, as a path for people. `None` for an uninstall and when no
    /// record of the place is left.
    pub display_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryJobView {
    pub id: JobId,
    pub kind: JobKindView,
    pub plan: Option<PlanId>,
    pub state: JobState,
    pub outcome: Option<JobOutcome>,
    pub started_at_ms: u64,
    pub finished_at_ms: Option<u64>,
    pub app: Option<AppLabel>,
    pub actions: Vec<HistoryActionView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryView {
    pub jobs: Vec<HistoryJobView>,
}

// ---- Settings and About ---------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// What the person chose. Also the form of `settings.json`, with `"v": 1` next to it.
///
/// A field that a file does not have takes its default. So a file written by this version is
/// still read by a later one that knows more settings, and what the person chose stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub automatic_updates: bool,
    pub appearance: Appearance,
}

impl Default for Settings {
    /// Automatic updates are on.
    fn default() -> Self {
        Self {
            automatic_updates: true,
            appearance: Appearance::System,
        }
    }
}

/// The argument of `set_settings`: only the fields to change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsChange {
    pub automatic_updates: Option<bool>,
    pub appearance: Option<Appearance>,
}

impl Settings {
    pub fn with(self, change: SettingsChange) -> Settings {
        Settings {
            automatic_updates: change.automatic_updates.unwrap_or(self.automatic_updates),
            appearance: change.appearance.unwrap_or(self.appearance),
        }
    }
}

/// A place outside the app. Rust holds the address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LinkId {
    Help,
    Feedback,
    Website,
    Source,
    Privacy,
    Releases,
}

/// A text that is bundled with the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DocumentId {
    License,
    WhatsNew,
    ThirdParty,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AboutInfo {
    pub name: String,
    pub version: String,
    pub tagline: Option<String>,
    pub license_name: String,
    pub year: i32,
    pub links: Vec<LinkId>,
    pub documents: Vec<DocumentId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AboutDocument {
    pub document: DocumentId,
    pub text: String,
}

// ---- Updates --------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateStep {
    Check,
    Download,
    Install,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateUnsupportedReason {
    /// The safety gate says no: a debug build or a development identifier.
    DevelopmentBuild,
}

/// The state of the updater. Also the payload of [`EVENT_UPDATE_STATE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum UpdateStateView {
    Unsupported {
        reason: UpdateUnsupportedReason,
    },
    Idle {
        last_checked_at_ms: Option<u64>,
    },
    Checking {
        manual: bool,
    },
    UpToDate {
        checked_at_ms: u64,
    },
    Available {
        version: String,
    },
    Downloading {
        version: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Ready {
        version: String,
    },
    Failed {
        step: UpdateStep,
        last_checked_at_ms: Option<u64>,
    },
}

#[cfg(test)]
mod tests;
