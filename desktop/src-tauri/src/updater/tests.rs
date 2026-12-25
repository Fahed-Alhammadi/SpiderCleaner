//! The update state machine, with a backend that only plays. No network, no plugin.

use super::*;
use crate::dto::SettingsChange;
use crate::events::fake::Recorded;
use crate::observer::{SharedSlot, Slot, SlotGuard, lock as lock_slot};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const T: u64 = 1_798_100_000_000;

struct TestClock(AtomicU64);

impl Clock for TestClock {
    fn now_unix_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct Played {
    /// What the next check finds.
    offer: Mutex<Option<Result<Option<String>, UpdateFailed>>>,
    download_fails: AtomicBool,
    install_fails: AtomicBool,
    /// The progress calls a download makes: (clock advance, bytes, total).
    chunks: Mutex<Vec<(u64, u64, Option<u64>)>>,
    calls: Mutex<Vec<&'static str>>,
    clock: Mutex<Option<Arc<TestClock>>>,
}

impl Played {
    fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }
    fn offers(&self, offer: Result<Option<&str>, UpdateFailed>) {
        *self.offer.lock().unwrap() = Some(offer.map(|v| v.map(str::to_owned)));
    }
}

impl UpdateBackend for Played {
    fn check(&self) -> Result<Option<String>, UpdateFailed> {
        self.calls.lock().unwrap().push("check");
        self.offer.lock().unwrap().clone().unwrap_or(Ok(None))
    }

    fn download(&self, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), UpdateFailed> {
        self.calls.lock().unwrap().push("download");
        let clock = self.clock.lock().unwrap().clone();
        for (advance, bytes, total) in self.chunks.lock().unwrap().iter() {
            if let Some(clock) = &clock {
                clock.0.fetch_add(*advance, Ordering::SeqCst);
            }
            progress(*bytes, *total);
        }
        if self.download_fails.load(Ordering::SeqCst) {
            Err(UpdateFailed)
        } else {
            Ok(())
        }
    }

    fn install(&self) -> Result<(), UpdateFailed> {
        self.calls.lock().unwrap().push("install");
        if self.install_fails.load(Ordering::SeqCst) {
            Err(UpdateFailed)
        } else {
            Ok(())
        }
    }

    fn restart(&self) {
        self.calls.lock().unwrap().push("restart");
    }
}

struct World {
    backend: Arc<Played>,
    settings: Arc<SettingsStore>,
    events: Arc<Recorded>,
    clock: Arc<TestClock>,
    /// The job slot of the app.
    slot: SharedSlot,
    updater: Arc<Updater>,
    /// Last, so that it is dropped last: Windows cannot remove a folder while a handle
    /// into it is open.
    _tmp: tempfile::TempDir,
}

/// The updater takes the slot the way the app lets it.
fn hold(slot: &SharedSlot) -> HoldJobSlot {
    let slot = Arc::clone(slot);
    Arc::new(move || SlotGuard::take_for_restart(&slot).map(|held| Box::new(held) as HeldJobSlot))
}

impl World {
    fn sent(&self) -> Vec<UpdateStateView> {
        self.events.update_states.lock().unwrap().clone()
    }
    fn automatic(&self, on: bool) {
        self.settings
            .set(SettingsChange {
                automatic_updates: Some(on),
                appearance: None,
            })
            .unwrap();
    }
}

fn world(allowed: bool) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let settings = Arc::new(SettingsStore::open(
        &tmp.path().join("config"),
        &tmp.path().join("data"),
    ));
    let backend = Arc::new(Played::default());
    let events = Arc::new(Recorded::default());
    let clock = Arc::new(TestClock(AtomicU64::new(T)));
    *backend.clock.lock().unwrap() = Some(Arc::clone(&clock));
    let slot = SharedSlot::default();
    let updater = Updater::new(UpdaterParts {
        allowed,
        backend: Arc::clone(&backend) as Arc<dyn UpdateBackend>,
        settings: Arc::clone(&settings),
        events: Arc::clone(&events) as Arc<dyn Events>,
        clock: Arc::clone(&clock) as Arc<dyn Clock>,
        hold_job_slot: hold(&slot),
        // In place: a call returns when the work is done.
        spawn: Arc::new(|work| work()),
    });
    World {
        _tmp: tmp,
        backend,
        settings,
        events,
        clock,
        slot,
        updater,
    }
}

fn ready(version: &str) -> UpdateStateView {
    UpdateStateView::Ready {
        version: version.into(),
    }
}

#[test]
fn where_the_gate_says_no_nothing_is_ever_asked_of_the_backend() {
    let w = world(false);
    w.backend.offers(Ok(Some("9.9.9")));
    let unsupported = UpdateStateView::Unsupported {
        reason: UpdateUnsupportedReason::DevelopmentBuild,
    };
    assert_eq!(w.updater.state(), unsupported);
    assert_eq!(
        w.updater.check().unwrap_err().code,
        ErrorCode::UpdateUnavailable
    );
    assert_eq!(
        w.updater.download().unwrap_err().code,
        ErrorCode::UpdateUnavailable
    );
    assert_eq!(
        w.updater.restart().unwrap_err().code,
        ErrorCode::UpdateUnavailable
    );
    // The timer does nothing either, however long ago the last check was.
    w.updater.tick();
    w.clock.0.fetch_add(10 * CHECK_EVERY_MS, Ordering::SeqCst);
    w.updater.tick();
    w.updater.start_timer();
    assert_eq!(w.updater.state(), unsupported);
    assert!(w.backend.calls().is_empty());
    assert!(w.sent().is_empty());
    assert_eq!(w.settings.last_update_check_at_ms(), None);
}

#[test]
fn the_gate_of_this_build_is_the_one_of_the_safety_gate() {
    use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER, RELEASE_IDENTIFIER};
    // A development identifier never updates. A debug build never does either.
    assert!(!BuildSafety::current(DEV_IDENTIFIER).may_act_on_real_roots());
    assert_eq!(
        BuildSafety::current(RELEASE_IDENTIFIER).may_act_on_real_roots(),
        !cfg!(debug_assertions)
    );
}

#[test]
fn a_daily_tick_checks_downloads_in_the_background_and_waits_for_the_person() {
    let w = world(true);
    assert!(w.settings.get().automatic_updates);
    assert_eq!(
        w.updater.state(),
        UpdateStateView::Idle {
            last_checked_at_ms: None
        }
    );
    w.backend.offers(Ok(Some("1.2.0")));
    w.updater.tick();
    assert_eq!(w.backend.calls(), ["check", "download"]);
    assert_eq!(w.updater.state(), ready("1.2.0"));
    assert_eq!(
        w.sent(),
        [
            UpdateStateView::Checking { manual: false },
            UpdateStateView::Downloading {
                version: "1.2.0".into(),
                downloaded_bytes: 0,
                total_bytes: None
            },
            ready("1.2.0"),
        ]
    );
    assert_eq!(w.settings.last_update_check_at_ms(), Some(T));
    // It never installs or restarts by itself, however many ticks pass.
    for _ in 0..5 {
        w.clock.0.fetch_add(CHECK_EVERY_MS, Ordering::SeqCst);
        w.updater.tick();
    }
    assert_eq!(w.backend.calls(), ["check", "download"]);
    assert_eq!(w.updater.state(), ready("1.2.0"));
}

#[test]
fn a_tick_checks_at_most_once_in_24_hours() {
    let w = world(true);
    w.updater.tick();
    assert_eq!(
        w.updater.state(),
        UpdateStateView::UpToDate { checked_at_ms: T }
    );
    w.clock.0.fetch_add(CHECK_EVERY_MS - 1, Ordering::SeqCst);
    w.updater.tick();
    assert_eq!(w.backend.calls(), ["check"]);
    w.clock.0.fetch_add(1, Ordering::SeqCst);
    w.updater.tick();
    assert_eq!(w.backend.calls(), ["check", "check"]);
    assert_eq!(
        w.updater.state(),
        UpdateStateView::UpToDate {
            checked_at_ms: T + CHECK_EVERY_MS
        }
    );
}

#[test]
fn a_failed_check_is_also_remembered_so_a_broken_server_is_asked_once_a_day() {
    let w = world(true);
    w.backend.offers(Err(UpdateFailed));
    w.updater.tick();
    assert_eq!(
        w.updater.state(),
        UpdateStateView::Failed {
            step: UpdateStep::Check,
            last_checked_at_ms: Some(T)
        }
    );
    w.updater.tick();
    assert_eq!(w.backend.calls(), ["check"]);
    // The next start reads the time from state.json.
    assert_eq!(w.settings.last_update_check_at_ms(), Some(T));
    // The person can always ask again.
    w.backend.offers(Ok(None));
    let state = w.updater.check().unwrap();
    assert_eq!(state, UpdateStateView::UpToDate { checked_at_ms: T });
    assert_eq!(w.backend.calls(), ["check", "check"]);
}

#[test]
fn with_automatic_updates_off_nothing_is_checked_until_asked_and_the_download_is_asked_for() {
    let w = world(true);
    w.automatic(false);
    w.backend.offers(Ok(Some("1.2.0")));
    w.clock.0.fetch_add(3 * CHECK_EVERY_MS, Ordering::SeqCst);
    w.updater.tick();
    assert!(w.backend.calls().is_empty());

    let available = UpdateStateView::Available {
        version: "1.2.0".into(),
    };
    assert_eq!(w.updater.check().unwrap(), available);
    assert_eq!(w.backend.calls(), ["check"]);
    assert_eq!(
        w.sent(),
        [
            UpdateStateView::Checking { manual: true },
            available.clone()
        ]
    );
    // A restart is not possible before the download.
    assert_eq!(
        w.updater.restart().unwrap_err().code,
        ErrorCode::UpdateNotReady
    );
    // The timer leaves an offered update alone.
    w.clock.0.fetch_add(3 * CHECK_EVERY_MS, Ordering::SeqCst);
    w.updater.tick();
    assert_eq!(w.updater.state(), available);

    assert_eq!(w.updater.download().unwrap(), ready("1.2.0"));
    assert_eq!(w.backend.calls(), ["check", "download"]);
    // Only an offered update can be downloaded.
    assert_eq!(
        w.updater.download().unwrap_err().code,
        ErrorCode::UpdateNotReady
    );
}

#[test]
fn a_check_or_a_download_under_way_ignores_a_second_check() {
    for state in [
        UpdateStateView::Checking { manual: false },
        UpdateStateView::Downloading {
            version: "1.2.0".into(),
            downloaded_bytes: 5,
            total_bytes: Some(10),
        },
        ready("1.2.0"),
    ] {
        let w = world(true);
        *w.updater.lock() = state.clone();
        assert_eq!(w.updater.check().unwrap(), state);
        w.updater.tick();
        assert!(w.backend.calls().is_empty());
        assert!(w.sent().is_empty());
    }
}

#[test]
fn a_failed_download_is_a_state_and_the_next_check_starts_again() {
    let w = world(true);
    w.backend.offers(Ok(Some("1.2.0")));
    w.backend.download_fails.store(true, Ordering::SeqCst);
    assert_eq!(
        w.updater.check().unwrap(),
        UpdateStateView::Failed {
            step: UpdateStep::Download,
            last_checked_at_ms: Some(T)
        }
    );
    assert_eq!(
        w.updater.restart().unwrap_err().code,
        ErrorCode::UpdateNotReady
    );
    w.backend.download_fails.store(false, Ordering::SeqCst);
    assert_eq!(w.updater.check().unwrap(), ready("1.2.0"));
}

#[test]
fn the_window_hears_of_a_download_at_most_four_times_a_second() {
    let w = world(true);
    w.backend.offers(Ok(Some("1.2.0")));
    *w.backend.chunks.lock().unwrap() = vec![
        (10, 100, Some(1000)),
        (10, 200, Some(1000)),
        (230, 300, Some(1000)),
        (100, 400, Some(1000)),
        (150, 500, Some(1000)),
    ];
    w.updater.check().unwrap();
    let told: Vec<u64> = w
        .sent()
        .iter()
        .filter_map(|state| match state {
            UpdateStateView::Downloading {
                downloaded_bytes, ..
            } => Some(*downloaded_bytes),
            _ => None,
        })
        .collect();
    // The start, then one after 250 ms and one after 250 ms more.
    assert_eq!(told, [0, 300, 500]);
    assert_eq!(w.sent().last(), Some(&ready("1.2.0")));
}

#[test]
fn restart_installs_only_when_ready_and_never_while_a_job_runs() {
    let w = world(true);
    assert_eq!(
        w.updater.restart().unwrap_err().code,
        ErrorCode::UpdateNotReady
    );
    w.backend.offers(Ok(Some("1.2.0")));
    w.updater.check().unwrap();
    assert_eq!(w.updater.state(), ready("1.2.0"));

    // A confirmation is open, or a job runs.
    let job = SlotGuard::take(&w.slot).unwrap();
    assert_eq!(w.updater.restart().unwrap_err().code, ErrorCode::JobRunning);
    assert_eq!(w.backend.calls(), ["check", "download"]);
    assert_eq!(w.updater.state(), ready("1.2.0"));

    drop(job);
    w.updater.restart().unwrap();
    assert_eq!(
        w.backend.calls(),
        ["check", "download", "install", "restart"]
    );
}

#[test]
fn from_the_install_to_the_end_of_the_process_nothing_else_can_start() {
    let w = world(true);
    w.backend.offers(Ok(Some("1.2.0")));
    w.updater.check().unwrap();
    w.updater.restart().unwrap();
    // The slot stays taken after the restart was asked for: a plan, a run or a reset that
    // comes now is refused, and a second restart too.
    assert!(matches!(*lock_slot(&w.slot), Slot::Restarting));
    assert!(SlotGuard::take(&w.slot).is_none());
    assert_eq!(w.updater.restart().unwrap_err().code, ErrorCode::JobRunning);
    assert_eq!(
        w.backend.calls(),
        ["check", "download", "install", "restart"]
    );
}

#[test]
fn a_failed_install_does_not_restart() {
    let w = world(true);
    w.backend.offers(Ok(Some("1.2.0")));
    w.updater.check().unwrap();
    w.backend.install_fails.store(true, Ordering::SeqCst);
    assert_eq!(w.updater.restart().unwrap_err().code, ErrorCode::Internal);
    assert_eq!(w.backend.calls(), ["check", "download", "install"]);
    // The slot is free again: the app goes on as before.
    assert!(matches!(*lock_slot(&w.slot), Slot::Free));
    assert_eq!(
        w.updater.state(),
        UpdateStateView::Failed {
            step: UpdateStep::Install,
            last_checked_at_ms: Some(T)
        }
    );
}

#[test]
fn the_last_check_of_an_earlier_run_is_read_at_start() {
    let tmp = tempfile::tempdir().unwrap();
    let (config, data) = (tmp.path().join("c"), tmp.path().join("d"));
    SettingsStore::open(&config, &data).set_last_update_check_at_ms(T - 5);
    let settings = Arc::new(SettingsStore::open(&config, &data));
    let backend = Arc::new(Played::default());
    let updater = Updater::new(UpdaterParts {
        allowed: true,
        backend: Arc::clone(&backend) as Arc<dyn UpdateBackend>,
        settings,
        events: Arc::new(Recorded::default()),
        clock: Arc::new(TestClock(AtomicU64::new(T))),
        hold_job_slot: hold(&SharedSlot::default()),
        spawn: Arc::new(|work| work()),
    });
    assert_eq!(
        updater.state(),
        UpdateStateView::Idle {
            last_checked_at_ms: Some(T - 5)
        }
    );
    // Five milliseconds ago: the tick has nothing to do.
    updater.tick();
    assert!(backend.calls().is_empty());
}

#[test]
fn the_feed_is_a_file_of_the_latest_release_and_never_the_github_api() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    let endpoints = config["plugins"]["updater"]["endpoints"]
        .as_array()
        .unwrap();
    assert_eq!(endpoints.len(), 1);
    let endpoint = endpoints[0].as_str().unwrap();
    assert!(endpoint.ends_with("/releases/latest/download/latest.json"));
    assert!(endpoint.starts_with("https://github.com/"));
    // Nothing on the Rust side names the API host. The needle is put together here so that
    // this file does not hold it.
    let needle = ["api", "github", "com"].join(".");
    for source in [
        include_str!("../updater.rs"),
        include_str!("../about.rs"),
        include_str!("../commands.rs"),
        include_str!("../lib.rs"),
    ] {
        assert!(!source.contains(&needle));
    }
}
