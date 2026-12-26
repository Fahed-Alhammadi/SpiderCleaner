//! `FsRoot::measure_tree` in a sandbox. Every test works inside a temporary folder that it
//! creates and that is removed afterwards. (The case of another volume is part of
//! `another_volume_is_never_crossed` in `tests.rs`, which owns the prepared folder.)

use super::hooks::{self, Point};
use super::*;
use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use tempfile::TempDir;

struct Sandbox {
    root: FsRoot,
    tmp: TempDir,
}

/// A sandbox in `<temp>/root`. `<temp>/outside` lies next to it and holds one large file.
fn sandbox() -> Sandbox {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("root");
    fs::create_dir(&dir).unwrap();
    fs::create_dir(tmp.path().join("outside")).unwrap();
    fs::write(tmp.path().join("outside/big.bin"), vec![7u8; 50_000]).unwrap();
    let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    let root = FsRoot::create_sandbox(&dir, &permit).unwrap();
    Sandbox { root, tmp }
}

impl Sandbox {
    fn path(&self, rel: &str) -> PathBuf {
        self.tmp.path().join("root").join(rel)
    }

    fn outside(&self) -> PathBuf {
        self.tmp.path().join("outside")
    }

    fn mkdir(&self, rel: &str) {
        fs::create_dir_all(self.path(rel)).unwrap();
    }

    fn write(&self, rel: &str, size: usize) {
        fs::write(self.path(rel), vec![1u8; size]).unwrap();
    }

    fn measure(&self, path: &str) -> Result<TreeMeasure, FsError> {
        self.root
            .measure_tree(&RelPath::parse(path).unwrap(), TreeLimits::default())
    }

    fn measure_with(&self, path: &str, max_entries: u64, max_depth: u32) -> TreeMeasure {
        let limits = TreeLimits {
            max_entries,
            max_depth,
        };
        self.root
            .measure_tree(&RelPath::parse(path).unwrap(), limits)
            .unwrap()
    }

    /// Every name below the temporary folder with its kind and length, sorted. Read with
    /// `std::fs`, without following a link.
    fn listing(&self) -> Vec<(PathBuf, bool, u64)> {
        fn below(dir: &Path, out: &mut Vec<(PathBuf, bool, u64)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let meta = fs::symlink_metadata(&path).unwrap();
                out.push((path.clone(), meta.is_dir(), meta.len()));
                if meta.is_dir() {
                    below(&path, out);
                }
            }
        }
        let mut out = Vec::new();
        below(self.tmp.path(), &mut out);
        out.sort();
        out
    }
}

fn measured(bytes: u64, entries: u64, complete: bool) -> TreeMeasure {
    TreeMeasure {
        bytes,
        entries,
        complete,
    }
}

#[test]
fn an_empty_folder_measures_nothing_and_is_complete() {
    let s = sandbox();
    s.mkdir("t");
    assert_eq!(s.measure("t"), Ok(measured(0, 0, true)));
    // It fits every limit, as it does for a snapshot.
    assert_eq!(s.measure_with("t", 0, 0), measured(0, 0, true));
}

#[test]
fn nested_files_are_added_up_and_entries_are_counted_as_a_snapshot_counts_them() {
    let s = sandbox();
    s.mkdir("t/sub/deep/er");
    s.mkdir("t/empty");
    s.write("t/a", 3);
    s.write("t/sub/b", 1_000);
    s.write("t/sub/deep/c", 70_000);
    s.write("t/sub/deep/er/d", 0);
    let before = s.listing();
    // a, empty, sub, sub/b, sub/deep, sub/deep/c, sub/deep/er, sub/deep/er/d
    assert_eq!(s.measure("t"), Ok(measured(71_003, 8, true)));
    let snap = s
        .root
        .snapshot_tree(&RelPath::parse("t").unwrap(), TreeLimits::default())
        .unwrap();
    assert_eq!((snap.summary.bytes, snap.summary.entries), (71_003, 8));
    assert_eq!(s.measure("t/sub/deep"), Ok(measured(70_000, 3, true)));
    // A read only: nothing was made, changed or taken away.
    assert_eq!(s.listing(), before);
}

#[test]
fn the_root_itself_can_be_measured() {
    let s = sandbox();
    s.write("f", 10);
    let marker = fs::metadata(s.path(SANDBOX_MARKER)).unwrap().len();
    assert_eq!(
        s.root.measure_tree(&RelPath::root(), TreeLimits::default()),
        Ok(measured(10 + marker, 2, true))
    );
}

#[test]
fn a_single_file_gives_its_length_and_one_entry() {
    let s = sandbox();
    s.mkdir("t");
    s.write("t/file.bin", 12_345);
    s.write("t/empty", 0);
    assert_eq!(s.measure("t/file.bin"), Ok(measured(12_345, 1, true)));
    assert_eq!(s.measure("t/empty"), Ok(measured(0, 1, true)));
    // No limit concerns a single file.
    assert_eq!(
        s.measure_with("t/file.bin", 0, 0),
        measured(12_345, 1, true)
    );
}

#[test]
fn a_link_is_one_entry_without_bytes_and_is_never_followed() {
    let s = sandbox();
    s.mkdir("t/sub");
    s.write("t/a", 5);
    symlink(s.outside().join("big.bin"), s.path("t/to-file")).unwrap();
    symlink(s.outside(), s.path("t/to-dir")).unwrap();
    symlink("nowhere", s.path("t/sub/dangling")).unwrap();
    // a, sub, sub/dangling, to-dir, to-file. Nothing of what a link points to.
    assert_eq!(s.measure("t"), Ok(measured(5, 5, true)));
}

#[test]
fn a_link_loop_ends() {
    let s = sandbox();
    s.mkdir("t/a/b");
    s.write("t/a/b/f", 9);
    symlink("../..", s.path("t/a/b/up")).unwrap();
    symlink(s.path("t"), s.path("t/self")).unwrap();
    symlink("loop", s.path("t/loop")).unwrap();
    // a, a/b, a/b/f, a/b/up, loop, self
    assert_eq!(s.measure("t"), Ok(measured(9, 6, true)));
}

#[test]
fn a_hard_link_and_a_special_file_are_counted_as_they_are() {
    let s = sandbox();
    s.mkdir("t");
    s.write("t/a", 100);
    fs::hard_link(s.path("t/a"), s.path("t/twin")).unwrap();
    // A socket: made under a short name first, because its path may not be long.
    let short = s.tmp.path().join("s");
    drop(UnixListener::bind(&short).unwrap());
    fs::rename(&short, s.path("t/sock")).unwrap();
    // Each name of a file adds its length, as on the Leftovers page. The socket adds none.
    assert_eq!(s.measure("t"), Ok(measured(200, 3, true)));
}

#[test]
fn over_the_entry_limit_the_sum_so_far_is_given_as_incomplete() {
    let s = sandbox();
    s.mkdir("t");
    for n in 0..10 {
        s.write(&format!("t/f{n}"), 7);
    }
    assert_eq!(s.measure_with("t", 10, 64), measured(70, 10, true));
    assert_eq!(s.measure_with("t", 9, 64), measured(63, 9, false));
    assert_eq!(s.measure_with("t", 4, 64), measured(28, 4, false));
    assert_eq!(s.measure_with("t", 0, 64), measured(0, 0, false));

    // The limit is for the whole tree, not for one folder.
    s.mkdir("u/d1");
    s.mkdir("u/d2");
    for dir in ["d1", "d2"] {
        for n in 0..3 {
            s.write(&format!("u/{dir}/f{n}"), 7);
        }
    }
    assert_eq!(s.measure_with("u", 8, 64), measured(42, 8, true));
    let cut = s.measure_with("u", 5, 64);
    assert_eq!((cut.entries, cut.complete), (5, false));
    // Which names come first is up to the system: two folders and three files, or one
    // folder with its three files and one more.
    assert!(cut.bytes == 21 || cut.bytes == 28, "{cut:?}");
}

#[test]
fn below_the_depth_limit_nothing_is_counted_and_the_answer_is_incomplete() {
    let s = sandbox();
    s.mkdir("t/l1/l2/l3");
    s.write("t/top", 1);
    s.write("t/l1/one", 10);
    s.write("t/l1/l2/two", 100);
    // top, l1, l1/one, l1/l2, l1/l2/two, l1/l2/l3
    assert_eq!(s.measure_with("t", 100, 3), measured(111, 6, true));
    // The deepest folder is empty, so three levels hold everything.
    assert_eq!(s.measure_with("t", 100, 2), measured(11, 4, false));
    assert_eq!(s.measure_with("t", 100, 1), measured(1, 2, false));
    assert_eq!(s.measure_with("t", 100, 0), measured(0, 0, false));
    s.write("t/l1/l2/l3/deep", 1_000);
    assert_eq!(s.measure_with("t", 100, 3), measured(111, 6, false));
    assert_eq!(s.measure_with("t", 100, 4), measured(1_111, 7, true));
}

#[test]
fn the_hard_depth_limit_holds_whatever_the_caller_asks() {
    let s = sandbox();
    let mut path = s.path("t");
    // Short names, so the whole path stays below the system's limit.
    for _ in 0..=HARD_MAX_DEPTH {
        path.push("d");
    }
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("f"), b"x").unwrap();
    let huge = TreeLimits {
        max_entries: u64::MAX,
        max_depth: u32::MAX,
    };
    let got = s
        .root
        .measure_tree(&RelPath::parse("t").unwrap(), huge)
        .unwrap();
    // The folders of the first hundred levels are counted. What lies deeper is not.
    assert_eq!(got, measured(0, u64::from(HARD_MAX_DEPTH), false));
}

#[test]
fn a_closed_folder_is_left_out_and_the_rest_is_still_counted() {
    let s = sandbox();
    s.mkdir("t/closed/inner");
    s.mkdir("t/open");
    s.write("t/closed/secret", 4_000);
    s.write("t/open/seen", 30);
    s.write("t/z-last", 2);
    fs::set_permissions(s.path("t/closed"), fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(s.path("t/closed")).is_ok() {
        eprintln!("this user reads every folder (root): the closed-folder test did not run");
    } else {
        // closed, open, open/seen, z-last. The closed folder is counted, its content is not.
        assert_eq!(s.measure("t"), Ok(measured(32, 4, false)));
        // Asked for directly it cannot be opened at all: the error a snapshot gives.
        let snapshot = s
            .root
            .snapshot_tree(&RelPath::parse("t/closed").unwrap(), TreeLimits::default())
            .unwrap_err();
        assert_eq!(snapshot, FsError::PermissionDenied);
        assert_eq!(s.measure("t/closed"), Err(snapshot));
    }
    // So that the temporary folder can be removed.
    fs::set_permissions(s.path("t/closed"), fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn a_folder_without_the_search_right_is_incomplete() {
    let s = sandbox();
    s.mkdir("t/listed");
    s.write("t/listed/f", 500);
    s.write("t/g", 1);
    // Readable but not searchable: the names are seen, their status is not.
    fs::set_permissions(s.path("t/listed"), fs::Permissions::from_mode(0o400)).unwrap();
    if fs::symlink_metadata(s.path("t/listed/f")).is_ok() {
        eprintln!("this user reads every folder (root): the search-right test did not run");
    } else {
        assert_eq!(s.measure("t"), Ok(measured(1, 2, false)));
    }
    fs::set_permissions(s.path("t/listed"), fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn what_is_missing_a_link_or_no_folder_is_an_error_as_for_a_snapshot() {
    let s = sandbox();
    s.mkdir("t/real");
    s.write("t/real/f", 1);
    symlink("real", s.path("t/link")).unwrap();
    symlink(s.outside().join("big.bin"), s.path("t/file-link")).unwrap();
    let short = s.tmp.path().join("s");
    drop(UnixListener::bind(&short).unwrap());
    fs::rename(&short, s.path("t/sock")).unwrap();

    let snapshot = |path: &str| {
        s.root
            .snapshot_tree(&RelPath::parse(path).unwrap(), TreeLimits::default())
            .unwrap_err()
    };
    for (path, expect) in [
        ("missing", FsError::NotFound),
        ("t/missing", FsError::NotFound),
        ("t/missing/deeper", FsError::NotFound),
        ("t/link", FsError::SymlinkInPath),
        ("t/file-link", FsError::SymlinkInPath),
        // A link on the way.
        ("t/link/f", FsError::SymlinkInPath),
        ("t/sock", FsError::NotADirectory),
        // A file on the way.
        ("t/real/f/x", FsError::NotADirectory),
    ] {
        assert_eq!(s.measure(path), Err(expect), "{path}");
        assert_eq!(snapshot(path), expect, "{path}");
    }
}

#[test]
fn a_root_folder_swapped_for_a_link_while_it_is_opened_is_refused() {
    let s = sandbox();
    s.mkdir("t");
    s.write("t/f", 1);
    let (from, away) = (s.path("t"), s.path("t-away"));
    let outside = s.outside();
    hooks::set(Point::BetweenStatAndOpen, move || {
        fs::rename(&from, &away).unwrap();
        symlink(&outside, &from).unwrap();
    });
    assert_eq!(s.measure("t"), Err(FsError::SymlinkInPath));
    assert!(!hooks::pending());
}

/// Lets the open of the top folder pass, so that the next hook meets the open of a folder
/// in it.
fn after_the_top_folder(action: impl FnOnce() + 'static) {
    hooks::set(Point::BetweenStatAndOpen, || {});
    hooks::set(Point::BetweenStatAndOpen, action);
}

#[test]
fn a_subfolder_that_goes_away_or_becomes_a_link_while_measured_is_left_out() {
    // Taken away between the look and the open.
    let s = sandbox();
    s.mkdir("t/sub");
    s.write("t/sub/f", 600);
    let (from, away) = (s.path("t/sub"), s.path("sub-away"));
    after_the_top_folder(move || {
        fs::rename(&from, &away).unwrap();
    });
    assert_eq!(s.measure("t"), Ok(measured(0, 1, false)));
    assert!(!hooks::pending());

    // Swapped for a link to the folder with the large file.
    let s = sandbox();
    s.mkdir("t/sub");
    s.write("t/sub/f", 600);
    let (from, away) = (s.path("t/sub"), s.path("sub-away"));
    let outside = s.outside();
    after_the_top_folder(move || {
        fs::rename(&from, &away).unwrap();
        symlink(&outside, &from).unwrap();
    });
    assert_eq!(s.measure("t"), Ok(measured(0, 1, false)));
    assert!(!hooks::pending());

    // Swapped for another folder: not the one that was looked at.
    let s = sandbox();
    s.mkdir("t/sub");
    s.mkdir("other");
    s.write("other/g", 9_000);
    let (from, away, other) = (s.path("t/sub"), s.path("sub-away"), s.path("other"));
    after_the_top_folder(move || {
        fs::rename(&from, &away).unwrap();
        fs::rename(&other, &from).unwrap();
    });
    assert_eq!(s.measure("t"), Ok(measured(0, 1, false)));
    assert!(!hooks::pending());
}

#[test]
fn sizes_are_added_without_overflow() {
    let mut out = measured(u64::MAX - 5, 0, true);
    out.bytes = out.bytes.saturating_add(10);
    assert_eq!(out.bytes, u64::MAX);
    // The walk adds the same way: two sparse files that are together larger than any disk
    // of today still give a number.
    let s = sandbox();
    s.mkdir("t");
    for name in ["a", "b"] {
        let file = fs::File::create(s.path(&format!("t/{name}"))).unwrap();
        if file.set_len(1 << 40).is_err() {
            eprintln!("this file system has no sparse files: the large-file case did not run");
            return;
        }
    }
    assert_eq!(s.measure("t"), Ok(measured(1 << 41, 2, true)));
}

impl Sandbox {
    /// The measure, and how many names the walk read from listings.
    fn reading(&self, path: &str, max_entries: u64, max_depth: u32) -> (TreeMeasure, u64) {
        let limits = TreeLimits {
            max_entries,
            max_depth,
        };
        self.root
            .measure_tree_reading(&RelPath::parse(path).unwrap(), limits)
            .unwrap()
    }
}

#[test]
fn a_wide_and_deep_tree_is_read_only_as_far_as_the_one_budget_goes() {
    let s = sandbox();
    // Ten levels, each with 40 files and one folder: 410 names.
    let mut dir = String::from("t");
    for _ in 0..10 {
        s.mkdir(&format!("{dir}/d"));
        for n in 0..40 {
            s.write(&format!("{dir}/f{n:02}"), 7);
        }
        dir.push_str("/d");
    }
    let (got, names_read) = s.reading("t", 50, 64);
    assert_eq!((got.entries, got.complete), (50, false));
    // The first level is read whole, the second as far as the budget goes. Which names come
    // first is up to the system, so one of the fifty may be the second folder.
    assert!(got.bytes == 49 * 7 || got.bytes == 48 * 7, "{got:?}");
    // The look at the top folder, the fifty, and the one name too many. Not 41 per level.
    assert!(names_read <= 52, "{names_read} names were read");

    // A budget smaller than one level: the other levels are never listed.
    let (got, names_read) = s.reading("t", 5, 64);
    assert_eq!((got.entries, got.complete), (5, false));
    assert!(names_read <= 7, "{names_read} names were read");
    let (got, names_read) = s.reading("t", 0, 64);
    assert_eq!(got, measured(0, 0, false));
    assert!(names_read <= 2, "{names_read} names were read");

    // Within the limits the sum is exact, and a tree that just fits is complete.
    for limit in [410, 411, 200_000] {
        let (got, names_read) = s.reading("t", limit, 64);
        assert_eq!(got, measured(400 * 7, 410, true), "limit {limit}");
        assert_eq!(names_read, 411, "limit {limit}");
    }
    let (got, names_read) = s.reading("t", 409, 64);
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
            s.write(&format!("t/d{d:02}/f{n:02}"), 3);
        }
    }
    // The twenty folders, then ten files of the first one that is entered.
    let (got, names_read) = s.reading("t", 30, 64);
    assert_eq!(got, measured(30, 30, false));
    // The other nineteen folders are not even asked for one name.
    assert!(names_read <= 32, "{names_read} names were read");
    // A budget that ends exactly with a folder: the next folder shows there is more.
    let (got, names_read) = s.reading("t", 40, 64);
    assert_eq!(got, measured(60, 40, false));
    assert!(names_read <= 42, "{names_read} names were read");
    let (got, names_read) = s.reading("t", 420, 64);
    assert_eq!(got, measured(1_200, 420, true));
    assert_eq!(names_read, 421);
}

#[test]
fn a_folder_below_the_depth_limit_is_not_read() {
    let s = sandbox();
    s.mkdir("t/l1");
    for n in 0..300 {
        s.write(&format!("t/l1/f{n:03}"), 5);
    }
    // The look at the top folder, `l1`, and one name in it that says it is not empty.
    let (got, names_read) = s.reading("t", 100_000, 1);
    assert_eq!(got, measured(0, 1, false));
    assert_eq!(names_read, 3);
    // No level at all: one look, one name.
    let (got, names_read) = s.reading("t", 100_000, 0);
    assert_eq!(got, measured(0, 0, false));
    assert_eq!(names_read, 2);
    // One level more and all of it is read.
    let (got, names_read) = s.reading("t", 100_000, 2);
    assert_eq!(got, measured(1_500, 301, true));
    assert_eq!(names_read, 302);
    // The name that is looked at below the depth limit comes from the same budget.
    let (got, names_read) = s.reading("t", 1, 1);
    assert_eq!(got, measured(0, 1, false));
    assert_eq!(names_read, 3);
}
