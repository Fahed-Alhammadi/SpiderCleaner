//! One job at a time for all engines on one data folder.

use crate::common::*;
use spidercleaner_core::{
    AppKey, AppRecord, CancelToken, Inventory, JobOutcome, MutationPermit, NativeOutcome, PlaceId,
    Platform, Preflight, RelPath,
};
use spidercleaner_engine::{
    Engine, EngineConfig, EngineError, EnginePorts, Observer, Progress, Stage,
};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::{
    AccessGap, AdapterKind, AppDetail, AppIcon, AppSize, FixtureAdapter, PlatformAdapter,
    PlatformError, RecordedTraces, UninstallOptions, UninstallPreview,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long one thread of a test waits for the other before it fails. Far more than the slowest
/// machine needs: the other thread has nothing to do but reach its next line. Without a limit a
/// test that fails in the middle would wait for good, and the whole test run with it.
const PATIENCE: Duration = Duration::from_secs(120);

/// Stops the job at its first step until the test lets it go on.
struct Gate {
    started: Mutex<Option<Sender<()>>>,
    go: Mutex<Receiver<()>>,
}

impl Observer for Gate {
    fn progress(&self, _progress: &Progress) {
        if let Some(started) = self.started.lock().unwrap().take() {
            started.send(()).unwrap();
            self.go
                .lock()
                .unwrap()
                .recv_timeout(PATIENCE)
                .expect("the test never let the job go on");
        }
    }
}

/// Lets the job go on when the test leaves the scope, also when an assertion failed there: the
/// scope waits for the job's thread, and the job waits at the gate.
struct LetGo(Sender<()>);

impl Drop for LetGo {
    fn drop(&mut self) {
        // Nobody listens any more when the test let the job go on itself.
        let _ = self.0.send(());
    }
}

#[test]
fn a_second_engine_is_busy_while_a_job_runs() {
    let w = world(two_mac_apps());
    let (started_tx, started_rx) = channel();
    let (go_tx, go_rx) = channel();
    let mut ports = w.ports();
    ports.observer = Arc::new(Gate {
        started: Mutex::new(Some(started_tx)),
        go: Mutex::new(go_rx),
    });
    let first = w.engine_with(ports);
    let notes_plan = first.plan_uninstall(&mac(NOTES)).unwrap();

    let removal = std::thread::scope(|scope| {
        let job = scope
            .spawn(|| first.run_uninstall(notes_plan.body().id, notes_plan.digest(), &no_cancel()));
        let _let_go = LetGo(go_tx.clone());
        started_rx
            .recv_timeout(PATIENCE)
            .expect("the job never reached its first step");

        // The job holds the lock. A second engine on the same folder opens for reading only.
        let second = w.engine();
        assert!(second.startup().read_only);
        assert!(second.inventory().unwrap().find(&mac(PAINT)).is_some());
        assert!(second.recovery_items().unwrap().is_empty());
        assert_eq!(second.history(10).unwrap().len(), 1);
        // It may prepare a plan, but not run it.
        let paint_plan = second.plan_uninstall(&mac(PAINT)).unwrap();
        assert_eq!(
            second
                .run_uninstall(paint_plan.body().id, paint_plan.digest(), &no_cancel())
                .map(|_| ()),
            Err(EngineError::Busy)
        );
        assert_eq!(second.reconcile(), Err(EngineError::Busy));
        // Being refused did not use the plan up, and the running job was not closed.
        assert!(second.inventory().unwrap().find(&mac(PAINT)).is_some());
        // A second job on the first engine, from another thread, is refused as well.
        assert_eq!(first.reconcile(), Err(EngineError::Busy));
        assert_eq!(
            first
                .run_uninstall(paint_plan.body().id, paint_plan.digest(), &no_cancel())
                .map(|_| ()),
            Err(EngineError::Busy)
        );

        go_tx.send(()).unwrap();
        let summary = job.join().unwrap().unwrap();
        assert_eq!(summary.outcome, JobOutcome::Completed);

        // The lock is free again. The job of the first engine was finished, not interrupted.
        let settled = second.reconcile().unwrap();
        assert!(!settled.read_only && settled.interrupted_jobs.is_empty());
        let paint = second
            .run_uninstall(paint_plan.body().id, paint_plan.digest(), &no_cancel())
            .unwrap();
        assert_eq!(paint.outcome, JobOutcome::Completed);
        summary.removal.unwrap()
    });

    // Two engines that take turns do not confuse the journal: each reads it when it gets the
    // lock.
    let second = w.engine();
    let scan = first.scan_leftovers(&removal).unwrap();
    assert_eq!(apply(&first, &plan_all(&first, &scan)).done, 8);
    assert_eq!(second.recovery_items().unwrap().len(), 8);
    let half: Vec<_> = item_ids(&second).into_iter().take(4).collect();
    assert_eq!(apply(&second, &second.plan_restore(&half).unwrap()).done, 4);
    let rest = item_ids(&first);
    assert_eq!(rest.len(), 4);
    assert_eq!(apply(&first, &first.plan_purge(&rest).unwrap()).done, 4);
    assert!(second.recovery_items().unwrap().is_empty());
    index_matches_journal(&second);
    drop(first);
    drop(second);
    let third = w.engine();
    assert!(third.startup().changed.is_empty() && third.startup().interrupted_jobs.is_empty());
}

/// A measurement takes no lock: it neither waits for a running job nor is refused by it, on
/// the engine that runs the job and on a second one. Whether the window shows it while a job
/// runs is for the app to decide.
#[test]
fn a_measurement_does_not_wait_for_a_running_job() {
    let w = world(two_mac_apps());
    let (started_tx, started_rx) = channel();
    let (go_tx, go_rx) = channel();
    let mut ports = w.ports();
    ports.observer = Arc::new(Gate {
        started: Mutex::new(Some(started_tx)),
        go: Mutex::new(go_rx),
    });
    let first = w.engine_with(ports);
    let before = first.measure_data(&mac(PAINT)).unwrap();
    assert_eq!(before.places.len(), 8);
    let plan = first.plan_uninstall(&mac(NOTES)).unwrap();

    std::thread::scope(|scope| {
        let job = scope.spawn(|| first.run_uninstall(plan.body().id, plan.digest(), &no_cancel()));
        let _let_go = LetGo(go_tx.clone());
        started_rx
            .recv_timeout(PATIENCE)
            .expect("the job never reached its first step");

        // The job stands at its first step and holds the lock.
        assert_eq!(first.reconcile(), Err(EngineError::Busy));
        assert_eq!(first.measure_data(&mac(PAINT)).unwrap(), before);
        assert!(first.measure_data(&mac(NOTES)).unwrap().supported);
        let second = w.engine();
        assert!(second.startup().read_only);
        assert_eq!(second.measure_data(&mac(PAINT)).unwrap(), before);

        // The job goes on as if nobody had looked.
        go_tx.send(()).unwrap();
        let summary = job.join().unwrap().unwrap();
        assert_eq!(summary.outcome, JobOutcome::Completed);
        assert!(summary.removal.is_some());
    });
    assert_eq!(first.measure_data(&mac(PAINT)).unwrap(), before);
}

/// Stops a cleanup when `at` of its moves have ended, until the test lets it go on.
struct GateAfterMoves {
    at: u32,
    reached: Mutex<Option<Sender<()>>>,
    go: Mutex<Receiver<()>>,
}

impl Observer for GateAfterMoves {
    fn progress(&self, progress: &Progress) {
        if progress.stage != Stage::Quarantine || progress.done < self.at {
            return;
        }
        if let Some(reached) = self.reached.lock().unwrap().take() {
            reached.send(()).unwrap();
            self.go
                .lock()
                .unwrap()
                .recv_timeout(PATIENCE)
                .expect("the test never let the job go on");
        }
    }
}

/// A system that lists one application more than the system it stands in front of: the
/// application was installed again while its old leftovers are still being moved. Everything
/// else is the answer of the system behind it.
struct InstalledAgain {
    behind: Arc<dyn PlatformAdapter>,
    again: AppRecord,
}

impl PlatformAdapter for InstalledAgain {
    fn kind(&self) -> AdapterKind {
        self.behind.kind()
    }

    fn platform(&self) -> Platform {
        self.behind.platform()
    }

    fn root(&self) -> &Arc<FsRoot> {
        self.behind.root()
    }

    fn home(&self) -> &RelPath {
        self.behind.home()
    }

    fn inventory(&self) -> Result<Inventory, PlatformError> {
        let mut inventory = self.behind.inventory()?;
        if inventory.find(&self.again.key).is_none() {
            inventory.apps.push(self.again.clone());
        }
        Ok(inventory)
    }

    fn preflight(&self, app: &AppKey) -> Result<Preflight, PlatformError> {
        self.behind.preflight(app)
    }

    fn native_uninstall(
        &self,
        permit: &MutationPermit,
        app: &AppRecord,
        cancel: &CancelToken,
    ) -> Result<NativeOutcome, PlatformError> {
        self.behind.native_uninstall(permit, app, cancel)
    }

    fn detail(&self, app: &AppKey) -> Result<AppDetail, PlatformError> {
        self.behind.detail(app)
    }

    fn prepare_uninstall(
        &self,
        app: &AppKey,
        options: &UninstallOptions,
    ) -> Result<UninstallPreview, PlatformError> {
        self.behind.prepare_uninstall(app, options)
    }

    fn access_gaps(&self) -> Vec<AccessGap> {
        self.behind.access_gaps()
    }

    fn known_elsewhere(&self, app: &AppKey) -> Result<bool, PlatformError> {
        self.behind.known_elsewhere(app)
    }

    fn recorded_traces(&self, app: &AppKey) -> Result<RecordedTraces, PlatformError> {
        self.behind.recorded_traces(app)
    }

    fn icon(&self, app: &AppKey) -> Result<Option<AppIcon>, PlatformError> {
        self.behind.icon(app)
    }

    fn size(&self, app: &AppKey) -> Result<Option<AppSize>, PlatformError> {
        self.behind.size(app)
    }
}

/// What a finished cleanup of Notes left, without what differs from one sandbox to the next.
fn after_cleanup(w: &World, engine: &Engine, summary: &spidercleaner_engine::Summary) -> String {
    let places: Vec<bool> = PlaceId::ALL
        .into_iter()
        .filter(|place| is_mac_place(*place))
        .map(|place| w.exists(&w.leftover(place, NOTES)))
        .collect();
    let mut items: Vec<_> = engine
        .recovery_items()
        .unwrap()
        .into_iter()
        .map(|item| (item.original.to_string(), item.state.as_str().to_owned()))
        .collect();
    items.sort();
    let actions: Vec<String> = summary.actions.iter().map(|a| format!("{a:?}")).collect();
    format!(
        "{:?} done {} bytes {} attention {} actions {} places {places:?} items {items:?} \
         folders {} history {}",
        summary.outcome,
        summary.done,
        summary.bytes,
        summary.needs_attention.len(),
        actions.len(),
        w.item_folders().len(),
        engine.history(100).unwrap().len(),
    )
}

/// The data of the very application whose leftovers a running cleanup moves is measured: at
/// a halt in the middle, and again and again while the cleanup goes on. The measurement
/// answers every time, and the cleanup ends as it does when nobody looks.
///
/// The application must be listed to be measured, and a cleanup is only for one that is gone.
/// So it is measured through a second engine whose system lists it again, as after a new
/// installation.
#[test]
fn measuring_the_application_whose_leftovers_are_being_moved_changes_nothing() {
    // What the cleanup comes to when nobody measures.
    let plain = world(two_mac_apps());
    let plain_engine = plain.engine();
    let (_, expected) = clean(&plain_engine, &mac(NOTES));
    assert_eq!(expected.outcome, JobOutcome::Completed);
    assert_eq!(expected.done, 8);
    let expected = after_cleanup(&plain, &plain_engine, &expected);

    let w = world(two_mac_apps());
    let (reached_tx, reached_rx) = channel();
    let (go_tx, go_rx) = channel();
    let mut ports = w.ports();
    ports.observer = Arc::new(GateAfterMoves {
        at: 4,
        reached: Mutex::new(Some(reached_tx)),
        go: Mutex::new(go_rx),
    });
    let first = w.engine_with(ports);
    let record = first
        .inventory()
        .unwrap()
        .find(&mac(NOTES))
        .unwrap()
        .clone();
    let whole = first.measure_data(&mac(NOTES)).unwrap();
    assert_eq!(whole.places.len(), 8);
    let removal = removed(&first, &mac(NOTES));
    let scan = first.scan_leftovers(&removal).unwrap();
    let plan = plan_all(&first, &scan);
    assert_eq!(plan.body().actions.len(), 8);
    let not_listed = EngineError::Platform(PlatformError::NotFound);

    let stop = AtomicBool::new(false);
    let (summary, looks) = std::thread::scope(|scope| {
        let job = scope.spawn(|| first.apply(plan.body().id, plan.digest(), &no_cancel()));
        let _let_go = LetGo(go_tx.clone());
        reached_rx
            .recv_timeout(PATIENCE)
            .expect("the cleanup never moved its fourth leftover");

        // A second engine on the same folders, in front of a system that lists Notes again.
        let again: Arc<dyn PlatformAdapter> = Arc::new(InstalledAgain {
            behind: w.adapter(),
            again: record.clone(),
        });
        let config = EngineConfig::new(w.fixture.data_dir().clone());
        let looker = Engine::open(config, again, permit(), w.ports()).unwrap();
        assert!(looker.startup().read_only);

        // The cleanup stands in the middle: some leftovers are moved, some are still there.
        let data = looker.measure_data(&mac(NOTES)).unwrap();
        assert!(data.supported);
        let left: Vec<PlaceId> = PlaceId::ALL
            .into_iter()
            .filter(|place| is_mac_place(*place) && w.exists(&w.leftover(*place, NOTES)))
            .collect();
        assert!(!left.is_empty() && left.len() <= 4, "{left:?}");
        // What was moved is missing from the answer. What is still there is in it, with the
        // numbers it had before the cleanup began.
        let mut listed: Vec<PlaceId> = data.places.iter().map(|p| p.place).collect();
        listed.sort_by_key(|place| PlaceId::ALL.iter().position(|p| p == place));
        assert_eq!(listed, left);
        for place in &data.places {
            let before = whole.places.iter().find(|p| p.place == place.place);
            assert_eq!(Some(place), before);
        }
        // The engine that runs the cleanup says what it said before: Notes is not installed.
        assert_eq!(first.measure_data(&mac(NOTES)), Err(not_listed));

        // The cleanup goes on, and the measurements go on beside it.
        let (summary, looks, last) = std::thread::scope(|beside| {
            let watcher = beside.spawn(|| {
                let mut looks = 0u32;
                loop {
                    let last = stop.load(Ordering::SeqCst);
                    // On Windows a folder that another process' walk holds open cannot be
                    // renamed, so a look beside the cleanup can make a move fail there (seen
                    // in CI and on the test machine). Kept data is measured on macOS and for
                    // Flatpak only, and one copy of the app runs at a time, so this cannot
                    // happen to a person. On Windows the test looks once, after the cleanup.
                    if cfg!(windows) && !last {
                        std::thread::yield_now();
                        continue;
                    }
                    // Never an error: a folder that goes away under the walk is "not
                    // measured" or missing.
                    let data = looker.measure_data(&mac(NOTES)).unwrap();
                    assert!(data.supported);
                    assert!(data.places.len() <= 4, "{data:?}");
                    looks += 1;
                    if last {
                        return (looks, data);
                    }
                }
            });
            go_tx.send(()).unwrap();
            let summary = job.join();
            // Also when the job failed: the watcher must end before the test can.
            stop.store(true, Ordering::SeqCst);
            let (looks, last) = watcher.join().unwrap();
            (summary.unwrap().unwrap(), looks, last)
        });
        // After the cleanup nothing of Notes is left in any place.
        assert!(last.supported && last.complete, "{last:?}");
        assert!(last.places.is_empty(), "{last:?}");
        (summary, looks)
    });
    assert!(looks >= 1);
    // The cleanup ended as it does without a measurement.
    assert_eq!(summary.outcome, JobOutcome::Completed);
    assert_eq!(after_cleanup(&w, &first, &summary), expected);
    index_matches_journal(&first);
    w.outside_is_untouched();
    // And everything can be put back: the items are whole.
    assert_eq!(first.recovery_items().unwrap().len(), 8);
}

const ENV_DIR: &str = "SPIDERCLEANER_ENGINE_BUSY_DIR";
const ENV_SIGNALS: &str = "SPIDERCLEANER_ENGINE_BUSY_SIGNALS";

fn wait_for(file: &Path) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !file.exists() {
        assert!(Instant::now() < deadline, "{} never came", file.display());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Writes `started` at the first step of the job and goes on when `go` is there.
struct FileGate(PathBuf, Mutex<bool>);

impl Observer for FileGate {
    fn progress(&self, _progress: &Progress) {
        let mut done = self.1.lock().unwrap();
        if !*done {
            *done = true;
            fs::write(self.0.join("started"), b"").unwrap();
            wait_for(&self.0.join("go"));
        }
    }
}

fn open(dir: &Path, ports: EnginePorts) -> Engine {
    let adapter: Arc<dyn PlatformAdapter> =
        Arc::new(FixtureAdapter::open_dir(dir, Platform::Macos).unwrap());
    Engine::open(EngineConfig::new(rel("data")), adapter, permit(), ports).unwrap()
}

/// The child: uninstalls Notes and waits in the middle. Without the variables it does nothing.
#[test]
fn child_that_holds_the_lock() {
    let (Some(dir), Some(signals)) = (std::env::var_os(ENV_DIR), std::env::var_os(ENV_SIGNALS))
    else {
        return;
    };
    let ports = EnginePorts {
        observer: Arc::new(FileGate(PathBuf::from(signals), Mutex::new(false))),
        ..EnginePorts::system()
    };
    let engine = open(&PathBuf::from(dir), ports);
    let summary = uninstall(&engine, &mac(NOTES));
    assert_eq!(summary.outcome, JobOutcome::Completed);
}

#[test]
fn a_second_process_is_busy_while_a_job_runs() {
    let w = world(two_mac_apps());
    let signals = w.tmp.path().join("signals");
    fs::create_dir(&signals).unwrap();
    let child_test = format!(
        "{}::child_that_holds_the_lock",
        module_path!().split_once("::").unwrap().1
    );
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            child_test.as_str(),
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(ENV_DIR, w.dir())
        .env(ENV_SIGNALS, &signals)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for(&signals.join("started"));

    let engine = open(&w.dir(), EnginePorts::system());
    assert!(engine.startup().read_only);
    let plan = engine.plan_uninstall(&mac(PAINT)).unwrap();
    assert_eq!(
        engine
            .run_uninstall(plan.body().id, plan.digest(), &no_cancel())
            .map(|_| ()),
        Err(EngineError::Busy)
    );
    assert_eq!(engine.reconcile(), Err(EngineError::Busy));
    // The job of the other process is running, and stays so.
    let running = engine.history(10).unwrap();
    assert_eq!(running.len(), 1);
    assert_eq!(running[0].job.outcome, None);

    fs::write(signals.join("go"), b"").unwrap();
    assert!(child.wait().unwrap().success());

    let settled = engine.reconcile().unwrap();
    assert!(settled.interrupted_jobs.is_empty());
    assert!(engine.inventory().unwrap().find(&mac(NOTES)).is_none());
    let summary = engine
        .run_uninstall(plan.body().id, plan.digest(), &no_cancel())
        .unwrap();
    assert_eq!(summary.outcome, JobOutcome::Completed);
    assert_eq!(engine.history(10).unwrap().len(), 2);
    w.outside_is_untouched();
}
