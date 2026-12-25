//! The number of a volume is not the volume. After a restart the system may give the same
//! volume another number. The items in the recovery folder must still be the same items, and
//! an object on another volume must still be refused.
//!
//! Most tests here play the restart by rewriting the records: every recorded volume number is
//! changed, as if the records came from an earlier session. One test does it for real, with a
//! volume that is mounted again through another device. It runs only where one was prepared.

use super::*;
use crate::journal::hex;
use crate::read_items;
use serde_json::Value;
use sha2::{Digest, Sha256};
use spidercleaner_core::SkipReason;

/// Rewrites every recorded manifest of the recovery folder `rec_dir`: the ones in the journal
/// and the ones in the item folders. The sums of the journal lines are made new.
fn edit_manifests(rec_dir: &Path, edit: impl Fn(&mut Value)) {
    let journal = rec_dir.join("journal.jsonl");
    if let Ok(text) = fs::read_to_string(&journal) {
        let mut out = Vec::new();
        for line in text.lines() {
            let json = line.split('\t').next().unwrap();
            let mut record: Value = serde_json::from_str(json).unwrap();
            if let Some(manifest) = record["detail"].get_mut("manifest") {
                edit(manifest);
            }
            let json = serde_json::to_vec(&record).unwrap();
            let sum = hex(&Sha256::digest(&json));
            out.extend_from_slice(&json);
            out.push(b'\t');
            out.extend_from_slice(sum.as_bytes());
            out.push(b'\n');
        }
        fs::write(&journal, out).unwrap();
    }
    for entry in fs::read_dir(rec_dir.join("items")).unwrap() {
        let file = entry.unwrap().path().join("manifest.json");
        let Ok(bytes) = fs::read(&file) else { continue };
        let mut manifest: Value = serde_json::from_slice(&bytes).unwrap();
        edit(&mut manifest);
        let mut bytes = serde_json::to_vec(&manifest).unwrap();
        bytes.push(b'\n');
        // A manifest is written once and never again. The test plays an older record, so it
        // puts a new file under the name.
        fs::remove_file(&file).unwrap();
        fs::write(&file, bytes).unwrap();
    }
}

fn add(value: &mut Value, by: u64) {
    *value = Value::from(value.as_u64().unwrap().wrapping_add(by));
}

/// Every record now names the volume by another number, as after a restart.
fn renumber(rec_dir: &Path) {
    edit_manifests(rec_dir, |manifest| {
        add(&mut manifest["root"]["dev"], 4_242);
        add(&mut manifest["fingerprint"]["identity"]["dev"], 4_242);
    });
}

/// A committed folder item 1 and file items 2 and 3, recorded under another volume number.
fn three_items_of_an_earlier_session(sb: &Sb) {
    sb.tree(DIR_OBJ);
    sb.file(FILE_OBJ, b"settings");
    sb.file("home/Library/Logs/notes.log", b"log");
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, DIR_OBJ)));
    committed(rec.quarantine(&sb.permit, &sb.request(2, FILE_OBJ)));
    committed(rec.quarantine(&sb.permit, &sb.request(3, "home/Library/Logs/notes.log")));
    drop(rec);
    renumber(&sb.path(REC));
}

#[test]
fn the_records_really_name_another_number() {
    let sb = sandbox();
    three_items_of_an_earlier_session(&sb);
    let now = sb.id(&sb.object(2)).dev;
    let text = fs::read_to_string(sb.journal()).unwrap();
    assert!(text.contains(&format!("\"dev\":{}", now.wrapping_add(4_242))));
    assert!(!text.contains(&format!("\"dev\":{now},")));
}

#[test]
fn items_are_restored_and_purged_after_the_volume_got_another_number() {
    let sb = sandbox();
    three_items_of_an_earlier_session(&sb);

    // Read without a permit, with and without the journal.
    let listed = read_items(&sb.root, &rel(REC)).unwrap();
    assert_eq!(listed.len(), 3);
    assert!(listed.iter().all(|i| i.state == EntryState::Committed));

    let mut rec = sb.open();
    let report = rec.reconcile(&sb.permit).unwrap();
    assert!(report.changed.is_empty() && report.needs_attention.is_empty());
    assert!(report.orphans.is_empty());
    assert_eq!(rec.items().unwrap(), listed);
    assert_eq!(rec.items_from_manifests().unwrap().items, listed);
    // What is handed out is in the numbers of today.
    assert_eq!(listed[1].fingerprint.identity, sb.id(&sb.object(2)));

    let back = done(rec.restore(&sb.permit, item(1), job(5)));
    assert_eq!(back.state, EntryState::Restored);
    assert!(sb.path(DIR_OBJ).join("sub/deeper").is_dir());
    let back = done(rec.restore(&sb.permit, item(2), job(5)));
    assert_eq!(back.state, EntryState::Restored);
    assert_eq!(fs::read(sb.path(FILE_OBJ)).unwrap(), b"settings");
    assert_eq!(done(purge(&mut rec, &sb, 3, 6)).state, EntryState::Purged);
    assert!(!sb.present(&sb.item_dir(3)));
    sb.outside_is_untouched();
}

#[test]
fn another_object_in_the_item_folder_is_still_refused_after_a_new_number() {
    let sb = sandbox();
    three_items_of_an_earlier_session(&sb);
    // Another file under the object's name. It is made while the first one is still there,
    // so it cannot get the same file number.
    let object = sb.path(&sb.object(2));
    let other = sb.path(&sb.item_dir(2)).join("other");
    fs::write(&other, b"settings").unwrap();
    fs::remove_file(&object).unwrap();
    fs::rename(&other, &object).unwrap();
    // The folder is the same folder, with one file more in it.
    fs::write(sb.path(&sb.object(1)).join("late.txt"), b"late").unwrap();

    let mut rec = sb.open();
    rec.reconcile(&sb.permit).unwrap();
    assert_eq!(
        rec.restore(&sb.permit, item(2), job(5)),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert_eq!(
        purge(&mut rec, &sb, 2, 5),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert_eq!(
        purge(&mut rec, &sb, 1, 5),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert!(sb.present(&sb.object(1)) && sb.present(&sb.object(2)));
    assert!(matches!(
        rec.restore(&sb.permit, item(1), job(5)),
        Ok(ItemOutcome::RestoredChanged(_))
    ));
}

#[test]
fn a_record_for_another_root_is_refused_whatever_the_numbers_say() {
    // Another root on the same volume: its file number differs.
    let sb = sandbox();
    three_items_of_an_earlier_session(&sb);
    edit_manifests(&sb.path(REC), |manifest| {
        add(&mut manifest["root"]["ino"], 1)
    });
    let mut rec = sb.open();
    rec.reconcile(&sb.permit).unwrap();
    assert_eq!(
        rec.restore(&sb.permit, item(2), job(5)),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );

    // A root that lay on another volume than the object when the record was written. The
    // root of today lies on the volume of the recovery folder, so it is not that root.
    let sb = sandbox();
    three_items_of_an_earlier_session(&sb);
    edit_manifests(&sb.path(REC), |manifest| {
        add(&mut manifest["root"]["dev"], 7)
    });
    let mut rec = sb.open();
    rec.reconcile(&sb.permit).unwrap();
    assert_eq!(
        rec.restore(&sb.permit, item(2), job(5)),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert!(sb.present(&sb.object(2)) && !sb.present(FILE_OBJ));
}

#[test]
fn unfinished_work_is_settled_after_the_volume_got_another_number() {
    // The move happened and was not recorded.
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let script = Arc::new(Script::crash_at(FailPoint::AfterRename));
    let mut rec = sb.open_with(&script);
    assert_eq!(
        rec.quarantine(&sb.permit, &sb.request(1, DIR_OBJ)),
        Err(RecoveryError::InjectedCrash)
    );
    drop(rec);
    renumber(&sb.path(REC));
    let mut rec = sb.open();
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(
        report.changed,
        [(item(1), EntryState::Intended, EntryState::Committed)]
    );

    // The restore happened and was not recorded: the object is found at its old place.
    drop(rec);
    let script = Arc::new(Script::crash_at(FailPoint::AfterRestoreRename));
    let mut rec = sb.open_with(&script);
    assert_eq!(
        rec.restore(&sb.permit, item(1), job(5)),
        Err(RecoveryError::InjectedCrash)
    );
    drop(rec);
    renumber(&sb.path(REC));
    let mut rec = sb.open();
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(
        report.changed,
        [(item(1), EntryState::RestoreIntended, EntryState::Restored)]
    );
    assert!(report.needs_attention.is_empty());
    assert!(sb.path(DIR_OBJ).join("sub/deeper").is_dir());
}

#[test]
fn a_lost_journal_is_rebuilt_after_the_volume_got_another_number() {
    let sb = sandbox();
    three_items_of_an_earlier_session(&sb);
    fs::remove_file(sb.journal()).unwrap();
    let mut rec = sb.open();
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(report.orphans.len(), 3);
    let index = rec.items_from_manifests().unwrap();
    assert_eq!(index.items.len(), 3);
    assert!(index.items.iter().all(|i| i.state == EntryState::Committed));
    for found in &index.items {
        assert_eq!(&rec.adopt_orphan(&sb.permit, found.item).unwrap(), found);
    }
    assert_eq!(
        done(rec.restore(&sb.permit, item(2), job(5))).state,
        EntryState::Restored
    );
}

/// The real thing. Needs a volume that can be mounted through two devices, which a test cannot
/// make without special rights. The run on the Linux VM prepares one and names it in
/// `SPIDERCLEANER_TEST_REMOUNT` as `<device a>:<device b>:<mount point>`: one ext4 image behind
/// two loop devices, so the same files with the same file numbers come back under another
/// volume number. Without the variable the test does nothing.
#[cfg(target_os = "linux")]
#[test]
fn a_volume_mounted_again_under_another_number_keeps_its_items() {
    use std::process::Command;
    use std::sync::atomic::AtomicU64;

    let Ok(spec) = std::env::var("SPIDERCLEANER_TEST_REMOUNT") else {
        eprintln!("SPIDERCLEANER_TEST_REMOUNT is not set: the remount test did not run");
        return;
    };
    let parts: Vec<&str> = spec.split(':').collect();
    let [device_a, device_b, mount_point] = parts.as_slice() else {
        panic!("SPIDERCLEANER_TEST_REMOUNT must be <device a>:<device b>:<mount point>");
    };
    let run = |args: &[&str]| {
        let done = Command::new(args[0]).args(&args[1..]).output().unwrap();
        assert!(
            done.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
    };
    let mount_point = PathBuf::from(mount_point);
    let at = mount_point.to_str().unwrap();
    let dir = mount_point.join("root");
    let rec_dir = dir.join(REC);
    let open = |root: &Arc<FsRoot>| {
        Recovery::open(
            root.clone(),
            &permit(),
            &rel(REC),
            Arc::new(TestClock(AtomicU64::new(1))),
            Arc::new(NoFailpoints),
        )
        .unwrap()
    };
    let request = |root: &FsRoot, n: u128, path: &str| QuarantineRequest {
        item: item(n),
        job: job(7),
        plan: PlanId::from_u128(9),
        plan_digest: "ab".repeat(32).parse().unwrap(),
        app: app(),
        path: rel(path),
        category: Category::Cache,
        class: Classification::VerifiedTransient,
        expect: root.fingerprint(&rel(path), TreeLimits::default()).unwrap(),
    };

    // Session one, through the first device.
    run(&["mount", device_a, at]);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    let root = Arc::new(FsRoot::create_sandbox(&dir, &permit()).unwrap());
    lay_out(&dir);
    fs::create_dir_all(dir.join(DIR_OBJ).join("sub")).unwrap();
    fs::write(dir.join(DIR_OBJ).join("sub/a.bin"), b"alpha").unwrap();
    fs::write(dir.join(FILE_OBJ), b"settings").unwrap();
    fs::create_dir(dir.join("home/Library/Logs/notes")).unwrap();
    fs::create_dir(dir.join("home/Library/Logs/paint")).unwrap();
    let mut rec = open(&root);
    committed(rec.quarantine(&permit(), &request(&root, 1, DIR_OBJ)));
    committed(rec.quarantine(&permit(), &request(&root, 2, FILE_OBJ)));
    committed(rec.quarantine(&permit(), &request(&root, 3, "home/Library/Logs/notes")));
    committed(rec.quarantine(&permit(), &request(&root, 4, "home/Library/Logs/paint")));
    let before = identity_of(&dir);
    let object_before = identity_of(&rec_dir.join(format!("items/{}/object", item(1))));
    drop(rec);
    drop(root);
    run(&["umount", at]);

    // Session two: the same volume through the second device.
    run(&["mount", device_b, at]);
    let after = identity_of(&dir);
    assert_ne!(before.dev, after.dev, "the volume kept its number");
    assert_eq!(before.ino, after.ino);
    let object_after = identity_of(&rec_dir.join(format!("items/{}/object", item(1))));
    assert_eq!(object_before.ino, object_after.ino);
    assert_ne!(object_before.dev, object_after.dev);

    let root = Arc::new(FsRoot::open_sandbox(&dir).unwrap());
    let mut rec = open(&root);
    let report = rec.reconcile(&permit()).unwrap();
    assert!(report.needs_attention.is_empty() && report.orphans.is_empty());
    assert_eq!(
        done(rec.restore(&permit(), item(1), job(8))).state,
        EntryState::Restored
    );
    assert_eq!(
        fs::read(dir.join(DIR_OBJ).join("sub/a.bin")).unwrap(),
        b"alpha"
    );
    assert_eq!(
        done(rec.purge(&permit(), item(2), job(8), &PurgeContent::AsRecorded)).state,
        EntryState::Purged
    );
    drop(rec);

    // A folder of another volume under the object's name, with the very file number the
    // record names: another volume is mounted over the object of item 3, and the records of
    // item 3 are made to name the file number of that volume's top folder.
    let object = rec_dir.join(format!("items/{}/object", item(3)));
    run(&["mount", "-t", "tmpfs", "tmpfs", object.to_str().unwrap()]);
    let foreign = identity_of(&object);
    assert_ne!(foreign.dev, after.dev);
    let three = item(3).to_string();
    edit_manifests(&rec_dir, |manifest| {
        if manifest["item"] == three.as_str() {
            manifest["fingerprint"]["identity"]["ino"] = Value::from(foreign.ino);
        }
    });
    let mut rec = open(&root);
    rec.reconcile(&permit()).unwrap();
    let refused = [
        rec.restore(&permit(), item(3), job(9)),
        rec.purge(&permit(), item(3), job(9), &PurgeContent::AsRecorded),
    ];
    // Item 4 is untouched by all this and still works.
    let fine = rec.restore(&permit(), item(4), job(9));
    drop(rec);
    drop(root);
    run(&["umount", object.to_str().unwrap()]);
    for outcome in refused {
        assert_eq!(outcome, Ok(ItemOutcome::Skipped(SkipReason::Stale)));
    }
    assert_eq!(done(fine).state, EntryState::Restored);
    assert!(object.is_dir());

    fs::remove_dir_all(&dir).unwrap();
    run(&["umount", at]);
}
