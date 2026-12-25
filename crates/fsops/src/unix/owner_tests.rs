//! `FsRoot::owner_uid` in a sandbox.

use crate::{FsError, FsRoot};
use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER, RelPath};

#[test]
fn the_owner_is_read_for_the_object_itself_and_a_link_is_not_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    let root = FsRoot::create_sandbox(tmp.path(), &permit).unwrap();
    std::fs::create_dir(tmp.path().join("Notes.app")).unwrap();
    std::os::unix::fs::symlink("/", tmp.path().join("link")).unwrap();
    let me = root.owner_uid(&RelPath::root()).unwrap();
    let rel = |s: &str| RelPath::parse(s).unwrap();
    assert_eq!(root.owner_uid(&rel("Notes.app")), Ok(me));
    // The link itself is ours. What it points to (the root folder of the system) is not asked.
    assert_eq!(root.owner_uid(&rel("link")), Ok(me));
    assert_eq!(
        root.owner_uid(&rel("link/etc")),
        Err(FsError::SymlinkInPath)
    );
    assert_eq!(root.owner_uid(&rel("missing")), Err(FsError::NotFound));
}
