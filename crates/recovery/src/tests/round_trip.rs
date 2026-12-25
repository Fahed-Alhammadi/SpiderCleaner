//! The whole way of a file and of a folder: in, out again, and deleted for good.

use super::*;
use crate::{MANIFEST_VERSION, Manifest, read_items};

#[test]
fn a_file_goes_in_and_comes_back() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"<plist/>");
    let before = sb.fp(FILE_OBJ);
    let mut rec = sb.open();
    assert!(rec.items().unwrap().is_empty());

    let got = committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    assert_eq!(got.item, item(1));
    assert_eq!(got.original, rel(FILE_OBJ));
    assert_eq!(got.fingerprint, before);
    assert_eq!(got.app, app());
    assert_eq!(got.category, Category::Cache);
    assert_eq!(got.plan, PlanId::from_u128(9));
    assert!(got.quarantined_at_ms >= 1_000);

    assert!(!sb.present(FILE_OBJ));
    assert_eq!(fs::read(sb.path(&sb.object(1))).unwrap(), b"<plist/>");
    assert_eq!(sb.id(&sb.object(1)), before.identity);
    assert_eq!(sb.journal_states(), ["intended", "moved", "committed"]);
    assert_eq!(rec.items().unwrap(), std::slice::from_ref(&got));
    assert_eq!(rec.state(item(1)), Some(EntryState::Committed));

    // The manifest lies next to the object and says the same as the journal.
    let bytes = fs::read(sb.path(&sb.item_dir(1)).join("manifest.json")).unwrap();
    let manifest: Manifest = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(manifest.v, MANIFEST_VERSION);
    assert_eq!(manifest.item, item(1));
    assert_eq!(manifest.job, job(7));
    assert_eq!(manifest.original, rel(FILE_OBJ));
    assert_eq!(manifest.fingerprint, before);
    assert_eq!(manifest.root, sb.root.identity());
    assert_eq!(manifest.class, Classification::VerifiedTransient);

    let back = done(rec.restore(&sb.permit, item(1), job(8)));
    assert_eq!(back.state, EntryState::Restored);
    assert_eq!(fs::read(sb.path(FILE_OBJ)).unwrap(), b"<plist/>");
    assert_eq!(sb.fp(FILE_OBJ), before);
    assert!(!sb.present(&sb.item_dir(1)));
    assert!(rec.items().unwrap().is_empty());
    assert_eq!(
        sb.journal_states(),
        [
            "intended",
            "moved",
            "committed",
            "restore-intended",
            "restored"
        ]
    );
    // An item that went back is gone from the recovery folder for good.
    assert_eq!(
        rec.restore(&sb.permit, item(1), job(8)),
        Err(RecoveryError::WrongState {
            state: EntryState::Restored
        })
    );
    assert_eq!(
        purge(&mut rec, &sb, 1, 8),
        Err(RecoveryError::WrongState {
            state: EntryState::Restored
        })
    );
}

#[test]
fn a_folder_with_links_and_a_socket_goes_in_and_comes_back_as_it_was() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let before = sb.fp(DIR_OBJ);
    assert_eq!(before.tree.as_ref().unwrap().entries, TREE_ENTRIES);
    let mut rec = sb.open();

    committed(rec.quarantine(&sb.permit, &sb.request(2, DIR_OBJ)));
    assert!(!sb.present(DIR_OBJ));
    let object = sb.object(2);
    // One rename: everything inside is the same object as before, links included.
    assert_eq!(sb.fp(&object), before);
    assert_eq!(
        fs::read_link(sb.path(&object).join("to-outside")).unwrap(),
        sb.outside().join("secret.txt")
    );
    assert_eq!(
        fs::read_link(sb.path(&object).join("dangling")).unwrap(),
        Path::new("nowhere")
    );
    sb.outside_is_untouched();

    let back = done(rec.restore(&sb.permit, item(2), job(8)));
    assert_eq!(back.state, EntryState::Restored);
    assert_eq!(sb.fp(DIR_OBJ), before);
    assert_eq!(
        fs::read(sb.path(DIR_OBJ).join("sub/b.bin")).unwrap(),
        b"bravo bravo"
    );
    assert!(sb.items_names().is_empty());
    sb.outside_is_untouched();
}

#[test]
fn a_purge_deletes_for_good_and_follows_no_link() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    sb.file(FILE_OBJ, b"x");
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, DIR_OBJ)));
    committed(rec.quarantine(&sb.permit, &sb.request(2, FILE_OBJ)));
    assert_eq!(rec.items().unwrap().len(), 2);

    for n in [1, 2] {
        let gone = done(purge(&mut rec, &sb, n, 3));
        assert_eq!(gone.state, EntryState::Purged);
        assert!(!sb.present(&sb.item_dir(n)));
    }
    assert!(sb.items_names().is_empty());
    assert!(rec.items().unwrap().is_empty());
    assert!(!sb.present(DIR_OBJ));
    assert!(!sb.present(FILE_OBJ));
    // The links inside pointed outside. What they pointed to is still there.
    sb.outside_is_untouched();
    assert_eq!(
        sb.journal_states()[6..],
        ["purge-intended", "purged", "purge-intended", "purged"]
    );

    // A purged item cannot come back, and cannot be purged twice.
    for n in [1, 2] {
        let wrong = RecoveryError::WrongState {
            state: EntryState::Purged,
        };
        assert_eq!(rec.restore(&sb.permit, item(n), job(4)), Err(wrong));
        assert_eq!(purge(&mut rec, &sb, n, 4), Err(wrong));
    }
    // The recovery folder itself and its marker are still there.
    assert!(sb.present(&format!("{REC}/.spidercleaner-recovery")));
    assert!(sb.present(&format!("{REC}/journal.jsonl")));
}

#[test]
fn an_item_nobody_knows_and_an_item_id_used_twice() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    sb.file("home/Library/Logs/other.log", b"y");
    let mut rec = sb.open();
    assert_eq!(
        rec.restore(&sb.permit, item(5), job(1)),
        Err(RecoveryError::UnknownItem)
    );
    assert_eq!(purge(&mut rec, &sb, 5, 1), Err(RecoveryError::UnknownItem));
    assert_eq!(
        rec.recheck(&sb.permit, item(5)),
        Err(RecoveryError::UnknownItem)
    );
    assert_eq!(rec.state(item(5)), None);

    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    assert_eq!(
        rec.quarantine(&sb.permit, &sb.request(1, "home/Library/Logs/other.log")),
        Err(RecoveryError::WrongState {
            state: EntryState::Committed
        })
    );
    assert!(sb.present("home/Library/Logs/other.log"));
    assert_eq!(sb.journal_lines().len(), 3);
}

#[test]
fn what_was_done_is_still_known_after_opening_again() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    sb.tree(DIR_OBJ);
    let (first, second);
    {
        let mut rec = sb.open();
        first = committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
        second = committed(rec.quarantine(&sb.permit, &sb.request(2, DIR_OBJ)));
    }
    // Without a permit and without changing anything.
    let lines = sb.journal_lines();
    assert_eq!(
        read_items(&sb.root, &rel(REC)).unwrap(),
        [first.clone(), second.clone()]
    );
    assert_eq!(sb.journal_lines(), lines);
    assert_eq!(
        read_items(&sb.root, &rel("home")),
        Err(RecoveryError::NotRecoveryDir)
    );

    let mut rec = sb.open();
    assert_eq!(rec.items().unwrap(), [first, second]);
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(report, crate::ReconcileReport::default());
    assert_eq!(sb.journal_lines(), lines);
    assert_eq!(
        done(rec.restore(&sb.permit, item(2), job(1))).state,
        EntryState::Restored
    );
    assert!(sb.present(DIR_OBJ));
}

// Windows has no mode bits: the folder inherits the access list of the data folder.
#[cfg(unix)]
#[test]
fn the_recovery_folder_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    let mode = |rel: &str| fs::metadata(sb.path(rel)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(REC), 0o700);
    assert_eq!(mode(&format!("{REC}/items")), 0o700);
    assert_eq!(mode(&sb.item_dir(1)), 0o700);
    assert_eq!(mode(&format!("{REC}/journal.jsonl")), 0o600);
    assert_eq!(mode(&format!("{REC}/.spidercleaner-recovery")), 0o600);
    assert_eq!(mode(&format!("{}/manifest.json", sb.item_dir(1))), 0o600);
    assert_eq!(rec.identity(), sb.id(REC));
}

#[test]
fn the_times_come_from_the_clock_that_was_passed_in() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    sb.clock.0.store(5_000_000, Ordering::SeqCst);
    let mut rec = sb.open();
    let got = committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    assert_eq!(got.quarantined_at_ms, 5_000_000);
    let first: serde_json::Value =
        serde_json::from_str(sb.journal_lines()[0].split('\t').next().unwrap()).unwrap();
    assert!(first["atMs"].as_u64().unwrap() > 5_000_000);
}

/// The reserve: a file that only keeps room, so that a purge on a full disk has room for its
/// records. All of it or none of it, and only a regular file of ours is ever removed.
#[test]
fn the_reserve_is_kept_whole_and_given_back() {
    use crate::{RESERVE_BYTES, RESERVE_FILE, release_reserve};
    let sb = sandbox();
    // No recovery folder yet: nothing to give back, and nothing is made.
    assert_eq!(release_reserve(&sb.root, &sb.permit, &rel(REC)), Ok(false));
    assert!(!sb.present(REC));

    let rec = sb.open();
    let file = sb.path(REC).join(RESERVE_FILE);
    assert_eq!(rec.release_reserve(&sb.permit), Ok(false));
    assert_eq!(rec.keep_reserve(&sb.permit), Ok(true));
    assert_eq!(fs::metadata(&file).unwrap().len(), RESERVE_BYTES);
    // Bytes without a pattern: not one block of zeros that a file system could leave out.
    let bytes = fs::read(&file).unwrap();
    assert_ne!(bytes[..4096], bytes[4096..8192]);
    // Again: it is there, nothing is written.
    let written = fs::metadata(&file).unwrap().modified().unwrap();
    assert_eq!(rec.keep_reserve(&sb.permit), Ok(true));
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), written);
    assert_eq!(rec.release_reserve(&sb.permit), Ok(true));
    assert!(!file.exists());

    // A cut-off one of an earlier start is made whole.
    fs::write(&file, b"half").unwrap();
    assert_eq!(rec.keep_reserve(&sb.permit), Ok(true));
    assert_eq!(fs::metadata(&file).unwrap().len(), RESERVE_BYTES);
    // Without an opened recovery folder, as a start on a full disk does it.
    drop(rec);
    assert_eq!(release_reserve(&sb.root, &sb.permit, &rel(REC)), Ok(true));
    assert!(!file.exists());

    // Something else under the name is not ours: it stays, and nothing is written.
    fs::create_dir(&file).unwrap();
    fs::write(file.join("mine.txt"), b"mine").unwrap();
    let rec = sb.open();
    assert_eq!(rec.keep_reserve(&sb.permit), Ok(false));
    assert!(rec.release_reserve(&sb.permit).is_err());
    assert!(release_reserve(&sb.root, &sb.permit, &rel(REC)).is_err());
    assert_eq!(fs::read(file.join("mine.txt")).unwrap(), b"mine");
    // The items do not care about the file.
    sb.file(FILE_OBJ, b"settings");
    let mut rec = rec;
    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    assert!(rec.reconcile(&sb.permit).unwrap().orphans.is_empty());
}
