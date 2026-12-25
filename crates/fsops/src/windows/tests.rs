//! Every test works inside a temporary folder that it creates and that is removed afterwards.
//! The tests prepare and inspect that folder with `std::fs`. The code under test never gets an
//! absolute path except to open the sandbox.
//!
//! Links are made in two ways. A junction needs no special right, so every link test uses
//! one. A symbolic link needs a right that not every account has: where Windows refuses to
//! make one, the test says so on its output and goes on with the junction alone.

use super::hooks::{self, Point};
use super::*;
use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER};
use std::fs;
use tempfile::TempDir;

pub(super) struct Sandbox {
    pub(super) root: FsRoot,
    pub(super) permit: MutationPermit,
    /// The last field, so that it is dropped last: Windows removes a folder only when no
    /// handle below it is open any more, and the removal of a temporary folder fails silently.
    pub(super) tmp: TempDir,
}

/// A sandbox in `<temp>/root`. `<temp>/outside` is a folder next to it that nothing may touch.
pub(super) fn sandbox() -> Sandbox {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("root");
    fs::create_dir(&dir).unwrap();
    let outside = tmp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), b"do not touch").unwrap();
    let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    let root = FsRoot::create_sandbox(&dir, &permit).unwrap();
    Sandbox { tmp, root, permit }
}

impl Sandbox {
    pub(super) fn path(&self, rel: &str) -> PathBuf {
        let mut path = self.tmp.path().join("root");
        path.extend(rel.split('/'));
        path
    }

    pub(super) fn outside(&self) -> PathBuf {
        self.tmp.path().join("outside")
    }

    pub(super) fn mkdir(&self, rel: &str) {
        fs::create_dir_all(self.path(rel)).unwrap();
    }

    pub(super) fn write(&self, rel: &str, bytes: &[u8]) {
        fs::write(self.path(rel), bytes).unwrap();
    }

    pub(super) fn id(&self, rel_path: &str) -> FileIdentity {
        self.root.stat(&rel(rel_path)).unwrap().identity
    }

    pub(super) fn outside_is_untouched(&self) {
        let names: Vec<_> = fs::read_dir(self.outside())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["secret.txt"]);
        assert_eq!(
            fs::read(self.outside().join("secret.txt")).unwrap(),
            b"do not touch"
        );
    }
}

pub(super) fn rel(text: &str) -> RelPath {
    RelPath::parse(text).unwrap()
}

pub(super) fn limits() -> TreeLimits {
    TreeLimits::default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LinkKind {
    Junction,
    Symlink,
}

/// Makes a junction from `link` to the folder `target`. Needs no special right.
pub(super) fn junction(target: &Path, link: &Path) {
    let system = std::env::var_os("SystemRoot").expect("SystemRoot is set on Windows");
    let cmd = PathBuf::from(system).join("System32").join("cmd.exe");
    let done = std::process::Command::new(cmd)
        .arg("/d")
        .arg("/c")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "mklink /J failed: {}",
        String::from_utf8_lossy(&done.stderr)
    );
}

/// Makes a link of `kind` to a folder. False when this account may not make symbolic links.
pub(super) fn link_dir(kind: LinkKind, target: &Path, link: &Path) -> bool {
    match kind {
        LinkKind::Junction => {
            junction(target, link);
            true
        }
        LinkKind::Symlink => match std::os::windows::fs::symlink_dir(target, link) {
            Ok(()) => true,
            // ERROR_PRIVILEGE_NOT_HELD
            Err(e) if e.raw_os_error() == Some(1314) => {
                eprintln!("note: this account may not make symbolic links, junction only");
                false
            }
            Err(e) => panic!("symlink_dir: {e}"),
        },
    }
}

pub(super) const KINDS: [LinkKind; 2] = [LinkKind::Junction, LinkKind::Symlink];

// ---- opening a root ----

#[test]
fn create_sandbox_writes_the_marker_and_open_sandbox_needs_it() {
    let s = sandbox();
    assert_eq!(s.root.mode(), RootMode::Sandbox);
    let marker = fs::read_to_string(s.path(SANDBOX_MARKER)).unwrap();
    assert_eq!(marker, format!("{SANDBOX_MARKER_LINE}\n"));
    let again = FsRoot::open_sandbox(&s.tmp.path().join("root")).unwrap();
    assert_eq!(again.identity(), s.root.identity());
    assert_eq!(again.mode(), RootMode::Sandbox);
}

#[test]
fn a_folder_without_the_right_marker_is_not_a_sandbox() {
    let tmp = tempfile::tempdir().unwrap();
    let open = |dir: &Path| FsRoot::open_sandbox(dir).map(|_| ()).unwrap_err();
    assert_eq!(open(tmp.path()), FsError::NotASandbox);
    assert_eq!(open(&tmp.path().join("missing")), FsError::NotFound);
    // A wrong first line.
    let wrong = tmp.path().join("wrong");
    fs::create_dir(&wrong).unwrap();
    fs::write(wrong.join(SANDBOX_MARKER), "something else\n").unwrap();
    assert_eq!(open(&wrong), FsError::NotASandbox);
    // A folder under the marker's name.
    let folder = tmp.path().join("folder");
    fs::create_dir_all(folder.join(SANDBOX_MARKER)).unwrap();
    assert_eq!(open(&folder), FsError::NotASandbox);
    // A file is no folder.
    fs::write(tmp.path().join("file"), b"x").unwrap();
    assert!(FsRoot::open_sandbox(&tmp.path().join("file")).is_err());
}

#[test]
fn create_sandbox_needs_an_empty_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    fs::write(tmp.path().join("mine.txt"), b"keep").unwrap();
    assert_eq!(
        FsRoot::create_sandbox(tmp.path(), &permit)
            .map(|_| ())
            .unwrap_err(),
        FsError::AlreadyExists
    );
    assert!(!tmp.path().join(SANDBOX_MARKER).exists());
    assert_eq!(fs::read(tmp.path().join("mine.txt")).unwrap(), b"keep");
}

#[test]
fn display_path_stays_below_the_root() {
    let s = sandbox();
    assert_eq!(
        s.root.display_path(&RelPath::root()),
        s.tmp.path().join("root")
    );
    assert_eq!(s.root.display_path(&rel("a/b")), s.path("a/b"));
}

// ---- reading ----

#[test]
fn stat_reports_the_object_itself() {
    let s = sandbox();
    s.mkdir("dir");
    s.write("dir/file.txt", b"hello");
    let root = s.root.stat(&RelPath::root()).unwrap();
    assert_eq!(root.kind, ObjectKind::Directory);
    assert_eq!(root.identity, s.root.identity());
    let dir = s.root.stat(&rel("dir")).unwrap();
    assert_eq!(dir.kind, ObjectKind::Directory);
    assert_eq!((dir.size, dir.mtime_ns), (0, 0));
    let file = s.root.stat(&rel("dir/file.txt")).unwrap();
    assert_eq!(file.kind, ObjectKind::File);
    assert_eq!(file.size, 5);
    assert!(
        file.mtime_ns > 1_600_000_000_000_000_000,
        "{}",
        file.mtime_ns
    );
    assert_eq!(file.nlink, 1);
    // The identity is stable, differs between objects, and lies on the root's volume.
    assert_eq!(s.id("dir/file.txt"), file.identity);
    assert_ne!(file.identity, dir.identity);
    assert_ne!(dir.identity, root.identity);
    assert_eq!(file.identity.dev, root.identity.dev);
    // A second name for the same file is the same object with two links.
    fs::hard_link(s.path("dir/file.txt"), s.path("dir/twin.txt")).unwrap();
    let twin = s.root.stat(&rel("dir/twin.txt")).unwrap();
    assert_eq!(twin.identity, file.identity);
    assert_eq!(twin.nlink, 2);
    assert_eq!(s.root.stat(&rel("missing")).unwrap_err(), FsError::NotFound);
    assert_eq!(
        s.root.stat(&rel("dir/file.txt/below")).unwrap_err(),
        FsError::NotADirectory
    );
}

#[test]
fn a_link_is_seen_as_a_link_and_never_as_what_it_points_to() {
    for kind in KINDS {
        let s = sandbox();
        if !link_dir(kind, &s.outside(), &s.path("link")) {
            continue;
        }
        let stat = s.root.stat(&rel("link")).unwrap();
        assert_eq!(stat.kind, ObjectKind::Symlink, "{kind:?}");
        let listed = s.root.list_dir(&RelPath::root()).unwrap();
        let names: Vec<(&str, ObjectKind)> =
            listed.iter().map(|(n, st)| (n.as_str(), st.kind)).collect();
        assert_eq!(
            names,
            [
                (SANDBOX_MARKER, ObjectKind::File),
                ("link", ObjectKind::Symlink)
            ],
            "{kind:?}"
        );
        s.outside_is_untouched();
    }
}

#[test]
fn list_dir_is_sorted() {
    let s = sandbox();
    s.mkdir("b");
    s.write("a.txt", b"1");
    s.write("c.txt", b"22");
    let listed = s.root.list_dir(&RelPath::root()).unwrap();
    let names: Vec<&str> = listed.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, [SANDBOX_MARKER, "a.txt", "b", "c.txt"]);
    assert_eq!(listed[3].1.size, 2);
    assert!(s.root.list_dir(&rel("b")).unwrap().is_empty());
    assert_eq!(
        s.root.list_dir(&rel("a.txt")).unwrap_err(),
        FsError::NotADirectory
    );
    assert_eq!(
        s.root.list_dir(&rel("gone")).unwrap_err(),
        FsError::NotFound
    );
}

#[test]
fn identities_on_path_names_every_folder_on_the_way() {
    let s = sandbox();
    s.mkdir("a/b");
    s.write("a/b/f", b"x");
    let ids = s.root.identities_on_path(&rel("a/b/f")).unwrap();
    assert_eq!(
        ids,
        [s.root.identity(), s.id("a"), s.id("a/b"), s.id("a/b/f")]
    );
    assert_eq!(
        s.root.identities_on_path(&RelPath::root()).unwrap(),
        [s.root.identity()]
    );
}

#[test]
fn read_file_reads_only_small_regular_files() {
    let s = sandbox();
    s.mkdir("dir");
    s.write("f", b"12345");
    assert_eq!(s.root.read_file(&rel("f"), 5).unwrap(), b"12345");
    assert_eq!(
        s.root.read_file(&rel("f"), 4).unwrap_err(),
        FsError::TooLarge
    );
    assert!(matches!(
        s.root.read_file(&rel("dir"), 9).unwrap_err(),
        FsError::Io { .. }
    ));
    assert!(matches!(
        s.root.read_file(&RelPath::root(), 9).unwrap_err(),
        FsError::Io { .. }
    ));
    assert_eq!(
        s.root.read_file(&rel("gone"), 9).unwrap_err(),
        FsError::NotFound
    );
    // A link to a file is refused, not read through.
    match std::os::windows::fs::symlink_file(s.outside().join("secret.txt"), s.path("link")) {
        Ok(()) => assert_eq!(
            s.root.read_file(&rel("link"), 99).unwrap_err(),
            FsError::SymlinkInPath
        ),
        Err(e) if e.raw_os_error() == Some(1314) => {
            eprintln!("note: this account may not make symbolic links, not tested here");
        }
        Err(e) => panic!("symlink_file: {e}"),
    }
}

// ---- links ----

/// Every operation, on a path that goes through `a`.
fn every_operation(s: &Sandbox) -> Vec<(&'static str, Result<(), FsError>)> {
    let p = &s.permit;
    let below = rel("a/b/x");
    let dir = rel("a/b");
    vec![
        ("stat", s.root.stat(&below).map(|_| ())),
        ("list_dir", s.root.list_dir(&dir).map(|_| ())),
        ("identities", s.root.identities_on_path(&below).map(|_| ())),
        ("snapshot", s.root.snapshot_tree(&dir, limits()).map(|_| ())),
        (
            "fingerprint",
            s.root.fingerprint(&below, limits()).map(|_| ()),
        ),
        ("read_file", s.root.read_file(&below, 99).map(|_| ())),
        (
            "create_dir",
            s.root.create_private_dir(p, &below).map(|_| ()),
        ),
        ("write_new", s.root.write_new_file(p, &below, b"x")),
        ("append", s.root.append_durable(p, &below, b"x")),
        ("lock_file", s.root.open_lock_file(p, &below).map(|_| ())),
        (
            "private_dir",
            s.root.open_private_dir(p, &dir, "marker").map(|_| ()),
        ),
        (
            "rename_from",
            s.root
                .rename_noreplace(p, &below, &rel("free-name"), s.root.identity()),
        ),
        (
            "rename_to",
            s.root
                .rename_noreplace(p, &rel("movable"), &below, s.id("movable")),
        ),
    ]
}

#[test]
fn a_link_is_refused_at_every_position_of_the_path() {
    for kind in KINDS {
        // `a` is a link to a folder outside the root that holds `b`.
        let s = sandbox();
        fs::create_dir(s.outside().join("b")).unwrap();
        if !link_dir(kind, &s.outside(), &s.path("a")) {
            continue;
        }
        s.write("movable", b"stay");
        for (name, result) in every_operation(&s) {
            assert_eq!(result, Err(FsError::SymlinkInPath), "{kind:?} {name}");
        }
        assert!(!s.outside().join("b").join("x").exists());

        // `a` is real and `a/b` is the link.
        let s = sandbox();
        s.mkdir("a");
        if !link_dir(kind, &s.outside(), &s.path("a/b")) {
            continue;
        }
        s.write("movable", b"stay");
        for (name, result) in every_operation(&s) {
            assert_eq!(result, Err(FsError::SymlinkInPath), "{kind:?} {name}");
        }
        assert_eq!(fs::read(s.path("movable")).unwrap(), b"stay");
        s.outside_is_untouched();
    }
}

#[test]
fn a_link_as_the_last_name_is_never_written_through() {
    for kind in KINDS {
        let s = sandbox();
        if !link_dir(kind, &s.outside(), &s.path("link")) {
            continue;
        }
        let p = &s.permit;
        assert_eq!(
            s.root.write_new_file(p, &rel("link"), b"x").unwrap_err(),
            FsError::AlreadyExists,
            "{kind:?}"
        );
        assert_eq!(
            s.root.append_durable(p, &rel("link"), b"x").unwrap_err(),
            FsError::SymlinkInPath
        );
        assert_eq!(
            s.root
                .open_lock_file(p, &rel("link"))
                .map(|_| ())
                .unwrap_err(),
            FsError::SymlinkInPath
        );
        assert_eq!(
            s.root.create_private_dir(p, &rel("link")).unwrap_err(),
            FsError::AlreadyExists
        );
        assert_eq!(
            s.root.list_dir(&rel("link")).unwrap_err(),
            FsError::SymlinkInPath
        );
        s.outside_is_untouched();
    }
}

#[test]
fn a_folder_swapped_for_a_link_after_the_check_is_refused() {
    for kind in KINDS {
        let s = sandbox();
        s.mkdir("a/b");
        s.write("a/b/f", b"inside");
        // Whether this account can make the link is tried somewhere harmless first.
        if !link_dir(kind, &s.outside(), &s.path("probe")) {
            continue;
        }
        fs::remove_dir(s.path("probe")).unwrap();
        let (a, parked, outside) = (s.path("a"), s.path("parked"), s.outside());
        fs::create_dir(outside.join("b")).unwrap();
        fs::write(outside.join("b").join("f"), b"outside").unwrap();
        hooks::set(Point::BetweenStatAndOpen, move || {
            fs::rename(&a, &parked).unwrap();
            assert!(link_dir(kind, &outside, &a));
        });
        assert_eq!(
            s.root.read_file(&rel("a/b/f"), 99).unwrap_err(),
            FsError::SymlinkInPath,
            "{kind:?}"
        );
        assert!(!hooks::pending());
        // The same swap during a write: nothing arrives outside.
        fs::remove_dir(s.path("a")).unwrap();
        fs::rename(s.path("parked"), s.path("a")).unwrap();
        let (a, parked, outside) = (s.path("a"), s.path("parked"), s.outside());
        hooks::set(Point::BetweenStatAndOpen, move || {
            fs::rename(&a, &parked).unwrap();
            assert!(link_dir(kind, &outside, &a));
        });
        assert_eq!(
            s.root
                .write_new_file(&s.permit, &rel("a/new"), b"x")
                .unwrap_err(),
            FsError::SymlinkInPath,
            "{kind:?}"
        );
        assert!(!hooks::pending());
        assert!(!s.outside().join("new").exists());
        assert!(!s.path("parked/new").exists());
    }
}

#[test]
fn a_folder_swapped_for_another_folder_after_the_check_is_refused() {
    let s = sandbox();
    s.mkdir("a");
    s.mkdir("other");
    let (a, parked, other) = (s.path("a"), s.path("parked"), s.path("other"));
    hooks::set(Point::BetweenStatAndOpen, move || {
        fs::rename(&a, &parked).unwrap();
        fs::rename(&other, &a).unwrap();
    });
    assert_eq!(
        s.root
            .write_new_file(&s.permit, &rel("a/new"), b"x")
            .unwrap_err(),
        FsError::IdentityChanged
    );
    assert!(!hooks::pending());
    assert!(!s.path("a/new").exists());
    assert!(!s.path("parked/new").exists());
}

// ---- names Windows reads differently ----

#[test]
fn names_that_windows_would_read_differently_are_refused() {
    let s = sandbox();
    s.write("file.txt", b"data");
    s.mkdir("dir");
    let p = &s.permit;
    for name in [
        "file.txt:stream",
        "file.txt::$DATA",
        "dir.",
        "dir ",
        "file.txt.",
        "nul",
        "NUL.txt",
        "con",
        "COM1",
        "a*",
        "a?b",
        "a<b",
        "a|b",
        "a\"b",
    ] {
        let path = RelPath::new([name]).unwrap();
        let invalid = |r: Result<(), FsError>| {
            assert!(
                matches!(
                    r,
                    Err(FsError::Io {
                        kind: ErrorKind::InvalidInput,
                        ..
                    })
                ),
                "{name:?}: {r:?}"
            );
        };
        invalid(s.root.stat(&path).map(|_| ()));
        invalid(s.root.read_file(&path, 99).map(|_| ()));
        invalid(s.root.write_new_file(p, &path, b"x"));
        invalid(s.root.append_durable(p, &path, b"x"));
        invalid(s.root.create_private_dir(p, &path).map(|_| ()));
        invalid(s.root.open_lock_file(p, &path).map(|_| ()));
        invalid(s.root.list_dir(&path).map(|_| ()));
        let deeper = RelPath::new([name, "x"]).unwrap();
        invalid(s.root.write_new_file(p, &deeper, b"x"));
    }
    // Nothing was written anywhere, not into another stream of the file either.
    assert_eq!(fs::read(s.path("file.txt")).unwrap(), b"data");
    let names: Vec<_> = s
        .root
        .list_dir(&RelPath::root())
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(names, [SANDBOX_MARKER, "dir", "file.txt"]);
}

#[test]
fn a_name_that_differs_only_in_case_counts_as_taken() {
    let s = sandbox();
    s.write("Notes.txt", b"mine");
    assert_eq!(
        s.root
            .write_new_file(&s.permit, &rel("notes.TXT"), b"other")
            .unwrap_err(),
        FsError::AlreadyExists
    );
    assert_eq!(fs::read(s.path("Notes.txt")).unwrap(), b"mine");
    s.mkdir("Folder");
    assert_eq!(
        s.root
            .create_private_dir(&s.permit, &rel("FOLDER"))
            .unwrap_err(),
        FsError::AlreadyExists
    );
}

// ---- trees ----

#[test]
fn a_snapshot_counts_and_follows_nothing() {
    for kind in KINDS {
        let s = sandbox();
        s.mkdir("top/sub");
        s.write("top/a.txt", b"123");
        s.write("top/sub/b.txt", b"45");
        fs::write(s.outside().join("big.bin"), vec![0u8; 5000]).unwrap();
        if !link_dir(kind, &s.outside(), &s.path("top/link")) {
            continue;
        }
        let snap = s.root.snapshot_tree(&rel("top"), limits()).unwrap();
        // a.txt, link, sub, sub/b.txt. Nothing of what the link points to.
        assert_eq!(snap.summary.entries, 4, "{kind:?}");
        assert_eq!(snap.summary.bytes, 5);
        assert_eq!(snap.hard_linked_files, 0);
        assert_eq!(snap.summary.digest.len(), 64);
    }
}

#[test]
fn a_snapshot_is_the_same_until_something_changes() {
    let s = sandbox();
    s.mkdir("top/sub");
    s.write("top/a.txt", b"123");
    let first = s.root.snapshot_tree(&rel("top"), limits()).unwrap();
    assert_eq!(s.root.snapshot_tree(&rel("top"), limits()).unwrap(), first);
    // A rename of the top folder keeps the digest: its own name is not part of it.
    fs::rename(s.path("top"), s.path("moved")).unwrap();
    assert_eq!(
        s.root.snapshot_tree(&rel("moved"), limits()).unwrap(),
        first
    );
    s.write("moved/sub/new.txt", b"x");
    let second = s.root.snapshot_tree(&rel("moved"), limits()).unwrap();
    assert_ne!(second.summary.digest, first.summary.digest);
    assert_eq!(second.summary.entries, first.summary.entries + 1);
    // A second name for a file is counted.
    fs::hard_link(s.path("moved/a.txt"), s.path("moved/twin.txt")).unwrap();
    let third = s.root.snapshot_tree(&rel("moved"), limits()).unwrap();
    assert_eq!(third.hard_linked_files, 2);
}

#[test]
fn tree_limits_stop_a_walk() {
    let s = sandbox();
    s.mkdir("top/1/2/3");
    for i in 0..5 {
        s.write(&format!("top/f{i}"), b"x");
    }
    let few = TreeLimits {
        max_entries: 3,
        max_depth: 64,
    };
    assert_eq!(
        s.root.snapshot_tree(&rel("top"), few).unwrap_err(),
        FsError::TooLarge
    );
    let shallow = TreeLimits {
        max_entries: 1000,
        max_depth: 2,
    };
    assert_eq!(
        s.root.snapshot_tree(&rel("top"), shallow).unwrap_err(),
        FsError::TooLarge
    );
    assert!(s.root.snapshot_tree(&rel("top"), limits()).is_ok());
}

#[test]
fn a_fingerprint_says_what_the_object_is() {
    let s = sandbox();
    s.mkdir("dir");
    s.write("dir/f", b"abc");
    let file = s.root.fingerprint(&rel("dir/f"), limits()).unwrap();
    assert_eq!(file.kind, ObjectKind::File);
    assert_eq!(file.size, 3);
    assert_eq!(file.identity, s.id("dir/f"));
    assert!(file.tree.is_none());
    let dir = s.root.fingerprint(&rel("dir"), limits()).unwrap();
    assert_eq!(dir.kind, ObjectKind::Directory);
    let tree = dir.tree.unwrap();
    assert_eq!((tree.entries, tree.bytes), (1, 3));
    assert_eq!(
        s.root.fingerprint(&rel("dir"), limits()).unwrap().tree,
        Some(tree)
    );
}

// ---- changing ----

#[test]
fn create_private_dir_makes_one_folder_and_never_replaces() {
    let s = sandbox();
    let id = s.root.create_private_dir(&s.permit, &rel("data")).unwrap();
    assert!(s.path("data").is_dir());
    assert_eq!(id, s.id("data"));
    assert_eq!(
        s.root
            .create_private_dir(&s.permit, &rel("data"))
            .unwrap_err(),
        FsError::AlreadyExists
    );
    // The parent must be there.
    assert_eq!(
        s.root
            .create_private_dir(&s.permit, &rel("missing/data"))
            .unwrap_err(),
        FsError::NotFound
    );
    assert!(matches!(
        s.root
            .create_private_dir(&s.permit, &RelPath::root())
            .unwrap_err(),
        FsError::Io { .. }
    ));
}

#[test]
fn write_new_file_never_replaces() {
    let s = sandbox();
    s.root
        .write_new_file(&s.permit, &rel("new.txt"), b"first")
        .unwrap();
    assert_eq!(fs::read(s.path("new.txt")).unwrap(), b"first");
    assert_eq!(
        s.root
            .write_new_file(&s.permit, &rel("new.txt"), b"second")
            .unwrap_err(),
        FsError::AlreadyExists
    );
    assert_eq!(fs::read(s.path("new.txt")).unwrap(), b"first");
    s.mkdir("dir");
    assert_eq!(
        s.root
            .write_new_file(&s.permit, &rel("dir"), b"x")
            .unwrap_err(),
        FsError::AlreadyExists
    );
}

#[test]
fn append_durable_adds_to_the_end() {
    let s = sandbox();
    let log = rel("journal.log");
    s.root.append_durable(&s.permit, &log, b"one\n").unwrap();
    s.root.append_durable(&s.permit, &log, b"two\n").unwrap();
    assert_eq!(fs::read(s.path("journal.log")).unwrap(), b"one\ntwo\n");
    s.mkdir("dir");
    assert!(matches!(
        s.root
            .append_durable(&s.permit, &rel("dir"), b"x")
            .unwrap_err(),
        FsError::Io { .. }
    ));
}

#[test]
fn a_lock_file_is_made_once_and_opened_again() {
    let s = sandbox();
    let lock = rel("app.lock");
    let first = s.root.open_lock_file(&s.permit, &lock).unwrap();
    let id = s.id("app.lock");
    assert_eq!(fs::metadata(s.path("app.lock")).unwrap().len(), 0);
    let second = s.root.open_lock_file(&s.permit, &lock).unwrap();
    assert_eq!(s.id("app.lock"), id);
    drop((first, second));
    s.mkdir("dir");
    assert!(matches!(
        s.root.open_lock_file(&s.permit, &rel("dir")).unwrap_err(),
        FsError::Io { .. }
    ));
}

// The tests of the move and of the purge are in `move_tests.rs`.

// ---- a folder of our own ----

pub(super) fn private(s: &Sandbox) -> PrivateDir {
    s.root.create_private_dir(&s.permit, &rel("own")).unwrap();
    s.root
        .write_new_file(&s.permit, &rel("own/marker"), b"ours\n")
        .unwrap();
    s.root
        .open_private_dir(&s.permit, &rel("own"), "marker")
        .unwrap()
}

#[test]
fn a_private_dir_needs_its_marker_file() {
    let s = sandbox();
    s.mkdir("plain");
    let open = |path: &str, marker: &str| {
        s.root
            .open_private_dir(&s.permit, &rel(path), marker)
            .map(|_| ())
    };
    assert_eq!(open("plain", "marker"), Err(FsError::NotASandbox));
    assert_eq!(open("missing", "marker"), Err(FsError::NotFound));
    s.mkdir("plain/marker");
    assert_eq!(open("plain", "marker"), Err(FsError::NotASandbox));
    assert!(matches!(open("plain", "a/b"), Err(FsError::Io { .. })));
    assert!(matches!(open("plain", "m:x"), Err(FsError::Io { .. })));
    assert!(matches!(
        s.root
            .open_private_dir(&s.permit, &RelPath::root(), "marker")
            .map(|_| ()),
        Err(FsError::Io { .. })
    ));
    let own = private(&s);
    assert_eq!(own.identity(), s.id("own"));
    assert_eq!(own.path(), &rel("own"));
}

#[test]
fn the_marker_is_protected_under_every_spelling() {
    // Names on Windows ignore letter case, and a long name has a short form too. The marker
    // is known by what it is, not by its text.
    let s = sandbox();
    s.mkdir("own");
    s.root
        .write_new_file(&s.permit, &rel("own/.spidercleaner-recovery"), b"ours\n")
        .unwrap();
    s.write("own/other.txt", b"x");
    let own = s
        .root
        .open_private_dir(&s.permit, &rel("own"), ".spidercleaner-recovery")
        .unwrap();
    let marker = s.path("own/.spidercleaner-recovery");
    let mut spellings = vec![
        ".spidercleaner-recovery".to_owned(),
        ".SPIDERCLEANER-RECOVERY".to_owned(),
        ".SpiderCleaner-Recovery".to_owned(),
    ];
    // The short name, if this volume makes them. `SPIDER~1` is what NTFS gives the first
    // such name of a folder; it counts only when it really is the marker.
    for short in ["SPIDER~1", "SPIDER~2"] {
        let same = fs::read(s.path(&format!("own/{short}"))).is_ok_and(|b| b == b"ours\n");
        if same {
            spellings.push(short.to_owned());
        }
    }
    println!("spellings of the marker that were tried: {spellings:?}");
    for name in &spellings {
        assert_eq!(
            own.remove_file(&s.permit, &rel(name)).unwrap_err(),
            FsError::PermissionDenied,
            "{name}"
        );
        assert_eq!(
            own.remove_tree(&s.permit, &rel(name)).unwrap_err(),
            FsError::PermissionDenied,
            "{name}"
        );
        assert!(marker.is_file(), "the marker was removed as {name}");
    }
    // Another file is still removed, also in another letter case.
    own.remove_file(&s.permit, &rel("OTHER.TXT")).unwrap();
    assert!(!s.path("own/other.txt").exists());
    // A second name for the marker file (a hard link) is the marker too.
    if fs::hard_link(&marker, s.path("own/second-name")).is_ok() {
        assert_eq!(
            own.remove_file(&s.permit, &rel("second-name")).unwrap_err(),
            FsError::PermissionDenied
        );
    }
    // One path in the other is asked without letter case.
    assert!(matches!(
        s.root
            .rename_noreplace(&s.permit, &rel("own"), &rel("OWN/inside"), own.identity()),
        Err(FsError::Io { .. })
    ));
}

#[test]
fn only_one_file_or_an_empty_folder_is_removed_and_never_the_marker() {
    let s = sandbox();
    let own = private(&s);
    s.write("own/a.txt", b"x");
    s.mkdir("own/full");
    s.write("own/full/b.txt", b"y");
    s.mkdir("own/empty");
    let p = &s.permit;
    assert_eq!(
        own.remove_file(p, &rel("marker")).unwrap_err(),
        FsError::PermissionDenied
    );
    assert_eq!(
        own.remove_file(p, &rel("full")).unwrap_err(),
        FsError::IdentityChanged
    );
    assert_eq!(
        own.remove_file(p, &rel("gone")).unwrap_err(),
        FsError::NotFound
    );
    own.remove_file(p, &rel("a.txt")).unwrap();
    assert!(!s.path("own/a.txt").exists());
    assert_eq!(
        own.remove_empty_dir(p, &rel("full")).unwrap_err(),
        FsError::NotEmpty
    );
    assert!(s.path("own/full/b.txt").exists());
    assert_eq!(
        own.remove_empty_dir(p, &rel("marker")).unwrap_err(),
        FsError::NotADirectory
    );
    own.remove_empty_dir(p, &rel("empty")).unwrap();
    assert!(!s.path("own/empty").exists());
    assert!(s.path("own/marker").exists());
}

#[test]
fn a_link_inside_a_private_dir_is_not_removed_as_a_file_and_not_followed() {
    for kind in KINDS {
        let s = sandbox();
        let own = private(&s);
        if !link_dir(kind, &s.outside(), &s.path("own/link")) {
            continue;
        }
        assert_eq!(
            own.remove_file(&s.permit, &rel("link")).unwrap_err(),
            FsError::IdentityChanged,
            "{kind:?}"
        );
        assert_eq!(
            own.remove_empty_dir(&s.permit, &rel("link")).unwrap_err(),
            FsError::SymlinkInPath
        );
        assert_eq!(
            own.remove_file(&s.permit, &rel("link/secret.txt"))
                .unwrap_err(),
            FsError::SymlinkInPath
        );
        s.outside_is_untouched();
    }
}

#[test]
fn windows_has_no_owner_number() {
    let s = sandbox();
    assert_eq!(
        s.root.owner_uid(&RelPath::root()).unwrap_err(),
        FsError::Unsupported
    );
}

// ---- permits ----

#[test]
fn a_debug_build_cannot_get_a_real_roots_permit_at_all() {
    if cfg!(debug_assertions) {
        assert!(
            BuildSafety::current(spidercleaner_core::RELEASE_IDENTIFIER)
                .real_roots_permit()
                .is_err()
        );
    }
}

#[cfg(not(debug_assertions))]
#[test]
fn a_real_roots_permit_is_refused_by_a_sandbox_root() {
    let s = sandbox();
    let real = BuildSafety::current(spidercleaner_core::RELEASE_IDENTIFIER)
        .real_roots_permit()
        .unwrap();
    s.write("f", b"x");
    let id = s.id("f");
    let mismatch = Err(FsError::PermitMismatch);
    assert_eq!(
        s.root.create_private_dir(&real, &rel("d")).map(|_| ()),
        mismatch
    );
    assert_eq!(s.root.write_new_file(&real, &rel("n"), b"x"), mismatch);
    assert_eq!(s.root.append_durable(&real, &rel("n"), b"x"), mismatch);
    assert_eq!(
        s.root.open_lock_file(&real, &rel("n")).map(|_| ()),
        mismatch
    );
    assert_eq!(
        s.root.rename_noreplace(&real, &rel("f"), &rel("g"), id),
        mismatch
    );
    assert_eq!(
        s.root.open_private_dir(&real, &rel("d"), "m").map(|_| ()),
        mismatch
    );
    let own = private(&s);
    assert_eq!(own.remove_file(&real, &rel("x")), mismatch);
    assert_eq!(own.remove_empty_dir(&real, &rel("x")), mismatch);
    assert_eq!(own.remove_tree(&real, &rel("x")), mismatch);
    assert!(!s.path("d").exists() && !s.path("n").exists());
    // And a new sandbox cannot be made with it.
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(
        FsRoot::create_sandbox(tmp.path(), &real).map(|_| ()),
        Err(FsError::PermitMismatch)
    );
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}
