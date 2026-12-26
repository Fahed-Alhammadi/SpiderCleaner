//! Every test works inside a temporary folder that it creates and that is removed afterwards.
//! The tests prepare and inspect that folder with `std::fs`. The code under test never gets an
//! absolute path except to open the sandbox.

use super::hooks::{self, Point};
use super::*;
use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER};
use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use tempfile::TempDir;

struct Sandbox {
    tmp: TempDir,
    root: FsRoot,
    permit: MutationPermit,
}

/// A sandbox in `<temp>/root`. `<temp>/outside` is a folder next to it that nothing may touch.
fn sandbox() -> Sandbox {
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
    fn path(&self, rel: &str) -> PathBuf {
        self.tmp.path().join("root").join(rel)
    }

    fn outside(&self) -> PathBuf {
        self.tmp.path().join("outside")
    }

    fn mkdir(&self, rel: &str) {
        fs::create_dir_all(self.path(rel)).unwrap();
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        fs::write(self.path(rel), bytes).unwrap();
    }

    fn id(&self, rel_path: &str) -> FileIdentity {
        self.root.stat(&rel(rel_path)).unwrap().identity
    }

    fn outside_is_untouched(&self) {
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

/// Puts a socket at `rel_path`. It is made under a short name first, because the path of a
/// socket may not be long.
fn socket_at(s: &Sandbox, rel_path: &str) {
    let short = s.tmp.path().join("s");
    drop(UnixListener::bind(&short).unwrap());
    fs::rename(&short, s.path(rel_path)).unwrap();
}

fn rel(text: &str) -> RelPath {
    RelPath::parse(text).unwrap()
}

fn limits() -> TreeLimits {
    TreeLimits::default()
}

fn mode_of(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

// ---- opening a root ----

#[test]
fn create_sandbox_writes_the_marker_and_open_sandbox_needs_it() {
    let s = sandbox();
    assert_eq!(s.root.mode(), RootMode::Sandbox);
    assert_eq!(
        fs::read_to_string(s.path(SANDBOX_MARKER)).unwrap(),
        "spidercleaner-sandbox v1\n"
    );
    assert_eq!(mode_of(&s.path(SANDBOX_MARKER)), 0o600);
    let again = FsRoot::open_sandbox(&s.path("")).unwrap();
    assert_eq!(again.identity(), s.root.identity());
    assert_eq!(again.mode(), RootMode::Sandbox);
}

#[test]
fn a_folder_without_the_marker_is_not_a_sandbox() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(
        FsRoot::open_sandbox(tmp.path()).unwrap_err(),
        FsError::NotASandbox
    );
    // The folder next to a sandbox is not one either.
    let s = sandbox();
    assert_eq!(
        FsRoot::open_sandbox(&s.outside()).unwrap_err(),
        FsError::NotASandbox
    );
    assert_eq!(
        FsRoot::open_sandbox(s.tmp.path()).unwrap_err(),
        FsError::NotASandbox
    );
    assert_eq!(
        FsRoot::open_sandbox(&s.tmp.path().join("missing")).unwrap_err(),
        FsError::NotFound
    );
}

#[test]
fn a_wrong_marker_is_not_a_sandbox() {
    let tmp = tempfile::tempdir().unwrap();
    let marker = tmp.path().join(SANDBOX_MARKER);
    // wrong text
    for text in [
        "",
        "spidercleaner-sandbox v2\n",
        "x\nspidercleaner-sandbox v1\n",
        " spidercleaner-sandbox v1",
    ] {
        fs::write(&marker, text).unwrap();
        assert_eq!(
            FsRoot::open_sandbox(tmp.path()).unwrap_err(),
            FsError::NotASandbox,
            "{text:?}"
        );
    }
    // the right text opens, with or without a line end
    fs::write(&marker, "spidercleaner-sandbox v1").unwrap();
    assert!(FsRoot::open_sandbox(tmp.path()).is_ok());
    // a folder with the marker's name
    fs::remove_file(&marker).unwrap();
    fs::create_dir(&marker).unwrap();
    assert_eq!(
        FsRoot::open_sandbox(tmp.path()).unwrap_err(),
        FsError::NotASandbox
    );
    // a link to a real marker somewhere else
    fs::remove_dir(&marker).unwrap();
    let real = sandbox();
    symlink(real.path(SANDBOX_MARKER), &marker).unwrap();
    assert_eq!(
        FsRoot::open_sandbox(tmp.path()).unwrap_err(),
        FsError::NotASandbox
    );
}

#[test]
fn create_sandbox_needs_an_empty_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    fs::write(tmp.path().join("something"), b"x").unwrap();
    assert_eq!(
        FsRoot::create_sandbox(tmp.path(), &permit).unwrap_err(),
        FsError::AlreadyExists
    );
    assert!(!tmp.path().join(SANDBOX_MARKER).exists());
    assert_eq!(
        FsRoot::create_sandbox(&tmp.path().join("missing"), &permit).unwrap_err(),
        FsError::NotFound
    );
    // An existing sandbox cannot be created again.
    let s = sandbox();
    assert_eq!(
        FsRoot::create_sandbox(&s.path(""), &permit).unwrap_err(),
        FsError::AlreadyExists
    );
}

#[test]
fn display_path_stays_below_the_root() {
    let s = sandbox();
    assert_eq!(s.root.display_path(&RelPath::root()), s.path(""));
    assert_eq!(s.root.display_path(&rel("a/b c")), s.path("a").join("b c"));
    // No text can be turned into a path that leaves the root.
    for bad in ["/etc/passwd", "../outside", "a/../../outside", "a//b", "."] {
        assert!(RelPath::parse(bad).is_err(), "{bad}");
    }
}

// ---- reading ----

#[test]
fn stat_reports_the_object_itself() {
    let s = sandbox();
    s.mkdir("dir");
    s.write("file.txt", b"hello");
    symlink("file.txt", s.path("to-file")).unwrap();
    symlink(s.outside(), s.path("to-outside")).unwrap();
    symlink("nowhere", s.path("dangling")).unwrap();
    socket_at(&s, "sock");

    let root = s.root.stat(&RelPath::root()).unwrap();
    assert_eq!(root.kind, ObjectKind::Directory);
    assert_eq!(root.identity, s.root.identity());

    let dir = s.root.stat(&rel("dir")).unwrap();
    assert_eq!(
        (dir.kind, dir.size, dir.mtime_ns),
        (ObjectKind::Directory, 0, 0)
    );

    let file = s.root.stat(&rel("file.txt")).unwrap();
    assert_eq!((file.kind, file.size, file.nlink), (ObjectKind::File, 5, 1));
    assert!(file.mtime_ns > 1_600_000_000_000_000_000);
    let meta = fs::metadata(s.path("file.txt")).unwrap();
    assert_eq!(
        file.identity,
        FileIdentity {
            dev: meta.dev(),
            ino: meta.ino()
        }
    );

    for link in ["to-file", "to-outside", "dangling"] {
        let stat = s.root.stat(&rel(link)).unwrap();
        assert_eq!(
            (stat.kind, stat.size, stat.mtime_ns),
            (ObjectKind::Symlink, 0, 0),
            "{link}"
        );
        assert_ne!(stat.identity, file.identity);
    }
    assert_eq!(s.root.stat(&rel("sock")).unwrap().kind, ObjectKind::Other);
    assert_eq!(s.root.stat(&rel("missing")).unwrap_err(), FsError::NotFound);
    assert_eq!(
        s.root.stat(&rel("missing/deeper")).unwrap_err(),
        FsError::NotFound
    );
    assert_eq!(
        s.root.stat(&rel("file.txt/deeper")).unwrap_err(),
        FsError::NotADirectory
    );
}

#[test]
fn list_dir_is_sorted_and_follows_nothing() {
    let s = sandbox();
    s.mkdir("d/sub");
    s.write("d/b.txt", b"bb");
    s.write("d/a.txt", b"a");
    symlink(s.outside(), s.path("d/link")).unwrap();
    let entries = s.root.list_dir(&rel("d")).unwrap();
    let seen: Vec<(&str, ObjectKind, u64)> = entries
        .iter()
        .map(|(n, st)| (n.as_str(), st.kind, st.size))
        .collect();
    assert_eq!(
        seen,
        [
            ("a.txt", ObjectKind::File, 1),
            ("b.txt", ObjectKind::File, 2),
            ("link", ObjectKind::Symlink, 0),
            ("sub", ObjectKind::Directory, 0),
        ]
    );
    assert!(s.root.list_dir(&rel("d/sub")).unwrap().is_empty());
    let top: Vec<String> = s
        .root
        .list_dir(&RelPath::root())
        .unwrap()
        .into_iter()
        .map(|e| e.0)
        .collect();
    assert_eq!(top, [SANDBOX_MARKER, "d"]);
    assert_eq!(
        s.root.list_dir(&rel("d/link")).unwrap_err(),
        FsError::SymlinkInPath
    );
    assert_eq!(
        s.root.list_dir(&rel("d/a.txt")).unwrap_err(),
        FsError::NotADirectory
    );
    assert_eq!(
        s.root.list_dir(&rel("nope")).unwrap_err(),
        FsError::NotFound
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_name_that_is_not_utf8_is_left_out_of_a_listing_but_counted_in_a_tree() {
    use std::os::unix::ffi::OsStringExt;
    let s = sandbox();
    s.mkdir("d");
    s.write("d/ok", b"1");
    let odd = OsString::from_vec(vec![b'x', 0xff, 0xfe]);
    fs::write(s.path("d").join(&odd), b"22").unwrap();
    let names: Vec<String> = s
        .root
        .list_dir(&rel("d"))
        .unwrap()
        .into_iter()
        .map(|e| e.0)
        .collect();
    assert_eq!(names, ["ok"]);
    let snap = s.root.snapshot_tree(&rel("d"), limits()).unwrap();
    assert_eq!((snap.summary.entries, snap.summary.bytes), (2, 3));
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
    // The identity stays when the folder gets another name.
    fs::rename(s.path("a"), s.path("renamed")).unwrap();
    assert_eq!(s.root.identities_on_path(&rel("renamed/b/f")).unwrap(), ids);
    // A link as the last name is reported as the link. A link on the way is refused.
    symlink("renamed", s.path("link")).unwrap();
    assert_eq!(s.root.identities_on_path(&rel("link")).unwrap().len(), 2);
    assert_eq!(
        s.root.identities_on_path(&rel("link/b")).unwrap_err(),
        FsError::SymlinkInPath
    );
}

#[test]
fn read_file_reads_only_small_regular_files() {
    let s = sandbox();
    s.mkdir("d");
    s.write("d/f", b"12345");
    assert_eq!(s.root.read_file(&rel("d/f"), 5).unwrap(), b"12345");
    assert_eq!(s.root.read_file(&rel("d/f"), 1_000).unwrap(), b"12345");
    assert_eq!(
        s.root.read_file(&rel("d/f"), 4).unwrap_err(),
        FsError::TooLarge
    );
    assert_eq!(
        s.root.read_file(&rel("d/f"), 0).unwrap_err(),
        FsError::TooLarge
    );
    s.write("d/empty", b"");
    assert_eq!(s.root.read_file(&rel("d/empty"), 0).unwrap(), b"");
    assert_eq!(
        s.root.read_file(&rel("d/none"), 9).unwrap_err(),
        FsError::NotFound
    );
    let not_a_file = FsError::Io {
        op: "read_file",
        kind: ErrorKind::InvalidInput,
    };
    assert_eq!(s.root.read_file(&rel("d"), 9).unwrap_err(), not_a_file);
    assert_eq!(
        s.root.read_file(&RelPath::root(), 9).unwrap_err(),
        not_a_file
    );
    socket_at(&s, "d/sock");
    assert_eq!(s.root.read_file(&rel("d/sock"), 9).unwrap_err(), not_a_file);
    // A link to a file is not read, wherever it points.
    symlink("f", s.path("d/inner-link")).unwrap();
    symlink(s.outside().join("secret.txt"), s.path("d/outer-link")).unwrap();
    assert_eq!(
        s.root.read_file(&rel("d/inner-link"), 99).unwrap_err(),
        FsError::SymlinkInPath
    );
    assert_eq!(
        s.root.read_file(&rel("d/outer-link"), 99).unwrap_err(),
        FsError::SymlinkInPath
    );
}

// ---- links on the way ----

/// Runs every operation on a path and returns each result's error.
fn every_operation(
    s: &Sandbox,
    target: &RelPath,
    free_name: &RelPath,
) -> Vec<(&'static str, Option<FsError>)> {
    let p = &s.permit;
    let below = target.join("new").unwrap();
    let some_id = FileIdentity { dev: 0, ino: 0 };
    vec![
        ("stat below", s.root.stat(&below).err()),
        (
            "identities_on_path below",
            s.root.identities_on_path(&below).err(),
        ),
        ("list_dir", s.root.list_dir(target).err()),
        (
            "snapshot_tree",
            s.root.snapshot_tree(target, limits()).err(),
        ),
        (
            "fingerprint below",
            s.root.fingerprint(&below, limits()).err(),
        ),
        ("read_file below", s.root.read_file(&below, 10).err()),
        (
            "create_private_dir below",
            s.root.create_private_dir(p, &below).err(),
        ),
        (
            "write_new_file below",
            s.root.write_new_file(p, &below, b"x").err(),
        ),
        (
            "append_durable below",
            s.root.append_durable(p, &below, b"x").err(),
        ),
        (
            "rename from below",
            s.root.rename_noreplace(p, &below, free_name, some_id).err(),
        ),
        (
            "rename to below",
            s.root
                .rename_noreplace(p, &rel("movable"), &below, s.id("movable"))
                .err(),
        ),
        (
            "open_private_dir",
            s.root.open_private_dir(p, target, "marker").err(),
        ),
    ]
}

#[test]
fn a_link_is_refused_at_every_position_of_the_path() {
    // `a/b/c/d` are real folders. In turn each one is replaced by a link to a real folder with
    // the same content, inside or outside the root, written as an absolute or a relative link.
    let depth = ["a", "a/b", "a/b/c", "a/b/c/d"];
    for (position, link_name) in depth.iter().enumerate() {
        for target_kind in ["inside", "outside-absolute", "outside-relative"] {
            let s = sandbox();
            s.mkdir("a/b/c/d");
            s.write("movable", b"m");
            s.mkdir("real/b/c/d");
            fs::create_dir_all(s.outside().join("b/c/d")).unwrap();
            let link_at = s.path(link_name);
            fs::remove_dir_all(&link_at).unwrap();
            // Where a look-alike of the replaced folder is.
            let tail = link_name.strip_prefix("a").unwrap().trim_start_matches('/');
            let ups = "../".repeat(position);
            let target = match target_kind {
                "inside" => s.path("real").join(tail),
                "outside-absolute" => s.outside().join(tail),
                _ => PathBuf::from(format!("{ups}../outside")).join(tail),
            };
            symlink(&target, &link_at).unwrap();
            assert!(
                fs::metadata(&link_at).unwrap().is_dir(),
                "the link must work for a naive program"
            );

            let full = rel("a/b/c/d");
            for (what, error) in every_operation(&s, &full, &rel("free")) {
                assert_eq!(
                    error,
                    Some(FsError::SymlinkInPath),
                    "{what}, link at {} to {target_kind}",
                    link_name
                );
            }
            // Nothing was created through the link, and nothing moved.
            assert!(!s.outside().join("b/c/d/new").exists());
            assert!(!s.outside().join("new").exists());
            assert!(!s.path("real/b/c/d/new").exists());
            assert_eq!(fs::read(s.path("movable")).unwrap(), b"m");
            assert!(!s.path("free").exists());
            assert_eq!(
                fs::read(s.outside().join("secret.txt")).unwrap(),
                b"do not touch"
            );
        }
    }
}

#[test]
fn a_link_as_the_last_name_is_never_written_or_read_through() {
    let s = sandbox();
    let p = &s.permit;
    symlink(s.outside().join("secret.txt"), s.path("to-file")).unwrap();
    symlink(s.outside().join("created-through-link"), s.path("dangling")).unwrap();
    symlink(s.outside(), s.path("to-dir")).unwrap();

    for link in ["to-file", "dangling", "to-dir"] {
        let link = rel(link);
        assert_eq!(s.root.stat(&link).unwrap().kind, ObjectKind::Symlink);
        assert_eq!(
            s.root.fingerprint(&link, limits()).unwrap().kind,
            ObjectKind::Symlink
        );
        assert_eq!(
            s.root.read_file(&link, 99).unwrap_err(),
            FsError::SymlinkInPath
        );
        assert_eq!(
            s.root.write_new_file(p, &link, b"x").unwrap_err(),
            FsError::AlreadyExists
        );
        assert_eq!(
            s.root.append_durable(p, &link, b"x").unwrap_err(),
            FsError::SymlinkInPath
        );
        assert_eq!(
            s.root.create_private_dir(p, &link).unwrap_err(),
            FsError::AlreadyExists
        );
        assert_eq!(s.root.list_dir(&link).unwrap_err(), FsError::SymlinkInPath);
        assert_eq!(
            s.root.snapshot_tree(&link, limits()).unwrap_err(),
            FsError::SymlinkInPath
        );
        assert_eq!(
            s.root.open_private_dir(p, &link, "secret.txt").unwrap_err(),
            FsError::SymlinkInPath
        );
    }
    assert!(!s.outside().join("created-through-link").exists());
    s.outside_is_untouched();
}

#[test]
fn a_folder_swapped_for_a_link_after_the_check_is_refused() {
    let s = sandbox();
    s.mkdir("a/b");
    s.write("a/b/f", b"inside");
    let (a, parked, outside) = (s.path("a"), s.path("parked"), s.outside());
    fs::create_dir(outside.join("b")).unwrap();
    fs::write(outside.join("b/f"), b"outside").unwrap();
    hooks::set(Point::BetweenStatAndOpen, move || {
        fs::rename(&a, &parked).unwrap();
        symlink(&outside, &a).unwrap();
    });
    assert_eq!(
        s.root.read_file(&rel("a/b/f"), 99).unwrap_err(),
        FsError::SymlinkInPath
    );
    assert!(!hooks::pending());
    // The same swap during a write: nothing arrives outside.
    fs::remove_file(s.path("a")).unwrap();
    fs::rename(s.path("parked"), s.path("a")).unwrap();
    let (a, parked, outside) = (s.path("a"), s.path("parked"), s.outside());
    hooks::set(Point::BetweenStatAndOpen, move || {
        fs::rename(&a, &parked).unwrap();
        symlink(&outside, &a).unwrap();
    });
    assert_eq!(
        s.root
            .write_new_file(&s.permit, &rel("a/new"), b"x")
            .unwrap_err(),
        FsError::SymlinkInPath
    );
    assert!(!hooks::pending());
    assert!(!s.outside().join("new").exists());
    assert!(!s.path("parked/new").exists());
}

#[test]
fn a_folder_swapped_for_a_link_to_a_folder_inside_the_root_is_refused_too() {
    // The link stays inside the root, so only "never follow" can catch it.
    let s = sandbox();
    s.mkdir("a");
    s.mkdir("twin");
    let (a, parked) = (s.path("a"), s.path("parked"));
    hooks::set(Point::BetweenStatAndOpen, move || {
        fs::rename(&a, &parked).unwrap();
        symlink("twin", &a).unwrap();
    });
    assert_eq!(
        s.root
            .write_new_file(&s.permit, &rel("a/new"), b"x")
            .unwrap_err(),
        FsError::SymlinkInPath
    );
    assert!(!hooks::pending());
    assert!(!s.path("twin/new").exists());
    assert!(!s.path("parked/new").exists());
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

// ---- trees ----

#[test]
fn a_snapshot_counts_and_follows_nothing() {
    let s = sandbox();
    s.mkdir("t/sub/deep");
    s.write("t/a.txt", b"abc");
    s.write("t/sub/b.txt", b"12345");
    symlink(s.outside(), s.path("t/out")).unwrap();
    symlink("a.txt", s.path("t/sub/in")).unwrap();
    let snap = s.root.snapshot_tree(&rel("t"), limits()).unwrap();
    // a.txt, out, sub, sub/b.txt, sub/deep, sub/in
    assert_eq!(snap.summary.entries, 6);
    assert_eq!(snap.summary.bytes, 8);
    assert_eq!(snap.hard_linked_files, 0);
    assert_eq!(snap.other_kinds, 0);
    assert_eq!(snap.summary.digest.len(), 64);

    // The digest is the documented one: built here from plain `stat` calls.
    let mut records = Vec::new();
    for path in ["a.txt", "out", "sub", "sub/b.txt", "sub/deep", "sub/in"] {
        let stat = s.root.stat(&rel(&format!("t/{path}"))).unwrap();
        records.push(TreeRecord {
            path: path.as_bytes().to_vec(),
            kind: stat.kind,
            size: stat.size,
            mtime_ns: stat.mtime_ns,
            ino: stat.identity.ino,
        });
    }
    assert_eq!(snap.summary.digest, tree::digest(&mut records));

    let empty = s.root.snapshot_tree(&rel("t/sub/deep"), limits()).unwrap();
    assert_eq!((empty.summary.entries, empty.summary.bytes), (0, 0));
    assert_eq!(empty.summary.digest, tree::digest(&mut []));
}

#[test]
fn a_snapshot_is_the_same_until_something_changes() {
    let s = sandbox();
    s.mkdir("t/sub");
    s.write("t/a.txt", b"abc");
    s.write("t/sub/b.txt", b"12345");
    let first = s.root.snapshot_tree(&rel("t"), limits()).unwrap();
    assert_eq!(s.root.snapshot_tree(&rel("t"), limits()).unwrap(), first);

    // A rename of the top folder keeps it: that is what makes the check after a move possible.
    fs::rename(s.path("t"), s.path("moved")).unwrap();
    s.mkdir("elsewhere");
    fs::rename(s.path("moved"), s.path("elsewhere/object")).unwrap();
    assert_eq!(
        s.root
            .snapshot_tree(&rel("elsewhere/object"), limits())
            .unwrap(),
        first
    );
    fs::rename(s.path("elsewhere/object"), s.path("t")).unwrap();

    let digest_now = || {
        s.root
            .snapshot_tree(&rel("t"), limits())
            .unwrap()
            .summary
            .digest
    };
    let mut seen = vec![first.summary.digest.clone()];
    let mut expect_new = |what: &str| {
        let d = digest_now();
        assert!(!seen.contains(&d), "{what} did not change the digest");
        seen.push(d);
    };
    s.write("t/new.txt", b"");
    expect_new("a new empty file");
    s.write("t/a.txt", b"abcd");
    expect_new("a longer file");
    let later = fs::metadata(s.path("t/a.txt")).unwrap().modified().unwrap()
        + std::time::Duration::from_secs(5);
    fs::File::options()
        .write(true)
        .open(s.path("t/a.txt"))
        .unwrap()
        .set_modified(later)
        .unwrap();
    expect_new("another time of change");
    // Same name, same bytes, but another file.
    fs::write(s.path("t/sub/copy"), b"12345").unwrap();
    expect_new("a second file");
    fs::remove_file(s.path("t/sub/b.txt")).unwrap();
    fs::rename(s.path("t/sub/copy"), s.path("t/sub/b.txt")).unwrap();
    expect_new("a file replaced by a copy");
    fs::rename(s.path("t/sub/b.txt"), s.path("t/sub/c.txt")).unwrap();
    expect_new("a renamed file");
    fs::remove_file(s.path("t/new.txt")).unwrap();
    expect_new("a removed file");
    s.mkdir("t/sub/dir");
    expect_new("a new folder");
    symlink("a.txt", s.path("t/link")).unwrap();
    expect_new("a new link");
}

#[test]
fn a_snapshot_counts_hard_links_and_special_files() {
    let s = sandbox();
    s.mkdir("t/sub");
    s.write("t/one", b"1");
    s.write("t/sub/two", b"22");
    assert_eq!(
        s.root
            .snapshot_tree(&rel("t"), limits())
            .unwrap()
            .hard_linked_files,
        0
    );
    // A second name for the same file outside the tree, as another program could make it.
    fs::hard_link(s.path("t/sub/two"), s.outside().join("alias")).unwrap();
    let snap = s.root.snapshot_tree(&rel("t"), limits()).unwrap();
    assert_eq!(snap.hard_linked_files, 1);
    assert_eq!(s.root.stat(&rel("t/sub/two")).unwrap().nlink, 2);
    // Two names inside the tree are two files with more than one link.
    fs::hard_link(s.path("t/one"), s.path("t/one-again")).unwrap();
    assert_eq!(
        s.root
            .snapshot_tree(&rel("t"), limits())
            .unwrap()
            .hard_linked_files,
        3
    );

    socket_at(&s, "t/sock");
    let snap = s.root.snapshot_tree(&rel("t"), limits()).unwrap();
    assert_eq!(snap.other_kinds, 1);
    fs::remove_file(s.outside().join("alias")).unwrap();
}

#[test]
fn tree_limits_stop_a_walk() {
    let s = sandbox();
    s.mkdir("t/l1/l2/l3");
    for n in 0..5 {
        s.write(&format!("t/f{n}"), b"x");
    }
    // 5 files, l1, l1/l2, l1/l2/l3: 8 entries, 3 levels.
    let with = |max_entries, max_depth| {
        s.root
            .snapshot_tree(
                &rel("t"),
                TreeLimits {
                    max_entries,
                    max_depth,
                },
            )
            .map(|snap| snap.summary.entries)
    };
    assert_eq!(with(8, 3), Ok(8));
    assert_eq!(with(7, 3), Err(FsError::TooLarge));
    assert_eq!(with(0, 3), Err(FsError::TooLarge));
    // The deepest folder is empty, so three levels hold everything.
    assert_eq!(with(8, 2), Err(FsError::TooLarge));
    assert_eq!(with(8, 1), Err(FsError::TooLarge));
    assert_eq!(with(8, 0), Err(FsError::TooLarge));
    s.write("t/l1/l2/l3/deep", b"x");
    assert_eq!(with(9, 3), Err(FsError::TooLarge));
    assert_eq!(with(9, 4), Ok(9));
    // An empty folder fits every limit.
    let none = TreeLimits {
        max_entries: 0,
        max_depth: 0,
    };
    s.mkdir("empty");
    assert_eq!(
        s.root
            .snapshot_tree(&rel("empty"), none)
            .unwrap()
            .summary
            .entries,
        0
    );
    // fingerprint uses the same limits.
    let tight = TreeLimits {
        max_entries: 3,
        max_depth: 64,
    };
    assert_eq!(
        s.root.fingerprint(&rel("t"), tight).unwrap_err(),
        FsError::TooLarge
    );
}

#[test]
fn the_hard_depth_limit_holds_whatever_the_caller_asks() {
    let s = sandbox();
    let mut path = s.path("t");
    let mut depth = 0;
    // Short names, so the whole path stays below the system's limit.
    while depth <= HARD_MAX_DEPTH {
        path.push("d");
        depth += 1;
    }
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("f"), b"x").unwrap();
    let huge = TreeLimits {
        max_entries: u64::MAX,
        max_depth: u32::MAX,
    };
    assert_eq!(
        s.root.snapshot_tree(&rel("t"), huge).unwrap_err(),
        FsError::TooLarge
    );
}

#[test]
fn a_fingerprint_says_what_the_object_is() {
    let s = sandbox();
    s.mkdir("t/sub");
    s.write("t/a.txt", b"abc");
    let file = s.root.fingerprint(&rel("t/a.txt"), limits()).unwrap();
    let stat = s.root.stat(&rel("t/a.txt")).unwrap();
    assert_eq!(
        file,
        Fingerprint {
            identity: stat.identity,
            kind: ObjectKind::File,
            size: 3,
            mtime_ns: stat.mtime_ns,
            tree: None
        }
    );
    let folder = s.root.fingerprint(&rel("t"), limits()).unwrap();
    assert_eq!(folder.identity, s.id("t"));
    assert_eq!(
        (folder.kind, folder.size, folder.mtime_ns),
        (ObjectKind::Directory, 0, 0)
    );
    assert_eq!(
        folder.tree,
        Some(s.root.snapshot_tree(&rel("t"), limits()).unwrap().summary)
    );
    assert_eq!(
        folder.matches(&s.root.fingerprint(&rel("t"), limits()).unwrap()),
        Ok(())
    );
    s.write("t/sub/added", b"");
    assert!(
        folder
            .matches(&s.root.fingerprint(&rel("t"), limits()).unwrap())
            .is_err()
    );
    assert_eq!(
        s.root.fingerprint(&rel("none"), limits()).unwrap_err(),
        FsError::NotFound
    );
    let root = s.root.fingerprint(&RelPath::root(), limits()).unwrap();
    assert_eq!(root.identity, s.root.identity());
}

// ---- changing ----

#[test]
fn create_private_dir_makes_one_folder_for_the_owner_only() {
    let s = sandbox();
    let p = &s.permit;
    let id = s.root.create_private_dir(p, &rel("data")).unwrap();
    assert_eq!(id, s.id("data"));
    assert_eq!(mode_of(&s.path("data")), 0o700);
    assert_eq!(
        s.root.create_private_dir(p, &rel("data")).unwrap_err(),
        FsError::AlreadyExists
    );
    // No parents are created on the way.
    assert_eq!(
        s.root.create_private_dir(p, &rel("x/y")).unwrap_err(),
        FsError::NotFound
    );
    assert!(!s.path("x").exists());
    s.write("file", b"");
    assert_eq!(
        s.root.create_private_dir(p, &rel("file")).unwrap_err(),
        FsError::AlreadyExists
    );
    assert_eq!(
        s.root.create_private_dir(p, &rel("file/x")).unwrap_err(),
        FsError::NotADirectory
    );
    assert!(s.root.create_private_dir(p, &RelPath::root()).is_err());
    s.root.create_private_dir(p, &rel("data/inner")).unwrap();
    assert_eq!(mode_of(&s.path("data/inner")), 0o700);
}

#[test]
fn write_new_file_never_replaces() {
    let s = sandbox();
    let p = &s.permit;
    s.root
        .write_new_file(p, &rel("new.json"), b"{\"a\":1}")
        .unwrap();
    assert_eq!(fs::read(s.path("new.json")).unwrap(), b"{\"a\":1}");
    assert_eq!(mode_of(&s.path("new.json")), 0o600);
    assert_eq!(
        s.root
            .write_new_file(p, &rel("new.json"), b"other")
            .unwrap_err(),
        FsError::AlreadyExists
    );
    assert_eq!(fs::read(s.path("new.json")).unwrap(), b"{\"a\":1}");
    s.mkdir("dir");
    assert_eq!(
        s.root.write_new_file(p, &rel("dir"), b"x").unwrap_err(),
        FsError::AlreadyExists
    );
    assert_eq!(
        s.root.write_new_file(p, &rel("none/x"), b"x").unwrap_err(),
        FsError::NotFound
    );
    assert!(s.root.write_new_file(p, &RelPath::root(), b"x").is_err());
    s.root.write_new_file(p, &rel("dir/empty"), b"").unwrap();
    assert_eq!(fs::read(s.path("dir/empty")).unwrap(), b"");
}

#[test]
fn append_durable_adds_to_the_end() {
    let s = sandbox();
    let p = &s.permit;
    let journal = rel("journal.jsonl");
    s.root.append_durable(p, &journal, b"one\n").unwrap();
    assert_eq!(mode_of(&s.path("journal.jsonl")), 0o600);
    let id = s.id("journal.jsonl");
    s.root.append_durable(p, &journal, b"two\n").unwrap();
    s.root.append_durable(p, &journal, b"").unwrap();
    s.root.append_durable(p, &journal, b"three\n").unwrap();
    assert_eq!(
        fs::read(s.path("journal.jsonl")).unwrap(),
        b"one\ntwo\nthree\n"
    );
    assert_eq!(s.id("journal.jsonl"), id);
    assert_eq!(
        s.root.read_file(&journal, 1_000).unwrap(),
        b"one\ntwo\nthree\n"
    );

    s.mkdir("dir");
    let not_a_file = FsError::Io {
        op: "append",
        kind: ErrorKind::InvalidInput,
    };
    assert_eq!(
        s.root.append_durable(p, &rel("dir"), b"x").unwrap_err(),
        not_a_file
    );
    assert_eq!(
        s.root
            .append_durable(p, &RelPath::root(), b"x")
            .unwrap_err(),
        not_a_file
    );
    assert_eq!(
        s.root.append_durable(p, &rel("none/x"), b"x").unwrap_err(),
        FsError::NotFound
    );
    socket_at(&s, "sock");
    assert_eq!(
        s.root.append_durable(p, &rel("sock"), b"x").unwrap_err(),
        not_a_file
    );
}

#[test]
fn rename_moves_a_file_and_a_folder_and_keeps_their_identity() {
    let s = sandbox();
    let p = &s.permit;
    s.mkdir("home/Library/Caches/com.example.notes/sub");
    s.write("home/Library/Caches/com.example.notes/sub/f", b"data");
    symlink(
        s.outside(),
        s.path("home/Library/Caches/com.example.notes/link"),
    )
    .unwrap();
    s.write("home/prefs.plist", b"p");
    s.mkdir("data/items/1");
    s.mkdir("data/items/2");

    let folder = rel("home/Library/Caches/com.example.notes");
    let before = s.root.fingerprint(&folder, limits()).unwrap();
    let to = rel("data/items/1/object");
    s.root
        .rename_noreplace(p, &folder, &to, before.identity)
        .unwrap();
    assert_eq!(s.root.stat(&folder).unwrap_err(), FsError::NotFound);
    assert_eq!(s.root.fingerprint(&to, limits()).unwrap(), before);
    assert_eq!(
        fs::read(s.path("data/items/1/object/sub/f")).unwrap(),
        b"data"
    );
    assert!(
        fs::symlink_metadata(s.path("data/items/1/object/link"))
            .unwrap()
            .is_symlink()
    );

    let file = rel("home/prefs.plist");
    let file_before = s.root.fingerprint(&file, limits()).unwrap();
    let file_to = rel("data/items/2/object");
    s.root
        .rename_noreplace(p, &file, &file_to, file_before.identity)
        .unwrap();
    assert_eq!(s.root.fingerprint(&file_to, limits()).unwrap(), file_before);

    // And back, which is what a restore does.
    s.root
        .rename_noreplace(p, &to, &folder, before.identity)
        .unwrap();
    assert_eq!(s.root.fingerprint(&folder, limits()).unwrap(), before);
    s.outside_is_untouched();
}

#[test]
fn rename_moves_a_link_as_a_link() {
    let s = sandbox();
    symlink(s.outside(), s.path("link")).unwrap();
    s.mkdir("dest");
    let id = s.id("link");
    s.root
        .rename_noreplace(&s.permit, &rel("link"), &rel("dest/link"), id)
        .unwrap();
    assert_eq!(
        s.root.stat(&rel("dest/link")).unwrap().kind,
        ObjectKind::Symlink
    );
    assert_eq!(fs::read_link(s.path("dest/link")).unwrap(), s.outside());
    s.outside_is_untouched();
}

#[test]
fn rename_refuses_another_object_than_expected() {
    let s = sandbox();
    s.write("a", b"a");
    s.write("b", b"b");
    let wrong = s.id("b");
    assert_eq!(
        s.root
            .rename_noreplace(&s.permit, &rel("a"), &rel("c"), wrong)
            .unwrap_err(),
        FsError::IdentityChanged
    );
    assert_eq!(fs::read(s.path("a")).unwrap(), b"a");
    assert!(!s.path("c").exists());
}

#[test]
fn rename_never_replaces_whatever_is_at_the_destination() {
    let s = sandbox();
    let p = &s.permit;
    s.write("src-file", b"source");
    s.mkdir("src-dir/inner");
    s.write("dst-file", b"keep me");
    s.mkdir("dst-empty-dir");
    s.mkdir("dst-full-dir");
    s.write("dst-full-dir/f", b"keep me too");
    symlink("src-file", s.path("dst-link")).unwrap();
    symlink("nowhere", s.path("dst-dangling")).unwrap();

    for source in ["src-file", "src-dir"] {
        let id = s.id(source);
        for destination in [
            "dst-file",
            "dst-empty-dir",
            "dst-full-dir",
            "dst-link",
            "dst-dangling",
        ] {
            let before = s.root.stat(&rel(destination)).unwrap();
            assert_eq!(
                s.root
                    .rename_noreplace(p, &rel(source), &rel(destination), id)
                    .unwrap_err(),
                FsError::AlreadyExists,
                "{source} onto {destination}"
            );
            assert_eq!(s.root.stat(&rel(destination)).unwrap(), before);
            assert_eq!(s.id(source), id);
        }
    }
    assert_eq!(fs::read(s.path("src-file")).unwrap(), b"source");
    assert_eq!(fs::read(s.path("dst-file")).unwrap(), b"keep me");
    assert_eq!(fs::read(s.path("dst-full-dir/f")).unwrap(), b"keep me too");
    assert!(s.path("src-dir/inner").is_dir());
    assert!(
        fs::read_dir(s.path("dst-empty-dir"))
            .unwrap()
            .next()
            .is_none()
    );
    assert!(!s.path("nowhere").exists());
}

#[test]
fn a_destination_that_appears_right_before_the_rename_is_kept() {
    let s = sandbox();
    s.mkdir("src/inner");
    s.write("src/inner/f", b"source");
    let id = s.id("src");
    let dst = s.path("dst");
    hooks::set(Point::BeforeRename, move || {
        fs::create_dir(&dst).unwrap();
        fs::write(dst.join("theirs"), b"theirs").unwrap();
    });
    assert_eq!(
        s.root
            .rename_noreplace(&s.permit, &rel("src"), &rel("dst"), id)
            .unwrap_err(),
        FsError::AlreadyExists
    );
    assert!(!hooks::pending());
    assert_eq!(fs::read(s.path("dst/theirs")).unwrap(), b"theirs");
    assert_eq!(fs::read(s.path("src/inner/f")).unwrap(), b"source");
    assert_eq!(s.id("src"), id);
    // The same with a file.
    s.write("file", b"mine");
    let file_id = s.id("file");
    let dst = s.path("dst-file");
    hooks::set(Point::BeforeRename, move || {
        fs::write(&dst, b"theirs").unwrap()
    });
    assert_eq!(
        s.root
            .rename_noreplace(&s.permit, &rel("file"), &rel("dst-file"), file_id)
            .unwrap_err(),
        FsError::AlreadyExists
    );
    assert_eq!(fs::read(s.path("dst-file")).unwrap(), b"theirs");
    assert_eq!(fs::read(s.path("file")).unwrap(), b"mine");
}

#[test]
fn a_source_swapped_right_before_the_rename_is_put_back() {
    // Between the identity check and the rename another program parks the checked folder and
    // puts something else under its name: a link to a folder outside, or a folder of its own.
    for swap_in in ["link", "folder"] {
        let s = sandbox();
        s.mkdir("src");
        s.write("src/f", b"original");
        s.mkdir("dest");
        let id = s.id("src");
        let (src, parked, outside) = (s.path("src"), s.path("parked"), s.outside());
        hooks::set(Point::BeforeRename, move || {
            fs::rename(&src, &parked).unwrap();
            if swap_in == "link" {
                symlink(&outside, &src).unwrap();
            } else {
                fs::create_dir(&src).unwrap();
                fs::write(src.join("foreign"), b"foreign").unwrap();
            }
        });
        assert_eq!(
            s.root
                .rename_noreplace(&s.permit, &rel("src"), &rel("dest/object"), id)
                .unwrap_err(),
            FsError::IdentityChanged,
            "{swap_in}"
        );
        assert!(!hooks::pending());
        // The destination is empty again, and the foreign object is back under the source name.
        assert!(
            fs::symlink_metadata(s.path("dest/object")).is_err(),
            "{swap_in}"
        );
        let back = fs::symlink_metadata(s.path("src")).unwrap();
        if swap_in == "link" {
            assert!(back.is_symlink());
        } else {
            assert_eq!(fs::read(s.path("src/foreign")).unwrap(), b"foreign");
        }
        // The original was never touched.
        assert_eq!(fs::read(s.path("parked/f")).unwrap(), b"original");
        assert_eq!(s.id("parked"), id);
        s.outside_is_untouched();
    }
}

#[test]
fn a_source_taken_away_right_before_the_rename_is_reported() {
    let s = sandbox();
    s.write("src", b"x");
    let id = s.id("src");
    let (src, parked) = (s.path("src"), s.path("parked"));
    hooks::set(Point::BeforeRename, move || {
        fs::rename(&src, &parked).unwrap()
    });
    assert_eq!(
        s.root
            .rename_noreplace(&s.permit, &rel("src"), &rel("dst"), id)
            .unwrap_err(),
        FsError::NotFound
    );
    assert!(!s.path("dst").exists());
    assert_eq!(fs::read(s.path("parked")).unwrap(), b"x");
}

#[test]
fn rename_refuses_paths_that_make_no_sense() {
    let s = sandbox();
    let p = &s.permit;
    s.mkdir("a/b");
    s.write("f", b"x");
    let a = s.id("a");
    let invalid = FsError::Io {
        op: "rename",
        kind: ErrorKind::InvalidInput,
    };
    let root_id = s.root.identity();
    assert_eq!(
        s.root
            .rename_noreplace(p, &rel("a"), &rel("a/b/c"), a)
            .unwrap_err(),
        invalid
    );
    assert_eq!(
        s.root
            .rename_noreplace(p, &rel("a"), &rel("a"), a)
            .unwrap_err(),
        invalid
    );
    assert_eq!(
        s.root
            .rename_noreplace(p, &rel("a/b"), &rel("a"), s.id("a/b"))
            .unwrap_err(),
        invalid
    );
    assert_eq!(
        s.root
            .rename_noreplace(p, &RelPath::root(), &rel("x"), root_id)
            .unwrap_err(),
        invalid
    );
    assert_eq!(
        s.root
            .rename_noreplace(p, &rel("a"), &RelPath::root(), a)
            .unwrap_err(),
        invalid
    );
    assert_eq!(
        s.root
            .rename_noreplace(p, &rel("none"), &rel("x"), a)
            .unwrap_err(),
        FsError::NotFound
    );
    assert_eq!(
        s.root
            .rename_noreplace(p, &rel("a"), &rel("none/x"), a)
            .unwrap_err(),
        FsError::NotFound
    );
    assert_eq!(
        s.root
            .rename_noreplace(p, &rel("a"), &rel("f/x"), a)
            .unwrap_err(),
        FsError::NotADirectory
    );
    assert_eq!(s.id("a"), a);
    assert!(s.path("a/b").is_dir());
}

/// macOS volumes usually ignore letter case in names. A no-replace rename must treat a name that
/// differs only in case as taken.
#[cfg(target_os = "macos")]
#[test]
fn a_name_that_differs_only_in_case_counts_as_taken() {
    let s = sandbox();
    s.write("readme", b"lower");
    if !s.path("README").exists() {
        // A case-sensitive volume: the two names are two files, nothing to test here.
        return;
    }
    s.write("other", b"other");
    s.mkdir("Folder");
    s.mkdir("moving");
    let p = &s.permit;
    assert_eq!(
        s.root
            .rename_noreplace(p, &rel("other"), &rel("README"), s.id("other"))
            .unwrap_err(),
        FsError::AlreadyExists
    );
    assert_eq!(
        s.root
            .rename_noreplace(p, &rel("moving"), &rel("FOLDER"), s.id("moving"))
            .unwrap_err(),
        FsError::AlreadyExists
    );
    assert_eq!(
        s.root.write_new_file(p, &rel("ReadMe"), b"x").unwrap_err(),
        FsError::AlreadyExists
    );
    assert_eq!(
        s.root.create_private_dir(p, &rel("folder")).unwrap_err(),
        FsError::AlreadyExists
    );
    assert_eq!(fs::read(s.path("readme")).unwrap(), b"lower");
    assert_eq!(fs::read(s.path("other")).unwrap(), b"other");
    // The name on disk is still the old spelling.
    let names: Vec<String> = s
        .root
        .list_dir(&RelPath::root())
        .unwrap()
        .into_iter()
        .map(|e| e.0)
        .collect();
    assert!(names.contains(&"readme".to_owned()) && !names.contains(&"README".to_owned()));
}

// ---- private folders and deleting ----

fn private(s: &Sandbox) -> PrivateDir {
    let p = &s.permit;
    s.root.create_private_dir(p, &rel("recovery")).unwrap();
    s.root
        .write_new_file(p, &rel("recovery/.marker"), b"mine v1\n")
        .unwrap();
    s.root
        .open_private_dir(p, &rel("recovery"), ".marker")
        .unwrap()
}

#[test]
fn a_private_dir_needs_its_marker_file() {
    let s = sandbox();
    let p = &s.permit;
    s.mkdir("plain");
    assert_eq!(
        s.root
            .open_private_dir(p, &rel("plain"), ".marker")
            .unwrap_err(),
        FsError::NotASandbox
    );
    // A folder or a link with the marker's name does not count.
    s.mkdir("plain/.marker");
    assert_eq!(
        s.root
            .open_private_dir(p, &rel("plain"), ".marker")
            .unwrap_err(),
        FsError::NotASandbox
    );
    s.mkdir("linked");
    s.write("real-marker", b"mine v1\n");
    symlink("../real-marker", s.path("linked/.marker")).unwrap();
    assert_eq!(
        s.root
            .open_private_dir(p, &rel("linked"), ".marker")
            .unwrap_err(),
        FsError::NotASandbox
    );
    assert_eq!(
        s.root
            .open_private_dir(p, &rel("none"), ".marker")
            .unwrap_err(),
        FsError::NotFound
    );
    // The root itself is never a private folder, and the marker is one plain name.
    assert!(
        s.root
            .open_private_dir(p, &RelPath::root(), SANDBOX_MARKER)
            .is_err()
    );
    for bad in ["", "..", "a/b", "."] {
        assert!(
            s.root.open_private_dir(p, &rel("plain"), bad).is_err(),
            "{bad:?}"
        );
    }
    let dir = private(&s);
    assert_eq!(dir.identity(), s.id("recovery"));
    assert_eq!(dir.path(), &rel("recovery"));
}

#[test]
fn remove_tree_deletes_below_a_private_dir_and_follows_nothing() {
    let s = sandbox();
    let dir = private(&s);
    s.mkdir("recovery/items/1/object/sub/deep");
    s.write("recovery/items/1/manifest.json", b"{}");
    s.write("recovery/items/1/object/sub/deep/f", b"x");
    s.write("recovery/items/1/object/g", b"y");
    symlink(s.outside(), s.path("recovery/items/1/object/to-outside")).unwrap();
    symlink(
        s.outside().join("secret.txt"),
        s.path("recovery/items/1/object/sub/to-file"),
    )
    .unwrap();
    s.mkdir("victim");
    s.write("victim/f", b"keep");
    symlink(
        "../../../../victim",
        s.path("recovery/items/1/object/to-inside"),
    )
    .unwrap();
    socket_at(&s, "recovery/items/1/object/sock");
    s.mkdir("recovery/items/2");

    dir.remove_tree(&s.permit, &rel("items/1")).unwrap();
    assert!(!s.path("recovery/items/1").exists());
    assert!(s.path("recovery/items/2").is_dir());
    assert!(s.path("recovery/.marker").is_file());
    assert_eq!(fs::read(s.path("victim/f")).unwrap(), b"keep");
    s.outside_is_untouched();

    // A single file, a single link.
    s.write("recovery/items/2/file", b"z");
    symlink(s.outside(), s.path("recovery/items/2/link")).unwrap();
    dir.remove_tree(&s.permit, &rel("items/2/file")).unwrap();
    dir.remove_tree(&s.permit, &rel("items/2/link")).unwrap();
    assert!(
        fs::read_dir(s.path("recovery/items/2"))
            .unwrap()
            .next()
            .is_none()
    );
    s.outside_is_untouched();
    assert_eq!(
        dir.remove_tree(&s.permit, &rel("items/2/file"))
            .unwrap_err(),
        FsError::NotFound
    );
}

#[test]
fn outside_a_purge_only_one_file_or_an_empty_folder_is_removed() {
    let s = sandbox();
    let dir = private(&s);
    s.mkdir("recovery/items/1/object/sub");
    s.write("recovery/items/1/manifest.json", b"{}");
    s.write("recovery/items/1/object/sub/precious.txt", b"not ours");
    symlink(s.outside(), s.path("recovery/items/1/link")).unwrap();

    // A folder that holds anything stays, with everything in it.
    assert_eq!(
        dir.remove_empty_dir(&s.permit, &rel("items/1"))
            .unwrap_err(),
        FsError::NotEmpty
    );
    assert_eq!(
        dir.remove_empty_dir(&s.permit, &rel("items/1/object"))
            .unwrap_err(),
        FsError::NotEmpty
    );
    // `remove_file` takes a regular file and nothing else.
    for not_a_file in ["items/1/object", "items/1/link"] {
        assert_eq!(
            dir.remove_file(&s.permit, &rel(not_a_file)).unwrap_err(),
            FsError::IdentityChanged,
            "{not_a_file}"
        );
    }
    assert_eq!(
        dir.remove_file(&s.permit, &rel(".marker")).unwrap_err(),
        FsError::PermissionDenied
    );
    // `remove_empty_dir` takes a folder and nothing else.
    assert_eq!(
        dir.remove_empty_dir(&s.permit, &rel("items/1/link"))
            .unwrap_err(),
        FsError::SymlinkInPath
    );
    assert_eq!(
        dir.remove_empty_dir(&s.permit, &rel("items/1/manifest.json"))
            .unwrap_err(),
        FsError::NotADirectory
    );
    assert_eq!(
        fs::read(s.path("recovery/items/1/object/sub/precious.txt")).unwrap(),
        b"not ours"
    );

    dir.remove_file(&s.permit, &rel("items/1/manifest.json"))
        .unwrap();
    assert_eq!(
        dir.remove_file(&s.permit, &rel("items/1/manifest.json"))
            .unwrap_err(),
        FsError::NotFound
    );
    s.mkdir("recovery/items/2");
    dir.remove_empty_dir(&s.permit, &rel("items/2")).unwrap();
    assert!(!s.path("recovery/items/2").exists());
    assert_eq!(
        dir.remove_empty_dir(&s.permit, &rel("items/2"))
            .unwrap_err(),
        FsError::NotFound
    );
    assert!(s.path("recovery/items/1/object/sub").is_dir());
    s.outside_is_untouched();
}

#[test]
fn remove_tree_deletes_folders_that_are_read_only_or_closed() {
    let s = sandbox();
    let dir = private(&s);
    s.mkdir("recovery/items/1/object/read-only/sub");
    s.write("recovery/items/1/object/read-only/sub/f", b"x");
    s.mkdir("recovery/items/1/object/closed");
    s.write("recovery/items/1/object/closed/g", b"y");
    // A link in a read-only folder must go as a link. Its target keeps its rights.
    fs::set_permissions(s.outside(), fs::Permissions::from_mode(0o500)).unwrap();
    symlink(
        s.outside(),
        s.path("recovery/items/1/object/read-only/to-outside"),
    )
    .unwrap();
    for (path, mode) in [
        ("recovery/items/1/object/read-only/sub", 0o555),
        ("recovery/items/1/object/read-only", 0o555),
        ("recovery/items/1/object/closed", 0o000),
    ] {
        fs::set_permissions(s.path(path), fs::Permissions::from_mode(mode)).unwrap();
    }

    dir.remove_tree(&s.permit, &rel("items/1")).unwrap();
    assert!(!s.path("recovery/items/1").exists());
    assert_eq!(
        fs::metadata(s.outside()).unwrap().permissions().mode() & 0o777,
        0o500
    );
    fs::set_permissions(s.outside(), fs::Permissions::from_mode(0o755)).unwrap();
    s.outside_is_untouched();
}

#[test]
fn a_lock_file_is_made_once_and_never_through_a_link() {
    let s = sandbox();
    s.mkdir("data");
    let first = s
        .root
        .open_lock_file(&s.permit, &rel("data/engine.lock"))
        .unwrap();
    assert_eq!(
        fs::metadata(s.path("data/engine.lock"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let second = s
        .root
        .open_lock_file(&s.permit, &rel("data/engine.lock"))
        .unwrap();
    assert_eq!(
        first.metadata().unwrap().ino(),
        second.metadata().unwrap().ino()
    );
    // Two handles on one file: the second cannot take the lock the first holds.
    first.try_lock().unwrap();
    assert!(second.try_lock().is_err());
    first.unlock().unwrap();
    second.try_lock().unwrap();

    symlink(s.outside().join("secret.txt"), s.path("data/link.lock")).unwrap();
    assert_eq!(
        s.root
            .open_lock_file(&s.permit, &rel("data/link.lock"))
            .unwrap_err(),
        FsError::SymlinkInPath
    );
    symlink(s.outside().join("new.lock"), s.path("data/dangling.lock")).unwrap();
    assert_eq!(
        s.root
            .open_lock_file(&s.permit, &rel("data/dangling.lock"))
            .unwrap_err(),
        FsError::SymlinkInPath
    );
    assert!(!s.outside().join("new.lock").exists());
    assert!(matches!(
        s.root.open_lock_file(&s.permit, &rel("data")),
        Err(FsError::Io { .. })
    ));
    assert_eq!(
        s.root
            .open_lock_file(&s.permit, &rel("missing/engine.lock"))
            .unwrap_err(),
        FsError::NotFound
    );
    s.outside_is_untouched();
}

#[test]
fn remove_tree_refuses_the_folder_itself_its_marker_and_links_on_the_way() {
    let s = sandbox();
    let dir = private(&s);
    let p = &s.permit;
    s.mkdir("recovery/items");
    assert_eq!(
        dir.remove_tree(p, &RelPath::root()).unwrap_err(),
        FsError::Io {
            op: "remove_tree",
            kind: ErrorKind::InvalidInput
        }
    );
    assert_eq!(
        dir.remove_tree(p, &rel(".marker")).unwrap_err(),
        FsError::PermissionDenied
    );
    assert!(s.path("recovery/.marker").is_file());

    // `items/out` is a link to a folder outside the private folder. Deleting "below" it must
    // not delete there.
    s.mkdir("victim/inner");
    s.write("victim/inner/f", b"keep");
    symlink("../../victim", s.path("recovery/items/out")).unwrap();
    assert_eq!(
        dir.remove_tree(p, &rel("items/out/inner")).unwrap_err(),
        FsError::SymlinkInPath
    );
    assert_eq!(fs::read(s.path("victim/inner/f")).unwrap(), b"keep");
    // Deleting the link itself removes only the link.
    dir.remove_tree(p, &rel("items/out")).unwrap();
    assert_eq!(fs::read(s.path("victim/inner/f")).unwrap(), b"keep");
}

#[test]
fn a_private_dir_keeps_pointing_at_the_folder_it_opened() {
    // The handle is the folder, not its name. If the folder is renamed and another one takes
    // its name, deleting still happens in the folder that was checked.
    let s = sandbox();
    let dir = private(&s);
    s.mkdir("recovery/items/1");
    fs::rename(s.path("recovery"), s.path("renamed")).unwrap();
    s.mkdir("recovery/items/1");
    s.write("recovery/items/1/f", b"not ours");
    dir.remove_tree(&s.permit, &rel("items/1")).unwrap();
    assert!(!s.path("renamed/items/1").exists());
    assert_eq!(fs::read(s.path("recovery/items/1/f")).unwrap(), b"not ours");
}

// ---- permits ----

#[cfg(not(debug_assertions))]
#[test]
fn a_real_roots_permit_is_refused_by_a_sandbox_root() {
    // Only a release build can get such a permit at all.
    let s = sandbox();
    let real = BuildSafety::current(spidercleaner_core::RELEASE_IDENTIFIER)
        .real_roots_permit()
        .unwrap();
    s.write("f", b"x");
    let mismatch = FsError::PermitMismatch;
    assert_eq!(
        s.root.create_private_dir(&real, &rel("d")).unwrap_err(),
        mismatch
    );
    assert_eq!(
        s.root.write_new_file(&real, &rel("n"), b"x").unwrap_err(),
        mismatch
    );
    assert_eq!(
        s.root.append_durable(&real, &rel("f"), b"x").unwrap_err(),
        mismatch
    );
    assert_eq!(
        s.root
            .rename_noreplace(&real, &rel("f"), &rel("g"), s.id("f"))
            .unwrap_err(),
        mismatch
    );
    assert_eq!(
        s.root.open_private_dir(&real, &rel("d"), "m").unwrap_err(),
        mismatch
    );
    let dir = private(&s);
    s.mkdir("recovery/x");
    s.write("recovery/y", b"y");
    assert_eq!(dir.remove_tree(&real, &rel("x")).unwrap_err(), mismatch);
    assert_eq!(
        dir.remove_empty_dir(&real, &rel("x")).unwrap_err(),
        mismatch
    );
    assert_eq!(dir.remove_file(&real, &rel("y")).unwrap_err(), mismatch);
    assert!(s.path("recovery/y").is_file());
    // Making a sandbox is a change too: an empty folder stays empty.
    let empty = s.tmp.path().join("empty");
    fs::create_dir(&empty).unwrap();
    assert_eq!(FsRoot::create_sandbox(&empty, &real).unwrap_err(), mismatch);
    assert!(fs::read_dir(&empty).unwrap().next().is_none());
    assert!(!s.path("d").exists() && !s.path("n").exists() && !s.path("g").exists());
    assert_eq!(fs::read(s.path("f")).unwrap(), b"x");
    assert!(s.path("recovery/x").is_dir());
}

#[cfg(debug_assertions)]
#[test]
fn a_debug_build_cannot_get_a_real_roots_permit_at_all() {
    for identifier in [spidercleaner_core::RELEASE_IDENTIFIER, DEV_IDENTIFIER] {
        assert!(
            BuildSafety::current(identifier)
                .real_roots_permit()
                .is_err()
        );
    }
}

// ---- another volume ----

/// Needs a folder that spans two volumes, which a test cannot make without special rights. The
/// test run on the Linux VM prepares one in its container and names it in
/// `SPIDERCLEANER_TEST_SPLIT_ROOT`: the folder itself on one volume, `other/` and
/// `priv/items/mnt/` in it on others. Without the variable the test does nothing.
#[test]
fn another_volume_is_never_crossed() {
    let Some(split) = std::env::var_os("SPIDERCLEANER_TEST_SPLIT_ROOT") else {
        eprintln!("SPIDERCLEANER_TEST_SPLIT_ROOT is not set: the cross-volume test did not run");
        return;
    };
    let split = PathBuf::from(split);
    fs::write(split.join(SANDBOX_MARKER), "spidercleaner-sandbox v1\n").unwrap();
    let root = FsRoot::open_sandbox(&split).unwrap();
    let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    let dev = |p: &Path| fs::metadata(p).unwrap().dev();
    assert_ne!(
        dev(&split),
        dev(&split.join("other")),
        "the prepared folder is one volume"
    );

    fs::write(split.join("here.txt"), b"here").unwrap();
    fs::create_dir_all(split.join("here-dir/sub")).unwrap();
    fs::write(split.join("other/there.txt"), b"there").unwrap();
    let id = |r: &str| root.stat(&rel(r)).unwrap().identity;

    // Out of the volume, into it, file and folder: refused, and both stay where they are.
    for (from, to) in [
        ("here.txt", "other/moved.txt"),
        ("here-dir", "other/moved-dir"),
        ("other/there.txt", "moved-here.txt"),
        // The mount point itself cannot be moved either.
        ("other", "moved-mount"),
    ] {
        assert_eq!(
            root.rename_noreplace(&permit, &rel(from), &rel(to), id(from))
                .unwrap_err(),
            FsError::CrossVolume,
            "{from} to {to}"
        );
        assert!(root.stat(&rel(from)).is_ok());
        assert_eq!(root.stat(&rel(to)).unwrap_err(), FsError::NotFound);
    }
    assert_eq!(fs::read(split.join("here.txt")).unwrap(), b"here");
    assert_eq!(fs::read(split.join("other/there.txt")).unwrap(), b"there");
    // Inside the other volume a rename works.
    let _ = fs::remove_file(split.join("other/renamed.txt"));
    root.rename_noreplace(
        &permit,
        &rel("other/there.txt"),
        &rel("other/renamed.txt"),
        id("other/there.txt"),
    )
    .unwrap();

    // A tree with a mount point in it is not read as one tree.
    assert_eq!(
        root.snapshot_tree(&RelPath::root(), limits()).unwrap_err(),
        FsError::CrossVolume
    );
    assert_eq!(
        root.fingerprint(&RelPath::root(), limits()).unwrap_err(),
        FsError::CrossVolume
    );
    assert!(root.snapshot_tree(&rel("here-dir"), limits()).is_ok());
    assert!(root.snapshot_tree(&rel("other"), limits()).is_ok());

    // A measure for display leaves the other volume out and says that it did. It is no error.
    fs::write(split.join("other/big.bin"), vec![0u8; 100_000]).unwrap();
    let whole = root.measure_tree(&RelPath::root(), limits()).unwrap();
    assert!(!whole.complete);
    // here.txt, here-dir, here-dir/sub and more of this volume. Nothing of the other one.
    assert!(whole.entries >= 3 && whole.bytes >= 4, "{whole:?}");
    assert!(whole.bytes < 100_000, "{whole:?}");
    assert_eq!(
        root.measure_tree(&rel("here-dir"), limits()),
        Ok(TreeMeasure {
            bytes: 0,
            entries: 1,
            complete: true
        })
    );
    assert_eq!(
        root.measure_tree(&rel("priv/items"), limits()),
        Ok(TreeMeasure {
            bytes: 0,
            entries: 0,
            complete: false
        })
    );
    // Asked for itself, the mounted folder is measured on its own volume.
    let other = root.measure_tree(&rel("other"), limits()).unwrap();
    assert!(other.complete && other.bytes >= 100_000, "{other:?}");
    fs::remove_file(split.join("other/big.bin")).unwrap();

    // Deleting stops at a mount point and leaves what is on the other volume.
    fs::write(split.join("priv/.marker"), b"mine\n").unwrap();
    fs::write(split.join("priv/items/mnt/keep"), b"keep").unwrap();
    let private = root
        .open_private_dir(&permit, &rel("priv"), ".marker")
        .unwrap();
    assert_eq!(
        private.remove_tree(&permit, &rel("items")).unwrap_err(),
        FsError::CrossVolume
    );
    assert_eq!(
        fs::read(split.join("priv/items/mnt/keep")).unwrap(),
        b"keep"
    );
}
