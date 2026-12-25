//! The rows of the index as plain values. The engine fills them from what it and the recovery
//! crate know; this crate does not depend on recovery.

use spidercleaner_core::{
    AppKey, Category, ItemId, JobId, JobOutcome, JobState, PlanAction, PlanId, PlanKind, PlanState,
    RelPath,
};

/// What a job does. The four kinds of plan, and the check of the recovery folder at start,
/// which has no plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JobKind {
    Uninstall,
    Cleanup,
    Restore,
    Purge,
    Reconcile,
}

impl JobKind {
    pub const ALL: [JobKind; 5] = [
        JobKind::Uninstall,
        JobKind::Cleanup,
        JobKind::Restore,
        JobKind::Purge,
        JobKind::Reconcile,
    ];

    /// The text in the database.
    pub const fn as_str(self) -> &'static str {
        match self {
            JobKind::Uninstall => "uninstall",
            JobKind::Cleanup => "cleanup",
            JobKind::Restore => "restore",
            JobKind::Purge => "purge",
            JobKind::Reconcile => "reconcile",
        }
    }

    pub fn parse(text: &str) -> Option<JobKind> {
        Self::ALL.into_iter().find(|k| k.as_str() == text)
    }
}

impl From<PlanKind> for JobKind {
    fn from(kind: PlanKind) -> Self {
        match kind {
            PlanKind::Uninstall => JobKind::Uninstall,
            PlanKind::Cleanup => JobKind::Cleanup,
            PlanKind::Restore => JobKind::Restore,
            PlanKind::Purge => JobKind::Purge,
        }
    }
}

/// One run of a plan, or one reconciliation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRow {
    pub id: JobId,
    pub kind: JobKind,
    pub plan: Option<PlanId>,
    pub state: JobState,
    /// A short word for what the job is doing now. For people, not for decisions.
    pub stage: Option<String>,
    pub outcome: Option<JobOutcome>,
    pub started_at_ms: u64,
    pub finished_at_ms: Option<u64>,
}

impl JobRow {
    /// A job that starts now. `Store::insert_job` accepts only this form.
    pub fn started(id: JobId, kind: JobKind, plan: Option<PlanId>, now_ms: u64) -> JobRow {
        JobRow {
            id,
            kind,
            plan,
            state: JobState::Running,
            stage: None,
            outcome: None,
            started_at_ms: now_ms,
            finished_at_ms: None,
        }
    }
}

/// Which kind of action a result belongs to. The texts are the `type` tags of `PlanAction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionKind {
    NativeUninstall,
    Quarantine,
    Restore,
    Purge,
}

impl ActionKind {
    pub const ALL: [ActionKind; 4] = [
        ActionKind::NativeUninstall,
        ActionKind::Quarantine,
        ActionKind::Restore,
        ActionKind::Purge,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ActionKind::NativeUninstall => "native-uninstall",
            ActionKind::Quarantine => "quarantine",
            ActionKind::Restore => "restore",
            ActionKind::Purge => "purge",
        }
    }

    pub fn parse(text: &str) -> Option<ActionKind> {
        Self::ALL.into_iter().find(|k| k.as_str() == text)
    }
}

impl From<&PlanAction> for ActionKind {
    fn from(action: &PlanAction) -> Self {
        match action {
            PlanAction::NativeUninstall { .. } => ActionKind::NativeUninstall,
            PlanAction::Quarantine { .. } => ActionKind::Quarantine,
            PlanAction::Restore { .. } => ActionKind::Restore,
            PlanAction::Purge { .. } => ActionKind::Purge,
        }
    }
}

/// How one action ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionOutcome {
    Done,
    /// Left where it was. `reason` says why.
    Skipped,
    /// Moved, found changed, and put back.
    RolledBack,
    Failed,
    /// Not started because the job was cancelled.
    Cancelled,
}

impl ActionOutcome {
    pub const ALL: [ActionOutcome; 5] = [
        ActionOutcome::Done,
        ActionOutcome::Skipped,
        ActionOutcome::RolledBack,
        ActionOutcome::Failed,
        ActionOutcome::Cancelled,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ActionOutcome::Done => "done",
            ActionOutcome::Skipped => "skipped",
            ActionOutcome::RolledBack => "rolled-back",
            ActionOutcome::Failed => "failed",
            ActionOutcome::Cancelled => "cancelled",
        }
    }

    pub fn parse(text: &str) -> Option<ActionOutcome> {
        Self::ALL.into_iter().find(|k| k.as_str() == text)
    }
}

/// The result of one action of a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionRow {
    pub action: ActionKind,
    pub result: ActionOutcome,
    /// The skip reason in its stored text (for example `cross-volume`), or a short message of
    /// the system's uninstaller. Shown to people. Nothing is decided from it.
    pub reason: Option<String>,
    pub item: Option<ItemId>,
}

/// One item of the recovery folder as the index lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryItemRow {
    pub item: ItemId,
    /// The state of the journal entry in the text the recovery crate gives it (for example
    /// `committed`). This crate does not know the list of states, it only keeps the text.
    pub state: String,
    pub app: AppKey,
    pub category: Category,
    /// Where the object was, below the root. Stored as its names joined with `/`.
    pub original: RelPath,
    pub bytes: u64,
    pub entries: u64,
    pub quarantined_at_ms: u64,
    pub plan: PlanId,
}

/// An application whose removal was verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedAppRow {
    pub app: AppKey,
    pub name: String,
    pub version: Option<String>,
    pub verified_at_ms: u64,
    pub job: JobId,
}

/// What the index says about a plan besides the plan itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanStatus {
    pub state: PlanState,
    pub outcome: Option<JobOutcome>,
    pub started_at_ms: Option<u64>,
    pub finished_at_ms: Option<u64>,
    pub job: Option<JobId>,
}
