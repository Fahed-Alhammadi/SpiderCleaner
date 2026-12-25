//! One job at a time for all engines on one data folder.

use crate::common::*;
use spidercleaner_core::{JobOutcome, Platform};
use spidercleaner_engine::{Engine, EngineConfig, EngineError, EnginePorts, Observer, Progress};
use spidercleaner_platform::{FixtureAdapter, PlatformAdapter};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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
