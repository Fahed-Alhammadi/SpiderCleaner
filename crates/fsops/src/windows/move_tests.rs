//! The move into another folder and the purge, on Windows. Same rules as the tests of the
//! other systems, and what only Windows has: junctions, letter case, short names, long paths,
//! read-only files, other streams of a file, and files that another program holds open.
//!
//! A second volume: the last test here, which needs one prepared for it
//! (`SPIDERCLEANER_TEST_SPLIT_ROOT`, made by `scripts/second-volume-windows.ps1`). The only
//! way to another volume below one opened root is a folder that the volume is mounted in.
//! Windows shows it as a junction on the volume of its folder: the way through it is refused
//! like every link, and the folder itself is told from a junction by the name it stores.
//! The rename by handle across two volumes is tested in `spidercleaner-winsys`.

use super::hooks::{self, Point};
use super::tests::{KINDS, Sandbox, junction, limits, link_dir, private, rel, sandbox};
use super::*;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SHARE_READ_WRITE: u32 = 1 | 2;

fn invalid_rename() -> FsError {
    FsError::Io {
        op: "rename",
        kind: ErrorKind::InvalidInput,
    }
}

// ---- the move ----

#[test]
fn rename_moves_a_file_and_a_folder_and_keeps_their_identity() {
    let s = sandbox();
    let p = &s.permit;
    s.mkdir("app/cache/deep");
    s.write("app/cache/deep/a.bin", b"aaaa");
    s.write("app/cache/b.txt", b"bb");
    s.mkdir("recovery/items");
    let folder = rel("app/cache");
    let before = s.root.fingerprint(&folder, limits()).unwrap();
    let to = rel("recovery/items/one");
    s.root
        .rename_noreplace(p, &folder, &to, before.identity)
        .unwrap();
    assert!(!s.path("app/cache").exists());
    assert_eq!(
        fs::read(s.path("recovery/items/one/deep/a.bin")).unwrap(),
        b"aaaa"
    );
    // The same object with the same content: identity and tree digest are unchanged.
    assert_eq!(s.root.fingerprint(&to, limits()).unwrap(), before);

    s.write("app/file.txt", b"file");
    let file = rel("app/file.txt");
    let file_before = s.root.fingerprint(&file, limits()).unwrap();
    let file_to = rel("recovery/items/two");
    s.root
        .rename_noreplace(p, &file, &file_to, file_before.identity)
        .unwrap();
    assert_eq!(s.root.fingerprint(&file_to, limits()).unwrap(), file_before);
    assert!(!s.path("app/file.txt").exists());

    // And back: a restore is the same move the other way.
    s.root
        .rename_noreplace(p, &to, &folder, before.identity)
        .unwrap();
    assert_eq!(s.root.fingerprint(&folder, limits()).unwrap(), before);
    assert!(!s.path("recovery/items/one").exists());
    s.outside_is_untouched();
}

#[test]
fn rename_moves_a_link_as_a_link() {
    for kind in KINDS {
        let s = sandbox();
        s.mkdir("dest");
        if !link_dir(kind, &s.outside(), &s.path("link")) {
            continue;
        }
        let id = s.id("link");
        s.root
            .rename_noreplace(&s.permit, &rel("link"), &rel("dest/link"), id)
            .unwrap();
        assert!(!s.path("link").exists(), "{kind:?}");
        assert_eq!(
            s.root.stat(&rel("dest/link")).unwrap().kind,
            ObjectKind::Symlink,
            "{kind:?}"
        );
        s.outside_is_untouched();
    }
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
    assert_eq!(
        s.root
            .rename_noreplace(&s.permit, &rel("missing"), &rel("c"), wrong)
            .unwrap_err(),
        FsError::NotFound
    );
}

#[test]
fn rename_never_replaces_whatever_is_at_the_destination() {
    let s = sandbox();
    let p = &s.permit;
    s.write("file", b"source file");
    s.mkdir("folder");
    s.write("folder/inside", b"source folder");
    s.write("taken-file", b"keep");
    s.mkdir("taken-empty");
    s.mkdir("taken-full");
    s.write("taken-full/x", b"keep");
    junction(&s.outside(), &s.path("taken-link"));
    for source in ["file", "folder"] {
        let id = s.id(source);
        for destination in ["taken-file", "taken-empty", "taken-full", "taken-link"] {
            assert_eq!(
                s.root
                    .rename_noreplace(p, &rel(source), &rel(destination), id)
                    .unwrap_err(),
                FsError::AlreadyExists,
                "{source} onto {destination}"
            );
        }
    }
    assert_eq!(fs::read(s.path("file")).unwrap(), b"source file");
    assert_eq!(fs::read(s.path("folder/inside")).unwrap(), b"source folder");
    assert_eq!(fs::read(s.path("taken-file")).unwrap(), b"keep");
    assert_eq!(fs::read_dir(s.path("taken-empty")).unwrap().count(), 0);
    assert_eq!(fs::read(s.path("taken-full/x")).unwrap(), b"keep");
    s.outside_is_untouched();
}

#[test]
fn a_destination_that_differs_only_in_letter_case_counts_as_taken() {
    let s = sandbox();
    s.write("source.txt", b"source");
    s.mkdir("dest");
    s.write("dest/Notes.TXT", b"keep");
    s.mkdir("dest/Folder");
    let id = s.id("source.txt");
    for taken in [
        "dest/notes.txt",
        "dest/NOTES.TXT",
        "dest/folder",
        "DEST/Notes.TXT",
    ] {
        assert_eq!(
            s.root
                .rename_noreplace(&s.permit, &rel("source.txt"), &rel(taken), id)
                .unwrap_err(),
            FsError::AlreadyExists,
            "{taken}"
        );
    }
    assert_eq!(fs::read(s.path("source.txt")).unwrap(), b"source");
    assert_eq!(fs::read(s.path("dest/Notes.TXT")).unwrap(), b"keep");
    // The folder on the way may be written in another letter case.
    s.root
        .rename_noreplace(&s.permit, &rel("source.txt"), &rel("DEST/new.txt"), id)
        .unwrap();
    assert_eq!(fs::read(s.path("dest/new.txt")).unwrap(), b"source");
}

#[test]
fn a_destination_that_appears_right_before_the_rename_is_kept() {
    let s = sandbox();
    s.mkdir("src");
    s.write("src/f", b"source");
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
    assert_eq!(fs::read(s.path("src/f")).unwrap(), b"source");
}

#[test]
fn a_source_swapped_right_before_the_rename_is_not_moved_at_all() {
    // On the other systems the foreign object is moved and put back. Here the object is
    // checked through the handle that is renamed, so the foreign one never moves.
    let s = sandbox();
    s.mkdir("src");
    s.write("src/f", b"original");
    s.mkdir("dest");
    let id = s.id("src");
    let (src, parked) = (s.path("src"), s.path("parked"));
    hooks::set(Point::BeforeRename, move || {
        fs::rename(&src, &parked).unwrap();
        fs::create_dir(&src).unwrap();
        fs::write(src.join("f"), b"foreign").unwrap();
    });
    assert_eq!(
        s.root
            .rename_noreplace(&s.permit, &rel("src"), &rel("dest/object"), id)
            .unwrap_err(),
        FsError::IdentityChanged
    );
    assert!(!hooks::pending());
    assert!(!s.path("dest/object").exists());
    assert_eq!(fs::read(s.path("src/f")).unwrap(), b"foreign");
    assert_eq!(fs::read(s.path("parked/f")).unwrap(), b"original");
    assert_eq!(s.id("parked"), id);
}

#[test]
fn a_source_swapped_for_a_link_right_before_the_rename_is_not_moved() {
    let s = sandbox();
    s.mkdir("src");
    s.mkdir("dest");
    let id = s.id("src");
    let (src, parked, outside) = (s.path("src"), s.path("parked"), s.outside());
    hooks::set(Point::BeforeRename, move || {
        fs::rename(&src, &parked).unwrap();
        junction(&outside, &src);
    });
    assert_eq!(
        s.root
            .rename_noreplace(&s.permit, &rel("src"), &rel("dest/object"), id)
            .unwrap_err(),
        FsError::IdentityChanged
    );
    assert!(!s.path("dest/object").exists());
    assert_eq!(s.root.stat(&rel("src")).unwrap().kind, ObjectKind::Symlink);
    s.outside_is_untouched();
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
    for (from, to) in [
        ("a", "a"),
        ("a", "A"),
        ("a", "a/b/c"),
        ("a", "A/B/c"),
        ("a/b", "a"),
    ] {
        assert_eq!(
            s.root.rename_noreplace(p, &rel(from), &rel(to), a),
            Err(invalid_rename()),
            "{from} to {to}"
        );
    }
    for (from, to) in [(RelPath::root(), rel("x")), (rel("a"), RelPath::root())] {
        assert_eq!(
            s.root.rename_noreplace(p, &from, &to, a),
            Err(invalid_rename())
        );
    }
    // Names Windows would read differently are refused before anything is opened.
    for bad in ["f:stream", "new.", "new ", "nul", "a*"] {
        assert!(
            matches!(
                s.root.rename_noreplace(p, &rel("f"), &rel(bad), s.id("f")),
                Err(FsError::Io { .. })
            ),
            "{bad}"
        );
    }
    assert_eq!(
        s.root
            .rename_noreplace(p, &rel("f"), &rel("missing/x"), s.id("f")),
        Err(FsError::NotFound)
    );
    assert_eq!(
        s.root
            .rename_noreplace(p, &rel("f"), &rel("f/x"), s.id("f")),
        Err(invalid_rename())
    );
    assert!(s.path("a/b").is_dir());
    assert_eq!(fs::read(s.path("f")).unwrap(), b"x");
}

#[test]
fn a_folder_is_not_moved_into_itself_under_its_short_name() {
    // `LongFolderName` has the short name `LONGFO~1` where the volume makes short names. The
    // text of the two paths does not show that one lies in the other. The identities do.
    let s = sandbox();
    s.mkdir("LongFolderName/inner");
    let id = s.id("LongFolderName");
    if !s.path("LONGFO~1/inner").is_dir() {
        println!("note: this volume makes no short names, nothing to test");
        return;
    }
    assert_eq!(
        s.root.rename_noreplace(
            &s.permit,
            &rel("LongFolderName"),
            &rel("LONGFO~1/inner/x"),
            id
        ),
        Err(invalid_rename())
    );
    assert!(s.path("LongFolderName/inner").is_dir());
    assert_eq!(
        fs::read_dir(s.path("LongFolderName/inner"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn long_paths_are_moved_fingerprinted_and_purged() {
    let s = sandbox();
    let own = private(&s);
    s.mkdir("own/items");
    // Twelve levels of forty letters: far above the 260 letters of an old Windows path.
    let level = "d".repeat(40);
    let deep = [level.as_str(); 12].join("/");
    let top = format!("app/{deep}");
    {
        let root = FsRoot::open_sandbox(&s.tmp.path().join("root")).unwrap();
        let mut path = rel("app");
        root.create_private_dir(&s.permit, &path).unwrap();
        for _ in 0..12 {
            path = path.join(&level).unwrap();
            root.create_private_dir(&s.permit, &path).unwrap();
        }
        root.write_new_file(&s.permit, &path.join("file.txt").unwrap(), b"deep")
            .unwrap();
    }
    assert!(s.root.display_path(&rel(&top)).as_os_str().len() > 480);
    assert_eq!(
        s.root
            .read_file(&rel(&format!("{top}/file.txt")), 99)
            .unwrap(),
        b"deep"
    );
    let before = s.root.fingerprint(&rel("app"), limits()).unwrap();
    assert_eq!(before.tree.as_ref().unwrap().entries, 13);
    // Moved as a whole, and one piece from the far end to the top.
    s.root
        .rename_noreplace(
            &s.permit,
            &rel("app"),
            &rel("own/items/app"),
            before.identity,
        )
        .unwrap();
    assert_eq!(
        s.root.fingerprint(&rel("own/items/app"), limits()).unwrap(),
        before
    );
    let file = rel(&format!("own/items/{top}/file.txt"));
    let file_id = s.root.stat(&file).unwrap().identity;
    s.root
        .rename_noreplace(&s.permit, &file, &rel("out.txt"), file_id)
        .unwrap();
    assert_eq!(fs::read(s.path("out.txt")).unwrap(), b"deep");
    own.remove_tree(&s.permit, &rel("items/app")).unwrap();
    assert!(!s.path("own/items/app").exists());
    assert_eq!(fs::read_dir(s.path("own/items")).unwrap().count(), 0);
}

#[test]
fn read_only_files_are_moved_and_keep_the_attribute() {
    let s = sandbox();
    s.mkdir("app");
    s.write("app/locked.txt", b"read only");
    let path = s.path("app/locked.txt");
    let mut perms = fs::metadata(&path).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&path, perms).unwrap();
    s.mkdir("dest");
    // The file alone, then the folder that holds it.
    let id = s.id("app/locked.txt");
    s.root
        .rename_noreplace(
            &s.permit,
            &rel("app/locked.txt"),
            &rel("dest/locked.txt"),
            id,
        )
        .unwrap();
    assert!(
        fs::metadata(s.path("dest/locked.txt"))
            .unwrap()
            .permissions()
            .readonly()
    );
    let dest = s.id("dest");
    s.root
        .rename_noreplace(&s.permit, &rel("dest"), &rel("app/dest"), dest)
        .unwrap();
    assert_eq!(
        fs::read(s.path("app/dest/locked.txt")).unwrap(),
        b"read only"
    );
    assert!(
        fs::metadata(s.path("app/dest/locked.txt"))
            .unwrap()
            .permissions()
            .readonly()
    );
}

#[test]
fn the_other_streams_of_a_file_move_with_it() {
    let s = sandbox();
    s.mkdir("app");
    s.write("app/doc.txt", b"main");
    // `name:stream` is a second stream of the same file. `std::fs` writes it by path.
    let stream = |path: PathBuf| {
        let mut text = path.into_os_string();
        text.push(":note");
        PathBuf::from(text)
    };
    fs::write(stream(s.path("app/doc.txt")), b"in the other stream").unwrap();
    s.mkdir("dest");
    let id = s.id("app/doc.txt");
    s.root
        .rename_noreplace(&s.permit, &rel("app/doc.txt"), &rel("dest/doc.txt"), id)
        .unwrap();
    assert_eq!(fs::read(s.path("dest/doc.txt")).unwrap(), b"main");
    assert_eq!(
        fs::read(stream(s.path("dest/doc.txt"))).unwrap(),
        b"in the other stream"
    );
    // Inside a folder that is moved as a whole too.
    let dest = s.id("dest");
    s.root
        .rename_noreplace(&s.permit, &rel("dest"), &rel("app/dest"), dest)
        .unwrap();
    assert_eq!(
        fs::read(stream(s.path("app/dest/doc.txt"))).unwrap(),
        b"in the other stream"
    );
}

/// Another program that opens `file` the ordinary way (others may read and write, not rename
/// or delete) and holds it until it is stopped. Returns when the file is open.
fn holder(s: &Sandbox, file: &Path) -> Child {
    let ready = s.tmp.path().join(format!(
        "ready-{}",
        file.file_name().unwrap().to_string_lossy()
    ));
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    let powershell = system
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    let script = format!(
        "$f = [System.IO.File]::Open('{}', 'Open', 'Read', 'ReadWrite'); \
         Set-Content -LiteralPath '{}' -Value ready; Start-Sleep -Seconds 120",
        file.display(),
        ready.display()
    );
    let child = Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let begin = Instant::now();
    while !ready.exists() {
        assert!(
            begin.elapsed() < Duration::from_secs(60),
            "the other program never opened the file"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    child
}

fn stop(mut child: Child) {
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn a_file_that_another_program_holds_open_is_not_moved_and_nothing_else_is() {
    let s = sandbox();
    s.mkdir("app/sub");
    s.write("app/sub/held.txt", b"held");
    s.write("app/sub/free.txt", b"free");
    s.mkdir("dest");
    let other = holder(&s, &s.path("app/sub/held.txt"));
    let before = s.root.fingerprint(&rel("app"), limits()).unwrap();

    // The file itself.
    let file_id = s.id("app/sub/held.txt");
    assert_eq!(
        s.root
            .rename_noreplace(
                &s.permit,
                &rel("app/sub/held.txt"),
                &rel("dest/held.txt"),
                file_id
            )
            .unwrap_err(),
        FsError::PermissionDenied
    );
    // The folder it lies in, and the folder above that.
    for folder in ["app/sub", "app"] {
        let id = s.id(folder);
        assert_eq!(
            s.root
                .rename_noreplace(&s.permit, &rel(folder), &rel("dest/folder"), id)
                .unwrap_err(),
            FsError::PermissionDenied,
            "{folder}"
        );
    }
    // Nothing moved, not even a part.
    assert_eq!(fs::read_dir(s.path("dest")).unwrap().count(), 0);
    assert_eq!(s.root.fingerprint(&rel("app"), limits()).unwrap(), before);
    // A file next to it is free.
    let free = s.id("app/sub/free.txt");
    s.root
        .rename_noreplace(
            &s.permit,
            &rel("app/sub/free.txt"),
            &rel("dest/free.txt"),
            free,
        )
        .unwrap();

    stop(other);
    let id = s.id("app");
    s.root
        .rename_noreplace(&s.permit, &rel("app"), &rel("dest/folder"), id)
        .unwrap();
    assert_eq!(
        fs::read(s.path("dest/folder/sub/held.txt")).unwrap(),
        b"held"
    );
}

#[test]
fn a_file_held_open_inside_this_program_is_not_moved_either() {
    let s = sandbox();
    s.write("held.txt", b"held");
    s.mkdir("dest");
    let id = s.id("held.txt");
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ_WRITE)
        .open(s.path("held.txt"))
        .unwrap();
    assert_eq!(
        s.root
            .rename_noreplace(&s.permit, &rel("held.txt"), &rel("dest/held.txt"), id)
            .unwrap_err(),
        FsError::PermissionDenied
    );
    assert!(s.path("held.txt").is_file() && !s.path("dest/held.txt").exists());
    drop(handle);
    s.root
        .rename_noreplace(&s.permit, &rel("held.txt"), &rel("dest/held.txt"), id)
        .unwrap();
}

#[test]
fn a_folder_that_is_held_open_cannot_be_swapped_by_anybody() {
    // What the other systems notice afterwards, Windows refuses beforehand.
    let s = sandbox();
    let own = private(&s);
    s.mkdir("own/items");
    assert!(fs::rename(s.path("own"), s.path("elsewhere")).is_err());
    assert!(fs::remove_dir(s.path("own/items")).is_ok());
    assert!(fs::remove_dir(s.path("own")).is_err());
    assert!(s.path("own/marker").is_file());
    drop(own);
    fs::rename(s.path("own"), s.path("elsewhere")).unwrap();
}

// ---- the purge ----

#[test]
fn remove_tree_deletes_below_a_private_dir_and_follows_nothing() {
    for kind in KINDS {
        let s = sandbox();
        let own = private(&s);
        s.mkdir("own/items/one/sub/deeper");
        s.write("own/items/one/a.txt", b"a");
        s.write("own/items/one/sub/b.txt", b"b");
        s.write("own/items/one/sub/deeper/c.txt", b"c");
        s.mkdir("own/items/two");
        s.write("own/items/two/keep.txt", b"keep");
        if !link_dir(kind, &s.outside(), &s.path("own/items/one/sub/link")) {
            continue;
        }
        own.remove_tree(&s.permit, &rel("items/one")).unwrap();
        assert!(!s.path("own/items/one").exists(), "{kind:?}");
        assert_eq!(fs::read(s.path("own/items/two/keep.txt")).unwrap(), b"keep");
        assert!(s.path("own/marker").is_file());
        s.outside_is_untouched();
        // One file, and a link as the thing itself.
        own.remove_tree(&s.permit, &rel("items/two/keep.txt"))
            .unwrap();
        assert!(link_dir(kind, &s.outside(), &s.path("own/items/link")));
        own.remove_tree(&s.permit, &rel("items/link")).unwrap();
        assert!(!s.path("own/items/link").exists());
        s.outside_is_untouched();
        assert_eq!(
            own.remove_tree(&s.permit, &rel("items/missing"))
                .unwrap_err(),
            FsError::NotFound
        );
    }
}

#[test]
fn remove_tree_deletes_read_only_files_and_folders() {
    let s = sandbox();
    let own = private(&s);
    s.mkdir("own/items/one/sub");
    s.write("own/items/one/sub/locked.txt", b"x");
    for path in ["own/items/one/sub/locked.txt", "own/items/one/sub"] {
        let mut perms = fs::metadata(s.path(path)).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(s.path(path), perms).unwrap();
    }
    own.remove_tree(&s.permit, &rel("items/one")).unwrap();
    assert!(!s.path("own/items/one").exists());
}

#[test]
fn remove_tree_refuses_the_folder_itself_its_marker_and_links_on_the_way() {
    let s = sandbox();
    let own = private(&s);
    s.mkdir("own/items/one");
    s.write("own/items/one/f.txt", b"keep");
    assert!(matches!(
        own.remove_tree(&s.permit, &RelPath::root()).unwrap_err(),
        FsError::Io { .. }
    ));
    for marker in ["marker", "MARKER", "Marker"] {
        assert_eq!(
            own.remove_tree(&s.permit, &rel(marker)).unwrap_err(),
            FsError::PermissionDenied,
            "{marker}"
        );
    }
    assert!(s.path("own/marker").is_file());
    // A junction on the way to the thing to delete: refused, and the outside stays.
    fs::create_dir(s.outside().join("victim")).unwrap();
    fs::write(s.outside().join("victim").join("v.txt"), b"v").unwrap();
    junction(&s.outside(), &s.path("own/items/way"));
    assert_eq!(
        own.remove_tree(&s.permit, &rel("items/way/victim"))
            .unwrap_err(),
        FsError::SymlinkInPath
    );
    assert_eq!(
        fs::read(s.outside().join("victim").join("v.txt")).unwrap(),
        b"v"
    );
    assert_eq!(fs::read(s.path("own/items/one/f.txt")).unwrap(), b"keep");
    for bad in ["items/one/f.txt:stream", "items/one."] {
        assert!(
            matches!(
                own.remove_tree(&s.permit, &rel(bad)).unwrap_err(),
                FsError::Io { .. }
            ),
            "{bad}"
        );
    }
    assert_eq!(fs::read(s.path("own/items/one/f.txt")).unwrap(), b"keep");
}

#[test]
fn a_purge_stops_at_a_file_another_program_holds_and_says_so() {
    let s = sandbox();
    let own = private(&s);
    s.mkdir("own/items/one");
    s.write("own/items/one/held.txt", b"held");
    let other = holder(&s, &s.path("own/items/one/held.txt"));
    assert_eq!(
        own.remove_tree(&s.permit, &rel("items/one")).unwrap_err(),
        FsError::PermissionDenied
    );
    assert_eq!(fs::read(s.path("own/items/one/held.txt")).unwrap(), b"held");
    stop(other);
    own.remove_tree(&s.permit, &rel("items/one")).unwrap();
    assert!(!s.path("own/items/one").exists());
}

#[test]
fn a_private_dir_keeps_pointing_at_the_folder_it_opened() {
    let s = sandbox();
    let own = private(&s);
    s.mkdir("own/items/one");
    s.write("own/items/one/f", b"x");
    // The folder cannot be taken away while it is open, so the purge works on what it opened.
    assert!(fs::rename(s.path("own"), s.path("moved")).is_err());
    own.remove_tree(&s.permit, &rel("items/one")).unwrap();
    assert!(!s.path("own/items/one").exists());
    assert_eq!(own.identity(), s.id("own"));
}

// ---- a running program, names Windows reads differently, a root on a network path ----

/// A copy of a program of Windows, started from `exe`. It runs for about half a minute and
/// changes nothing. Its working folder is not the folder it lies in.
fn running_copy(s: &Sandbox, exe: &Path) -> Child {
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    fs::copy(system.join("System32").join("ping.exe"), exe).unwrap();
    Command::new(exe)
        .args(["-n", "30", "127.0.0.1"])
        .current_dir(s.tmp.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// Ends the program and waits until Windows has let go of its file.
fn end_and_release(mut child: Child, exe: &Path) {
    child.kill().unwrap();
    child.wait().unwrap();
    let begin = Instant::now();
    while fs::OpenOptions::new().write(true).open(exe).is_err() {
        assert!(begin.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Tries `step` until it works, for up to 20 seconds. Right after a program was ended, a virus
/// scanner or the system itself may still hold its file for a moment. The operations then
/// answer `PermissionDenied` or `InUse` and change nothing, which is right, and a person would
/// simply try again.
fn eventually(mut step: impl FnMut() -> Result<(), FsError>) {
    let begin = Instant::now();
    loop {
        match step() {
            Ok(()) => return,
            Err(FsError::PermissionDenied | FsError::InUse)
                if begin.elapsed() < Duration::from_secs(20) =>
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => panic!("{e:?}"),
        }
    }
}

#[test]
fn a_folder_whose_program_is_running_is_not_moved() {
    let s = sandbox();
    s.mkdir("app/bin");
    s.write("app/data.txt", b"data");
    s.mkdir("dest");
    let exe = s.path("app/bin/tool.exe");
    let child = running_copy(&s, &exe);
    // Windows itself would move the folder: a running program holds no handle on its file.
    // So the answer comes from the check before the move.
    for folder in ["app", "app/bin"] {
        let id = s.id(folder);
        assert_eq!(
            s.root
                .rename_noreplace(&s.permit, &rel(folder), &rel("dest/moved"), id)
                .unwrap_err(),
            FsError::InUse,
            "{folder}"
        );
    }
    // The program file alone is the same case.
    let id = s.id("app/bin/tool.exe");
    assert_eq!(
        s.root
            .rename_noreplace(
                &s.permit,
                &rel("app/bin/tool.exe"),
                &rel("dest/tool.exe"),
                id
            )
            .unwrap_err(),
        FsError::InUse
    );
    assert_eq!(fs::read_dir(s.path("dest")).unwrap().count(), 0);
    assert!(exe.is_file());
    assert_eq!(fs::read(s.path("app/data.txt")).unwrap(), b"data");

    end_and_release(child, &exe);
    let id = s.id("app");
    eventually(|| {
        s.root
            .rename_noreplace(&s.permit, &rel("app"), &rel("dest/moved"), id)
    });
    assert!(s.path("dest/moved/bin/tool.exe").is_file());
}

#[test]
fn a_purge_of_a_folder_whose_program_is_running_removes_nothing() {
    let s = sandbox();
    let own = private(&s);
    s.mkdir("own/items/one/bin");
    // Files that sort before and after the program: none of them may go.
    s.write("own/items/one/a-data.txt", b"a");
    s.write("own/items/one/z-data.txt", b"z");
    let exe = s.path("own/items/one/bin/tool.exe");
    let child = running_copy(&s, &exe);
    assert_eq!(
        own.check_not_in_use(&rel("items/one")).unwrap_err(),
        FsError::InUse
    );
    assert_eq!(
        own.remove_tree(&s.permit, &rel("items/one")).unwrap_err(),
        FsError::InUse
    );
    assert_eq!(fs::read(s.path("own/items/one/a-data.txt")).unwrap(), b"a");
    assert_eq!(fs::read(s.path("own/items/one/z-data.txt")).unwrap(), b"z");
    assert!(exe.is_file());

    end_and_release(child, &exe);
    eventually(|| own.check_not_in_use(&rel("items/one")));
    eventually(|| own.remove_tree(&s.permit, &rel("items/one")));
    assert!(!s.path("own/items/one").exists());
    assert_eq!(
        own.check_not_in_use(&rel("items/one")).unwrap_err(),
        FsError::NotFound
    );
}

#[test]
fn a_read_only_file_is_moved_unless_it_could_be_a_program() {
    let s = sandbox();
    s.mkdir("plain");
    s.mkdir("program");
    s.mkdir("dest");
    // A write open cannot ask a read-only file. One that does not start with `MZ` cannot be
    // a running program. One that does might be, so it is not moved.
    s.write("plain/notes.txt", b"just text");
    s.write("plain/short", b"M");
    s.write("plain/empty", b"");
    s.write("program/tool.dll", b"MZ\x90\x00 made-up program");
    let read_only = |path: &str, on: bool| {
        let mut perms = fs::metadata(s.path(path)).unwrap().permissions();
        perms.set_readonly(on);
        fs::set_permissions(s.path(path), perms).unwrap();
    };
    for path in [
        "plain/notes.txt",
        "plain/short",
        "plain/empty",
        "program/tool.dll",
    ] {
        read_only(path, true);
    }
    let id = s.id("program");
    assert_eq!(
        s.root
            .rename_noreplace(&s.permit, &rel("program"), &rel("dest/program"), id)
            .unwrap_err(),
        FsError::InUse
    );
    assert!(s.path("program/tool.dll").is_file());
    let id = s.id("plain");
    s.root
        .rename_noreplace(&s.permit, &rel("plain"), &rel("dest/plain"), id)
        .unwrap();
    assert_eq!(
        fs::read(s.path("dest/plain/notes.txt")).unwrap(),
        b"just text"
    );
    // Writable again, it is an ordinary file that nobody runs.
    read_only("program/tool.dll", false);
    let id = s.id("program");
    s.root
        .rename_noreplace(&s.permit, &rel("program"), &rel("dest/program"), id)
        .unwrap();
}

/// A path Windows takes as it is written, so that a name with a dot at its end can be made.
fn verbatim(path: &Path) -> PathBuf {
    PathBuf::from(format!(r"\\?\{}", path.display()))
}

#[test]
fn a_folder_with_a_name_windows_reads_differently_is_unsupported_and_never_not_found() {
    let s = sandbox();
    let own = private(&s);
    s.mkdir("tree/ok");
    s.write("tree/ok/f.txt", b"f");
    s.mkdir("dest");
    fs::create_dir(verbatim(&s.path("tree")).join("sub.")).unwrap();
    fs::write(
        verbatim(&s.path("tree")).join("sub.").join("inside.txt"),
        b"x",
    )
    .unwrap();
    assert_eq!(
        s.root.snapshot_tree(&rel("tree"), limits()).unwrap_err(),
        FsError::UnsupportedName
    );
    assert_eq!(
        s.root.fingerprint(&rel("tree"), limits()).unwrap_err(),
        FsError::UnsupportedName
    );
    // It is not moved either, and it is still there.
    let id = s.id("tree");
    assert_eq!(
        s.root
            .rename_noreplace(&s.permit, &rel("tree"), &rel("dest/tree"), id)
            .unwrap_err(),
        FsError::UnsupportedName
    );
    assert_eq!(fs::read(s.path("tree/ok/f.txt")).unwrap(), b"f");
    // The same for a file with such a name, and inside a private folder for a purge.
    s.mkdir("files");
    fs::write(verbatim(&s.path("files")).join("a."), b"a").unwrap();
    assert_eq!(
        s.root.snapshot_tree(&rel("files"), limits()).unwrap_err(),
        FsError::UnsupportedName
    );
    s.mkdir("own/items/one");
    s.write("own/items/one/keep.txt", b"keep");
    fs::create_dir(verbatim(&s.path("own/items/one")).join("sub.")).unwrap();
    assert_eq!(
        own.remove_tree(&s.permit, &rel("items/one")).unwrap_err(),
        FsError::UnsupportedName
    );
    assert_eq!(fs::read(s.path("own/items/one/keep.txt")).unwrap(), b"keep");
    // Taken away by hand so that the temporary folder can be removed.
    fs::remove_dir_all(verbatim(&s.path("tree"))).unwrap();
    fs::remove_dir_all(verbatim(&s.path("files"))).unwrap();
    fs::remove_dir_all(verbatim(&s.path("own/items/one"))).unwrap();
}

#[test]
fn a_root_on_a_network_path_is_refused_with_its_own_error() {
    let s = sandbox();
    let local = s.root.display_path(&RelPath::root());
    let text = local.to_string_lossy().into_owned();
    // The same folder as this computer's own share names it: `\\localhost\C$\...`.
    let (drive, rest) = text.split_at(1);
    let unc = PathBuf::from(format!(r"\\localhost\{drive}${}", &rest[1..]));
    if !unc.join(SANDBOX_MARKER).is_file() {
        println!("note: {} cannot be reached, nothing to test", unc.display());
        return;
    }
    assert_eq!(
        FsRoot::open_sandbox(&unc).map(|_| ()).unwrap_err(),
        FsError::NotLocal
    );
    // The local path of the same folder still opens.
    assert!(FsRoot::open_sandbox(&local).is_ok());
}

// ---- another volume ----

/// Needs a folder that spans two volumes, which a test cannot make without the rights of an
/// administrator and a spare volume. A run that has one (`scripts/second-volume-windows.ps1`
/// makes it with a virtual disk and takes it away again) names the folder in
/// `SPIDERCLEANER_TEST_SPLIT_ROOT`: the folder itself on one volume, and the other volume
/// mounted in `other` and in `priv\items\mnt` in it. Without the variable the test does
/// nothing and says so.
///
/// The rule is the one of the other systems: nothing is moved to, from or with another
/// volume, and a delete stops at it. What differs is how Windows shows a mounted folder: as
/// a junction that lies on the volume of its folder. So the way through it is refused like
/// every link, and the folder itself is told from a junction by the name it stores.
#[test]
fn another_volume_is_never_crossed() {
    let Some(split) = std::env::var_os("SPIDERCLEANER_TEST_SPLIT_ROOT") else {
        eprintln!("SPIDERCLEANER_TEST_SPLIT_ROOT is not set: the cross-volume test did not run");
        return;
    };
    let split = PathBuf::from(split);
    fs::write(split.join(SANDBOX_MARKER), "spidercleaner-sandbox v1\n").unwrap();
    let root = FsRoot::open_sandbox(&split).unwrap();
    let permit = spidercleaner_core::BuildSafety::current(spidercleaner_core::DEV_IDENTIFIER)
        .sandbox_permit();

    fs::write(split.join("here.txt"), b"here").unwrap();
    fs::create_dir_all(split.join("here-dir/sub")).unwrap();
    fs::write(split.join("other/there.txt"), b"there").unwrap();
    fs::write(split.join("priv/near.txt"), b"near").unwrap();
    // Windows itself says that `other` is another volume: its plain rename refuses.
    assert_eq!(
        fs::rename(split.join("here.txt"), split.join("other/probe.txt"))
            .expect_err("the prepared folder is one volume")
            .kind(),
        ErrorKind::CrossesDevices
    );
    // The mounted folder looks like a link that lies on this volume.
    let mounted = root.stat(&rel("other")).unwrap();
    assert_eq!(mounted.kind, ObjectKind::Symlink);
    assert_eq!(
        mounted.identity.dev,
        root.stat(&RelPath::root()).unwrap().identity.dev
    );
    let id = |r: &str| root.stat(&rel(r)).unwrap().identity;

    // Out of the volume and into it: the way goes through the mounted folder and is refused.
    for (from, to, expect) in [
        ("here.txt", "other/moved.txt", id("here.txt")),
        ("here-dir", "other/moved-dir", id("here-dir")),
        ("other/there.txt", "moved-here.txt", id("here.txt")),
    ] {
        assert_eq!(
            root.rename_noreplace(&permit, &rel(from), &rel(to), expect)
                .unwrap_err(),
            FsError::SymlinkInPath,
            "{from} to {to}"
        );
    }
    assert_eq!(
        root.stat(&rel("other/there.txt")).unwrap_err(),
        FsError::SymlinkInPath
    );
    // The mounted folder itself cannot be moved, though Windows would rename it.
    assert_eq!(
        root.rename_noreplace(&permit, &rel("other"), &rel("moved-mount"), id("other"))
            .unwrap_err(),
        FsError::CrossVolume
    );
    assert!(!split.join("moved-mount").exists());
    assert_eq!(fs::read(split.join("here.txt")).unwrap(), b"here");
    assert!(split.join("here-dir/sub").is_dir());
    assert_eq!(fs::read(split.join("other/there.txt")).unwrap(), b"there");
    assert!(!split.join("other/moved.txt").exists());
    assert!(!split.join("other/moved-dir").exists());
    assert!(!split.join("moved-here.txt").exists());

    // A tree with a mounted folder in it is not read as one tree, so it gets no fingerprint
    // and is never moved. A plain junction in a tree is still read as a link.
    for holds in ["", "priv", "priv/items"] {
        let holds = if holds.is_empty() {
            RelPath::root()
        } else {
            rel(holds)
        };
        assert_eq!(
            root.snapshot_tree(&holds, limits()).unwrap_err(),
            FsError::CrossVolume,
            "{holds}"
        );
        assert_eq!(
            root.fingerprint(&holds, limits()).unwrap_err(),
            FsError::CrossVolume,
            "{holds}"
        );
    }
    let link = split.join("here-dir").join("link");
    junction(&split.join("here-dir").join("sub"), &link);
    assert!(root.snapshot_tree(&rel("here-dir"), limits()).is_ok());
    fs::remove_dir(&link).unwrap();

    // A measure for display leaves the other volume out and says that it did. It is no
    // error. The mounted folder is not counted, and nothing on its volume is.
    fs::write(split.join("other/big.bin"), vec![0u8; 100_000]).unwrap();
    let whole = root.measure_tree(&RelPath::root(), limits()).unwrap();
    assert!(!whole.complete);
    // here.txt, here-dir, here-dir/sub and more of this volume.
    assert!(whole.entries >= 3 && whole.bytes >= 4, "{whole:?}");
    assert!(whole.bytes < 100_000, "{whole:?}");
    assert_eq!(
        root.measure_tree(&rel("priv/items"), limits()),
        Ok(TreeMeasure {
            bytes: 0,
            entries: 0,
            complete: false
        })
    );
    assert_eq!(
        root.measure_tree(&rel("here-dir"), limits()),
        Ok(TreeMeasure {
            bytes: 0,
            entries: 1,
            complete: true
        })
    );
    // Asked for itself, the mounted folder is refused like every link.
    assert_eq!(
        root.measure_tree(&rel("other"), limits()).unwrap_err(),
        FsError::SymlinkInPath
    );
    fs::remove_file(split.join("other/big.bin")).unwrap();

    // Deleting stops at a mounted folder. It stays mounted, and what is on the other volume
    // stays too (the same volume is mounted in `other`, so the file is read there as well).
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
        private.remove_tree(&permit, &rel("items/mnt")).unwrap_err(),
        FsError::CrossVolume
    );
    assert_eq!(
        fs::read(split.join("priv/items/mnt/keep")).unwrap(),
        b"keep"
    );
    assert_eq!(fs::read(split.join("other/keep")).unwrap(), b"keep");
    println!("the cross-volume test ran");
}
