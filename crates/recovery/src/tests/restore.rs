//! A restore goes to the recorded place only, and never onto something that is there.

use super::*;
use spidercleaner_core::SkipReason;

/// A committed folder item 1 and file item 2.
fn two_items(sb: &Sb) -> Recovery {
    sb.tree(DIR_OBJ);
    sb.file(FILE_OBJ, b"settings");
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, DIR_OBJ)));
    committed(rec.quarantine(&sb.permit, &sb.request(2, FILE_OBJ)));
    rec
}

/// The restore was refused before anything was written, and the item is still there.
fn still_committed(sb: &Sb, rec: &mut Recovery, n: u128, why: SkipReason) {
    let lines = sb.journal_lines();
    let object = sb.id(&sb.object(n));
    assert_eq!(
        rec.restore(&sb.permit, item(n), job(5)),
        Ok(ItemOutcome::Skipped(why))
    );
    assert_eq!(sb.journal_lines(), lines);
    assert_eq!(rec.state(item(n)), Some(EntryState::Committed));
    assert_eq!(sb.id(&sb.object(n)), object);
}

#[test]
fn something_at_the_original_place_is_never_replaced() {
    let sb = sandbox();
    let mut rec = two_items(&sb);

    // A file where the folder was, a folder where the file was.
    sb.file(DIR_OBJ, b"new file");
    fs::create_dir(sb.path(FILE_OBJ)).unwrap();
    still_committed(&sb, &mut rec, 1, SkipReason::DestinationExists);
    still_committed(&sb, &mut rec, 2, SkipReason::DestinationExists);
    assert_eq!(fs::read(sb.path(DIR_OBJ)).unwrap(), b"new file");

    // An empty folder, and a link that points nowhere, are something too.
    fs::remove_file(sb.path(DIR_OBJ)).unwrap();
    fs::create_dir(sb.path(DIR_OBJ)).unwrap();
    fs::remove_dir(sb.path(FILE_OBJ)).unwrap();
    symlink("nowhere", sb.path(FILE_OBJ)).unwrap();
    still_committed(&sb, &mut rec, 1, SkipReason::DestinationExists);
    still_committed(&sb, &mut rec, 2, SkipReason::DestinationExists);
    assert_eq!(
        fs::read_link(sb.path(FILE_OBJ)).unwrap(),
        Path::new("nowhere")
    );

    // Once the place is free, the same items go back.
    fs::remove_dir(sb.path(DIR_OBJ)).unwrap();
    fs::remove_file(sb.path(FILE_OBJ)).unwrap();
    assert_eq!(
        done(rec.restore(&sb.permit, item(1), job(5))).state,
        EntryState::Restored
    );
    assert_eq!(
        done(rec.restore(&sb.permit, item(2), job(5))).state,
        EntryState::Restored
    );
    assert_eq!(fs::read(sb.path(FILE_OBJ)).unwrap(), b"settings");
    assert!(sb.path(DIR_OBJ).join("sub/deeper").is_dir());
}

#[test]
fn a_destination_that_appears_at_the_last_moment_is_not_replaced() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"settings");
    let origin = sb.path(FILE_OBJ);
    let script = Arc::new(Script::new().on(FailPoint::AfterRestoreIntent, move || {
        fs::write(&origin, b"written by the app that came back").unwrap();
    }));
    let mut rec = sb.open_with(&script);
    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    assert_eq!(
        rec.restore(&sb.permit, item(1), job(5)),
        Ok(ItemOutcome::Skipped(SkipReason::DestinationExists))
    );
    assert_eq!(
        fs::read(sb.path(FILE_OBJ)).unwrap(),
        b"written by the app that came back"
    );
    assert_eq!(fs::read(sb.path(&sb.object(1))).unwrap(), b"settings");
    // The intent was written, so the journal says that the item stayed.
    assert_eq!(sb.journal_states()[3..], ["restore-intended", "committed"]);
    assert_eq!(rec.state(item(1)), Some(EntryState::Committed));
    // Later, with the place free, it goes back.
    fs::remove_file(sb.path(FILE_OBJ)).unwrap();
    assert_eq!(
        done(rec.restore(&sb.permit, item(1), job(6))).state,
        EntryState::Restored
    );
    assert_eq!(fs::read(sb.path(FILE_OBJ)).unwrap(), b"settings");
}

#[test]
fn the_folder_it_was_in_must_still_be_there() {
    let sb = sandbox();
    let mut rec = two_items(&sb);
    fs::remove_dir(sb.path("home/Library/Caches")).unwrap();
    fs::remove_dir(sb.path("home/Library/Preferences")).unwrap();
    still_committed(&sb, &mut rec, 1, SkipReason::ParentMissing);
    still_committed(&sb, &mut rec, 2, SkipReason::ParentMissing);
    // Nothing was made to put it in.
    assert!(!sb.present("home/Library/Caches"));

    // A file where the folder was.
    sb.file("home/Library/Caches", b"file");
    still_committed(&sb, &mut rec, 1, SkipReason::ParentMissing);
    // Two levels gone.
    fs::remove_file(sb.path("home/Library/Caches")).unwrap();
    fs::remove_dir_all(sb.path("home/Library")).unwrap();
    still_committed(&sb, &mut rec, 1, SkipReason::ParentMissing);

    // Made again by hand, it is accepted.
    fs::create_dir_all(sb.path("home/Library/Caches")).unwrap();
    assert_eq!(
        done(rec.restore(&sb.permit, item(1), job(5))).state,
        EntryState::Restored
    );
}

#[test]
fn a_link_on_the_way_back_is_refused() {
    let sb = sandbox();
    let mut rec = two_items(&sb);
    // The folder it was in is now a link to a folder outside.
    fs::remove_dir(sb.path("home/Library/Caches")).unwrap();
    symlink(sb.outside(), sb.path("home/Library/Caches")).unwrap();
    still_committed(&sb, &mut rec, 1, SkipReason::SymlinkInPath);
    // A link higher up.
    fs::rename(sb.path("home/Library"), sb.path("home/Library.real")).unwrap();
    symlink(sb.path("home/Library.real"), sb.path("home/Library")).unwrap();
    still_committed(&sb, &mut rec, 2, SkipReason::SymlinkInPath);
    assert!(!sb.present("home/Library.real/Preferences/com.example.notes.plist"));
    sb.outside_is_untouched();
}

#[test]
fn an_object_that_is_gone_or_swapped_in_the_recovery_folder_is_not_restored() {
    let sb = sandbox();
    let mut rec = two_items(&sb);
    // Swapped for something else, or gone.
    fs::remove_file(sb.path(&sb.object(2))).unwrap();
    let lines = sb.journal_lines();
    assert_eq!(
        rec.restore(&sb.permit, item(2), job(5)),
        Ok(ItemOutcome::Skipped(SkipReason::Missing))
    );
    symlink(sb.outside().join("secret.txt"), sb.path(&sb.object(2))).unwrap();
    assert_eq!(
        rec.restore(&sb.permit, item(2), job(5)),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert_eq!(sb.journal_lines(), lines);
    assert!(!sb.present(FILE_OBJ));
    sb.outside_is_untouched();
}

#[test]
fn an_item_at_the_top_of_the_root_goes_back_there() {
    let sb = sandbox();
    sb.file("top.txt", b"top");
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, "top.txt")));
    assert_eq!(
        done(rec.restore(&sb.permit, item(1), job(5))).state,
        EntryState::Restored
    );
    assert_eq!(fs::read(sb.path("top.txt")).unwrap(), b"top");
}

#[test]
fn a_name_that_differs_only_in_case_blocks_a_restore_where_case_is_ignored() {
    let sb = sandbox();
    fs::write(sb.path("home/CaseProbe"), b"").unwrap();
    if !sb.present("home/caseprobe") {
        eprintln!(
            "this file system tells letter case apart: the case-only restore test did not run"
        );
        return;
    }
    sb.file(FILE_OBJ, b"settings");
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    sb.file(
        "home/Library/Preferences/COM.EXAMPLE.NOTES.PLIST",
        b"another app's",
    );
    still_committed(&sb, &mut rec, 1, SkipReason::DestinationExists);
    assert_eq!(
        fs::read(sb.path("home/Library/Preferences/COM.EXAMPLE.NOTES.PLIST")).unwrap(),
        b"another app's"
    );
    println!("the case-only restore test ran");
}

/// A file browser writes its own file into a folder it shows. The item must still come back.
#[test]
fn content_that_changed_in_the_recovery_folder_is_restored_and_reported() {
    let sb = sandbox();
    let mut rec = two_items(&sb);
    fs::write(sb.path(&sb.object(1)).join(".DS_Store"), b"finder").unwrap();
    fs::write(sb.path(&sb.object(2)), b"written to").unwrap();

    for (n, path) in [(1, DIR_OBJ), (2, FILE_OBJ)] {
        let outcome = rec.restore(&sb.permit, item(n), job(1));
        let Ok(ItemOutcome::RestoredChanged(back)) = outcome else {
            panic!("{n}: {outcome:?}");
        };
        assert_eq!(back.state, EntryState::Restored);
        assert_eq!(back.original, rel(path));
    }
    assert_eq!(
        fs::read(sb.path(DIR_OBJ).join(".DS_Store")).unwrap(),
        b"finder"
    );
    assert_eq!(
        fs::read(sb.path(DIR_OBJ).join("sub/b.bin")).unwrap(),
        b"bravo bravo"
    );
    assert_eq!(fs::read(sb.path(FILE_OBJ)).unwrap(), b"written to");
    assert!(sb.items_names().is_empty());
    assert!(rec.items().unwrap().is_empty());
    sb.outside_is_untouched();
}

#[test]
fn another_object_in_the_item_folder_is_never_restored() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, DIR_OBJ)));
    fs::rename(sb.path(&sb.object(1)), sb.path("home/moved-out")).unwrap();
    // Nothing is there.
    assert_eq!(
        rec.restore(&sb.permit, item(1), job(1)),
        Ok(ItemOutcome::Skipped(SkipReason::Missing))
    );
    // Another folder is there, then a file, then a link to the real one.
    fs::create_dir(sb.path(&sb.object(1))).unwrap();
    assert_eq!(
        rec.restore(&sb.permit, item(1), job(1)),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    fs::remove_dir(sb.path(&sb.object(1))).unwrap();
    symlink(sb.path("home/moved-out"), sb.path(&sb.object(1))).unwrap();
    assert_eq!(
        rec.restore(&sb.permit, item(1), job(1)),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert!(!sb.present(DIR_OBJ));
    assert_eq!(rec.state(item(1)), Some(EntryState::Committed));
    assert_eq!(sb.journal_states(), ["intended", "moved", "committed"]);
}
