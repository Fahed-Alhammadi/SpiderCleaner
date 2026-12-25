//! What the engine tells its caller: progress, the result of a job, the history.

use serde::Serialize;
use spidercleaner_core::{
    BlockReason, ItemId, JobId, JobOutcome, NativeOutcome, NotRemoved, PlanId, PlanKind, RelPath,
    SkipReason, VerifiedRemoval,
};
use spidercleaner_recovery::{EntryState, JournalSetAside};
use spidercleaner_storage::{ActionKind, ActionOutcome, ActionRow, JobKind, JobRow};

/// Where a job is. The text is the one in the `stage` column of the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    Preflight,
    NativeUninstall,
    Verify,
    Quarantine,
    Restore,
    Purge,
}

impl Stage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Stage::Preflight => "preflight",
            Stage::NativeUninstall => "native-uninstall",
            Stage::Verify => "verify",
            Stage::Quarantine => "quarantine",
            Stage::Restore => "restore",
            Stage::Purge => "purge",
        }
    }
}

/// One step of a job, for whoever shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub job: JobId,
    pub kind: JobKind,
    pub stage: Stage,
    /// Actions that have ended.
    pub done: u32,
    pub total: u32,
}

/// Why an action did not do what the plan said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The object was left where it was, or put back there.
    Skip(SkipReason),
    /// The uninstall is not verified.
    NotRemoved(NotRemoved),
    Blocked(BlockReason),
    /// The item is in the recovery folder but not as expected. It was left as it is.
    NeedsAttention,
    /// The item was put back. Its content is not what was moved in: something changed it while
    /// it lay in the recovery folder.
    ChangedInRecovery,
}

impl Reason {
    /// The text stored in the database: the kebab-case name of the value.
    pub fn text(&self) -> String {
        match self {
            Reason::Skip(reason) => kebab(reason),
            Reason::NotRemoved(reason) => kebab(reason),
            Reason::Blocked(reason) => kebab(reason),
            Reason::NeedsAttention => EntryState::NeedsAttention.as_str().to_owned(),
            Reason::ChangedInRecovery => String::from("changed-in-recovery"),
        }
    }
}

fn kebab<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(text)) => text,
        _ => String::from("unknown"),
    }
}

/// What happened to one action of a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionReport {
    pub index: u32,
    pub action: ActionKind,
    pub item: Option<ItemId>,
    /// Where the object was or goes back to, below the root. `None` for an uninstall and a
    /// purge.
    pub path: Option<RelPath>,
    pub result: ActionOutcome,
    pub reason: Option<Reason>,
}

impl ActionReport {
    pub(crate) fn row(&self) -> ActionRow {
        ActionRow {
            action: self.action,
            result: self.result,
            reason: self.reason.map(|reason| reason.text()),
            item: self.item,
        }
    }
}

/// The result of a cleanup, restore or purge job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub job: JobId,
    pub plan: PlanId,
    pub kind: PlanKind,
    pub outcome: JobOutcome,
    /// One per action of the plan, in the plan's order.
    pub actions: Vec<ActionReport>,
    /// How many actions were done.
    pub done: u32,
    /// The bytes of the objects that were moved, put back or deleted.
    pub bytes: u64,
    /// Every item of the recovery folder that needs a person, also from earlier jobs.
    pub needs_attention: Vec<ItemId>,
}

/// The result of an uninstall job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallSummary {
    pub job: JobId,
    pub plan: PlanId,
    pub outcome: JobOutcome,
    /// What the system's uninstaller said, if it ran.
    pub native: Option<NativeOutcome>,
    /// The proof that the application is gone. Only with it can leftovers be scanned.
    pub removal: Option<VerifiedRemoval>,
    /// Why there is no proof.
    pub reason: Option<Reason>,
}

/// What was found and done when the lock was taken.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StartupReport {
    /// Another engine held the lock: nothing was looked at, and this engine only reads until a
    /// job of its own gets the lock.
    pub read_only: bool,
    /// Jobs of a process that died. They are closed as `interrupted`.
    pub interrupted_jobs: Vec<JobId>,
    /// Plans that were executing when a process died. Closed as `interrupted` too.
    pub interrupted_plans: Vec<PlanId>,
    /// Items of the recovery folder that were brought to a known state: before, after.
    pub changed: Vec<(ItemId, EntryState, EntryState)>,
    pub needs_attention: Vec<ItemId>,
    /// Names in the recovery folder that nothing accounts for. Left alone.
    pub orphans: Vec<String>,
    /// Items found with their manifest but without a journal entry, taken back into the journal.
    pub adopted: Vec<ItemId>,
    pub expired_plans: u32,
    /// The index in the database differed from the journal and was written again.
    pub index_rebuilt: bool,
    /// The journal of the recovery folder is damaged, from this line on. Nothing was looked at
    /// or changed. The engine reads only, and every job gets the typed error, until
    /// `Engine::rebuild_journal` was called.
    pub journal_damaged: Option<u64>,
    /// Set by `Engine::rebuild_journal`: the damaged journal was set aside under this name and
    /// a new one was started. `adopted` and `orphans` say what became of the item folders.
    pub journal_rebuilt: Option<JournalSetAside>,
}

/// One job of the history with the results of its actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub job: JobRow,
    pub actions: Vec<(u32, ActionRow)>,
}
