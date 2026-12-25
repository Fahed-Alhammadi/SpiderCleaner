//! What the engine needs from outside: the time, new IDs, someone who listens to progress, and
//! the points where a test can stop it.

use crate::report::Progress;
use spidercleaner_core::{Clock, IdSource};
use spidercleaner_recovery::{Failpoints, InjectedCrash, NoFailpoints};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// The system's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0)
    }
}

/// Random 128-bit IDs from the system.
#[derive(Debug, Default)]
pub struct RandomIds {
    counter: AtomicU64,
}

impl IdSource for RandomIds {
    fn next_u128(&self) -> u128 {
        let mut bytes = [0u8; 16];
        if getrandom::fill(&mut bytes).is_ok() {
            return u128::from_le_bytes(bytes);
        }
        // The system gave no random bytes. An ID must only be new, not secret: the time, the
        // process and a counter. A plan or item ID that exists is refused where it is stored.
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let count = u128::from(self.counter.fetch_add(1, Ordering::Relaxed));
        (nanos << 40) ^ (u128::from(std::process::id()) << 20) ^ count
    }
}

/// Is told how far a job is. Called on the thread that runs the job, between two actions.
pub trait Observer: Send + Sync {
    fn progress(&self, progress: &Progress);
}

/// Listens to nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoObserver;

impl Observer for NoObserver {
    fn progress(&self, _progress: &Progress) {}
}

/// A point between two writes of the engine itself. The points inside one move belong to the
/// recovery folder (`FailPoint`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnginePoint {
    /// The plan is `executing`. The job is not stored yet.
    AfterPlanStarted,
    /// The job is stored as running. Nothing was done.
    AfterJobRecorded,
    /// The system's uninstaller has answered. Nothing is verified or stored.
    AfterNativeUninstall,
    /// One action is done and in the journal. Its result is not in the database.
    AfterAction,
    /// The result of one action is in the database.
    AfterActionRecorded,
    /// The job and its plan are finished in the database, both in one transaction. Nothing
    /// lies between the two.
    AfterJobFinished,
}

impl EnginePoint {
    pub const ALL: [EnginePoint; 6] = [
        EnginePoint::AfterPlanStarted,
        EnginePoint::AfterJobRecorded,
        EnginePoint::AfterNativeUninstall,
        EnginePoint::AfterAction,
        EnginePoint::AfterActionRecorded,
        EnginePoint::AfterJobFinished,
    ];
}

pub trait EngineFailpoints: Send + Sync {
    fn hit(&self, point: EnginePoint) -> Result<(), InjectedCrash>;
}

/// Never stops anything. The only implementation outside tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoEngineFailpoints;

impl EngineFailpoints for NoEngineFailpoints {
    fn hit(&self, _point: EnginePoint) -> Result<(), InjectedCrash> {
        Ok(())
    }
}

/// Everything the engine takes from outside.
#[derive(Clone)]
pub struct EnginePorts {
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdSource>,
    pub observer: Arc<dyn Observer>,
    /// Points inside one move into or out of the recovery folder.
    pub recovery_failpoints: Arc<dyn Failpoints>,
    /// Points between the engine's own writes.
    pub failpoints: Arc<dyn EngineFailpoints>,
}

impl EnginePorts {
    /// The system's clock, random IDs, nobody listening and no failpoint.
    pub fn system() -> Self {
        Self {
            clock: Arc::new(SystemClock),
            ids: Arc::new(RandomIds::default()),
            observer: Arc::new(NoObserver),
            recovery_failpoints: Arc::new(NoFailpoints),
            failpoints: Arc::new(NoEngineFailpoints),
        }
    }
}

impl std::fmt::Debug for EnginePorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnginePorts").finish_non_exhaustive()
    }
}
