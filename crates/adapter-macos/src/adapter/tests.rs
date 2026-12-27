//! The logic against made-up application folders in a temporary sandbox and a made-up system.
//! Nothing here reads a real Applications folder or touches a real Trash: the "Trash" of the
//! made-up system is a folder next to the sandboxes.

use super::*;
use crate::info::tests::{binary, xml};
use crate::ports::{AppFolder, RunningApp};
use spidercleaner_core::{AppId, BuildSafety, DEV_IDENTIFIER, InstallSource, InstalledWhen, Scope};
use spidercleaner_platform::QueryError;
use spidercleaner_platform::scripted::TestClock;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU32;

/// Width, height and pixels, as the port hands an icon out.
type Picture = (u32, u32, Vec<u8>);

/// What the made-up system does when it is asked to move a bundle to the Trash.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Trash {
    /// Checks the identity like the real binding and moves the bundle into the test's own
    /// "Trash" folder.
    Move,
    /// Moves it, and another object appears at the place right away.
    MoveAndReplace,
    /// Says "done" and leaves everything where it is.
    SayDoneAndLeave,
    Fail(TrashError),
}

struct FakeSystem {
    uid: AtomicU32,
    running: Mutex<Result<Vec<RunningApp>, QueryError>>,
    /// By file name. A bundle that is not named here was not installed by a package.
    packages: Mutex<HashMap<String, Result<bool, QueryError>>>,
    package_questions: Mutex<Vec<BundlePlace>>,
    casks: Mutex<Result<Vec<String>, QueryError>>,
    trash: Mutex<Trash>,
    trash_calls: Mutex<Vec<(BundlePlace, FileIdentity)>>,
    /// What the made-up register of applications names for every identifier.
    registered: Mutex<Result<Vec<String>, QueryError>>,
    register_questions: Mutex<Vec<String>>,
    /// The picture the made-up system has for every bundle, by the size that is asked for.
    icons: Mutex<HashMap<u32, Picture>>,
    icon_questions: Mutex<Vec<(BundlePlace, u32)>>,
    /// When the made-up system says a bundle was put into its folder, by file name.
    added: Mutex<HashMap<String, u64>>,
    system_apps: PathBuf,
    user_apps: PathBuf,
    trash_dir: PathBuf,
}

impl FakeSystem {
    fn dir(&self, folder: AppFolder) -> &Path {
        match folder {
            AppFolder::System => &self.system_apps,
            AppFolder::User => &self.user_apps,
        }
    }
}

impl MacSystem for FakeSystem {
    fn current_uid(&self) -> u32 {
        self.uid.load(Ordering::SeqCst)
    }

    fn running_apps(&self) -> Result<Vec<RunningApp>, QueryError> {
        self.running.lock().unwrap().clone()
    }

    fn installed_by_package(&self, place: &BundlePlace) -> Result<bool, QueryError> {
        self.package_questions.lock().unwrap().push(place.clone());
        let name = place.path.file_name().unwrap().to_owned();
        self.packages
            .lock()
            .unwrap()
            .get(&name)
            .cloned()
            .unwrap_or(Ok(false))
    }

    fn cask_app_names(&self) -> Result<Vec<String>, QueryError> {
        self.casks.lock().unwrap().clone()
    }

    fn bundles_with_identifier(&self, bundle_id: &str) -> Result<Vec<String>, QueryError> {
        self.register_questions
            .lock()
            .unwrap()
            .push(bundle_id.to_owned());
        self.registered.lock().unwrap().clone()
    }

    fn added_ms(&self, place: &BundlePlace) -> Option<u64> {
        let name = place.path.file_name()?;
        self.added.lock().unwrap().get(name).copied()
    }

    fn icon_rgba(&self, place: &BundlePlace, pixels: u32) -> Option<(u32, u32, Vec<u8>)> {
        self.icon_questions
            .lock()
            .unwrap()
            .push((place.clone(), pixels));
        self.icons.lock().unwrap().get(&pixels).cloned()
    }

    fn trash_bundle(
        &self,
        permit: &MutationPermit,
        place: &BundlePlace,
        expect: FileIdentity,
    ) -> Result<(), TrashError> {
        assert_eq!(permit.scope(), PermitScope::Sandbox);
        self.trash_calls
            .lock()
            .unwrap()
            .push((place.clone(), expect));
        let plan = self.trash.lock().unwrap().clone();
        let mut from = self.dir(place.folder).to_path_buf();
        from.extend(place.path.components());
        match plan {
            Trash::Fail(error) => Err(error),
            Trash::SayDoneAndLeave => Ok(()),
            Trash::Move | Trash::MoveAndReplace => {
                let meta = std::fs::symlink_metadata(&from).map_err(|_| TrashError::NotFound)?;
                if (meta.dev(), meta.ino()) != (expect.dev, expect.ino) {
                    return Err(TrashError::IdentityChanged);
                }
                let n = std::fs::read_dir(&self.trash_dir).unwrap().count();
                let to = self
                    .trash_dir
                    .join(format!("{n} {}", place.path.file_name().unwrap()));
                std::fs::rename(&from, to).unwrap();
                if plan == Trash::MoveAndReplace {
                    std::fs::create_dir(&from).unwrap();
                }
                Ok(())
            }
        }
    }
}

struct World {
    tmp: tempfile::TempDir,
    fake: Arc<FakeSystem>,
    clock: Arc<TestClock>,
    adapter: MacAdapter,
    permit: MutationPermit,
    /// The user the test runs as: the owner of everything it makes.
    uid: u32,
}

const START_MS: u64 = 1_766_534_400_000;

impl World {
    fn new() -> World {
        Self::with(|_| {})
    }

    /// `change` may take roots away before the adapter is made.
    fn with(change: impl FnOnce(&mut MacRoots)) -> World {
        let tmp = tempfile::tempdir().unwrap();
        let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
        let sandbox = |name: &str| {
            let dir = tmp.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            Arc::new(FsRoot::create_sandbox(&dir, &permit).unwrap())
        };
        let home = sandbox("home");
        let uid = home.owner_uid(&RelPath::root()).unwrap();
        let mut roots = MacRoots {
            home,
            applications: Some(sandbox("Applications")),
            user_applications: Some(sandbox("UserApplications")),
            user_applications_unreadable: false,
        };
        change(&mut roots);
        std::fs::create_dir(tmp.path().join("Trash")).unwrap();
        let fake = Arc::new(FakeSystem {
            uid: AtomicU32::new(uid),
            running: Mutex::new(Ok(Vec::new())),
            packages: Mutex::new(HashMap::new()),
            package_questions: Mutex::new(Vec::new()),
            casks: Mutex::new(Err(QueryError::NotPresent)),
            trash: Mutex::new(Trash::Move),
            trash_calls: Mutex::new(Vec::new()),
            registered: Mutex::new(Ok(Vec::new())),
            register_questions: Mutex::new(Vec::new()),
            icons: Mutex::new(HashMap::new()),
            added: Mutex::new(HashMap::new()),
            icon_questions: Mutex::new(Vec::new()),
            system_apps: tmp.path().join("Applications"),
            user_apps: tmp.path().join("UserApplications"),
            trash_dir: tmp.path().join("Trash"),
        });
        let clock = Arc::new(TestClock::at(START_MS));
        let adapter = MacAdapter::new(
            roots,
            RelPath::root(),
            Arc::clone(&fake) as Arc<dyn MacSystem>,
            Arc::clone(&clock) as Arc<dyn Clock>,
        )
        .unwrap();
        World {
            tmp,
            fake,
            clock,
            adapter,
            permit,
            uid,
        }
    }

    fn path(&self, folder: AppFolder, rel: &str) -> PathBuf {
        self.fake.dir(folder).join(rel)
    }

    /// Makes a bundle with an XML `Info.plist` that names `id` and version 1.0.
    fn bundle(&self, folder: AppFolder, rel: &str, id: &str) -> PathBuf {
        self.bundle_with(
            folder,
            rel,
            &xml(&[
                ("CFBundleIdentifier", id),
                ("CFBundleShortVersionString", "1.0"),
            ]),
        )
    }

    fn bundle_with(&self, folder: AppFolder, rel: &str, info_plist: &[u8]) -> PathBuf {
        let bundle = self.path(folder, rel);
        std::fs::create_dir_all(bundle.join("Contents")).unwrap();
        std::fs::write(bundle.join("Contents/Info.plist"), info_plist).unwrap();
        bundle
    }

    fn trash_calls(&self) -> Vec<(BundlePlace, FileIdentity)> {
        self.fake.trash_calls.lock().unwrap().clone()
    }

    fn trashed(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.tmp.path().join("Trash"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn set_trash(&self, plan: Trash) {
        *self.fake.trash.lock().unwrap() = plan;
    }

    /// The picture the made-up system answers with when a size is asked for.
    fn set_icon(&self, pixels: u32, width: u32, height: u32, rgba: Vec<u8>) {
        let picture = (width, height, rgba);
        self.fake.icons.lock().unwrap().insert(pixels, picture);
    }

    fn icon_questions(&self) -> Vec<(BundlePlace, u32)> {
        self.fake.icon_questions.lock().unwrap().clone()
    }

    fn set_running(&self, answer: Result<Vec<RunningApp>, QueryError>) {
        *self.fake.running.lock().unwrap() = answer;
    }

    /// Preflight, then the uninstall with the record the preflight gave.
    fn uninstall(&self, key: &AppKey) -> Result<NativeOutcome, PlatformError> {
        let preflight = self.adapter.preflight(key)?;
        self.adapter
            .native_uninstall(&self.permit, &preflight.app, &CancelToken::new())
    }
}

fn key(source: InstallSource, scope: Scope, id: &str) -> AppKey {
    AppKey {
        source,
        scope,
        id: AppId::new(id).unwrap(),
    }
}

fn user_key(id: &str) -> AppKey {
    key(InstallSource::AppBundle, Scope::CurrentUser, id)
}

fn machine_key(id: &str) -> AppKey {
    key(InstallSource::AppBundle, Scope::Machine, id)
}

/// A record as a caller could hand it in: no blockers, whatever is true.
fn clean_record(key: &AppKey) -> AppRecord {
    AppRecord {
        key: key.clone(),
        name: "Whatever".into(),
        version: None,
        publisher: None,
        blockers: Vec::new(),
        installed_for: None,
        installed: None,
    }
}

fn place(folder: AppFolder, rel: &str) -> BundlePlace {
    BundlePlace {
        folder,
        path: RelPath::parse(rel).unwrap(),
    }
}

// ---- the list ----

#[test]
fn the_seam_holds_together() {
    let world = World::new();
    let adapter: &dyn PlatformAdapter = &world.adapter;
    assert_eq!(adapter.kind(), AdapterKind::System);
    assert_eq!(adapter.platform(), Platform::Macos);
    assert!(adapter.home().is_root());
    let inventory = adapter.inventory().unwrap();
    assert!(inventory.complete);
    assert!(inventory.apps.is_empty());
    assert_eq!(inventory.taken_at_ms, START_MS);
    assert!(adapter.access_gaps().is_empty());
    // Reading wrote nothing: each sandbox holds only its marker.
    for name in ["home", "Applications", "UserApplications"] {
        assert_eq!(
            std::fs::read_dir(world.tmp.path().join(name))
                .unwrap()
                .count(),
            1
        );
    }
}

#[test]
fn every_kind_of_bundle_is_listed_with_its_reason() {
    let world = World::new();
    use AppFolder::{System, User};
    // Offered: the user's own bundles, in both folders, one of them one level down, one with
    // a binary Info.plist.
    world.bundle(System, "Example Notes.app", "com.example.notes");
    world.bundle(User, "Example Tides.app", "com.example.tides");
    world.bundle(System, "Utilities/Example Ruler.app", "com.example.ruler");
    world.bundle_with(
        User,
        "Example Binary.app",
        &binary(&[
            ("CFBundleIdentifier", "com.example.binary"),
            ("CFBundleName", "Binary Thing"),
            ("CFBundleVersion", "77"),
        ]),
    );
    // Not offered.
    let store = world.bundle(System, "Example Store.app", "com.example.store");
    std::fs::create_dir(store.join("Contents/_MASReceipt")).unwrap();
    std::fs::write(store.join("Contents/_MASReceipt/receipt"), b"receipt").unwrap();
    world.bundle(System, "Example Pkg.app", "com.example.pkg");
    world.bundle(System, "Example Unsure.app", "com.example.unsure");
    {
        let mut packages = world.fake.packages.lock().unwrap();
        packages.insert("Example Pkg.app".into(), Ok(true));
        packages.insert(
            "Example Unsure.app".into(),
            Err(QueryError::Failed("pkgutil".into())),
        );
    }
    world.bundle(System, "Example Cask.app", "com.example.cask");
    *world.fake.casks.lock().unwrap() = Ok(vec!["example cask.APP".into()]);
    world.bundle(System, "Example Twin.app", "com.example.twin");
    world.bundle(System, "Old/Example Twin Copy.app", "com.example.Twin");
    world.bundle(System, "Safari.app", "com.apple.Safari");
    world.bundle(User, "SpiderCleaner.app", "io.spidercleaner.desktop");
    world.bundle(System, "Falcon.app", "com.crowdstrike.falcon.App");
    // Not listed at all.
    world.bundle(System, "Deep/Deeper/Example Deep.app", "com.example.deep");
    world.bundle_with(
        System,
        "Example Damaged.app",
        b"<plist><dict><key>CFBundleIdent",
    );
    world.bundle_with(
        System,
        "Example Nameless.app",
        &xml(&[("CFBundleName", "Nameless")]),
    );
    std::fs::create_dir(world.path(System, "Example Empty.app")).unwrap();
    std::fs::write(world.path(System, "Example File.app"), b"a file").unwrap();
    let elsewhere = world.tmp.path().join("elsewhere");
    std::fs::create_dir_all(elsewhere.join("Example Linked.app/Contents")).unwrap();
    std::fs::write(
        elsewhere.join("Example Linked.app/Contents/Info.plist"),
        xml(&[("CFBundleIdentifier", "com.example.linked")]),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        elsewhere.join("Example Linked.app"),
        world.path(System, "Example Linked.app"),
    )
    .unwrap();
    // A folder that is a link is not entered either.
    std::os::unix::fs::symlink(&elsewhere, world.path(User, "Linked Folder")).unwrap();

    let inventory = world.adapter.inventory().unwrap();
    assert!(inventory.complete);
    let listed: Vec<(InstallSource, Scope, &str, Vec<BlockReason>)> = inventory
        .apps
        .iter()
        .map(|app| {
            (
                app.key.source,
                app.key.scope,
                app.key.id.as_str(),
                app.blockers.clone(),
            )
        })
        .collect();
    use BlockReason::*;
    use InstallSource::{AppBundle, Homebrew, PkgReceipt};
    use Scope::{CurrentUser, Machine};
    let mut expected = vec![
        (AppBundle, CurrentUser, "com.example.binary", vec![]),
        (AppBundle, CurrentUser, "com.example.tides", vec![]),
        (
            AppBundle,
            CurrentUser,
            "io.spidercleaner.desktop",
            vec![SelfOrRuntime],
        ),
        (
            AppBundle,
            Machine,
            "com.apple.Safari",
            vec![SystemComponent],
        ),
        (
            AppBundle,
            Machine,
            "com.crowdstrike.falcon.App",
            vec![SecurityProduct],
        ),
        (
            AppBundle,
            Machine,
            "com.example.Twin",
            vec![UnsupportedSource],
        ),
        (AppBundle, Machine, "com.example.notes", vec![]),
        (AppBundle, Machine, "com.example.ruler", vec![]),
        (AppBundle, Machine, "com.example.store", vec![NeedsAdmin]),
        (
            AppBundle,
            Machine,
            "com.example.twin",
            vec![UnsupportedSource],
        ),
        (
            PkgReceipt,
            Machine,
            "com.example.pkg",
            vec![UnsupportedSource],
        ),
        // "Cannot say" blocks it and leaves its key as it is.
        (
            AppBundle,
            Machine,
            "com.example.unsure",
            vec![UnsupportedSource],
        ),
        (
            Homebrew,
            Machine,
            "com.example.cask",
            vec![UnsupportedSource],
        ),
    ];
    expected.sort_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
    let mut sorted = listed.clone();
    sorted.sort_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
    assert_eq!(sorted, expected);
    // The list itself is in the order of the keys.
    let keys: Vec<&AppKey> = inventory.apps.iter().map(|app| &app.key).collect();
    assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));

    // Names and versions.
    let binary = inventory.find(&user_key("com.example.binary")).unwrap();
    assert_eq!(binary.name, "Binary Thing");
    assert_eq!(binary.version.as_deref(), Some("77"));
    let notes = inventory.find(&machine_key("com.example.notes")).unwrap();
    assert_eq!(notes.name, "Example Notes");
    assert_eq!(notes.version.as_deref(), Some("1.0"));
    assert_eq!(notes.publisher, None);

    // The fine reasons, and how each would be uninstalled.
    let reasons = |key: &AppKey| world.adapter.detail(key).unwrap().read_only;
    assert_eq!(
        reasons(&machine_key("com.example.store")),
        [ReadOnlyReason::AppStore]
    );
    assert_eq!(
        reasons(&key(PkgReceipt, Machine, "com.example.pkg")),
        [ReadOnlyReason::InstalledByPackage]
    );
    assert_eq!(
        reasons(&machine_key("com.example.unsure")),
        [ReadOnlyReason::InstalledByPackage]
    );
    assert_eq!(
        reasons(&key(Homebrew, Machine, "com.example.cask")),
        [ReadOnlyReason::Homebrew]
    );
    assert_eq!(
        reasons(&machine_key("com.example.twin")),
        [ReadOnlyReason::Duplicate]
    );
    assert_eq!(
        reasons(&machine_key("com.example.Twin")),
        [ReadOnlyReason::Duplicate]
    );
    assert_eq!(
        reasons(&machine_key("com.apple.Safari")),
        [ReadOnlyReason::Denied(SystemComponent)]
    );
    let detail = world
        .adapter
        .detail(&machine_key("com.example.ruler"))
        .unwrap();
    assert!(detail.read_only.is_empty());
    assert_eq!(detail.method, Some(UninstallMethod::MacTrash));
    assert_eq!(
        detail.location.as_deref(),
        world.path(System, "Utilities/Example Ruler.app").to_str()
    );
    let detail = world
        .adapter
        .detail(&machine_key("com.example.store"))
        .unwrap();
    assert_eq!(detail.method, None);
    assert_eq!(
        world.adapter.detail(&machine_key("com.example.deep")),
        Err(PlatformError::NotFound)
    );

    // The package receipts were asked only for bundles that would otherwise be offered: the
    // four offered ones and the two a package installed or may have installed.
    let mut asked: Vec<String> = world
        .fake
        .package_questions
        .lock()
        .unwrap()
        .iter()
        .map(|place| place.path.file_name().unwrap().to_owned())
        .collect();
    asked.sort();
    asked.dedup();
    assert_eq!(
        asked,
        [
            "Example Binary.app",
            "Example Notes.app",
            "Example Pkg.app",
            "Example Ruler.app",
            "Example Tides.app",
            "Example Unsure.app",
        ]
    );
    // Reading moved nothing.
    assert!(world.trash_calls().is_empty());
    assert!(world.trashed().is_empty());
}

#[test]
fn every_reading_has_a_higher_generation() {
    let world = World::new();
    world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    let first = world.adapter.inventory().unwrap();
    world.clock.advance(5);
    let second = world.adapter.inventory().unwrap();
    assert!(second.generation > first.generation);
    assert_eq!(second.taken_at_ms, START_MS + 5);
    let preflight = world
        .adapter
        .preflight(&user_key("com.example.notes"))
        .unwrap();
    assert!(preflight.inventory_generation > second.generation);
    assert!(world.adapter.inventory().unwrap().generation > preflight.inventory_generation);
}

#[test]
fn a_bundle_of_another_owner_is_read_only() {
    let world = World::new();
    world.bundle(AppFolder::System, "Example Notes.app", "com.example.notes");
    world.bundle(AppFolder::User, "Example Tides.app", "com.example.tides");
    // The process is somebody else: nothing here is "the user's".
    world.fake.uid.store(world.uid + 1, Ordering::SeqCst);
    let inventory = world.adapter.inventory().unwrap();
    assert_eq!(inventory.apps.len(), 2);
    for app in &inventory.apps {
        assert_eq!(app.blockers, [BlockReason::NeedsAdmin]);
        assert_eq!(
            world.adapter.detail(&app.key).unwrap().read_only,
            [ReadOnlyReason::NotOwnedByUser]
        );
        assert_eq!(
            world.uninstall(&app.key),
            Err(PlatformError::Blocked(BlockReason::NeedsAdmin))
        );
    }
    // A bundle that is not offered anyway is not asked about.
    assert!(world.fake.package_questions.lock().unwrap().is_empty());
    assert!(world.trash_calls().is_empty());
}

#[test]
fn a_bundle_that_root_owns_is_read_only_next_to_the_users_own() {
    let world = World::new();
    world.bundle(AppFolder::System, "Example Notes.app", "com.example.notes");
    let other = world.bundle(AppFolder::System, "Example Other.app", "com.example.other");
    // Only root can give a folder away. Elsewhere the test above covers the rule.
    if std::os::unix::fs::chown(&other, Some(world.uid + 4242), None).is_err() {
        println!("not checked: giving a folder to another user needs root");
        return;
    }
    let inventory = world.adapter.inventory().unwrap();
    assert!(
        inventory
            .find(&machine_key("com.example.notes"))
            .unwrap()
            .blockers
            .is_empty()
    );
    assert_eq!(
        inventory
            .find(&machine_key("com.example.other"))
            .unwrap()
            .blockers,
        [BlockReason::NeedsAdmin]
    );
}

#[test]
fn the_same_key_twice_is_one_row_that_is_never_offered() {
    let world = World::new();
    world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    world.bundle(
        AppFolder::User,
        "Old/Example Notes 1.app",
        "com.example.notes",
    );
    let inventory = world.adapter.inventory().unwrap();
    assert_eq!(inventory.apps.len(), 1);
    let key = user_key("com.example.notes");
    assert_eq!(
        inventory.find(&key).unwrap().blockers,
        [BlockReason::UnsupportedSource]
    );
    assert_eq!(
        world.adapter.detail(&key).unwrap().read_only,
        [ReadOnlyReason::Duplicate]
    );
    assert_eq!(
        world.uninstall(&key),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert!(world.trash_calls().is_empty());
    // The same identifier in the other folder is another key, and both are plain bundles.
    let world = World::new();
    world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    world.bundle(AppFolder::System, "Example Notes.app", "com.example.notes");
    let inventory = world.adapter.inventory().unwrap();
    assert_eq!(inventory.apps.len(), 2);
    assert!(inventory.apps.iter().all(|app| app.blockers.is_empty()));
}

// ---- what could not be read is never "nothing is there" ----

#[test]
fn a_folder_that_could_not_be_opened_makes_the_list_incomplete() {
    // `/Applications` could not be opened.
    let world = World::with(|roots| roots.applications = None);
    world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    let inventory = world.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert_eq!(inventory.apps.len(), 1);

    // No `~/Applications`: usual, and complete.
    let world = World::with(|roots| roots.user_applications = None);
    world.bundle(AppFolder::System, "Example Notes.app", "com.example.notes");
    let inventory = world.adapter.inventory().unwrap();
    assert!(inventory.complete);
    assert_eq!(inventory.apps.len(), 1);

    // `~/Applications` is there and could not be opened.
    let world = World::with(|roots| {
        roots.user_applications = None;
        roots.user_applications_unreadable = true;
    });
    assert!(!world.adapter.inventory().unwrap().complete);
}

#[test]
fn a_cask_list_that_could_not_be_read_makes_the_list_incomplete() {
    let world = World::new();
    world.bundle(AppFolder::System, "Example Notes.app", "com.example.notes");
    for (answer, complete) in [
        (Err(QueryError::NotPresent), true),
        (Ok(Vec::new()), true),
        (Err(QueryError::PermissionDenied), false),
        (Err(QueryError::Failed("no".into())), false),
        (Err(QueryError::NotImplemented), false),
    ] {
        *world.fake.casks.lock().unwrap() = answer.clone();
        assert_eq!(
            world.adapter.inventory().unwrap().complete,
            complete,
            "{answer:?}"
        );
    }
}

#[test]
fn an_info_plist_that_could_not_be_read_makes_the_list_incomplete() {
    let world = World::new();
    world.bundle(AppFolder::System, "Example Notes.app", "com.example.notes");
    assert!(world.adapter.inventory().unwrap().complete);

    // The Info.plist is a link. It is not followed, and what it says is unknown.
    let linked = world.path(AppFolder::System, "Example Linked.app");
    std::fs::create_dir_all(linked.join("Contents")).unwrap();
    let real = world.tmp.path().join("Info.plist");
    std::fs::write(&real, xml(&[("CFBundleIdentifier", "com.example.linked")])).unwrap();
    std::os::unix::fs::symlink(&real, linked.join("Contents/Info.plist")).unwrap();
    let inventory = world.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert_eq!(inventory.apps.len(), 1);
    std::fs::remove_dir_all(&linked).unwrap();
    assert!(world.adapter.inventory().unwrap().complete);

    // Larger than the limit.
    let mut large = xml(&[("CFBundleIdentifier", "com.example.large")]);
    large.resize(crate::info::MAX_INFO_PLIST_BYTES as usize + 1, b' ');
    world.bundle_with(AppFolder::System, "Example Large.app", &large);
    let inventory = world.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert_eq!(inventory.apps.len(), 1);
}

#[test]
fn a_folder_without_read_permission_makes_the_list_incomplete() {
    use std::os::unix::fs::PermissionsExt as _;
    let world = World::new();
    world.bundle(
        AppFolder::System,
        "Closed/Example Notes.app",
        "com.example.notes",
    );
    let closed = world.path(AppFolder::System, "Closed");
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).unwrap();
    let readable_anyway = std::fs::read_dir(&closed).is_ok();
    let inventory = world.adapter.inventory();
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700)).unwrap();
    if readable_anyway {
        println!("not checked: this test runs as root, which reads every folder");
        return;
    }
    let inventory = inventory.unwrap();
    assert!(!inventory.complete);
    assert!(inventory.apps.is_empty());
}

// ---- running ----

#[test]
fn a_running_application_is_refused_and_never_closed() {
    use AppFolder::System;
    let world = World::new();
    let bundle = world.bundle(System, "Example Notes.app", "com.example.notes");
    world.bundle(System, "Example Tides.app", "com.example.tides");
    let key = machine_key("com.example.notes");
    let path = bundle.to_str().unwrap().to_owned();
    let running = |id: Option<&str>, path: Option<String>| RunningApp {
        bundle_id: id.map(str::to_owned),
        bundle_path: path,
    };
    let cases: Vec<Result<Vec<RunningApp>, QueryError>> = vec![
        // By identifier, in another letter case.
        Ok(vec![running(Some("COM.Example.Notes"), None)]),
        // By the path of the bundle, with and without a slash at the end.
        Ok(vec![running(None, Some(path.clone()))]),
        Ok(vec![running(None, Some(format!("{path}/")))]),
        // A helper that lives inside the bundle.
        Ok(vec![running(
            Some("com.example.notes.helper"),
            Some(format!("{path}/Contents/Frameworks/Helper.app")),
        )]),
        // The list could not be read: unknown counts as running.
        Err(QueryError::Failed("no list".into())),
        Err(QueryError::PermissionDenied),
        Err(QueryError::NotImplemented),
    ];
    for case in cases {
        world.set_running(case.clone());
        let preflight = world.adapter.preflight(&key).unwrap();
        assert_eq!(preflight.blockers, [BlockReason::Running], "{case:?}");
        // The record itself does not carry it: running is a state, not a kind.
        assert!(preflight.app.blockers.is_empty());
        assert_eq!(
            world
                .adapter
                .native_uninstall(&world.permit, &preflight.app, &CancelToken::new()),
            Err(PlatformError::Blocked(BlockReason::Running)),
            "{case:?}"
        );
        assert_eq!(
            world
                .adapter
                .prepare_uninstall(&key, &UninstallOptions::default()),
            Err(PlatformError::Blocked(BlockReason::Running))
        );
        let detail = world.adapter.detail(&key).unwrap();
        assert_eq!(detail.read_only, [ReadOnlyReason::Running]);
        assert_eq!(detail.method, None);
    }
    assert!(world.trash_calls().is_empty());
    assert!(bundle.exists());

    // Another application running, and one whose path only starts the same, do not count.
    world.set_running(Ok(vec![
        running(Some("com.example.tides"), None),
        running(None, Some(format!("{path}.backup"))),
        running(
            Some("com.example.notes2"),
            Some("/somewhere/else.app".into()),
        ),
    ]));
    assert!(world.adapter.preflight(&key).unwrap().blockers.is_empty());
    // It started between the preflight and the uninstall: refused.
    let preflight = world.adapter.preflight(&key).unwrap();
    world.set_running(Ok(vec![running(Some("com.example.notes"), None)]));
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &preflight.app, &CancelToken::new()),
        Err(PlatformError::Blocked(BlockReason::Running))
    );
    assert!(world.trash_calls().is_empty());
}

// ---- the uninstall ----

#[test]
fn an_offered_bundle_goes_to_the_trash_and_is_looked_for_again() {
    let world = World::new();
    let bundle = world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    std::fs::write(bundle.join("Contents/data"), b"content").unwrap();
    world.bundle(AppFolder::User, "Example Tides.app", "com.example.tides");
    let key = user_key("com.example.notes");
    let meta = std::fs::metadata(&bundle).unwrap();

    let preview = world
        .adapter
        .prepare_uninstall(
            &key,
            &UninstallOptions {
                remove_system_settings: true,
            },
        )
        .unwrap();
    assert_eq!(
        preview,
        UninstallPreview {
            app: key.clone(),
            method: UninstallMethod::MacTrash,
            // macOS has no system-wide settings to take along: the preview says so.
            options: UninstallOptions::default(),
            removes: vec!["Example Notes.app".into()],
            elevation: Elevation::None,
            installed_for: None,
            command: None,
        }
    );
    assert!(world.trash_calls().is_empty());

    let before = world.adapter.preflight(&key).unwrap();
    assert!(before.blockers.is_empty());
    let outcome = world
        .adapter
        .native_uninstall(&world.permit, &before.app, &CancelToken::new());
    assert_eq!(outcome, Ok(NativeOutcome::Succeeded));

    // Exactly one changing call, for exactly that bundle with the identity that was read.
    assert_eq!(
        world.trash_calls(),
        [(
            place(AppFolder::User, "Example Notes.app"),
            FileIdentity {
                dev: meta.dev(),
                ino: meta.ino()
            }
        )]
    );
    // It was moved, with what is in it. Nothing was deleted.
    assert!(!bundle.exists());
    assert_eq!(world.trashed(), ["0 Example Notes.app"]);
    assert_eq!(
        std::fs::read(
            world
                .tmp
                .path()
                .join("Trash/0 Example Notes.app/Contents/data")
        )
        .unwrap(),
        b"content"
    );
    // The new list is newer, complete, and without it. The other application is untouched.
    let after = world.adapter.inventory().unwrap();
    assert!(after.generation > before.inventory_generation);
    assert!(after.complete);
    assert!(after.find(&key).is_none());
    assert!(after.find(&user_key("com.example.tides")).is_some());
    assert!(world.adapter.access_gaps().is_empty());

    // A second try finds nothing and moves nothing.
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &before.app, &CancelToken::new()),
        Err(PlatformError::NotFound)
    );
    assert_eq!(world.adapter.preflight(&key), Err(PlatformError::NotFound));
    assert_eq!(world.trash_calls().len(), 1);
}

#[test]
fn a_bundle_one_level_down_in_applications_is_uninstalled_the_same_way() {
    let world = World::new();
    let bundle = world.bundle(
        AppFolder::System,
        "Utilities/Example Ruler.app",
        "com.example.ruler",
    );
    assert_eq!(
        world.uninstall(&machine_key("com.example.ruler")),
        Ok(NativeOutcome::Succeeded)
    );
    assert!(!bundle.exists());
    assert_eq!(
        world.trash_calls()[0].0,
        place(AppFolder::System, "Utilities/Example Ruler.app")
    );
    // The folder it was in stays.
    assert!(world.path(AppFolder::System, "Utilities").is_dir());
}

#[test]
fn no_uninstall_without_a_check_shortly_before() {
    let world = World::new();
    let bundle = world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    let key = user_key("com.example.notes");
    let record = world
        .adapter
        .inventory()
        .unwrap()
        .find(&key)
        .unwrap()
        .clone();

    // Never checked.
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &record, &CancelToken::new()),
        Err(PlatformError::NotPrepared)
    );
    // Checked too long ago.
    world.adapter.preflight(&key).unwrap();
    world.clock.advance(PLAN_TTL_MS + 1);
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &record, &CancelToken::new()),
        Err(PlatformError::NotPrepared)
    );
    assert!(world.trash_calls().is_empty());
    assert!(bundle.exists());

    // A check is good for one uninstall. A preview counts as a check too.
    world
        .adapter
        .prepare_uninstall(&key, &UninstallOptions::default())
        .unwrap();
    world.clock.advance(PLAN_TTL_MS);
    world.set_trash(Trash::SayDoneAndLeave);
    assert!(matches!(
        world
            .adapter
            .native_uninstall(&world.permit, &record, &CancelToken::new()),
        Ok(NativeOutcome::Failed { .. })
    ));
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &record, &CancelToken::new()),
        Err(PlatformError::NotPrepared)
    );
    assert_eq!(world.trash_calls().len(), 1);
}

#[test]
fn a_bundle_swapped_after_the_check_is_not_moved() {
    let world = World::new();
    let bundle = world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    let key = user_key("com.example.notes");
    let preflight = world.adapter.preflight(&key).unwrap();

    // Another bundle with the same identifier takes the place.
    std::fs::rename(&bundle, world.tmp.path().join("the-checked-one")).unwrap();
    world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &preflight.app, &CancelToken::new()),
        Err(PlatformError::PreviewChanged)
    );
    assert!(world.trash_calls().is_empty());
    assert!(bundle.exists());

    // The checked bundle was moved to another name: it is not followed there.
    let world = World::new();
    let bundle = world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    let preflight = world.adapter.preflight(&key).unwrap();
    let renamed = world.path(AppFolder::User, "Example Notes 2.app");
    std::fs::rename(&bundle, &renamed).unwrap();
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &preflight.app, &CancelToken::new()),
        Err(PlatformError::PreviewChanged)
    );
    assert!(world.trash_calls().is_empty());
    assert!(renamed.exists());

    // The system itself finds another object at the last moment: nothing was moved.
    let world = World::new();
    world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    world.set_trash(Trash::Fail(TrashError::IdentityChanged));
    assert_eq!(world.uninstall(&key), Err(PlatformError::PreviewChanged));
    assert!(world.trashed().is_empty());
}

#[test]
fn a_refused_move_is_a_missing_permission_and_is_remembered() {
    let world = World::new();
    let bundle = world.bundle(AppFolder::System, "Example Notes.app", "com.example.notes");
    let key = machine_key("com.example.notes");
    world.set_trash(Trash::Fail(TrashError::PermissionDenied));
    assert!(world.adapter.access_gaps().is_empty());
    for _ in 0..2 {
        assert_eq!(
            world.uninstall(&key),
            Err(PlatformError::Access(AccessGap::MacAppManagement))
        );
    }
    // Once in the list, however often it happened.
    assert_eq!(world.adapter.access_gaps(), [AccessGap::MacAppManagement]);
    // One call each time, and nothing else was tried.
    assert_eq!(world.trash_calls().len(), 2);
    assert!(bundle.exists());
    assert!(world.trashed().is_empty());
}

#[test]
fn what_the_system_answers_is_passed_on_as_it_is() {
    let key = user_key("com.example.notes");
    let world = || {
        let world = World::new();
        world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
        world
    };

    // "Done", and the bundle is still there: not verified.
    let w = world();
    w.set_trash(Trash::SayDoneAndLeave);
    let Ok(NativeOutcome::Failed { exit_code, message }) = w.uninstall(&key) else {
        panic!("a bundle that is still there is a failed uninstall");
    };
    assert_eq!(exit_code, None);
    assert!(message.contains("still in its folder"));
    assert!(w.adapter.inventory().unwrap().find(&key).is_some());

    // An error of the system, with its own number.
    let w = world();
    w.set_trash(Trash::Fail(TrashError::Other {
        domain: "NSCocoaErrorDomain".into(),
        code: 3328,
    }));
    assert_eq!(
        w.uninstall(&key),
        Ok(NativeOutcome::Failed {
            exit_code: Some(3328),
            message:
                "The system could not move the application to the Trash (NSCocoaErrorDomain, error 3328)."
                    .into()
        })
    );
    // A number that does not fit is left out, not cut.
    let w = world();
    w.set_trash(Trash::Fail(TrashError::Other {
        domain: "X".into(),
        code: i64::MAX,
    }));
    assert!(matches!(
        w.uninstall(&key),
        Ok(NativeOutcome::Failed {
            exit_code: None,
            ..
        })
    ));

    // The system moved another object. Said plainly, with where it is now.
    let w = world();
    w.set_trash(Trash::Fail(TrashError::TrashedOther {
        trash_path: "/Users/example/.Trash/Example Notes.app".into(),
    }));
    let Ok(NativeOutcome::Failed { exit_code, message }) = w.uninstall(&key) else {
        panic!("another object in the Trash is a failed uninstall");
    };
    assert_eq!(exit_code, None);
    assert!(message.contains("/Users/example/.Trash/Example Notes.app"));
    assert!(message.contains("can be put back"));

    // Gone before the move.
    let w = world();
    w.set_trash(Trash::Fail(TrashError::NotFound));
    assert_eq!(w.uninstall(&key), Err(PlatformError::NotFound));
    let w = world();
    w.set_trash(Trash::Fail(TrashError::NotImplemented));
    assert_eq!(w.uninstall(&key), Err(PlatformError::NotImplemented));

    // Moved, and another object stands at the place at once: the checked one is gone.
    let w = world();
    w.set_trash(Trash::MoveAndReplace);
    assert_eq!(w.uninstall(&key), Ok(NativeOutcome::Succeeded));
    assert_eq!(w.trashed(), ["0 Example Notes.app"]);

    // Every case made exactly one call and never a second attempt.
    assert_eq!(w.trash_calls().len(), 1);
}

#[test]
fn a_cancel_request_is_read_before_anything_starts() {
    let world = World::new();
    let bundle = world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    let key = user_key("com.example.notes");
    let preflight = world.adapter.preflight(&key).unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &preflight.app, &cancel),
        Ok(NativeOutcome::Cancelled)
    );
    assert!(world.trash_calls().is_empty());
    assert!(bundle.exists());
    // The check is still good afterwards.
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &preflight.app, &CancelToken::new()),
        Ok(NativeOutcome::Succeeded)
    );
}

#[test]
fn nothing_that_is_blocked_is_ever_moved_whatever_the_record_says() {
    use AppFolder::{System, User};
    let world = World::new();
    let store = world.bundle(System, "Example Store.app", "com.example.store");
    std::fs::create_dir(store.join("Contents/_MASReceipt")).unwrap();
    std::fs::write(store.join("Contents/_MASReceipt/receipt"), b"r").unwrap();
    world.bundle(System, "Example Pkg.app", "com.example.pkg");
    world.bundle(System, "Example Unsure.app", "com.example.unsure");
    {
        let mut packages = world.fake.packages.lock().unwrap();
        packages.insert("Example Pkg.app".into(), Ok(true));
        packages.insert("Example Unsure.app".into(), Err(QueryError::NotImplemented));
    }
    world.bundle(System, "Example Cask.app", "com.example.cask");
    *world.fake.casks.lock().unwrap() = Ok(vec!["Example Cask.app".into()]);
    world.bundle(System, "Example Twin.app", "com.example.twin");
    world.bundle(System, "Old/Example Twin.app", "com.example.twin");
    world.bundle(System, "Safari.app", "com.apple.Safari");
    world.bundle(User, "SpiderCleaner.app", "io.spidercleaner.desktop");
    world.bundle(
        User,
        "SpiderCleaner Dev.app",
        "io.spidercleaner.desktop.dev",
    );
    world.bundle(User, "Renamed.app", "com.example.renamed");
    world.bundle(System, "Falcon.app", "com.crowdstrike.falcon.App");
    world.bundle(System, "Little Snitch.app", "at.obdev.littlesnitch");
    // A name that is SpiderCleaner's with another identifier.
    world.bundle_with(
        User,
        "Copy.app",
        &xml(&[
            ("CFBundleIdentifier", "com.example.copy"),
            ("CFBundleName", "SpiderCleaner"),
        ]),
    );

    use BlockReason::*;
    let inventory = world.adapter.inventory().unwrap();
    let mut blocked = 0;
    for app in &inventory.apps {
        if app.key.id.as_str() == "com.example.renamed" {
            assert!(app.blockers.is_empty());
            continue;
        }
        let expect = match app.key.id.as_str() {
            "com.example.store" => NeedsAdmin,
            "com.apple.Safari" => SystemComponent,
            "io.spidercleaner.desktop" | "io.spidercleaner.desktop.dev" | "com.example.copy" => {
                SelfOrRuntime
            }
            "com.crowdstrike.falcon.App" | "at.obdev.littlesnitch" => SecurityProduct,
            _ => UnsupportedSource,
        };
        assert_eq!(app.blockers, [expect], "{}", app.key.id);
        // Through the usual way.
        assert_eq!(
            world.uninstall(&app.key),
            Err(PlatformError::Blocked(expect))
        );
        // With a record that claims nothing stands in the way.
        world.adapter.preflight(&app.key).unwrap();
        assert_eq!(
            world.adapter.native_uninstall(
                &world.permit,
                &clean_record(&app.key),
                &CancelToken::new()
            ),
            Err(PlatformError::Blocked(expect)),
            "{}",
            app.key.id
        );
        assert_eq!(
            world
                .adapter
                .prepare_uninstall(&app.key, &UninstallOptions::default()),
            Err(PlatformError::Blocked(expect))
        );
        blocked += 1;
    }
    assert_eq!(blocked, 11);
    assert!(world.trash_calls().is_empty());
    assert!(world.trashed().is_empty());

    // A key that is not in the list.
    for missing in [
        user_key("com.example.nothing"),
        // The right identifier with the wrong source or scope is another application.
        key(InstallSource::AppBundle, Scope::Machine, "com.example.pkg"),
        user_key("com.example.store"),
    ] {
        assert_eq!(
            world.adapter.native_uninstall(
                &world.permit,
                &clean_record(&missing),
                &CancelToken::new()
            ),
            Err(PlatformError::NotFound)
        );
        assert_eq!(
            world
                .adapter
                .prepare_uninstall(&missing, &UninstallOptions::default()),
            Err(PlatformError::NotFound)
        );
        assert_eq!(
            world.adapter.preflight(&missing),
            Err(PlatformError::NotFound)
        );
    }
    assert!(world.trash_calls().is_empty());
}

#[test]
fn a_bundle_that_became_blocked_after_the_check_is_refused() {
    let world = World::new();
    let bundle = world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    let key = user_key("com.example.notes");
    let preflight = world.adapter.preflight(&key).unwrap();
    assert!(preflight.blockers.is_empty());
    // An App Store receipt appears.
    std::fs::create_dir(bundle.join("Contents/_MASReceipt")).unwrap();
    std::fs::write(bundle.join("Contents/_MASReceipt/receipt"), b"r").unwrap();
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &preflight.app, &CancelToken::new()),
        Err(PlatformError::Blocked(BlockReason::NeedsAdmin))
    );
    assert!(world.trash_calls().is_empty());
}

/// A real-roots permit exists only in a release build, so these two run only there: on the
/// test machines, in temporary folders.
#[cfg(not(debug_assertions))]
#[test]
fn a_permit_that_does_not_fit_the_roots_starts_nothing() {
    use spidercleaner_core::RELEASE_IDENTIFIER;
    let world = World::new();
    let bundle = world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    let key = user_key("com.example.notes");
    let preflight = world.adapter.preflight(&key).unwrap();
    let real = BuildSafety::current(RELEASE_IDENTIFIER)
        .real_roots_permit()
        .unwrap();
    assert_eq!(
        world
            .adapter
            .native_uninstall(&real, &preflight.app, &CancelToken::new()),
        Err(PlatformError::PermitMismatch)
    );
    assert!(world.trash_calls().is_empty());
    assert!(bundle.exists());
}

#[cfg(not(debug_assertions))]
#[test]
fn roots_of_two_kinds_make_no_adapter() {
    use spidercleaner_core::RELEASE_IDENTIFIER;
    let world = World::new();
    let real = BuildSafety::current(RELEASE_IDENTIFIER)
        .real_roots_permit()
        .unwrap();
    let folder = world.tmp.path().join("real");
    std::fs::create_dir(&folder).unwrap();
    let real_root = Arc::new(FsRoot::open_real(&folder, &real).unwrap());
    let sandbox = Arc::new(FsRoot::open_sandbox(&world.tmp.path().join("home")).unwrap());
    for roots in [
        MacRoots {
            home: Arc::clone(&sandbox),
            applications: Some(Arc::clone(&real_root)),
            user_applications: None,
            user_applications_unreadable: false,
        },
        MacRoots {
            home: Arc::clone(&real_root),
            applications: None,
            user_applications: Some(Arc::clone(&sandbox)),
            user_applications_unreadable: false,
        },
    ] {
        let made = MacAdapter::new(
            roots,
            RelPath::root(),
            Arc::clone(&world.fake) as Arc<dyn MacSystem>,
            Arc::clone(&world.clock) as Arc<dyn Clock>,
        );
        assert!(matches!(made, Err(PlatformError::PermitMismatch)));
    }
}

// ---- what a plain move would leave active, and copies the list does not see ----

#[test]
fn a_bundle_that_holds_a_system_extension_is_listed_and_never_moved() {
    let world = World::new();
    let wall = world.bundle(AppFolder::User, "Example Wall.app", "com.example.wall");
    std::fs::create_dir_all(
        wall.join("Contents/Library/SystemExtensions/com.example.wall.ext.systemextension"),
    )
    .unwrap();
    // An empty folder of that name counts too, and so does a link at that place.
    let empty = world.bundle(AppFolder::User, "Example Empty.app", "com.example.empty");
    std::fs::create_dir_all(empty.join("Contents/Library/SystemExtensions")).unwrap();
    let linked = world.bundle(AppFolder::User, "Example Linked.app", "com.example.linked");
    std::fs::create_dir_all(linked.join("Contents/Library")).unwrap();
    std::os::unix::fs::symlink("/nowhere", linked.join("Contents/Library/SystemExtensions"))
        .unwrap();
    // A bundle with a Library folder and no extension is offered as before.
    let plain = world.bundle(AppFolder::User, "Example Plain.app", "com.example.plain");
    std::fs::create_dir_all(plain.join("Contents/Library/LoginItems")).unwrap();

    for id in [
        "com.example.wall",
        "com.example.empty",
        "com.example.linked",
    ] {
        let key = user_key(id);
        let detail = world.adapter.detail(&key).unwrap();
        assert_eq!(detail.read_only, [ReadOnlyReason::SystemExtension], "{id}");
        assert_eq!(detail.method, None);
        assert_eq!(
            world.adapter.preflight(&key).unwrap().blockers,
            [BlockReason::UnsupportedSource]
        );
        assert_eq!(
            world
                .adapter
                .prepare_uninstall(&key, &UninstallOptions::default()),
            Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
        );
        // Whatever record is handed in: nothing is moved.
        assert_eq!(
            world
                .adapter
                .native_uninstall(&world.permit, &clean_record(&key), &CancelToken::new()),
            Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
        );
    }
    assert!(world.trash_calls().is_empty());
    assert!(wall.exists());
    let plain_detail = world
        .adapter
        .detail(&user_key("com.example.plain"))
        .unwrap();
    assert!(plain_detail.read_only.is_empty());
}

#[test]
fn a_second_copy_the_list_does_not_read_is_another_owner() {
    let world = World::new();
    world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    // A second copy two levels down: the list does not read there.
    let deep = world.bundle(
        AppFolder::System,
        "Vendor/Suite/Example Notes.app",
        "com.example.notes",
    );
    let key = user_key("com.example.notes");
    let inventory = world.adapter.inventory().unwrap();
    assert!(inventory.complete);
    assert_eq!(inventory.apps.len(), 1, "the deep copy is not listed");

    assert_eq!(world.uninstall(&key), Ok(NativeOutcome::Succeeded));
    assert!(world.adapter.inventory().unwrap().find(&key).is_none());
    assert!(deep.exists());

    let set = |answer: Result<Vec<&str>, QueryError>| {
        *world.fake.registered.lock().unwrap() =
            answer.map(|paths| paths.into_iter().map(str::to_owned).collect());
    };
    // The register names the deep copy: another owner.
    set(Ok(vec!["/Applications/Vendor/Suite/Example Notes.app"]));
    assert_eq!(world.adapter.known_elsewhere(&key), Ok(true));
    // Only the removed bundle, in the Trash of the user or of another volume: no other owner.
    set(Ok(vec![
        "/Users/someone/.Trash/Example Notes.app",
        "/Volumes/Disk/.Trashes/501/Example Notes.app",
    ]));
    assert_eq!(world.adapter.known_elsewhere(&key), Ok(false));
    // One in the Trash and one on the desktop: another owner.
    set(Ok(vec![
        "/Users/someone/.Trash/Example Notes.app",
        "/Users/someone/Desktop/Example Notes.app",
    ]));
    assert_eq!(world.adapter.known_elsewhere(&key), Ok(true));
    set(Ok(Vec::new()));
    assert_eq!(world.adapter.known_elsewhere(&key), Ok(false));
    // "Cannot say" is an error, never a no. The engine reads an error as yes.
    set(Err(QueryError::Failed("no answer".into())));
    assert!(world.adapter.known_elsewhere(&key).is_err());
    // The identifier is passed on as it is, and the question changes nothing.
    let questions = world.fake.register_questions.lock().unwrap().clone();
    assert_eq!(questions.len(), 5);
    assert!(questions.iter().all(|id| id == "com.example.notes"));
    assert_eq!(world.trash_calls().len(), 1);
}

/// The names of the bundles the receipts were asked about, in the order of the questions.
fn package_questions(world: &World) -> Vec<String> {
    world
        .fake
        .package_questions
        .lock()
        .unwrap()
        .iter()
        .map(|place| place.path.file_name().unwrap().to_owned())
        .collect()
}

#[test]
fn the_receipts_are_asked_once_per_bundle_and_again_only_for_the_one_acted_on() {
    use AppFolder::{System, User};
    let world = World::new();
    world.bundle(System, "Example Notes.app", "com.example.notes");
    world.bundle(User, "Example Tides.app", "com.example.tides");
    world.bundle(System, "Utilities/Example Ruler.app", "com.example.ruler");
    world.bundle(System, "Example Pkg.app", "com.example.pkg");
    world
        .fake
        .packages
        .lock()
        .unwrap()
        .insert("Example Pkg.app".into(), Ok(true));
    let offered = |inventory: &Inventory| {
        inventory
            .apps
            .iter()
            .filter(|app| app.blockers.is_empty())
            .count()
    };

    // The first reading asks for every bundle that would otherwise be offered.
    let first = world.adapter.inventory().unwrap();
    assert_eq!(offered(&first), 3);
    assert_eq!(package_questions(&world).len(), 4);
    // Further readings of the whole list ask nothing, and say the same. A cleanup takes a
    // new list before every single move.
    for _ in 0..12 {
        let again = world.adapter.inventory().unwrap();
        assert_eq!(again.apps, first.apps);
    }
    assert_eq!(
        package_questions(&world).len(),
        4,
        "a kept answer was asked again"
    );
    // A yes is kept like a no: the key stays the one of a package.
    assert!(
        first
            .find(&key(
                InstallSource::PkgReceipt,
                Scope::Machine,
                "com.example.pkg"
            ))
            .is_some()
    );

    // Showing one application, and each step of its uninstall, asks anew for that one only.
    let notes = machine_key("com.example.notes");
    world.adapter.detail(&notes).unwrap();
    world.adapter.preflight(&notes).unwrap();
    world
        .adapter
        .prepare_uninstall(&notes, &UninstallOptions::default())
        .unwrap();
    assert_eq!(
        package_questions(&world)[4..],
        ["Example Notes.app"; 3],
        "only the one application is asked about again"
    );
    assert_eq!(world.uninstall(&notes), Ok(NativeOutcome::Succeeded));
    // The preflight and the uninstall itself.
    assert_eq!(package_questions(&world)[7..], ["Example Notes.app"; 2]);

    // A bundle that was replaced is another object: its kept answer is not used.
    let tides = world.path(User, "Example Tides.app");
    std::fs::rename(&tides, world.path(User, "Old Tides.app-away")).unwrap();
    world.bundle(User, "Example Tides.app", "com.example.tides");
    world.adapter.inventory().unwrap();
    assert_eq!(package_questions(&world)[9..], ["Example Tides.app"]);
    // A new bundle is asked about once.
    world.bundle(User, "Example Kite.app", "com.example.kite");
    world.adapter.inventory().unwrap();
    world.adapter.inventory().unwrap();
    assert_eq!(package_questions(&world)[10..], ["Example Kite.app"]);
}

#[test]
fn a_kept_answer_that_went_out_of_date_is_corrected_before_an_uninstall() {
    let world = World::new();
    let bundle = world.bundle(AppFolder::System, "Example Notes.app", "com.example.notes");
    let notes = machine_key("com.example.notes");
    assert!(world.adapter.inventory().unwrap().find(&notes).is_some());
    world.adapter.preflight(&notes).unwrap();
    // A package now names the bundle. The list still holds the older answer.
    world
        .fake
        .packages
        .lock()
        .unwrap()
        .insert("Example Notes.app".into(), Ok(true));
    // The uninstall asks anew and finds no application with the key it was given.
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &clean_record(&notes), &CancelToken::new()),
        Err(PlatformError::NotFound)
    );
    assert_eq!(
        world
            .adapter
            .prepare_uninstall(&notes, &UninstallOptions::default()),
        Err(PlatformError::NotFound)
    );
    assert!(world.trash_calls().is_empty());
    assert!(bundle.join("Contents/Info.plist").is_file());
    // The next list has the new answer without asking again.
    let asked = package_questions(&world).len();
    let inventory = world.adapter.inventory().unwrap();
    let as_package = key(
        InstallSource::PkgReceipt,
        Scope::Machine,
        "com.example.notes",
    );
    assert_eq!(
        inventory.find(&as_package).unwrap().blockers,
        [BlockReason::UnsupportedSource]
    );
    assert_eq!(package_questions(&world).len(), asked);
}

#[test]
fn a_question_to_the_receipts_that_fails_blocks_and_never_changes_the_key() {
    let world = World::new();
    let bundle = world.bundle(AppFolder::System, "Example Notes.app", "com.example.notes");
    let notes = machine_key("com.example.notes");
    let set = |answer: Result<bool, QueryError>| {
        world
            .fake
            .packages
            .lock()
            .unwrap()
            .insert("Example Notes.app".into(), answer);
    };
    // The window holds the key of an offered application.
    let first = world.adapter.inventory().unwrap();
    assert!(first.find(&notes).unwrap().blockers.is_empty());

    // Now `pkgutil` fails or takes too long, for this one application.
    set(Err(QueryError::Failed(
        "pkgutil ended with TimedOut".into(),
    )));
    // The application is still found under the same key, and it is blocked.
    let detail = world.adapter.detail(&notes).unwrap();
    assert_eq!(detail.key, notes);
    assert_eq!(detail.read_only, [ReadOnlyReason::InstalledByPackage]);
    assert_eq!(detail.method, None);
    let preflight = world.adapter.preflight(&notes).unwrap();
    assert_eq!(preflight.app.key, notes);
    assert_eq!(preflight.blockers, [BlockReason::UnsupportedSource]);
    assert_eq!(
        world
            .adapter
            .prepare_uninstall(&notes, &UninstallOptions::default()),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert_eq!(
        world.uninstall(&notes),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    let inventory = world.adapter.inventory().unwrap();
    assert_eq!(inventory.apps.len(), 1);
    assert_eq!(inventory.apps[0].key, notes, "the key changed");
    assert_eq!(inventory.apps[0].blockers, [BlockReason::UnsupportedSource]);
    assert!(world.trash_calls().is_empty());
    assert!(bundle.join("Contents/Info.plist").is_file());

    // An error is not kept: every reading asks again until there is a clear answer.
    let asked = package_questions(&world).len();
    world.adapter.inventory().unwrap();
    assert_eq!(package_questions(&world).len(), asked + 1);
    set(Ok(false));
    let healed = world.adapter.inventory().unwrap();
    assert!(healed.find(&notes).unwrap().blockers.is_empty());
    assert_eq!(world.uninstall(&notes), Ok(NativeOutcome::Succeeded));
}

// ---- The icon ----

/// Two by two pixels: red, green, blue and one that lets everything through.
const FOUR_PIXELS: [u8; 16] = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 0, 0, 0, 0];

/// Pixels that no PNG makes small: a picture of them is above the limit for one icon.
fn noise(side: u32) -> Vec<u8> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    (0..side * side * 4)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()[0]
        })
        .collect()
}

#[test]
fn the_icon_of_a_listed_application_is_a_png_of_the_systems_pixels() {
    let w = World::new();
    w.bundle(AppFolder::User, "Tools/Notes.app", "com.example.notes");
    w.set_icon(128, 2, 2, FOUR_PIXELS.to_vec());
    let key = user_key("com.example.notes");
    w.adapter.inventory().unwrap();

    let icon = w.adapter.icon(&key).unwrap().expect("an icon");
    assert_eq!(Some(&icon), AppIcon::from_rgba(2, 2, &FOUR_PIXELS).as_ref());
    assert_eq!(AppIcon::from_bytes(icon.bytes().to_vec()), Some(icon));
    // Asked once, for the place the list found and for 128 pixels.
    let place = BundlePlace {
        folder: AppFolder::User,
        path: RelPath::parse("Tools/Notes.app").unwrap(),
    };
    assert_eq!(w.icon_questions(), [(place, 128)]);
    // A read: nothing was moved and nothing was asked of `pkgutil` again.
    assert!(w.trash_calls().is_empty());
    assert!(w.path(AppFolder::User, "Tools/Notes.app").is_dir());
}

#[test]
fn an_icon_does_not_read_the_folders_again() {
    let w = World::new();
    let bundle = w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    w.set_icon(128, 2, 2, FOUR_PIXELS.to_vec());
    let key = user_key("com.example.notes");
    let listed = w.adapter.inventory().unwrap();
    let questions = w.fake.package_questions.lock().unwrap().len();

    // The bundle is gone from the disk, and the memory still has its place: the system is
    // asked, and what it answers is taken. The list was not read again for it.
    std::fs::remove_dir_all(&bundle).unwrap();
    assert!(w.adapter.icon(&key).unwrap().is_some());
    assert_eq!(w.fake.package_questions.lock().unwrap().len(), questions);
    assert_eq!(
        w.adapter.inventory().unwrap().generation,
        listed.generation + 1
    );
}

#[test]
fn an_application_that_is_not_in_the_memory_has_no_icon() {
    let w = World::new();
    w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    w.set_icon(128, 2, 2, FOUR_PIXELS.to_vec());
    let key = user_key("com.example.notes");
    // Before the first list nothing is known.
    assert_eq!(w.adapter.icon(&key), Ok(None));
    // `detail` and `preflight` read the folders and do not fill the memory.
    w.adapter.detail(&key).unwrap();
    w.adapter.preflight(&key).unwrap();
    assert_eq!(w.adapter.icon(&key), Ok(None));
    w.adapter.inventory().unwrap();
    // Another key: the same identifier in the other folder, and an unknown one.
    assert_eq!(w.adapter.icon(&machine_key("com.example.notes")), Ok(None));
    assert_eq!(w.adapter.icon(&user_key("com.example.other")), Ok(None));
    // The system was never asked for any of them.
    assert!(w.icon_questions().is_empty());
    assert!(w.adapter.icon(&key).unwrap().is_some());
}

#[test]
fn a_system_without_a_picture_gives_no_icon() {
    let w = World::new();
    w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    let key = user_key("com.example.notes");
    w.adapter.inventory().unwrap();
    assert_eq!(w.adapter.icon(&key), Ok(None));
    // Asked once. "No picture" is not asked again in a smaller size.
    assert_eq!(w.icon_questions().len(), 1);
}

#[test]
fn a_new_list_forgets_an_application_that_is_gone() {
    let w = World::new();
    let notes = w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    w.bundle(AppFolder::System, "Paint.app", "com.example.paint");
    w.set_icon(128, 2, 2, FOUR_PIXELS.to_vec());
    let (notes_key, paint_key) = (
        user_key("com.example.notes"),
        machine_key("com.example.paint"),
    );
    w.adapter.inventory().unwrap();
    assert!(w.adapter.icon(&notes_key).unwrap().is_some());
    assert!(w.adapter.icon(&paint_key).unwrap().is_some());

    std::fs::remove_dir_all(&notes).unwrap();
    w.bundle(AppFolder::User, "Draw.app", "com.example.draw");
    w.adapter.inventory().unwrap();
    let asked = w.icon_questions().len();
    assert_eq!(w.adapter.icon(&notes_key), Ok(None));
    assert_eq!(w.icon_questions().len(), asked);
    assert!(w.adapter.icon(&paint_key).unwrap().is_some());
    assert!(
        w.adapter
            .icon(&user_key("com.example.draw"))
            .unwrap()
            .is_some()
    );
}

#[test]
fn a_moved_bundle_gets_its_icon_from_the_new_place_after_a_new_list() {
    let w = World::new();
    let old = w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    w.set_icon(128, 2, 2, FOUR_PIXELS.to_vec());
    let key = user_key("com.example.notes");
    w.adapter.inventory().unwrap();
    std::fs::create_dir(w.path(AppFolder::User, "Tools")).unwrap();
    std::fs::rename(&old, w.path(AppFolder::User, "Tools/Notes.app")).unwrap();
    w.adapter.inventory().unwrap();
    w.adapter.icon(&key).unwrap();
    let (place, _) = w.icon_questions().pop().unwrap();
    assert_eq!(place.path, RelPath::parse("Tools/Notes.app").unwrap());
}

#[test]
fn a_picture_that_is_too_large_is_asked_for_in_a_smaller_size() {
    let w = World::new();
    w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    let key = user_key("com.example.notes");
    w.adapter.inventory().unwrap();

    // 1025 pixels are above the longest side, and noise of 512 pixels is above 256 KiB.
    w.set_icon(128, 1025, 1025, Vec::new());
    w.set_icon(64, 512, 512, noise(512));
    w.set_icon(32, 2, 2, FOUR_PIXELS.to_vec());
    let icon = w.adapter.icon(&key).unwrap();
    assert_eq!(icon, AppIcon::from_rgba(2, 2, &FOUR_PIXELS));
    let sizes: Vec<u32> = w.icon_questions().iter().map(|(_, size)| *size).collect();
    assert_eq!(sizes, [128, 64, 32]);

    // Nothing fits: no icon, and no fourth question.
    w.set_icon(32, 512, 512, noise(512));
    assert_eq!(w.adapter.icon(&key), Ok(None));
    assert_eq!(w.icon_questions().len(), 6);

    // The system has only one size and answers with it again: it is not asked a third time.
    w.set_icon(128, 512, 512, noise(512));
    assert_eq!(w.adapter.icon(&key), Ok(None));
    assert_eq!(w.icon_questions().len(), 8);

    // Pixels that do not fit the size they come with are no picture.
    for pixels in [128, 64, 32] {
        w.set_icon(pixels, 2, 2, vec![0; 15]);
    }
    assert_eq!(w.adapter.icon(&key), Ok(None));
}

// ---- The size ----

fn sized(bytes: u64) -> Result<Option<AppSize>, PlatformError> {
    Ok(Some(AppSize {
        bytes,
        complete: true,
    }))
}

#[test]
fn the_size_of_a_listed_application_is_the_sum_of_its_files() {
    let w = World::new();
    let bundle = w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    let plist = std::fs::metadata(bundle.join("Contents/Info.plist"))
        .unwrap()
        .len();
    std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
    std::fs::create_dir_all(bundle.join("Contents/Resources/en.lproj")).unwrap();
    std::fs::write(bundle.join("Contents/MacOS/Notes"), vec![7; 5000]).unwrap();
    std::fs::write(
        bundle.join("Contents/Resources/en.lproj/a.strings"),
        [1; 123],
    )
    .unwrap();
    std::fs::write(bundle.join("Contents/Resources/empty"), []).unwrap();
    let key = user_key("com.example.notes");
    w.adapter.inventory().unwrap();
    assert_eq!(w.adapter.size(&key), sized(plist + 5000 + 123));
    // One level down, and in the other folder, the same way.
    let paint = w.bundle(AppFolder::System, "Tools/Paint.app", "com.example.paint");
    let paint_plist = std::fs::metadata(paint.join("Contents/Info.plist"))
        .unwrap()
        .len();
    std::fs::write(paint.join("Contents/data"), [0; 77]).unwrap();
    w.adapter.inventory().unwrap();
    assert_eq!(
        w.adapter.size(&machine_key("com.example.paint")),
        sized(paint_plist + 77)
    );
    assert_eq!(w.adapter.size(&key), sized(plist + 5000 + 123));
    // A read only: nothing was asked of the system, nothing was moved, the list is the same.
    assert!(w.icon_questions().is_empty());
    assert!(w.trash_calls().is_empty());
    assert!(bundle.join("Contents/MacOS/Notes").exists());
}

#[test]
fn a_link_in_a_bundle_adds_nothing_to_its_size() {
    let w = World::new();
    let bundle = w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    let plist = std::fs::metadata(bundle.join("Contents/Info.plist"))
        .unwrap()
        .len();
    // A large file and a folder outside the bundle, and links to both inside it.
    let outside = w.tmp.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("large"), vec![0; 1_000_000]).unwrap();
    std::os::unix::fs::symlink(outside.join("large"), bundle.join("Contents/large")).unwrap();
    std::os::unix::fs::symlink(&outside, bundle.join("Contents/Frameworks")).unwrap();
    // A link that points back into the bundle makes no loop either.
    std::os::unix::fs::symlink(&bundle, bundle.join("Contents/again")).unwrap();
    let key = user_key("com.example.notes");
    w.adapter.inventory().unwrap();
    assert_eq!(w.adapter.size(&key), sized(plist));
}

#[test]
fn an_application_that_is_not_in_the_memory_has_no_size() {
    let w = World::new();
    w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    let key = user_key("com.example.notes");
    // No list was read yet: the bundle is there, the adapter does not go and look for it.
    assert_eq!(w.adapter.size(&key), Ok(None));
    // A check of the one application is no whole list.
    w.adapter.preflight(&key).unwrap();
    assert_eq!(w.adapter.size(&key), Ok(None));
    w.adapter.inventory().unwrap();
    assert_eq!(w.adapter.size(&machine_key("com.example.notes")), Ok(None));
    assert_eq!(w.adapter.size(&user_key("com.example.other")), Ok(None));
    assert!(w.adapter.size(&key).unwrap().is_some());
}

#[test]
fn a_bundle_that_went_away_after_the_list_has_no_size() {
    let w = World::new();
    let notes = w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    let paint = w.bundle(AppFolder::User, "Paint.app", "com.example.paint");
    let draw = w.bundle(AppFolder::User, "Draw.app", "com.example.draw");
    let (notes_key, paint_key, draw_key) = (
        user_key("com.example.notes"),
        user_key("com.example.paint"),
        user_key("com.example.draw"),
    );
    w.adapter.inventory().unwrap();
    // Removed.
    std::fs::remove_dir_all(&notes).unwrap();
    assert_eq!(w.adapter.size(&notes_key), Ok(None));
    // Replaced by a link to a folder with a file: the link is not followed.
    let elsewhere = w.tmp.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("large"), vec![0; 4096]).unwrap();
    std::fs::remove_dir_all(&paint).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &paint).unwrap();
    assert_eq!(w.adapter.size(&paint_key), Ok(None));
    // The others are not touched by that.
    assert!(w.adapter.size(&draw_key).unwrap().is_some());
    assert!(draw.join("Contents/Info.plist").exists());
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 1);
}

#[test]
fn the_size_follows_a_new_list() {
    let w = World::new();
    let old = w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    let paint = w.bundle(AppFolder::System, "Paint.app", "com.example.paint");
    let (notes_key, paint_key) = (
        user_key("com.example.notes"),
        machine_key("com.example.paint"),
    );
    w.adapter.inventory().unwrap();
    let notes_size = w.adapter.size(&notes_key).unwrap().expect("a size");
    // Moved one level down: the old place is empty until a new list is read.
    std::fs::create_dir(w.path(AppFolder::User, "Tools")).unwrap();
    let new = w.path(AppFolder::User, "Tools/Notes.app");
    std::fs::rename(&old, &new).unwrap();
    assert_eq!(w.adapter.size(&notes_key), Ok(None));
    std::fs::write(new.join("Contents/more"), [0; 10]).unwrap();
    w.adapter.inventory().unwrap();
    assert_eq!(
        w.adapter.size(&notes_key),
        sized(notes_size.bytes + 10),
        "from the new place"
    );
    // Gone at the next list: forgotten. One that came is known.
    std::fs::remove_dir_all(&paint).unwrap();
    w.bundle(AppFolder::User, "Draw.app", "com.example.draw");
    w.adapter.inventory().unwrap();
    assert_eq!(w.adapter.size(&paint_key), Ok(None));
    assert!(
        w.adapter
            .size(&user_key("com.example.draw"))
            .unwrap()
            .is_some()
    );
}

#[test]
fn a_bundle_over_the_limits_of_a_walk_has_a_size_that_is_not_complete() {
    let w = World::new();
    let bundle = w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    let plist = std::fs::metadata(bundle.join("Contents/Info.plist"))
        .unwrap()
        .len();
    for n in 0..20 {
        std::fs::write(bundle.join(format!("Contents/file-{n}")), [0; 100]).unwrap();
    }
    let key = user_key("com.example.notes");
    w.adapter.inventory().unwrap();
    // The limits every size is read with: all of it.
    assert_eq!(w.adapter.size(&key), sized(plist + 2000));
    assert_eq!(
        w.adapter.measure(&key, TreeLimits::default()),
        w.adapter.size(&key).unwrap()
    );
    // Fewer entries than the bundle has: what was counted, and "not complete".
    let small = TreeLimits {
        max_entries: 5,
        max_depth: 64,
    };
    let part = w.adapter.measure(&key, small).expect("a size");
    assert!(!part.complete);
    assert!(part.bytes < plist + 2000, "{}", part.bytes);
    // Fewer levels: `Contents` is counted, what lies in it is not.
    let flat = TreeLimits {
        max_entries: 1000,
        max_depth: 1,
    };
    assert_eq!(
        w.adapter.measure(&key, flat),
        Some(AppSize {
            bytes: 0,
            complete: false
        })
    );
}

#[test]
fn a_size_is_read_while_the_adapter_answers_other_questions() {
    // Sizes asked from several threads, with lists read in between: every answer is the same
    // and nothing waits for ever. (That no lock is held during the walk is seen in the code,
    // not here.)
    let w = World::new();
    let bundle = w.bundle(AppFolder::User, "Notes.app", "com.example.notes");
    for n in 0..50 {
        std::fs::write(bundle.join(format!("Contents/file-{n}")), [0; 10]).unwrap();
    }
    let key = user_key("com.example.notes");
    w.adapter.inventory().unwrap();
    let expected = w.adapter.size(&key);
    assert!(expected.as_ref().unwrap().is_some());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..20 {
                    assert_eq!(w.adapter.size(&key), expected);
                    w.adapter.inventory().unwrap();
                }
            });
        }
    });
}

/// The day the system names for a bundle is carried into its record, for showing only.
#[test]
fn the_day_a_bundle_was_added_is_in_its_record_or_not_known() {
    let world = World::new();
    world.bundle(AppFolder::User, "Example Notes.app", "com.example.notes");
    world.bundle(AppFolder::User, "Example Mail.app", "com.example.mail");
    world.bundle(AppFolder::User, "Example Old.app", "com.example.old");
    {
        let mut added = world.fake.added.lock().unwrap();
        added.insert("Example Notes.app".to_owned(), 1_798_100_000_000);
        // Before 1980: no date.
        added.insert("Example Old.app".to_owned(), 5);
    }
    let inventory = world.adapter.inventory().unwrap();
    let installed = |id: &str| inventory.find(&user_key(id)).unwrap().installed;
    assert_eq!(
        installed("com.example.notes"),
        InstalledWhen::at_ms(1_798_100_000_000)
    );
    assert!(installed("com.example.notes").is_some());
    assert_eq!(installed("com.example.mail"), None);
    assert_eq!(installed("com.example.old"), None);
    // A date changes nothing else about the row: all three are offered alike.
    for id in ["com.example.notes", "com.example.mail", "com.example.old"] {
        assert!(inventory.find(&user_key(id)).unwrap().blockers.is_empty());
    }
}
