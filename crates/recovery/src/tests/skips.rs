//! Every reason to leave one object where it is. A skip changes nothing and writes nothing,
//! unless it is found only after the intent was written.

use super::*;
use spidercleaner_core::{SkipReason, TreeSummary};

/// The object is skipped before anything is written: no journal line, no item folder.
fn skipped_untouched(sb: &Sb, rec: &mut Recovery, req: &QuarantineRequest, why: SkipReason) {
    let lines = sb.journal_lines();
    assert_eq!(
        rec.quarantine(&sb.permit, req),
        Ok(ItemOutcome::Skipped(why)),
        "{}",
        req.path
    );
    assert_eq!(sb.journal_lines(), lines);
    assert!(sb.items_names().is_empty());
    assert_eq!(rec.state(req.item), None);
}

#[test]
fn an_object_that_is_gone_is_missing() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    let req = sb.request(1, FILE_OBJ);
    fs::remove_file(sb.path(FILE_OBJ)).unwrap();
    let mut rec = sb.open();
    skipped_untouched(&sb, &mut rec, &req, SkipReason::Missing);
    // Also when the folder it was in is gone.
    fs::remove_dir(sb.path("home/Library/Preferences")).unwrap();
    skipped_untouched(&sb, &mut rec, &req, SkipReason::Missing);
}

#[test]
fn a_changed_file_is_stale() {
    let sb = sandbox();
    let mut rec = sb.open();
    // Other content of another size.
    sb.file(FILE_OBJ, b"one");
    let req = sb.request(1, FILE_OBJ);
    sb.file(FILE_OBJ, b"other");
    skipped_untouched(&sb, &mut rec, &req, SkipReason::Stale);
    assert_eq!(fs::read(sb.path(FILE_OBJ)).unwrap(), b"other");

    // Another file under the same name.
    let req = sb.request(1, FILE_OBJ);
    fs::rename(sb.path(FILE_OBJ), sb.path("home/kept")).unwrap();
    sb.file(FILE_OBJ, b"other");
    assert_ne!(sb.id(FILE_OBJ), req.expect.identity);
    skipped_untouched(&sb, &mut rec, &req, SkipReason::Stale);

    // A folder where a file was reviewed.
    fs::remove_file(sb.path(FILE_OBJ)).unwrap();
    fs::create_dir(sb.path(FILE_OBJ)).unwrap();
    skipped_untouched(&sb, &mut rec, &req, SkipReason::Stale);
}

#[test]
fn a_changed_folder_is_stale() {
    let sb = sandbox();
    let mut rec = sb.open();
    sb.tree(DIR_OBJ);
    let reviewed = sb.request(1, DIR_OBJ);

    // A file was added.
    sb.file(&format!("{DIR_OBJ}/sub/new.bin"), b"new");
    skipped_untouched(&sb, &mut rec, &reviewed, SkipReason::Stale);
    // A file was taken away.
    let reviewed = sb.request(1, DIR_OBJ);
    fs::remove_file(sb.path(DIR_OBJ).join("sub/new.bin")).unwrap();
    skipped_untouched(&sb, &mut rec, &reviewed, SkipReason::Stale);
    // A file deep inside got other content.
    let reviewed = sb.request(1, DIR_OBJ);
    sb.file(&format!("{DIR_OBJ}/sub/deeper/c.bin"), b"grown");
    skipped_untouched(&sb, &mut rec, &reviewed, SkipReason::Stale);
    // A link inside was pointed elsewhere.
    let reviewed = sb.request(1, DIR_OBJ);
    // The new link exists before the old one goes, so it cannot get the same inode number.
    symlink("elsewhere", sb.path("home/new-link")).unwrap();
    fs::rename(sb.path("home/new-link"), sb.path(DIR_OBJ).join("dangling")).unwrap();
    skipped_untouched(&sb, &mut rec, &reviewed, SkipReason::Stale);
    // A review without a tree summary proves nothing.
    let mut blind = sb.request(1, DIR_OBJ);
    blind.expect.tree = None;
    skipped_untouched(&sb, &mut rec, &blind, SkipReason::Stale);

    // Unchanged since the review: it goes in.
    committed(rec.quarantine(&sb.permit, &sb.request(1, DIR_OBJ)));
    sb.outside_is_untouched();
}

#[test]
fn a_link_is_never_moved_and_never_followed() {
    let sb = sandbox();
    let mut rec = sb.open();
    sb.file("home/real.plist", b"real");
    let expect = sb.fp("home/real.plist");
    symlink(sb.path("home/real.plist"), sb.path(FILE_OBJ)).unwrap();
    // Reviewed as the file it points to, and as the link it is.
    for expect in [expect, sb.fp(FILE_OBJ)] {
        let req = sb.request_expecting(1, FILE_OBJ, expect);
        skipped_untouched(&sb, &mut rec, &req, SkipReason::IsSymlink);
    }
    // A link to a folder outside the sandbox.
    symlink(sb.outside(), sb.path(DIR_OBJ)).unwrap();
    let req = sb.request_expecting(2, DIR_OBJ, sb.fp(DIR_OBJ));
    skipped_untouched(&sb, &mut rec, &req, SkipReason::IsSymlink);
    assert_eq!(fs::read(sb.path("home/real.plist")).unwrap(), b"real");
    sb.outside_is_untouched();
}

#[test]
fn a_link_on_the_way_to_the_object_is_refused() {
    let sb = sandbox();
    let mut rec = sb.open();
    sb.file(FILE_OBJ, b"x");
    let req = sb.request(1, FILE_OBJ);
    // The folder that holds it is swapped for a link to a folder with the same content.
    fs::rename(sb.path("home/Library"), sb.path("home/Library.real")).unwrap();
    symlink(sb.path("home/Library.real"), sb.path("home/Library")).unwrap();
    skipped_untouched(&sb, &mut rec, &req, SkipReason::SymlinkInPath);
    assert!(sb.present("home/Library.real/Preferences/com.example.notes.plist"));
}

#[test]
fn a_hard_linked_file_is_left_alone() {
    let sb = sandbox();
    let mut rec = sb.open();
    sb.file(FILE_OBJ, b"shared");
    fs::hard_link(sb.path(FILE_OBJ), sb.path("home/second-name")).unwrap();
    let req = sb.request(1, FILE_OBJ);
    skipped_untouched(&sb, &mut rec, &req, SkipReason::HardLinked);

    // Also when it lies somewhere inside a folder.
    sb.tree(DIR_OBJ);
    fs::hard_link(
        sb.path(DIR_OBJ).join("sub/b.bin"),
        sb.path("home/third-name"),
    )
    .unwrap();
    let req = sb.request(2, DIR_OBJ);
    skipped_untouched(&sb, &mut rec, &req, SkipReason::HardLinked);
    assert_eq!(fs::read(sb.path("home/second-name")).unwrap(), b"shared");
}

// Windows has no socket file that a test could make.
#[cfg(unix)]
#[test]
fn a_special_file_at_the_top_is_not_supported() {
    let sb = sandbox();
    let mut rec = sb.open();
    socket_at(sb.tmp.path(), &sb.path(FILE_OBJ));
    let req = sb.request(1, FILE_OBJ);
    skipped_untouched(&sb, &mut rec, &req, SkipReason::UnsupportedKind);
    assert!(sb.present(FILE_OBJ));
}

#[test]
fn a_folder_above_the_limits_is_too_large() {
    let sb = sandbox();
    let mut rec = sb.open();
    sb.tree(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    rec.set_tree_limits(TreeLimits {
        max_entries: TREE_ENTRIES - 1,
        max_depth: 64,
    });
    skipped_untouched(&sb, &mut rec, &req, SkipReason::TooLarge);
    rec.set_tree_limits(TreeLimits {
        max_entries: 100,
        max_depth: 2,
    });
    skipped_untouched(&sb, &mut rec, &req, SkipReason::TooLarge);
    rec.set_tree_limits(TreeLimits {
        max_entries: TREE_ENTRIES,
        max_depth: 3,
    });
    committed(rec.quarantine(&sb.permit, &req));
}

#[test]
fn the_recovery_folder_is_never_put_into_itself() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    let lines = sb.journal_lines();
    let fake = |path: &str| {
        let stat = fs::symlink_metadata(sb.path(path)).unwrap();
        Fingerprint {
            identity: identity_of(&sb.path(path)),
            kind: if stat.is_dir() {
                spidercleaner_core::ObjectKind::Directory
            } else {
                spidercleaner_core::ObjectKind::File
            },
            size: stat.len(),
            mtime_ns: 0,
            tree: stat.is_dir().then(|| TreeSummary {
                digest: "0".repeat(64),
                entries: 0,
                bytes: 0,
            }),
        }
    };
    let object = sb.object(1);
    let item_dir = sb.item_dir(1);
    for path in [
        REC,
        "data",
        &format!("{REC}/items"),
        &format!("{REC}/journal.jsonl"),
        item_dir.as_str(),
        object.as_str(),
    ] {
        let req = sb.request_expecting(2, path, fake(path));
        assert_eq!(
            rec.quarantine(&sb.permit, &req),
            Ok(ItemOutcome::Skipped(SkipReason::InsideRecovery)),
            "{path}"
        );
    }
    // The root itself holds the recovery folder too.
    let mut req = sb.request_expecting(2, "data", fake("data"));
    req.path = RelPath::root();
    assert_eq!(
        rec.quarantine(&sb.permit, &req),
        Ok(ItemOutcome::Skipped(SkipReason::InsideRecovery))
    );
    assert_eq!(sb.journal_lines(), lines);
    assert_eq!(sb.items_names(), [item(1).to_string()]);
}

#[test]
fn a_class_that_is_not_verified_is_never_moved() {
    let sb = sandbox();
    let mut rec = sb.open();
    sb.file(FILE_OBJ, b"x");
    for class in [
        Classification::Protected,
        Classification::Uncertain,
        Classification::Unknown,
    ] {
        let mut req = sb.request(1, FILE_OBJ);
        req.class = class;
        skipped_untouched(&sb, &mut rec, &req, SkipReason::Unsupported);
    }
    assert!(sb.present(FILE_OBJ));
    let mut req = sb.request(1, FILE_OBJ);
    req.class = Classification::VerifiedAppData;
    req.category = Category::Settings;
    let got = committed(rec.quarantine(&sb.permit, &req));
    assert_eq!(got.category, Category::Settings);
}

// Closing a folder with mode bits is a Unix thing. On Windows it needs a change of the access
// list, which these tests do not make.
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_is_skipped() {
    use std::os::unix::fs::PermissionsExt;
    let sb = sandbox();
    let mut rec = sb.open();
    sb.tree(DIR_OBJ);
    let req = sb.request(1, DIR_OBJ);
    let closed = sb.path(DIR_OBJ).join("sub");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&closed).is_ok() {
        // Root reads everything.
        eprintln!("running as root: the permission-denied test did not run");
    } else {
        skipped_untouched(&sb, &mut rec, &req, SkipReason::PermissionDenied);
    }
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn a_taken_item_folder_is_found_after_the_intent_and_recorded() {
    let sb = sandbox();
    let mut rec = sb.open();
    sb.file(FILE_OBJ, b"x");
    // Something already has the name of the item folder.
    fs::create_dir(sb.path(&sb.item_dir(1))).unwrap();
    fs::write(sb.path(&sb.item_dir(1)).join("foreign"), b"f").unwrap();
    assert_eq!(
        rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)),
        Ok(ItemOutcome::Skipped(SkipReason::DestinationExists))
    );
    assert!(sb.present(FILE_OBJ));
    // It was not made by this call, so it stays.
    assert!(sb.present(&format!("{}/foreign", sb.item_dir(1))));
    assert_eq!(sb.journal_states(), ["intended", "skipped"]);
    assert_eq!(rec.state(item(1)), Some(EntryState::Skipped));
    assert_eq!(rec.reason(item(1)), Some(SkipReason::DestinationExists));
    assert!(rec.items().unwrap().is_empty());
    // The reason is in the journal too.
    drop(rec);
    let rec = sb.open();
    assert_eq!(rec.reason(item(1)), Some(SkipReason::DestinationExists));
}

/// Needs a folder that spans volumes, which a test cannot make without special rights. The run
/// on the Linux VM prepares one in its container and names it in
/// `SPIDERCLEANER_TEST_SPLIT_ROOT`: the folder itself on one volume, `other/` and
/// `priv/items/mnt/` in it on others. Without the variable the test does nothing.
///
/// On Windows the same folder is made with a virtual disk whose volume is mounted in the two
/// folders (`scripts/second-volume-windows.ps1`). Windows shows a mounted folder as a link, so
/// two of the reasons have another name there. What stays where it is, is the same.
#[test]
fn another_volume_is_skipped_and_nothing_is_copied() {
    let Some(split) = std::env::var_os("SPIDERCLEANER_TEST_SPLIT_ROOT") else {
        eprintln!("SPIDERCLEANER_TEST_SPLIT_ROOT is not set: the cross-volume test did not run");
        return;
    };
    let split = PathBuf::from(split);
    let _ = fs::write(
        split.join(".spidercleaner-sandbox"),
        "spidercleaner-sandbox v1\n",
    );
    let root = Arc::new(FsRoot::open_sandbox(&split).unwrap());
    let permit = permit();
    // The system itself says that `other` is another volume: its plain rename refuses. (The
    // volume number of a mounted folder is the one of the folder on Windows.)
    fs::write(split.join("probe"), b"probe").unwrap();
    assert_eq!(
        fs::rename(split.join("probe"), split.join("other/probe"))
            .expect_err("the prepared folder is one volume")
            .kind(),
        std::io::ErrorKind::CrossesDevices
    );
    fs::remove_file(split.join("probe")).unwrap();
    // What lies behind a mounted folder, and the mounted folder itself.
    let (behind, itself) = if cfg!(windows) {
        (SkipReason::SymlinkInPath, SkipReason::IsSymlink)
    } else {
        (SkipReason::CrossVolume, SkipReason::CrossVolume)
    };
    let _ = fs::remove_dir_all(split.join("rdata"));
    fs::create_dir(split.join("rdata")).unwrap();
    fs::write(split.join("other/there.txt"), b"there").unwrap();
    fs::create_dir_all(split.join("other/there-dir/sub")).unwrap();
    fs::write(split.join("priv/near.txt"), b"near").unwrap();

    let mut rec = Recovery::open(
        root.clone(),
        &permit,
        &rel("rdata/recovery"),
        Arc::new(TestClock(AtomicU64::new(1))),
        Arc::new(NoFailpoints),
    )
    .unwrap();
    let request = |n: u128, path: &str, expect: Fingerprint| QuarantineRequest {
        item: item(n),
        job: job(1),
        plan: PlanId::from_u128(1),
        plan_digest: "ab".repeat(32).parse().unwrap(),
        app: app(),
        path: rel(path),
        category: Category::Cache,
        class: Classification::VerifiedTransient,
        expect,
    };
    // The mount point itself.
    let mount = Fingerprint {
        identity: identity_of(&split.join("other")),
        kind: spidercleaner_core::ObjectKind::Directory,
        size: 0,
        mtime_ns: 0,
        tree: Some(TreeSummary {
            digest: "0".repeat(64),
            entries: 0,
            bytes: 0,
        }),
    };
    assert_eq!(
        rec.quarantine(&permit, &request(3, "other", mount.clone())),
        Ok(ItemOutcome::Skipped(itself))
    );
    // A file and a folder on the other volume: skipped, not copied. Where the way to them
    // is refused (Windows) they have no fingerprint, and any will do.
    let fp = |path: &str| {
        root.fingerprint(&rel(path), TreeLimits::default())
            .unwrap_or_else(|_| mount.clone())
    };
    for (n, path) in [(1, "other/there.txt"), (2, "other/there-dir")] {
        assert_eq!(
            rec.quarantine(&permit, &request(n, path, fp(path))),
            Ok(ItemOutcome::Skipped(behind)),
            "{path}"
        );
        assert!(present(&split.join(path)));
    }
    // A folder on this volume that holds a mount point.
    let mut holds_mount = mount.clone();
    holds_mount.identity = identity_of(&split.join("priv"));
    assert_eq!(
        rec.quarantine(&permit, &request(4, "priv", holds_mount)),
        Ok(ItemOutcome::Skipped(SkipReason::CrossesMount))
    );
    assert_eq!(fs::read(split.join("other/there.txt")).unwrap(), b"there");
    assert_eq!(fs::read(split.join("priv/near.txt")).unwrap(), b"near");
    assert!(rec.items().unwrap().is_empty());
    assert!(!present(&split.join("rdata/recovery/journal.jsonl")));
    assert_eq!(
        fs::read_dir(split.join("rdata/recovery/items"))
            .unwrap()
            .count(),
        0
    );
    println!("the cross-volume test ran");
}
