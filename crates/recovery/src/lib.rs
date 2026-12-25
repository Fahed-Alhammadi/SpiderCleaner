//! The recovery folder: where leftovers go instead of being deleted.
//!
//! An object is never deleted by a cleanup. It is moved, with one rename on the same volume, into
//! a private folder from which it can be put back. This crate holds that folder:
//!
//! ```text
//! recovery/
//!   .spidercleaner-recovery       marker, first line "spidercleaner-recovery v1"
//!   journal.jsonl                 append only
//!   items/<item id>/
//!     manifest.json               written before the move
//!     object                      the file or folder itself, always under this name
//! ```
//!
//! - **Journal first.** What is about to happen is written to the journal and synced before the
//!   move, and what happened after it.
//! - **Nothing is deleted except by a purge.** A purge looks at the object again and deletes
//!   only what the user confirmed. Every other step that takes an item folder away removes the
//!   manifest and the empty folder, never a folder with something in it.
//! - **Nothing is copied and nothing is replaced.** An object on another volume is skipped. A
//!   restore never overwrites what is at the original place.
//! - **No link is followed.** Every file operation goes through `spidercleaner-fsops`.
//! - **After a crash**, [`Recovery::reconcile`] brings every unfinished entry to a known state.
//!   It decides from what is on the disk now and never replays the journal.
//! - **Every change needs a permit** from the safety gate.
//!
//! The journal and the manifests are the truth. A database only indexes them:
//! [`Recovery::items`] gives the list from the journal, [`Recovery::items_from_manifests`] from
//! the manifests alone.
//!
//! This crate works on a root opened by `spidercleaner-fsops`. No code opens a real root yet, so
//! for now everything here runs in a test sandbox only. On Windows the crate builds, and no
//! recovery folder can be opened, because no root can.

mod failpoints;
mod journal;
mod manifest;
mod recovery;

#[cfg(all(test, any(unix, windows)))]
mod tests;

pub use failpoints::{FailPoint, Failpoints, InjectedCrash, NoFailpoints};
pub use journal::JOURNAL_VERSION;
pub use manifest::{MANIFEST_VERSION, Manifest};
pub use recovery::{
    RECOVERY_MARKER, RECOVERY_MARKER_LINE, RESERVE_BYTES, RESERVE_FILE, Recovery, object_now,
    read_items, read_manifest_index, release_reserve, set_damaged_journal_aside,
};

use serde::{Deserialize, Serialize};
use spidercleaner_core::{
    AppKey, Category, Classification, Fingerprint, ItemId, JobId, PlanDigest, PlanId, RelPath,
    SkipReason,
};
use spidercleaner_fsops::FsError;

/// The state of one journal entry. The texts are the ones in the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EntryState {
    /// The move is announced. The object may be in either place.
    Intended,
    /// The object is in the recovery folder and not yet compared.
    Moved,
    /// The object is in the recovery folder, as it was reviewed. It can be restored or purged.
    Committed,
    /// The object was left where it is. End.
    Skipped,
    /// The object changed during the move and was put back. End.
    RolledBack,
    RestoreIntended,
    /// The object is back at its original place. End.
    Restored,
    PurgeIntended,
    /// The object was deleted for good. End.
    Purged,
    /// Something is not as the journal says. Nothing is done with the item by itself. It can
    /// be checked again with [`Recovery::recheck`], purged as changed content, or restored when
    /// the object in its folder is still the one that was moved in.
    NeedsAttention,
}

impl EntryState {
    pub const fn as_str(self) -> &'static str {
        match self {
            EntryState::Intended => "intended",
            EntryState::Moved => "moved",
            EntryState::Committed => "committed",
            EntryState::Skipped => "skipped",
            EntryState::RolledBack => "rolled-back",
            EntryState::RestoreIntended => "restore-intended",
            EntryState::Restored => "restored",
            EntryState::PurgeIntended => "purge-intended",
            EntryState::Purged => "purged",
            EntryState::NeedsAttention => "needs-attention",
        }
    }

    /// Whether nothing can follow: the item is not in the recovery folder any more, or never was.
    pub const fn is_end(self) -> bool {
        matches!(
            self,
            EntryState::Skipped
                | EntryState::RolledBack
                | EntryState::Restored
                | EntryState::Purged
        )
    }
}

/// One object of the recovery folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryItem {
    pub item: ItemId,
    pub state: EntryState,
    pub app: AppKey,
    pub category: Category,
    /// Where it was, below the root.
    pub original: RelPath,
    pub fingerprint: Fingerprint,
    pub quarantined_at_ms: u64,
    pub plan: PlanId,
}

/// One object to move into the recovery folder, as the plan recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuarantineRequest {
    pub item: ItemId,
    pub job: JobId,
    pub plan: PlanId,
    pub plan_digest: PlanDigest,
    pub app: AppKey,
    pub path: RelPath,
    pub category: Category,
    pub class: Classification,
    /// What the object was when it was reviewed. A difference skips it.
    pub expect: Fingerprint,
}

/// What happened to one object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemOutcome {
    /// The operation ran to its end. Read `state`: `Committed` after a quarantine, `Restored`
    /// after a restore, `Purged` after a purge. `NeedsAttention` means the item is in the
    /// recovery folder but not as expected, and was left as it is.
    Done(RecoveryItem),
    /// Nothing was changed: the object is where it was before the call.
    Skipped(SkipReason),
    /// The object was moved, found changed, and put back where it was.
    RolledBack(SkipReason),
    /// A restore ran to its end: the object is back at its original place. Its content is not
    /// what was moved in, because something changed it while it lay in the recovery folder.
    RestoredChanged(RecoveryItem),
}

/// A damaged journal that was set aside. See [`set_damaged_journal_aside`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalSetAside {
    /// The first line that could not be used.
    pub line: u64,
    /// The name the damaged file has now, in the recovery folder.
    pub kept_as: String,
}

/// What a reconciliation did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReconcileReport {
    /// Item, state before, state after. Empty when nothing had to be done.
    pub changed: Vec<(ItemId, EntryState, EntryState)>,
    /// Every item that is in `NeedsAttention` now, also from earlier runs.
    pub needs_attention: Vec<ItemId>,
    /// Names in `items/` that no entry accounts for: a folder no journal entry names, something
    /// that is not an item folder, or an object under an entry that has ended. Left alone.
    pub orphans: Vec<String>,
}

/// The list of items as the manifests alone give it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManifestIndex {
    /// `Committed` when the object is there with the identity in the manifest, `NeedsAttention`
    /// when something else is there. Folders without an object are not listed.
    pub items: Vec<RecoveryItem>,
    /// Names in `items/` without a usable manifest.
    pub unreadable: Vec<String>,
}

/// `Err` means the job must stop. A single object that cannot be moved is not an error: it is
/// `Ok(ItemOutcome::Skipped(..))`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RecoveryError {
    /// The journal is damaged. Nothing is changed until a person has looked: the folder cannot
    /// be opened for changes. [`read_manifest_index`] still lists what is in it, and
    /// [`set_damaged_journal_aside`] starts a new journal when the person says so.
    #[error("the journal is damaged at line {line}")]
    JournalCorrupt { line: u64 },
    #[error("the journal could not be written: {0}")]
    JournalWrite(FsError),
    #[error("not a recovery folder")]
    NotRecoveryDir,
    #[error("no such item")]
    UnknownItem,
    #[error("the item is in state {}", state.as_str())]
    WrongState { state: EntryState },
    #[error(transparent)]
    Fs(#[from] FsError),
    #[error("stopped at a failpoint")]
    InjectedCrash,
}

impl From<InjectedCrash> for RecoveryError {
    fn from(_: InjectedCrash) -> Self {
        RecoveryError::InjectedCrash
    }
}
