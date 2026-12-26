//! Tests of the fixture adapter. Every test works inside a temporary folder that it creates and
//! that is removed afterwards. Nothing outside that folder is read or changed.
//!
//! macOS and Linux only: on Windows no root can be opened yet (see `tests/windows.rs`).

#![cfg(any(unix, windows))]

use spidercleaner_core::exact_id::{self, evidence_for, match_name};
use spidercleaner_core::{
    AppId, AppKey, BlockReason, BuildSafety, CancelToken, Classification, Clock, DEV_IDENTIFIER,
    InstallSource, MutationPermit, NameMatch, NativeOutcome, NotRemoved, ObjectKind, PlaceId,
    Platform, RelPath, Scope, VerifiedRemoval, verify_removal,
};
use spidercleaner_fsops::{FsError, FsRoot};
use spidercleaner_platform::fixture::{DATA_DIR, FIXTURE_DIR, FIXTURE_MARKER, HOME_DIR};
use spidercleaner_platform::{
    AdapterKind, AppIcon, AppSize, AppSpec, Behaviour, Fixture, FixtureAdapter, FixtureBuilder,
    HomeEntry, ICON_MAX_BYTES, IconFormat, PlatformAdapter, PlatformError,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const NOTES: &str = "com.example.notes";
const HELPER: &str = "com.example.notes.helper";

struct Fixed(u64);

impl Clock for Fixed {
    fn now_unix_ms(&self) -> u64 {
        self.0
    }
}

struct World {
    fixture: Fixture,
    adapter: FixtureAdapter,
    permit: MutationPermit,
    /// Last, so that it is dropped last: Windows cannot remove a folder while a handle
    /// into it is open.
    tmp: TempDir,
}

fn permit() -> MutationPermit {
    BuildSafety::current(DEV_IDENTIFIER).sandbox_permit()
}

/// `<temp>/root` becomes the sandbox. `<temp>/outside` lies next to it and must stay as it is.
fn world(builder: FixtureBuilder) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("root");
    fs::create_dir(&dir).unwrap();
    let outside = tmp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), b"do not touch").unwrap();
    let permit = permit();
    let fixture = builder.build(&dir, &permit).unwrap();
    let adapter = fixture.adapter().unwrap();
    World {
        tmp,
        fixture,
        adapter,
        permit,
    }
}

impl World {
    fn dir(&self) -> PathBuf {
        self.tmp.path().join("root")
    }

    fn exists(&self, path: &RelPath) -> bool {
        match self.fixture.root().stat(path) {
            Ok(_) => true,
            Err(FsError::NotFound) => false,
            Err(e) => panic!("{path}: {e}"),
        }
    }

    fn outside_is_untouched(&self) {
        let outside = self.tmp.path().join("outside");
        let names: Vec<_> = fs::read_dir(&outside)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["secret.txt"]);
        assert_eq!(
            fs::read(outside.join("secret.txt")).unwrap(),
            b"do not touch"
        );
    }

    /// The whole flow of one uninstall as the engine will run it: preflight, the native
    /// uninstaller, a new inventory, and the rule that decides.
    fn uninstall(&self, key: &AppKey) -> (NativeOutcome, Result<VerifiedRemoval, NotRemoved>) {
        let before = self.adapter.preflight(key).unwrap();
        assert!(before.blockers.is_empty());
        let outcome = self
            .adapter
            .native_uninstall(&self.permit, &before.app, &CancelToken::new())
            .unwrap();
        let after = self.adapter.inventory().unwrap();
        assert!(after.generation > before.inventory_generation);
        let verdict = verify_removal(key, &outcome, &after, 5_000);
        (outcome, verdict)
    }

    fn installed(&self, key: &AppKey) -> bool {
        self.adapter.inventory().unwrap().find(key).is_some()
    }
}

fn rel(text: &str) -> RelPath {
    RelPath::parse(text).unwrap()
}

fn id(text: &str) -> AppId {
    AppId::new(text).unwrap()
}

fn key(source: InstallSource, text: &str) -> AppKey {
    AppKey {
        source,
        scope: Scope::CurrentUser,
        id: id(text),
    }
}

fn mac_key(text: &str) -> AppKey {
    key(InstallSource::AppBundle, text)
}

fn mac_app(text: &str, name: &str) -> AppSpec {
    AppSpec::new(InstallSource::AppBundle, text, name).version("1.0")
}

/// One macOS application with every standard leftover and the given uninstaller.
fn one_app(behaviour: Behaviour) -> World {
    world(
        FixtureBuilder::new(Platform::Macos).app(
            mac_app(NOTES, "Notes")
                .behaviour(behaviour)
                .standard_leftovers(),
        ),
    )
}

fn bundle(name: &str) -> RelPath {
    rel(&format!("home/Applications/{name}.app"))
}

/// Everything below the sandbox folder, as sorted relative paths. Read with `std::fs` so that
/// the check does not depend on the code under test.
fn listing(w: &World) -> Vec<String> {
    fn walk(base: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            out.push(
                // With `/` between the names on every system.
                path.strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
            if entry.file_type().unwrap().is_dir() {
                walk(base, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(&w.dir(), &w.dir(), &mut out);
    out.sort();
    out
}

// ---- the builder ----

#[test]
fn the_builder_lays_the_system_out() {
    let w = one_app(Behaviour::Succeeds);
    let root = w.fixture.root();
    assert_eq!(w.fixture.home(), &rel(HOME_DIR));
    assert_eq!(w.fixture.data_dir(), &rel(DATA_DIR));
    assert_eq!(w.fixture.platform(), Platform::Macos);
    assert_eq!(
        root.stat(&rel(&format!("{FIXTURE_DIR}/{FIXTURE_MARKER}")))
            .unwrap()
            .kind,
        ObjectKind::File
    );
    // The data folder is there and empty.
    assert!(root.list_dir(&rel(DATA_DIR)).unwrap().is_empty());
    // Install files.
    for file in ["Contents/Info.plist", "Contents/MacOS/Notes"] {
        let path = rel(&format!("home/Applications/Notes.app/{file}"));
        assert_eq!(root.stat(&path).unwrap().kind, ObjectKind::File);
    }
    // One leftover per row of the macOS table, of the kind the row names.
    let places = exact_id::places(Platform::Macos);
    assert_eq!(places.len(), 8);
    for place in places {
        let path = w.fixture.leftover_path(place.id, &id(NOTES)).unwrap();
        assert_eq!(root.stat(&path).unwrap().kind, place.kind, "{path}");
        if place.kind == ObjectKind::Directory {
            assert!(!root.list_dir(&path).unwrap().is_empty(), "{path}");
        }
    }
    assert!(w.exists(&rel("home/Library/Preferences/com.example.notes.plist")));
    assert!(w.exists(&rel(
        "home/Library/Saved Application State/com.example.notes.savedState"
    )));
    w.outside_is_untouched();
}

#[test]
fn an_empty_system_still_has_the_folders_of_the_table() {
    let w = world(FixtureBuilder::new(Platform::Linux));
    assert!(w.adapter.inventory().unwrap().apps.is_empty());
    assert!(
        w.fixture
            .root()
            .list_dir(&rel("home/.var/app"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_builder_refuses_what_makes_no_sense() {
    let build = |builder: FixtureBuilder| {
        let tmp = tempfile::tempdir().unwrap();
        builder.build(tmp.path(), &permit()).map(|_| ())
    };
    let bad = |result: Result<(), PlatformError>| {
        assert!(
            matches!(result, Err(PlatformError::BadFixture(_))),
            "{result:?}"
        );
    };
    // The same application twice.
    bad(build(
        FixtureBuilder::new(Platform::Macos)
            .app(mac_app(NOTES, "Notes"))
            .app(mac_app(NOTES, "Other name")),
    ));
    // Two applications that would share one bundle.
    bad(build(
        FixtureBuilder::new(Platform::Macos)
            .app(mac_app(NOTES, "Notes"))
            .app(mac_app("com.example.other", "Notes")),
    ));
    // An install source of another system.
    bad(build(
        FixtureBuilder::new(Platform::Linux).app(mac_app(NOTES, "Notes")),
    ));
    // An identifier and names that cannot be used.
    bad(build(
        FixtureBuilder::new(Platform::Macos).app(mac_app("", "Notes")),
    ));
    bad(build(
        FixtureBuilder::new(Platform::Macos).app(mac_app(NOTES, " ")),
    ));
    bad(build(
        FixtureBuilder::new(Platform::Macos).app(mac_app(NOTES, "a/b")),
    ));
    bad(build(
        FixtureBuilder::new(Platform::Macos).app(mac_app(NOTES, "a\nb")),
    ));
    bad(build(
        FixtureBuilder::new(Platform::Macos).home_entry(HomeEntry::Dir("../outside".into())),
    ));
    bad(build(FixtureBuilder::new(Platform::Macos).home_entry(
        HomeEntry::File {
            path: "big".into(),
            size: u64::MAX,
        },
    )));
    // A folder that is not empty is never made a sandbox.
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("mine.txt"), b"keep").unwrap();
    let result = FixtureBuilder::new(Platform::Macos).build(tmp.path(), &permit());
    assert_eq!(
        result.map(|_| ()).unwrap_err(),
        PlatformError::Fs(FsError::AlreadyExists)
    );
    assert_eq!(fs::read(tmp.path().join("mine.txt")).unwrap(), b"keep");
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
}

// ---- opening ----

#[test]
fn the_adapter_refuses_a_folder_that_is_not_a_sandbox() {
    let tmp = tempfile::tempdir().unwrap();
    // A plain folder, even one that looks like a fixture.
    fs::create_dir_all(tmp.path().join("fixture/apps")).unwrap();
    fs::write(
        tmp.path().join("fixture").join(FIXTURE_MARKER),
        "spidercleaner-fixture v1\n",
    )
    .unwrap();
    assert_eq!(
        FixtureAdapter::open_dir(tmp.path(), Platform::Macos).unwrap_err(),
        PlatformError::NotASandbox
    );
}

#[test]
fn the_adapter_refuses_a_sandbox_without_a_fixture_and_another_system() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Arc::new(FsRoot::create_sandbox(tmp.path(), &permit()).unwrap());
    let result = FixtureAdapter::open(Arc::clone(&root), Platform::Macos);
    assert!(matches!(result, Err(PlatformError::BadFixture(_))));

    let w = one_app(Behaviour::Succeeds);
    for other in [Platform::Linux, Platform::Windows] {
        let result = FixtureAdapter::open_dir(&w.dir(), other);
        assert!(matches!(result, Err(PlatformError::BadFixture(_))));
    }
    // A marker with other words in it.
    let marker = w.dir().join(FIXTURE_DIR).join(FIXTURE_MARKER);
    fs::write(&marker, "something else\n").unwrap();
    let result = FixtureAdapter::open_dir(&w.dir(), Platform::Macos);
    assert!(matches!(result, Err(PlatformError::BadFixture(_))));
}

#[test]
fn the_adapter_says_what_it_is() {
    let w = one_app(Behaviour::Succeeds);
    let adapter: &dyn PlatformAdapter = &w.adapter;
    assert_eq!(adapter.kind(), AdapterKind::Fixture);
    assert_eq!(adapter.platform(), Platform::Macos);
    assert_eq!(adapter.home(), &rel("home"));
    assert_eq!(adapter.root().identity(), w.fixture.root().identity());
    assert_eq!(w.adapter.data_dir().unwrap(), rel("data"));
}

#[test]
fn a_record_that_cannot_be_read_stops_the_inventory() {
    let w = one_app(Behaviour::Succeeds);
    let apps = w.dir().join("fixture/apps");
    fs::write(apps.join("9999.json"), b"{ not json").unwrap();
    assert!(matches!(
        w.adapter.inventory(),
        Err(PlatformError::BadFixture(_))
    ));
    fs::remove_file(apps.join("9999.json")).unwrap();
    assert!(w.adapter.inventory().is_ok());
    // A second record for the same application.
    fs::copy(apps.join("0001.json"), apps.join("0002.json")).unwrap();
    assert!(matches!(
        w.adapter.inventory(),
        Err(PlatformError::BadFixture(_))
    ));
    fs::remove_file(apps.join("0002.json")).unwrap();
    // Something that is no record.
    fs::write(apps.join("notes.txt"), b"hello").unwrap();
    assert!(matches!(
        w.adapter.inventory(),
        Err(PlatformError::BadFixture(_))
    ));
}

// ---- inventory, inspect, preflight ----

#[test]
fn the_inventory_lists_every_application_sorted_and_counts_its_readings() {
    let w = world(
        FixtureBuilder::new(Platform::Macos)
            .app(
                mac_app("com.example.zebra", "Zebra")
                    .publisher("Example Ltd")
                    .blocked(BlockReason::Running),
            )
            .app(mac_app(NOTES, "Notes"))
            .app(
                AppSpec::new(InstallSource::Homebrew, "example-tool", "Example Tool")
                    .scope(Scope::Machine),
            ),
    );
    let adapter = w.fixture.adapter().unwrap().with_clock(Arc::new(Fixed(77)));
    let first = adapter.inventory().unwrap();
    assert_eq!(first.generation, 1);
    assert_eq!(first.taken_at_ms, 77);
    assert!(first.complete);
    let ids: Vec<&str> = first.apps.iter().map(|a| a.key.id.as_str()).collect();
    assert_eq!(ids, [NOTES, "com.example.zebra", "example-tool"]);
    let mut sorted = first.apps.clone();
    sorted.sort_by(|a, b| a.key.cmp(&b.key));
    assert_eq!(sorted, first.apps);

    let zebra = first.find(&mac_key("com.example.zebra")).unwrap();
    assert_eq!(zebra.name, "Zebra");
    assert_eq!(zebra.version.as_deref(), Some("1.0"));
    assert_eq!(zebra.publisher.as_deref(), Some("Example Ltd"));
    assert_eq!(zebra.blockers, [BlockReason::Running]);
    let tool = &first.apps[2];
    assert_eq!(tool.key.scope, Scope::Machine);
    assert_eq!(tool.version, None);

    let second = adapter.inventory().unwrap();
    assert_eq!(second.generation, 2);
    assert_eq!(second.apps, first.apps);
    // The default clock gives a time of today, not zero.
    assert!(w.adapter.inventory().unwrap().taken_at_ms > 1_700_000_000_000);
}

#[test]
fn an_inventory_can_be_incomplete_from_the_start() {
    let w = world(
        FixtureBuilder::new(Platform::Macos)
            .app(mac_app(NOTES, "Notes"))
            .inventory_incomplete(),
    );
    let inventory = w.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert_eq!(inventory.apps.len(), 1);
}

#[test]
fn inspect_tells_what_the_fixture_knows() {
    let w = world(
        FixtureBuilder::new(Platform::Macos).app(
            mac_app(NOTES, "Notes")
                .behaviour(Behaviour::Fails { exit_code: 3 })
                .slow(40)
                .not_cancellable(),
        ),
    );
    let app = w.adapter.inspect(&mac_key(NOTES)).unwrap();
    assert_eq!(app.record.name, "Notes");
    assert_eq!(app.behaviour, Behaviour::Fails { exit_code: 3 });
    assert_eq!(app.delay_ms, 40);
    assert!(!app.cancellable);
    assert!(!app.restart_pending);
    assert_eq!(app.install, [bundle("Notes")]);
    assert_eq!(
        w.adapter
            .inspect(&mac_key("com.example.other"))
            .unwrap_err(),
        PlatformError::NotFound
    );
    // The same identifier from another source or scope is another application.
    let other_source = key(InstallSource::Homebrew, NOTES);
    assert_eq!(
        w.adapter.inspect(&other_source).unwrap_err(),
        PlatformError::NotFound
    );
    let machine = AppKey {
        scope: Scope::Machine,
        ..mac_key(NOTES)
    };
    assert_eq!(
        w.adapter.inspect(&machine).unwrap_err(),
        PlatformError::NotFound
    );
}

#[test]
fn install_files_follow_the_source_and_the_scope() {
    let cases: [(Platform, InstallSource, Scope, &[&str]); 9] = [
        (
            Platform::Macos,
            InstallSource::AppBundle,
            Scope::Machine,
            &["Applications/Thing.app"],
        ),
        (
            Platform::Macos,
            InstallSource::PkgReceipt,
            Scope::Machine,
            &[
                "Applications/Thing.app",
                "var/db/receipts/org.example.thing.plist",
            ],
        ),
        (
            Platform::Macos,
            InstallSource::Homebrew,
            Scope::CurrentUser,
            &[
                "opt/homebrew/Caskroom/org.example.thing",
                "home/Applications/Thing.app",
            ],
        ),
        (
            Platform::Linux,
            InstallSource::Deb,
            Scope::Machine,
            &[
                "opt/org.example.thing",
                "usr/share/applications/org.example.thing.desktop",
                "var/lib/dpkg/info/org.example.thing.list",
            ],
        ),
        (
            Platform::Linux,
            InstallSource::Flatpak,
            Scope::CurrentUser,
            &["home/.local/share/flatpak/app/org.example.thing"],
        ),
        (
            Platform::Linux,
            InstallSource::Snap,
            Scope::Machine,
            &["snap/org.example.thing"],
        ),
        (
            Platform::Windows,
            InstallSource::Msi,
            Scope::Machine,
            &["Program Files/Thing"],
        ),
        (
            Platform::Windows,
            InstallSource::UninstallEntry,
            Scope::CurrentUser,
            &["home/AppData/Local/Programs/Thing"],
        ),
        (
            Platform::Windows,
            InstallSource::Msix,
            Scope::CurrentUser,
            &["Program Files/WindowsApps/org.example.thing"],
        ),
    ];
    for (platform, source, scope, expected) in cases {
        let w = world(
            FixtureBuilder::new(platform)
                .app(AppSpec::new(source, "org.example.thing", "Thing").scope(scope)),
        );
        let app_key = AppKey {
            source,
            scope,
            id: id("org.example.thing"),
        };
        let app = w.adapter.inspect(&app_key).unwrap();
        let expected: Vec<RelPath> = expected.iter().map(|p| rel(p)).collect();
        assert_eq!(app.install, expected, "{source:?}");
        for path in &expected {
            assert!(w.exists(path), "{path}");
        }
        // The uninstaller takes exactly these away.
        let (outcome, verdict) = w.uninstall(&app_key);
        assert_eq!(outcome, NativeOutcome::Succeeded);
        assert!(verdict.is_ok());
        for path in &expected {
            assert!(!w.exists(path), "{path}");
        }
    }
}

#[test]
fn preflight_reads_the_list_again_and_reports_blockers() {
    let w = world(
        FixtureBuilder::new(Platform::Macos)
            .app(mac_app(NOTES, "Notes"))
            .app(
                mac_app("com.example.guard", "Guard")
                    .blocked(BlockReason::SecurityProduct)
                    .blocked(BlockReason::NeedsAdmin)
                    .blocked(BlockReason::NeedsAdmin),
            ),
    );
    let first = w.adapter.preflight(&mac_key(NOTES)).unwrap();
    assert_eq!(first.app.key, mac_key(NOTES));
    assert!(first.blockers.is_empty());
    let second = w.adapter.preflight(&mac_key("com.example.guard")).unwrap();
    assert!(second.inventory_generation > first.inventory_generation);
    assert_eq!(
        second.blockers,
        [BlockReason::SecurityProduct, BlockReason::NeedsAdmin]
    );
    assert_eq!(second.app.blockers, second.blockers);
    assert_eq!(
        w.adapter
            .preflight(&mac_key("com.example.gone"))
            .unwrap_err(),
        PlatformError::NotFound
    );
}

// ---- every scripted uninstaller, and the verification that follows ----

#[test]
fn a_successful_uninstall_removes_the_application_and_is_verified() {
    let w = world(
        FixtureBuilder::new(Platform::Macos)
            .app(mac_app(NOTES, "Notes").standard_leftovers())
            .app(mac_app("com.example.other", "Other").standard_leftovers())
            .shared_folder(
                "Library/Application Support/Example Shared",
                &[("a.txt", 10)],
            ),
    );
    let before = listing(&w);
    let (outcome, verdict) = w.uninstall(&mac_key(NOTES));
    assert_eq!(outcome, NativeOutcome::Succeeded);
    let removal = verdict.unwrap();
    assert_eq!(removal.key(), &mac_key(NOTES));
    assert_eq!(removal.installed_ids(), [id("com.example.other")]);
    assert!(!w.installed(&mac_key(NOTES)));
    assert!(w.installed(&mac_key("com.example.other")));

    // Gone: the bundle and the record. Nothing else changed, and nothing was added.
    let after = listing(&w);
    let gone: Vec<&String> = before.iter().filter(|p| !after.contains(p)).collect();
    assert!(!gone.is_empty());
    for path in &gone {
        assert!(
            path.starts_with("home/Applications/Notes.app") || *path == "fixture/apps/0001.json",
            "{path}"
        );
    }
    assert!(after.iter().all(|p| before.contains(p)));
    assert!(!w.exists(&bundle("Notes")));
    assert!(w.exists(&bundle("Other")));
    // The uninstaller never cleans up: every leftover is still there.
    for place in exact_id::places(Platform::Macos) {
        assert!(w.exists(&w.fixture.leftover_path(place.id, &id(NOTES)).unwrap()));
    }
    w.outside_is_untouched();

    // It cannot be uninstalled twice.
    assert_eq!(
        w.adapter.preflight(&mac_key(NOTES)).unwrap_err(),
        PlatformError::NotFound
    );
}

#[test]
fn a_failed_uninstall_changes_nothing() {
    let w = one_app(Behaviour::Fails { exit_code: 1603 });
    let before = listing(&w);
    let (outcome, verdict) = w.uninstall(&mac_key(NOTES));
    let NativeOutcome::Failed { exit_code, message } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(exit_code, Some(1603));
    assert!(message.contains("1603"));
    assert_eq!(verdict.unwrap_err(), NotRemoved::NativeFailed);
    assert_eq!(listing(&w), before);
    assert!(w.installed(&mac_key(NOTES)));
}

#[test]
fn an_uninstall_the_user_cancelled_changes_nothing() {
    let w = one_app(Behaviour::Cancelled);
    let before = listing(&w);
    let (outcome, verdict) = w.uninstall(&mac_key(NOTES));
    assert_eq!(outcome, NativeOutcome::Cancelled);
    assert_eq!(verdict.unwrap_err(), NotRemoved::Cancelled);
    assert_eq!(listing(&w), before);
}

#[test]
fn an_uninstaller_that_only_says_done_is_caught_by_the_new_inventory() {
    let w = one_app(Behaviour::SaysDoneButStays);
    let before = listing(&w);
    let (outcome, verdict) = w.uninstall(&mac_key(NOTES));
    assert_eq!(outcome, NativeOutcome::Succeeded);
    assert_eq!(verdict.unwrap_err(), NotRemoved::StillInstalled);
    assert_eq!(listing(&w), before);
    assert!(w.installed(&mac_key(NOTES)));
}

#[test]
fn an_uninstall_that_needs_a_restart_is_finished_by_the_restart() {
    let w = one_app(Behaviour::NeedsRestart);
    let (outcome, verdict) = w.uninstall(&mac_key(NOTES));
    assert_eq!(outcome, NativeOutcome::NeedsRestart);
    assert_eq!(verdict.unwrap_err(), NotRemoved::NeedsRestart);
    assert!(w.installed(&mac_key(NOTES)));
    assert!(w.exists(&bundle("Notes")));
    assert!(w.adapter.inspect(&mac_key(NOTES)).unwrap().restart_pending);

    // Asking again before the restart gives the same answer and changes nothing.
    let (again, _) = w.uninstall(&mac_key(NOTES));
    assert_eq!(again, NativeOutcome::NeedsRestart);
    assert!(w.installed(&mac_key(NOTES)));

    // The wait survives a new adapter on the same folder.
    let reopened = FixtureAdapter::open_dir(&w.dir(), Platform::Macos).unwrap();
    assert!(reopened.inspect(&mac_key(NOTES)).unwrap().restart_pending);

    assert_eq!(reopened.restart(&w.permit).unwrap(), 1);
    assert!(!w.installed(&mac_key(NOTES)));
    assert!(!w.exists(&bundle("Notes")));
    assert!(!w.exists(&rel("fixture/pending/0001")));
    assert_eq!(w.adapter.restart(&w.permit).unwrap(), 0);
    // Only now a new inventory can prove the removal.
    let after = w.adapter.inventory().unwrap();
    assert!(verify_removal(&mac_key(NOTES), &NativeOutcome::Succeeded, &after, 1).is_ok());
}

#[test]
fn a_removal_is_not_verified_when_the_new_inventory_has_gaps() {
    let w = world(
        FixtureBuilder::new(Platform::Macos)
            .app(mac_app(NOTES, "Notes").behaviour(Behaviour::InventoryIncomplete))
            .app(mac_app("com.example.other", "Other").behaviour(Behaviour::InventoryIncomplete)),
    );
    assert!(w.adapter.inventory().unwrap().complete);
    let (outcome, verdict) = w.uninstall(&mac_key(NOTES));
    assert_eq!(outcome, NativeOutcome::Succeeded);
    assert_eq!(verdict.unwrap_err(), NotRemoved::InventoryIncomplete);
    assert!(!w.installed(&mac_key(NOTES)));
    assert!(!w.exists(&bundle("Notes")));
    assert!(!w.adapter.inventory().unwrap().complete);
    // It stays incomplete, also for a new adapter and after a second such uninstall.
    let (_, verdict) = w.uninstall(&mac_key("com.example.other"));
    assert_eq!(verdict.unwrap_err(), NotRemoved::InventoryIncomplete);
    let reopened = FixtureAdapter::open_dir(&w.dir(), Platform::Macos).unwrap();
    assert!(!reopened.inventory().unwrap().complete);
}

#[test]
fn every_behaviour_has_its_verdict() {
    // One table for all of them, so a new behaviour cannot be forgotten: the match below does
    // not compile without it.
    let all = [
        Behaviour::Succeeds,
        Behaviour::Fails { exit_code: 2 },
        Behaviour::Cancelled,
        Behaviour::SaysDoneButStays,
        Behaviour::NeedsRestart,
        Behaviour::InventoryIncomplete,
    ];
    for behaviour in all {
        let expected = match behaviour {
            Behaviour::Succeeds => None,
            Behaviour::Fails { .. } => Some(NotRemoved::NativeFailed),
            Behaviour::Cancelled => Some(NotRemoved::Cancelled),
            Behaviour::SaysDoneButStays => Some(NotRemoved::StillInstalled),
            Behaviour::NeedsRestart => Some(NotRemoved::NeedsRestart),
            Behaviour::InventoryIncomplete => Some(NotRemoved::InventoryIncomplete),
        };
        let w = one_app(behaviour);
        let (_, verdict) = w.uninstall(&mac_key(NOTES));
        assert_eq!(verdict.err(), expected, "{behaviour:?}");
        w.outside_is_untouched();
    }
}

// ---- cancelling ----

#[test]
fn a_cancel_before_the_start_is_always_honoured() {
    for cancellable in [true, false] {
        let mut app = mac_app(NOTES, "Notes").slow(10_000);
        if !cancellable {
            app = app.not_cancellable();
        }
        let w = world(FixtureBuilder::new(Platform::Macos).app(app));
        let before = listing(&w);
        let record = w.adapter.preflight(&mac_key(NOTES)).unwrap().app;
        let cancel = CancelToken::new();
        cancel.cancel();
        let started = Instant::now();
        let outcome = w
            .adapter
            .native_uninstall(&w.permit, &record, &cancel)
            .unwrap();
        assert_eq!(outcome, NativeOutcome::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(listing(&w), before);
    }
}

#[test]
fn a_slow_uninstaller_stops_when_asked() {
    let w = world(FixtureBuilder::new(Platform::Macos).app(mac_app(NOTES, "Notes").slow(20_000)));
    let before = listing(&w);
    let record = w.adapter.preflight(&mac_key(NOTES)).unwrap().app;
    let cancel = CancelToken::new();
    let started = Instant::now();
    let outcome = std::thread::scope(|scope| {
        let job = scope.spawn(|| w.adapter.native_uninstall(&w.permit, &record, &cancel));
        std::thread::sleep(Duration::from_millis(60));
        cancel.cancel();
        job.join().unwrap().unwrap()
    });
    assert_eq!(outcome, NativeOutcome::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(listing(&w), before);
    let after = w.adapter.inventory().unwrap();
    assert_eq!(
        verify_removal(&mac_key(NOTES), &outcome, &after, 1).unwrap_err(),
        NotRemoved::Cancelled
    );
}

#[test]
fn an_uninstaller_that_cannot_be_stopped_runs_to_its_end() {
    let w = world(
        FixtureBuilder::new(Platform::Macos)
            .app(mac_app(NOTES, "Notes").slow(1500).not_cancellable()),
    );
    let record = w.adapter.preflight(&mac_key(NOTES)).unwrap().app;
    let cancel = CancelToken::new();
    let started = Instant::now();
    let outcome = std::thread::scope(|scope| {
        let job = scope.spawn(|| w.adapter.native_uninstall(&w.permit, &record, &cancel));
        // Long enough for the other thread to have started the uninstaller, also on a busy machine: a
        // cancel that comes before the start stops it, and that is another test. (With 40 ms this test
        // failed once on the Windows test machine, in a release build under load.)
        std::thread::sleep(Duration::from_millis(400));
        cancel.cancel();
        job.join().unwrap().unwrap()
    });
    assert_eq!(outcome, NativeOutcome::Succeeded);
    assert!(started.elapsed() >= Duration::from_millis(1500));
    assert!(!w.installed(&mac_key(NOTES)));
    assert!(!w.exists(&bundle("Notes")));
}

// ---- refusals of the uninstaller ----

#[test]
fn a_blocked_application_is_never_uninstalled() {
    for reason in [
        BlockReason::SelfOrRuntime,
        BlockReason::SystemComponent,
        BlockReason::SecurityProduct,
        BlockReason::NeedsAdmin,
        BlockReason::UnsupportedSource,
        BlockReason::Running,
    ] {
        let w = world(
            FixtureBuilder::new(Platform::Macos).app(mac_app(NOTES, "Notes").blocked(reason)),
        );
        let before = listing(&w);
        let mut record = w.adapter.preflight(&mac_key(NOTES)).unwrap().app;
        // The caller cannot talk the blocker away: the adapter reads its own record.
        record.blockers.clear();
        let result = w
            .adapter
            .native_uninstall(&w.permit, &record, &CancelToken::new());
        assert_eq!(result.unwrap_err(), PlatformError::Blocked(reason));
        assert_eq!(listing(&w), before);
    }
}

#[test]
fn an_application_that_is_not_installed_cannot_be_uninstalled() {
    let w = one_app(Behaviour::Succeeds);
    let before = listing(&w);
    let mut record = w.adapter.preflight(&mac_key(NOTES)).unwrap().app;
    record.key.id = id("com.example.gone");
    let result = w
        .adapter
        .native_uninstall(&w.permit, &record, &CancelToken::new());
    assert_eq!(result.unwrap_err(), PlatformError::NotFound);
    assert_eq!(listing(&w), before);
}

#[test]
fn an_application_without_files_is_only_a_record() {
    let w = world(
        FixtureBuilder::new(Platform::Macos).app(mac_app(NOTES, "Notes").without_install_files()),
    );
    assert!(
        w.adapter
            .inspect(&mac_key(NOTES))
            .unwrap()
            .install
            .is_empty()
    );
    assert!(!w.exists(&bundle("Notes")));
    let (outcome, verdict) = w.uninstall(&mac_key(NOTES));
    assert_eq!(outcome, NativeOutcome::Succeeded);
    assert!(verdict.is_ok());
}

#[test]
fn files_that_are_gone_already_do_not_stop_the_uninstall() {
    let w = one_app(Behaviour::Succeeds);
    fs::remove_dir_all(w.dir().join("home/Applications/Notes.app")).unwrap();
    let (outcome, verdict) = w.uninstall(&mac_key(NOTES));
    assert_eq!(outcome, NativeOutcome::Succeeded);
    assert!(verdict.is_ok());
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_the_bundle_is_removed_as_a_link() {
    let w = one_app(Behaviour::Succeeds);
    let app = w.dir().join("home/Applications/Notes.app");
    fs::remove_dir_all(&app).unwrap();
    std::os::unix::fs::symlink(w.tmp.path().join("outside"), &app).unwrap();
    let (outcome, _) = w.uninstall(&mac_key(NOTES));
    assert_eq!(outcome, NativeOutcome::Succeeded);
    assert!(fs::symlink_metadata(&app).is_err());
    w.outside_is_untouched();
}

#[cfg(unix)]
#[test]
fn a_link_on_the_way_to_the_bundle_stops_the_uninstall() {
    let w = one_app(Behaviour::Succeeds);
    let apps = w.dir().join("home/Applications");
    let moved = w.tmp.path().join("outside/Applications");
    fs::rename(&apps, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &apps).unwrap();
    let record = w.adapter.preflight(&mac_key(NOTES)).unwrap().app;
    let result = w
        .adapter
        .native_uninstall(&w.permit, &record, &CancelToken::new());
    assert_eq!(
        result.unwrap_err(),
        PlatformError::Fs(FsError::SymlinkInPath)
    );
    // What the link points to was not touched, and the application still counts as installed.
    assert!(moved.join("Notes.app/Contents/Info.plist").is_file());
    assert!(w.installed(&mac_key(NOTES)));
}

/// A debug build cannot get a permit for real roots, so this runs only with `--release`.
#[cfg(not(debug_assertions))]
#[test]
fn a_permit_for_real_roots_is_refused() {
    use spidercleaner_core::RELEASE_IDENTIFIER;
    let w = one_app(Behaviour::Succeeds);
    let before = listing(&w);
    let real = BuildSafety::current(RELEASE_IDENTIFIER)
        .real_roots_permit()
        .unwrap();
    let record = w.adapter.preflight(&mac_key(NOTES)).unwrap().app;
    assert_eq!(
        w.adapter
            .native_uninstall(&real, &record, &CancelToken::new())
            .unwrap_err(),
        PlatformError::Fs(FsError::PermitMismatch)
    );
    assert_eq!(
        w.adapter.restart(&real).unwrap_err(),
        PlatformError::Fs(FsError::PermitMismatch)
    );
    let tmp = tempfile::tempdir().unwrap();
    let result = FixtureBuilder::new(Platform::Macos)
        .app(mac_app(NOTES, "Notes"))
        .build(tmp.path(), &real);
    assert_eq!(
        result.map(|_| ()).unwrap_err(),
        PlatformError::Fs(FsError::PermitMismatch)
    );
    assert_eq!(listing(&w), before);
}

// ---- what the engine will collect as evidence ----

/// Walks the places of the table for a removed application, the way the engine's scan will,
/// and classifies what it finds. Returns place, entry name, how the name fits, and the class.
fn collect(
    w: &World,
    removal: &VerifiedRemoval,
) -> Vec<(PlaceId, String, NameMatch, Classification)> {
    let adapter: &dyn PlatformAdapter = &w.adapter;
    let mut out = Vec::new();
    for place in exact_id::places(adapter.platform()) {
        let mut base = adapter.home().clone();
        for name in place.base {
            base = base.join(name).unwrap();
        }
        for (name, stat) in adapter.root().list_dir(&base).unwrap() {
            let fit = match_name(place, &removal.key().id, &name);
            if fit == NameMatch::None {
                continue;
            }
            let inspected = stat.kind == place.kind;
            let evidence = evidence_for(place, removal, fit, inspected, &[]);
            out.push((place.id, name, fit, spidercleaner_core::classify(&evidence)));
        }
    }
    out
}

#[test]
fn exact_names_are_verified_and_similar_names_are_not() {
    let w = world(
        FixtureBuilder::new(Platform::Macos)
            .app(
                mac_app(NOTES, "Notes")
                    .leftover(PlaceId::MacCaches)
                    .leftover(PlaceId::MacLogs)
                    .leftover(PlaceId::MacPreferences)
                    .leftover(PlaceId::MacContainers)
                    .leftover_named(PlaceId::MacHttpStorages, "com.example.Notes")
                    .leftover_named(PlaceId::MacWebKit, "com.example.notes-old")
                    .leftover_named(PlaceId::MacApplicationSupport, "com.example.notesync")
                    .leftover_named(PlaceId::MacApplicationSupport, "Notes"),
            )
            .app(mac_app("com.example.unrelated", "Unrelated").standard_leftovers())
            .shared_folder(
                "Library/Application Support/Example Shared",
                &[("a.txt", 10)],
            ),
    );
    let (_, verdict) = w.uninstall(&mac_key(NOTES));
    let found = collect(&w, &verdict.unwrap());
    let expected = [
        (
            PlaceId::MacCaches,
            NOTES,
            NameMatch::Exact,
            Classification::VerifiedTransient,
        ),
        (
            PlaceId::MacHttpStorages,
            "com.example.Notes",
            NameMatch::CaseOnly,
            Classification::Uncertain,
        ),
        (
            PlaceId::MacWebKit,
            "com.example.notes-old",
            NameMatch::Extended,
            Classification::Uncertain,
        ),
        (
            PlaceId::MacLogs,
            NOTES,
            NameMatch::Exact,
            Classification::VerifiedTransient,
        ),
        (
            PlaceId::MacPreferences,
            "com.example.notes.plist",
            NameMatch::Exact,
            Classification::VerifiedAppData,
        ),
        (
            PlaceId::MacContainers,
            NOTES,
            NameMatch::Exact,
            Classification::VerifiedAppData,
        ),
    ];
    let expected: Vec<_> = expected
        .into_iter()
        .map(|(place, name, fit, class)| (place, name.to_owned(), fit, class))
        .collect();
    // Not in the list at all: "com.example.notesync" (another word), "Notes" (no identifier),
    // the shared folder and everything of the other application.
    assert_eq!(found, expected);
    for (_, _, fit, class) in &found {
        assert_eq!(class.selectable(), *fit == NameMatch::Exact);
    }
}

#[test]
fn an_installed_application_with_a_longer_identifier_protects_the_folders() {
    let w = world(
        FixtureBuilder::new(Platform::Macos)
            .app(mac_app(NOTES, "Notes").standard_leftovers())
            .app(mac_app(HELPER, "Notes Helper").leftover(PlaceId::MacCaches)),
    );
    let (_, verdict) = w.uninstall(&mac_key(NOTES));
    let removal = verdict.unwrap();
    assert_eq!(removal.installed_ids(), [id(HELPER)]);
    let found = collect(&w, &removal);
    // Eight exact entries and the helper's own cache folder, whose name is the identifier
    // with more text.
    assert_eq!(found.len(), 9);
    for (_, name, _, class) in &found {
        assert_eq!(*class, Classification::Protected, "{name}");
    }

    // Once the helper is gone too, a new verification of the first one finds nothing in the way.
    let (_, helper) = w.uninstall(&mac_key(HELPER));
    assert!(helper.is_ok());
    let after = w.adapter.inventory().unwrap();
    let removal = verify_removal(&mac_key(NOTES), &NativeOutcome::Succeeded, &after, 9).unwrap();
    let found = collect(&w, &removal);
    assert_eq!(found.len(), 9);
    let exact = found.iter().filter(|f| f.2 == NameMatch::Exact);
    assert!(exact.clone().count() == 8 && exact.into_iter().all(|f| f.3.selectable()));
    let helper_cache = found.iter().find(|f| f.1 == HELPER).unwrap();
    assert_eq!(helper_cache.3, Classification::Uncertain);
}

#[test]
fn a_place_made_for_another_source_proves_nothing() {
    // A Homebrew application with a folder in a place that is only proof for app bundles.
    let brew = key(InstallSource::Homebrew, "com.example.brewed");
    let w = world(
        FixtureBuilder::new(Platform::Macos).app(
            AppSpec::new(InstallSource::Homebrew, "com.example.brewed", "Brewed")
                .standard_leftovers()
                .leftover(PlaceId::MacCaches),
        ),
    );
    let (_, verdict) = w.uninstall(&brew);
    let found = collect(&w, &verdict.unwrap());
    // `standard_leftovers` added nothing: no row of the table is made for Homebrew.
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].2, NameMatch::Exact);
    assert_eq!(found[0].3, Classification::Unknown);
}

#[test]
fn a_flatpak_application_leaves_its_data_folder() {
    let app = key(InstallSource::Flatpak, "org.example.Reader");
    let deb = AppKey {
        scope: Scope::Machine,
        ..key(InstallSource::Deb, "example-reader")
    };
    let w = world(
        FixtureBuilder::new(Platform::Linux)
            .app(
                AppSpec::new(InstallSource::Flatpak, "org.example.Reader", "Reader")
                    .standard_leftovers(),
            )
            .app(
                AppSpec::new(InstallSource::Deb, "example-reader", "Reader (deb)")
                    .scope(Scope::Machine)
                    .standard_leftovers(),
            )
            .shared_folder(".config/example", &[("shared.conf", 5)]),
    );
    assert!(w.exists(&rel("home/.var/app/org.example.Reader/settings.json")));
    assert!(w.exists(&rel("opt/example-reader/bin/example-reader")));
    let (_, verdict) = w.uninstall(&app);
    let found = collect(&w, &verdict.unwrap());
    assert_eq!(
        found,
        [(
            PlaceId::FlatpakAppData,
            "org.example.Reader".to_owned(),
            NameMatch::Exact,
            Classification::VerifiedAppData
        )]
    );
    // The Debian package has no place in the table, so nothing is collected for it.
    let (_, verdict) = w.uninstall(&deb);
    assert!(collect(&w, &verdict.unwrap()).is_empty());
    assert!(w.exists(&rel("home/.config/example/shared.conf")));
}

#[test]
fn a_link_named_like_a_leftover_is_reported_as_a_link() {
    // The builder makes no links. A test that needs one adds it to the sandbox itself.
    let w = world(FixtureBuilder::new(Platform::Macos).app(mac_app(NOTES, "Notes")));
    #[cfg(unix)]
    {
        let link = w.dir().join("home/Library/Caches").join(NOTES);
        std::os::unix::fs::symlink(w.tmp.path().join("outside"), link).unwrap();
        let path = w
            .fixture
            .leftover_path(PlaceId::MacCaches, &id(NOTES))
            .unwrap();
        assert_eq!(
            w.fixture.root().stat(&path).unwrap().kind,
            ObjectKind::Symlink
        );
        let (_, verdict) = w.uninstall(&mac_key(NOTES));
        let found = collect(&w, &verdict.unwrap());
        // Not of the kind the row names, so it was not inspected: unknown, never selectable.
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].3, Classification::Unknown);
    }
    w.outside_is_untouched();
}

// ---- the sample system ----

#[test]
fn the_sample_system_shows_every_state_on_every_platform() {
    for platform in Platform::ALL {
        let w = world(FixtureBuilder::sample(platform));
        let inventory = w.adapter.inventory().unwrap();
        assert!(inventory.complete);
        assert!((12..=16).contains(&inventory.apps.len()), "{platform:?}");

        let names: BTreeSet<&str> = inventory.apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names.len(), inventory.apps.len());
        for app in &inventory.apps {
            assert_eq!(app.key.source.platform(), platform, "{}", app.name);
            assert!(app.version.is_some() && app.publisher.is_some());
            // Made-up names only. An identifier in reverse-domain form lies under the reserved
            // example domain, so it can never be the identifier of a real product. The one
            // exception is SpiderCleaner itself.
            let id = app.key.id.as_str().to_ascii_lowercase();
            let reverse_domain = ["com.", "io.", "org.", "net.", "app.", "studio."]
                .iter()
                .any(|label| id.starts_with(label));
            if reverse_domain && app.name != "SpiderCleaner" {
                assert!(id.starts_with("com.example."), "{id}");
            }
        }

        // SpiderCleaner itself is listed and protected.
        let own: Vec<_> = inventory
            .apps
            .iter()
            .filter(|a| a.blockers.contains(&BlockReason::SelfOrRuntime))
            .collect();
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].name, "SpiderCleaner");

        let blockers: BTreeSet<String> = inventory
            .apps
            .iter()
            .flat_map(|a| a.blockers.iter().map(|b| format!("{b:?}")))
            .collect();
        for wanted in ["SelfOrRuntime", "SecurityProduct", "NeedsAdmin", "Running"] {
            assert!(blockers.contains(wanted), "{platform:?} {wanted}");
        }

        let details: Vec<_> = inventory
            .apps
            .iter()
            .map(|a| w.adapter.inspect(&a.key).unwrap())
            .collect();
        let has = |wanted: fn(&Behaviour) -> bool| details.iter().any(|d| wanted(&d.behaviour));
        assert!(has(|b| matches!(b, Behaviour::Succeeds)));
        assert!(has(|b| matches!(b, Behaviour::Fails { .. })));
        assert!(has(|b| matches!(b, Behaviour::Cancelled)));
        assert!(has(|b| matches!(b, Behaviour::SaysDoneButStays)));
        assert!(has(|b| matches!(b, Behaviour::NeedsRestart)));
        assert!(details.iter().any(|d| d.delay_ms > 0 && d.cancellable));
        assert!(details.iter().any(|d| d.delay_ms > 0 && !d.cancellable));
        for detail in &details {
            assert!(!detail.install.is_empty());
            for path in &detail.install {
                assert!(w.exists(path), "{path}");
            }
        }

        // One identifier is the beginning of another one.
        let ids: Vec<String> = inventory
            .apps
            .iter()
            .map(|a| a.key.id.as_str().to_lowercase())
            .collect();
        let prefix_pairs = ids
            .iter()
            .flat_map(|a| ids.iter().map(move |b| (a, b)))
            .filter(|(a, b)| a != b && b.starts_with(a.as_str()))
            .count();
        assert!(prefix_pairs >= 1, "{platform:?}");

        // A folder that more than one application uses is in the home folder.
        let shared = match platform {
            Platform::Macos => "home/Library/Application Support/Lumavane Labs/Shared/fonts.cache",
            Platform::Linux => "home/.config/lumavane/shared.conf",
            Platform::Windows => "home/AppData/Roaming/Lumavane Labs/licence.json",
        };
        assert!(w.exists(&rel(shared)));
        w.outside_is_untouched();
    }
}

#[test]
fn the_sample_system_plays_the_whole_story_on_macos() {
    let w = world(FixtureBuilder::sample(Platform::Macos));
    // The calendar goes cleanly, and all eight of its leftovers can be chosen.
    let calendar = mac_key("com.example.brightmere.calendar");
    let (_, verdict) = w.uninstall(&calendar);
    let found = collect(&w, &verdict.unwrap());
    assert_eq!(found.len(), 8);
    assert!(found.iter().all(|f| f.3.selectable()));

    // The notes application goes, but its helper is still installed.
    let (_, verdict) = w.uninstall(&mac_key("com.example.lumavane.notes"));
    let found = collect(&w, &verdict.unwrap());
    assert!(found.len() >= 8);
    assert!(found.iter().all(|f| f.3 == Classification::Protected));

    // The task list left two exact entries and two with names that are only similar.
    let (_, verdict) = w.uninstall(&mac_key("com.example.brightmere.tasks"));
    let found = collect(&w, &verdict.unwrap());
    let classes: Vec<_> = found.iter().map(|f| (f.2, f.3)).collect();
    assert_eq!(
        classes,
        [
            (NameMatch::Exact, Classification::VerifiedTransient),
            (NameMatch::CaseOnly, Classification::Uncertain),
            (NameMatch::Exact, Classification::VerifiedAppData),
            (NameMatch::Extended, Classification::Uncertain),
        ]
    );

    // The protected ones stay.
    let shield = AppKey {
        source: InstallSource::PkgReceipt,
        scope: Scope::Machine,
        id: id("com.example.ironbriar.shield"),
    };
    let record = w.adapter.preflight(&shield).unwrap().app;
    assert_eq!(
        w.adapter
            .native_uninstall(&w.permit, &record, &CancelToken::new())
            .unwrap_err(),
        PlatformError::Blocked(BlockReason::SecurityProduct)
    );
}

#[test]
fn every_sample_but_one_has_an_icon() {
    for (platform, without) in [
        (Platform::Macos, "com.example.maplewick.printdriver"),
        (Platform::Linux, "maplewick-printdriver"),
        (Platform::Windows, "{91D3E6B7-0A5C-4C28-8F4E-D7B2A6193E05}"),
    ] {
        let w = world(FixtureBuilder::sample(platform));
        let apps = w.adapter.inventory().unwrap().apps;
        let mut none = Vec::new();
        let mut seen = BTreeSet::new();
        for app in &apps {
            let Some(icon) = w.adapter.icon(&app.key).unwrap() else {
                none.push(app.key.id.as_str().to_owned());
                continue;
            };
            assert_eq!(icon.format(), IconFormat::Svg);
            assert!(icon.bytes().len() <= ICON_MAX_BYTES);
            assert_eq!(
                AppIcon::from_bytes(icon.bytes().to_vec()),
                Some(icon.clone())
            );
            // The same on a second call.
            assert_eq!(w.adapter.icon(&app.key).unwrap(), Some(icon.clone()));
            seen.insert(icon.bytes().to_vec());
        }
        assert_eq!(none, [without], "{platform:?}");
        // The samples do not all look the same.
        assert!(seen.len() >= 6, "{platform:?}: {}", seen.len());
    }
}

#[test]
fn an_icon_read_changes_nothing_and_an_unknown_application_has_none() {
    let w = world(FixtureBuilder::sample(Platform::Linux));
    let before = listing(&w);
    let key = AppKey {
        source: InstallSource::Flatpak,
        scope: Scope::CurrentUser,
        id: AppId::new("com.example.lumavane.Notes").unwrap(),
    };
    assert!(w.adapter.icon(&key).unwrap().is_some());
    // Another source, another scope or another identifier is another application.
    let mut other = key.clone();
    other.source = InstallSource::Deb;
    assert_eq!(w.adapter.icon(&other).unwrap(), None);
    let mut other = key.clone();
    other.scope = Scope::Machine;
    assert_eq!(w.adapter.icon(&other).unwrap(), None);
    let mut other = key.clone();
    other.id = AppId::new("com.example.nobody").unwrap();
    assert_eq!(w.adapter.icon(&other).unwrap(), None);
    assert_eq!(listing(&w), before);

    // Gone between the list and the question: no icon, and no error.
    let record = w.adapter.inventory().unwrap().find(&key).unwrap().clone();
    let outcome = w
        .adapter
        .native_uninstall(&w.permit, &record, &CancelToken::new())
        .unwrap();
    assert_eq!(outcome, NativeOutcome::Succeeded);
    assert_eq!(w.adapter.icon(&key).unwrap(), None);
}

#[test]
fn every_sample_but_one_has_a_made_up_size_and_one_is_incomplete() {
    for (platform, without, incomplete) in [
        (
            Platform::Macos,
            "com.example.maplewick.printdriver",
            "fennick-terminal",
        ),
        (Platform::Linux, "maplewick-printdriver", "fennick-terminal"),
        (
            Platform::Windows,
            "{91D3E6B7-0A5C-4C28-8F4E-D7B2A6193E05}",
            "FennickTerminal",
        ),
    ] {
        let w = world(FixtureBuilder::sample(platform));
        let before = listing(&w);
        let apps = w.adapter.inventory().unwrap().apps;
        let mut none = Vec::new();
        let mut cut = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for app in &apps {
            let id = app.key.id.as_str().to_owned();
            let Some(size) = w.adapter.size(&app.key).unwrap() else {
                none.push(id);
                continue;
            };
            // As a real system looks: between 20 MB and 3 GB, no round number, no two alike.
            assert!(
                (20_000_000..=3_000_000_000).contains(&size.bytes),
                "{platform:?} {id}: {}",
                size.bytes
            );
            assert_ne!(size.bytes % 1000, 0, "{platform:?} {id}");
            assert_ne!(size.bytes % 1024, 0, "{platform:?} {id}");
            assert!(seen.insert(size.bytes), "{platform:?} {id}");
            // The same on a second call.
            assert_eq!(w.adapter.size(&app.key).unwrap(), Some(size));
            if !size.complete {
                cut.push(id);
            }
        }
        // The one without a size is the one without an icon.
        assert_eq!(none, [without], "{platform:?}");
        assert_eq!(
            w.adapter
                .icon(
                    &apps
                        .iter()
                        .find(|a| a.key.id.as_str() == without)
                        .unwrap()
                        .key
                )
                .unwrap(),
            None
        );
        assert_eq!(cut, [incomplete], "{platform:?}");
        // SpiderCleaner itself has a size.
        let own = apps.iter().find(|app| app.name == "SpiderCleaner").unwrap();
        assert!(
            w.adapter
                .size(&own.key)
                .unwrap()
                .is_some_and(|s| s.complete)
        );
        // A read only.
        assert_eq!(listing(&w), before, "{platform:?}");
    }
}

#[test]
fn a_size_is_a_number_of_the_sample_table_and_not_a_measurement() {
    // The same application says the same on every system, whatever lies in its folder.
    let w = world(FixtureBuilder::sample(Platform::Macos));
    let key = mac_key("com.example.lumavane.notes");
    let size = w.adapter.size(&key).unwrap().unwrap();
    assert_eq!(
        size,
        AppSize {
            bytes: 148_312_774,
            complete: true
        }
    );
    let install = w.adapter.inspect(&key).unwrap().install;
    let bundle = w.fixture.root().display_path(&install[0]);
    fs::write(bundle.join("big.dat"), vec![0u8; 300_000]).unwrap();
    assert_eq!(w.adapter.size(&key).unwrap(), Some(size));
    // An application that is not of the sample system has no size.
    let w = one_app(Behaviour::Succeeds);
    assert_eq!(w.adapter.size(&mac_key(NOTES)).unwrap(), None);
    assert!(w.installed(&mac_key(NOTES)));
}

#[test]
fn an_application_that_is_not_installed_has_no_size() {
    let w = world(FixtureBuilder::sample(Platform::Linux));
    let before = listing(&w);
    let key = AppKey {
        source: InstallSource::Flatpak,
        scope: Scope::CurrentUser,
        id: AppId::new("com.example.lumavane.Notes").unwrap(),
    };
    assert!(w.adapter.size(&key).unwrap().is_some());
    // Another source, another scope or another identifier is another application.
    let mut other = key.clone();
    other.source = InstallSource::Deb;
    assert_eq!(w.adapter.size(&other).unwrap(), None);
    let mut other = key.clone();
    other.scope = Scope::Machine;
    assert_eq!(w.adapter.size(&other).unwrap(), None);
    let mut other = key.clone();
    other.id = AppId::new("com.example.nobody").unwrap();
    assert_eq!(w.adapter.size(&other).unwrap(), None);
    assert_eq!(listing(&w), before);

    // Gone between the list and the question: no size, and no error.
    let record = w.adapter.inventory().unwrap().find(&key).unwrap().clone();
    let outcome = w
        .adapter
        .native_uninstall(&w.permit, &record, &CancelToken::new())
        .unwrap();
    assert_eq!(outcome, NativeOutcome::Succeeded);
    assert_eq!(w.adapter.size(&key).unwrap(), None);
}
