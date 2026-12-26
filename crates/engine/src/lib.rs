//! The flows of SpiderCleaner, over one [`PlatformAdapter`](spidercleaner_platform::PlatformAdapter).
//!
//! This is the only crate that joins the others. The order of things is fixed:
//!
//! 1. [`Engine::inventory`], then [`Engine::plan_uninstall`] for one application.
//! 2. [`Engine::run_uninstall`] with the plan's digest: preflight again, the system's own
//!    uninstaller, a new inventory, and the check that the application is gone. Only that check
//!    makes a `VerifiedRemoval`.
//! 3. [`Engine::scan_leftovers`] takes a `VerifiedRemoval`. Without one there is no scan, so a
//!    failed, cancelled or pretended uninstall can never lead to a cleanup.
//! 4. [`Engine::plan_cleanup`] with the ID of that scan and the candidates the user chose, then
//!    [`Engine::apply`]: each object is looked at again and moved into the recovery folder.
//!    Nothing is deleted. The engine plans from its own copy of the scan. A scan that a caller
//!    holds, changed or made up is never read.
//! 5. [`Engine::plan_restore`] and [`Engine::plan_purge`], run with [`Engine::apply`] too. A
//!    purge deletes only an object that is still what was moved in.
//!    [`Engine::plan_purge_changed`] is the separate action for content that differs.
//!
//! Next to the flow, [`Engine::measure_data`] says how much an installed application keeps under
//! its exact identifier. It is for showing only: it makes no scan and nothing a plan could use.
//!
//! A plan is stored, can be started once, with its digest, within its time. A job that changes
//! anything holds the lock file `engine.lock`: a second engine on the same data folder gets
//! [`EngineError::Busy`]. Each time the lock is taken, what an earlier process left unfinished
//! is brought to a known state first.
//!
//! No adapter for a real system exists yet. A debug build refuses anything but the fixture
//! adapter on a test sandbox.

mod engine;
mod error;
mod lock;
mod measure;
mod ports;
mod report;
mod scan;

pub use engine::{DB_FILE, Engine, EngineConfig, LOCK_FILE, MAX_KEPT_SCANS, RECOVERY_DIR};
pub use error::EngineError;
pub use measure::{DataMeasure, DataPlace};
pub use ports::{
    EngineFailpoints, EnginePoint, EnginePorts, NoEngineFailpoints, NoObserver, Observer,
    RandomIds, SystemClock,
};
pub use report::{
    ActionReport, HistoryEntry, Progress, Reason, Stage, StartupReport, Summary, UninstallSummary,
};

// What a caller of the engine needs from the crates below it.
pub use spidercleaner_recovery::{
    EntryState, FailPoint, Failpoints, InjectedCrash, JournalSetAside, ManifestIndex, NoFailpoints,
    RecoveryError, RecoveryItem,
};
pub use spidercleaner_storage::{
    ActionKind, ActionOutcome, ActionRow, JobKind, JobRow, RecoveryItemRow, RemovedAppRow,
    StoreError,
};
