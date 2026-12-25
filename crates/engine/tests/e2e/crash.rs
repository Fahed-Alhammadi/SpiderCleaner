//! A crash at every point, played by a failpoint: the engine stops where it is and cleans
//! nothing up. A new engine must then bring everything to a known state, lose nothing and do
//! nothing twice.

use crate::common::*;
use spidercleaner_core::{
    FileIdentity, JobOutcome, JobState, LeftoverScan, NotRemoved, Plan, PlanState, RelPath,
    VerifiedRemoval,
};
use spidercleaner_engine::{
    Engine, EngineError, EnginePoint, EnginePorts, EntryState, FailPoint, JobKind,
};

/// A sandbox in which Notes is uninstalled and its eight leftovers are planned for cleanup.
struct Planned {
    w: World,
    removal: VerifiedRemoval,
    scan: LeftoverScan,
    plan: Plan,
    /// Where each leftover was and which object it is.
    objects: Vec<(RelPath, FileIdentity)>,
}

fn planned() -> Planned {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let plan = plan_all(&engine, &scan);
    let objects = scan
        .candidates
        .iter()
        .map(|c| (c.path.clone(), c.fingerprint.as_ref().unwrap().identity))
        .collect();
    Planned {
        w,
        removal,
        scan,
        plan,
        objects,
    }
}

fn crashing(w: &World, change: impl FnOnce(&mut EnginePorts)) -> Engine {
    let mut ports = w.ports();
    change(&mut ports);
    w.engine_with(ports)
}

/// Every object is in exactly one place: where it was, or in the recovery folder as a
/// committed item. Returns how many are in the recovery folder.
fn each_object_is_in_one_place(p: &Planned, engine: &Engine) -> usize {
    let items = engine.recovery_items().unwrap();
    let root = p.w.fixture.root();
    let mut in_recovery = 0;
    for (path, identity) in &p.objects {
        let at_home = match root.stat(path) {
            Ok(stat) => {
                assert_eq!(stat.identity, *identity, "{path}: another object is there");
                true
            }
            Err(_) => false,
        };
        let item = items.iter().find(|item| &item.original == path);
        if let Some(item) = item {
            assert_eq!(item.state, EntryState::Committed, "{path}");
            assert_eq!(item.fingerprint.identity, *identity);
            let object =
                p.w.fixture
                    .data_dir()
                    .join("recovery")
                    .and_then(|d| d.join("items"))
                    .and_then(|d| d.join(&item.item.to_string()))
                    .and_then(|d| d.join("object"))
                    .unwrap();
            assert_eq!(root.stat(&object).unwrap().identity, *identity, "{path}");
            in_recovery += 1;
        }
        assert!(
            at_home != item.is_some(),
            "{path}: in both places or in none"
        );
    }
    // No item folder without an item.
    assert_eq!(p.w.item_folders().len(), in_recovery);
    assert_eq!(items.len(), in_recovery);
    in_recovery
}

fn nothing_is_open(engine: &Engine) {
    for entry in engine.history(100).unwrap() {
        assert_eq!(entry.job.state, JobState::Finished, "{:?}", entry.job);
        assert!(entry.job.outcome.is_some());
    }
    index_matches_journal(engine);
    // Looking again finds nothing to do.
    let again = engine.reconcile().unwrap();
    assert!(again.interrupted_jobs.is_empty() && again.interrupted_plans.is_empty());
    assert!(again.changed.is_empty() && again.adopted.is_empty() && again.orphans.is_empty());
    assert!(!again.index_rebuilt);
}

/// The interrupted plan is used up. A new scan and a new plan finish the work.
fn the_rest_can_be_cleaned(p: &Planned, engine: &Engine) {
    assert_eq!(
        engine
            .apply(p.plan.body().id, p.plan.digest(), &no_cancel())
            .map(|_| ()),
        Err(EngineError::PlanNotReady(PlanState::Finished))
    );
    let scan = engine.scan_leftovers(&p.removal).unwrap();
    if !scan.candidates.is_empty() {
        let summary = apply(engine, &plan_all(engine, &scan));
        assert_eq!(summary.outcome, JobOutcome::Completed);
    }
    assert_eq!(each_object_is_in_one_place(p, engine), 8);
    p.w.outside_is_untouched();
}

#[test]
fn a_crash_at_every_point_of_a_move_into_the_recovery_folder() {
    let points = [
        (FailPoint::AfterIntent, 0),
        (FailPoint::AfterManifest, 0),
        (FailPoint::AfterRename, 1),
        (FailPoint::AfterMovedRecord, 1),
        (FailPoint::AfterVerify, 1),
    ];
    for (point, moved) in points {
        let p = planned();
        let crash = CrashAt::new(point);
        let engine = crashing(&p.w, |ports| ports.recovery_failpoints = crash.clone());
        let result = engine.apply(p.plan.body().id, p.plan.digest(), &no_cancel());
        assert_eq!(result, Err(EngineError::InjectedCrash), "{point:?}");
        assert!(crash.fired());
        // Like a process that died, this engine does nothing more.
        assert_eq!(engine.reconcile(), Err(EngineError::Stopped));
        assert_eq!(
            engine.plan_uninstall(&mac(PAINT)).unwrap_err(),
            EngineError::Stopped
        );
        drop(engine);

        let engine = p.w.engine();
        let startup = engine.startup().clone();
        assert!(!startup.read_only);
        assert_eq!(startup.interrupted_jobs.len(), 1, "{point:?}");
        assert_eq!(startup.interrupted_plans, [p.plan.body().id], "{point:?}");
        assert_eq!(startup.changed.len(), 1, "{point:?}");
        assert!(startup.needs_attention.is_empty(), "{point:?}");
        assert_eq!(each_object_is_in_one_place(&p, &engine), moved, "{point:?}");
        let history = engine.history(2).unwrap();
        assert_eq!(history[0].job.kind, JobKind::Reconcile);
        assert_eq!(history[1].job.kind, JobKind::Cleanup);
        assert_eq!(history[1].job.outcome, Some(JobOutcome::Interrupted));
        nothing_is_open(&engine);
        the_rest_can_be_cleaned(&p, &engine);
        assert_eq!(p.scan.candidates.len(), 8);
    }
}

#[test]
fn a_crash_at_every_point_of_a_restore() {
    let points = [
        (FailPoint::AfterRestoreIntent, 8),
        (FailPoint::AfterRestoreRename, 7),
        (FailPoint::AfterRestoredRecord, 7),
    ];
    for (point, still_in_recovery) in points {
        let p = planned();
        let engine = p.w.engine();
        assert_eq!(apply(&engine, &p.plan).done, 8);
        let restore = engine.plan_restore(&item_ids(&engine)).unwrap();
        drop(engine);

        let crash = CrashAt::new(point);
        let engine = crashing(&p.w, |ports| ports.recovery_failpoints = crash.clone());
        let result = engine.apply(restore.body().id, restore.digest(), &no_cancel());
        assert_eq!(result, Err(EngineError::InjectedCrash), "{point:?}");
        drop(engine);

        let engine = p.w.engine();
        assert_eq!(engine.startup().interrupted_jobs.len(), 1, "{point:?}");
        // After the last record the journal was complete. Only the empty item folder was left.
        let unfinished = usize::from(point != FailPoint::AfterRestoredRecord);
        assert_eq!(engine.startup().changed.len(), unfinished, "{point:?}");
        assert_eq!(
            each_object_is_in_one_place(&p, &engine),
            still_in_recovery,
            "{point:?}"
        );
        nothing_is_open(&engine);
        // The rest comes back with a new plan.
        let rest = engine.plan_restore(&item_ids(&engine)).unwrap();
        assert_eq!(apply(&engine, &rest).outcome, JobOutcome::Completed);
        assert_eq!(each_object_is_in_one_place(&p, &engine), 0);
    }
}

#[test]
fn a_crash_at_every_point_of_a_purge() {
    for point in [
        FailPoint::AfterPurgeIntent,
        FailPoint::DuringPurge,
        FailPoint::AfterPurgeRemove,
    ] {
        let p = planned();
        let engine = p.w.engine();
        assert_eq!(apply(&engine, &p.plan).done, 8);
        let purge = engine.plan_purge(&item_ids(&engine)).unwrap();
        drop(engine);

        let crash = CrashAt::new(point);
        let engine = crashing(&p.w, |ports| ports.recovery_failpoints = crash.clone());
        let result = engine.apply(purge.body().id, purge.digest(), &no_cancel());
        assert_eq!(result, Err(EngineError::InjectedCrash), "{point:?}");
        drop(engine);

        let engine = p.w.engine();
        let startup = engine.startup().clone();
        assert_eq!(startup.interrupted_jobs.len(), 1, "{point:?}");
        assert_eq!(startup.changed.len(), 1, "{point:?}");
        // A purge is never finished by the engine on its own. An item that was announced but
        // is still there waits for a person.
        let items = engine.recovery_items().unwrap();
        let waiting = if point == FailPoint::AfterPurgeIntent {
            1
        } else {
            0
        };
        assert_eq!(startup.needs_attention.len(), waiting, "{point:?}");
        assert_eq!(items.len(), 7 + waiting, "{point:?}");
        assert_eq!(
            items
                .iter()
                .filter(|item| item.state == EntryState::Committed)
                .count(),
            7
        );
        // Nothing came back to where it was.
        for (path, _) in &p.objects {
            assert!(!p.w.exists(path), "{point:?}: {path}");
        }
        nothing_is_open(&engine);
        // An item that needs attention is not purged the usual way. The second kind of purge,
        // which names what is in the item folder now, takes it.
        if let Some(item) = startup.needs_attention.first() {
            assert_eq!(
                engine.plan_purge(&[*item]).unwrap_err(),
                EngineError::ItemNotReady(EntryState::NeedsAttention)
            );
            let plan = engine.plan_purge_changed(&[*item]).unwrap();
            assert_eq!(apply(&engine, &plan).outcome, JobOutcome::Completed);
        }
        let rest = engine.plan_purge(&item_ids(&engine)).unwrap();
        assert_eq!(apply(&engine, &rest).outcome, JobOutcome::Completed);
        assert!(engine.recovery_items().unwrap().is_empty());
        assert!(p.w.item_folders().is_empty());
        p.w.outside_is_untouched();
    }
}

#[test]
fn a_crash_between_the_engines_own_writes_of_a_cleanup() {
    // The point, how many jobs are found open, and how many objects are in the recovery folder.
    let points = [
        (EnginePoint::AfterPlanStarted, 0, 0),
        (EnginePoint::AfterJobRecorded, 1, 0),
        (EnginePoint::AfterAction, 1, 1),
        (EnginePoint::AfterActionRecorded, 1, 1),
        (EnginePoint::AfterJobFinished, 0, 8),
    ];
    for (point, open_jobs, moved) in points {
        let p = planned();
        let crash = CrashAt::new(point);
        let engine = crashing(&p.w, |ports| ports.failpoints = crash.clone());
        let result = engine.apply(p.plan.body().id, p.plan.digest(), &no_cancel());
        assert_eq!(result, Err(EngineError::InjectedCrash), "{point:?}");
        assert!(crash.fired());
        drop(engine);

        let engine = p.w.engine();
        let startup = engine.startup().clone();
        assert_eq!(startup.interrupted_jobs.len(), open_jobs, "{point:?}");
        if point == EnginePoint::AfterJobFinished {
            // The job and its plan were closed in one step. Nothing was interrupted, and the
            // history says what the plan's state says.
            assert!(startup.interrupted_plans.is_empty(), "{point:?}");
            let history = engine.history(1).unwrap();
            assert_eq!(history[0].job.kind, JobKind::Cleanup);
            assert_eq!(history[0].job.outcome, Some(JobOutcome::Completed));
        } else {
            assert_eq!(startup.interrupted_plans, [p.plan.body().id], "{point:?}");
        }
        // No move was in flight: the journal had nothing to put right.
        assert!(startup.changed.is_empty(), "{point:?}");
        // The journal was ahead of the database after the first action.
        assert_eq!(
            startup.index_rebuilt,
            point == EnginePoint::AfterAction || point == EnginePoint::AfterActionRecorded,
            "{point:?}"
        );
        assert_eq!(each_object_is_in_one_place(&p, &engine), moved, "{point:?}");
        nothing_is_open(&engine);
        the_rest_can_be_cleaned(&p, &engine);
    }
}

#[test]
fn a_crash_during_an_uninstall_leaves_no_proof_and_no_cleanup() {
    for point in [
        EnginePoint::AfterPlanStarted,
        EnginePoint::AfterJobRecorded,
        EnginePoint::AfterNativeUninstall,
        EnginePoint::AfterAction,
        EnginePoint::AfterActionRecorded,
        EnginePoint::AfterJobFinished,
    ] {
        let w = world(two_mac_apps());
        let notes = mac(NOTES);
        let crash = CrashAt::new(point);
        let engine = crashing(&w, |ports| ports.failpoints = crash.clone());
        let plan = engine.plan_uninstall(&notes).unwrap();
        let result = engine.run_uninstall(plan.body().id, plan.digest(), &no_cancel());
        assert_eq!(
            result.map(|_| ()),
            Err(EngineError::InjectedCrash),
            "{point:?}"
        );
        drop(engine);

        let engine = w.engine();
        if point == EnginePoint::AfterJobFinished {
            assert!(engine.startup().interrupted_plans.is_empty());
            assert!(engine.startup().interrupted_jobs.is_empty());
        } else {
            assert_eq!(engine.startup().interrupted_plans, [plan.body().id]);
        }
        let ran = !matches!(
            point,
            EnginePoint::AfterPlanStarted | EnginePoint::AfterJobRecorded
        );
        assert_eq!(engine.inventory().unwrap().find(&notes).is_none(), ran);
        // The proof lived in the process that died. There is no way to a scan from here, and
        // every leftover is where it was.
        for candidate_place in spidercleaner_core::PlaceId::ALL {
            if is_mac_place(candidate_place) {
                assert!(w.exists(&w.leftover(candidate_place, NOTES)));
            }
        }
        assert!(engine.recovery_items().unwrap().is_empty());
        assert_eq!(
            engine
                .run_uninstall(plan.body().id, plan.digest(), &no_cancel())
                .map(|_| ()),
            Err(EngineError::PlanNotReady(PlanState::Finished))
        );
        for entry in engine.history(10).unwrap() {
            assert_eq!(entry.job.state, JobState::Finished);
        }
        if ran {
            // The application is gone, so a new uninstall plan cannot be made for it.
            assert!(engine.plan_uninstall(&notes).is_err());
        } else {
            // Nothing ran: the user can simply start again.
            assert!(removed(&engine, &notes).key() == &notes);
        }
        let _ = NotRemoved::StillInstalled;
    }
}
