//! What the reviewers of the system adapters found, as tests of the engine: a second copy the
//! list does not read, an entry that is closed, a full disk, a folder that cannot be written.

use crate::common::*;
use spidercleaner_core::{
    AppKey, AppRecord, CancelToken, Contradiction, Inventory, JobOutcome, MutationPermit,
    NativeOutcome, Platform, Preflight, RelPath,
};
#[cfg(unix)]
use spidercleaner_core::{PlaceId, SkipReason};
#[cfg(unix)]
use spidercleaner_engine::ActionOutcome;
use spidercleaner_engine::{Engine, EngineConfig, EngineError};
use spidercleaner_fsops::{FsError, FsRoot};
use spidercleaner_platform::{AdapterKind, PlatformAdapter, PlatformError};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};

/// The fixture adapter with one more answer: what the system says about a copy of the
/// application outside the places the list reads.
struct Elsewhere {
    inner: Arc<dyn PlatformAdapter>,
    answer: Mutex<Result<bool, PlatformError>>,
    asked: Mutex<Vec<AppKey>>,
}

impl PlatformAdapter for Elsewhere {
    fn kind(&self) -> AdapterKind {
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
    fn preflight(&self, app: &AppKey) -> Result<Preflight, PlatformError> {
        self.inner.preflight(app)
    }
    fn native_uninstall(
        &self,
        permit: &MutationPermit,
        app: &AppRecord,
        cancel: &CancelToken,
    ) -> Result<NativeOutcome, PlatformError> {
        self.inner.native_uninstall(permit, app, cancel)
    }
    fn known_elsewhere(&self, app: &AppKey) -> Result<bool, PlatformError> {
        self.asked.lock().unwrap().push(app.clone());
        self.answer.lock().unwrap().clone()
    }
}

fn engine_with_register(w: &World) -> (Engine, Arc<Elsewhere>) {
    let adapter = Arc::new(Elsewhere {
        inner: w.adapter(),
        answer: Mutex::new(Ok(false)),
        asked: Mutex::new(Vec::new()),
    });
    let config = EngineConfig::new(w.fixture.data_dir().clone());
    let engine = Engine::open(
        config,
        Arc::clone(&adapter) as Arc<dyn PlatformAdapter>,
        permit(),
        w.ports(),
    )
    .unwrap();
    (engine, adapter)
}

/// The application is gone from the list, and the system knows a second copy of it in a place
/// the list does not read. Its folders are shown and none can be chosen.
#[test]
fn a_copy_the_list_does_not_read_makes_every_leftover_another_owners() {
    for answer in [
        Ok(true),
        // "Cannot say" counts as yes.
        Err(PlatformError::Unsupported),
    ] {
        let w = world(two_mac_apps());
        let (engine, adapter) = engine_with_register(&w);
        let notes = mac(NOTES);
        let removal = removed(&engine, &notes);
        *adapter.answer.lock().unwrap() = answer.clone();
        let scan = engine.scan_leftovers(&removal).unwrap();
        assert_eq!(scan.candidates.len(), 8);
        for candidate in &scan.candidates {
            assert!(
                candidate
                    .evidence
                    .contradictions
                    .contains(&Contradiction::OtherOwner),
                "{answer:?} {}",
                candidate.path
            );
            assert!(!candidate.selectable(), "{}", candidate.path);
            assert_eq!(
                engine.plan_cleanup(scan.id, &[candidate.id]).unwrap_err(),
                EngineError::NotSelectable
            );
        }
        assert!(adapter.asked.lock().unwrap().contains(&notes));
        // Nothing was moved.
        for candidate in &scan.candidates {
            assert!(w.exists(&candidate.path));
        }
    }
}

/// The copy appears after the review, before the move: the question is asked again right
/// before anything is moved, and nothing is.
#[test]
fn a_copy_that_appears_after_the_review_stops_the_move() {
    let w = world(two_mac_apps());
    let (engine, adapter) = engine_with_register(&w);
    let notes = mac(NOTES);
    let removal = removed(&engine, &notes);
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(selectable(&scan).len(), 8);
    let plan = plan_all(&engine, &scan);
    *adapter.answer.lock().unwrap() = Ok(true);
    let summary = apply(&engine, &plan);
    assert_eq!(summary.done, 0, "{summary:?}");
    assert_ne!(summary.outcome, JobOutcome::Completed);
    for candidate in &scan.candidates {
        assert!(w.exists(&candidate.path), "{}", candidate.path);
    }
    assert!(w.item_folders().is_empty());
    w.outside_is_untouched();
}

/// macOS lists the folder of containers and keeps the inside of each one closed. The entry is
/// found, cannot be read, and the place is named as "could not be read".
// Closing a folder with mode bits is a Unix thing.
#[cfg(unix)]
#[test]
fn an_entry_that_is_closed_names_its_place_as_not_read() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let notes = mac(NOTES);
    let removal = removed(&engine, &notes);
    let container = w.path(&w.leftover(PlaceId::MacContainers, NOTES));
    let before = std::fs::metadata(&container).unwrap().permissions();
    std::fs::set_permissions(&container, std::fs::Permissions::from_mode(0o000)).unwrap();
    let locked = std::fs::read_dir(&container).is_err();
    let scan = engine.scan_leftovers(&removal);
    std::fs::set_permissions(&container, before).unwrap();
    if !locked {
        println!("not checked: this user can read a folder without permissions");
        return;
    }
    let scan = scan.unwrap();
    assert_eq!(scan.unreadable, [PlaceId::MacContainers]);
    // The entry is still shown, blocked, and cannot be chosen. The others are as before.
    assert_eq!(scan.candidates.len(), 8);
    let closed: Vec<_> = scan
        .candidates
        .iter()
        .filter(|c| c.place == Some(PlaceId::MacContainers))
        .collect();
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0].blocked, Some(SkipReason::PermissionDenied));
    assert!(!closed[0].selectable());
    assert_eq!(selectable(&scan).len(), 7);
}

/// The folders the leftovers lie in cannot be written: nothing can be moved out of them, so
/// nothing is, and nothing is lost.
// Closing a folder with mode bits is a Unix thing.
#[cfg(unix)]
#[test]
fn leftovers_in_folders_that_cannot_be_written_stay_where_they_are() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let plan = plan_all(&engine, &scan);
    let parents: Vec<_> = scan
        .candidates
        .iter()
        .map(|c| w.path(&c.path).parent().unwrap().to_path_buf())
        .collect();
    let mut saved = Vec::new();
    for parent in &parents {
        saved.push(std::fs::metadata(parent).unwrap().permissions());
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o555)).unwrap();
    }
    let probe = parents[0].join("spidercleaner-test-probe");
    let writable = std::fs::write(&probe, b"x").is_ok();
    let summary = if writable {
        let _ = std::fs::remove_file(&probe);
        None
    } else {
        Some(apply(&engine, &plan))
    };
    for (parent, permissions) in parents.iter().zip(saved) {
        std::fs::set_permissions(parent, permissions).unwrap();
    }
    let Some(summary) = summary else {
        println!("not checked: this user can write a folder without permission");
        return;
    };
    assert_eq!(summary.done, 0, "{summary:?}");
    // Each leftover was skipped with its reason. That is "skipped": nothing went wrong.
    assert_eq!(summary.outcome, JobOutcome::Skipped, "{summary:?}");
    assert!(
        summary
            .actions
            .iter()
            .all(|a| a.result != ActionOutcome::Done)
    );
    for candidate in &scan.candidates {
        assert!(w.exists(&candidate.path), "{}", candidate.path);
    }
    assert!(w.item_folders().is_empty());
    // The engine is as usable as before.
    drop(engine);
    let engine = w.engine();
    assert!(!engine.startup().read_only);
    assert!(engine.recovery_items().unwrap().is_empty());
}

/// The tests on the small volume fill it, so they take turns.
static SMALL_VOLUME: Mutex<()> = Mutex::new(());

fn small_volume_turn() -> std::sync::MutexGuard<'static, ()> {
    SMALL_VOLUME.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a test on the small volume made there. Removed when the test ends, also when it
/// fails, so that the next test finds the volume empty.
struct OnSmallVolume(Vec<std::path::PathBuf>);

impl Drop for OnSmallVolume {
    fn drop(&mut self) {
        for path in &self.0 {
            if path.is_file() {
                empty_the_volume(path);
            }
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

/// Fills the volume that holds `filler` to the last byte.
fn fill_the_volume(filler: &std::path::Path) {
    use std::io::Write;
    let mut file = std::fs::File::create(filler).unwrap();
    let mut block = vec![0xA5u8; 64 * 1024];
    while !block.is_empty() {
        match file.write_all(&block) {
            Ok(()) => {}
            Err(_) => block.truncate(block.len() / 2),
        }
    }
    let _ = file.sync_all();
}

/// Takes the filler away and waits until its room can be used again. On Linux the room is
/// back with the delete. On Windows it can come a moment later (seen on NTFS: up to half a
/// second, and seconds where a virus scanner reads the file first). A test that went on at
/// once would find a disk that is still full, or would fill a disk that is empty a moment
/// later. Asked with a file of nearly the filler's size, which a file system that keeps room
/// for a file's whole length refuses while the room is not there.
fn empty_the_volume(filler: &std::path::Path) {
    let size = std::fs::metadata(filler).map(|m| m.len()).unwrap_or(0);
    let _ = std::fs::remove_file(filler);
    let probe = filler.with_extension("room");
    let wanted = size.saturating_sub(64 * 1024);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let room = std::fs::File::create(&probe)
            .and_then(|file| file.set_len(wanted))
            .is_ok();
        let _ = std::fs::remove_file(&probe);
        if room || std::time::Instant::now() > until {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// "Delete for good" is the one step that frees space, so it must work when the disk is full.
/// Items are moved into the recovery folder while there is space. Then the volume is filled to
/// the last byte, the engine is opened again, and a purge is planned and run. Runs only where
/// a small volume was prepared, like the test below.
#[test]
fn a_full_disk_can_still_be_opened_and_purged() {
    let Some(small) = std::env::var_os("SPIDERCLEANER_TEST_SMALL_ROOT") else {
        eprintln!("SPIDERCLEANER_TEST_SMALL_ROOT is not set: the full-disk purge test did not run");
        return;
    };
    let _turn = small_volume_turn();
    let small = std::path::PathBuf::from(small);
    let dir = small.join(format!("purge-{}", std::process::id()));
    let filler = small.join(format!("purge-filler-{}", std::process::id()));
    let _made = OnSmallVolume(vec![filler.clone(), dir.clone()]);
    std::fs::create_dir(&dir).unwrap();
    let fixture = two_mac_apps().build(&dir, &permit()).unwrap();
    let open = || {
        let adapter: Arc<dyn PlatformAdapter> = Arc::new(fixture.adapter().unwrap());
        Engine::open(
            EngineConfig::new(fixture.data_dir().clone()),
            adapter,
            permit(),
            spidercleaner_engine::EnginePorts::system(),
        )
    };
    let engine = open().unwrap();
    let (_, summary) = clean(&engine, &mac(NOTES));
    assert!(summary.done > 0);
    let items = item_ids(&engine);
    assert_eq!(items.len(), summary.done as usize);
    drop(engine);

    fill_the_volume(&filler);

    // A start with a full disk.
    let engine =
        open().unwrap_or_else(|e| panic!("a full disk kept the engine from opening: {e:?}"));
    assert!(!engine.startup().read_only);
    assert_eq!(item_ids(&engine), items);
    // Delete for good, with a full disk.
    let plan = engine
        .plan_purge(&items)
        .unwrap_or_else(|e| panic!("a full disk kept a purge from being planned: {e:?}"));
    let summary = engine
        .apply(plan.body().id, plan.digest(), &no_cancel())
        .unwrap_or_else(|e| panic!("a full disk kept a purge from running: {e:?}"));
    assert_eq!(summary.done as usize, items.len(), "{summary:?}");
    assert!(engine.recovery_items().unwrap().is_empty());
    drop(engine);

    // A second start, still without the filler removed: what the purge freed is enough.
    let engine = open().unwrap();
    assert!(engine.startup().needs_attention.is_empty());
    assert!(engine.recovery_items().unwrap().is_empty());
    drop(engine);
}

/// The fixture adapter with an uninstaller that fills the disk while it runs, as a real one
/// can with its logs, or as another program can meanwhile. Only when `armed`.
struct FillsTheDisk {
    inner: Arc<dyn PlatformAdapter>,
    filler: std::path::PathBuf,
    armed: std::sync::atomic::AtomicBool,
}

impl PlatformAdapter for FillsTheDisk {
    fn kind(&self) -> AdapterKind {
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
    fn preflight(&self, app: &AppKey) -> Result<Preflight, PlatformError> {
        self.inner.preflight(app)
    }
    fn native_uninstall(
        &self,
        permit: &MutationPermit,
        app: &AppRecord,
        cancel: &CancelToken,
    ) -> Result<NativeOutcome, PlatformError> {
        let outcome = self.inner.native_uninstall(permit, app, cancel);
        if self.armed.load(std::sync::atomic::Ordering::SeqCst) {
            empty_the_volume(&self.filler);
            fill_the_volume(&self.filler);
        }
        outcome
    }
    fn known_elsewhere(&self, app: &AppKey) -> Result<bool, PlatformError> {
        self.inner.known_elsewhere(app)
    }
}

/// An uninstall is the other job that frees space. With the disk full to the last byte it must
/// either end honestly or answer with the full disk, and leave everything whole: the
/// application is installed or is on record as removed, never gone without a record; the items
/// of the recovery folder are the same; the journal and the index agree; nothing is left
/// half done for the next start. Five cases, each with its own application:
///
/// 1. the plan was made while there was room, then the disk filled up;
/// 2. the plan is made on the full disk too;
/// 3. the plan was made with room, and the room the engine keeps for this (the reserve) is not
///    there when the disk fills up;
/// 4. there is room until the system's uninstaller runs, and the disk is full when it ends:
///    the application is gone then, and the reserve is what lets the engine write that down;
/// 5. the same without the reserve. The engine cannot write then. That is where a process
///    that died after the uninstaller leaves things too: the application is gone, the answer
///    is the full disk, and the next start closes the job if this one could not. The removal
///    and the action are two records. On tmpfs the first one fails already and nothing is on
///    record. On NTFS the first got through and the second did not (seen on a small volume):
///    the application is then on record as removed, and the answer is still the full disk.
///
/// Runs only where a small volume was prepared, like the tests around it.
#[test]
fn an_uninstall_on_a_full_disk_is_honest_and_leaves_everything_whole() {
    let Some(small) = std::env::var_os("SPIDERCLEANER_TEST_SMALL_ROOT") else {
        eprintln!(
            "SPIDERCLEANER_TEST_SMALL_ROOT is not set: the full-disk uninstall test did not run"
        );
        return;
    };
    const SKETCH: &str = "com.example.sketch";
    const RADIO: &str = "com.example.radio";
    const CLOCK: &str = "com.example.clock";
    const MAPS: &str = "com.example.maps";
    let _turn = small_volume_turn();
    let small = std::path::PathBuf::from(small);
    let dir = small.join(format!("uninstall-{}", std::process::id()));
    let filler = small.join(format!("uninstall-filler-{}", std::process::id()));
    let probe = small.join(format!("uninstall-probe-{}", std::process::id()));
    let _made = OnSmallVolume(vec![filler.clone(), probe.clone(), dir.clone()]);
    std::fs::create_dir(&dir).unwrap();
    let fixture = two_mac_apps()
        .app(mac_app(SKETCH, "Sketch"))
        .app(mac_app(RADIO, "Radio"))
        .app(mac_app(CLOCK, "Clock"))
        .app(mac_app(MAPS, "Maps"))
        .build(&dir, &permit())
        .unwrap();
    let open_with = |adapter: Arc<dyn PlatformAdapter>| {
        Engine::open(
            EngineConfig::new(fixture.data_dir().clone()),
            adapter,
            permit(),
            spidercleaner_engine::EnginePorts::system(),
        )
    };
    let open = || open_with(Arc::new(fixture.adapter().unwrap()));
    let data = fixture.root().display_path(fixture.data_dir());
    let reserve = data
        .join(spidercleaner_engine::RECOVERY_DIR)
        .join(spidercleaner_recovery::RESERVE_FILE);
    let reserve_is_whole = || {
        std::fs::metadata(&reserve).ok().map(|m| m.len())
            == Some(spidercleaner_recovery::RESERVE_BYTES)
    };
    // Fills the volume and shows that not one more block can be written.
    let fill = || {
        empty_the_volume(&filler);
        fill_the_volume(&filler);
        let full = std::fs::write(&probe, [0u8; 4096]);
        let _ = std::fs::remove_file(&probe);
        assert!(full.is_err(), "the volume is not full");
    };
    let installed = |engine: &Engine, app: &AppKey| engine.inventory().unwrap().find(app).is_some();
    let on_record = |engine: &Engine, app: &AppKey| {
        engine
            .removed_apps()
            .unwrap()
            .iter()
            .any(|row| &row.app == app)
    };

    // With room: Paint is uninstalled and its leftovers are moved into the recovery folder.
    let engine = open().unwrap();
    let (_, summary) = clean(&engine, &mac(PAINT));
    assert!(summary.done > 0);
    let items = item_ids(&engine);
    assert_eq!(items.len(), summary.done as usize);
    let items_before = engine.recovery_items().unwrap();

    // What one uninstall on the full disk answered, and whether it holds.
    let proofs = std::cell::RefCell::new(Vec::new());
    let not_removed = std::cell::RefCell::new(Vec::new());
    // Gone, and the engine could not write it down (only a case without the reserve).
    let gone_unrecorded = std::cell::RefCell::new(Vec::new());
    // Gone and on record, but a later record of the job found the disk full (the same).
    let gone_recorded = std::cell::RefCell::new(Vec::new());
    let judge =
        |engine: &Engine,
         what: &str,
         app: &AppKey,
         had_reserve: bool,
         answer: Result<spidercleaner_engine::UninstallSummary, EngineError>| {
            match &answer {
                Ok(summary) => println!(
                    "{what}: the uninstall ended with {:?} (uninstaller: {:?}, reason: {:?})",
                    summary.outcome, summary.native, summary.reason
                ),
                Err(error) => println!("{what}: the uninstall answered {error:?}"),
            }
            let still = installed(engine, app);
            let recorded = on_record(engine, app);
            match answer {
                Ok(summary) => {
                    // Honest: "completed" only with the proof, and the proof only when the
                    // application is gone and on record.
                    assert_eq!(
                        summary.outcome == JobOutcome::Completed,
                        summary.removal.is_some(),
                        "{what}: {summary:?}"
                    );
                    assert_eq!(summary.removal.is_some(), !still, "{what}: {summary:?}");
                    assert_eq!(summary.removal.is_some(), recorded, "{what}: {summary:?}");
                    match summary.removal {
                        Some(proof) => proofs.borrow_mut().push((app.clone(), proof)),
                        None => not_removed.borrow_mut().push(app.clone()),
                    }
                }
                Err(error) => {
                    assert!(error.disk_is_full(), "{what}: {error:?}");
                    // A removal is never on record for an application that is still there.
                    assert!(!(recorded && still), "{what}");
                    // With the reserve there, an application is never gone behind an error.
                    assert!(
                        still || !had_reserve,
                        "{what}: the application is gone and nothing says so"
                    );
                    if still {
                        not_removed.borrow_mut().push(app.clone());
                    } else if recorded {
                        gone_recorded.borrow_mut().push(app.clone());
                    } else {
                        gone_unrecorded.borrow_mut().push(app.clone());
                    }
                }
            }
            // The recovery folder is as it was, and the index says what the journal says.
            assert_eq!(engine.recovery_items().unwrap(), items_before, "{what}");
            index_matches_journal(engine);
        };

    // 1. Planned with room, run on the full disk.
    let app = mac(NOTES);
    let plan = engine.plan_uninstall(&app).unwrap();
    fill();
    let answer = engine.run_uninstall(plan.body().id, plan.digest(), &no_cancel());
    judge(&engine, "1, planned with room", &app, true, answer);

    // 2. Planned and run on the full disk.
    let app = mac(SKETCH);
    fill();
    match engine.plan_uninstall(&app) {
        Ok(plan) => {
            let had_reserve = reserve_is_whole();
            let answer = engine.run_uninstall(plan.body().id, plan.digest(), &no_cancel());
            judge(
                &engine,
                "2, planned on the full disk",
                &app,
                had_reserve,
                answer,
            );
        }
        Err(error) => {
            println!("2, planned on the full disk: no plan, the engine answered {error:?}");
            assert!(error.disk_is_full(), "{error:?}");
            assert!(installed(&engine, &app));
            not_removed.borrow_mut().push(app);
        }
    }

    // 3. Planned with room, run on the full disk without the reserve.
    let app = mac(RADIO);
    empty_the_volume(&filler);
    let plan = engine.plan_uninstall(&app).unwrap();
    let _ = std::fs::remove_file(&reserve);
    fill();
    let answer = engine.run_uninstall(plan.body().id, plan.digest(), &no_cancel());
    judge(&engine, "3, without the reserve", &app, false, answer);
    drop(engine);

    // 4 and 5. Room until the uninstaller runs, a full disk when it ends.
    empty_the_volume(&filler);
    let adapter = Arc::new(FillsTheDisk {
        inner: Arc::new(fixture.adapter().unwrap()),
        filler: filler.clone(),
        armed: std::sync::atomic::AtomicBool::new(false),
    });
    let engine = open_with(Arc::clone(&adapter) as Arc<dyn PlatformAdapter>).unwrap();
    let arm = |on: bool| adapter.armed.store(on, std::sync::atomic::Ordering::SeqCst);
    // The start with room wrote the reserve again.
    assert!(reserve_is_whole());
    let app = mac(CLOCK);
    let plan = engine.plan_uninstall(&app).unwrap();
    arm(true);
    let answer = engine.run_uninstall(plan.body().id, plan.digest(), &no_cancel());
    arm(false);
    judge(
        &engine,
        "4, full when the uninstaller ends",
        &app,
        true,
        answer,
    );
    assert!(
        !installed(&engine, &app) && on_record(&engine, &app),
        "4: the reserve did not let the engine write the removal down"
    );

    let app = mac(MAPS);
    empty_the_volume(&filler);
    let plan = engine.plan_uninstall(&app).unwrap();
    let _ = std::fs::remove_file(&reserve);
    arm(true);
    let answer = engine.run_uninstall(plan.body().id, plan.digest(), &no_cancel());
    arm(false);
    judge(
        &engine,
        "5, full when the uninstaller ends, no reserve",
        &app,
        false,
        answer,
    );
    drop(engine);

    // A start while the disk is still full: it opens, or it names the full disk.
    fill();
    match open() {
        Ok(engine) => {
            println!("a start on the still full disk opened");
            assert_eq!(engine.recovery_items().unwrap(), items_before);
        }
        Err(error) => {
            println!("a start on the still full disk answered {error:?}");
            assert!(error.disk_is_full(), "{error:?}");
        }
    }

    // With room again: a clean start. Nothing is lost and nothing is half done.
    empty_the_volume(&filler);
    let engine = open().unwrap();
    let startup = engine.startup();
    assert!(!startup.read_only);
    assert!(startup.needs_attention.is_empty(), "{startup:?}");
    assert!(startup.orphans.is_empty(), "{startup:?}");
    assert!(startup.changed.is_empty(), "{startup:?}");
    assert!(startup.journal_damaged.is_none(), "{startup:?}");
    assert_eq!(engine.recovery_items().unwrap(), items_before);
    index_matches_journal(&engine);
    // No job is left open in the history.
    for entry in engine.history(100).unwrap() {
        assert!(entry.job.outcome.is_some(), "{:?}", entry.job);
    }
    let (proofs, not_removed) = (proofs.into_inner(), not_removed.into_inner());
    let gone_unrecorded = gone_unrecorded.into_inner();
    let gone_recorded = gone_recorded.into_inner();
    println!(
        "of 5 applications on the full disk: {} removed and on record, {} not removed, {} gone without a record, {} gone and on record behind an error",
        proofs.len(),
        not_removed.len(),
        gone_unrecorded.len(),
        gone_recorded.len()
    );
    assert_eq!(
        proofs.len() + not_removed.len() + gone_unrecorded.len() + gone_recorded.len(),
        5
    );
    // Gone and on record behind an error: the list and the record say the truth.
    for app in &gone_recorded {
        assert!(!installed(&engine, app));
        assert!(on_record(&engine, app));
        assert!(engine.plan_uninstall(app).is_err());
    }
    // Gone without a record: the list of applications says the truth, and nothing of it was
    // moved or offered.
    for app in &gone_unrecorded {
        assert!(!installed(&engine, app));
        assert!(!on_record(&engine, app));
        assert!(engine.plan_uninstall(app).is_err());
    }
    // What was removed is on record: its leftovers can be found and moved.
    for (app, proof) in &proofs {
        assert!(!installed(&engine, app));
        let scan = engine.scan_leftovers(proof).unwrap();
        let plan = plan_all(&engine, &scan);
        let summary = apply(&engine, &plan);
        assert_eq!(summary.done as usize, selectable(&scan).len(), "{app:?}");
        assert!(summary.done > 0, "{app:?}");
    }
    // What was not removed is still a whole application: it can be uninstalled now.
    for app in &not_removed {
        assert!(installed(&engine, app));
        let (_, summary) = clean(&engine, app);
        assert!(summary.done > 0, "{app:?}");
    }
    assert!(engine.startup().needs_attention.is_empty());
    index_matches_journal(&engine);
    drop(engine);
}

/// A start on a full disk must not take the reserve while another engine is at work. The lock
/// file is held here through a handle of the test, as a running job of another process holds
/// it. Runs only where a small volume was prepared, like the tests around it.
#[test]
fn a_second_start_on_a_full_disk_leaves_the_reserve_while_the_lock_is_held() {
    let Some(small) = std::env::var_os("SPIDERCLEANER_TEST_SMALL_ROOT") else {
        eprintln!(
            "SPIDERCLEANER_TEST_SMALL_ROOT is not set: the second-start test on a full disk did not run"
        );
        return;
    };
    let _turn = small_volume_turn();
    let small = std::path::PathBuf::from(small);
    let dir = small.join(format!("second-{}", std::process::id()));
    let filler = small.join(format!("second-filler-{}", std::process::id()));
    let _made = OnSmallVolume(vec![filler.clone(), dir.clone()]);
    std::fs::create_dir(&dir).unwrap();
    let fixture = two_mac_apps().build(&dir, &permit()).unwrap();
    let open = || {
        let adapter: Arc<dyn PlatformAdapter> = Arc::new(fixture.adapter().unwrap());
        Engine::open(
            EngineConfig::new(fixture.data_dir().clone()),
            adapter,
            permit(),
            spidercleaner_engine::EnginePorts::system(),
        )
    };
    let data = fixture.root().display_path(fixture.data_dir());
    let reserve = data
        .join(spidercleaner_engine::RECOVERY_DIR)
        .join(spidercleaner_recovery::RESERVE_FILE);
    let reserve_size = || std::fs::metadata(&reserve).ok().map(|m| m.len());
    let whole = Some(spidercleaner_recovery::RESERVE_BYTES);

    // The first engine: it wrote the reserve, and it stays open.
    let first = open().unwrap();
    let (_, summary) = clean(&first, &mac(NOTES));
    assert!(summary.done > 0);
    let items = item_ids(&first);
    assert_eq!(reserve_size(), whole);

    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .open(data.join(spidercleaner_engine::LOCK_FILE))
        .unwrap();
    lock.try_lock().unwrap();
    fill_the_volume(&filler);

    // A start while the lock is held. It may fail and name the full disk, or open for reading
    // only. Either way the reserve is whole.
    let start_while_locked = |what: &str| {
        match open() {
            Err(error) => {
                println!("{what}: the start answered {error:?}");
                assert!(error.disk_is_full(), "{error:?}");
            }
            Ok(second) => {
                println!("{what}: the start opened for reading only");
                assert!(second.startup().read_only);
            }
        }
        assert_eq!(reserve_size(), whole, "{what}");
    };
    start_while_locked("the first engine is open");
    assert_eq!(item_ids(&first), items);

    // The same when no engine has the database open. Then the database needs room for its
    // own files at the start, and that is when a start reaches for the reserve.
    empty_the_volume(&filler);
    drop(first);
    fill_the_volume(&filler);
    start_while_locked("no engine is open");

    // The lock is free again: a start uses the reserve, as a single instance always did.
    lock.unlock().unwrap();
    let second =
        open().unwrap_or_else(|e| panic!("a full disk kept the engine from opening: {e:?}"));
    assert!(!second.startup().read_only);
    assert_eq!(item_ids(&second), items);
    drop(second);
}

/// A disk without one free byte. This test runs only where a small volume was prepared for it:
/// `SPIDERCLEANER_TEST_SMALL_ROOT` names a folder on a volume of a few megabytes (in the test
/// container: `--tmpfs /small:size=6m`). Whatever the engine answers, nothing is lost: every
/// leftover is where it was or is a whole item of the recovery folder, and an error names the
/// full disk.
#[test]
fn a_full_disk_loses_nothing_and_is_named() {
    let Some(small) = std::env::var_os("SPIDERCLEANER_TEST_SMALL_ROOT") else {
        eprintln!("SPIDERCLEANER_TEST_SMALL_ROOT is not set: the full-disk test did not run");
        return;
    };
    let _turn = small_volume_turn();
    let small = std::path::PathBuf::from(small);
    let dir = small.join(format!("root-{}", std::process::id()));
    let filler = small.join(format!("filler-{}", std::process::id()));
    let _made = OnSmallVolume(vec![filler.clone(), dir.clone()]);
    std::fs::create_dir(&dir).unwrap();
    let fixture = two_mac_apps().build(&dir, &permit()).unwrap();
    let adapter = || -> Arc<dyn PlatformAdapter> { Arc::new(fixture.adapter().unwrap()) };
    let open = || {
        Engine::open(
            EngineConfig::new(fixture.data_dir().clone()),
            adapter(),
            permit(),
            spidercleaner_engine::EnginePorts::system(),
        )
    };
    let engine = open().unwrap();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let plan = plan_all(&engine, &scan);
    let in_place = |path: &RelPath| match fixture.root().stat(path) {
        Ok(_) => true,
        Err(FsError::NotFound) => false,
        Err(e) => panic!("{path}: {e}"),
    };
    assert!(scan.candidates.iter().all(|c| in_place(&c.path)));

    // Fill the volume to the last byte.
    fill_the_volume(&filler);

    let answer = engine.apply(plan.body().id, plan.digest(), &no_cancel());
    println!("with a full disk the engine answered: {answer:?}");
    let moved = match &answer {
        Err(error) => {
            assert!(error.disk_is_full(), "{error:?}");
            0
        }
        Ok(summary) => summary.done as usize,
    };
    drop(engine);
    empty_the_volume(&filler);

    // With space again: a clean start, and every leftover is in place or a whole item.
    let engine = open().unwrap();
    assert!(!engine.startup().read_only);
    let items = engine.recovery_items().unwrap();
    let still_there = scan.candidates.iter().filter(|c| in_place(&c.path)).count();
    println!(
        "{still_there} of {} leftovers in place, {} items in the recovery folder, {moved} reported as moved",
        scan.candidates.len(),
        items.len()
    );
    assert!(engine.startup().needs_attention.is_empty());
    for candidate in &scan.candidates {
        let kept = items.iter().any(|item| item.original == candidate.path);
        assert!(
            in_place(&candidate.path) || kept,
            "lost: {}",
            candidate.path
        );
    }
    drop(engine);
}
