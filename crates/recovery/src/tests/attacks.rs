//! What another program could do to trick a move, and what must happen then: nothing outside
//! the sandbox is touched, nothing is followed, nothing is replaced.

use super::*;
use spidercleaner_core::SkipReason;
use spidercleaner_fsops::FsError;

#[test]
fn the_object_is_swapped_for_a_link_after_the_review() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    let (from, aside, outside) = (sb.path(DIR_OBJ), sb.path("home/aside"), sb.outside());
    // After the intent is written and before the rename.
    let script = Arc::new(Script::new().on(FailPoint::AfterManifest, move || {
        fs::rename(&from, &aside).unwrap();
        symlink(&outside, &from).unwrap();
    }));
    let mut rec = sb.open_with(&script);
    assert_eq!(
        rec.quarantine(&sb.permit, &req),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    // The link was not moved and not followed, and the real folder is where the swap put it.
    assert_eq!(fs::read_link(sb.path(DIR_OBJ)).unwrap(), sb.outside());
    assert_eq!(sb.id("home/aside"), req.expect.identity);
    assert_eq!(sb.journal_states(), ["intended", "skipped"]);
    assert_eq!(rec.reason(item(1)), Some(SkipReason::Stale));
    assert!(sb.items_names().is_empty());
    sb.outside_is_untouched();
}

#[test]
fn the_object_is_swapped_for_another_folder_after_the_review() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    let (from, aside) = (sb.path(DIR_OBJ), sb.path("home/aside"));
    let script = Arc::new(Script::new().on(FailPoint::AfterIntent, move || {
        fs::rename(&from, &aside).unwrap();
        fs::create_dir(&from).unwrap();
        fs::write(from.join("precious.txt"), b"not reviewed").unwrap();
    }));
    let mut rec = sb.open_with(&script);
    assert_eq!(
        rec.quarantine(&sb.permit, &req),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert_eq!(
        fs::read(sb.path(DIR_OBJ).join("precious.txt")).unwrap(),
        b"not reviewed"
    );
    assert!(sb.items_names().is_empty());
}

#[test]
fn something_is_added_between_the_review_and_the_move() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    let added = sb.path(DIR_OBJ).join("sub/late.txt");
    let script = Arc::new(Script::new().on(FailPoint::AfterManifest, move || {
        fs::write(&added, b"written after the review").unwrap();
    }));
    let mut rec = sb.open_with(&script);
    assert_eq!(
        rec.quarantine(&sb.permit, &req),
        Ok(ItemOutcome::RolledBack(SkipReason::ChangedDuringMove))
    );
    // Back where it was, the same folder, with the late file in it.
    assert_eq!(sb.id(DIR_OBJ), req.expect.identity);
    assert_eq!(
        fs::read(sb.path(DIR_OBJ).join("sub/late.txt")).unwrap(),
        b"written after the review"
    );
    assert_eq!(sb.journal_states(), ["intended", "moved", "rolled-back"]);
    assert_eq!(rec.state(item(1)), Some(EntryState::RolledBack));
    assert_eq!(rec.reason(item(1)), Some(SkipReason::ChangedDuringMove));
    assert!(sb.items_names().is_empty());
    assert!(rec.items().unwrap().is_empty());
    assert_eq!(
        script.seen(),
        [
            FailPoint::AfterIntent,
            FailPoint::AfterManifest,
            FailPoint::AfterRename,
            FailPoint::AfterMovedRecord,
            FailPoint::AfterVerify,
            FailPoint::AfterRollbackRename
        ]
    );
    sb.outside_is_untouched();
}

#[test]
fn a_file_that_changes_between_the_review_and_the_move_goes_back() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"reviewed");
    let req = sb.request(1, FILE_OBJ);
    let path = sb.path(FILE_OBJ);
    let script = Arc::new(Script::new().on(FailPoint::AfterIntent, move || {
        fs::write(&path, b"changed and longer").unwrap();
    }));
    let mut rec = sb.open_with(&script);
    assert_eq!(
        rec.quarantine(&sb.permit, &req),
        Ok(ItemOutcome::RolledBack(SkipReason::ChangedDuringMove))
    );
    assert_eq!(fs::read(sb.path(FILE_OBJ)).unwrap(), b"changed and longer");
    assert!(sb.items_names().is_empty());
}

#[test]
fn a_changed_object_that_cannot_go_back_stays_and_needs_attention() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    let (origin, added) = (sb.path(DIR_OBJ), sb.path(DIR_OBJ).join("late.txt"));
    let script = Arc::new(
        Script::new()
            .on(FailPoint::AfterManifest, move || {
                fs::write(&added, b"late").unwrap();
            })
            // After the move, something new takes the old name.
            .on(FailPoint::AfterVerify, move || {
                fs::write(&origin, b"squatter").unwrap();
            }),
    );
    let mut rec = sb.open_with(&script);
    let left = done(rec.quarantine(&sb.permit, &req));
    assert_eq!(left.state, EntryState::NeedsAttention);
    // Nothing was replaced and nothing was lost.
    assert_eq!(fs::read(sb.path(DIR_OBJ)).unwrap(), b"squatter");
    assert_eq!(sb.id(&sb.object(1)), req.expect.identity);
    assert_eq!(
        fs::read(sb.path(&sb.object(1)).join("late.txt")).unwrap(),
        b"late"
    );
    assert_eq!(
        sb.journal_states(),
        ["intended", "moved", "needs-attention"]
    );

    // Its place is taken, so it cannot go back, and looking again does not make it whole.
    assert_eq!(
        rec.restore(&sb.permit, item(1), job(1)),
        Ok(ItemOutcome::Skipped(SkipReason::DestinationExists))
    );
    assert_eq!(
        rec.recheck(&sb.permit, item(1)),
        Ok(EntryState::NeedsAttention)
    );
    let report = rec.reconcile(&sb.permit).unwrap();
    assert!(report.changed.is_empty());
    assert_eq!(report.needs_attention, [item(1)]);
    assert_eq!(rec.items().unwrap().len(), 1);
    // A purge of the usual kind does not take it: it is not what was reviewed.
    assert_eq!(
        purge(&mut rec, &sb, 1, 2),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert_eq!(rec.state(item(1)), Some(EntryState::NeedsAttention));
    assert_eq!(fs::read(sb.path(DIR_OBJ)).unwrap(), b"squatter");

    // When its place is free again it goes back, with what was added to it, and says so.
    fs::remove_file(sb.path(DIR_OBJ)).unwrap();
    let outcome = rec.restore(&sb.permit, item(1), job(3));
    assert!(
        matches!(&outcome, Ok(ItemOutcome::RestoredChanged(back)) if back.state == EntryState::Restored),
        "{outcome:?}"
    );
    assert_eq!(sb.id(DIR_OBJ), req.expect.identity);
    assert_eq!(
        fs::read(sb.path(DIR_OBJ).join("late.txt")).unwrap(),
        b"late"
    );
    assert!(sb.items_names().is_empty());
    assert_eq!(
        sb.journal_states()[2..],
        ["needs-attention", "restore-intended", "restored"]
    );
    sb.outside_is_untouched();
}

#[test]
fn an_item_that_needs_attention_is_purged_only_as_changed_content() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    let (origin, added) = (sb.path(DIR_OBJ), sb.path(DIR_OBJ).join("late.txt"));
    let script = Arc::new(
        Script::new()
            .on(FailPoint::AfterManifest, move || {
                fs::write(&added, b"late").unwrap();
            })
            .on(FailPoint::AfterVerify, move || {
                fs::write(&origin, b"squatter").unwrap();
            }),
    );
    let mut rec = sb.open_with(&script);
    assert_eq!(
        done(rec.quarantine(&sb.permit, &req)).state,
        EntryState::NeedsAttention
    );
    assert_eq!(
        purge(&mut rec, &sb, 1, 2),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    // The second kind of purge names what is there now, and deletes exactly that.
    assert_eq!(
        done(purge_changed(&mut rec, &sb, 1, 2)).state,
        EntryState::Purged
    );
    assert!(sb.items_names().is_empty());
    assert_eq!(fs::read(sb.path(DIR_OBJ)).unwrap(), b"squatter");
    sb.outside_is_untouched();
}

#[test]
fn the_item_folder_name_is_taken_by_a_link_to_outside() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    let mut rec = sb.open();
    symlink(sb.outside(), sb.path(&sb.item_dir(1))).unwrap();
    assert_eq!(
        rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)),
        Ok(ItemOutcome::Skipped(SkipReason::DestinationExists))
    );
    assert!(sb.present(FILE_OBJ));
    assert_eq!(
        fs::read_link(sb.path(&sb.item_dir(1))).unwrap(),
        sb.outside()
    );
    sb.outside_is_untouched();
}

#[test]
fn the_items_folder_is_swapped_for_a_link_to_outside() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    let mut rec = sb.open();
    fs::remove_dir(sb.path(REC).join("items")).unwrap();
    symlink(sb.outside(), sb.path(REC).join("items")).unwrap();
    assert_eq!(
        rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)),
        Ok(ItemOutcome::Skipped(SkipReason::SymlinkInPath))
    );
    assert!(sb.present(FILE_OBJ));
    assert_eq!(sb.journal_states(), ["intended", "skipped"]);
    sb.outside_is_untouched();
    // Opening again does not accept it either.
    drop(rec);
    assert_eq!(sb.try_open().unwrap_err(), RecoveryError::NotRecoveryDir);
    sb.outside_is_untouched();
}

#[test]
fn a_recovery_folder_that_is_a_link_or_not_ours_is_refused() {
    let sb = sandbox();
    // A link to a folder outside.
    symlink(sb.outside(), sb.path(REC)).unwrap();
    assert_eq!(sb.try_open().unwrap_err(), RecoveryError::NotRecoveryDir);
    sb.outside_is_untouched();
    remove_link(&sb.path(REC)).unwrap();

    // A file.
    sb.file(REC, b"file");
    assert_eq!(sb.try_open().unwrap_err(), RecoveryError::NotRecoveryDir);
    fs::remove_file(sb.path(REC)).unwrap();

    // A folder with something in it and no marker.
    fs::create_dir(sb.path(REC)).unwrap();
    sb.file(&format!("{REC}/photo.jpg"), b"someone's");
    assert_eq!(sb.try_open().unwrap_err(), RecoveryError::NotRecoveryDir);
    assert_eq!(
        fs::read_dir(sb.path(REC)).unwrap().count(),
        1,
        "nothing was written into a folder that is not ours"
    );

    // A marker that says something else.
    sb.file(
        &format!("{REC}/.spidercleaner-recovery"),
        b"spidercleaner-recovery v2\n",
    );
    assert_eq!(sb.try_open().unwrap_err(), RecoveryError::NotRecoveryDir);
    assert_eq!(fs::read_dir(sb.path(REC)).unwrap().count(), 2);

    // A link on the way to it.
    fs::remove_dir_all(sb.path(REC)).unwrap();
    fs::rename(sb.path("data"), sb.path("data.real")).unwrap();
    symlink(sb.path("data.real"), sb.path("data")).unwrap();
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::Fs(FsError::SymlinkInPath)
    );
    assert!(!sb.present("data.real/recovery"));

    // The root itself, or a path too deep to hold items.
    let open_at = |dir: &RelPath| {
        Recovery::open(
            sb.root.clone(),
            &sb.permit,
            dir,
            sb.clock.clone(),
            Arc::new(NoFailpoints),
        )
        .unwrap_err()
    };
    assert_eq!(open_at(&RelPath::root()), RecoveryError::NotRecoveryDir);
    let deep = RelPath::new(vec!["d"; RelPath::MAX_COMPONENTS - 2]).unwrap();
    assert_eq!(open_at(&deep), RecoveryError::NotRecoveryDir);
    // The folder it should be made in is not there.
    assert_eq!(
        open_at(&rel("nowhere/recovery")),
        RecoveryError::Fs(FsError::NotFound)
    );
}

#[test]
fn an_empty_folder_becomes_a_recovery_folder() {
    let sb = sandbox();
    fs::create_dir(sb.path(REC)).unwrap();
    let rec = sb.open();
    assert_eq!(
        fs::read_to_string(sb.path(REC).join(".spidercleaner-recovery")).unwrap(),
        "spidercleaner-recovery v1\n"
    );
    assert!(sb.path(REC).join("items").is_dir());
    drop(rec);
    // A start that stopped before `items/` was made is finished by the next one.
    fs::remove_dir(sb.path(REC).join("items")).unwrap();
    sb.open();
    assert!(sb.path(REC).join("items").is_dir());
}

/// A crash or a power cut while the marker of a new recovery folder is written leaves the
/// marker empty or cut off. The next start finishes it. Before, the folder was refused for
/// ever, because it was neither empty nor marked.
#[test]
fn a_marker_cut_off_by_a_crash_is_finished_by_the_next_start() {
    for torn in ["", "spider", "spidercleaner-recovery v1"] {
        let sb = sandbox();
        fs::create_dir(sb.path(REC)).unwrap();
        let marker = sb.path(REC).join(".spidercleaner-recovery");
        fs::write(&marker, torn).unwrap();
        let mut rec = sb.open();
        assert_eq!(
            fs::read_to_string(&marker).unwrap(),
            "spidercleaner-recovery v1\n",
            "after {torn:?}"
        );
        // And it is a working recovery folder.
        sb.file(FILE_OBJ, b"settings");
        committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    }
}

/// Only a marker that begins as ours does, alone in its folder, is finished. Everything else
/// is refused as before and stays byte for byte.
#[test]
fn a_marker_that_is_not_a_cut_off_one_of_ours_is_never_written_to() {
    let refused = |sb: &Sb, marker: &Path, content: &[u8]| {
        assert_eq!(sb.try_open().unwrap_err(), RecoveryError::NotRecoveryDir);
        assert_eq!(fs::read(marker).unwrap(), content);
        assert!(!sb.path(REC).join("items").exists());
    };
    // Other words, also words that only come close.
    for other in [
        "something else\n",
        "spidercleaner-recovery v2\n",
        "Spider",
        "\n",
    ] {
        let sb = sandbox();
        fs::create_dir(sb.path(REC)).unwrap();
        let marker = sb.path(REC).join(".spidercleaner-recovery");
        fs::write(&marker, other).unwrap();
        refused(&sb, &marker, other.as_bytes());
    }
    // A cut-off marker next to anything else: the folder holds something of someone.
    let sb = sandbox();
    fs::create_dir(sb.path(REC)).unwrap();
    let marker = sb.path(REC).join(".spidercleaner-recovery");
    fs::write(&marker, "spider").unwrap();
    fs::write(sb.path(REC).join("notes.txt"), b"mine").unwrap();
    refused(&sb, &marker, b"spider");
    assert_eq!(fs::read(sb.path(REC).join("notes.txt")).unwrap(), b"mine");
    // A marker that is a link is not written through, even to a cut-off file.
    let sb = sandbox();
    fs::create_dir(sb.path(REC)).unwrap();
    let target = sb.outside().join("torn");
    fs::write(&target, "spider").unwrap();
    symlink(&target, sb.path(REC).join(".spidercleaner-recovery")).unwrap();
    assert!(sb.try_open().is_err());
    assert_eq!(fs::read(&target).unwrap(), b"spider");
    fs::remove_file(&target).unwrap();
}

#[test]
fn a_journal_that_is_a_link_is_not_written_through() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    drop(sb.open());
    fs::write(sb.outside().join("secret.txt"), b"do not touch").unwrap();
    symlink(sb.outside().join("secret.txt"), sb.journal()).unwrap();
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::Fs(FsError::SymlinkInPath)
    );
    sb.outside_is_untouched();
}

#[test]
fn the_journal_is_swapped_for_a_link_while_open() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    let mut rec = sb.open();
    symlink(sb.outside().join("secret.txt"), sb.journal()).unwrap();
    // The intent cannot be written, so nothing moves.
    let failed = RecoveryError::JournalWrite(FsError::SymlinkInPath);
    assert_eq!(
        rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)),
        Err(failed)
    );
    assert!(sb.present(FILE_OBJ));
    assert!(sb.items_names().is_empty());
    sb.outside_is_untouched();
    // After a failed journal write this value does nothing more.
    fs::remove_file(sb.journal()).unwrap();
    assert_eq!(
        rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)),
        Err(failed)
    );
    assert_eq!(rec.reconcile(&sb.permit), Err(failed));
    assert_eq!(rec.items(), Err(failed));
    // A new one works.
    drop(rec);
    committed(sb.open().quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
}

#[test]
fn links_inside_a_purged_folder_are_removed_as_links() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, DIR_OBJ)));
    // One more link, added inside the recovery folder, to a folder with content.
    fs::create_dir(sb.outside().join("album")).unwrap();
    fs::write(sb.outside().join("album/photo.jpg"), b"photo").unwrap();
    symlink(
        sb.outside().join("album"),
        sb.path(&sb.object(1)).join("sub/album"),
    )
    .unwrap();
    // The folder is not what was moved in any more, so only the second kind of purge takes it.
    assert_eq!(
        purge(&mut rec, &sb, 1, 1),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert_eq!(
        done(purge_changed(&mut rec, &sb, 1, 1)).state,
        EntryState::Purged
    );
    assert_eq!(
        fs::read(sb.outside().join("album/photo.jpg")).unwrap(),
        b"photo"
    );
    assert_eq!(
        fs::read(sb.outside().join("secret.txt")).unwrap(),
        b"do not touch"
    );
    assert!(sb.items_names().is_empty());
}

/// A real-roots permit exists only in a release build, so this runs with `cargo test --release`.
#[cfg(not(debug_assertions))]
#[test]
fn a_sandbox_refuses_a_real_roots_permit() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    let real = BuildSafety::current(spidercleaner_core::RELEASE_IDENTIFIER)
        .real_roots_permit()
        .unwrap();
    let mismatch = RecoveryError::Fs(FsError::PermitMismatch);
    let open = Recovery::open(
        sb.root.clone(),
        &real,
        &rel(REC),
        sb.clock.clone(),
        Arc::new(NoFailpoints),
    );
    assert_eq!(open.unwrap_err(), mismatch);
    assert!(!sb.present(REC));

    let mut rec = sb.open();
    let req = sb.request(1, FILE_OBJ);
    assert_eq!(rec.quarantine(&real, &req), Err(mismatch));
    assert_eq!(rec.reconcile(&real), Err(mismatch));
    committed(rec.quarantine(&sb.permit, &req));
    assert_eq!(rec.restore(&real, item(1), job(1)), Err(mismatch));
    assert_eq!(
        rec.purge(&real, item(1), job(1), &PurgeContent::AsRecorded),
        Err(mismatch)
    );
    assert_eq!(rec.recheck(&real, item(1)), Err(mismatch));
    assert_eq!(rec.adopt_orphan(&real, item(2)).unwrap_err(), mismatch);
    assert_eq!(rec.state(item(1)), Some(EntryState::Committed));
}

/// A debug build has no way to get a real-roots permit at all.
#[cfg(debug_assertions)]
#[test]
fn a_debug_build_gets_no_real_roots_permit() {
    for identifier in [spidercleaner_core::RELEASE_IDENTIFIER, DEV_IDENTIFIER] {
        assert!(
            BuildSafety::current(identifier)
                .real_roots_permit()
                .is_err()
        );
    }
}

#[test]
fn a_hard_link_made_between_the_review_and_the_move_sends_the_folder_back() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    let (inside, second_name) = (
        sb.path(DIR_OBJ).join("sub/b.bin"),
        sb.path("home/second-name"),
    );
    // The content of the folder reads the same afterwards. Only the link count tells.
    let script = Arc::new(Script::new().on(FailPoint::AfterManifest, move || {
        fs::hard_link(&inside, &second_name).unwrap();
    }));
    let mut rec = sb.open_with(&script);
    assert_eq!(
        rec.quarantine(&sb.permit, &req),
        Ok(ItemOutcome::RolledBack(SkipReason::ChangedDuringMove))
    );
    assert_eq!(sb.id(DIR_OBJ), req.expect.identity);
    assert!(sb.items_names().is_empty());
}

/// On Windows the folder above the recovery folder cannot get another name while the program
/// holds the recovery folder open: Windows itself refuses. So the question of the test below
/// does not come up there.
#[cfg(windows)]
#[test]
fn a_folder_above_the_open_recovery_folder_cannot_be_renamed() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    assert!(fs::rename(sb.path("data"), sb.path("renamed")).is_err());
    assert!(fs::rename(sb.path(REC), sb.path("data/renamed")).is_err());
    assert!(sb.present(&sb.object(1)));
}

#[cfg(unix)]
#[test]
fn the_recovery_folder_is_known_by_what_it_is_not_by_its_name() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    // The folder above it gets another name while the program runs.
    fs::rename(sb.path("data"), sb.path("renamed")).unwrap();
    let inside = format!("renamed/recovery/items/{}/object", item(1));
    let req = sb.request(2, &inside);
    assert_eq!(
        rec.quarantine(&sb.permit, &req),
        Ok(ItemOutcome::Skipped(SkipReason::InsideRecovery))
    );
    let journal = sb.request(3, "renamed/recovery/journal.jsonl");
    assert_eq!(
        rec.quarantine(&sb.permit, &journal),
        Ok(ItemOutcome::Skipped(SkipReason::InsideRecovery))
    );
    assert!(sb.present(&inside));
    assert_eq!(
        fs::read_to_string(sb.path("renamed/recovery/journal.jsonl"))
            .unwrap()
            .lines()
            .count(),
        3
    );
}

/// Two races in a row. Another object is put under the source name between the check and the
/// rename, so the rename takes the wrong one. Then the name is taken again before the wrong one
/// can be put back. The object that was never reviewed is now in the item folder. It must stay
/// there, and a person must be told.
/// On Windows the first of the two races already ends differently: the object is checked
/// through the handle that is renamed, so the foreign object never moves and nothing has to
/// be put back.
#[cfg(windows)]
#[test]
fn a_foreign_object_under_the_source_name_is_never_moved() {
    use spidercleaner_fsops::test_hooks::{self as hooks, Point};
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    let (from, aside) = (sb.path(DIR_OBJ), sb.path("home/aside"));
    hooks::set(Point::BeforeRename, move || {
        fs::rename(&from, &aside).unwrap();
        fs::create_dir(&from).unwrap();
        fs::write(from.join("precious.txt"), b"not reviewed").unwrap();
    });
    let mut rec = sb.open();
    assert_eq!(
        rec.quarantine(&sb.permit, &req),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert!(!hooks::pending());
    assert_eq!(
        fs::read(sb.path(DIR_OBJ).join("precious.txt")).unwrap(),
        b"not reviewed"
    );
    assert_eq!(sb.id("home/aside"), req.expect.identity);
    assert!(sb.items_names().is_empty());
    assert_eq!(rec.state(item(1)), Some(EntryState::Skipped));
}

#[cfg(unix)]
#[test]
fn a_foreign_object_that_cannot_be_put_back_is_kept_and_reported() {
    use spidercleaner_fsops::test_hooks::{self as hooks, Point};
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    let (from, aside) = (sb.path(DIR_OBJ), sb.path("home/aside"));
    let again = from.clone();
    hooks::set(Point::BeforeRename, move || {
        fs::rename(&from, &aside).unwrap();
        fs::create_dir(&from).unwrap();
        fs::write(from.join("precious.txt"), b"not reviewed").unwrap();
    });
    hooks::set(Point::BeforeRenameBack, move || {
        fs::create_dir(&again).unwrap();
    });
    let mut rec = sb.open();
    assert_eq!(
        rec.quarantine(&sb.permit, &req),
        Err(RecoveryError::Fs(FsError::Io {
            op: "rename_back",
            kind: std::io::ErrorKind::AlreadyExists
        }))
    );
    assert!(!hooks::pending());

    // Nothing was deleted: the foreign folder is in the item folder, next to the manifest.
    let precious = sb.path(&sb.object(1)).join("precious.txt");
    assert_eq!(fs::read(&precious).unwrap(), b"not reviewed");
    assert!(sb.present(&format!("{}/manifest.json", sb.item_dir(1))));
    assert_eq!(sb.journal_states(), ["intended", "needs-attention"]);
    assert_eq!(rec.state(item(1)), Some(EntryState::NeedsAttention));
    // The reviewed folder is where the other program put it.
    assert_eq!(sb.id("home/aside"), req.expect.identity);
    drop(rec);

    // The next start leaves it alone too.
    let mut rec = sb.open();
    let report = rec.reconcile(&sb.permit).unwrap();
    assert!(report.changed.is_empty());
    assert_eq!(report.needs_attention, [item(1)]);
    assert!(report.orphans.is_empty());
    assert_eq!(fs::read(&precious).unwrap(), b"not reviewed");
    // It is not the object that was moved in: no restore, and no purge of the usual kind.
    assert_eq!(
        rec.restore(&sb.permit, item(1), job(2)),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert_eq!(
        purge(&mut rec, &sb, 1, 2),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert_eq!(fs::read(&precious).unwrap(), b"not reviewed");
    assert_eq!(sb.journal_states(), ["intended", "needs-attention"]);
    sb.outside_is_untouched();
}

#[test]
fn an_item_folder_is_never_removed_with_something_in_it() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    sb.tree(DIR_OBJ);
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    committed(rec.quarantine(&sb.permit, &sb.request(2, DIR_OBJ)));
    // Something that is not ours gets into both item folders.
    for n in [1, 2] {
        fs::create_dir(sb.path(&sb.item_dir(n)).join("stray")).unwrap();
        fs::write(sb.path(&sb.item_dir(n)).join("stray/note.txt"), b"keep me").unwrap();
    }
    // A restore takes the object back and the manifest stays with the stray folder.
    assert_eq!(
        done(rec.restore(&sb.permit, item(1), job(1))).state,
        EntryState::Restored
    );
    // A purge deletes the object, and only the object.
    assert_eq!(done(purge(&mut rec, &sb, 2, 1)).state, EntryState::Purged);
    assert!(!sb.present(&sb.object(2)));
    for n in [1, 2] {
        assert_eq!(
            fs::read(sb.path(&sb.item_dir(n)).join("stray/note.txt")).unwrap(),
            b"keep me",
            "{n}"
        );
        assert!(
            sb.present(&format!("{}/manifest.json", sb.item_dir(n))),
            "{n}"
        );
    }
    // They are listed and left alone, every time.
    for _ in 0..2 {
        let report = rec.reconcile(&sb.permit).unwrap();
        assert_eq!(report.orphans, [item(1).to_string(), item(2).to_string()]);
    }
    assert_eq!(sb.items_names().len(), 2);
}

#[test]
fn a_purge_looks_at_the_object_it_deletes() {
    let sb = sandbox();
    sb.tree(DIR_OBJ);
    sb.file(FILE_OBJ, b"x");
    let mut rec = sb.open();
    let recorded = committed(rec.quarantine(&sb.permit, &sb.request(1, DIR_OBJ))).fingerprint;
    committed(rec.quarantine(&sb.permit, &sb.request(2, FILE_OBJ)));
    let lines = sb.journal_lines().len();

    // The reviewed folder is taken out and another one is put under its name.
    fs::rename(sb.path(&sb.object(1)), sb.path("home/moved-out")).unwrap();
    fs::create_dir(sb.path(&sb.object(1))).unwrap();
    fs::write(sb.path(&sb.object(1)).join("other.txt"), b"other").unwrap();
    // The file of item 2 is written to.
    fs::write(sb.path(&sb.object(2)), b"changed content").unwrap();

    for n in [1, 2] {
        assert_eq!(
            purge(&mut rec, &sb, n, 1),
            Ok(ItemOutcome::Skipped(SkipReason::Stale)),
            "{n}"
        );
        assert_eq!(rec.state(item(n)), Some(EntryState::Committed));
    }
    // A plan that says "changed" but describes something else than what is there.
    let not_this = PurgeContent::Changed {
        found: Some(recorded),
    };
    let nothing = PurgeContent::Changed { found: None };
    for content in [&not_this, &nothing] {
        assert_eq!(
            rec.purge(&sb.permit, item(1), job(1), content),
            Ok(ItemOutcome::Skipped(SkipReason::Stale))
        );
    }
    assert!(sb.path(&sb.object(1)).join("other.txt").is_file());
    assert_eq!(
        fs::read(sb.path(&sb.object(2))).unwrap(),
        b"changed content"
    );
    // Nothing was announced, so nothing has to be reconciled.
    assert_eq!(sb.journal_lines().len(), lines);

    // Described as it is, after the user was told that it differs, it goes.
    let content = found_now(&sb, 1);
    fs::write(
        sb.path(&sb.object(1)).join("later.txt"),
        b"added after the plan",
    )
    .unwrap();
    assert_eq!(
        rec.purge(&sb.permit, item(1), job(2), &content),
        Ok(ItemOutcome::Skipped(SkipReason::Stale))
    );
    assert_eq!(
        done(purge_changed(&mut rec, &sb, 1, 2)).state,
        EntryState::Purged
    );
    assert_eq!(
        done(purge_changed(&mut rec, &sb, 2, 2)).state,
        EntryState::Purged
    );
    assert!(sb.items_names().is_empty());
    // What was taken out of the recovery folder by hand is not touched.
    assert!(sb.path("home/moved-out/sub/b.bin").is_file());
    sb.outside_is_untouched();
}
