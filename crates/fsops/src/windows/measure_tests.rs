//! `FsRoot::measure_tree` in a sandbox. Every test works inside a temporary folder that it
//! creates and that is removed afterwards. (The case of another volume is part of
//! `another_volume_is_never_crossed` in `move_tests.rs`, which owns the prepared folder.)

use super::hooks::{self, Point};
use super::tests::{KINDS, LinkKind, Sandbox, junction, limits, link_dir, rel, sandbox};
use super::*;
use std::fs;
use std::process::Command;

fn measured(bytes: u64, entries: u64, complete: bool) -> TreeMeasure {
    TreeMeasure {
        bytes,
        entries,
        complete,
    }
}

fn measure(s: &Sandbox, path: &str) -> Result<TreeMeasure, FsError> {
    s.root.measure_tree(&rel(path), limits())
}

fn measure_with(s: &Sandbox, path: &str, max_entries: u64, max_depth: u32) -> TreeMeasure {
    let limits = TreeLimits {
        max_entries,
        max_depth,
    };
    s.root.measure_tree(&rel(path), limits).unwrap()
}

/// A path Windows takes as it is written, so that a name with a dot at its end can be made.
fn verbatim(path: &Path) -> PathBuf {
    PathBuf::from(format!(r"\\?\{}", path.display()))
}

#[test]
fn an_empty_folder_measures_nothing_and_is_complete() {
    let s = sandbox();
    s.mkdir("t");
    assert_eq!(measure(&s, "t"), Ok(measured(0, 0, true)));
    assert_eq!(measure_with(&s, "t", 0, 0), measured(0, 0, true));
}

#[test]
fn nested_files_are_added_up_and_entries_are_counted_as_a_snapshot_counts_them() {
    let s = sandbox();
    s.mkdir("t/sub/deep/er");
    s.mkdir("t/empty");
    s.write("t/a", &[1; 3]);
    s.write("t/sub/b", &[1; 1_000]);
    s.write("t/sub/deep/c", &[1; 70_000]);
    s.write("t/sub/deep/er/d", b"");
    // a, empty, sub, sub/b, sub/deep, sub/deep/c, sub/deep/er, sub/deep/er/d
    assert_eq!(measure(&s, "t"), Ok(measured(71_003, 8, true)));
    let snap = s.root.snapshot_tree(&rel("t"), limits()).unwrap();
    assert_eq!((snap.summary.bytes, snap.summary.entries), (71_003, 8));
    assert_eq!(measure(&s, "t/sub/deep"), Ok(measured(70_000, 3, true)));
    // A read only: the same answer again, and the snapshot has not changed.
    assert_eq!(measure(&s, "t"), Ok(measured(71_003, 8, true)));
    assert_eq!(s.root.snapshot_tree(&rel("t"), limits()).unwrap(), snap);
    s.outside_is_untouched();
}

#[test]
fn the_root_itself_and_a_single_file_can_be_measured() {
    let s = sandbox();
    s.write("f", &[1; 10]);
    let marker = fs::metadata(s.path(SANDBOX_MARKER)).unwrap().len();
    assert_eq!(
        s.root.measure_tree(&RelPath::root(), limits()),
        Ok(measured(10 + marker, 2, true))
    );
    s.mkdir("t");
    s.write("t/file.bin", &[1; 12_345]);
    s.write("t/empty", b"");
    assert_eq!(measure(&s, "t/file.bin"), Ok(measured(12_345, 1, true)));
    assert_eq!(measure(&s, "t/empty"), Ok(measured(0, 1, true)));
    // No limit concerns a single file.
    assert_eq!(
        measure_with(&s, "t/file.bin", 0, 0),
        measured(12_345, 1, true)
    );
}

#[test]
fn a_link_is_one_entry_without_bytes_and_is_never_followed() {
    for kind in KINDS {
        let s = sandbox();
        s.mkdir("t/sub");
        s.write("t/a", &[1; 5]);
        fs::write(s.outside().join("big.bin"), vec![0u8; 50_000]).unwrap();
        if !link_dir(kind, &s.outside(), &s.path("t/to-dir")) {
            continue;
        }
        // a, sub, to-dir. Nothing of what the link points to.
        assert_eq!(measure(&s, "t"), Ok(measured(5, 3, true)), "{kind:?}");
        // A link to a file needs the same right as a link to a folder.
        if kind == LinkKind::Symlink {
            std::os::windows::fs::symlink_file(
                s.outside().join("big.bin"),
                s.path("t/sub/to-file"),
            )
            .unwrap();
            assert_eq!(measure(&s, "t"), Ok(measured(5, 4, true)));
            assert_eq!(measure(&s, "t/sub/to-file"), Err(FsError::SymlinkInPath));
        }
        // Asked for itself, a link is refused as it is for a snapshot.
        assert_eq!(
            measure(&s, "t/to-dir"),
            Err(s
                .root
                .snapshot_tree(&rel("t/to-dir"), limits())
                .unwrap_err())
        );
        assert_eq!(measure(&s, "t/to-dir"), Err(FsError::SymlinkInPath));
        assert_eq!(measure(&s, "t/to-dir/big.bin"), Err(FsError::SymlinkInPath));
    }
}

#[test]
fn a_link_loop_ends() {
    let s = sandbox();
    s.mkdir("t/a/b");
    s.write("t/a/b/f", &[1; 9]);
    junction(&s.path("t"), &s.path("t/a/b/up"));
    junction(&s.path("t/a"), &s.path("t/self"));
    // a, a/b, a/b/f, a/b/up, self
    assert_eq!(measure(&s, "t"), Ok(measured(9, 5, true)));
}

#[test]
fn over_the_entry_limit_the_sum_so_far_is_given_as_incomplete() {
    let s = sandbox();
    s.mkdir("t");
    for n in 0..10 {
        s.write(&format!("t/f{n}"), &[1; 7]);
    }
    assert_eq!(measure_with(&s, "t", 10, 64), measured(70, 10, true));
    assert_eq!(measure_with(&s, "t", 9, 64), measured(63, 9, false));
    assert_eq!(measure_with(&s, "t", 4, 64), measured(28, 4, false));
    assert_eq!(measure_with(&s, "t", 0, 64), measured(0, 0, false));

    // The limit is for the whole tree, not for one folder.
    for dir in ["d1", "d2"] {
        s.mkdir(&format!("u/{dir}"));
        for n in 0..3 {
            s.write(&format!("u/{dir}/f{n}"), &[1; 7]);
        }
    }
    assert_eq!(measure_with(&s, "u", 8, 64), measured(42, 8, true));
    let cut = measure_with(&s, "u", 5, 64);
    assert_eq!((cut.entries, cut.complete), (5, false));
    assert!(cut.bytes == 21 || cut.bytes == 28, "{cut:?}");
}

#[test]
fn below_the_depth_limit_nothing_is_counted_and_the_answer_is_incomplete() {
    let s = sandbox();
    s.mkdir("t/l1/l2/l3");
    s.write("t/top", &[1; 1]);
    s.write("t/l1/one", &[1; 10]);
    s.write("t/l1/l2/two", &[1; 100]);
    // top, l1, l1/one, l1/l2, l1/l2/two, l1/l2/l3
    assert_eq!(measure_with(&s, "t", 100, 3), measured(111, 6, true));
    // The deepest folder is empty, so three levels hold everything.
    assert_eq!(measure_with(&s, "t", 100, 2), measured(11, 4, false));
    assert_eq!(measure_with(&s, "t", 100, 1), measured(1, 2, false));
    assert_eq!(measure_with(&s, "t", 100, 0), measured(0, 0, false));
    s.write("t/l1/l2/l3/deep", &[1; 1_000]);
    assert_eq!(measure_with(&s, "t", 100, 3), measured(111, 6, false));
    assert_eq!(measure_with(&s, "t", 100, 4), measured(1_111, 7, true));
    // A caller cannot ask for more levels than the hard limit.
    let huge = TreeLimits {
        max_entries: u64::MAX,
        max_depth: u32::MAX,
    };
    assert_eq!(
        s.root.measure_tree(&rel("t"), huge),
        Ok(measured(1_111, 7, true))
    );
}

#[test]
fn a_name_windows_reads_differently_is_left_out_and_the_rest_is_still_counted() {
    let s = sandbox();
    s.mkdir("t/ok");
    s.write("t/ok/f.txt", &[1; 30]);
    s.write("t/z-last", &[1; 2]);
    fs::create_dir(verbatim(&s.path("t")).join("sub.")).unwrap();
    fs::write(
        verbatim(&s.path("t")).join("sub.").join("inside.txt"),
        [1; 4_000],
    )
    .unwrap();
    fs::write(verbatim(&s.path("t")).join("file."), [1; 500]).unwrap();
    // ok, ok/f.txt, z-last. The two odd names are there and are not counted.
    assert_eq!(measure(&s, "t"), Ok(measured(32, 3, false)));
    assert_eq!(
        s.root.snapshot_tree(&rel("t"), limits()).unwrap_err(),
        FsError::UnsupportedName
    );
    // Removed by hand: the temporary folder's own removal does not reach such names.
    fs::remove_dir_all(verbatim(&s.path("t"))).unwrap();
}

/// Runs `icacls` on `path`. The everyone group is named by its number, which is the same in
/// every language of Windows.
fn icacls(path: &Path, args: &[&str]) {
    let system = std::env::var_os("SystemRoot").expect("SystemRoot is set on Windows");
    let done = Command::new(PathBuf::from(system).join("System32").join("icacls.exe"))
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "icacls failed: {}",
        String::from_utf8_lossy(&done.stdout)
    );
}

#[test]
fn a_closed_folder_is_left_out_and_the_rest_is_still_counted() {
    let s = sandbox();
    s.mkdir("t/closed/inner");
    s.mkdir("t/open");
    s.write("t/closed/secret", &[1; 4_000]);
    s.write("t/open/seen", &[1; 30]);
    s.write("t/z-last", &[1; 2]);
    // Nobody may list the folder. Only this one folder of the test, and not what is in it.
    icacls(&s.path("t/closed"), &["/deny", "*S-1-1-0:(RD)"]);
    let readable = fs::read_dir(s.path("t/closed")).is_ok();
    let whole = measure(&s, "t");
    let itself = measure(&s, "t/closed");
    let snapshot = s.root.snapshot_tree(&rel("t/closed"), limits());
    // Opened again first, so that the temporary folder can be removed whatever was found.
    icacls(&s.path("t/closed"), &["/remove:d", "*S-1-1-0"]);
    if readable {
        eprintln!("this account reads a folder that denies it: the closed-folder test did not run");
        return;
    }
    // closed, open, open/seen, z-last. The closed folder is counted, its content is not.
    assert_eq!(whole, Ok(measured(32, 4, false)));
    // Asked for directly it cannot be opened at all: the error a snapshot gives.
    assert_eq!(itself, Err(FsError::PermissionDenied));
    assert_eq!(snapshot.unwrap_err(), FsError::PermissionDenied);
    println!("the closed-folder test ran");
}

#[test]
fn what_is_missing_a_link_or_a_file_on_the_way_is_an_error_as_for_a_snapshot() {
    let s = sandbox();
    s.mkdir("t/real");
    s.write("t/real/f", b"x");
    junction(&s.path("t/real"), &s.path("t/link"));
    for (path, expect) in [
        ("missing", FsError::NotFound),
        ("t/missing", FsError::NotFound),
        ("t/missing/deeper", FsError::NotFound),
        ("t/link", FsError::SymlinkInPath),
        ("t/link/f", FsError::SymlinkInPath),
        ("t/real/f/x", FsError::NotADirectory),
    ] {
        assert_eq!(measure(&s, path), Err(expect), "{path}");
        assert_eq!(
            s.root.snapshot_tree(&rel(path), limits()).unwrap_err(),
            expect,
            "{path}"
        );
    }
    // A name Windows would read differently is refused before anything is asked.
    for path in ["t/real.", "t/nul", "t/a:b"] {
        assert_eq!(
            measure(&s, path),
            Err(s.root.snapshot_tree(&rel(path), limits()).unwrap_err()),
            "{path}"
        );
    }
}

#[test]
fn a_folder_swapped_for_a_link_while_it_is_measured_is_never_entered() {
    // The top folder itself: refused.
    let s = sandbox();
    s.mkdir("t");
    s.write("t/f", b"x");
    fs::write(s.outside().join("big.bin"), vec![0u8; 50_000]).unwrap();
    let (from, away, outside) = (s.path("t"), s.path("t-away"), s.outside());
    hooks::set(Point::BetweenStatAndOpen, move || {
        fs::rename(&from, &away).unwrap();
        junction(&outside, &from);
    });
    assert_eq!(measure(&s, "t"), Err(FsError::SymlinkInPath));
    assert!(!hooks::pending());

    // A folder in it: left out, and the answer is incomplete. The first hook lets the open
    // of the top folder pass.
    let s = sandbox();
    s.mkdir("t/sub");
    s.write("t/sub/f", &[1; 600]);
    fs::write(s.outside().join("big.bin"), vec![0u8; 50_000]).unwrap();
    let (from, away, outside) = (s.path("t/sub"), s.path("sub-away"), s.outside());
    hooks::set(Point::BetweenStatAndOpen, || {});
    hooks::set(Point::BetweenStatAndOpen, move || {
        fs::rename(&from, &away).unwrap();
        junction(&outside, &from);
    });
    assert_eq!(measure(&s, "t"), Ok(measured(0, 1, false)));
    assert!(!hooks::pending());

    // Taken away between the look and the open.
    let s = sandbox();
    s.mkdir("t/sub");
    s.write("t/sub/f", &[1; 600]);
    let (from, away) = (s.path("t/sub"), s.path("sub-away"));
    hooks::set(Point::BetweenStatAndOpen, || {});
    hooks::set(Point::BetweenStatAndOpen, move || {
        fs::rename(&from, &away).unwrap();
    });
    assert_eq!(measure(&s, "t"), Ok(measured(0, 1, false)));
    assert!(!hooks::pending());
}

/// The measure, and how many names the walk read from listings.
fn reading(s: &Sandbox, path: &str, max_entries: u64, max_depth: u32) -> (TreeMeasure, u64) {
    let limits = TreeLimits {
        max_entries,
        max_depth,
    };
    s.root.measure_tree_reading(&rel(path), limits).unwrap()
}

#[test]
fn a_wide_and_deep_tree_is_read_only_as_far_as_the_one_budget_goes() {
    let s = sandbox();
    // Ten levels, each with 40 files and one folder: 410 names.
    let mut dir = String::from("t");
    for _ in 0..10 {
        s.mkdir(&format!("{dir}/d"));
        for n in 0..40 {
            s.write(&format!("{dir}/f{n:02}"), &[1; 7]);
        }
        dir.push_str("/d");
    }
    let (got, names_read) = reading(&s, "t", 50, 64);
    assert_eq!((got.entries, got.complete), (50, false));
    // The first level is read whole, the second as far as the budget goes. Which names come
    // first is up to the system, so one of the fifty may be the second folder.
    assert!(got.bytes == 49 * 7 || got.bytes == 48 * 7, "{got:?}");
    // The look at the top folder, the fifty, and the one name too many. Not 41 per level.
    assert!(names_read <= 52, "{names_read} names were read");

    // A budget smaller than one level: the other levels are never listed.
    let (got, names_read) = reading(&s, "t", 5, 64);
    assert_eq!((got.entries, got.complete), (5, false));
    assert!(names_read <= 7, "{names_read} names were read");
    let (got, names_read) = reading(&s, "t", 0, 64);
    assert_eq!(got, measured(0, 0, false));
    assert!(names_read <= 2, "{names_read} names were read");

    // Within the limits the sum is exact, and a tree that just fits is complete.
    for limit in [410, 411, 200_000] {
        let (got, names_read) = reading(&s, "t", limit, 64);
        assert_eq!(got, measured(400 * 7, 410, true), "limit {limit}");
        assert_eq!(names_read, 411, "limit {limit}");
    }
    let (got, names_read) = reading(&s, "t", 409, 64);
    assert_eq!((got.entries, got.complete), (409, false));
    assert!(names_read <= 411, "{names_read} names were read");
}

#[test]
fn after_the_budget_is_used_up_no_other_folder_is_listed() {
    let s = sandbox();
    // Twenty folders next to each other, each with twenty files.
    for d in 0..20 {
        s.mkdir(&format!("t/d{d:02}"));
        for n in 0..20 {
            s.write(&format!("t/d{d:02}/f{n:02}"), &[1; 3]);
        }
    }
    // The twenty folders, then ten files of the first one that is entered.
    let (got, names_read) = reading(&s, "t", 30, 64);
    assert_eq!(got, measured(30, 30, false));
    // The other nineteen folders are not even asked for one name.
    assert!(names_read <= 32, "{names_read} names were read");
    // A budget that ends exactly with a folder: the next folder shows there is more.
    let (got, names_read) = reading(&s, "t", 40, 64);
    assert_eq!(got, measured(60, 40, false));
    assert!(names_read <= 42, "{names_read} names were read");
    let (got, names_read) = reading(&s, "t", 420, 64);
    assert_eq!(got, measured(1_200, 420, true));
    assert_eq!(names_read, 421);
}

#[test]
fn a_folder_below_the_depth_limit_is_not_read() {
    let s = sandbox();
    s.mkdir("t/l1");
    for n in 0..300 {
        s.write(&format!("t/l1/f{n:03}"), &[1; 5]);
    }
    // The look at the top folder, `l1`, and one name in it that says it is not empty.
    let (got, names_read) = reading(&s, "t", 100_000, 1);
    assert_eq!(got, measured(0, 1, false));
    assert_eq!(names_read, 3);
    // No level at all: one look, one name.
    let (got, names_read) = reading(&s, "t", 100_000, 0);
    assert_eq!(got, measured(0, 0, false));
    assert_eq!(names_read, 2);
    // One level more and all of it is read.
    let (got, names_read) = reading(&s, "t", 100_000, 2);
    assert_eq!(got, measured(1_500, 301, true));
    assert_eq!(names_read, 302);
    // The name that is looked at below the depth limit comes from the same budget.
    let (got, names_read) = reading(&s, "t", 1, 1);
    assert_eq!(got, measured(0, 1, false));
    assert_eq!(names_read, 3);
}
