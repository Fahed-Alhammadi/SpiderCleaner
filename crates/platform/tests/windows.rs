//! On Windows a root can be opened, read and changed (`spidercleaner-fsops`, `windows.rs`), so
//! the made-up system can be built there too. The other tests of the fixture run on Windows as
//! well (`fixture.rs`). This one is the first thing to look at when they all fail.

#![cfg(windows)]

use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER, Platform};
use spidercleaner_platform::{FixtureAdapter, FixtureBuilder, PlatformAdapter};

#[test]
fn the_fixture_can_be_built_and_read_on_windows() {
    let tmp = tempfile::tempdir().unwrap();
    let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    FixtureBuilder::sample(Platform::Windows)
        .build(tmp.path(), &permit)
        .map(|_| ())
        .expect("the sample system is built");
    let adapter = FixtureAdapter::open_dir(tmp.path(), Platform::Windows).expect("opened");
    let inventory = adapter.inventory().expect("listed");
    assert!(inventory.complete);
    assert!(!inventory.apps.is_empty());
}
