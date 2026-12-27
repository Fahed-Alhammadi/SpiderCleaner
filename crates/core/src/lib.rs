//! SpiderCleaner's domain types and rules.
//!
//! Pure Rust: this crate has no Tauri dependency, reads no file, changes nothing on disk, reads
//! no clock and makes no random number. It holds the types at the boundaries between the other
//! crates and the rules that need no outside world: typed IDs, paths below a root, where an
//! application comes from, when a removal counts as verified, how a leftover candidate is
//! classified, the exact-identifier rule, plans with their digest, and the proof values of the
//! safety gate.

pub mod app;
pub mod candidate;
pub mod classify;
pub mod exact_id;
pub mod identity;
pub mod ids;
pub mod path;
pub mod plan;
pub mod platform;
pub mod ports;
pub mod removal;
pub mod safety;
pub mod state;

pub use app::{AppKey, AppRecord, BlockReason, InstalledWhen, Inventory, NativeOutcome, Preflight};
pub use candidate::{Candidate, Category, LeftoverScan, SkipReason};
pub use classify::{Classification, Contradiction, Evidence, IdentityProof, RootKind, classify};
pub use exact_id::{EXACT_ID_CLEANUP_ON_REAL_ROOTS, ExactIdPlace, NameForm, NameMatch, PlaceId};
pub use identity::{FileIdentity, Fingerprint, ObjectKind, TreeSummary};
pub use ids::{AppId, CandidateId, IdError, ItemId, JobId, PlanId, ScanId};
pub use path::{PathError, RelPath};
pub use plan::{
    MAX_ACTIONS, PLAN_FORMAT, PLAN_TTL_MS, Plan, PlanAction, PlanBody, PlanDigest, PlanError,
    PlanKind, PurgeContent,
};
pub use platform::{InstallSource, InstalledFor, Platform, Scope};
pub use ports::{CancelToken, Clock, IdSource};
pub use removal::{NotRemoved, VerifiedRemoval, verify_removal};
pub use safety::{
    BuildSafety, DEV_IDENTIFIER, MutationPermit, PermitScope, RELEASE_IDENTIFIER, SafetyError,
};
pub use state::{JobEvent, JobOutcome, JobState, PlanEvent, PlanState, TransitionError};
