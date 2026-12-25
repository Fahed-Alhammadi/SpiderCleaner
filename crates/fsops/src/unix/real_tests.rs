//! `FsRoot::open_real`, in a release test build only. Everything happens in a temporary folder.

use crate::{FsError, FsRoot, RootMode};
use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER, RELEASE_IDENTIFIER, RelPath};

fn real_permit() -> spidercleaner_core::MutationPermit {
    BuildSafety::current(RELEASE_IDENTIFIER)
        .real_roots_permit()
        .expect("a release build with the released identifier")
}

#[test]
fn a_real_root_opens_only_with_a_real_roots_permit() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let sandbox = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    assert_eq!(
        FsRoot::open_real(&dir, &sandbox).map(|_| ()).unwrap_err(),
        FsError::PermitMismatch
    );
    let root = FsRoot::open_real(&dir, &real_permit()).unwrap();
    assert_eq!(root.mode(), RootMode::Real);
    // A real root takes no sandbox permit for a change, and a real-roots permit works.
    let name = RelPath::parse("made-here").unwrap();
    assert_eq!(
        root.create_private_dir(&sandbox, &name).unwrap_err(),
        FsError::PermitMismatch
    );
    root.create_private_dir(&real_permit(), &name).unwrap();
    assert!(dir.join("made-here").is_dir());
}

#[test]
fn a_real_root_must_be_an_absolute_folder_and_no_link() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let permit = real_permit();
    let err = |p: &std::path::Path| FsRoot::open_real(p, &permit).map(|_| ()).unwrap_err();
    assert!(matches!(
        err(std::path::Path::new("relative/folder")),
        FsError::Io { .. }
    ));
    assert_eq!(err(&dir.join("missing")), FsError::NotFound);
    std::fs::write(dir.join("file"), b"x").unwrap();
    assert_eq!(err(&dir.join("file")), FsError::NotADirectory);
    std::fs::create_dir(dir.join("target")).unwrap();
    std::os::unix::fs::symlink(dir.join("target"), dir.join("link")).unwrap();
    assert_eq!(err(&dir.join("link")), FsError::SymlinkInPath);
}

#[test]
fn the_owner_of_an_object_is_read_without_following_a_link() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let root = FsRoot::open_real(&dir, &real_permit()).unwrap();
    std::fs::create_dir(dir.join("app")).unwrap();
    let me = root.owner_uid(&RelPath::root()).unwrap();
    assert_eq!(root.owner_uid(&RelPath::parse("app").unwrap()), Ok(me));
    assert_eq!(
        root.owner_uid(&RelPath::parse("gone").unwrap()),
        Err(FsError::NotFound)
    );
}
