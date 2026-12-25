//! The job slot and the engine's observer.
//!
//! The app runs one job at a time. The slot is free, confirming (a native dialog is open or a
//! short step is running), running, or held while an update is installed. The observer is called by the engine on the job's thread:
//! it writes the progress into the slot and sends `job-progress`.

use crate::dto::{JobProgressView, RunningJobView};
use crate::events::Events;
use spidercleaner_core::CancelToken;
use spidercleaner_engine::{Observer, Progress};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Debug, Default)]
pub enum Slot {
    #[default]
    Free,
    /// Taken, and no job has started: the person is being asked, or a short step runs.
    Confirming,
    Running {
        view: RunningJobView,
        cancel: CancelToken,
    },
    /// Taken by the updater: the downloaded update is being installed and the app restarts.
    /// Nothing else starts, and this does not keep the app from closing.
    Restarting,
}

pub type SharedSlot = Arc<Mutex<Slot>>;

pub fn lock(slot: &SharedSlot) -> MutexGuard<'_, Slot> {
    slot.lock().unwrap_or_else(|e| e.into_inner())
}

/// The slot, taken. It is free again when this value is dropped, also when the job panics.
pub struct SlotGuard {
    slot: SharedSlot,
}

impl SlotGuard {
    /// `None` when the slot is not free.
    pub fn take(slot: &SharedSlot) -> Option<SlotGuard> {
        let mut held = lock(slot);
        if !matches!(*held, Slot::Free) {
            return None;
        }
        *held = Slot::Confirming;
        Some(SlotGuard {
            slot: Arc::clone(slot),
        })
    }

    /// `None` when the slot is not free. For the install of an update and the restart after it.
    pub fn take_for_restart(slot: &SharedSlot) -> Option<SlotGuard> {
        let mut held = lock(slot);
        if !matches!(*held, Slot::Free) {
            return None;
        }
        *held = Slot::Restarting;
        Some(SlotGuard {
            slot: Arc::clone(slot),
        })
    }

    /// From confirming to running.
    pub fn run(&self, view: RunningJobView, cancel: CancelToken) {
        *lock(&self.slot) = Slot::Running { view, cancel };
    }
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        *lock(&self.slot) = Slot::Free;
    }
}

pub struct JobObserver {
    pub slot: SharedSlot,
    pub events: Arc<dyn Events>,
}

impl Observer for JobObserver {
    fn progress(&self, progress: &Progress) {
        if let Slot::Running { view, .. } = &mut *lock(&self.slot) {
            view.job = Some(progress.job);
            view.stage = Some(progress.stage.into());
            view.done = progress.done;
            view.total = progress.total;
        }
        self.events.job_progress(&JobProgressView::from(progress));
    }
}
