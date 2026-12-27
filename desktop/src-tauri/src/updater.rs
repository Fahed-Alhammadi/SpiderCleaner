//! The update behaviour around the Tauri updater plugin.
//!
//! The plugin does the check, the download and the signature check. It reads `latest.json`
//! from the latest release (the endpoint in `tauri.conf.json`). The app never calls the GitHub
//! API. This file decides when the plugin is asked and what the window is told.
//!
//! - **The gate.** [`Updater`] is made with the answer of
//!   `BuildSafety::may_act_on_real_roots()`. When it is false (a debug build or a development
//!   identifier) the state is `unsupported` for good, no timer runs, and the backend is never
//!   called.
//! - **Once a day, in the background.** A timer ticks 30 seconds after start and then every
//!   hour. A tick checks only when automatic updates are on and the last check is 24 hours old.
//!   A found update is downloaded without asking.
//! - **Never by itself.** The app restarts only in `restart`, which the person starts, and
//!   not while a job runs.
//! - **One icon in the Dock.** On macOS the installed version is started by a small shell
//!   that waits until this process has ended (`relaunch.rs`). Tauri's own restart is used on
//!   Windows and Linux, and on a Mac only when that shell could not be started.
//! - **Every step ends.** The check and the download have time limits ([`Limits`]). A server
//!   that stops answering ends the step as `failed`, and from `failed` the person can check
//!   again, as the daily timer does a day later.
//!
//! The plugin is behind [`UpdateBackend`], so the state machine is tested without a network.

use crate::dto::{ErrorCode, IpcError, UpdateStateView, UpdateStep, UpdateUnsupportedReason};
use crate::events::Events;
use crate::settings::SettingsStore;
use spidercleaner_core::Clock;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// A check at most this often when nobody asks.
pub const CHECK_EVERY_MS: u64 = 24 * 60 * 60 * 1000;
/// The first tick after start, and the time between ticks.
pub const FIRST_TICK: Duration = Duration::from_secs(30);
pub const TICK_EVERY: Duration = Duration::from_secs(60 * 60);
/// While downloading the window hears at most four times a second.
const PROGRESS_EVERY_MS: u64 = 250;

/// How long the plugin may wait for the network. Without these a connection that stalls after it
/// was opened never ends, and the state stays `checking` or `downloading` until the app is closed:
/// no second check starts in those states, by the timer or by the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The whole check: connect, ask, read `latest.json`.
    pub check: Duration,
    /// Reaching the server, for the check and for the download.
    pub connect: Duration,
    /// The longest silence of a server. A download that brings no byte for this long is given up.
    pub stall: Duration,
    /// The whole download, however slowly it comes.
    pub download: Duration,
}

/// The limits of the app. `latest.json` is a small file: half a minute is plenty. A download is
/// given up after a minute of silence. Two hours for all of it is only the last stop for a
/// server that sends a few bytes now and then for ever.
pub const LIMITS: Limits = Limits {
    check: Duration::from_secs(30),
    connect: Duration::from_secs(30),
    stall: Duration::from_secs(60),
    download: Duration::from_secs(2 * 60 * 60),
};

/// The step failed. Why is not shown: the window says which step, nothing from the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateFailed;

/// What does the work. The app uses the Tauri updater plugin. Every call blocks.
pub trait UpdateBackend: Send + Sync {
    /// Asks the feed. `Some(version)` when a newer version is offered.
    fn check(&self) -> Result<Option<String>, UpdateFailed>;
    /// Downloads the update the last check found and checks its signature. Keeps it in memory.
    /// `progress` gets the bytes so far and the total when the server names it.
    fn download(&self, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), UpdateFailed>;
    /// Installs what was downloaded.
    fn install(&self) -> Result<(), UpdateFailed>;
    /// Restarts the app. Called only after a good install, from `Updater::restart`.
    fn restart(&self);
}

/// Runs a piece of work off the calling thread. The tests run it in place.
pub type Spawn = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

pub fn thread_spawn() -> Spawn {
    Arc::new(|work| {
        std::thread::spawn(work);
    })
}

pub struct UpdaterParts {
    /// `BuildSafety::may_act_on_real_roots()`.
    pub allowed: bool,
    pub backend: Arc<dyn UpdateBackend>,
    pub settings: Arc<SettingsStore>,
    pub events: Arc<dyn Events>,
    pub clock: Arc<dyn Clock>,
    /// Takes the app's job slot. `None` while a job runs or a confirmation is open. While
    /// the returned value lives, no job and no confirmation can start.
    pub hold_job_slot: HoldJobSlot,
    pub spawn: Spawn,
}

/// The job slot, held. Dropping it frees the slot.
pub type HeldJobSlot = Box<dyn Send>;
pub type HoldJobSlot = Arc<dyn Fn() -> Option<HeldJobSlot> + Send + Sync>;

pub struct Updater {
    parts: UpdaterParts,
    state: Mutex<UpdateStateView>,
    /// The job slot, kept from a good install until the process ends.
    restarting: Mutex<Option<HeldJobSlot>>,
}

fn unavailable() -> IpcError {
    IpcError::new(
        ErrorCode::UpdateUnavailable,
        "this build does not update itself",
    )
}

impl Updater {
    pub fn new(parts: UpdaterParts) -> Arc<Updater> {
        let state = if parts.allowed {
            UpdateStateView::Idle {
                last_checked_at_ms: parts.settings.last_update_check_at_ms(),
            }
        } else {
            UpdateStateView::Unsupported {
                reason: UpdateUnsupportedReason::DevelopmentBuild,
            }
        };
        Arc::new(Updater {
            parts,
            state: Mutex::new(state),
            restarting: Mutex::new(None),
        })
    }

    fn lock(&self) -> MutexGuard<'_, UpdateStateView> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn state(&self) -> UpdateStateView {
        self.lock().clone()
    }

    fn set(&self, state: UpdateStateView) {
        *self.lock() = state.clone();
        self.parts.events.update_state(&state);
    }

    /// Starts the timer, if this build updates itself at all.
    pub fn start_timer(self: &Arc<Self>) {
        if !self.parts.allowed {
            return;
        }
        let updater = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(FIRST_TICK);
            loop {
                updater.tick();
                std::thread::sleep(TICK_EVERY);
            }
        });
    }

    /// One tick of the timer. Checks only when automatic updates are on, nothing is under way
    /// and the last check is a day old.
    pub fn tick(self: &Arc<Self>) {
        if !self.parts.allowed || !self.parts.settings.get().automatic_updates {
            return;
        }
        let due = match self.parts.settings.last_update_check_at_ms() {
            None => true,
            Some(last) => self.parts.clock.now_unix_ms().saturating_sub(last) >= CHECK_EVERY_MS,
        };
        if due {
            self.begin_check(false, false);
        }
    }

    /// `update_check`: a check the person asked for. It always runs, whatever the switch says.
    /// While a check or a download is under way it answers with the current state.
    pub fn check(self: &Arc<Self>) -> Result<UpdateStateView, IpcError> {
        if !self.parts.allowed {
            return Err(unavailable());
        }
        self.begin_check(true, true);
        Ok(self.state())
    }

    fn begin_check(self: &Arc<Self>, manual: bool, from_available: bool) {
        {
            let mut state = self.lock();
            let may = match &*state {
                UpdateStateView::Idle { .. }
                | UpdateStateView::UpToDate { .. }
                | UpdateStateView::Failed { .. } => true,
                UpdateStateView::Available { .. } => from_available,
                UpdateStateView::Unsupported { .. }
                | UpdateStateView::Checking { .. }
                | UpdateStateView::Downloading { .. }
                | UpdateStateView::Ready { .. } => false,
            };
            if !may {
                return;
            }
            *state = UpdateStateView::Checking { manual };
        }
        self.parts
            .events
            .update_state(&UpdateStateView::Checking { manual });
        let updater = Arc::clone(self);
        (self.parts.spawn)(Box::new(move || updater.run_check()));
    }

    fn run_check(&self) {
        let found = self.parts.backend.check();
        // Written after every check, also a failed one: a server that fails is asked once a day.
        let now = self.parts.clock.now_unix_ms();
        self.parts.settings.set_last_update_check_at_ms(now);
        match found {
            Err(UpdateFailed) => self.set(UpdateStateView::Failed {
                step: UpdateStep::Check,
                last_checked_at_ms: Some(now),
            }),
            Ok(None) => self.set(UpdateStateView::UpToDate { checked_at_ms: now }),
            Ok(Some(version)) => {
                if self.parts.settings.get().automatic_updates {
                    self.run_download(version);
                } else {
                    // Off means: ask before downloading.
                    self.set(UpdateStateView::Available { version });
                }
            }
        }
    }

    /// `update_download`: the person said yes to the version that was found.
    pub fn download(self: &Arc<Self>) -> Result<UpdateStateView, IpcError> {
        if !self.parts.allowed {
            return Err(unavailable());
        }
        let version = {
            let mut state = self.lock();
            let UpdateStateView::Available { version } = &*state else {
                return Err(IpcError::new(
                    ErrorCode::UpdateNotReady,
                    "no update waits for a download",
                ));
            };
            let version = version.clone();
            *state = UpdateStateView::Downloading {
                version: version.clone(),
                downloaded_bytes: 0,
                total_bytes: None,
            };
            version
        };
        let updater = Arc::clone(self);
        let state = self.state();
        self.parts.events.update_state(&state);
        (self.parts.spawn)(Box::new(move || updater.run_download(version)));
        Ok(self.state())
    }

    fn run_download(&self, version: String) {
        self.set(UpdateStateView::Downloading {
            version: version.clone(),
            downloaded_bytes: 0,
            total_bytes: None,
        });
        let mut last_told = self.parts.clock.now_unix_ms();
        let mut progress = |downloaded_bytes: u64, total_bytes: Option<u64>| {
            let now = self.parts.clock.now_unix_ms();
            if now.saturating_sub(last_told) < PROGRESS_EVERY_MS {
                return;
            }
            last_told = now;
            self.set(UpdateStateView::Downloading {
                version: version.clone(),
                downloaded_bytes,
                total_bytes,
            });
        };
        match self.parts.backend.download(&mut progress) {
            Ok(()) => self.set(UpdateStateView::Ready { version }),
            Err(UpdateFailed) => self.set(UpdateStateView::Failed {
                step: UpdateStep::Download,
                last_checked_at_ms: self.parts.settings.last_update_check_at_ms(),
            }),
        }
    }

    /// `update_restart`: installs the downloaded update and restarts the app. Only when the
    /// person asks, only in `ready`, and never while a job runs or a confirmation is open.
    ///
    /// The job slot is taken for the install and stays taken until the process ends. So no
    /// job and no confirmation can start while the app is being replaced: the install takes
    /// seconds on macOS, and on Windows the installer ends the process by itself. A failed
    /// install frees the slot.
    pub fn restart(&self) -> Result<(), IpcError> {
        if !self.parts.allowed {
            return Err(unavailable());
        }
        if !matches!(*self.lock(), UpdateStateView::Ready { .. }) {
            return Err(IpcError::new(
                ErrorCode::UpdateNotReady,
                "no update is downloaded",
            ));
        }
        let Some(held) = (self.parts.hold_job_slot)() else {
            return Err(IpcError::new(
                ErrorCode::JobRunning,
                "a job is running or a confirmation is open",
            ));
        };
        if self.parts.backend.install().is_err() {
            drop(held);
            self.set(UpdateStateView::Failed {
                step: UpdateStep::Install,
                last_checked_at_ms: self.parts.settings.last_update_check_at_ms(),
            });
            return Err(IpcError::new(
                ErrorCode::Internal,
                "the update could not be installed",
            ));
        }
        *self.restarting.lock().unwrap_or_else(|e| e.into_inner()) = Some(held);
        self.parts.backend.restart();
        Ok(())
    }
}

/// The Tauri updater plugin as the backend. It is asked only through [`Updater`], so never in a
/// build whose gate says no.
pub struct PluginBackend<R: tauri::Runtime> {
    app: tauri::AppHandle<R>,
    limits: Limits,
    found: Mutex<Option<tauri_plugin_updater::Update>>,
    downloaded: Mutex<Option<(tauri_plugin_updater::Update, Vec<u8>)>>,
}

impl<R: tauri::Runtime> PluginBackend<R> {
    /// The backend of the app, with [`LIMITS`].
    pub fn new(app: tauri::AppHandle<R>) -> Self {
        Self::with_limits(app, LIMITS)
    }

    /// The same with other limits. The tests use short ones.
    pub fn with_limits(app: tauri::AppHandle<R>, limits: Limits) -> Self {
        Self {
            app,
            limits,
            found: Mutex::new(None),
            downloaded: Mutex::new(None),
        }
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }
}

#[cfg(target_os = "macos")]
impl<R: tauri::Runtime> PluginBackend<R> {
    /// Hands the start of the installed version to a shell that waits for this process to
    /// end, then asks the app to exit. False when that could not be set up (the program does
    /// not run from an `.app` folder, or the shell did not start): the caller then restarts
    /// as Tauri does, which is better than an app that stays closed.
    fn leave_then_open(&self) -> bool {
        use crate::relaunch;
        let program = std::env::current_exe().unwrap_or_default();
        let Some(bundle) = relaunch::bundle_of(&program) else {
            return false;
        };
        if relaunch::start_after(std::process::id(), &relaunch::open_command(bundle)).is_err() {
            return false;
        }
        // The exit goes through the event loop, which cleans up as for any quit. It is not
        // refused: the job slot is `Restarting` now, which does not keep the app open.
        self.app.exit(0);
        true
    }
}

impl<R: tauri::Runtime> UpdateBackend for PluginBackend<R> {
    fn check(&self) -> Result<Option<String>, UpdateFailed> {
        use tauri_plugin_updater::UpdaterExt;
        let Limits {
            check,
            connect,
            stall,
            ..
        } = self.limits;
        let updater = self
            .app
            .updater_builder()
            // The whole check. The plugin has no limit unless one is set.
            .timeout(check)
            // For the check and the download: how long to wait for the server to be reached,
            // and how long it may be silent in the middle of an answer.
            .configure_client(move |client| client.connect_timeout(connect).read_timeout(stall))
            .build()
            .map_err(|_| UpdateFailed)?;
        let update = tauri::async_runtime::block_on(updater.check()).map_err(|_| UpdateFailed)?;
        let version = update.as_ref().map(|update| update.version.clone());
        *self.found.lock().unwrap_or_else(|e| e.into_inner()) = update;
        Ok(version)
    }

    fn download(&self, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), UpdateFailed> {
        let mut update = self
            .found
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or(UpdateFailed)?;
        // The update carries the limit of the check. A download gets its own, longer one. The
        // limits on connecting and on silence stay as the check set them.
        update.timeout = Some(self.limits.download);
        let mut so_far: u64 = 0;
        // The plugin checks the signature against the public key in tauri.conf.json before it
        // returns the bytes.
        let bytes = tauri::async_runtime::block_on(update.download(
            |chunk, total| {
                so_far = so_far.saturating_add(u64::try_from(chunk).unwrap_or(u64::MAX));
                progress(so_far, total);
            },
            || {},
        ))
        .map_err(|_| UpdateFailed)?;
        *self.downloaded.lock().unwrap_or_else(|e| e.into_inner()) = Some((update, bytes));
        Ok(())
    }

    fn install(&self) -> Result<(), UpdateFailed> {
        let downloaded = self
            .downloaded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let (update, bytes) = downloaded.ok_or(UpdateFailed)?;
        update.install(bytes).map_err(|_| UpdateFailed)
    }

    fn restart(&self) {
        // On a Mac the installed version starts only once this one has ended. Tauri's own
        // restart opens it first, and the Dock then shows a second icon beside the kept one.
        #[cfg(target_os = "macos")]
        if self.leave_then_open() {
            return;
        }
        self.app.request_restart();
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod plugin_tests;
