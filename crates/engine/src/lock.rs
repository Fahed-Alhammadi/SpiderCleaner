//! The lock of the data folder: one job that changes things at a time, for all processes of
//! the user.

use crate::EngineError;
use std::fs::{File, TryLockError};

/// The opened lock file. Opening it locks nothing.
#[derive(Debug)]
pub(crate) struct EngineLock {
    file: File,
}

/// Held while a job runs. Dropping it gives the lock back. If the process dies, the system
/// gives it back.
#[derive(Debug)]
pub(crate) struct LockGuard<'a> {
    file: &'a File,
}

impl EngineLock {
    pub(crate) fn new(file: File) -> Self {
        Self { file }
    }

    /// Takes the lock without waiting. `Busy` when another opened handle has it.
    pub(crate) fn try_acquire(&self) -> Result<LockGuard<'_>, EngineError> {
        match self.file.try_lock() {
            Ok(()) => Ok(LockGuard { file: &self.file }),
            Err(TryLockError::WouldBlock) => Err(EngineError::Busy),
            Err(TryLockError::Error(e)) => Err(EngineError::Lock(e.kind())),
        }
    }
}

impl Drop for LockGuard<'_> {
    fn drop(&mut self) {
        // Nothing can be done if this fails. Closing the file gives the lock back as well.
        let _ = self.file.unlock();
    }
}
