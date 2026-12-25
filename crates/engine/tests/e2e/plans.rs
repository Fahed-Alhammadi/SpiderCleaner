//! Plans: one use, bound to their digest, in time, and checked against the disk again.

use crate::common::*;
use spidercleaner_core::{
    JobOutcome, PLAN_TTL_MS, PlaceId, PlanError, PlanId, PlanState, SkipReason,
};
use spidercleaner_engine::{ActionOutcome, EngineError, Observer, Progress, Reason};
use std::fs;
use std::sync::Arc;

#[test]
fn a_plan_runs_once() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let notes = mac(NOTES);

    let uninstall_plan = engine.plan_uninstall(&notes).unwrap();
    let first = engine
        .run_uninstall(
            uninstall_plan.body().id,
            uninstall_plan.digest(),
            &no_cancel(),
        )
        .unwrap();
    let again = engine.run_uninstall(
        uninstall_plan.body().id,
        uninstall_plan.digest(),
        &no_cancel(),
    );
    assert_eq!(again, Err(EngineError::PlanNotReady(PlanState::Finished)));

    let scan = engine.scan_leftovers(&first.removal.unwrap()).unwrap();
    let cleanup = plan_all(&engine, &scan);
    assert_eq!(apply(&engine, &cleanup).outcome, JobOutcome::Completed);
    let again = engine.apply(cleanup.body().id, cleanup.digest(), &no_cancel());
    assert_eq!(again, Err(EngineError::PlanNotReady(PlanState::Finished)));
    // Nothing more happened: still one job per plan.
    assert_eq!(engine.history(10).unwrap().len(), 2);
    assert_eq!(engine.recovery_items().unwrap().len(), 8);
}

#[test]
fn a_plan_starts_only_with_its_own_digest() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let notes_plan = engine.plan_uninstall(&mac(NOTES)).unwrap();
    let paint_plan = engine.plan_uninstall(&mac(PAINT)).unwrap();
    assert_ne!(notes_plan.digest(), paint_plan.digest());

    let wrong = engine.run_uninstall(notes_plan.body().id, paint_plan.digest(), &no_cancel());
    assert_eq!(wrong, Err(EngineError::Plan(PlanError::DigestMismatch)));
    assert!(engine.inventory().unwrap().find(&mac(NOTES)).is_some());
    assert!(engine.history(10).unwrap().is_empty());

    // The refused start did not use the plan up.
    let right = engine
        .run_uninstall(notes_plan.body().id, notes_plan.digest(), &no_cancel())
        .unwrap();
    assert_eq!(right.outcome, JobOutcome::Completed);

    let scan = engine.scan_leftovers(&right.removal.unwrap()).unwrap();
    let cleanup = plan_all(&engine, &scan);
    let wrong = engine.apply(cleanup.body().id, paint_plan.digest(), &no_cancel());
    assert_eq!(wrong, Err(EngineError::Plan(PlanError::DigestMismatch)));
    assert!(engine.recovery_items().unwrap().is_empty());
    assert_eq!(apply(&engine, &cleanup).done, 8);
}

#[test]
fn a_plan_of_the_wrong_kind_or_an_unknown_one_starts_nothing() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let cleanup = plan_all(&engine, &scan);
    let uninstall_plan = engine.plan_uninstall(&mac(PAINT)).unwrap();
    let wrong_kind = Err(EngineError::Plan(PlanError::WrongActionForKind));

    assert_eq!(
        engine
            .apply(
                uninstall_plan.body().id,
                uninstall_plan.digest(),
                &no_cancel()
            )
            .map(|_| ()),
        wrong_kind
    );
    assert_eq!(
        engine
            .run_uninstall(cleanup.body().id, cleanup.digest(), &no_cancel())
            .map(|_| ()),
        wrong_kind
    );
    assert_eq!(
        engine
            .apply(PlanId::from_u128(u128::MAX), cleanup.digest(), &no_cancel())
            .map(|_| ()),
        Err(EngineError::UnknownPlan)
    );
    assert!(engine.inventory().unwrap().find(&mac(PAINT)).is_some());
    // Both plans are still ready.
    assert_eq!(apply(&engine, &cleanup).done, 8);
    assert_eq!(
        engine
            .run_uninstall(
                uninstall_plan.body().id,
                uninstall_plan.digest(),
                &no_cancel()
            )
            .unwrap()
            .outcome,
        JobOutcome::Completed
    );
}

#[test]
fn a_plan_expires_when_it_is_not_started_in_time() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();

    // One millisecond before the limit it starts.
    let in_time = engine
        .plan_cleanup(scan.id, &[scan.candidates[0].id])
        .unwrap();
    let late = engine
        .plan_cleanup(scan.id, &[scan.candidates[1].id])
        .unwrap();
    let paint_plan = engine.plan_uninstall(&mac(PAINT)).unwrap();
    w.clock.advance(PLAN_TTL_MS - 1);
    assert_eq!(apply(&engine, &in_time).outcome, JobOutcome::Completed);

    // At the limit it does not.
    w.clock.advance(1);
    assert_eq!(
        engine.apply(late.body().id, late.digest(), &no_cancel()),
        Err(EngineError::Plan(PlanError::Expired))
    );
    assert!(w.exists(&scan.candidates[1].path));
    assert_eq!(
        engine.apply(late.body().id, late.digest(), &no_cancel()),
        Err(EngineError::Plan(PlanError::Expired))
    );
    assert_eq!(
        engine
            .run_uninstall(paint_plan.body().id, paint_plan.digest(), &no_cancel())
            .map(|_| ()),
        Err(EngineError::Plan(PlanError::Expired))
    );
    assert!(engine.inventory().unwrap().find(&mac(PAINT)).is_some());

    // A clock that went back starts nothing either, and uses nothing up.
    let fresh = engine
        .plan_cleanup(scan.id, &[scan.candidates[2].id])
        .unwrap();
    let back = Arc::new(crate::common::TestClockAt(START_MS - 5));
    let mut ports = w.ports();
    ports.clock = back;
    drop(engine);
    let early = w.engine_with(ports);
    assert_eq!(
        early.apply(fresh.body().id, fresh.digest(), &no_cancel()),
        Err(EngineError::Plan(PlanError::ClockWentBack))
    );
    drop(early);
    let engine = w.engine();
    assert_eq!(apply(&engine, &fresh).outcome, JobOutcome::Completed);
}

#[test]
fn the_start_up_sweep_expires_old_plans() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let plan = engine.plan_uninstall(&mac(NOTES)).unwrap();
    drop(engine);
    w.clock.advance(PLAN_TTL_MS);
    let engine = w.engine();
    assert_eq!(engine.startup().expired_plans, 1);
    assert_eq!(
        engine
            .run_uninstall(plan.body().id, plan.digest(), &no_cancel())
            .map(|_| ()),
        Err(EngineError::Plan(PlanError::Expired))
    );
}

/// Lets a long time pass while the job runs.
struct SlowWorld(Arc<TestClock>);

impl Observer for SlowWorld {
    fn progress(&self, _progress: &Progress) {
        self.0.advance(PLAN_TTL_MS);
    }
}

#[test]
fn a_plan_that_is_executing_does_not_expire() {
    let w = world(two_mac_apps());
    let mut ports = w.ports();
    ports.observer = Arc::new(SlowWorld(w.clock.clone()));
    let engine = w.engine_with(ports);
    let (_, summary) = clean(&engine, &mac(NOTES));
    assert_eq!(summary.outcome, JobOutcome::Completed);
    assert_eq!(summary.done, 8);
}

#[test]
fn a_discarded_plan_cannot_start() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let plan = engine.plan_uninstall(&mac(NOTES)).unwrap();
    engine.discard_plan(plan.body().id).unwrap();
    assert_eq!(
        engine
            .run_uninstall(plan.body().id, plan.digest(), &no_cancel())
            .map(|_| ()),
        Err(EngineError::PlanNotReady(PlanState::Discarded))
    );
    assert_eq!(
        engine.discard_plan(plan.body().id),
        Err(EngineError::PlanNotReady(PlanState::Discarded))
    );
    assert_eq!(
        engine.discard_plan(PlanId::from_u128(u128::MAX)),
        Err(EngineError::UnknownPlan)
    );
    assert!(engine.inventory().unwrap().find(&mac(NOTES)).is_some());
}

#[test]
fn an_object_that_changed_after_the_plan_is_skipped() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let plan = plan_all(&engine, &scan);

    // Between the review and the start: one folder gets a new file, one is replaced by
    // another folder of the same name, one file is rewritten, one folder goes away.
    let grown = w.leftover(PlaceId::MacCaches, NOTES);
    fs::write(w.path(&grown).join("new-since-review"), b"new").unwrap();
    let replaced = w.leftover(PlaceId::MacLogs, NOTES);
    fs::rename(w.path(&replaced), w.dir().join("home/moved-away")).unwrap();
    fs::create_dir(w.path(&replaced)).unwrap();
    fs::write(w.path(&replaced).join("other"), b"other").unwrap();
    let rewritten = w.leftover(PlaceId::MacPreferences, NOTES);
    fs::write(w.path(&rewritten), b"written again, with another length").unwrap();
    let gone = w.leftover(PlaceId::MacWebKit, NOTES);
    fs::remove_dir_all(w.path(&gone)).unwrap();

    let summary = apply(&engine, &plan);
    assert_eq!(summary.outcome, JobOutcome::Partial);
    assert_eq!(summary.done, 4);
    for action in &summary.actions {
        let path = action.path.clone().unwrap();
        let expected = if path == grown || path == replaced || path == rewritten {
            (
                ActionOutcome::Skipped,
                Some(Reason::Skip(SkipReason::Stale)),
            )
        } else if path == gone {
            (
                ActionOutcome::Skipped,
                Some(Reason::Skip(SkipReason::Missing)),
            )
        } else {
            (ActionOutcome::Done, None)
        };
        assert_eq!((action.result, action.reason), expected, "{path}");
    }
    // What changed is where it was, as it was left.
    assert_eq!(
        fs::read(w.path(&grown).join("new-since-review")).unwrap(),
        b"new"
    );
    assert_eq!(fs::read(w.path(&replaced).join("other")).unwrap(), b"other");
    assert_eq!(
        fs::read(w.path(&rewritten)).unwrap(),
        b"written again, with another length"
    );
    assert_eq!(engine.recovery_items().unwrap().len(), 4);
    assert_eq!(w.item_folders().len(), 4);
    let history = engine.history(1).unwrap();
    assert_eq!(history[0].job.outcome, Some(JobOutcome::Partial));
    let reasons: Vec<_> = history[0]
        .actions
        .iter()
        .filter_map(|(_, row)| row.reason.clone())
        .collect();
    assert_eq!(reasons.iter().filter(|r| *r == "stale").count(), 3);
    assert_eq!(reasons.iter().filter(|r| *r == "missing").count(), 1);

    // A new scan sees them as they are now, and a new plan takes them.
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(scan.candidates.len(), 3);
    assert_eq!(apply(&engine, &plan_all(&engine, &scan)).done, 3);
}

#[test]
fn a_scan_of_another_sandbox_gets_no_plan() {
    let a = world(two_mac_apps());
    let b = world(two_mac_apps());
    let engine_a = a.engine();
    let engine_b = b.engine();
    let removal = removed(&engine_a, &mac(NOTES));
    let scan = engine_a.scan_leftovers(&removal).unwrap();
    let ids: Vec<_> = scan.candidates.iter().map(|c| c.id).collect();
    // The other engine never made this scan. What the caller holds does not count.
    assert_eq!(
        engine_b.plan_cleanup(scan.id, &ids),
        Err(EngineError::UnknownScan)
    );
    let plan = plan_all(&engine_a, &scan);
    assert_eq!(
        engine_b.apply(plan.body().id, plan.digest(), &no_cancel()),
        Err(EngineError::UnknownPlan)
    );
}

#[test]
fn a_stored_plan_can_be_read_without_using_it_up() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    assert_eq!(engine.plan(PlanId::from_u128(7)).unwrap(), None);

    let plan = engine.plan_uninstall(&mac(NOTES)).unwrap();
    let id = plan.body().id;
    // Read twice: reading changes nothing.
    for _ in 0..2 {
        let (stored, state) = engine.plan(id).unwrap().unwrap();
        assert_eq!(stored, plan);
        assert_eq!(state, PlanState::Ready);
    }
    assert!(engine.history(10).unwrap().is_empty());

    let done = engine
        .run_uninstall(id, plan.digest(), &no_cancel())
        .unwrap();
    assert_eq!(done.outcome, JobOutcome::Completed);
    let (stored, state) = engine.plan(id).unwrap().unwrap();
    assert_eq!(stored.body().app, Some(mac(NOTES)));
    assert_eq!(state, PlanState::Finished);
}
