//! Fault injection: stop at every failpoint, open again, reconcile, and look at the disk. Then
//! every row of the reconciliation table.

use super::*;
use crate::ReconcileReport;
use spidercleaner_core::SkipReason;

/// Where the object must be after the crash was reconciled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum After {
    Origin,
    Recovery,
    Gone,
}

/// The state and the place the reconciliation table names for a crash at `point`.
pub(super) fn expected(point: FailPoint) -> (EntryState, After) {
    match point {
        FailPoint::AfterIntent | FailPoint::AfterManifest => (EntryState::Skipped, After::Origin),
        FailPoint::AfterRename | FailPoint::AfterMovedRecord | FailPoint::AfterVerify => {
            (EntryState::Committed, After::Recovery)
        }
        FailPoint::AfterRollbackRename => (EntryState::RolledBack, After::Origin),
        FailPoint::AfterRestoreIntent => (EntryState::Committed, After::Recovery),
        FailPoint::AfterRestoreRename | FailPoint::AfterRestoredRecord => {
            (EntryState::Restored, After::Origin)
        }
        FailPoint::AfterPurgeIntent => (EntryState::NeedsAttention, After::Recovery),
        FailPoint::DuringPurge | FailPoint::AfterPurgeRemove => (EntryState::Purged, After::Gone),
    }
}

/// The failpoints for a crash at `point`. A rollback only happens when the object changes
/// between the review and the move, so that case gets a change on the way.
pub(super) fn script_for(point: FailPoint, object: &Path, abort: bool) -> Script {
    let mut script = Script::crash_at(point);
    script.abort = abort;
    if point == FailPoint::AfterRollbackRename {
        let object = object.to_path_buf();
        script = script.on(FailPoint::AfterManifest, move || change(&object));
    }
    script
}

/// Changes an object as a running application would: a new file in a folder, more bytes in a
/// file.
pub(super) fn change(object: &Path) {
    if object.is_dir() {
        fs::write(object.join("late.txt"), b"late").unwrap();
    } else {
        fs::write(object, b"changed and longer than before").unwrap();
    }
}

/// Runs the operation that passes `point`. Item 1, the object at `path`.
pub(super) fn run_to(
    rec: &mut Recovery,
    permit: &MutationPermit,
    point: FailPoint,
    req: &QuarantineRequest,
) -> Result<ItemOutcome, RecoveryError> {
    match point {
        FailPoint::AfterIntent
        | FailPoint::AfterManifest
        | FailPoint::AfterRename
        | FailPoint::AfterMovedRecord
        | FailPoint::AfterVerify
        | FailPoint::AfterRollbackRename => rec.quarantine(permit, req),
        FailPoint::AfterRestoreIntent
        | FailPoint::AfterRestoreRename
        | FailPoint::AfterRestoredRecord => {
            rec.quarantine(permit, req)?;
            rec.restore(permit, req.item, job(8))
        }
        FailPoint::AfterPurgeIntent | FailPoint::DuringPurge | FailPoint::AfterPurgeRemove => {
            rec.quarantine(permit, req)?;
            rec.purge(permit, req.item, job(8), &PurgeContent::AsRecorded)
        }
    }
}

/// Opens again after a crash at `point`, reconciles, and checks everything the design asks:
/// the object is in exactly one place with its identity and content unchanged, the entry is in
/// the state the table names, and a second reconciliation changes nothing.
pub(super) fn check_after_crash(sb: &Sb, point: FailPoint, path: &str, before: &Fingerprint) {
    let (state, place) = expected(point);
    let mut rec = sb.open();
    let was = rec.state(item(1)).unwrap();
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(rec.state(item(1)), Some(state), "{point:?}");
    if was == state {
        assert!(report.changed.is_empty(), "{point:?}");
    } else {
        assert_eq!(report.changed, [(item(1), was, state)], "{point:?}");
    }
    assert!(report.orphans.is_empty(), "{point:?}: {:?}", report.orphans);
    let attention: &[ItemId] = if state == EntryState::NeedsAttention {
        &[item(1)]
    } else {
        &[]
    };
    assert_eq!(report.needs_attention, attention, "{point:?}");

    // Exactly one place, never two, never none unless it was purged.
    let object = sb.object(1);
    let (at_origin, in_recovery) = (sb.present(path), sb.present(&object));
    match place {
        After::Origin => {
            assert!(at_origin && !in_recovery, "{point:?}");
            assert_eq!(sb.id(path), before.identity, "{point:?}");
            if point == FailPoint::AfterRollbackRename {
                // It went back because it had changed. The change is still in it.
                assert!(before.matches(&sb.fp(path)).is_err());
            } else {
                assert_eq!(&sb.fp(path), before, "{point:?}");
            }
            assert!(
                !sb.present(&sb.item_dir(1)),
                "{point:?}: the item folder stayed"
            );
        }
        After::Recovery => {
            assert!(!at_origin && in_recovery, "{point:?}");
            assert_eq!(&sb.fp(&object), before, "{point:?}");
            assert!(sb.present(&format!("{}/manifest.json", sb.item_dir(1))));
        }
        After::Gone => {
            assert!(!at_origin && !in_recovery, "{point:?}");
            assert!(
                !sb.present(&sb.item_dir(1)),
                "{point:?}: the item folder stayed"
            );
        }
    }
    assert_eq!(
        rec.items().unwrap().len(),
        usize::from(place == After::Recovery)
    );
    sb.outside_is_untouched();

    // Again, with the same value and with a new one: nothing changes, nothing is written.
    let lines = sb.journal_lines();
    let again = rec.reconcile(&sb.permit).unwrap();
    assert!(again.changed.is_empty(), "{point:?}: {:?}", again.changed);
    assert_eq!(again.needs_attention, attention);
    drop(rec);
    let mut rec = sb.open();
    let third = rec.reconcile(&sb.permit).unwrap();
    assert!(third.changed.is_empty(), "{point:?}");
    assert_eq!(rec.state(item(1)), Some(state));
    assert_eq!(sb.journal_lines(), lines, "{point:?}");
    assert_eq!(
        crate::read_items(&sb.root, &rel(REC)).unwrap(),
        rec.items().unwrap()
    );
}

fn crash_at_every_point(path: &str, make: fn(&Sb, &str)) {
    for point in FailPoint::ALL {
        let sb = sandbox();
        make(&sb, path);
        let before = sb.fp(path);
        let req = sb.request(1, path);
        let script = Arc::new(script_for(point, &sb.path(path), false));
        let mut rec = sb.open_with(&script);
        assert_eq!(
            run_to(&mut rec, &sb.permit, point, &req),
            Err(RecoveryError::InjectedCrash),
            "{point:?} was not reached"
        );
        assert_eq!(script.seen().last(), Some(&point));
        // After a crash the value does nothing more.
        assert_eq!(rec.reconcile(&sb.permit), Err(RecoveryError::InjectedCrash));
        drop(rec);
        check_after_crash(&sb, point, path, &before);
    }
}

#[test]
fn a_crash_at_every_point_with_a_folder() {
    crash_at_every_point(DIR_OBJ, |sb, path| sb.tree(path));
}

#[test]
fn a_crash_at_every_point_with_a_file() {
    crash_at_every_point(FILE_OBJ, |sb, path| sb.file(path, b"<plist/>"));
}

/// Crashes item 1 (the folder) at `point` and hands back the sandbox for a test to change.
fn crashed(point: FailPoint) -> (Sb, Fingerprint) {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let before = sb.fp(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    let script = Arc::new(script_for(point, &sb.path(DIR_OBJ), false));
    let mut rec = sb.open_with(&script);
    assert_eq!(
        run_to(&mut rec, &sb.permit, point, &req),
        Err(RecoveryError::InjectedCrash)
    );
    (sb, before)
}

/// Reconciles, checks the one change, and checks that a second run does nothing.
fn reconciled(sb: &Sb, from: EntryState, to: EntryState) -> (Recovery, ReconcileReport) {
    let mut rec = sb.open();
    assert_eq!(rec.state(item(1)), Some(from));
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(report.changed, [(item(1), from, to)]);
    let lines = sb.journal_lines();
    let again = rec.reconcile(&sb.permit).unwrap();
    assert!(again.changed.is_empty());
    assert_eq!(again.needs_attention, report.needs_attention);
    assert_eq!(sb.journal_lines(), lines);
    sb.outside_is_untouched();
    (rec, report)
}

#[test]
fn row_intended_and_the_object_is_gone() {
    // Deleted by someone else after the crash.
    let (sb, _) = crashed(FailPoint::AfterManifest);
    fs::remove_dir_all(sb.path(DIR_OBJ)).unwrap();
    let (rec, _) = reconciled(&sb, EntryState::Intended, EntryState::Skipped);
    assert_eq!(rec.reason(item(1)), Some(SkipReason::Missing));
    assert!(sb.items_names().is_empty());

    // Something else has its name now. It is not ours and is not touched.
    let (sb, before) = crashed(FailPoint::AfterIntent);
    fs::rename(sb.path(DIR_OBJ), sb.path("home/moved-by-user")).unwrap();
    sb.file(DIR_OBJ, b"another object");
    let (rec, _) = reconciled(&sb, EntryState::Intended, EntryState::Skipped);
    assert_eq!(rec.reason(item(1)), Some(SkipReason::Missing));
    assert_eq!(fs::read(sb.path(DIR_OBJ)).unwrap(), b"another object");
    assert_eq!(sb.fp("home/moved-by-user"), before);
}

#[test]
fn row_intended_and_the_object_is_still_there() {
    let (sb, before) = crashed(FailPoint::AfterIntent);
    let (rec, _) = reconciled(&sb, EntryState::Intended, EntryState::Skipped);
    assert_eq!(rec.reason(item(1)), Some(SkipReason::Interrupted));
    assert_eq!(sb.fp(DIR_OBJ), before);
    assert_eq!(sb.journal_states(), ["intended", "skipped"]);
}

#[test]
fn row_moved_object_found_changed_goes_back() {
    for point in [FailPoint::AfterRename, FailPoint::AfterMovedRecord] {
        let (sb, before) = crashed(point);
        // It changed in the recovery folder before anyone compared it.
        fs::write(sb.path(&sb.object(1)).join("late.txt"), b"late").unwrap();
        let from = if point == FailPoint::AfterRename {
            EntryState::Intended
        } else {
            EntryState::Moved
        };
        let (rec, _) = reconciled(&sb, from, EntryState::RolledBack);
        assert_eq!(rec.reason(item(1)), Some(SkipReason::ChangedDuringMove));
        assert_eq!(sb.id(DIR_OBJ), before.identity);
        assert_eq!(
            fs::read(sb.path(DIR_OBJ).join("late.txt")).unwrap(),
            b"late"
        );
        assert!(sb.items_names().is_empty());
        assert_eq!(sb.journal_states(), ["intended", "moved", "rolled-back"]);
    }
}

#[test]
fn row_moved_object_found_changed_and_cannot_go_back() {
    let (sb, before) = crashed(FailPoint::AfterMovedRecord);
    fs::write(sb.path(&sb.object(1)).join("late.txt"), b"late").unwrap();
    fs::create_dir(sb.path(DIR_OBJ)).unwrap();
    fs::write(sb.path(DIR_OBJ).join("new.txt"), b"the app is back").unwrap();
    let (mut rec, report) = reconciled(&sb, EntryState::Moved, EntryState::NeedsAttention);
    assert_eq!(report.needs_attention, [item(1)]);
    assert_eq!(sb.id(&sb.object(1)), before.identity);
    assert_eq!(
        fs::read(sb.path(DIR_OBJ).join("new.txt")).unwrap(),
        b"the app is back"
    );
    assert_eq!(
        rec.recheck(&sb.permit, item(1)),
        Ok(EntryState::NeedsAttention)
    );
    // Once the extra file is taken out again, a new look finds it whole.
    fs::remove_file(sb.path(&sb.object(1)).join("late.txt")).unwrap();
    assert_eq!(rec.recheck(&sb.permit, item(1)), Ok(EntryState::Committed));
    assert_eq!(sb.fp(&sb.object(1)), before);
    assert_eq!(
        rec.recheck(&sb.permit, item(1)),
        Err(RecoveryError::WrongState {
            state: EntryState::Committed
        })
    );
}

#[test]
fn row_moved_and_a_rollback_that_was_not_recorded() {
    let (sb, before) = crashed(FailPoint::AfterRollbackRename);
    let (rec, _) = reconciled(&sb, EntryState::Moved, EntryState::RolledBack);
    assert_eq!(rec.reason(item(1)), Some(SkipReason::Interrupted));
    assert_eq!(sb.id(DIR_OBJ), before.identity);
    assert!(sb.items_names().is_empty());
}

#[test]
fn row_moved_and_the_object_is_in_neither_place() {
    let (sb, _) = crashed(FailPoint::AfterMovedRecord);
    // Something else at the old place does not count as ours. (It is made first, so that it
    // cannot get the inode number of what is deleted.)
    sb.file(DIR_OBJ, b"another object");
    fs::remove_dir_all(sb.path(&sb.object(1))).unwrap();
    let (mut rec, report) = reconciled(&sb, EntryState::Moved, EntryState::NeedsAttention);
    assert_eq!(report.needs_attention, [item(1)]);
    // Nothing was touched: the manifest is still there, and so is the other object.
    assert!(sb.present(&format!("{}/manifest.json", sb.item_dir(1))));
    assert_eq!(fs::read(sb.path(DIR_OBJ)).unwrap(), b"another object");
    // All that is left to do is to close the entry: a purge that says that nothing is there.
    assert_eq!(
        purge(&mut rec, &sb, 1, 2),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert_eq!(found_now(&sb, 1), PurgeContent::Changed { found: None });
    assert_eq!(
        done(purge_changed(&mut rec, &sb, 1, 2)).state,
        EntryState::Purged
    );
    assert!(sb.items_names().is_empty());
    assert_eq!(fs::read(sb.path(DIR_OBJ)).unwrap(), b"another object");
}

#[test]
fn row_something_foreign_in_the_item_folder() {
    // In every unfinished state.
    for (point, from) in [
        (FailPoint::AfterManifest, EntryState::Intended),
        (FailPoint::AfterMovedRecord, EntryState::Moved),
        (FailPoint::AfterRestoreIntent, EntryState::RestoreIntended),
        (FailPoint::AfterPurgeIntent, EntryState::PurgeIntended),
    ] {
        let (sb, before) = crashed(point);
        let object = sb.path(&sb.object(1));
        if present(&object) {
            fs::rename(&object, sb.path("home/taken-out")).unwrap();
        }
        fs::write(&object, b"foreign").unwrap();
        let (_, report) = reconciled(&sb, from, EntryState::NeedsAttention);
        assert_eq!(report.needs_attention, [item(1)], "{point:?}");
        assert_eq!(fs::read(&object).unwrap(), b"foreign", "{point:?}");
        // Wherever our object is, it was left alone.
        let ours = if from == EntryState::Intended {
            DIR_OBJ
        } else {
            "home/taken-out"
        };
        assert_eq!(sb.fp(ours), before, "{point:?}");
    }
}

#[test]
fn row_the_item_folder_is_a_link_to_outside() {
    let (sb, before) = crashed(FailPoint::AfterIntent);
    symlink(sb.outside(), sb.path(&sb.item_dir(1))).unwrap();
    fs::write(sb.outside().join("object"), b"bait").unwrap();
    let (rec, report) = reconciled_keeping_outside(&sb);
    assert_eq!(report.needs_attention, [item(1)]);
    assert_eq!(rec.state(item(1)), Some(EntryState::NeedsAttention));
    assert_eq!(fs::read(sb.outside().join("object")).unwrap(), b"bait");
    assert_eq!(
        fs::read_link(sb.path(&sb.item_dir(1))).unwrap(),
        sb.outside()
    );
    assert_eq!(sb.fp(DIR_OBJ), before);
}

/// As `reconciled`, for a test that put a second file into the outside folder itself.
fn reconciled_keeping_outside(sb: &Sb) -> (Recovery, ReconcileReport) {
    let mut rec = sb.open();
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(
        report.changed,
        [(item(1), EntryState::Intended, EntryState::NeedsAttention)]
    );
    assert!(rec.reconcile(&sb.permit).unwrap().changed.is_empty());
    assert_eq!(
        fs::read(sb.outside().join("secret.txt")).unwrap(),
        b"do not touch"
    );
    (rec, report)
}

#[test]
fn row_restore_intended_and_the_object_is_in_neither_place() {
    let (sb, _) = crashed(FailPoint::AfterRestoreRename);
    fs::remove_dir_all(sb.path(DIR_OBJ)).unwrap();
    let (_, report) = reconciled(&sb, EntryState::RestoreIntended, EntryState::NeedsAttention);
    assert_eq!(report.needs_attention, [item(1)]);
    assert!(sb.present(&format!("{}/manifest.json", sb.item_dir(1))));
}

#[test]
fn row_restore_intended_and_the_restore_happened() {
    let (sb, before) = crashed(FailPoint::AfterRestoreRename);
    let (rec, _) = reconciled(&sb, EntryState::RestoreIntended, EntryState::Restored);
    assert_eq!(sb.fp(DIR_OBJ), before);
    assert!(sb.items_names().is_empty());
    assert!(rec.items().unwrap().is_empty());
}

#[test]
fn row_restore_intended_and_the_restore_never_happened() {
    let (sb, before) = crashed(FailPoint::AfterRestoreIntent);
    let (mut rec, _) = reconciled(&sb, EntryState::RestoreIntended, EntryState::Committed);
    assert_eq!(sb.fp(&sb.object(1)), before);
    // It can be restored now.
    assert_eq!(
        done(rec.restore(&sb.permit, item(1), job(3))).state,
        EntryState::Restored
    );
    assert_eq!(sb.fp(DIR_OBJ), before);
}

#[test]
fn row_purge_intended_and_a_part_is_gone() {
    let (sb, before) = crashed(FailPoint::AfterPurgeIntent);
    // The purge got half way.
    fs::remove_file(sb.path(&sb.object(1)).join("sub/b.bin")).unwrap();
    let (mut rec, report) = reconciled(&sb, EntryState::PurgeIntended, EntryState::NeedsAttention);
    assert_eq!(report.needs_attention, [item(1)]);
    // Reconciliation does not go on deleting, and what is left is not offered as whole.
    assert!(sb.present(&format!("{}/a.bin", sb.object(1))));
    assert_eq!(
        rec.recheck(&sb.permit, item(1)),
        Ok(EntryState::NeedsAttention)
    );
    assert_eq!(sb.id(&sb.object(1)), before.identity);
    // A purge of the usual kind does not go on with it. The second kind, which names what is
    // left, does.
    assert_eq!(
        purge(&mut rec, &sb, 1, 3),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert_eq!(
        done(purge_changed(&mut rec, &sb, 1, 3)).state,
        EntryState::Purged
    );
    assert!(sb.items_names().is_empty());
}

#[test]
fn row_purge_intended_and_what_is_left_can_still_go_back() {
    let (sb, before) = crashed(FailPoint::AfterPurgeIntent);
    fs::remove_file(sb.path(&sb.object(1)).join("sub/b.bin")).unwrap();
    let (mut rec, _) = reconciled(&sb, EntryState::PurgeIntended, EntryState::NeedsAttention);
    // What is left is the user's own data. It goes back, and the result says it changed.
    let outcome = rec.restore(&sb.permit, item(1), job(3));
    assert!(
        matches!(outcome, Ok(ItemOutcome::RestoredChanged(_))),
        "{outcome:?}"
    );
    assert_eq!(sb.id(DIR_OBJ), before.identity);
    assert!(sb.present(&format!("{DIR_OBJ}/a.bin")));
    assert!(!sb.present(&format!("{DIR_OBJ}/sub/b.bin")));
    assert!(sb.items_names().is_empty());
}

#[test]
fn row_purge_intended_and_nothing_was_deleted_yet() {
    let (sb, before) = crashed(FailPoint::AfterPurgeIntent);
    let (mut rec, _) = reconciled(&sb, EntryState::PurgeIntended, EntryState::NeedsAttention);
    // A new look finds it whole, and then it can even be restored.
    assert_eq!(rec.recheck(&sb.permit, item(1)), Ok(EntryState::Committed));
    assert_eq!(
        done(rec.restore(&sb.permit, item(1), job(3))).state,
        EntryState::Restored
    );
    assert_eq!(sb.fp(DIR_OBJ), before);
}

#[test]
fn row_purge_intended_and_the_purge_finished() {
    for point in [FailPoint::DuringPurge, FailPoint::AfterPurgeRemove] {
        let (sb, _) = crashed(point);
        // After the object, before the folder: the manifest is still there.
        assert_eq!(sb.present(&sb.item_dir(1)), point == FailPoint::DuringPurge);
        let (rec, _) = reconciled(&sb, EntryState::PurgeIntended, EntryState::Purged);
        assert!(sb.items_names().is_empty());
        assert!(rec.items().unwrap().is_empty());
        assert!(!sb.present(DIR_OBJ));
    }
}

#[test]
fn a_crash_after_the_comparison_found_a_change_ends_with_the_object_back() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let before = sb.fp(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    let object = sb.path(DIR_OBJ);
    let script = Arc::new(
        Script::crash_at(FailPoint::AfterVerify)
            .on(FailPoint::AfterIntent, move || change(&object)),
    );
    let mut rec = sb.open_with(&script);
    assert_eq!(
        rec.quarantine(&sb.permit, &req),
        Err(RecoveryError::InjectedCrash)
    );
    assert!(!sb.present(DIR_OBJ));
    let (_, _) = reconciled(&sb, EntryState::Moved, EntryState::RolledBack);
    assert_eq!(sb.id(DIR_OBJ), before.identity);
    assert!(sb.present(&format!("{DIR_OBJ}/late.txt")));
    assert!(sb.items_names().is_empty());
}

#[test]
fn a_crash_inside_the_reconciliation_is_reconciled_by_the_next_one() {
    // The first crash leaves a moved object that changed. The reconciliation moves it back
    // and crashes before it records that.
    let (sb, before) = crashed(FailPoint::AfterMovedRecord);
    fs::write(sb.path(&sb.object(1)).join("late.txt"), b"late").unwrap();
    let script = Arc::new(Script::crash_at(FailPoint::AfterRollbackRename));
    let mut rec = sb.open_with(&script);
    assert_eq!(rec.reconcile(&sb.permit), Err(RecoveryError::InjectedCrash));
    drop(rec);
    assert_eq!(sb.id(DIR_OBJ), before.identity);
    let (rec, _) = reconciled(&sb, EntryState::Moved, EntryState::RolledBack);
    assert_eq!(rec.reason(item(1)), Some(SkipReason::Interrupted));

    // An unrecorded move is recorded, then the reconciliation crashes before it commits.
    let (sb, before) = crashed(FailPoint::AfterRename);
    let script = Arc::new(Script::crash_at(FailPoint::AfterVerify));
    let mut rec = sb.open_with(&script);
    assert_eq!(rec.reconcile(&sb.permit), Err(RecoveryError::InjectedCrash));
    drop(rec);
    assert_eq!(sb.journal_states(), ["intended", "moved"]);
    reconciled(&sb, EntryState::Moved, EntryState::Committed);
    assert_eq!(sb.fp(&sb.object(1)), before);
}

#[test]
fn many_items_in_different_states_are_reconciled_together() {
    let sb = sandbox();
    let paths: Vec<String> = (1..=5)
        .map(|n| format!("home/Library/Caches/app{n}"))
        .collect();
    for path in &paths {
        sb.tree(path);
    }
    let before: Vec<Fingerprint> = paths.iter().map(|p| sb.fp(p)).collect();
    // 1 committed, 2 restored, 3 purged, 4 stopped while being restored, 5 stopped while moving.
    {
        let mut rec = sb.open();
        for n in 1..=4 {
            committed(rec.quarantine(&sb.permit, &sb.request(n, &paths[n as usize - 1])));
        }
        done(rec.restore(&sb.permit, item(2), job(1)));
        done(purge(&mut rec, &sb, 3, 1));
    }
    let script = Arc::new(Script::crash_at(FailPoint::AfterRestoreRename));
    let mut rec = sb.open_with(&script);
    assert_eq!(
        rec.restore(&sb.permit, item(4), job(2)),
        Err(RecoveryError::InjectedCrash)
    );
    drop(rec);
    let script = Arc::new(Script::crash_at(FailPoint::AfterRename));
    let mut rec = sb.open_with(&script);
    assert_eq!(
        rec.quarantine(&sb.permit, &sb.request(5, &paths[4])),
        Err(RecoveryError::InjectedCrash)
    );
    drop(rec);

    let mut rec = sb.open();
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(
        report.changed,
        [
            (item(4), EntryState::RestoreIntended, EntryState::Restored),
            (item(5), EntryState::Intended, EntryState::Committed),
        ]
    );
    assert!(report.needs_attention.is_empty());
    assert!(report.orphans.is_empty());
    let live: Vec<ItemId> = rec.items().unwrap().iter().map(|i| i.item).collect();
    assert_eq!(live, [item(1), item(5)]);
    assert_eq!(sb.items_names(), [item(1).to_string(), item(5).to_string()]);
    assert_eq!(sb.fp(&sb.object(1)), before[0]);
    assert_eq!(sb.fp(&paths[1]), before[1]);
    assert!(!sb.present(&paths[2]));
    assert_eq!(sb.fp(&paths[3]), before[3]);
    assert_eq!(sb.fp(&sb.object(5)), before[4]);
    assert!(rec.reconcile(&sb.permit).unwrap().changed.is_empty());
    sb.outside_is_untouched();
}

#[test]
fn what_no_entry_accounts_for_is_listed_and_left_alone() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    done(rec.restore(&sb.permit, item(1), job(1)));
    // A folder with the name of an item nobody knows, a stray file, a folder with another kind
    // of name, and an object under an entry that has ended.
    let items = sb.path(REC).join("items");
    let unknown = item(77).to_string();
    fs::create_dir(items.join(&unknown)).unwrap();
    fs::write(items.join(&unknown).join("object"), b"whose?").unwrap();
    fs::write(items.join("stray.txt"), b"stray").unwrap();
    fs::create_dir(items.join("not-an-id")).unwrap();
    fs::create_dir(sb.path(&sb.item_dir(1))).unwrap();
    fs::write(sb.path(&sb.object(1)), b"came back?").unwrap();

    let report = rec.reconcile(&sb.permit).unwrap();
    assert!(report.changed.is_empty());
    assert_eq!(
        report.orphans,
        [
            item(1).to_string(),
            unknown.clone(),
            "not-an-id".to_owned(),
            "stray.txt".to_owned()
        ]
    );
    assert_eq!(
        fs::read(items.join(&unknown).join("object")).unwrap(),
        b"whose?"
    );
    assert_eq!(fs::read(items.join("stray.txt")).unwrap(), b"stray");
    assert_eq!(fs::read(sb.path(&sb.object(1))).unwrap(), b"came back?");
    assert_eq!(rec.reconcile(&sb.permit).unwrap(), report);

    // A folder of an ended entry with no object in it is a leftover of ours, and goes.
    fs::remove_file(sb.path(&sb.object(1))).unwrap();
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(report.orphans.len(), 3);
    assert!(!sb.present(&sb.item_dir(1)));
}
