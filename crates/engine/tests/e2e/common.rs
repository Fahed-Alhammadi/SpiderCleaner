//! What the tests share: a sandbox with a made-up system, a clock that is set by hand, and
//! short ways through the flows.

use spidercleaner_core::{
    AppId, AppKey, BuildSafety, CancelToken, Candidate, Clock, DEV_IDENTIFIER, IdSource,
    InstallSource, ItemId, LeftoverScan, MutationPermit, PlaceId, Plan, Platform, RelPath, Scope,
    VerifiedRemoval,
};
use spidercleaner_engine::{
    Engine, EngineConfig, EngineFailpoints, EnginePoint, EnginePorts, FailPoint, Failpoints,
    InjectedCrash, Summary, UninstallSummary,
};
use spidercleaner_fsops::FsError;
use spidercleaner_platform::{AppSpec, Fixture, FixtureBuilder, PlatformAdapter};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tempfile::TempDir;

pub const NOTES: &str = "com.example.notes";
pub const PAINT: &str = "com.example.paint";
pub const START_MS: u64 = 1_700_000_000_000;

pub struct TestClock(AtomicU64);

impl TestClock {
    pub fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now_unix_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// A clock that stands still.
pub struct TestClockAt(pub u64);

impl Clock for TestClockAt {
    fn now_unix_ms(&self) -> u64 {
        self.0
    }
}

/// IDs that count up. One counter for the whole test binary, so an engine that is opened
/// again never gives an ID a second time.
pub struct CountingIds;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl IdSource for CountingIds {
    fn next_u128(&self) -> u128 {
        u128::from(NEXT_ID.fetch_add(1, Ordering::SeqCst))
    }
}

/// Plays a crash the first time the named point is passed.
pub struct CrashAt<P> {
    point: P,
    fired: AtomicBool,
}

impl<P> CrashAt<P> {
    pub fn new(point: P) -> Arc<Self> {
        Arc::new(Self {
            point,
            fired: AtomicBool::new(false),
        })
    }

    pub fn fired(&self) -> bool {
        self.fired.load(Ordering::SeqCst)
    }
}

impl Failpoints for CrashAt<FailPoint> {
    fn hit(&self, point: FailPoint) -> Result<(), InjectedCrash> {
        if point == self.point && !self.fired.swap(true, Ordering::SeqCst) {
            return Err(InjectedCrash);
        }
        Ok(())
    }
}

impl EngineFailpoints for CrashAt<EnginePoint> {
    fn hit(&self, point: EnginePoint) -> Result<(), InjectedCrash> {
        if point == self.point && !self.fired.swap(true, Ordering::SeqCst) {
            return Err(InjectedCrash);
        }
        Ok(())
    }
}

/// Whether a row of the place table is one of macOS. The made-up system of most tests is.
pub fn is_mac_place(place: spidercleaner_core::PlaceId) -> bool {
    spidercleaner_core::exact_id::place(place).platform == spidercleaner_core::Platform::Macos
}

pub fn permit() -> MutationPermit {
    BuildSafety::current(DEV_IDENTIFIER).sandbox_permit()
}

pub fn key(source: InstallSource, id: &str) -> AppKey {
    AppKey {
        source,
        scope: Scope::CurrentUser,
        id: AppId::new(id).unwrap(),
    }
}

pub fn mac(id: &str) -> AppKey {
    key(InstallSource::AppBundle, id)
}

pub fn rel(text: &str) -> RelPath {
    RelPath::parse(text).unwrap()
}

/// A macOS application with a leftover in every place of the table.
pub fn mac_app(id: &str, name: &str) -> AppSpec {
    AppSpec::new(InstallSource::AppBundle, id, name)
        .version("1.0")
        .standard_leftovers()
}

/// A macOS system with two applications that both left something in every place.
pub fn two_mac_apps() -> FixtureBuilder {
    FixtureBuilder::new(Platform::Macos)
        .app(mac_app(NOTES, "Notes"))
        .app(mac_app(PAINT, "Paint"))
}

pub struct World {
    pub fixture: Fixture,
    pub clock: Arc<TestClock>,
    /// The last field, so that it is dropped last: Windows removes a folder only when no
    /// handle below it is open any more, and the removal of a temporary folder fails silently.
    pub tmp: TempDir,
}

/// `<temp>/root` becomes the sandbox. `<temp>/outside` lies next to it and must stay as it is.
pub fn world(builder: FixtureBuilder) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("root");
    fs::create_dir(&dir).unwrap();
    let outside = tmp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), b"do not touch").unwrap();
    let fixture = builder.build(&dir, &permit()).unwrap();
    World {
        tmp,
        fixture,
        clock: Arc::new(TestClock(AtomicU64::new(START_MS))),
    }
}

impl World {
    pub fn dir(&self) -> PathBuf {
        self.tmp.path().join("root")
    }

    pub fn outside(&self) -> PathBuf {
        self.tmp.path().join("outside")
    }

    /// The real path of something below the sandbox root. For the test's own looks and changes.
    pub fn path(&self, rel: &RelPath) -> PathBuf {
        let mut path = self.dir();
        path.extend(rel.components());
        path
    }

    pub fn ports(&self) -> EnginePorts {
        EnginePorts {
            clock: self.clock.clone(),
            ids: Arc::new(CountingIds),
            ..EnginePorts::system()
        }
    }

    pub fn adapter(&self) -> Arc<dyn PlatformAdapter> {
        Arc::new(self.fixture.adapter().unwrap())
    }

    /// A new engine on the fixture's data folder, with a new adapter.
    pub fn engine(&self) -> Engine {
        self.engine_with(self.ports())
    }

    pub fn engine_with(&self, ports: EnginePorts) -> Engine {
        let config = EngineConfig::new(self.fixture.data_dir().clone());
        Engine::open(config, self.adapter(), permit(), ports).unwrap()
    }

    pub fn exists(&self, path: &RelPath) -> bool {
        match self.fixture.root().stat(path) {
            Ok(_) => true,
            Err(FsError::NotFound) => false,
            Err(e) => panic!("{path}: {e}"),
        }
    }

    pub fn leftover(&self, place: PlaceId, id: &str) -> RelPath {
        self.fixture
            .leftover_path(place, &AppId::new(id).unwrap())
            .unwrap()
    }

    pub fn outside_is_untouched(&self) {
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

    /// The item folders in the recovery folder, by name.
    pub fn item_folders(&self) -> Vec<String> {
        let items = self
            .path(&self.fixture.data_dir().join("recovery").unwrap())
            .join("items");
        let mut names: Vec<String> = match fs::read_dir(items) {
            Ok(entries) => entries
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect(),
            Err(_) => Vec::new(),
        };
        names.sort();
        names
    }
}

pub fn no_cancel() -> CancelToken {
    CancelToken::new()
}

/// Plans and runs the uninstall of one application.
pub fn uninstall(engine: &Engine, app: &AppKey) -> UninstallSummary {
    let plan = engine.plan_uninstall(app).unwrap();
    engine
        .run_uninstall(plan.body().id, plan.digest(), &no_cancel())
        .unwrap()
}

/// Uninstalls and returns the proof. Fails the test when there is none.
pub fn removed(engine: &Engine, app: &AppKey) -> VerifiedRemoval {
    let summary = uninstall(engine, app);
    summary
        .removal
        .unwrap_or_else(|| panic!("not removed: {:?}", summary.reason))
}

pub fn selectable(scan: &LeftoverScan) -> Vec<&Candidate> {
    scan.candidates.iter().filter(|c| c.selectable()).collect()
}

/// A cleanup plan for every candidate that may be chosen.
pub fn plan_all(engine: &Engine, scan: &LeftoverScan) -> Plan {
    let chosen: Vec<_> = selectable(scan).iter().map(|c| c.id).collect();
    engine.plan_cleanup(scan.id, &chosen).unwrap()
}

pub fn apply(engine: &Engine, plan: &Plan) -> Summary {
    engine
        .apply(plan.body().id, plan.digest(), &no_cancel())
        .unwrap()
}

/// Uninstalls `app` and moves everything that may be chosen into the recovery folder.
pub fn clean(engine: &Engine, app: &AppKey) -> (LeftoverScan, Summary) {
    let removal = removed(engine, app);
    let scan = engine.scan_leftovers(&removal).unwrap();
    let plan = plan_all(engine, &scan);
    let summary = apply(engine, &plan);
    (scan, summary)
}

pub fn item_ids(engine: &Engine) -> Vec<ItemId> {
    engine
        .recovery_items()
        .unwrap()
        .iter()
        .map(|item| item.item)
        .collect()
}

/// The index in the database says what the journal says.
pub fn index_matches_journal(engine: &Engine) {
    let mut journal: Vec<_> = engine
        .recovery_items()
        .unwrap()
        .into_iter()
        .map(|item| (item.item, item.state.as_str().to_owned(), item.original))
        .collect();
    journal.sort();
    let mut index: Vec<_> = engine
        .recovery_index()
        .unwrap()
        .into_iter()
        .map(|row| (row.item, row.state, row.original))
        .collect();
    index.sort();
    assert_eq!(index, journal);
}
