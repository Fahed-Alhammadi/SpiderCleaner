//! The one error type of the engine.

use spidercleaner_core::{BlockReason, NotRemoved, PathError, PlanError, PlanState};
use spidercleaner_fsops::FsError;
use spidercleaner_platform::PlatformError;
use spidercleaner_recovery::{EntryState, RecoveryError};
use spidercleaner_storage::StoreError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    /// Another engine, in this process or another one, holds the lock. Nothing was changed.
    #[error("another job is running")]
    Busy,
    #[error("there is no such plan")]
    UnknownPlan,
    /// The plan was started before, expired or was discarded. A plan runs once.
    #[error("the plan is not ready, it is {0:?}")]
    PlanNotReady(PlanState),
    #[error(transparent)]
    Plan(PlanError),
    /// The plan or the scan was made for another root or another system.
    #[error("made for another root or another system")]
    WrongRoot,
    #[error(transparent)]
    NotRemoved(NotRemoved),
    #[error("the application may not be uninstalled: {0:?}")]
    Blocked(BlockReason),
    /// The engine made no such scan, or does not keep it any more. Scan again.
    #[error("there is no such scan")]
    UnknownScan,
    #[error("the scan has no such candidate")]
    UnknownCandidate,
    #[error("this candidate may not be chosen")]
    NotSelectable,
    #[error("the recovery folder has no such item")]
    UnknownItem,
    #[error("the item is {}", .0.as_str())]
    ItemNotReady(EntryState),
    /// The item is as it was moved in. It is purged the usual way.
    #[error("the content of the item has not changed")]
    NotChanged,
    /// The data folder is the root, is not a folder, or holds something else under one of the
    /// engine's names.
    #[error("the data folder cannot be used")]
    BadDataDir,
    /// A debug build was given something else than the fixture adapter on a test sandbox.
    #[error("this build works on a test sandbox only")]
    NotASandbox,
    #[error("the lock file could not be locked: {0}")]
    Lock(std::io::ErrorKind),
    #[error(transparent)]
    Recovery(RecoveryError),
    #[error(transparent)]
    Store(StoreError),
    #[error(transparent)]
    Platform(#[from] PlatformError),
    #[error(transparent)]
    Fs(#[from] FsError),
    /// A failpoint stopped the engine where it was, as a crash would. Tests only.
    #[error("stopped at a failpoint")]
    InjectedCrash,
    /// This engine stopped at a failpoint or lost its state. Open a new one.
    #[error("this engine has stopped")]
    Stopped,
}

impl EngineError {
    /// Whether this error says that the disk, or the user's quota, is full: from the database,
    /// from the journal or from a file operation. The engine writes its journal before it
    /// moves anything, so a full disk stops a job before the move it could not record.
    pub fn disk_is_full(&self) -> bool {
        let full = |e: &FsError| {
            matches!(
                e,
                FsError::Io {
                    kind: std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded,
                    ..
                }
            )
        };
        match self {
            EngineError::Store(StoreError::Full) => true,
            EngineError::Store(StoreError::Migration { cause, .. }) => **cause == StoreError::Full,
            EngineError::Fs(e)
            | EngineError::Recovery(RecoveryError::Fs(e) | RecoveryError::JournalWrite(e)) => {
                full(e)
            }
            _ => false,
        }
    }
}

impl From<StoreError> for EngineError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::UnknownPlan => EngineError::UnknownPlan,
            StoreError::PlanNotReady {
                state: PlanState::Expired,
            } => EngineError::Plan(PlanError::Expired),
            StoreError::PlanNotReady { state } => EngineError::PlanNotReady(state),
            StoreError::Plan(e) => EngineError::Plan(e),
            other => EngineError::Store(other),
        }
    }
}

impl From<RecoveryError> for EngineError {
    fn from(e: RecoveryError) -> Self {
        match e {
            RecoveryError::InjectedCrash => EngineError::InjectedCrash,
            other => EngineError::Recovery(other),
        }
    }
}

impl From<PlanError> for EngineError {
    fn from(e: PlanError) -> Self {
        EngineError::Plan(e)
    }
}

impl From<PathError> for EngineError {
    /// A name of the engine's own could not be joined to the data folder: the folder lies too
    /// deep.
    fn from(_: PathError) -> Self {
        EngineError::BadDataDir
    }
}
