//! What pure code needs from the outside world. Tests pass fixed ones.
//!
//! This crate itself never reads a clock and never makes a random number.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The time, in milliseconds since 1970.
pub trait Clock: Send + Sync {
    fn now_unix_ms(&self) -> u64;
}

/// A source of new 128-bit IDs.
pub trait IdSource: Send + Sync {
    fn next_u128(&self) -> u128;
}

/// A request to stop a job. Cloning gives another handle to the same request. Once cancelled it
/// stays cancelled. The job reads it only at safe points.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_token_is_not_cancelled() {
        assert!(!CancelToken::new().is_cancelled());
        assert!(!CancelToken::default().is_cancelled());
    }

    #[test]
    fn every_clone_sees_the_cancel_and_it_stays() {
        let token = CancelToken::new();
        let other = token.clone();
        let from_thread = token.clone();
        std::thread::spawn(move || from_thread.cancel())
            .join()
            .unwrap();
        assert!(token.is_cancelled());
        assert!(other.is_cancelled());
        other.cancel();
        assert!(token.is_cancelled());
    }

    #[test]
    fn the_ports_can_be_shared_between_threads() {
        struct Fixed;
        impl Clock for Fixed {
            fn now_unix_ms(&self) -> u64 {
                42
            }
        }
        impl IdSource for Fixed {
            fn next_u128(&self) -> u128 {
                7
            }
        }
        let clock: Arc<dyn Clock> = Arc::new(Fixed);
        let ids: Arc<dyn IdSource> = Arc::new(Fixed);
        assert_eq!(clock.now_unix_ms(), 42);
        assert_eq!(ids.next_u128(), 7);
    }
}
