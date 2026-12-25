//! SpiderCleaner's SQLite index.
//!
//! The database holds plans, jobs, the result of each action, a list of the items in the
//! recovery folder and the applications that were removed. It is an index: the journal and the
//! manifests of the recovery folder are the truth. If the database is lost, the engine builds
//! the list of items again from them with [`Store::replace_recovery_index`].
//!
//! Two things in it cannot be rebuilt and are therefore guarded here. A plan exists only in the
//! database, so a plan that is not there cannot be run. And a plan runs once: the step from
//! `ready` to `executing` is one `UPDATE ... WHERE state = 'ready'` inside a write transaction,
//! so of two processes that start the same plan only one succeeds.
//!
//! This crate depends on `spidercleaner-core` only. It takes the path of the database file from
//! its caller and opens nothing else.

mod error;
mod migrate;
mod rows;
mod store;

#[cfg(test)]
mod tests;

pub use error::{ConstraintKind, StoreError};
pub use migrate::{APPLICATION_ID, SCHEMA_VERSION};
pub use rows::{
    ActionKind, ActionOutcome, ActionRow, JobKind, JobRow, PlanStatus, RecoveryItemRow,
    RemovedAppRow,
};
pub use store::{BUSY_TIMEOUT_MS, Store};
