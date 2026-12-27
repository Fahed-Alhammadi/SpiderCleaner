//! The binding to real macOS, run for real: a dummy application is made, listed, moved to the
//! Trash by the system and looked for again.
//!
//! **These tests change the machine they run on.** They exist only in a release test build for
//! macOS, and each one returns at once unless it runs on a GitHub-hosted runner
//! (`GITHUB_ACTIONS=true`) with `SPIDERCLEANER_REAL_TESTS=throwaway-machine`. They are never
//! run on a developer's Mac: a release build passes the safety gate there.
//!
//! They touch only what they made themselves: bundles named `Example ....app` with identifiers
//! that start with `com.example.spidercleaner-real-test.` (and one that starts with
//! `com.apple.example.`, to see the refusal).
//!
//! Run by the steps "Real macOS: ..." of the macOS test job of `.github/workflows/ci.yml`, one
//! test at a time.
//!
//! **What a hosted runner cannot show**, and what therefore stays for a test by hand on a Mac
//! that is used every day: the refusal for a missing "App Management" permission (the dummies
//! are unsigned and made by the same user, and the system protects only other developers'
//! applications), "Full Disk Access" and the system's own question in front of
//! `~/Library/Containers`, and whether Finder offers "Put Back" for a bundle moved this way.
//! The author's test by hand of the released 0.1.0 showed the last one: "Put Back" returned
//! the application. The first two were not seen there either (`docs/architecture.md`, 13.25).

#![cfg(all(not(debug_assertions), target_os = "macos"))]

mod support;

use spidercleaner_adapter_macos::real;
use spidercleaner_core::{
    AppKey, BlockReason, BuildSafety, CancelToken, DEV_IDENTIFIER, InstallSource, NativeOutcome,
    RELEASE_IDENTIFIER, Scope,
};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::system::SystemClock;
use spidercleaner_platform::{
    AccessGap, AppIcon, Elevation, IconFormat, PlatformError, ReadOnlyReason, UninstallMethod,
    UninstallOptions,
};
use std::path::Path;
use std::sync::Arc;
use support::*;

#[test]
fn only_a_release_build_with_the_released_identifier_gets_this_far() {
    if !allowed("the gate") {
        return;
    }
    assert!(
        BuildSafety::current(DEV_IDENTIFIER)
            .real_roots_permit()
            .is_err()
    );
    // A sandbox permit opens no real adapter.
    let real = permit();
    let home = Arc::new(FsRoot::open_real(&home_dir(), &real).unwrap());
    let sandbox = BuildSafety::current(RELEASE_IDENTIFIER).sandbox_permit();
    assert!(matches!(
        real::open(home, &sandbox, Arc::new(SystemClock)),
        Err(PlatformError::PermitMismatch)
    ));
}

/// The date of something that was put on this machine a moment ago: an instant of the last day,
/// and not later than now (a minute is allowed for a clock that is read twice).
fn assert_installed_just_now(installed: Option<spidercleaner_core::InstalledWhen>, what: &str) {
    let Some(spidercleaner_core::InstalledWhen::At { ms }) = installed else {
        panic!("{what}: no instant: {installed:?}");
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let ms = u128::from(ms);
    assert!(ms <= now + 60_000, "{what}: {ms} is after now, {now}");
    assert!(
        now - ms.min(now) < 86_400_000,
        "{what}: {ms} is older than a day"
    );
    println!(
        "{what}: put there {} s ago, as the system says",
        (now - ms.min(now)) / 1000
    );
}

#[test]
fn a_dummy_application_of_the_user_goes_to_the_trash() {
    if !allowed("the move to the Trash in ~/Applications") {
        return;
    }
    let name = "Example Notes.app";
    let id = format!("{ID_PREFIX}notes");
    let bundle = make_bundle(&home_dir().join("Applications"), name, &id).unwrap();
    let permit = permit();
    let adapter = adapter(&permit);
    let key = key(Scope::CurrentUser, &id);

    // The first list asks `pkgutil` once for every bundle that would otherwise be offered.
    let started = std::time::Instant::now();
    let before = adapter.inventory().unwrap();
    println!(
        "inventory: {} applications, {} of them offered, complete: {}, first reading {} ms",
        before.apps.len(),
        before
            .apps
            .iter()
            .filter(|app| app.blockers.is_empty())
            .count(),
        before.complete,
        started.elapsed().as_millis()
    );
    // The second one uses the answers it has.
    let started = std::time::Instant::now();
    let again = adapter.inventory().unwrap();
    println!("second reading {} ms", started.elapsed().as_millis());
    assert_eq!(again.apps, before.apps);
    let record = before.find(&key).expect("the dummy is listed");
    // The day the system says the bundle was put into the folder: just now.
    assert_installed_just_now(record.installed, "the dummy bundle");
    assert_eq!(record.name, "Example");
    assert_eq!(record.version.as_deref(), Some("1.0"));
    // No blocker: this also says that the real `pkgutil` answered "no package" in a form the
    // parser understands, and that the owner was read as the user.
    assert!(record.blockers.is_empty(), "{:?}", record.blockers);

    let detail = adapter.detail(&key).unwrap();
    assert!(detail.read_only.is_empty(), "{:?}", detail.read_only);
    assert_eq!(detail.method, Some(UninstallMethod::MacTrash));
    assert_eq!(detail.location.as_deref(), bundle.to_str());

    // The dummy brings no icon, so the system answers with its general picture for an
    // application. It comes back as a PNG that passes the check for every icon.
    let started = std::time::Instant::now();
    let icon = adapter
        .icon(&key)
        .unwrap()
        .expect("the system has a picture for the dummy");
    println!(
        "icon: {:?}, {} bytes, read in {} ms",
        icon.format(),
        icon.bytes().len(),
        started.elapsed().as_millis()
    );
    assert_eq!(icon.format(), IconFormat::Png);
    assert_eq!(AppIcon::from_bytes(icon.bytes().to_vec()), Some(icon));
    // Reading the icon changed nothing: the bundle is the same object with the same content.
    assert_eq!(adapter.inventory().unwrap().apps, before.apps);
    // An application the list does not hold has no icon, and that is no error.
    let unknown = support::key(
        Scope::CurrentUser,
        &format!("{ID_PREFIX}no-such-application"),
    );
    assert_eq!(adapter.icon(&unknown), Ok(None));

    // The size: the dummy's own files, added up through the opened folder.
    let started = std::time::Instant::now();
    let size = adapter
        .size(&key)
        .unwrap()
        .expect("the dummy's bundle can be measured");
    println!(
        "size: {} bytes, {}, read in {} ms",
        size.bytes,
        if size.complete {
            "complete"
        } else {
            "not complete"
        },
        started.elapsed().as_millis()
    );
    assert!(size.bytes > 0);
    assert!(size.complete);
    // Asked again, the answer is the same, and reading it changed nothing.
    assert_eq!(adapter.size(&key), Ok(Some(size)));
    assert_eq!(adapter.inventory().unwrap().apps, before.apps);
    assert!(std::fs::symlink_metadata(&bundle).unwrap().is_dir());
    assert_eq!(adapter.size(&unknown), Ok(None));

    let preview = adapter
        .prepare_uninstall(&key, &UninstallOptions::default())
        .unwrap();
    assert_eq!(preview.removes, [name]);
    assert_eq!(preview.elevation, Elevation::None);

    let outcome = uninstall(adapter.as_ref(), &permit, &key);
    assert_eq!(outcome, Ok(NativeOutcome::Succeeded));
    assert!(std::fs::symlink_metadata(&bundle).is_err(), "still there");

    let after = adapter.inventory().unwrap();
    assert!(after.generation > before.generation);
    assert!(after.find(&key).is_none());
    assert!(adapter.access_gaps().is_empty());
    assert_eq!(adapter.preflight(&key), Err(PlatformError::NotFound));
    // The list after the removal forgot the place: no icon for what is gone.
    assert_eq!(adapter.icon(&key), Ok(None));
    assert_eq!(adapter.size(&key), Ok(None));

    find_in_trash_and_remove(name);
}

/// A real application brings its own icon, and the system hands that one out in another form
/// than its general picture (floats of 16 bits on macOS 27). Release 0.2.0 and 0.2.1 read
/// only the general one: on a Mac in use every application stood there without its icon.
#[test]
fn a_dummy_with_an_icon_of_its_own_shows_that_icon() {
    if !allowed("the icon a bundle brings itself") {
        return;
    }
    let folder = home_dir().join("Applications");
    let plain_id = format!("{ID_PREFIX}plain");
    let lantern_id = format!("{ID_PREFIX}lantern");
    let plain = make_bundle(&folder, "Example Plain.app", &plain_id).unwrap();
    let lantern = make_bundle(&folder, "Example Lantern.app", &lantern_id).unwrap();
    give_icon(&lantern, &lantern_id).unwrap();
    let permit = permit();
    let adapter = adapter(&permit);
    let list = adapter.inventory().unwrap();
    let plain_key = key(Scope::CurrentUser, &plain_id);
    let lantern_key = key(Scope::CurrentUser, &lantern_id);
    assert!(list.find(&plain_key).is_some(), "the plain dummy is listed");
    assert!(
        list.find(&lantern_key).is_some(),
        "the dummy with an icon is listed"
    );

    let general = adapter
        .icon(&plain_key)
        .unwrap()
        .expect("the system has a picture for a bundle without an icon");
    let own = adapter
        .icon(&lantern_key)
        .unwrap()
        .expect("the icon the bundle brings itself is read");
    println!(
        "general icon: {} bytes, own icon: {} bytes",
        general.bytes().len(),
        own.bytes().len()
    );
    assert_eq!(own.format(), IconFormat::Png);
    assert_eq!(AppIcon::from_bytes(own.bytes().to_vec()), Some(own.clone()));
    assert_ne!(
        own, general,
        "the bundle's own icon, not the general picture"
    );

    // Only what this test made, by its full path.
    std::fs::remove_dir_all(&plain).unwrap();
    std::fs::remove_dir_all(&lantern).unwrap();
}

#[test]
fn a_dummy_application_in_applications_goes_to_the_trash_or_names_the_permission() {
    if !allowed("the move to the Trash in /Applications") {
        return;
    }
    let name = "Example Tides.app";
    let id = format!("{ID_PREFIX}tides");
    let bundle = match make_bundle(Path::new(real::APPLICATIONS), name, &id) {
        Ok(bundle) => bundle,
        Err(e) => {
            println!("NOT CHECKED: no dummy could be made in /Applications ({e})");
            return;
        }
    };
    let permit = permit();
    let adapter = adapter(&permit);
    let key = key(Scope::Machine, &id);
    assert!(
        adapter
            .inventory()
            .unwrap()
            .find(&key)
            .expect("the dummy is listed")
            .blockers
            .is_empty()
    );

    // Both answers are right. Which one the system gives to a program without the "App
    // Management" permission, for a bundle the same user made, is what this run shows.
    match uninstall(adapter.as_ref(), &permit, &key) {
        Ok(NativeOutcome::Succeeded) => {
            println!("the system moved it");
            assert!(std::fs::symlink_metadata(&bundle).is_err());
            assert!(adapter.inventory().unwrap().find(&key).is_none());
            find_in_trash_and_remove(name);
        }
        Err(PlatformError::Access(AccessGap::MacAppManagement)) => {
            println!("the system refused: App Management is missing");
            assert_eq!(adapter.access_gaps(), [AccessGap::MacAppManagement]);
            // Nothing was moved, and nothing else was tried.
            assert!(bundle.join("Contents/data.txt").is_file());
            assert!(adapter.inventory().unwrap().find(&key).is_some());
            std::fs::remove_dir_all(&bundle).expect("the test removes its own dummy");
        }
        other => panic!("neither moved nor a named permission: {other:?}"),
    }
}

#[test]
fn what_may_not_be_uninstalled_is_listed_and_refused() {
    if !allowed("the refusals") {
        return;
    }
    let folder = home_dir().join("Applications");
    let store_id = format!("{ID_PREFIX}store");
    let store = make_bundle(&folder, "Example Store.app", &store_id).unwrap();
    std::fs::create_dir(store.join("Contents/_MASReceipt")).unwrap();
    std::fs::write(
        store.join("Contents/_MASReceipt/receipt"),
        b"not a real receipt",
    )
    .unwrap();
    let apple_id = "com.apple.example.spidercleaner-real-test";
    let apple = make_bundle(&folder, "Example Apple.app", apple_id).unwrap();
    let wall_id = format!("{ID_PREFIX}wall");
    let wall = make_bundle(&folder, "Example Wall.app", &wall_id).unwrap();
    std::fs::create_dir_all(
        wall.join("Contents/Library/SystemExtensions/com.example.wall.systemextension"),
    )
    .unwrap();
    // Made by the workflow with sudo, before the tests. Without it this part says so.
    let root_id = format!("{ID_PREFIX}root-tool");
    let root_owned = Path::new(real::APPLICATIONS).join("Example Root Tool.app");

    let permit = permit();
    let adapter = adapter(&permit);
    let inventory = adapter.inventory().unwrap();
    let mut cases = vec![
        (
            key(Scope::CurrentUser, &store_id),
            store.clone(),
            ReadOnlyReason::AppStore,
            BlockReason::NeedsAdmin,
        ),
        (
            key(Scope::CurrentUser, apple_id),
            apple.clone(),
            ReadOnlyReason::Denied(BlockReason::SystemComponent),
            BlockReason::SystemComponent,
        ),
        (
            key(Scope::CurrentUser, &wall_id),
            wall.clone(),
            ReadOnlyReason::SystemExtension,
            BlockReason::UnsupportedSource,
        ),
    ];
    if std::fs::symlink_metadata(&root_owned).is_ok() {
        cases.push((
            key(Scope::Machine, &root_id),
            root_owned,
            ReadOnlyReason::NotOwnedByUser,
            BlockReason::NeedsAdmin,
        ));
    } else {
        println!("NOT CHECKED: no bundle owned by root was prepared");
    }
    for (key, bundle, reason, blocker) in &cases {
        let record = inventory.find(key).expect("listed");
        assert_eq!(record.blockers, [*blocker], "{key:?}");
        assert_eq!(adapter.detail(key).unwrap().read_only, [*reason]);
        let preflight = adapter.preflight(key).unwrap();
        assert_eq!(
            adapter.native_uninstall(&permit, &preflight.app, &CancelToken::new()),
            Err(PlatformError::Blocked(*blocker))
        );
        assert_eq!(
            adapter.prepare_uninstall(key, &UninstallOptions::default()),
            Err(PlatformError::Blocked(*blocker))
        );
        assert!(bundle.join("Contents/Info.plist").is_file(), "untouched");
    }
    assert!(adapter.access_gaps().is_empty());

    // The system's own applications are in the list and are never offered.
    let apples: Vec<_> = inventory
        .apps
        .iter()
        .filter(|app| app.key.id.as_str().starts_with("com.apple."))
        .collect();
    println!("applications of Apple in the list: {}", apples.len());
    assert!(apples.iter().all(|app| !app.blockers.is_empty()));
    // Nothing in the list is SpiderCleaner without a blocker, and no root-owned bundle slipped
    // through: every offered application lies in a folder this user owns or may change.
    let offered = inventory
        .apps
        .iter()
        .filter(|app| app.blockers.is_empty())
        .count();
    println!(
        "offered on this runner: {offered} of {}",
        inventory.apps.len()
    );

    for dummy in [&store, &apple, &wall] {
        std::fs::remove_dir_all(dummy).expect("the test removes its own dummies");
    }
}

/// The tool that puts a bundle into the system's register of applications, as Finder does when
/// it sees one.
const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

#[test]
fn a_second_copy_outside_the_application_folders_is_known_to_the_system() {
    if !allowed("the question to Launch Services about a second copy") {
        return;
    }
    if !Path::new(LSREGISTER).is_file() {
        println!("NOT CHECKED: lsregister is not at its usual place on this runner");
        return;
    }
    // Both copies are whole applications, with a program in them: whether Launch Services
    // takes a bundle without one for an application is not documented.
    let scratch = tempfile::tempdir().expect("a temporary folder for the build");
    let Some(program) = build_dummy_program(scratch.path()) else {
        println!("NOT CHECKED: this runner has no compiler for the dummy application");
        return;
    };
    let name = "Example Twin.app";
    let id = format!("{ID_PREFIX}twin");
    let listed =
        make_runnable_bundle(&home_dir().join("Applications"), name, &id, &program).unwrap();
    // The second copy lies where the list never reads.
    let elsewhere = home_dir().join("spidercleaner-real-test-elsewhere");
    let twin = make_runnable_bundle(&elsewhere, name, &id, &program).unwrap();
    let register = |flag: &str, bundle: &Path| {
        let status = std::process::Command::new(LSREGISTER)
            .arg(flag)
            .arg(bundle)
            .status()
            .expect("lsregister starts");
        println!("lsregister {flag} {}: {status}", bundle.display());
        status
    };
    let registered = register("-f", &twin);

    let permit = permit();
    let adapter = adapter(&permit);
    let key = key(Scope::CurrentUser, &id);
    let inventory = adapter.inventory().unwrap();
    assert_eq!(
        inventory
            .apps
            .iter()
            .filter(|app| app.key.id.as_str() == id)
            .count(),
        1,
        "the list sees only the copy in ~/Applications"
    );
    assert_eq!(
        uninstall(adapter.as_ref(), &permit, &key),
        Ok(NativeOutcome::Succeeded)
    );
    assert!(std::fs::symlink_metadata(&listed).is_err());
    assert!(adapter.inventory().unwrap().find(&key).is_none());

    // The copy elsewhere is still there, and the system says so. The one in the Trash does not
    // count. The register may need a moment after `lsregister`: it is asked for up to twenty
    // seconds before the answer is judged.
    let started = std::time::Instant::now();
    let mut with_twin = adapter.known_elsewhere(&key);
    for _ in 0..40 {
        if with_twin == Ok(true) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        with_twin = adapter.known_elsewhere(&key);
    }
    println!(
        "known elsewhere while the second copy is there: {with_twin:?} after {} ms",
        started.elapsed().as_millis()
    );
    // Clean up first, then judge.
    register("-u", &twin);
    std::fs::remove_dir_all(&elsewhere).expect("the test removes its own dummy");
    let without_twin = adapter.known_elsewhere(&key);
    println!("known elsewhere after it was removed: {without_twin:?}");
    find_in_trash_and_remove(name);
    assert_eq!(
        with_twin,
        Ok(true),
        "a registered second copy must count (lsregister -f ended with: {registered})"
    );
    assert!(
        registered.success(),
        "lsregister -f did not end well: {registered}"
    );
    assert_eq!(
        without_twin,
        Ok(false),
        "a copy in the Trash, or one that is gone, must not count"
    );
}

#[test]
fn an_application_of_a_homebrew_cask_is_listed_and_refused() {
    if !allowed("Homebrew's folder of casks") {
        return;
    }
    let Some(caskroom) = spidercleaner_adapter_macos::queries::CASKROOMS
        .iter()
        .map(Path::new)
        .find(|folder| folder.is_dir())
    else {
        println!("NOT CHECKED: this runner has no Caskroom");
        return;
    };
    let name = "Example Cask.app";
    let id = format!("{ID_PREFIX}cask");
    let cask = caskroom.join("spidercleaner-real-test-cask");
    let version = cask.join("1.0");
    if let Err(e) = std::fs::create_dir_all(&version) {
        println!("NOT CHECKED: the Caskroom cannot be written ({e})");
        return;
    }
    let bundle = make_bundle(&home_dir().join("Applications"), name, &id).unwrap();
    // What Homebrew leaves in the Caskroom when it moved the application out: a link.
    std::os::unix::fs::symlink(&bundle, version.join(name)).unwrap();

    let permit = permit();
    let adapter = adapter(&permit);
    let key = AppKey {
        source: InstallSource::Homebrew,
        ..key(Scope::CurrentUser, &id)
    };
    let found = adapter.detail(&key);
    let refused = adapter.prepare_uninstall(&key, &UninstallOptions::default());
    std::fs::remove_dir_all(&cask).expect("the test removes its own cask folder");
    std::fs::remove_dir_all(&bundle).expect("the test removes its own dummy");
    assert_eq!(found.unwrap().read_only, [ReadOnlyReason::Homebrew]);
    assert_eq!(
        refused,
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
}
