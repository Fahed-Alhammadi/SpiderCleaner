//! Restore, purge, cancelling between actions, and the index rebuilt from the journal and the
//! manifests.

use crate::common::*;
use crate::compat::{Kept, kept, set_mode, symlink};
use spidercleaner_core::{
    CancelToken, ItemId, JobOutcome, JobState, PlaceId, PlanAction, PurgeContent, SkipReason,
};
use spidercleaner_engine::{
    ActionOutcome, EngineError, EntryState, JobKind, Observer, Progress, Reason, RecoveryError,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// Everything below `top`, the top itself included: what it is, what is in it, and its
/// metadata. Access and change times are left out: a rename sets the change time.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    kind: &'static str,
    content: Vec<u8>,
    kept: Kept,
}

fn picture(top: &Path) -> BTreeMap<PathBuf, Entry> {
    fn walk(path: &Path, top: &Path, out: &mut BTreeMap<PathBuf, Entry>) {
        let meta = fs::symlink_metadata(path).unwrap();
        let (kind, content) = if meta.file_type().is_symlink() {
            (
                "link",
                fs::read_link(path)
                    .unwrap()
                    .into_os_string()
                    .into_encoded_bytes(),
            )
        } else if meta.is_dir() {
            ("dir", Vec::new())
        } else {
            ("file", fs::read(path).unwrap())
        };
        out.insert(
            path.strip_prefix(top).unwrap().to_path_buf(),
            Entry {
                kind,
                content,
                kept: kept(&meta),
            },
        );
        if kind == "dir" {
            for child in fs::read_dir(path).unwrap() {
                walk(&child.unwrap().path(), top, out);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(top, top, &mut out);
    out
}

#[test]
fn a_restore_brings_back_the_same_content_and_metadata() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let library = w.dir().join("home/Library");

    // Make the leftovers less plain: an old file with its own rights, a folder in a folder,
    // a link, an empty file.
    let cache = w.path(&w.leftover(PlaceId::MacCaches, NOTES));
    fs::create_dir_all(cache.join("deep/deeper")).unwrap();
    fs::write(cache.join("deep/deeper/blob.bin"), vec![7u8; 70_000]).unwrap();
    fs::write(cache.join("empty"), b"").unwrap();
    symlink("deep/deeper/blob.bin", cache.join("to-blob")).unwrap();
    symlink(w.outside(), cache.join("to-outside")).unwrap();
    let old = cache.join("old.txt");
    fs::write(&old, b"from 2001").unwrap();
    set_mode(&old, 0o640);
    let long_ago = SystemTime::UNIX_EPOCH + Duration::new(1_000_000_000, 123_456_789);
    fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(long_ago)
        .unwrap();
    set_mode(&cache.join("deep"), 0o750);
    let plist = w.path(&w.leftover(PlaceId::MacPreferences, NOTES));
    set_mode(&plist, 0o444);

    let places: Vec<PathBuf> = PlaceId::ALL
        .iter()
        .filter(|place| is_mac_place(**place))
        .map(|place| w.path(&w.leftover(*place, NOTES)))
        .collect();
    let before: Vec<_> = places.iter().map(|p| picture(p)).collect();
    let parents_before = picture(&library).len();

    let (_, cleaned) = clean(&engine, &mac(NOTES));
    assert_eq!(cleaned.done, 8);
    assert!(places.iter().all(|p| fs::symlink_metadata(p).is_err()));

    let items = item_ids(&engine);
    let plan = engine.plan_restore(&items).unwrap();
    let restored = apply(&engine, &plan);
    assert_eq!(restored.outcome, JobOutcome::Completed);
    assert_eq!(restored.done, 8);
    assert_eq!(restored.bytes, cleaned.bytes);

    let after: Vec<_> = places.iter().map(|p| picture(p)).collect();
    assert_eq!(after, before);
    assert_eq!(picture(&library).len(), parents_before);
    assert_eq!(fs::metadata(&old).unwrap().modified().unwrap(), long_ago);
    // Nothing is left in the recovery folder, and the index says so too.
    assert!(engine.recovery_items().unwrap().is_empty());
    assert!(engine.recovery_index().unwrap().is_empty());
    assert!(w.item_folders().is_empty());
    assert_eq!(engine.history(1).unwrap()[0].job.kind, JobKind::Restore);
    // A restored item is gone from the recovery folder: it cannot be restored or purged again.
    assert_eq!(
        engine.plan_restore(&items[..1]).unwrap_err(),
        EngineError::UnknownItem
    );
    assert_eq!(
        engine.plan_purge(&items[..1]).unwrap_err(),
        EngineError::UnknownItem
    );
    assert_eq!(
        engine
            .apply(plan.body().id, plan.digest(), &no_cancel())
            .map(|_| ()),
        Err(EngineError::PlanNotReady(
            spidercleaner_core::PlanState::Finished
        ))
    );
    w.outside_is_untouched();
}

#[test]
fn a_restore_never_overwrites_and_needs_the_folder_it_came_from() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let (_, cleaned) = clean(&engine, &mac(NOTES));
    assert_eq!(cleaned.done, 8);

    // Something new is at one original place, and the folder of another one is gone or is
    // a link now.
    let taken = w.leftover(PlaceId::MacCaches, NOTES);
    fs::create_dir(w.path(&taken)).unwrap();
    fs::write(w.path(&taken).join("new-work"), b"made after the cleanup").unwrap();
    let taken_file = w.leftover(PlaceId::MacPreferences, NOTES);
    fs::write(w.path(&taken_file), b"new settings").unwrap();
    let logs = w.dir().join("home/Library/Logs");
    fs::rename(&logs, w.dir().join("home/Library/Logs-away")).unwrap();
    let webkit = w.dir().join("home/Library/WebKit");
    fs::rename(&webkit, w.dir().join("home/Library/WebKit-away")).unwrap();
    symlink(w.outside(), &webkit).unwrap();

    let items = item_ids(&engine);
    let summary = apply(&engine, &engine.plan_restore(&items).unwrap());
    assert_eq!(summary.outcome, JobOutcome::Partial);
    assert_eq!(summary.done, 4);
    let reason_at = |place: PlaceId| {
        let path = w.leftover(place, NOTES);
        let action = summary
            .actions
            .iter()
            .find(|a| a.path.as_ref() == Some(&path))
            .unwrap();
        (action.result, action.reason)
    };
    let skipped = |reason| (ActionOutcome::Skipped, Some(Reason::Skip(reason)));
    assert_eq!(
        reason_at(PlaceId::MacCaches),
        skipped(SkipReason::DestinationExists)
    );
    assert_eq!(
        reason_at(PlaceId::MacPreferences),
        skipped(SkipReason::DestinationExists)
    );
    assert_eq!(
        reason_at(PlaceId::MacLogs),
        skipped(SkipReason::ParentMissing)
    );
    assert_eq!(
        reason_at(PlaceId::MacWebKit),
        skipped(SkipReason::SymlinkInPath)
    );

    // What was in the way is untouched, and nothing went through the link.
    assert_eq!(
        fs::read(w.path(&taken).join("new-work")).unwrap(),
        b"made after the cleanup"
    );
    assert_eq!(fs::read(w.path(&taken_file)).unwrap(), b"new settings");
    w.outside_is_untouched();
    // The four items are still in the recovery folder and can still be restored.
    let left = engine.recovery_items().unwrap();
    assert_eq!(left.len(), 4);
    assert!(left.iter().all(|item| item.state == EntryState::Committed));
    index_matches_journal(&engine);

    // The user makes room. Now they come back.
    fs::remove_dir_all(w.path(&taken)).unwrap();
    fs::remove_file(w.path(&taken_file)).unwrap();
    fs::rename(w.dir().join("home/Library/Logs-away"), &logs).unwrap();
    crate::compat::remove_link(&webkit).unwrap();
    fs::rename(w.dir().join("home/Library/WebKit-away"), &webkit).unwrap();
    let items = item_ids(&engine);
    let summary = apply(&engine, &engine.plan_restore(&items).unwrap());
    assert_eq!(summary.outcome, JobOutcome::Completed);
    assert!(engine.recovery_items().unwrap().is_empty());
    for place in PlaceId::ALL {
        if is_mac_place(place) {
            assert!(w.exists(&w.leftover(place, NOTES)));
        }
    }
}

#[test]
fn a_purge_is_for_good_and_only_when_asked() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let (_, cleaned) = clean(&engine, &mac(NOTES));
    let items = item_ids(&engine);
    assert_eq!(items.len(), 8);
    // A read-only folder inside an item does not keep it from being deleted.
    let first = w
        .dir()
        .join("data/recovery/items")
        .join(items[0].to_string())
        .join("object");
    if first.is_dir() {
        fs::create_dir(first.join("locked")).unwrap();
        fs::write(first.join("locked/file"), b"x").unwrap();
        set_mode(&first.join("locked"), 0o555);
    }

    // A restore plan made before the purge is worth nothing afterwards.
    let (purged, kept) = items.split_at(3);
    let stale_restore = engine.plan_restore(&purged[1..]).unwrap();
    let stale_purge = engine.plan_purge(&purged[1..]).unwrap();
    // The first item was changed by hand above: it is not what the manifest says any more.
    let plan = engine.plan_purge(&purged[1..]).unwrap();
    let summary = apply(&engine, &plan);
    assert_eq!(summary.outcome, JobOutcome::Completed);
    assert_eq!(summary.done, 2);
    assert!(summary.bytes > 0 && summary.bytes < cleaned.bytes);
    let folders = w.item_folders();
    assert_eq!(folders.len(), 6);
    for item in &purged[1..] {
        assert!(!folders.contains(&item.to_string()));
    }
    assert_eq!(engine.history(1).unwrap()[0].job.kind, JobKind::Purge);

    let summary = apply(&engine, &stale_restore);
    assert_eq!(summary.outcome, JobOutcome::Skipped);
    assert!(summary.actions.iter().all(|a| {
        a.result == ActionOutcome::Skipped
            && matches!(
                a.reason,
                Some(Reason::Skip(SkipReason::Stale | SkipReason::Missing))
            )
    }));
    // The same for a second purge plan of the same items: nothing is there to delete.
    let summary = apply(&engine, &stale_purge);
    assert_eq!(summary.outcome, JobOutcome::Skipped);
    assert!(summary.actions.iter().all(|a| {
        a.result == ActionOutcome::Skipped && a.reason == Some(Reason::Skip(SkipReason::Stale))
    }));
    assert_eq!(w.item_folders().len(), 6);
    assert_eq!(
        engine.plan_purge(&purged[1..]).unwrap_err(),
        EngineError::UnknownItem
    );
    assert_eq!(
        engine
            .plan_restore(&[ItemId::from_u128(u128::MAX)])
            .unwrap_err(),
        EngineError::UnknownItem
    );

    // The item with the read-only folder is not what was moved in any more.
    let changed = purged[0];
    if first.is_dir() {
        // A purge of the usual kind leaves it where it is.
        let summary = apply(&engine, &engine.plan_purge(&[changed]).unwrap());
        assert_eq!(summary.outcome, JobOutcome::Skipped);
        assert_eq!(
            summary.actions[0].reason,
            Some(Reason::Skip(SkipReason::Stale))
        );
        assert!(first.join("locked/file").is_file());
        // The second kind of purge is its own action. Its plan says what is there now, so the
        // confirmation can show it and the digest covers it.
        let plan = engine.plan_purge_changed(&[changed]).unwrap();
        let PlanAction::Purge {
            expect, content, ..
        } = &plan.body().actions[0]
        else {
            panic!("{:?}", plan.body().actions);
        };
        let PurgeContent::Changed { found: Some(found) } = content else {
            panic!("{content:?}");
        };
        assert_eq!(found.identity, expect.identity);
        assert_ne!(found.tree, expect.tree);
        // Something more gets into it after the plan was made: the plan is stale.
        fs::write(first.join("later.txt"), b"after the plan").unwrap();
        let summary = apply(&engine, &plan);
        assert_eq!(
            summary.actions[0].reason,
            Some(Reason::Skip(SkipReason::Stale))
        );
        assert!(first.join("later.txt").is_file());
        let summary = apply(&engine, &engine.plan_purge_changed(&[changed]).unwrap());
        assert_eq!(summary.outcome, JobOutcome::Completed);
        assert!(!w.item_folders().contains(&changed.to_string()));
    } else {
        apply(&engine, &engine.plan_purge(&[changed]).unwrap());
    }
    // An item that is as it was moved in is not "changed content".
    assert_eq!(
        engine.plan_purge_changed(&kept[..1]).unwrap_err(),
        EngineError::NotChanged
    );

    // The rest is still there and comes back whole.
    let summary = apply(&engine, &engine.plan_restore(kept).unwrap());
    assert_eq!(summary.done, 5);
    assert!(engine.recovery_items().unwrap().is_empty());
    index_matches_journal(&engine);
    w.outside_is_untouched();
}

/// Asks to cancel once a number of actions have ended.
struct CancelAfter {
    done: u32,
    token: CancelToken,
}

impl Observer for CancelAfter {
    fn progress(&self, progress: &Progress) {
        if progress.done == self.done {
            self.token.cancel();
        }
    }
}

#[test]
fn a_cancel_is_honoured_between_two_actions() {
    let w = world(two_mac_apps());
    let cancel = CancelToken::new();
    let mut ports = w.ports();
    ports.observer = Arc::new(CancelAfter {
        done: 3,
        token: cancel.clone(),
    });
    let engine = w.engine_with(ports);
    let removal = removed(&engine, &mac(NOTES));
    // The uninstall passed its own steps; from here on the request counts for the cleanup.
    let cancel_now = cancel.is_cancelled();
    assert!(!cancel_now);
    let scan = engine.scan_leftovers(&removal).unwrap();
    let plan = plan_all(&engine, &scan);
    let summary = engine
        .apply(plan.body().id, plan.digest(), &cancel)
        .unwrap();

    assert_eq!(summary.outcome, JobOutcome::Cancelled);
    assert_eq!(summary.done, 3);
    for (index, action) in summary.actions.iter().enumerate() {
        let path = action.path.clone().unwrap();
        if index < 3 {
            assert_eq!(action.result, ActionOutcome::Done);
            assert!(!w.exists(&path));
        } else {
            assert_eq!(action.result, ActionOutcome::Cancelled);
            assert_eq!(action.reason, Some(Reason::Skip(SkipReason::Cancelled)));
            assert!(w.exists(&path));
        }
    }
    // Every item that was started was finished: none is between two steps.
    let items = engine.recovery_items().unwrap();
    assert_eq!(items.len(), 3);
    assert!(items.iter().all(|item| item.state == EntryState::Committed));
    let history = engine.history(1).unwrap();
    assert_eq!(history[0].job.state, JobState::Finished);
    assert_eq!(history[0].job.outcome, Some(JobOutcome::Cancelled));
    assert_eq!(history[0].actions.len(), 8);
    // The plan is used up. The rest needs a new scan and a new plan.
    assert!(
        engine
            .apply(plan.body().id, plan.digest(), &no_cancel())
            .is_err()
    );
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(scan.candidates.len(), 5);
}

fn remove_database(w: &World) {
    for name in [
        "spidercleaner.db",
        "spidercleaner.db-wal",
        "spidercleaner.db-shm",
    ] {
        let _ = fs::remove_file(w.dir().join("data").join(name));
    }
}

#[test]
fn a_lost_database_is_rebuilt_from_the_journal() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    clean(&engine, &mac(NOTES));
    let before = engine.recovery_items().unwrap();
    let index_before = engine.recovery_index().unwrap();
    assert_eq!(before.len(), 8);
    drop(engine);

    remove_database(&w);
    let engine = w.engine();
    assert!(engine.startup().index_rebuilt);
    assert!(engine.startup().adopted.is_empty());
    assert_eq!(engine.recovery_items().unwrap(), before);
    let mut index = engine.recovery_index().unwrap();
    index.sort_by_key(|row| row.item);
    let mut expected = index_before;
    expected.sort_by_key(|row| row.item);
    assert_eq!(index, expected);
    // The history went with the database. The items did not.
    assert!(engine.history(10).unwrap().is_empty());
    let summary = apply(&engine, &engine.plan_restore(&item_ids(&engine)).unwrap());
    assert_eq!(summary.done, 8);
}

#[test]
fn a_lost_journal_is_rebuilt_from_the_manifests() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    clean(&engine, &mac(NOTES));
    let mut before = engine.recovery_items().unwrap();
    drop(engine);

    remove_database(&w);
    fs::remove_file(w.dir().join("data/recovery/journal.jsonl")).unwrap();
    // One item was changed by hand, and one folder is not an item at all: both stay orphans.
    let items = w.dir().join("data/recovery/items");
    let damaged = before.remove(0);
    let object = items.join(damaged.item.to_string()).join("object");
    if object.is_dir() {
        fs::write(object.join("added"), b"x").unwrap();
    } else {
        fs::write(&object, b"changed").unwrap();
    }
    fs::create_dir(items.join("not-an-item")).unwrap();

    let engine = w.engine();
    let startup = engine.startup();
    assert_eq!(startup.adopted.len(), 7);
    let mut orphans = startup.orphans.clone();
    orphans.sort();
    let mut expected = vec![damaged.item.to_string(), "not-an-item".to_owned()];
    expected.sort();
    assert_eq!(orphans, expected);
    assert_eq!(engine.recovery_items().unwrap(), before);
    index_matches_journal(&engine);
    assert!(object.exists());

    let summary = apply(&engine, &engine.plan_restore(&item_ids(&engine)).unwrap());
    assert_eq!(summary.done, 7);
    // A second start finds nothing more to take back.
    drop(engine);
    let engine = w.engine();
    assert!(engine.startup().adopted.is_empty());
    assert_eq!(engine.startup().orphans.len(), 2);
}

#[test]
fn content_that_changed_in_the_recovery_folder_comes_back_and_the_report_says_so() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    clean(&engine, &mac(NOTES));
    let items = engine.recovery_items().unwrap();
    let cache = items
        .iter()
        .find(|i| i.original == w.leftover(PlaceId::MacCaches, NOTES))
        .unwrap();
    let object = w
        .dir()
        .join("data/recovery/items")
        .join(cache.item.to_string())
        .join("object");
    // What a file browser does when the user looks into the folder.
    fs::write(object.join(".DS_Store"), b"finder").unwrap();

    let ids: Vec<ItemId> = items.iter().map(|i| i.item).collect();
    let summary = apply(&engine, &engine.plan_restore(&ids).unwrap());
    assert_eq!(summary.outcome, JobOutcome::Completed);
    assert_eq!(summary.done, 8);
    for action in &summary.actions {
        assert_eq!(action.result, ActionOutcome::Done);
        let expected = (action.item == Some(cache.item)).then_some(Reason::ChangedInRecovery);
        assert_eq!(action.reason, expected);
    }
    assert_eq!(
        fs::read(w.path(&cache.original).join(".DS_Store")).unwrap(),
        b"finder"
    );
    assert!(engine.recovery_items().unwrap().is_empty());
    // The history keeps the note.
    let history = engine.history(1).unwrap();
    let noted: Vec<_> = history[0]
        .actions
        .iter()
        .filter_map(|(_, row)| row.reason.clone())
        .collect();
    assert_eq!(noted, ["changed-in-recovery"]);
    index_matches_journal(&engine);
    w.outside_is_untouched();
}

/// One flipped bit in the middle of the journal. The objects and their manifests are whole.
#[test]
fn a_damaged_journal_does_not_lock_the_user_out() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    clean(&engine, &mac(NOTES));
    let before = engine.recovery_items().unwrap();
    assert_eq!(before.len(), 8);
    drop(engine);
    let recovery = w.dir().join("data/recovery");
    let journal = recovery.join("journal.jsonl");
    let mut bytes = fs::read(&journal).unwrap();
    let in_line_two = bytes.iter().position(|b| *b == b'\n').unwrap() + 10;
    bytes[in_line_two] ^= 1;
    fs::write(&journal, &bytes).unwrap();

    // The engine opens, says what is wrong, and reads.
    let engine = w.engine();
    let startup = engine.startup().clone();
    assert_eq!(startup.journal_damaged, Some(2));
    assert!(!startup.read_only && startup.journal_rebuilt.is_none());
    assert_eq!(engine.inventory().unwrap().apps.len(), 1);
    assert!(!engine.history(10).unwrap().is_empty());
    assert_eq!(engine.recovery_index().unwrap().len(), 8);
    let damaged = EngineError::Recovery(RecoveryError::JournalCorrupt { line: 2 });
    assert_eq!(engine.recovery_items().unwrap_err(), damaged);
    // The manifests still say what is there.
    let index = engine.recovery_items_from_manifests().unwrap();
    assert_eq!(index.items, before);
    assert!(index.unreadable.is_empty());

    // No job runs, and nothing is changed, until a person asks for the rebuild.
    let ids: Vec<ItemId> = before.iter().map(|i| i.item).collect();
    assert_eq!(engine.plan_restore(&ids).unwrap_err(), damaged);
    assert_eq!(engine.reconcile().unwrap_err(), damaged);
    let paint = engine.plan_uninstall(&mac(PAINT)).unwrap();
    assert_eq!(
        engine
            .run_uninstall(paint.body().id, paint.digest(), &no_cancel())
            .map(|_| ()),
        Err(damaged.clone())
    );
    assert!(engine.inventory().unwrap().find(&mac(PAINT)).is_some());
    assert_eq!(fs::read(&journal).unwrap(), bytes);
    assert_eq!(w.item_folders().len(), 8);

    // The rebuild: the damaged journal is kept under another name, and every whole item is
    // taken into a new one.
    let report = engine.rebuild_journal().unwrap();
    let set_aside = report.journal_rebuilt.clone().unwrap();
    assert_eq!(set_aside.line, 2);
    assert!(set_aside.kept_as.starts_with("journal.corrupt-"));
    assert_eq!(fs::read(recovery.join(&set_aside.kept_as)).unwrap(), bytes);
    let mut adopted = report.adopted.clone();
    adopted.sort();
    assert_eq!(adopted, ids);
    assert!(report.orphans.is_empty() && report.needs_attention.is_empty());
    assert_eq!(engine.recovery_items().unwrap(), before);
    index_matches_journal(&engine);
    // Asking again does nothing more.
    let again = engine.rebuild_journal().unwrap();
    assert!(again.journal_rebuilt.is_none() && again.adopted.is_empty());

    // Everything works as before, also for an engine opened later.
    drop(engine);
    let engine = w.engine();
    assert_eq!(engine.startup().journal_damaged, None);
    let summary = apply(&engine, &engine.plan_restore(&ids).unwrap());
    assert_eq!(summary.outcome, JobOutcome::Completed);
    assert_eq!(summary.done, 8);
    assert!(
        PlaceId::ALL
            .iter()
            .filter(|place| is_mac_place(**place))
            .all(|place| w.exists(&w.leftover(*place, NOTES)))
    );
    assert!(recovery.join(&set_aside.kept_as).is_file());
    w.outside_is_untouched();
}

#[test]
fn a_rebuild_leaves_alone_what_is_not_whole() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    clean(&engine, &mac(NOTES));
    let items = engine.recovery_items().unwrap();
    drop(engine);
    let recovery = w.dir().join("data/recovery");
    // One object was changed in the recovery folder, and the journal is damaged.
    let changed = items
        .iter()
        .find(|i| i.original == w.leftover(PlaceId::MacLogs, NOTES))
        .unwrap();
    let object = recovery
        .join("items")
        .join(changed.item.to_string())
        .join("object");
    fs::write(object.join("planted.txt"), b"p").unwrap();
    let journal = recovery.join("journal.jsonl");
    let mut bytes = fs::read(&journal).unwrap();
    bytes[10] ^= 1;
    fs::write(&journal, &bytes).unwrap();

    let engine = w.engine();
    assert_eq!(engine.startup().journal_damaged, Some(1));
    let report = engine.rebuild_journal().unwrap();
    assert_eq!(report.adopted.len(), 7);
    // It is listed, and nothing of it is touched.
    assert_eq!(report.orphans, [changed.item.to_string()]);
    assert_eq!(fs::read(object.join("planted.txt")).unwrap(), b"p");
    assert_eq!(engine.recovery_items().unwrap().len(), 7);
    // Made whole again by hand, it is taken back at the next look.
    fs::remove_file(object.join("planted.txt")).unwrap();
    let report = engine.reconcile().unwrap();
    assert_eq!(report.adopted, [changed.item]);
    assert_eq!(engine.recovery_items().unwrap().len(), 8);
    index_matches_journal(&engine);
}
