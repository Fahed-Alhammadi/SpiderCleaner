//! The events Rust sends to the main window. The window sends none.
//!
//! The state of the app and the updater talk to [`Events`], not to Tauri, so both can be
//! tested without a window.

use crate::dto::{
    AppStateView, EVENT_APP_STATE, EVENT_JOB_PROGRESS, EVENT_NAVIGATE, EVENT_UPDATE_STATE,
    JobProgressView, NavTarget, NavigateView, UpdateStateView,
};
use tauri::{AppHandle, Emitter, Runtime};

pub trait Events: Send + Sync {
    fn app_state(&self, state: &AppStateView);
    fn job_progress(&self, progress: &JobProgressView);
    fn update_state(&self, state: &UpdateStateView);
}

/// Sends to the window `main` only. A failed send is dropped: the window reads the state
/// again when it starts to listen.
pub struct WindowEvents<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> WindowEvents<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self { app }
    }
}

impl<R: Runtime> Events for WindowEvents<R> {
    fn app_state(&self, state: &AppStateView) {
        let _ = self.app.emit_to(crate::MAIN_WINDOW, EVENT_APP_STATE, state);
    }

    fn job_progress(&self, progress: &JobProgressView) {
        let _ = self
            .app
            .emit_to(crate::MAIN_WINDOW, EVENT_JOB_PROGRESS, progress);
    }

    fn update_state(&self, state: &UpdateStateView) {
        let _ = self
            .app
            .emit_to(crate::MAIN_WINDOW, EVENT_UPDATE_STATE, state);
    }
}

/// Tells the window to show a screen. Sent by the Mac menu.
pub fn navigate<R: Runtime>(app: &AppHandle<R>, to: NavTarget) {
    let _ = app.emit_to(crate::MAIN_WINDOW, EVENT_NAVIGATE, NavigateView { to });
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::sync::Mutex;

    /// Keeps what was sent. Tests only.
    #[derive(Default)]
    pub struct Recorded {
        pub app_states: Mutex<Vec<AppStateView>>,
        pub progress: Mutex<Vec<JobProgressView>>,
        pub update_states: Mutex<Vec<UpdateStateView>>,
    }

    impl Events for Recorded {
        fn app_state(&self, state: &AppStateView) {
            self.app_states.lock().unwrap().push(state.clone());
        }

        fn job_progress(&self, progress: &JobProgressView) {
            self.progress.lock().unwrap().push(*progress);
        }

        fn update_state(&self, state: &UpdateStateView) {
            self.update_states.lock().unwrap().push(state.clone());
        }
    }
}
