//! `FsRoot::open_real` on Windows, in a release test build only. Everything happens in a
//! temporary folder.

use crate::{FsError, FsRoot, RootMode};
use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER, RELEASE_IDENTIFIER, RelPath};
use std::path::{Path, PathBuf};

fn real_permit() -> spidercleaner_core::MutationPermit {
    BuildSafety::current(RELEASE_IDENTIFIER)
        .real_roots_permit()
        .expect("a release build with the released identifier")
}

#[test]
fn a_real_root_opens_only_with_a_real_roots_permit() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let sandbox = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    assert_eq!(
        FsRoot::open_real(&dir, &sandbox).map(|_| ()).unwrap_err(),
        FsError::PermitMismatch
    );
    let root = FsRoot::open_real(&dir, &real_permit()).unwrap();
    assert_eq!(root.mode(), RootMode::Real);
    assert_eq!(root.display_path(&RelPath::root()), dir);
    // A real root takes no sandbox permit for a change, and a real-roots permit works.
    let name = RelPath::parse("made-here").unwrap();
    assert_eq!(
        root.create_private_dir(&sandbox, &name).unwrap_err(),
        FsError::PermitMismatch
    );
    root.create_private_dir(&real_permit(), &name).unwrap();
    assert!(dir.join("made-here").is_dir());
    // A move on a real root takes the same permit, and no other.
    let id = root.stat(&name).unwrap().identity;
    let moved = RelPath::parse("moved").unwrap();
    assert_eq!(
        root.rename_noreplace(&sandbox, &name, &moved, id)
            .unwrap_err(),
        FsError::PermitMismatch
    );
    assert!(dir.join("made-here").is_dir());
    root.rename_noreplace(&real_permit(), &name, &moved, id)
        .unwrap();
    assert!(dir.join("moved").is_dir() && !dir.join("made-here").exists());
}

#[test]
fn a_real_root_must_be_an_absolute_folder_and_no_link() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let permit = real_permit();
    let err = |p: &Path| FsRoot::open_real(p, &permit).map(|_| ()).unwrap_err();
    assert!(matches!(
        err(Path::new("relative\\folder")),
        FsError::Io { .. }
    ));
    assert_eq!(err(&dir.join("missing")), FsError::NotFound);
    std::fs::write(dir.join("file"), b"x").unwrap();
    assert_eq!(err(&dir.join("file")), FsError::NotADirectory);
    std::fs::create_dir(dir.join("target")).unwrap();
    // A junction needs no special right.
    let system = std::env::var_os("SystemRoot").unwrap();
    let done = std::process::Command::new(PathBuf::from(system).join("System32").join("cmd.exe"))
        .args(["/d", "/c", "mklink", "/J"])
        .arg(dir.join("link"))
        .arg(dir.join("target"))
        .output()
        .unwrap();
    assert!(done.status.success());
    assert_eq!(err(&dir.join("link")), FsError::SymlinkInPath);
    assert!(FsRoot::open_real(&dir.join("target"), &permit).is_ok());
}
