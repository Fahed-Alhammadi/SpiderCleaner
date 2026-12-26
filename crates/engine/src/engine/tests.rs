//! The second check of the exact-identifier rule. From outside it cannot be reached: the engine
//! plans only from a scan it made, and runs only a plan it stored. These tests put a wrong path
//! into the engine's own copy of a scan and into a stored plan, as a mistake elsewhere in the
//! engine would, and look at what stops it.
//!
//! Everything happens in a temporary folder made by the test.

use super::*;
use crate::EnginePorts;
use spidercleaner_core::{
    AppId, BuildSafety, Category, Classification, DEV_IDENTIFIER, InstallSource, PlaceId, Platform,
    Scope,
};
use spidercleaner_platform::{AppSpec, Fixture, FixtureBuilder};
use std::fs;
use tempfile::TempDir;

const NOTES: &str = "com.example.notes";
const PAINT: &str = "com.example.paint";

fn permit() -> MutationPermit {
    BuildSafety::current(DEV_IDENTIFIER).sandbox_permit()
}

fn notes() -> AppKey {
    AppKey {
        source: InstallSource::AppBundle,
        scope: Scope::CurrentUser,
        id: AppId::new(NOTES).unwrap(),
    }
}

/// Two applications with a leftover in every place. Notes is uninstalled and scanned.
fn scanned() -> (TempDir, Fixture, Engine, LeftoverScan) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("root");
    fs::create_dir(&dir).unwrap();
    let app = |id: &str, name: &str| {
        AppSpec::new(InstallSource::AppBundle, id, name)
            .version("1.0")
            .standard_leftovers()
    };
    let fixture = FixtureBuilder::new(Platform::Macos)
        .app(app(NOTES, "Notes"))
        .app(app(PAINT, "Paint"))
        .build(&dir, &permit())
        .unwrap();
    fs::create_dir(dir.join("home/Documents")).unwrap();
    fs::write(dir.join("home/Documents/thesis.txt"), b"years of work").unwrap();
    let adapter: Arc<dyn PlatformAdapter> = Arc::new(fixture.adapter().unwrap());
    let config = EngineConfig::new(fixture.data_dir().clone());
    let engine = Engine::open(config, adapter, permit(), EnginePorts::system()).unwrap();
    let plan = engine.plan_uninstall(&notes()).unwrap();
    let removal = engine
        .run_uninstall(plan.body().id, plan.digest(), &CancelToken::new())
        .unwrap()
        .removal
        .unwrap();
    let scan = engine.scan_leftovers(&removal).unwrap();
    (tmp, fixture, engine, scan)
}

fn leftover(fixture: &Fixture, place: PlaceId, id: &str) -> RelPath {
    fixture
        .leftover_path(place, &AppId::new(id).unwrap())
        .unwrap()
}

/// Paint's cache (Paint is installed), a folder of the user, and a place of Notes itself that
/// belongs to another row of the table.
fn wrong_paths(fixture: &Fixture) -> Vec<RelPath> {
    vec![
        leftover(fixture, PlaceId::MacCaches, PAINT),
        RelPath::parse("home/Documents").unwrap(),
        leftover(fixture, PlaceId::MacLogs, NOTES),
    ]
}

#[test]
fn a_kept_scan_with_a_wrong_path_gets_no_plan() {
    let (_tmp, fixture, engine, scan) = scanned();
    let cache_path = leftover(&fixture, PlaceId::MacCaches, NOTES);
    let cache = scan.candidates.iter().find(|c| c.path == cache_path);
    let cache_id = cache.unwrap().id;
    for wrong in wrong_paths(&fixture) {
        {
            let mut kept = engine.scans.lock().unwrap();
            let candidate = kept
                .iter_mut()
                .find(|kept| kept.id == scan.id)
                .unwrap()
                .candidates
                .iter_mut()
                .find(|c| c.id == cache_id)
                .unwrap();
            candidate.path = wrong.clone();
            candidate.fingerprint = Some(engine.root.fingerprint(&wrong, engine.limits).unwrap());
            // Class, kind, category and fingerprint are all in order.
            assert!(candidate.selectable(), "{wrong}");
        }
        assert_eq!(
            engine.plan_cleanup(scan.id, &[cache_id]),
            Err(EngineError::NotSelectable),
            "{wrong}"
        );
    }
}

#[test]
fn a_stored_plan_with_a_wrong_path_moves_nothing() {
    let (_tmp, fixture, engine, scan) = scanned();
    let cleanup = |path: &RelPath| {
        let action = PlanAction::Quarantine {
            item: ItemId::from_u128(engine.new_id()),
            path: path.clone(),
            category: Category::Cache,
            class: Classification::VerifiedTransient,
            expect: engine.root.fingerprint(path, engine.limits).unwrap(),
        };
        let plan = engine
            .seal(
                PlanKind::Cleanup,
                Some(scan.app.clone()),
                None,
                vec![action],
            )
            .unwrap();
        engine
            .apply(plan.body().id, plan.digest(), &CancelToken::new())
            .unwrap()
    };
    for wrong in wrong_paths(&fixture) {
        let summary = cleanup(&wrong);
        assert_eq!(summary.outcome, JobOutcome::Skipped, "{wrong}");
        assert_eq!(summary.actions[0].result, ActionOutcome::Skipped);
        assert_eq!(
            summary.actions[0].reason,
            Some(Reason::Skip(SkipReason::Unsupported)),
            "{wrong}"
        );
        assert!(engine.root.stat(&wrong).is_ok(), "{wrong}");
    }
    assert!(engine.recovery_items().unwrap().is_empty());
    assert_eq!(
        fs::read(
            engine
                .root
                .display_path(&RelPath::parse("home/Documents/thesis.txt").unwrap())
        )
        .unwrap(),
        b"years of work"
    );

    // The one path the table gives for Notes's cache is moved.
    let right = leftover(&fixture, PlaceId::MacCaches, NOTES);
    let summary = cleanup(&right);
    assert_eq!(summary.outcome, JobOutcome::Completed);
    assert_eq!(engine.recovery_items().unwrap().len(), 1);
}

// ---- the reserve and the lock ----
//
// The reserve belongs to every engine on the data folder. Only the one that holds the lock may
// give it back. A full disk is played here: the database answers "full" as often as the test
// says.

fn reserve_size(engine: &Engine) -> Option<u64> {
    let path = engine
        .recovery_dir
        .join(spidercleaner_recovery::RESERVE_FILE)
        .unwrap();
    match engine.root.stat(&path) {
        Ok(stat) => Some(stat.size),
        Err(FsError::NotFound) => None,
        Err(e) => panic!("{e}"),
    }
}

/// The lock file opened a second time, as another process has it.
fn second_handle(engine: &Engine) -> EngineLock {
    let path = engine.data_dir.join(LOCK_FILE).unwrap();
    EngineLock::new(engine.root.open_lock_file(&engine.permit, &path).unwrap())
}

/// Opens the database as a start does. The first `full` tries answer "disk full". The answer
/// comes with the number of tries.
fn start_with_a_full_disk(engine: &Engine, full: usize) -> (Result<(), EngineError>, usize) {
    let mut tries = 0;
    let result = open_store(
        &engine.root,
        &engine.permit,
        &engine.lock,
        &engine.recovery_dir,
        || {
            tries += 1;
            if tries <= full {
                Err(StoreError::Full)
            } else {
                Store::open_in_memory()
            }
        },
    );
    (result.map(|_| ()), tries)
}

#[test]
fn a_start_on_a_full_disk_gives_the_reserve_back_only_with_the_lock() {
    let (_tmp, _fixture, engine, _scan) = scanned();
    let whole = Some(spidercleaner_recovery::RESERVE_BYTES);
    assert_eq!(reserve_size(&engine), whole);

    // A database that opens at once: the reserve is not touched.
    assert_eq!(start_with_a_full_disk(&engine, 0), (Ok(()), 1));
    assert_eq!(reserve_size(&engine), whole);

    // Another engine holds the lock: a job runs there. The reserve stays, whether the second
    // try then works or not, and "disk full" is still named.
    let other = second_handle(&engine);
    let held = other.try_acquire().unwrap();
    assert_eq!(start_with_a_full_disk(&engine, 1), (Ok(()), 2));
    assert_eq!(reserve_size(&engine), whole);
    let (answer, tries) = start_with_a_full_disk(&engine, 2);
    assert!(answer.as_ref().is_err_and(EngineError::disk_is_full));
    assert_eq!(tries, 2);
    assert_eq!(reserve_size(&engine), whole);
    drop(held);

    // The lock is free, as for a single instance: the reserve is given back, the database is
    // opened once more, and the lock is free again afterwards.
    assert_eq!(start_with_a_full_disk(&engine, 1), (Ok(()), 2));
    assert_eq!(reserve_size(&engine), None);
    drop(other.try_acquire().unwrap());
    // Without a reserve there is nothing more to give: the second answer is the answer.
    let (answer, tries) = start_with_a_full_disk(&engine, 2);
    assert!(answer.as_ref().is_err_and(EngineError::disk_is_full));
    assert_eq!(tries, 2);

    // The next settled start writes it again.
    engine.reconcile().unwrap();
    assert_eq!(reserve_size(&engine), whole);
}

#[test]
fn the_reserve_is_not_given_back_while_a_job_runs_elsewhere() {
    let (_tmp, _fixture, engine, _scan) = scanned();
    let whole = Some(spidercleaner_recovery::RESERVE_BYTES);
    assert_eq!(reserve_size(&engine), whole);

    // The lock file is held through another handle.
    let other = second_handle(&engine);
    let held = other.try_acquire().unwrap();
    assert_eq!(engine.give_reserve_back(), Err(EngineError::Busy));
    assert_eq!(reserve_size(&engine), whole);
    drop(held);

    // A job runs in this process, on another thread.
    {
        let _running = engine.running.lock().unwrap();
        assert_eq!(engine.give_reserve_back(), Err(EngineError::Busy));
        assert_eq!(reserve_size(&engine), whole);
    }

    assert_eq!(engine.give_reserve_back(), Ok(()));
    assert_eq!(reserve_size(&engine), None);
    // Nothing is held afterwards.
    drop(other.try_acquire().unwrap());
    engine.reconcile().unwrap();
    assert_eq!(reserve_size(&engine), whole);
}

// ---- the reserve during an uninstall ----
//
// An uninstall does not give the reserve back at its start. The system's uninstaller runs in
// between, and the room must still be there afterwards, for the record that the application
// is gone. The reserve goes back to the disk at the first write that finds the disk full.

/// One write of a job. The first `full` tries answer "disk full". The answer comes with the
/// number of tries.
fn write_with_a_full_disk(session: &Session<'_>, full: usize) -> (Result<(), EngineError>, usize) {
    let mut tries = 0;
    let result = session.write(|_store| {
        tries += 1;
        if tries <= full {
            Err(StoreError::Full)
        } else {
            Ok(())
        }
    });
    (result, tries)
}

#[test]
fn an_uninstall_gives_the_reserve_back_only_when_a_write_finds_the_disk_full() {
    let (_tmp, _fixture, engine, _scan) = scanned();
    let whole = Some(spidercleaner_recovery::RESERVE_BYTES);
    assert_eq!(reserve_size(&engine), whole);
    let mut session = engine.session().unwrap();

    // A job that frees nothing (a cleanup, a restore): the answer is the full disk at once,
    // and the reserve stays.
    let (answer, tries) = write_with_a_full_disk(&session, 1);
    assert!(answer.as_ref().is_err_and(EngineError::disk_is_full));
    assert_eq!(tries, 1);
    assert_eq!(reserve_size(&engine), whole);

    // An uninstall. A write that works leaves the reserve alone.
    session.reserve_on_demand = true;
    assert_eq!(write_with_a_full_disk(&session, 0), (Ok(()), 1));
    assert_eq!(reserve_size(&engine), whole);
    // A write that finds the disk full: the reserve is given back and the write is tried
    // once more.
    assert_eq!(write_with_a_full_disk(&session, 1), (Ok(()), 2));
    assert_eq!(reserve_size(&engine), None);
    // Nothing more to give: the second answer is the answer.
    let (answer, tries) = write_with_a_full_disk(&session, 2);
    assert!(answer.as_ref().is_err_and(EngineError::disk_is_full));
    assert_eq!(tries, 2);
    drop(session);

    // The next settled start writes it again.
    engine.reconcile().unwrap();
    assert_eq!(reserve_size(&engine), whole);
}

/// The fixture adapter with an uninstaller that looks at the reserve file while it runs.
struct WatchesTheReserve {
    inner: Arc<dyn PlatformAdapter>,
    reserve: RelPath,
    seen: Mutex<Vec<Option<u64>>>,
}

impl PlatformAdapter for WatchesTheReserve {
    fn kind(&self) -> spidercleaner_platform::AdapterKind {
        self.inner.kind()
    }
    fn platform(&self) -> Platform {
        self.inner.platform()
    }
    fn root(&self) -> &Arc<FsRoot> {
        self.inner.root()
    }
    fn home(&self) -> &RelPath {
        self.inner.home()
    }
    fn inventory(&self) -> Result<Inventory, PlatformError> {
        self.inner.inventory()
    }
    fn preflight(&self, app: &AppKey) -> Result<spidercleaner_core::Preflight, PlatformError> {
        self.inner.preflight(app)
    }
    fn native_uninstall(
        &self,
        permit: &MutationPermit,
        app: &spidercleaner_core::AppRecord,
        cancel: &CancelToken,
    ) -> Result<spidercleaner_core::NativeOutcome, PlatformError> {
        let size = match self.inner.root().stat(&self.reserve) {
            Ok(stat) => Some(stat.size),
            Err(_) => None,
        };
        self.seen.lock().unwrap().push(size);
        self.inner.native_uninstall(permit, app, cancel)
    }
}

#[test]
fn the_reserve_is_whole_while_the_systems_uninstaller_runs() {
    let (_tmp, fixture, engine, _scan) = scanned();
    let whole = Some(spidercleaner_recovery::RESERVE_BYTES);
    let reserve = engine
        .recovery_dir
        .join(spidercleaner_recovery::RESERVE_FILE)
        .unwrap();
    drop(engine);

    let adapter = Arc::new(WatchesTheReserve {
        inner: Arc::new(fixture.adapter().unwrap()),
        reserve,
        seen: Mutex::new(Vec::new()),
    });
    let config = EngineConfig::new(fixture.data_dir().clone());
    let engine = Engine::open(
        config,
        Arc::clone(&adapter) as Arc<dyn PlatformAdapter>,
        permit(),
        EnginePorts::system(),
    )
    .unwrap();
    assert_eq!(reserve_size(&engine), whole);
    let paint = AppKey {
        id: AppId::new(PAINT).unwrap(),
        ..notes()
    };
    let plan = engine.plan_uninstall(&paint).unwrap();
    let summary = engine
        .run_uninstall(plan.body().id, plan.digest(), &CancelToken::new())
        .unwrap();
    assert_eq!(summary.outcome, JobOutcome::Completed);
    // The uninstaller ran once, and the reserve was there, whole, at that moment.
    assert_eq!(*adapter.seen.lock().unwrap(), [whole]);
    assert_eq!(reserve_size(&engine), whole);
}

/// A measurement leaves no scan in the engine, and a scan made later is the only one there.
#[test]
fn a_measurement_is_not_kept_as_a_scan() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("root");
    fs::create_dir(&dir).unwrap();
    let fixture = FixtureBuilder::new(Platform::Macos)
        .app(
            AppSpec::new(InstallSource::AppBundle, NOTES, "Notes")
                .version("1.0")
                .standard_leftovers(),
        )
        .build(&dir, &permit())
        .unwrap();
    let adapter: Arc<dyn PlatformAdapter> = Arc::new(fixture.adapter().unwrap());
    let config = EngineConfig::new(fixture.data_dir().clone());
    let engine = Engine::open(config, adapter, permit(), EnginePorts::system()).unwrap();

    let data = engine.measure_data(&notes()).unwrap();
    assert_eq!(data.places.len(), 8);
    assert!(engine.scans.lock().unwrap().is_empty());
    assert!(engine.history(10).unwrap().is_empty());
    assert!(engine.removed_apps().unwrap().is_empty());

    let plan = engine.plan_uninstall(&notes()).unwrap();
    let removal = engine
        .run_uninstall(plan.body().id, plan.digest(), &CancelToken::new())
        .unwrap()
        .removal
        .unwrap();
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(
        engine.measure_data(&notes()),
        Err(EngineError::Platform(PlatformError::NotFound))
    );
    let kept = engine.scans.lock().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0], scan);
    drop(kept);
    drop(engine);
    drop(tmp);
}
