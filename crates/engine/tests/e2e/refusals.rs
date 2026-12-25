//! What must never lead to a cleanup, and what is shown but can never be chosen.

use crate::common::*;
use crate::compat::symlink;
use spidercleaner_core::{
    BlockReason, CancelToken, Classification, Contradiction, InstallSource, Inventory, JobOutcome,
    NativeOutcome, NotRemoved, PlaceId, PlanAction, Platform, SkipReason, verify_removal,
};
use spidercleaner_engine::{
    ActionOutcome, Engine, EngineConfig, EngineError, Observer, Progress, Reason, Stage,
};
use spidercleaner_platform::{AppSpec, Behaviour, FixtureBuilder, PlatformError};
use std::fs;
use std::sync::Arc;

fn all_left(w: &World, id: &str) -> bool {
    PlaceId::ALL
        .iter()
        .filter(|place| is_mac_place(**place))
        .all(|place| w.exists(&w.leftover(*place, id)))
}

#[test]
fn no_cleanup_after_a_failed_cancelled_or_pretended_uninstall() {
    let cases = [
        (
            Behaviour::Fails { exit_code: 3 },
            NotRemoved::NativeFailed,
            JobOutcome::Failed,
            true,
        ),
        (
            Behaviour::Cancelled,
            NotRemoved::Cancelled,
            JobOutcome::Cancelled,
            true,
        ),
        (
            Behaviour::SaysDoneButStays,
            NotRemoved::StillInstalled,
            JobOutcome::Failed,
            true,
        ),
        (
            Behaviour::NeedsRestart,
            NotRemoved::NeedsRestart,
            JobOutcome::Partial,
            true,
        ),
        (
            Behaviour::InventoryIncomplete,
            NotRemoved::InventoryIncomplete,
            JobOutcome::Partial,
            false,
        ),
    ];
    for (behaviour, why, outcome, still_installed) in cases {
        let builder = FixtureBuilder::new(Platform::Macos)
            .app(mac_app(NOTES, "Notes").behaviour(behaviour))
            .app(mac_app(PAINT, "Paint"));
        let w = world(builder);
        let engine = w.engine();
        let notes = mac(NOTES);

        let summary = uninstall(&engine, &notes);
        assert_eq!(summary.outcome, outcome, "{behaviour:?}");
        assert_eq!(
            summary.reason,
            Some(Reason::NotRemoved(why)),
            "{behaviour:?}"
        );
        // No proof, so nothing to hand to a scan: the scan takes nothing else.
        assert!(summary.removal.is_none(), "{behaviour:?}");
        assert!(engine.removed_apps().unwrap().is_empty());
        assert_eq!(
            engine.inventory().unwrap().find(&notes).is_some(),
            still_installed,
            "{behaviour:?}"
        );
        assert!(all_left(&w, NOTES), "{behaviour:?}");
        assert!(engine.recovery_items().unwrap().is_empty());

        // Even a proof made by hand from a made-up list of applications leads nowhere.
        let made_up = Inventory {
            generation: 1_000,
            taken_at_ms: START_MS,
            complete: true,
            apps: Vec::new(),
        };
        let forged = verify_removal(&notes, &NativeOutcome::Succeeded, &made_up, START_MS).unwrap();
        match engine.scan_leftovers(&forged) {
            Err(EngineError::NotRemoved(NotRemoved::StillInstalled)) => assert!(still_installed),
            Ok(scan) => {
                assert!(!still_installed);
                // The list of applications is incomplete: nothing can be chosen.
                assert!(!scan.candidates.is_empty());
                assert!(scan.candidates.iter().all(|c| !c.selectable()));
                assert!(
                    scan.candidates
                        .iter()
                        .all(|c| c.class == Classification::Unknown)
                );
                let ids: Vec<_> = scan.candidates.iter().map(|c| c.id).collect();
                assert_eq!(
                    engine.plan_cleanup(scan.id, &ids),
                    Err(EngineError::NotRemoved(NotRemoved::StillInstalled))
                );
            }
            other => panic!("{behaviour:?}: {other:?}"),
        }
        assert!(all_left(&w, NOTES), "{behaviour:?}");
        w.outside_is_untouched();
    }
}

#[test]
fn a_cancel_before_the_start_runs_no_uninstaller() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let notes = mac(NOTES);
    let plan = engine.plan_uninstall(&notes).unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let summary = engine
        .run_uninstall(plan.body().id, plan.digest(), &cancel)
        .unwrap();
    assert_eq!(summary.outcome, JobOutcome::Cancelled);
    assert_eq!(summary.native, None);
    assert!(summary.removal.is_none());
    assert!(engine.inventory().unwrap().find(&notes).is_some());
    assert!(all_left(&w, NOTES));
    let history = engine.history(1).unwrap();
    assert_eq!(history[0].job.outcome, Some(JobOutcome::Cancelled));
    assert_eq!(history[0].actions[0].1.reason.as_deref(), Some("cancelled"));
}

/// Asks to cancel a moment after the system's uninstaller was started.
struct CancelDuringUninstall(CancelToken);

impl Observer for CancelDuringUninstall {
    fn progress(&self, progress: &Progress) {
        if progress.stage == Stage::NativeUninstall {
            let token = self.0.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(50));
                token.cancel();
            });
        }
    }
}

#[test]
fn a_cancel_while_the_uninstaller_runs_means_no_cleanup() {
    // The made-up uninstaller would run for a minute.
    let builder = FixtureBuilder::new(Platform::Macos).app(mac_app(NOTES, "Notes").slow(60_000));
    let w = world(builder);
    let cancel = CancelToken::new();
    let mut ports = w.ports();
    ports.observer = Arc::new(CancelDuringUninstall(cancel.clone()));
    let engine = w.engine_with(ports);
    let notes = mac(NOTES);
    let plan = engine.plan_uninstall(&notes).unwrap();
    let started = std::time::Instant::now();
    let summary = engine
        .run_uninstall(plan.body().id, plan.digest(), &cancel)
        .unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(50));
    assert_eq!(summary.outcome, JobOutcome::Cancelled);
    assert_eq!(summary.native, Some(NativeOutcome::Cancelled));
    assert_eq!(
        summary.reason,
        Some(Reason::NotRemoved(NotRemoved::Cancelled))
    );
    assert!(summary.removal.is_none());
    assert!(engine.inventory().unwrap().find(&notes).is_some());
    assert!(all_left(&w, NOTES));
}

#[test]
fn a_blocked_or_unknown_application_gets_no_plan() {
    let builder = FixtureBuilder::new(Platform::Macos)
        .app(mac_app(NOTES, "Notes").blocked(BlockReason::SelfOrRuntime))
        .app(mac_app(PAINT, "Paint").blocked(BlockReason::SecurityProduct));
    let w = world(builder);
    let engine = w.engine();
    assert_eq!(
        engine.plan_uninstall(&mac(NOTES)).unwrap_err(),
        EngineError::Blocked(BlockReason::SelfOrRuntime)
    );
    assert_eq!(
        engine.plan_uninstall(&mac(PAINT)).unwrap_err(),
        EngineError::Blocked(BlockReason::SecurityProduct)
    );
    assert_eq!(
        engine
            .plan_uninstall(&mac("com.example.nothing"))
            .unwrap_err(),
        EngineError::Platform(PlatformError::NotFound)
    );
    assert!(engine.history(10).unwrap().is_empty());
}

#[test]
fn a_changed_version_is_not_the_application_that_was_confirmed() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let notes = mac(NOTES);
    let plan = engine.plan_uninstall(&notes).unwrap();
    // The application is updated between the confirmation and the start.
    let record = w.dir().join("fixture/apps/0001.json");
    let text = fs::read_to_string(&record).unwrap();
    assert!(text.contains("\"1.0\""));
    fs::write(&record, text.replace("\"1.0\"", "\"2.0\"")).unwrap();

    let summary = engine
        .run_uninstall(plan.body().id, plan.digest(), &no_cancel())
        .unwrap();
    // Not started is skipped, not failed.
    assert_eq!(summary.outcome, JobOutcome::Skipped);
    assert_eq!(summary.reason, Some(Reason::Skip(SkipReason::Stale)));
    assert_eq!(summary.native, None);
    assert!(engine.inventory().unwrap().find(&notes).is_some());
}

#[test]
fn names_that_only_look_alike_are_shown_and_never_actionable() {
    let builder = FixtureBuilder::new(Platform::Macos)
        .app(
            AppSpec::new(InstallSource::AppBundle, NOTES, "Notes")
                .leftover(PlaceId::MacCaches)
                // Differs in letter case only.
                .leftover_named(PlaceId::MacLogs, "Com.Example.Notes")
                // The identifier with more text after it.
                .leftover_named(PlaceId::MacContainers, "com.example.notes.helper")
                .leftover_named(PlaceId::MacWebKit, "com.example.notes-old")
                // Not the identifier at all.
                .leftover_named(PlaceId::MacApplicationSupport, "com.example.notesync")
                .leftover_named(PlaceId::MacApplicationSupport, "Notes"),
        )
        // Folders that several applications of one maker share.
        .shared_folder(
            "Library/Application Support/Example Shared",
            &[("licence.dat", 64), ("fonts/a.ttf", 2048)],
        )
        .shared_folder("Library/Caches/com.example", &[("index", 128)])
        .shared_folder(
            "Library/Group Containers/group.com.example.notes",
            &[("db", 32)],
        );
    let w = world(builder);
    let engine = w.engine();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();

    let found: Vec<(String, Classification, bool)> = scan
        .candidates
        .iter()
        .map(|c| {
            (
                c.path.file_name().unwrap().to_owned(),
                c.class,
                c.selectable(),
            )
        })
        .collect();
    let mut expected = vec![
        (NOTES.to_owned(), Classification::VerifiedTransient, true),
        (
            "Com.Example.Notes".to_owned(),
            Classification::Uncertain,
            false,
        ),
        (
            "com.example.notes.helper".to_owned(),
            Classification::Uncertain,
            false,
        ),
        (
            "com.example.notes-old".to_owned(),
            Classification::Uncertain,
            false,
        ),
    ];
    let by_name =
        |list: &mut Vec<(String, Classification, bool)>| list.sort_by(|a, b| a.0.cmp(&b.0));
    let mut found_sorted = found.clone();
    by_name(&mut found_sorted);
    by_name(&mut expected);
    // The shared folders and the names that are not the identifier are not even candidates.
    assert_eq!(found_sorted, expected);

    for candidate in scan.candidates.iter().filter(|c| !c.selectable()) {
        assert!(!candidate.preselected());
        assert_eq!(
            engine.plan_cleanup(scan.id, &[candidate.id]),
            Err(EngineError::NotSelectable)
        );
    }
    // A plan with one good and one bad candidate is refused as a whole.
    let all: Vec<_> = scan.candidates.iter().map(|c| c.id).collect();
    assert_eq!(
        engine.plan_cleanup(scan.id, &all),
        Err(EngineError::NotSelectable)
    );
    assert_eq!(
        engine.plan_cleanup(
            scan.id,
            &[spidercleaner_core::CandidateId::from_u128(u128::MAX)]
        ),
        Err(EngineError::UnknownCandidate)
    );

    let done = apply(&engine, &plan_all(&engine, &scan));
    assert_eq!(done.done, 1);
    for name in [
        "Library/Logs/Com.Example.Notes",
        "Library/Containers/com.example.notes.helper",
        "Library/WebKit/com.example.notes-old",
        "Library/Application Support/com.example.notesync",
        "Library/Application Support/Notes",
        "Library/Application Support/Example Shared/licence.dat",
        "Library/Caches/com.example/index",
        "Library/Group Containers/group.com.example.notes/db",
    ] {
        assert!(w.exists(&rel(&format!("home/{name}"))), "{name}");
    }
    assert!(!w.exists(&w.leftover(PlaceId::MacCaches, NOTES)));
}

#[test]
fn an_identifier_another_application_starts_with_is_never_actionable() {
    // Each of these is installed next to Notes and has an identifier that Notes' identifier
    // is the start of, or the same one from another install source.
    let others = [
        AppSpec::new(
            InstallSource::AppBundle,
            "com.example.notes.helper",
            "Notes Helper",
        ),
        AppSpec::new(InstallSource::AppBundle, "com.example.notesync", "Notesync"),
        AppSpec::new(
            InstallSource::AppBundle,
            "COM.Example.Notes.Pro",
            "Notes Pro",
        ),
        AppSpec::new(InstallSource::PkgReceipt, NOTES, "Notes from a package"),
    ];
    for other in others {
        let builder = FixtureBuilder::new(Platform::Macos)
            .app(mac_app(NOTES, "Notes"))
            .app(other.clone());
        let w = world(builder);
        let engine = w.engine();
        let removal = removed(&engine, &mac(NOTES));
        let scan = engine.scan_leftovers(&removal).unwrap();
        assert_eq!(scan.candidates.len(), 8, "{other:?}");
        for candidate in &scan.candidates {
            assert_eq!(candidate.class, Classification::Protected, "{other:?}");
            assert!(
                candidate
                    .evidence
                    .contradictions
                    .contains(&Contradiction::OtherOwner)
            );
            assert!(!candidate.selectable() && !candidate.preselected());
            assert_eq!(
                engine.plan_cleanup(scan.id, &[candidate.id]),
                Err(EngineError::NotSelectable)
            );
        }
        assert!(all_left(&w, NOTES));
    }
}

#[test]
fn an_application_that_is_back_stops_the_cleanup() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let notes = mac(NOTES);
    let record = w.dir().join("fixture/apps/0001.json");
    let saved = fs::read(&record).unwrap();

    let removal = removed(&engine, &notes);
    let scan = engine.scan_leftovers(&removal).unwrap();
    let plan = plan_all(&engine, &scan);
    // The user installs it again before the plan runs.
    fs::write(&record, &saved).unwrap();
    assert!(engine.inventory().unwrap().find(&notes).is_some());

    let summary = apply(&engine, &plan);
    // Every action was skipped with its reason. That is "skipped", in the answer and in the
    // history, and never "failed": nothing went wrong.
    assert_eq!(summary.outcome, JobOutcome::Skipped);
    assert_eq!(
        engine.history(1).unwrap()[0].job.outcome,
        Some(JobOutcome::Skipped)
    );
    assert_eq!(summary.done, 0);
    for action in &summary.actions {
        assert_eq!(action.result, ActionOutcome::Skipped);
        assert_eq!(
            action.reason,
            Some(Reason::NotRemoved(NotRemoved::StillInstalled))
        );
    }
    assert!(all_left(&w, NOTES));
    assert!(engine.recovery_items().unwrap().is_empty());
    // And no new scan either, with the old proof.
    assert_eq!(
        engine.scan_leftovers(&removal).unwrap_err(),
        EngineError::NotRemoved(NotRemoved::StillInstalled)
    );
}

#[test]
fn an_owner_that_appears_after_the_uninstall_stops_everything() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(selectable(&scan).len(), 8);
    let plan = plan_all(&engine, &scan);

    // After the review an application is installed whose identifier starts with the one that
    // was removed. The proof of the removal does not know it.
    let paint = fs::read_to_string(w.dir().join("fixture/apps/0002.json")).unwrap();
    assert!(paint.contains(PAINT));
    fs::write(
        w.dir().join("fixture/apps/0003.json"),
        paint.replace(PAINT, "com.example.notes.helper"),
    )
    .unwrap();
    assert!(
        engine
            .inventory()
            .unwrap()
            .find(&mac("com.example.notes.helper"))
            .is_some()
    );

    // The plan that was confirmed before does nothing.
    let summary = apply(&engine, &plan);
    assert_eq!(summary.outcome, JobOutcome::Skipped);
    assert!(summary.actions.iter().all(|a| {
        a.result == ActionOutcome::Skipped && a.reason == Some(Reason::Skip(SkipReason::Stale))
    }));
    assert!(all_left(&w, NOTES));
    // And a new scan shows everything as protected.
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(scan.candidates.len(), 8);
    for candidate in &scan.candidates {
        assert_eq!(candidate.class, Classification::Protected);
        assert!(!candidate.selectable());
    }
}

#[test]
fn links_hard_links_and_wrong_kinds_are_never_actionable() {
    let builder = FixtureBuilder::new(Platform::Macos).app(
        AppSpec::new(InstallSource::AppBundle, NOTES, "Notes")
            .leftover(PlaceId::MacLogs)
            .leftover(PlaceId::MacWebKit)
            .leftover(PlaceId::MacPreferences),
    );
    let w = world(builder);
    let home = w.dir().join("home/Library");
    // A link under the exact name, pointing out of the sandbox.
    symlink(w.outside(), home.join("Caches").join(NOTES)).unwrap();
    // A file where the table says folder.
    fs::write(home.join("HTTPStorages").join(NOTES), b"not a folder").unwrap();
    // A folder that holds a file with a second name elsewhere.
    let inside = fs::read_dir(home.join("WebKit").join(NOTES))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.is_file())
        .unwrap();
    fs::hard_link(&inside, w.dir().join("home/second-name")).unwrap();
    // The settings file itself has a second name.
    fs::hard_link(
        home.join("Preferences").join(format!("{NOTES}.plist")),
        w.dir().join("home/second-plist"),
    )
    .unwrap();

    let engine = w.engine();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let get = |place: PlaceId| {
        scan.candidates
            .iter()
            .find(|c| c.place == Some(place))
            .unwrap()
    };
    assert_eq!(scan.candidates.len(), 5);
    let link = get(PlaceId::MacCaches);
    assert_eq!(link.class, Classification::Protected);
    assert_eq!(link.blocked, Some(SkipReason::IsSymlink));
    assert_eq!(get(PlaceId::MacHttpStorages).class, Classification::Unknown);
    assert_eq!(
        get(PlaceId::MacWebKit).blocked,
        Some(SkipReason::HardLinked)
    );
    assert_eq!(
        get(PlaceId::MacPreferences).blocked,
        Some(SkipReason::HardLinked)
    );
    let good = get(PlaceId::MacLogs);
    assert!(good.selectable());
    assert_eq!(selectable(&scan).len(), 1);

    let done = apply(&engine, &plan_all(&engine, &scan));
    assert_eq!(done.done, 1);
    assert!(home.join("Caches").join(NOTES).is_symlink());
    assert!(home.join("HTTPStorages").join(NOTES).is_file());
    assert!(home.join("WebKit").join(NOTES).is_dir());
    assert!(
        home.join("Preferences")
            .join(format!("{NOTES}.plist"))
            .is_file()
    );
    w.outside_is_untouched();
}

#[test]
fn the_engines_own_folder_is_never_a_candidate() {
    // The data folder lies where a leftover of the application would lie.
    let builder = FixtureBuilder::new(Platform::Macos).app(
        AppSpec::new(InstallSource::AppBundle, NOTES, "Notes")
            .leftover(PlaceId::MacLogs)
            .leftover(PlaceId::MacApplicationSupport),
    );
    let w = world(builder);
    let as_leftover = w.leftover(PlaceId::MacCaches, NOTES);
    let config = EngineConfig::new(as_leftover.clone());
    let engine = Engine::open(config, w.adapter(), permit(), w.ports()).unwrap();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let places: Vec<_> = scan.candidates.iter().map(|c| c.place.unwrap()).collect();
    assert_eq!(places, [PlaceId::MacApplicationSupport, PlaceId::MacLogs]);
    let done = apply(&engine, &plan_all(&engine, &scan));
    assert_eq!(done.done, 2);
    // After the first job the recovery folder exists. It is still not a candidate.
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert!(scan.candidates.is_empty());
    assert!(w.exists(&as_leftover.join("recovery").unwrap()));
    drop(engine);

    // The data folder lies inside a leftover: that leftover holds it and is left out too.
    let builder = FixtureBuilder::new(Platform::Macos).app(mac_app(NOTES, "Notes"));
    let w = world(builder);
    let holder = w.leftover(PlaceId::MacApplicationSupport, NOTES);
    let config = EngineConfig::new(holder.join("engine-data").unwrap());
    let engine = Engine::open(config, w.adapter(), permit(), w.ports()).unwrap();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(scan.candidates.len(), 7);
    assert!(scan.candidates.iter().all(|c| c.path != holder));
    let done = apply(&engine, &plan_all(&engine, &scan));
    assert_eq!(done.done, 7);
    assert!(w.exists(&holder));
    assert_eq!(engine.recovery_items().unwrap().len(), 7);
    drop(engine);

    // The data folder is a whole place of the table: nothing in it is a leftover.
    let builder = FixtureBuilder::new(Platform::Macos).app(mac_app(NOTES, "Notes"));
    let w = world(builder);
    let config = EngineConfig::new(rel("home/Library/Caches"));
    let engine = Engine::open(config, w.adapter(), permit(), w.ports()).unwrap();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(scan.candidates.len(), 7);
    assert!(
        scan.candidates
            .iter()
            .all(|c| c.place != Some(PlaceId::MacCaches))
    );
    assert_eq!(apply(&engine, &plan_all(&engine, &scan)).done, 7);
    assert!(w.exists(&w.leftover(PlaceId::MacCaches, NOTES)));
}

/// A release build may get a real adapter one day. A debug build never does.
#[cfg(debug_assertions)]
mod debug_gate {
    use super::*;
    use spidercleaner_engine::EnginePorts;
    use spidercleaner_platform::{AdapterKind, PlatformAdapter};

    /// An adapter that claims to talk to a real system.
    struct Pretender(Arc<dyn PlatformAdapter>);

    impl PlatformAdapter for Pretender {
        fn kind(&self) -> AdapterKind {
            AdapterKind::System
        }
        fn platform(&self) -> Platform {
            self.0.platform()
        }
        fn root(&self) -> &Arc<spidercleaner_fsops::FsRoot> {
            self.0.root()
        }
        fn home(&self) -> &spidercleaner_core::RelPath {
            self.0.home()
        }
        fn inventory(&self) -> Result<Inventory, PlatformError> {
            self.0.inventory()
        }
        fn preflight(
            &self,
            app: &spidercleaner_core::AppKey,
        ) -> Result<spidercleaner_core::Preflight, PlatformError> {
            self.0.preflight(app)
        }
        fn native_uninstall(
            &self,
            permit: &spidercleaner_core::MutationPermit,
            app: &spidercleaner_core::AppRecord,
            cancel: &CancelToken,
        ) -> Result<NativeOutcome, PlatformError> {
            self.0.native_uninstall(permit, app, cancel)
        }
    }

    #[test]
    fn a_debug_build_opens_only_on_the_fixture_adapter() {
        let w = world(two_mac_apps());
        let config = EngineConfig::new(w.fixture.data_dir().clone());
        let pretender: Arc<dyn PlatformAdapter> = Arc::new(Pretender(w.adapter()));
        let refused = Engine::open(config, pretender, permit(), EnginePorts::system());
        assert_eq!(refused.unwrap_err(), EngineError::NotASandbox);
        assert!(!w.dir().join("data/engine.lock").exists());
    }
}

#[test]
fn a_data_folder_that_cannot_be_ours_is_refused() {
    let w = world(two_mac_apps());
    let open = |dir: spidercleaner_core::RelPath| {
        Engine::open(EngineConfig::new(dir), w.adapter(), permit(), w.ports()).map(|_| ())
    };
    assert_eq!(
        open(spidercleaner_core::RelPath::root()),
        Err(EngineError::BadDataDir)
    );
    fs::write(w.dir().join("home/a-file"), b"x").unwrap();
    assert_eq!(open(rel("home/a-file")), Err(EngineError::BadDataDir));
    // A link to a folder outside the sandbox.
    symlink(w.outside(), w.dir().join("home/link")).unwrap();
    assert_eq!(open(rel("home/link")), Err(EngineError::BadDataDir));
    assert_eq!(
        open(rel("home/link/data")),
        Err(EngineError::Fs(spidercleaner_fsops::FsError::SymlinkInPath))
    );
    // A database that is a link is not opened through it.
    fs::write(w.outside().join("other.db"), b"").unwrap();
    fs::create_dir(w.dir().join("home/linked-db")).unwrap();
    symlink(
        w.outside().join("other.db"),
        w.dir().join("home/linked-db/spidercleaner.db"),
    )
    .unwrap();
    assert_eq!(open(rel("home/linked-db")), Err(EngineError::BadDataDir));
    assert_eq!(fs::read(w.outside().join("other.db")).unwrap(), b"");
    fs::remove_file(w.outside().join("other.db")).unwrap();
    w.outside_is_untouched();
    // A missing parent is not created.
    assert_eq!(
        open(rel("home/missing/data")),
        Err(EngineError::Fs(spidercleaner_fsops::FsError::NotFound))
    );
    // A new folder below an existing one is.
    assert_eq!(open(rel("home/new-data")), Ok(()));
    assert!(w.dir().join("home/new-data/spidercleaner.db").is_file());
}

/// The copy of a scan that a caller holds is for showing. Changing it changes no plan.
#[test]
fn a_scan_that_was_changed_or_made_up_leads_to_no_other_plan() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let limits = spidercleaner_fsops::TreeLimits::default();

    // The caller's copy now says that Paint's cache and a folder of the user are Notes's
    // cache. Paint is installed.
    let documents = rel("home/Documents");
    fs::create_dir(w.path(&documents)).unwrap();
    fs::write(w.path(&documents).join("thesis.txt"), b"years of work").unwrap();
    let paint_cache = w.leftover(PlaceId::MacCaches, PAINT);
    let notes_cache = w.leftover(PlaceId::MacCaches, NOTES);
    let cache_id = scan
        .candidates
        .iter()
        .find(|c| c.path == notes_cache)
        .unwrap()
        .id;
    for target in [&paint_cache, &documents] {
        let mut forged = scan.clone();
        let cache = forged
            .candidates
            .iter_mut()
            .find(|c| c.id == cache_id)
            .unwrap();
        cache.path = target.clone();
        cache.fingerprint = Some(w.fixture.root().fingerprint(target, limits).unwrap());
        // By its own fields the forged candidate still looks fine. That is why nothing
        // outside the engine is trusted.
        assert!(cache.selectable());

        // The engine plans from the scan it kept. The plan names the real place.
        let plan = engine.plan_cleanup(forged.id, &[cache_id]).unwrap();
        let [PlanAction::Quarantine { path, .. }] = plan.body().actions.as_slice() else {
            panic!("{:?}", plan.body().actions);
        };
        assert_eq!(path, &notes_cache);
        engine.discard_plan(plan.body().id).unwrap();
    }
    // A scan the engine never made, or made in another process, is unknown.
    assert_eq!(
        engine.plan_cleanup(
            spidercleaner_core::ScanId::from_u128(u128::MAX),
            &[cache_id]
        ),
        Err(EngineError::UnknownScan)
    );
    let later = w.engine();
    assert_eq!(
        later.plan_cleanup(scan.id, &[cache_id]),
        Err(EngineError::UnknownScan)
    );

    let summary = apply(&engine, &plan_all(&engine, &scan));
    assert_eq!(summary.outcome, JobOutcome::Completed);
    assert_eq!(summary.done, 8);
    // Paint and the user's folder are as they were.
    assert!(all_left(&w, PAINT));
    assert_eq!(
        fs::read(w.path(&documents).join("thesis.txt")).unwrap(),
        b"years of work"
    );
    assert!(engine.inventory().unwrap().find(&mac(PAINT)).is_some());
    w.outside_is_untouched();
}

#[test]
fn an_engine_keeps_a_limited_number_of_scans() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let removal = removed(&engine, &mac(NOTES));
    let first = engine.scan_leftovers(&removal).unwrap();
    for _ in 0..spidercleaner_engine::MAX_KEPT_SCANS {
        engine.scan_leftovers(&removal).unwrap();
    }
    let chosen: Vec<_> = first.candidates.iter().map(|c| c.id).collect();
    assert_eq!(
        engine.plan_cleanup(first.id, &chosen),
        Err(EngineError::UnknownScan)
    );
    let newest = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(apply(&engine, &plan_all(&engine, &newest)).done, 8);
}
