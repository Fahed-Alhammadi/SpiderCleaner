//! The same with a process that really dies: the test binary starts itself, the child stops
//! without any cleanup at a named point of a cleanup job, and the parent opens the data folder
//! again.

use crate::common::*;
use spidercleaner_core::{JobOutcome, PlanDigest, PlanId, Platform};
use spidercleaner_engine::{
    Engine, EngineConfig, EngineFailpoints, EnginePoint, EnginePorts, EntryState, FailPoint,
    Failpoints, InjectedCrash,
};
use spidercleaner_platform::{FixtureAdapter, PlatformAdapter};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

const ENV_DIR: &str = "SPIDERCLEANER_ENGINE_KILL_DIR";
const ENV_PLAN: &str = "SPIDERCLEANER_ENGINE_KILL_PLAN";
const ENV_DIGEST: &str = "SPIDERCLEANER_ENGINE_KILL_DIGEST";
const ENV_POINT: &str = "SPIDERCLEANER_ENGINE_KILL_POINT";
/// What the child ends with on macOS and on Windows, where an abort would write a crash report.
const KILLED_EXIT_CODE: i32 = 86;

fn die() -> ! {
    if cfg!(any(target_os = "macos", windows)) {
        std::process::exit(KILLED_EXIT_CODE)
    } else {
        std::process::abort()
    }
}

struct DieAt(String);

impl Failpoints for DieAt {
    fn hit(&self, point: FailPoint) -> Result<(), InjectedCrash> {
        if point.as_str() == self.0 {
            die();
        }
        Ok(())
    }
}

impl EngineFailpoints for DieAt {
    fn hit(&self, point: EnginePoint) -> Result<(), InjectedCrash> {
        if format!("{point:?}") == self.0 {
            die();
        }
        Ok(())
    }
}

/// The engine as the app will open it: the system's clock and random IDs.
fn system_engine(dir: &std::path::Path, ports: EnginePorts) -> Engine {
    let adapter: Arc<dyn PlatformAdapter> =
        Arc::new(FixtureAdapter::open_dir(dir, Platform::Macos).unwrap());
    Engine::open(EngineConfig::new(rel("data")), adapter, permit(), ports).unwrap()
}

/// The child. Without the variables (a normal test run) it does nothing.
#[test]
fn child_that_dies_in_a_cleanup() {
    let (Some(dir), Ok(plan), Ok(digest), Ok(point)) = (
        std::env::var_os(ENV_DIR),
        std::env::var(ENV_PLAN),
        std::env::var(ENV_DIGEST),
        std::env::var(ENV_POINT),
    ) else {
        return;
    };
    let fail = Arc::new(DieAt(point.clone()));
    let ports = EnginePorts {
        recovery_failpoints: fail.clone(),
        failpoints: fail,
        ..EnginePorts::system()
    };
    let engine = system_engine(&PathBuf::from(dir), ports);
    let plan: PlanId = plan.parse().unwrap();
    let digest: PlanDigest = digest.parse().unwrap();
    let outcome = engine.apply(plan, &digest, &no_cancel());
    // Only reached when the point was not passed.
    eprintln!("the child was not killed at {point}: {outcome:?}");
    std::process::exit(3);
}

#[test]
fn a_process_that_dies_in_a_cleanup_is_reconciled() {
    let child_test = format!(
        "{}::child_that_dies_in_a_cleanup",
        module_path!().split_once("::").unwrap().1
    );
    let points = [
        (FailPoint::AfterIntent.as_str().to_owned(), 0),
        (FailPoint::AfterRename.as_str().to_owned(), 1),
        (FailPoint::AfterVerify.as_str().to_owned(), 1),
        (format!("{:?}", EnginePoint::AfterAction), 1),
        (format!("{:?}", EnginePoint::AfterJobFinished), 8),
    ];
    for (point, moved) in points {
        let w = world(two_mac_apps());
        let engine = system_engine(&w.dir(), EnginePorts::system());
        let removal = removed(&engine, &mac(NOTES));
        let scan = engine.scan_leftovers(&removal).unwrap();
        let plan = plan_all(&engine, &scan);
        // The child needs the lock.
        drop(engine);

        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                child_test.as_str(),
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(ENV_DIR, w.dir())
            .env(ENV_PLAN, plan.body().id.to_string())
            .env(ENV_DIGEST, plan.digest().as_str())
            .env(ENV_POINT, &point)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        #[cfg(any(target_os = "macos", windows))]
        assert_eq!(status.code(), Some(KILLED_EXIT_CODE), "{point}");
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            use std::os::unix::process::ExitStatusExt;
            // Killed by SIGABRT, not ended by itself.
            assert_eq!(status.code(), None, "{point}: the child ended by itself");
            assert_eq!(status.signal(), Some(6), "{point}");
        }

        // The lock died with the child.
        let engine = system_engine(&w.dir(), EnginePorts::system());
        let startup = engine.startup().clone();
        assert!(!startup.read_only, "{point}");
        if moved == 8 {
            // Every action was done and the job is closed: its plan is closed with it.
            assert!(startup.interrupted_plans.is_empty(), "{point}");
        } else {
            assert_eq!(startup.interrupted_plans, [plan.body().id], "{point}");
        }
        assert!(startup.needs_attention.is_empty(), "{point}");
        let items = engine.recovery_items().unwrap();
        assert_eq!(items.len(), moved, "{point}");
        assert!(items.iter().all(|i| i.state == EntryState::Committed));
        for candidate in &scan.candidates {
            let in_recovery = items.iter().any(|i| i.original == candidate.path);
            assert!(w.exists(&candidate.path) != in_recovery, "{point}");
        }
        index_matches_journal(&engine);

        // A new scan and a new plan finish the work.
        let scan = engine.scan_leftovers(&removal).unwrap();
        assert_eq!(scan.candidates.len(), 8 - moved, "{point}");
        if moved < 8 {
            let summary = apply(&engine, &plan_all(&engine, &scan));
            assert_eq!(summary.outcome, JobOutcome::Completed, "{point}");
        }
        assert_eq!(engine.recovery_items().unwrap().len(), 8);
        w.outside_is_untouched();
    }
}
