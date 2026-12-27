//! `AppCore` with the fixture adapter in a temp folder, a consent that answers by itself and
//! events that are only recorded. No window, no Tauri.

use super::*;
use crate::consent::fake::FakeConsent;
use crate::dto::{CandidateView, DataPlaceView, JobKindView, JobResultView, PlanActionView};
use crate::events::fake::Recorded;
use spidercleaner_core::{
    AppId, DEV_IDENTIFIER, InstallSource, JobOutcome, NotRemoved, PLAN_TTL_MS, PlanState,
    RELEASE_IDENTIFIER, Scope,
};
use spidercleaner_engine::EntryState;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const T: u64 = 1_798_100_000_000;
/// Uninstalls cleanly, and no other sample application has an identifier that starts with its.
const CALENDAR: &str = "Brightmere Calendar";

/// How a path below the home folder starts, as this system writes it.
const TILDE: &str = if cfg!(windows) { "~\\" } else { "~/" };

struct TestClock(AtomicU64);

impl Clock for TestClock {
    fn now_unix_ms(&self) -> u64 {
        // Every reading is later than the one before, as on a real clock.
        self.0.fetch_add(1, Ordering::SeqCst)
    }
}

struct World {
    /// The app data folder: `<temp>/io.spidercleaner.desktop.dev`.
    dir: PathBuf,
    consent: Arc<FakeConsent>,
    events: Arc<Recorded>,
    clock: Arc<TestClock>,
    core: Arc<AppCore>,
    /// Last, so that it is dropped last: Windows cannot remove a folder while a handle
    /// into it is open.
    _tmp: tempfile::TempDir,
}

/// A link to a folder. On Windows the test user needs the right to make links (an
/// administrator, or Developer Mode).
fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(target, link)
        .expect("the test user may make links (administrator or Developer Mode)");
}

fn temp() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    (tmp, base)
}

fn start(tmp: tempfile::TempDir, dir: PathBuf, identifier: &str, answer: bool) -> World {
    let consent = FakeConsent::says(answer);
    let events = Arc::new(Recorded::default());
    let clock = Arc::new(TestClock(AtomicU64::new(T)));
    let core = AppCore::start(CoreParts {
        safety: BuildSafety::current(identifier),
        app_data_dir: dir.clone(),
        system_dirs: None,
        consent: Arc::clone(&consent) as Arc<dyn Consent>,
        events: Arc::clone(&events) as Arc<dyn Events>,
        clock: Arc::clone(&clock) as Arc<dyn Clock>,
    });
    World {
        _tmp: tmp,
        dir,
        consent,
        events,
        clock,
        core,
    }
}

/// A development run that says yes to every dialog.
fn world() -> World {
    let (tmp, base) = temp();
    start(tmp, base.join(DEV_IDENTIFIER), DEV_IDENTIFIER, true)
}

impl World {
    fn sandbox(&self) -> PathBuf {
        self.dir.join(sample::SANDBOX_DIR)
    }

    fn app(&self, name: &str) -> AppKey {
        let apps = self.core.list_apps().unwrap().apps;
        apps.into_iter()
            .find(|a| a.name == name)
            .unwrap_or_else(|| panic!("no sample application {name}"))
            .key
    }

    fn installed(&self, name: &str) -> bool {
        self.core
            .list_apps()
            .unwrap()
            .apps
            .iter()
            .any(|a| a.name == name)
    }

    fn engine(&self) -> Arc<sample::Opened> {
        self.core.system().unwrap()
    }

    /// Plans and runs an uninstall. The consent decides.
    fn uninstall(&self, name: &str) -> RunOutcomeView {
        let plan = self
            .core
            .plan_uninstall(&self.app(name), UninstallChoice::default())
            .unwrap();
        self.core.run_plan(plan.id).unwrap()
    }

    /// A verified uninstall. Returns its job.
    fn removed(&self, name: &str) -> JobId {
        match self.uninstall(name) {
            RunOutcomeView::Finished { result } => match *result {
                JobResultView::Uninstall(view) => {
                    assert!(view.verified_removed, "{view:?}");
                    view.job
                }
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }

    /// Uninstalls, scans and moves every selectable leftover. Returns the items.
    fn cleaned(&self, name: &str) -> Vec<ItemId> {
        let job = self.removed(name);
        let scan = self.core.scan_leftovers(job).unwrap();
        let chosen: Vec<CandidateId> = scan
            .candidates
            .iter()
            .filter(|c| c.selectable)
            .map(|c| c.id)
            .collect();
        assert!(!chosen.is_empty());
        let plan = self.core.plan_cleanup(scan.id, &chosen).unwrap();
        let done = finished(self.core.run_plan(plan.id).unwrap());
        let JobResultView::Cleanup(view) = done else {
            panic!("{done:?}")
        };
        assert_eq!(view.outcome, JobOutcome::Completed);
        self.core
            .list_recovery()
            .unwrap()
            .items
            .iter()
            .map(|i| i.item)
            .collect()
    }

    fn job_states(&self) -> Vec<Option<RunningJobView>> {
        self.events
            .app_states
            .lock()
            .unwrap()
            .iter()
            .map(|state| state.job.clone())
            .collect()
    }
}

fn finished(outcome: RunOutcomeView) -> JobResultView {
    match outcome {
        RunOutcomeView::Finished { result } => *result,
        RunOutcomeView::Declined { plan } => panic!("declined {plan}"),
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, IpcError>) -> ErrorCode {
    result.unwrap_err().code
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

// ---- the mode ----

#[test]
fn only_a_development_identifier_gets_sample_data() {
    use ModeDecision::{Sample, System, Unavailable};
    use UnavailableReason::{NoAdapter, SampleUnsupported};
    for platform in [
        Some(Platform::Macos),
        Some(Platform::Linux),
        Some(Platform::Windows),
        None,
    ] {
        for can_sandbox in [true, false] {
            // A released identifier that the gate does not let at real folders: never sample
            // data, on any system, in any kind of build.
            assert_eq!(
                decide_mode(false, false, platform, can_sandbox),
                Unavailable(NoAdapter)
            );
            let dev = decide_mode(true, false, platform, can_sandbox);
            match platform {
                Some(platform) if can_sandbox => assert_eq!(dev, Sample(platform)),
                _ => assert_eq!(dev, Unavailable(SampleUnsupported)),
            }
            // The gate says yes: the real system, and never the sample data. (The gate never
            // says yes to a development identifier. If it did, the answer would be the same.)
            for dev_identifier in [false, true] {
                let real = decide_mode(dev_identifier, true, platform, can_sandbox);
                match platform {
                    Some(platform) => assert_eq!(real, System(platform)),
                    None => assert_eq!(real, Unavailable(NoAdapter)),
                }
            }
        }
    }
}

#[test]
fn every_pair_of_build_kind_and_identifier_has_its_mode() {
    // The decision follows the identifier and the gate. A debug build with the released
    // identifier does not even start (`must_not_start`), and if it did, it would show "not
    // available", not sample data. Only a release build under the released identifier gets
    // the real system.
    for identifier in [RELEASE_IDENTIFIER, DEV_IDENTIFIER, "io.example.other"] {
        let safety = BuildSafety::current(identifier);
        let decision = decide_mode(
            safety.dev_identifier(),
            safety.may_act_on_real_roots(),
            Platform::current(),
            CAN_SANDBOX,
        );
        if identifier == DEV_IDENTIFIER {
            assert!(matches!(decision, ModeDecision::Sample(_)));
            // And the gate keeps such a build away from real folders and from updates.
            assert!(!safety.may_act_on_real_roots());
        } else if identifier == RELEASE_IDENTIFIER && !cfg!(debug_assertions) {
            assert!(safety.may_act_on_real_roots());
            assert!(matches!(decision, ModeDecision::System(_)));
        } else {
            assert!(!safety.may_act_on_real_roots());
            assert_eq!(
                decision,
                ModeDecision::Unavailable(UnavailableReason::NoAdapter)
            );
        }
    }
}

#[test]
fn a_released_identifier_without_its_folders_has_no_engine_and_creates_nothing() {
    let (tmp, base) = temp();
    let dir = base.join(RELEASE_IDENTIFIER);
    // No home folder and no data folder are named here, so even a release test build, whose
    // gate says yes, opens nothing of the computer it runs on.
    let w = start(tmp, dir.clone(), RELEASE_IDENTIFIER, true);
    let reason = if cfg!(debug_assertions) {
        "no-adapter"
    } else {
        "open-failed"
    };
    assert_eq!(
        serde_json::to_value(w.core.state()).unwrap(),
        serde_json::json!({
            "engine": {"mode": "unavailable", "reason": reason, "canResetSample": false},
            "job": null
        })
    );
    // No sample application is ever shown as if it were real: every list is refused.
    assert_eq!(code(w.core.list_apps()), ErrorCode::Unavailable);
    assert_eq!(code(w.core.list_removals()), ErrorCode::Unavailable);
    assert_eq!(code(w.core.list_recovery()), ErrorCode::Unavailable);
    assert_eq!(code(w.core.list_history(10)), ErrorCode::Unavailable);
    let key = AppKey {
        source: InstallSource::AppBundle,
        scope: Scope::CurrentUser,
        id: AppId::new("com.example.lumavane.notes").unwrap(),
    };
    assert_eq!(
        code(w.core.plan_uninstall(&key, UninstallChoice::default())),
        ErrorCode::Unavailable
    );
    assert_eq!(
        code(w.core.run_plan(PlanId::from_u128(1))),
        ErrorCode::Unavailable
    );
    assert_eq!(code(w.core.rebuild_journal()), ErrorCode::Unavailable);
    assert_eq!(code(w.core.reset_sample_data()), ErrorCode::SampleOnly);
    assert_eq!(code(w.core.sample_play_restart()), ErrorCode::SampleOnly);
    // A refresh is the state again, not an error.
    assert_eq!(w.core.refresh().unwrap(), w.core.state());
    assert!(!w.core.cancel_job());
    // Nothing was asked and nothing was created, not even the data folder.
    assert_eq!(w.consent.count(), 0);
    assert!(!dir.exists());
    assert!(names_in(dir.parent().unwrap()).is_empty());
}

/// What the window is told after a start on a full disk: its own reason, no engine, no reset
/// (a reset would need room too) and no question to the user.
#[test]
fn a_full_disk_at_the_start_is_its_own_reason_and_offers_no_reset() {
    let w = world();
    w.core
        .install(EngineState::Unavailable(UnavailableReason::DiskFull));
    assert_eq!(
        serde_json::to_value(w.core.state()).unwrap(),
        serde_json::json!({
            "engine": {"mode": "unavailable", "reason": "disk-full", "canResetSample": false},
            "job": null
        })
    );
    assert_eq!(code(w.core.list_apps()), ErrorCode::Unavailable);
    assert_eq!(code(w.core.list_recovery()), ErrorCode::Unavailable);
    assert_eq!(w.core.refresh().unwrap(), w.core.state());
    assert_eq!(w.consent.count(), 0);
}

/// The window offers no reset on a full disk, and a call that does not come from a button is
/// refused as well. This is a development build with a test folder that was built before:
/// the reset must not set it aside, open a dialog or change the state.
#[test]
fn a_reset_called_directly_on_a_full_disk_is_refused_and_touches_nothing() {
    let w = world();
    assert!(matches!(
        w.core.state().engine,
        EngineStateView::Sample { .. }
    ));
    let folders = names_in(&w.dir);
    let in_sandbox = names_in(&w.sandbox());
    w.core
        .install(EngineState::Unavailable(UnavailableReason::DiskFull));
    let full = w.core.state();

    for _ in 0..2 {
        assert_eq!(code(w.core.reset_sample_data()), ErrorCode::SampleOnly);
        assert_eq!(code(w.core.sample_play_restart()), ErrorCode::SampleOnly);
    }
    // Refused before the slot, the dialog and the folder.
    assert!(!w.core.slot_taken());
    assert_eq!(w.consent.count(), 0);
    assert_eq!(w.core.state(), full);
    assert_eq!(
        full.engine,
        EngineStateView::Unavailable {
            reason: UnavailableReason::DiskFull,
            can_reset_sample: false
        }
    );
    assert_eq!(names_in(&w.dir), folders);
    assert_eq!(names_in(&w.sandbox()), in_sandbox);
    // The same for every start without an engine that is not a damaged test folder.
    for reason in [
        UnavailableReason::OpenFailed,
        UnavailableReason::SampleUnsupported,
        UnavailableReason::HomeNotLocal,
        UnavailableReason::NoAdapter,
    ] {
        w.core.install(EngineState::Unavailable(reason));
        assert_eq!(code(w.core.reset_sample_data()), ErrorCode::SampleOnly);
        assert_eq!(w.consent.count(), 0);
    }
    assert_eq!(names_in(&w.dir), folders);
}

#[test]
fn a_development_identifier_in_another_folder_opens_nothing() {
    let (tmp, base) = temp();
    let dir = base.join("somewhere-else");
    let w = start(tmp, dir.clone(), DEV_IDENTIFIER, true);
    assert_eq!(
        w.core.state().engine,
        EngineStateView::Unavailable {
            reason: UnavailableReason::OpenFailed,
            can_reset_sample: false
        }
    );
    assert_eq!(code(w.core.reset_sample_data()), ErrorCode::SampleOnly);
    assert!(!dir.exists());
}

#[test]
fn a_debug_build_has_no_way_to_a_real_adapter() {
    // The platform crate compiles its real module into release builds only. A debug build
    // lists the fixture adapter and nothing else.
    #[cfg(debug_assertions)]
    assert_eq!(
        spidercleaner_platform::adapter_kinds(),
        [spidercleaner_platform::AdapterKind::Fixture]
    );
    // A debug build gets no permit for real folders, whatever identifier it is given.
    #[cfg(debug_assertions)]
    for identifier in [RELEASE_IDENTIFIER, DEV_IDENTIFIER] {
        assert!(
            BuildSafety::current(identifier)
                .real_roots_permit()
                .is_err()
        );
    }
    // And a development identifier gets none in any build.
    assert!(
        BuildSafety::current(DEV_IDENTIFIER)
            .real_roots_permit()
            .is_err()
    );
    // The app layer asks for one in one file only, `system_mode.rs`, which is compiled into
    // release builds only and is not on the list below. No other file asks for a permit for
    // real folders, names the shared binding, a system adapter kind, the function that opens a
    // real root, or the `real` module of an adapter crate. The needles are put together here
    // so that this file does not hold them.
    let permit = ["real", "roots", "permit"].join("_");
    let module = ["spidercleaner_platform", "system"].join("::");
    let kind = ["AdapterKind", "System"].join("::");
    let open_real = ["open", "real"].join("_");
    let binding = ["real", "open"].join("::");
    let adapter_crate = ["spidercleaner", "adapter", ""].join("_");
    for (file, source) in [
        ("lib.rs", include_str!("../lib.rs")),
        ("commands.rs", include_str!("../commands.rs")),
        ("core_state.rs", include_str!("../core_state.rs")),
        ("sample.rs", include_str!("../sample.rs")),
        ("consent.rs", include_str!("../consent.rs")),
        ("views.rs", include_str!("../views.rs")),
        ("observer.rs", include_str!("../observer.rs")),
        ("relaunch.rs", include_str!("../relaunch.rs")),
        ("updater.rs", include_str!("../updater.rs")),
        ("settings.rs", include_str!("../settings.rs")),
        ("about.rs", include_str!("../about.rs")),
        ("events.rs", include_str!("../events.rs")),
        ("icons.rs", include_str!("../icons.rs")),
        ("sizes.rs", include_str!("../sizes.rs")),
        ("menu.rs", include_str!("../menu.rs")),
        ("dto.rs", include_str!("../dto.rs")),
        ("main.rs", include_str!("../main.rs")),
    ] {
        for needle in [
            &permit,
            &module,
            &kind,
            &open_real,
            &binding,
            &adapter_crate,
        ] {
            assert!(!source.contains(needle.as_str()), "{file} names {needle}");
        }
    }
    // Every source file of the app is either on that list or is the one release-only file (or
    // a file of tests, or the dialog of one system). A new file cannot slip past this test.
    let listed = [
        "about.rs",
        "commands.rs",
        "consent.rs",
        "core_state.rs",
        "dto.rs",
        "events.rs",
        "icons.rs",
        "lib.rs",
        "main.rs",
        "menu.rs",
        "observer.rs",
        "relaunch.rs",
        "sample.rs",
        "settings.rs",
        "sizes.rs",
        "updater.rs",
        "views.rs",
    ];
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut others: Vec<String> = fs::read_dir(&src)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_type().unwrap().is_file())
        .map(|entry| entry.file_name().into_string().unwrap())
        .filter(|name| !listed.contains(&name.as_str()))
        .collect();
    others.sort();
    assert_eq!(others, ["debug_deps.rs", "system_mode.rs"]);
    // `debug_deps.rs` only tells cargo that the crates of the release-only file are not
    // forgotten. Each of its lines gives a crate no name at all.
    for line in include_str!("../debug_deps.rs").lines() {
        let line = line.trim();
        let harmless = line.is_empty()
            || line.starts_with("//!")
            || line.starts_with("#[cfg(target_os = ")
            || (line.starts_with("use spidercleaner_") && line.ends_with(" as _;"));
        assert!(harmless, "debug_deps.rs: {line}");
    }
    // The one release-only file is declared behind the build kind, and only there.
    let lib = include_str!("../lib.rs");
    let declared = "#[cfg(not(debug_assertions))]\npub mod system_mode;";
    assert!(lib.contains(declared));
    assert_eq!(lib.matches("mod system_mode").count(), 1);
    // And it is used from one place, itself behind the build kind.
    let core = include_str!("../core_state.rs");
    assert_eq!(core.matches("crate::system_mode::").count(), 1);
    let at = core.find("crate::system_mode::").unwrap();
    let before = &core[..at];
    let gate = before.rfind("#[cfg(not(debug_assertions))]").unwrap();
    assert!(
        !before[gate..].contains("\n    }\n"),
        "the use of system_mode is not inside the gated function"
    );
}

/// The module of the real system does not exist in a debug build: naming it does not compile.
/// The doc test of `lib.rs` proves that. This one proves the other half in the same build: a
/// debug build that is asked for the real system opens nothing.
#[cfg(debug_assertions)]
#[test]
fn a_debug_build_asked_for_the_real_system_opens_nothing() {
    let (tmp, base) = temp();
    let home = base.join("home");
    fs::create_dir(&home).unwrap();
    let consent = FakeConsent::says(true);
    let core = AppCore::start(CoreParts {
        safety: BuildSafety::current(RELEASE_IDENTIFIER),
        app_data_dir: base.join(RELEASE_IDENTIFIER),
        system_dirs: Some(SystemDirs {
            home: home.clone(),
            data: home.join("data"),
        }),
        consent: Arc::clone(&consent) as Arc<dyn Consent>,
        events: Arc::new(Recorded::default()) as Arc<dyn Events>,
        clock: Arc::new(TestClock(AtomicU64::new(T))) as Arc<dyn Clock>,
    });
    assert_eq!(
        core.state().engine,
        EngineStateView::Unavailable {
            reason: UnavailableReason::NoAdapter,
            can_reset_sample: false
        }
    );
    assert_eq!(code(core.list_apps()), ErrorCode::Unavailable);
    assert!(names_in(&home).is_empty());
    drop(tmp);
}

// ---- the sample system ----

#[test]
fn a_development_run_shows_made_up_applications_from_its_own_test_folder() {
    let w = world();
    let state = w.core.state();
    let EngineStateView::Sample {
        platform,
        read_only,
        journal_damaged,
        sandbox_path,
        ..
    } = &state.engine
    else {
        panic!("{state:?}")
    };
    assert_eq!(Some(*platform), Platform::current());
    assert!(!read_only && journal_damaged.is_none());
    assert_eq!(Path::new(sandbox_path), w.sandbox());
    assert!(state.job.is_none());

    let apps = w.core.list_apps().unwrap();
    assert!(apps.sample && apps.complete);
    assert!(apps.apps.len() >= 12);
    assert!(apps.apps.iter().any(|a| a.name == "Lumavane Notes"));
    assert!(w.core.list_removals().unwrap().removed.is_empty());
    let recovery = w.core.list_recovery().unwrap();
    assert_eq!(recovery.source, RecoverySource::Journal);
    assert!(recovery.items.is_empty());
    assert!(w.core.list_history(200).unwrap().jobs.is_empty());
    // Only the test folder was made in the data folder.
    assert_eq!(names_in(&w.dir), [sample::SANDBOX_DIR]);
}

// ---- consent ----

#[test]
fn a_plan_that_is_not_waiting_cannot_run() {
    let w = world();
    assert_eq!(
        code(w.core.run_plan(PlanId::from_u128(77))),
        ErrorCode::UnknownPlan
    );
    // A plan the engine holds but Rust did not keep for a confirmation cannot run either.
    let system = w.engine();
    let stray = system.engine.plan_uninstall(&w.app(CALENDAR)).unwrap();
    assert_eq!(
        code(w.core.run_plan(stray.body().id)),
        ErrorCode::UnknownPlan
    );
    assert_eq!(w.consent.count(), 0);
    assert!(w.installed(CALENDAR));
    assert!(w.core.list_history(10).unwrap().jobs.is_empty());
}

#[test]
fn a_no_discards_the_plan_and_changes_nothing() {
    let w = world();
    w.consent.set(|_| false);
    let plan = w
        .core
        .plan_uninstall(&w.app(CALENDAR), UninstallChoice::default())
        .unwrap();
    assert_eq!(w.core.waiting_plans(), [plan.id]);
    let outcome = w.core.run_plan(plan.id).unwrap();
    assert_eq!(outcome, RunOutcomeView::Declined { plan: plan.id });
    assert_eq!(w.consent.count(), 1);
    assert!(w.installed(CALENDAR));
    assert!(w.core.list_history(10).unwrap().jobs.is_empty());
    assert!(!w.core.slot_taken());
    // The plan can never be started: Rust forgot it and the engine discarded it.
    assert!(w.core.waiting_plans().is_empty());
    let (_, state) = w.engine().engine.plan(plan.id).unwrap().unwrap();
    assert_eq!(state, PlanState::Discarded);
    w.consent.set(|_| true);
    assert_eq!(code(w.core.run_plan(plan.id)), ErrorCode::UnknownPlan);
    assert_eq!(w.consent.count(), 1);
    // No job state was ever announced.
    assert!(w.job_states().iter().all(Option::is_none));
}

#[test]
fn a_yes_runs_the_plan_and_the_dialog_showed_what_rust_holds() {
    let w = world();
    let key = w.app(CALENDAR);
    let plan = w
        .core
        .plan_uninstall(&key, UninstallChoice::default())
        .unwrap();
    assert_eq!(plan.kind, PlanKind::Uninstall);
    assert_eq!(plan.app.as_ref().unwrap().name.as_deref(), Some(CALENDAR));
    assert_eq!(
        plan.actions,
        [PlanActionView::NativeUninstall {
            app: key.clone(),
            name: Some(CALENDAR.into()),
            version: Some("1.9.2".into()),
        }]
    );

    let result = finished(w.core.run_plan(plan.id).unwrap());
    let JobResultView::Uninstall(view) = result else {
        panic!("{result:?}")
    };
    assert!(view.verified_removed);
    assert_eq!(view.outcome, JobOutcome::Completed);
    assert_eq!(view.plan, plan.id);
    assert_eq!(view.app.name.as_deref(), Some(CALENDAR));
    assert!(view.verified_at_ms.is_some() && view.reason.is_none());
    assert!(!w.installed(CALENDAR));

    // One dialog, made in Rust: the name from Rust's list, the test folder, the digest.
    assert_eq!(w.consent.count(), 1);
    let prompt = w.consent.last();
    assert_eq!(prompt.title, format!("Uninstall {CALENDAR}?"));
    assert!(prompt.body.starts_with(&format!(
        "Sample data. ~ is the test folder {}. Nothing else on this computer is changed.",
        w.sandbox().join("home").display()
    )));
    assert!(prompt.body.contains(&format!("Identifier: {}", key.id)));
    let digits: String = plan.digest.as_str().chars().take(8).collect();
    assert!(prompt.body.ends_with(&format!("Plan {digits}")));

    // The window heard: a job started, then none runs.
    let jobs = w.job_states();
    let started = jobs.iter().flatten().next().unwrap();
    assert_eq!(started.plan, plan.id);
    assert_eq!(started.kind, JobKindView::Uninstall);
    assert_eq!((started.done, started.total), (0, 1));
    assert!(started.job.is_none() && !started.cancel_requested);
    assert_eq!(jobs.last(), Some(&None));
    assert!(!w.core.slot_taken());
    // And the progress of the engine was passed on.
    let progress = w.events.progress.lock().unwrap().clone();
    assert!(progress.iter().any(|p| p.job == view.job));

    // A plan runs once.
    assert_eq!(code(w.core.run_plan(plan.id)), ErrorCode::UnknownPlan);
    assert_eq!(w.consent.count(), 1);
}

#[test]
fn while_the_dialog_is_open_nothing_else_starts_and_rusts_copy_is_what_runs() {
    let w = world();
    let first = w
        .core
        .plan_uninstall(&w.app(CALENDAR), UninstallChoice::default())
        .unwrap();
    let other = w
        .core
        .plan_uninstall(&w.app("Lumavane Notes"), UninstallChoice::default())
        .unwrap();
    // The window asks for another plan while the person still reads the first dialog.
    let seen: Arc<Mutex<Vec<ErrorCode>>> = Arc::default();
    let core = Arc::clone(&w.core);
    let key = w.app("Tidewick Mail");
    let log = Arc::clone(&seen);
    w.consent.set(move |prompt| {
        assert!(prompt.title.contains(CALENDAR));
        assert!(core.slot_taken());
        // No job is shown as running before the answer.
        assert!(core.state().job.is_none());
        let mut log = log.lock().unwrap();
        log.push(core.run_plan(other.id).unwrap_err().code);
        log.push(
            core.plan_uninstall(&key, UninstallChoice::default())
                .unwrap_err()
                .code,
        );
        log.push(core.reset_sample_data().unwrap_err().code);
        log.push(core.rebuild_journal().unwrap_err().code);
        log.push(core.sample_play_restart().unwrap_err().code);
        log.push(core.refresh().unwrap_err().code);
        log.push(core.scan_leftovers(JobId::from_u128(1)).unwrap_err().code);
        assert!(!core.cancel_job());
        true
    });
    let result = finished(w.core.run_plan(first.id).unwrap());
    assert_eq!(*seen.lock().unwrap(), [ErrorCode::JobRunning; 7]);
    // The first plan ran. The other one was not touched and still waits.
    let JobResultView::Uninstall(view) = result else {
        panic!("{result:?}")
    };
    assert_eq!(view.plan, first.id);
    assert!(!w.installed(CALENDAR));
    assert!(w.installed("Lumavane Notes"));
    assert_eq!(w.core.waiting_plans(), [other.id]);
    assert_eq!(w.consent.count(), 1);
    // The answer above holds the core and the core holds the consent: a ring nobody frees,
    // which kept the engine open and the temp folder in place on Windows. Take the answer out.
    w.consent.set(|_| true);
    let core = Arc::downgrade(&w.core);
    drop(w);
    assert!(core.upgrade().is_none(), "the core outlived the test");
}

#[test]
fn a_plan_past_its_time_is_refused_before_anyone_is_asked() {
    let w = world();
    let plan = w
        .core
        .plan_uninstall(&w.app(CALENDAR), UninstallChoice::default())
        .unwrap();
    w.clock.0.fetch_add(PLAN_TTL_MS, Ordering::SeqCst);
    assert_eq!(code(w.core.run_plan(plan.id)), ErrorCode::PlanExpired);
    assert_eq!(w.consent.count(), 0);
    assert!(w.installed(CALENDAR));
    assert!(w.core.waiting_plans().is_empty());
    assert!(!w.core.slot_taken());
}

#[test]
fn a_plan_that_runs_out_while_the_dialog_is_open_does_nothing() {
    let w = world();
    let plan = w
        .core
        .plan_uninstall(&w.app(CALENDAR), UninstallChoice::default())
        .unwrap();
    let clock = Arc::clone(&w.clock);
    w.consent.set(move |_| {
        clock.0.fetch_add(PLAN_TTL_MS, Ordering::SeqCst);
        true
    });
    // The engine checks the time again with its own clock.
    assert_eq!(code(w.core.run_plan(plan.id)), ErrorCode::PlanExpired);
    assert!(w.installed(CALENDAR));
    assert!(!w.core.slot_taken());
    assert_eq!(w.job_states().last(), Some(&None));
}

#[test]
fn at_most_eight_plans_wait_and_the_oldest_is_discarded() {
    let w = world();
    let key = w.app(CALENDAR);
    let ids: Vec<PlanId> = (0..9)
        .map(|_| {
            w.core
                .plan_uninstall(&key, UninstallChoice::default())
                .unwrap()
                .id
        })
        .collect();
    assert_eq!(w.core.waiting_plans(), ids[1..]);
    assert_eq!(code(w.core.run_plan(ids[0])), ErrorCode::UnknownPlan);
    let (_, state) = w.engine().engine.plan(ids[0]).unwrap().unwrap();
    assert_eq!(state, PlanState::Discarded);
    // Leaving a review forgets its plan. An unknown plan is no error.
    w.core.discard_plan(ids[3]);
    w.core.discard_plan(PlanId::from_u128(5));
    assert_eq!(w.core.waiting_plans().len(), 7);
    assert_eq!(code(w.core.run_plan(ids[3])), ErrorCode::UnknownPlan);
    assert_eq!(w.consent.count(), 0);
}

// ---- refusals with a code ----

#[test]
fn refusals_carry_the_code_and_the_detail_the_window_decides_from() {
    let w = world();
    let blocked = w
        .core
        .plan_uninstall(&w.app("Saffrowell Chat"), UninstallChoice::default())
        .unwrap_err();
    assert_eq!(blocked.code, ErrorCode::Blocked);
    assert_eq!(blocked.detail.as_deref(), Some("running"));
    // SpiderCleaner never offers to uninstall itself.
    let own = w
        .core
        .plan_uninstall(&w.app("SpiderCleaner"), UninstallChoice::default())
        .unwrap_err();
    assert_eq!(own.code, ErrorCode::Blocked);
    assert_eq!(own.detail.as_deref(), Some("self-or-runtime"));

    let mut unknown = w.app(CALENDAR);
    unknown.id = AppId::new("com.example.not-installed").unwrap();
    assert_eq!(
        code(w.core.plan_uninstall(&unknown, UninstallChoice::default())),
        ErrorCode::UnknownApp
    );

    assert_eq!(
        code(w.core.plan_cleanup(ScanId::from_u128(1), &[])),
        ErrorCode::NothingSelected
    );
    assert_eq!(code(w.core.plan_restore(&[])), ErrorCode::NothingSelected);
    assert_eq!(code(w.core.plan_purge(&[])), ErrorCode::NothingSelected);
    assert_eq!(
        code(w.core.plan_purge_changed(&[])),
        ErrorCode::NothingSelected
    );
    assert_eq!(
        code(
            w.core
                .plan_cleanup(ScanId::from_u128(1), &[CandidateId::from_u128(2)])
        ),
        ErrorCode::UnknownScan
    );
    assert_eq!(
        code(w.core.plan_restore(&[ItemId::from_u128(9)])),
        ErrorCode::UnknownItem
    );
    assert_eq!(code(w.core.list_history(0)), ErrorCode::BadArgument);
    assert_eq!(code(w.core.list_history(501)), ErrorCode::BadArgument);
    assert!(w.core.list_history(500).is_ok());
    assert_eq!(
        code(w.core.scan_leftovers(JobId::from_u128(4))),
        ErrorCode::RemovalNotOnHand
    );
    assert!(w.core.waiting_plans().is_empty());
    assert_eq!(w.consent.count(), 0);
}

// ---- the flow ----

#[test]
fn an_uninstall_that_is_not_verified_offers_no_leftovers() {
    let w = world();
    // Its uninstaller says it is done, and the application stays in the list.
    let result = finished(w.uninstall("Havenreef Sync"));
    let JobResultView::Uninstall(view) = result else {
        panic!("{result:?}")
    };
    assert!(!view.verified_removed);
    assert_eq!(view.verified_at_ms, None);
    assert_ne!(view.outcome, JobOutcome::Completed);
    assert_eq!(
        view.reason,
        Some(crate::dto::ReasonView::NotRemoved(
            NotRemoved::StillInstalled
        ))
    );
    assert!(w.installed("Havenreef Sync"));
    assert!(w.core.list_removals().unwrap().removed.is_empty());
    assert_eq!(
        code(w.core.scan_leftovers(view.job)),
        ErrorCode::RemovalNotOnHand
    );
    // The history says what happened, with the application's name.
    let history = w.core.list_history(10).unwrap();
    assert_eq!(history.jobs.len(), 1);
    assert_eq!(history.jobs[0].id, view.job);
    assert_eq!(
        history.jobs[0].app.as_ref().unwrap().name.as_deref(),
        Some("Havenreef Sync")
    );
}

#[test]
fn the_whole_flow_from_uninstall_to_restore_and_purge() {
    let w = world();
    let key = w.app(CALENDAR);
    let job = w.removed(CALENDAR);

    let removals = w.core.list_removals().unwrap().removed;
    assert_eq!(removals.len(), 1);
    assert_eq!((removals[0].job, &removals[0].app), (job, &key));
    assert_eq!(removals[0].name, CALENDAR);
    assert!(removals[0].can_scan);

    let scan = w.core.scan_leftovers(job).unwrap();
    assert_eq!(scan.removal, job);
    assert_eq!(scan.app.name.as_deref(), Some(CALENDAR));
    let selectable: Vec<&CandidateView> = scan.candidates.iter().filter(|c| c.selectable).collect();
    // How many there are depends on the played system: one folder for a Flatpak application,
    // several places for a Mac application.
    assert!(!selectable.is_empty(), "{:?}", scan.candidates);
    for candidate in &scan.candidates {
        assert!(candidate.display_path.starts_with(TILDE), "{candidate:?}");
        // Only a verified cache starts checked.
        if candidate.preselected {
            assert!(candidate.selectable);
            assert_eq!(candidate.category, spidercleaner_core::Category::Cache);
        }
    }
    // A candidate that may not be chosen leads to no plan, whatever the window sends.
    if let Some(protected) = scan.candidates.iter().find(|c| !c.selectable) {
        assert_eq!(
            code(w.core.plan_cleanup(scan.id, &[protected.id])),
            ErrorCode::NotSelectable
        );
    }

    let chosen: Vec<CandidateId> = selectable.iter().map(|c| c.id).collect();
    let cleanup_paths: Vec<String> = selectable.iter().map(|c| c.display_path.clone()).collect();
    let plan = w.core.plan_cleanup(scan.id, &chosen).unwrap();
    assert_eq!(plan.kind, PlanKind::Cleanup);
    assert_eq!(plan.actions.len(), chosen.len());
    assert_eq!(plan.app.as_ref().unwrap().name.as_deref(), Some(CALENDAR));
    let result = finished(w.core.run_plan(plan.id).unwrap());
    let JobResultView::Cleanup(cleanup) = result else {
        panic!("{result:?}")
    };
    assert_eq!(cleanup.outcome, JobOutcome::Completed);
    assert_eq!(cleanup.done as usize, chosen.len());
    assert!(cleanup.actions.iter().all(|a| {
        a.display_path
            .as_deref()
            .is_some_and(|p| p.starts_with(TILDE))
    }));
    let prompt = w.consent.last();
    assert!(
        prompt
            .title
            .starts_with(&format!("Move {} leftover", chosen.len()))
    );
    assert!(
        prompt
            .title
            .ends_with(&format!("of {CALENDAR} to the recovery folder?"))
    );
    assert!(prompt.body.contains(&selectable[0].display_path));
    assert!(prompt.body.contains("Nothing is deleted."));

    // Recovery lists them with the application's name.
    let recovery = w.core.list_recovery().unwrap();
    assert_eq!(recovery.items.len(), chosen.len());
    for item in &recovery.items {
        assert_eq!(item.state, EntryState::Committed);
        assert_eq!(item.app_name.as_deref(), Some(CALENDAR));
        assert_eq!(item.plan, plan.id);
    }
    let first = &recovery.items[0];
    let original = w
        .sandbox()
        .join("home")
        .join(first.display_path.trim_start_matches(TILDE));
    assert!(!original.exists());

    // Restore one: it is back where it was.
    let restore = w.core.plan_restore(&[first.item]).unwrap();
    assert_eq!(restore.kind, PlanKind::Restore);
    assert!(restore.app.is_none());
    let result = finished(w.core.run_plan(restore.id).unwrap());
    let JobResultView::Restore(restored) = result else {
        panic!("{result:?}")
    };
    assert_eq!(restored.outcome, JobOutcome::Completed);
    assert_eq!(w.consent.last().title, "Put 1 item back?");
    assert!(w.consent.last().body.contains(&first.display_path));
    assert!(original.exists());

    // The restored leftover is found again by a fresh scan, and can be moved again.
    let scan = w.core.scan_leftovers(job).unwrap();
    let again: Vec<CandidateId> = scan
        .candidates
        .iter()
        .filter(|c| c.selectable && c.display_path == first.display_path)
        .map(|c| c.id)
        .collect();
    assert_eq!(again.len(), 1);
    let plan_again = w.core.plan_cleanup(scan.id, &again).unwrap();
    let result = finished(w.core.run_plan(plan_again.id).unwrap());
    assert!(matches!(result, JobResultView::Cleanup(view) if view.done == 1));
    assert!(!original.exists());
    let recovery = w.core.list_recovery().unwrap();
    assert_eq!(recovery.items.len(), chosen.len());
    let second = recovery
        .items
        .iter()
        .find(|item| item.plan == plan_again.id)
        .unwrap();

    // An item that is as it was moved in has no changed content to delete.
    assert_eq!(
        code(w.core.plan_purge_changed(&[second.item])),
        ErrorCode::NotChanged
    );
    // Delete it for good.
    let purge = w.core.plan_purge(&[second.item]).unwrap();
    assert_eq!(purge.kind, PlanKind::Purge);
    let [PlanActionView::Purge { display_path, .. }] = purge.actions.as_slice() else {
        panic!("{:?}", purge.actions)
    };
    assert_eq!(display_path, &second.display_path);
    let result = finished(w.core.run_plan(purge.id).unwrap());
    let JobResultView::Purge(purged) = result else {
        panic!("{result:?}")
    };
    assert_eq!(purged.outcome, JobOutcome::Completed);
    let prompt = w.consent.last();
    assert_eq!(prompt.title, "Delete 1 item for good?");
    assert!(prompt.warning);
    assert!(prompt.body.contains(&second.display_path));
    assert!(prompt.body.contains("This cannot be undone."));
    assert_eq!(
        w.core.list_recovery().unwrap().items.len(),
        chosen.len() - 1
    );
    assert!(!original.exists());

    // Five jobs, five dialogs, newest first, each with what Rust knows of the application.
    assert_eq!(w.consent.count(), 5);
    let history = w.core.list_history(10).unwrap().jobs;
    let kinds: Vec<JobKindView> = history.iter().map(|j| j.kind).collect();
    assert_eq!(
        kinds,
        [
            JobKindView::Purge,
            JobKindView::Cleanup,
            JobKindView::Restore,
            JobKindView::Cleanup,
            JobKindView::Uninstall
        ]
    );
    assert_eq!(
        history[3].app.as_ref().unwrap().name.as_deref(),
        Some(CALENDAR)
    );
    assert_eq!(history[4].app.as_ref().unwrap().key, key);
    assert_eq!(history[3].actions.len(), chosen.len());
    // A restore and a purge name no application in their plan. The history names the one
    // their items belong to, and every step says which item it was.
    for job in [&history[0], &history[2]] {
        assert_eq!(job.app.as_ref().unwrap().name.as_deref(), Some(CALENDAR));
        assert_eq!(job.app.as_ref().unwrap().key, key);
    }
    assert_eq!(
        history[0].actions[0].display_path.as_deref(),
        Some(second.display_path.as_str())
    );
    assert_eq!(
        history[2].actions[0].display_path.as_deref(),
        Some(first.display_path.as_str())
    );
    let mut moved: Vec<&str> = history[3]
        .actions
        .iter()
        .map(|a| a.display_path.as_deref().unwrap())
        .collect();
    moved.sort_unstable();
    let mut planned: Vec<&str> = cleanup_paths.iter().map(String::as_str).collect();
    planned.sort_unstable();
    assert_eq!(moved, planned);
    // An uninstall is about an application, not a path.
    assert_eq!(history[4].actions[0].display_path, None);
}

#[test]
fn a_job_can_be_asked_to_stop_and_says_so() {
    let w = world();
    // Its uninstaller takes a moment.
    let plan = w
        .core
        .plan_uninstall(&w.app("Tidewick Mail"), UninstallChoice::default())
        .unwrap();
    let core = Arc::clone(&w.core);
    let runner = std::thread::spawn(move || core.run_plan(plan.id));
    let mut asked = false;
    for _ in 0..2000 {
        if w.core.state().job.is_some() {
            asked = w.core.cancel_job();
            break;
        }
        if runner.is_finished() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(asked, "the job was never seen running");
    let result = finished(runner.join().unwrap().unwrap());
    let JobResultView::Uninstall(view) = result else {
        panic!("{result:?}")
    };
    assert!(!view.verified_removed);
    assert_eq!(view.outcome, JobOutcome::Cancelled);
    assert!(w.installed("Tidewick Mail"));
    assert!(
        w.job_states()
            .iter()
            .flatten()
            .any(|job| job.cancel_requested)
    );
    assert!(!w.core.cancel_job());
    assert!(!w.core.slot_taken());
    // The last thing the window heard is that no job runs, whichever thread sent it.
    assert_eq!(w.job_states().last(), Some(&None));
}

#[test]
fn the_last_state_the_window_hears_is_never_an_older_one() {
    // A cancel that meets the end of its job: both threads send the state. Whatever the
    // timing, the last one sent must say that no job runs, or the window would show a job
    // for good.
    for round in 0..40 {
        let w = world();
        let plan = w
            .core
            .plan_uninstall(&w.app(CALENDAR), UninstallChoice::default())
            .unwrap();
        let core = Arc::clone(&w.core);
        let canceller = std::thread::spawn(move || {
            for _ in 0..20_000 {
                if core.cancel_job() || !core.waiting_plans().is_empty() {
                    std::thread::yield_now();
                } else {
                    break;
                }
            }
        });
        w.core.run_plan(plan.id).unwrap();
        canceller.join().unwrap();
        assert_eq!(w.job_states().last(), Some(&None), "round {round}");
    }
}

#[test]
fn a_played_restart_finishes_the_uninstall_that_waited_for_one() {
    let w = world();
    let result = finished(w.uninstall("Pixelgrove Paint"));
    let JobResultView::Uninstall(view) = result else {
        panic!("{result:?}")
    };
    assert!(!view.verified_removed);
    assert_eq!(
        view.reason,
        Some(crate::dto::ReasonView::NotRemoved(NotRemoved::NeedsRestart))
    );
    assert!(w.installed("Pixelgrove Paint"));
    let dialogs = w.consent.count();

    assert_eq!(w.core.sample_play_restart().unwrap(), 1);
    assert!(!w.installed("Pixelgrove Paint"));
    // No dialog for it, and no proof of removal: no leftover scan is offered.
    assert_eq!(w.consent.count(), dialogs);
    assert!(w.core.list_removals().unwrap().removed.is_empty());
    assert_eq!(w.core.sample_play_restart().unwrap(), 0);
}

// ---- the lock ----

#[test]
fn a_held_lock_is_a_state_and_does_not_use_the_plan_up() {
    let w = world();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(w.sandbox().join("data/engine.lock"))
        .unwrap();
    lock.try_lock().unwrap();

    let plan = w
        .core
        .plan_uninstall(&w.app(CALENDAR), UninstallChoice::default())
        .unwrap();
    assert_eq!(code(w.core.run_plan(plan.id)), ErrorCode::Busy);
    assert!(w.installed(CALENDAR));
    let read_only = |core: &AppCore| match core.state().engine {
        EngineStateView::Sample { read_only, .. } => read_only,
        other => panic!("{other:?}"),
    };
    assert!(read_only(&w.core));
    assert_eq!(w.core.waiting_plans(), [plan.id]);
    // What changes something says busy. Lists still load.
    assert_eq!(code(w.core.reset_sample_data()), ErrorCode::Busy);
    assert_eq!(code(w.core.rebuild_journal()), ErrorCode::Busy);
    assert_eq!(code(w.core.sample_play_restart()), ErrorCode::Busy);
    assert!(w.core.list_apps().is_ok());
    // "Check again" while it is held: still a state, not an error.
    assert!(read_only(&w.core));
    w.core.refresh().unwrap();
    assert!(read_only(&w.core));

    lock.unlock().unwrap();
    w.core.refresh().unwrap();
    assert!(!read_only(&w.core));
    let result = finished(w.core.run_plan(plan.id).unwrap());
    assert!(matches!(result, JobResultView::Uninstall(view) if view.verified_removed));
}

// ---- a damaged journal ----

#[test]
fn a_damaged_journal_stops_every_job_until_the_person_starts_a_new_one() {
    let w = world();
    let items = w.cleaned(CALENDAR);
    let dialogs = w.consent.count();

    let journal = w.sandbox().join("data/recovery/journal.jsonl");
    let mut bytes = fs::read(&journal).unwrap();
    let in_line_two = bytes.iter().position(|b| *b == b'\n').unwrap() + 10;
    bytes[in_line_two] ^= 1;
    fs::write(&journal, &bytes).unwrap();

    // "Check again" finds it. It is a state.
    let state = w.core.refresh().unwrap();
    let EngineStateView::Sample {
        journal_damaged, ..
    } = state.engine
    else {
        panic!()
    };
    assert_eq!(journal_damaged, Some(2));

    // Nothing can be planned or run. The detail names the line.
    let refused = w.core.plan_restore(&items).unwrap_err();
    assert_eq!(refused.code, ErrorCode::JournalDamaged);
    assert_eq!(refused.detail.as_deref(), Some("2"));
    assert_eq!(code(w.core.plan_purge(&items)), ErrorCode::JournalDamaged);
    assert_eq!(
        code(
            w.core
                .plan_uninstall(&w.app("Lumavane Notes"), UninstallChoice::default())
        ),
        ErrorCode::JournalDamaged
    );
    // The lists still work. Recovery reads the item folders.
    assert!(w.core.list_apps().is_ok());
    assert!(!w.core.list_history(10).unwrap().jobs.is_empty());
    let recovery = w.core.list_recovery().unwrap();
    assert_eq!(recovery.source, RecoverySource::Manifests);
    assert_eq!(recovery.items.len(), items.len());
    assert!(recovery.unreadable.is_empty());

    // A no leaves everything as it is.
    w.consent.set(|_| false);
    assert_eq!(
        w.core.rebuild_journal().unwrap(),
        ConfirmedStateView::Declined
    );
    assert_eq!(fs::read(&journal).unwrap(), bytes);
    let prompt = w.consent.last();
    assert_eq!(prompt.title, "Start a new recovery journal?");
    assert!(prompt.body.contains("is damaged at line 2."));
    assert_eq!(w.consent.count(), dialogs + 1);

    // A yes starts a new journal and keeps the damaged file.
    w.consent.set(|_| true);
    let ConfirmedStateView::Done { state } = w.core.rebuild_journal().unwrap() else {
        panic!()
    };
    let EngineStateView::Sample {
        journal_damaged,
        report,
        ..
    } = &state.engine
    else {
        panic!()
    };
    assert_eq!(*journal_damaged, None);
    let rebuilt = report.journal_rebuilt.as_ref().unwrap();
    assert_eq!(rebuilt.line, 2);
    assert!(
        w.sandbox()
            .join("data/recovery")
            .join(&rebuilt.kept_as)
            .exists()
    );
    assert_eq!(report.adopted.len(), items.len());
    let recovery = w.core.list_recovery().unwrap();
    assert_eq!(recovery.source, RecoverySource::Journal);
    assert_eq!(recovery.items.len(), items.len());
    // Jobs work again.
    let restore = w.core.plan_restore(&items[..1]).unwrap();
    assert!(matches!(
        finished(w.core.run_plan(restore.id).unwrap()),
        JobResultView::Restore(_)
    ));
}

#[test]
fn rebuilding_a_whole_journal_asks_nothing_and_sets_nothing_aside() {
    let w = world();
    let items = w.cleaned(CALENDAR);
    let dialogs = w.consent.count();
    let before = names_in(&w.sandbox().join("data/recovery"));
    let ConfirmedStateView::Done { state } = w.core.rebuild_journal().unwrap() else {
        panic!()
    };
    assert_eq!(*state, w.core.state());
    assert_eq!(w.consent.count(), dialogs);
    assert_eq!(names_in(&w.sandbox().join("data/recovery")), before);
    assert_eq!(w.core.list_recovery().unwrap().items.len(), items.len());
}

// ---- changed content ----

/// What a file browser does when the person looks into an item of the recovery folder.
fn change_in_recovery(w: &World, item: ItemId) {
    let object = w
        .sandbox()
        .join("data/recovery/items")
        .join(item.to_string())
        .join("object");
    if object.is_dir() {
        fs::write(object.join(".DS_Store"), b"finder").unwrap();
    } else {
        fs::write(&object, b"changed by hand").unwrap();
    }
}

#[test]
fn a_purge_skips_changed_content_and_the_separate_step_shows_both_sides() {
    let w = world();
    let items = w.cleaned(CALENDAR);
    let item = items[0];
    change_in_recovery(&w, item);

    // The usual purge deletes only what is exactly as it was moved in.
    let plan = w.core.plan_purge(&[item]).unwrap();
    let result = finished(w.core.run_plan(plan.id).unwrap());
    let JobResultView::Purge(view) = result else {
        panic!("{result:?}")
    };
    assert_eq!(view.done, 0);
    assert_ne!(view.outcome, JobOutcome::Completed);
    assert_eq!(view.actions.len(), 1);
    assert_eq!(
        serde_json::to_value(&view.actions[0]).unwrap()["reason"],
        serde_json::json!({"kind": "skip", "code": "stale"})
    );
    assert_eq!(w.core.list_recovery().unwrap().items.len(), items.len());

    // "Review changed content": its own plan, its own dialog.
    let changed = w.core.plan_purge_changed(&[item]).unwrap();
    let [PlanActionView::Purge { content, .. }] = changed.actions.as_slice() else {
        panic!("{:?}", changed.actions)
    };
    let crate::dto::PurgeContentView::Changed { found: Some(found) } = content else {
        panic!("{content:?}")
    };
    assert!(found.entries >= 1);
    w.consent.set(|_| false);
    assert_eq!(
        w.core.run_plan(changed.id).unwrap(),
        RunOutcomeView::Declined { plan: changed.id }
    );
    let prompt = w.consent.last();
    assert_eq!(prompt.title, "Delete 1 changed item for good?");
    assert_eq!(prompt.confirm, "Delete changed content");
    assert!(prompt.warning);
    assert!(prompt.body.contains("  Moved in: "));
    assert!(prompt.body.contains("  There now: "));
    assert!(
        prompt
            .body
            .contains("The content is not what SpiderCleaner moved in.")
    );
    assert_eq!(w.core.list_recovery().unwrap().items.len(), items.len());

    // After a yes it is gone.
    w.consent.set(|_| true);
    let changed = w.core.plan_purge_changed(&[item]).unwrap();
    let result = finished(w.core.run_plan(changed.id).unwrap());
    assert!(matches!(result, JobResultView::Purge(view) if view.done == 1));
    assert_eq!(w.core.list_recovery().unwrap().items.len(), items.len() - 1);
}

#[test]
fn a_restore_of_changed_content_is_done_and_says_that_it_changed() {
    let w = world();
    let items = w.cleaned(CALENDAR);
    change_in_recovery(&w, items[0]);
    let plan = w.core.plan_restore(&items[..1]).unwrap();
    let result = finished(w.core.run_plan(plan.id).unwrap());
    let JobResultView::Restore(view) = result else {
        panic!("{result:?}")
    };
    assert_eq!(view.outcome, JobOutcome::Completed);
    assert_eq!(
        serde_json::to_value(&view.actions[0]).unwrap(),
        serde_json::json!({
            "index": view.actions[0].index,
            "action": "restore",
            "item": items[0],
            "path": view.actions[0].path,
            "displayPath": view.actions[0].display_path,
            "result": "done",
            "reason": {"kind": "changed-in-recovery"}
        })
    );
    // The history keeps the note as stored text.
    let history = w.core.list_history(1).unwrap();
    assert_eq!(
        history.jobs[0].actions[0].reason.as_deref(),
        Some("changed-in-recovery")
    );
}

// ---- reset ----

#[test]
fn a_reset_is_confirmed_and_replaces_only_the_test_folder() {
    let w = world();
    let count = w.core.list_apps().unwrap().apps.len();
    let job = w.removed(CALENDAR);
    let waiting = w
        .core
        .plan_uninstall(&w.app("Lumavane Notes"), UninstallChoice::default())
        .unwrap();
    fs::write(w.dir.join("state.json"), b"{}").unwrap();
    let dialogs = w.consent.count();

    w.consent.set(|_| false);
    assert_eq!(
        w.core.reset_sample_data().unwrap(),
        ConfirmedStateView::Declined
    );
    assert!(!w.installed(CALENDAR));
    assert_eq!(w.core.waiting_plans(), [waiting.id]);
    let prompt = w.consent.last();
    assert_eq!(prompt.title, "Reset the sample data?");
    assert!(
        prompt
            .body
            .contains(&format!("Folder: {}.", w.sandbox().display()))
    );
    assert_eq!(w.consent.count(), dialogs + 1);

    w.consent.set(|_| true);
    let ConfirmedStateView::Done { state } = w.core.reset_sample_data().unwrap() else {
        panic!()
    };
    assert!(matches!(state.engine, EngineStateView::Sample { .. }));
    assert_eq!(w.events.app_states.lock().unwrap().last(), Some(&*state));
    // A fresh set: the application is back, the history, the plans and the proofs are gone.
    assert_eq!(w.core.list_apps().unwrap().apps.len(), count);
    assert!(w.installed(CALENDAR));
    assert!(w.core.list_removals().unwrap().removed.is_empty());
    assert!(w.core.list_history(10).unwrap().jobs.is_empty());
    assert!(w.core.waiting_plans().is_empty());
    assert_eq!(code(w.core.run_plan(waiting.id)), ErrorCode::UnknownPlan);
    assert_eq!(
        code(w.core.scan_leftovers(job)),
        ErrorCode::RemovalNotOnHand
    );
    // The old folder is gone, and nothing else in the data folder was touched.
    assert_eq!(names_in(&w.dir), [sample::SANDBOX_DIR, "state.json"]);
    assert!(!w.core.slot_taken());
    // The new engine works.
    w.removed(CALENDAR);
}

#[test]
fn a_test_folder_that_cannot_be_opened_is_reset_and_what_is_not_a_sandbox_is_kept() {
    let (tmp, base) = temp();
    let dir = base.join(DEV_IDENTIFIER);
    // Something named "sandbox" that SpiderCleaner did not make.
    fs::create_dir_all(dir.join("sandbox")).unwrap();
    fs::write(dir.join("sandbox/notes.txt"), b"mine").unwrap();
    let w = start(tmp, dir, DEV_IDENTIFIER, true);
    assert_eq!(
        w.core.state().engine,
        EngineStateView::Unavailable {
            reason: UnavailableReason::SampleDamaged,
            can_reset_sample: true
        }
    );
    assert_eq!(code(w.core.list_apps()), ErrorCode::Unavailable);
    assert_eq!(code(w.core.sample_play_restart()), ErrorCode::Unavailable);

    let ConfirmedStateView::Done { state } = w.core.reset_sample_data().unwrap() else {
        panic!()
    };
    assert!(matches!(state.engine, EngineStateView::Sample { .. }));
    assert!(w.core.list_apps().unwrap().apps.len() >= 12);
    // It was renamed aside, never deleted.
    let names = names_in(&w.dir);
    assert_eq!(names.len(), 2);
    assert_eq!(names[0], "sandbox");
    assert!(names[1].starts_with("sandbox.unknown-"));
    assert_eq!(
        fs::read(w.dir.join(&names[1]).join("notes.txt")).unwrap(),
        b"mine"
    );
}

#[test]
fn what_an_earlier_reset_left_is_removed_at_the_next_start_and_a_link_is_not() {
    let (tmp, base) = temp();
    let dir = base.join(DEV_IDENTIFIER);
    {
        let first = start(
            tempfile::tempdir().unwrap(),
            dir.clone(),
            DEV_IDENTIFIER,
            true,
        );
        assert!(first.sandbox().exists());
    }
    // A reset that stopped after the rename: the old folder is still there.
    fs::rename(dir.join("sandbox"), dir.join("sandbox.old-123")).unwrap();
    // And a link with such a name, to a folder that must stay.
    let precious = base.join("precious");
    fs::create_dir_all(precious.join("home")).unwrap();
    fs::write(
        precious.join(".spidercleaner-sandbox"),
        "spidercleaner-sandbox v1\n",
    )
    .unwrap();
    fs::write(precious.join("home/keep.txt"), b"keep").unwrap();
    link_dir(&precious, &dir.join("sandbox.old-456"));

    let w = start(tmp, dir, DEV_IDENTIFIER, true);
    assert!(matches!(
        w.core.state().engine,
        EngineStateView::Sample { .. }
    ));
    assert_eq!(names_in(&w.dir), ["sandbox", "sandbox.old-456"]);
    assert_eq!(fs::read(precious.join("home/keep.txt")).unwrap(), b"keep");
    assert!(precious.join(".spidercleaner-sandbox").exists());
}

// ---- what needs a person ----

#[test]
fn the_count_of_what_needs_attention_follows_every_job_and_every_list() {
    let w = world();
    let items = w.cleaned(CALENDAR);
    let needs = |state: &AppStateView| match &state.engine {
        EngineStateView::Sample { report, .. } => report.needs_attention.clone(),
        other => panic!("{other:?}"),
    };
    // What the report of the last start or refresh said. Since then the item was dealt with.
    let stale = vec![items[0]];
    w.core.inner().report.needs_attention = stale.clone();
    assert_eq!(needs(&w.core.state()), stale);

    // A job ends: the state it announces holds what the journal says now, not the old report.
    let plan = w.core.plan_purge(&items[..1]).unwrap();
    let result = finished(w.core.run_plan(plan.id).unwrap());
    let JobResultView::Purge(view) = result else {
        panic!("{result:?}")
    };
    assert!(view.needs_attention.is_empty());
    assert!(needs(&w.core.state()).is_empty());
    let last = w.events.app_states.lock().unwrap().last().cloned().unwrap();
    assert!(needs(&last).is_empty());
    assert_eq!(last.job, None);

    // Reading the list does the same, and tells the window when the count changed.
    w.core.inner().report.needs_attention = stale;
    let sent = w.events.app_states.lock().unwrap().len();
    assert!(w.core.list_recovery().is_ok());
    assert!(needs(&w.core.state()).is_empty());
    let states = w.events.app_states.lock().unwrap().clone();
    assert_eq!(states.len(), sent + 1);
    assert!(needs(states.last().unwrap()).is_empty());
    // Nothing changed: nothing is sent.
    assert!(w.core.list_recovery().is_ok());
    assert_eq!(w.events.app_states.lock().unwrap().len(), sent + 1);
}

// ---- how much one confirmation covers ----

#[test]
fn a_plan_that_deletes_for_good_is_never_longer_than_its_dialog_can_name() {
    use spidercleaner_core::{
        FileIdentity, Fingerprint, ObjectKind, PLAN_FORMAT, PlanBody, PurgeContent,
    };
    let w = world();
    let dialogs = w.consent.count();
    // One more than a dialog names. Refused before the engine is asked, whatever the items.
    let many: Vec<ItemId> = (1..=13u128).map(ItemId::from_u128).collect();
    for refused in [
        w.core.plan_purge(&many).unwrap_err(),
        w.core.plan_purge_changed(&many).unwrap_err(),
    ] {
        assert_eq!(refused.code, ErrorCode::TooManyItems);
        assert_eq!(refused.detail.as_deref(), Some("12"));
    }
    // Twelve pass this check: these items do not exist, so the engine says that.
    assert_eq!(code(w.core.plan_purge(&many[..12])), ErrorCode::UnknownItem);
    // What can be put back may be longer: the dialog counts what it does not name.
    assert_eq!(code(w.core.plan_restore(&many)), ErrorCode::UnknownItem);

    // And if such a plan ever waited, it would not reach the dialog.
    let long = Plan::seal(PlanBody {
        format: PLAN_FORMAT,
        id: PlanId::from_u128(0x99),
        kind: PlanKind::Purge,
        created_at_ms: T,
        expires_at_ms: T + PLAN_TTL_MS,
        platform: Platform::current().unwrap(),
        root: FileIdentity { dev: 1, ino: 2 },
        app: None,
        inventory_generation: None,
        actions: many
            .iter()
            .enumerate()
            .map(|(n, item)| PlanAction::Purge {
                item: *item,
                expect: Fingerprint {
                    identity: FileIdentity {
                        dev: 1,
                        ino: 100 + n as u64,
                    },
                    kind: ObjectKind::File,
                    size: 1,
                    mtime_ns: 0,
                    tree: None,
                },
                content: PurgeContent::AsRecorded,
            })
            .collect(),
    })
    .unwrap();
    w.core.inner().plans.push_back(long);
    assert_eq!(
        code(w.core.run_plan(PlanId::from_u128(0x99))),
        ErrorCode::TooManyItems
    );
    assert_eq!(w.consent.count(), dialogs);
    assert!(w.core.waiting_plans().is_empty());
    assert!(!w.core.slot_taken());
}

// ---- guards that must hold without the window's help ----

#[test]
fn a_plan_made_before_the_journal_was_damaged_does_not_run() {
    let w = world();
    let items = w.cleaned(CALENDAR);
    let plan = w.core.plan_restore(&items[..1]).unwrap();
    let dialogs = w.consent.count();

    let journal = w.sandbox().join("data/recovery/journal.jsonl");
    let mut bytes = fs::read(&journal).unwrap();
    let in_line_two = bytes.iter().position(|b| *b == b'\n').unwrap() + 10;
    bytes[in_line_two] ^= 1;
    fs::write(&journal, &bytes).unwrap();
    w.core.refresh().unwrap();

    let refused = w.core.run_plan(plan.id).unwrap_err();
    assert_eq!(refused.code, ErrorCode::JournalDamaged);
    // Nobody was asked, and the plan is gone.
    assert_eq!(w.consent.count(), dialogs);
    assert!(w.core.waiting_plans().is_empty());
    assert_eq!(code(w.core.run_plan(plan.id)), ErrorCode::UnknownPlan);
    assert!(!w.core.slot_taken());
}

#[test]
fn a_new_journal_is_not_started_while_another_process_holds_the_data_folder() {
    let w = world();
    w.cleaned(CALENDAR);
    let journal = w.sandbox().join("data/recovery/journal.jsonl");
    let mut bytes = fs::read(&journal).unwrap();
    let in_line_two = bytes.iter().position(|b| *b == b'\n').unwrap() + 10;
    bytes[in_line_two] ^= 1;
    fs::write(&journal, &bytes).unwrap();
    w.core.refresh().unwrap();
    let dialogs = w.consent.count();

    // Both at once: the journal is damaged and the window only reads.
    {
        let mut inner = w.core.inner();
        assert!(inner.journal_damaged.is_some());
        inner.read_only = true;
    }
    assert_eq!(code(w.core.rebuild_journal()), ErrorCode::Busy);
    assert_eq!(w.consent.count(), dialogs, "nobody is asked");
    assert_eq!(
        fs::read(&journal).unwrap(),
        bytes,
        "the journal is as it was"
    );
    assert!(!w.core.slot_taken());
}

#[test]
fn the_proof_of_a_removal_does_not_outlive_the_process_that_made_it() {
    let w = world();
    let job = w.removed(CALENDAR);
    assert!(w.core.list_removals().unwrap().removed[0].can_scan);

    // The app is started again on the same folder.
    let again = AppCore::start(CoreParts {
        safety: BuildSafety::current(DEV_IDENTIFIER),
        app_data_dir: w.dir.clone(),
        system_dirs: None,
        consent: FakeConsent::says(true) as Arc<dyn Consent>,
        events: Arc::new(Recorded::default()) as Arc<dyn Events>,
        clock: Arc::clone(&w.clock) as Arc<dyn Clock>,
    });
    let removed = again.list_removals().unwrap().removed;
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].job, job);
    assert!(!removed[0].can_scan);
    assert_eq!(code(again.scan_leftovers(job)), ErrorCode::RemovalNotOnHand);
}

#[test]
fn the_app_stays_open_for_a_job_or_a_dialog_and_not_for_its_own_restart() {
    let w = world();
    assert!(!w.core.must_stay_open());
    // A confirmation is open, or a short step runs.
    let held = w.core.take_slot().unwrap();
    assert!(w.core.must_stay_open());
    // A job runs.
    held.run(
        RunningJobView {
            plan: PlanId::from_u128(1),
            kind: JobKindView::Uninstall,
            job: None,
            stage: None,
            done: 0,
            total: 1,
            cancel_requested: false,
            started_at_ms: T,
        },
        CancelToken::new(),
    );
    assert!(w.core.must_stay_open());
    // The updater cannot take the slot now.
    assert!(w.core.hold_for_restart().is_none());
    drop(held);
    assert!(!w.core.must_stay_open());

    // An update is being installed: nothing else starts, and the restart is not held up.
    let restarting = w.core.hold_for_restart().unwrap();
    assert!(w.core.slot_taken());
    assert!(!w.core.must_stay_open());
    assert_eq!(
        code(
            w.core
                .plan_uninstall(&w.app(CALENDAR), UninstallChoice::default())
        ),
        ErrorCode::JobRunning
    );
    assert_eq!(code(w.core.refresh()), ErrorCode::JobRunning);
    assert_eq!(code(w.core.reset_sample_data()), ErrorCode::JobRunning);
    assert_eq!(w.core.state().job, None);
    drop(restarting);
    assert!(!w.core.slot_taken());

    w.core.tell_job_still_running();
    assert_eq!(
        *w.consent.told.lock().unwrap(),
        ["A job is still running. Wait for it or cancel it first."]
    );
}

// ---- icons ----

/// The sample application that has no icon, on every system.
const NO_ICON: &str = "Maplewick Print Driver";
const OWN_ICON: &[u8] = include_bytes!("../../icons/128x128.png");

#[test]
fn an_icon_is_kept_between_two_reads_of_the_list_and_stays_after_the_uninstall() {
    use spidercleaner_platform::IconFormat;
    let w = world();
    let key = w.app(CALENDAR);
    assert_eq!(w.core.icon_reads(), 0);
    let first = w.core.icon(&key).unwrap();
    assert_eq!(first.format(), IconFormat::Svg);
    assert!(first.bytes().starts_with(b"<svg "));
    assert_eq!(w.core.icon_reads(), 1);
    // The second answer is the first one, and the adapter is not asked again.
    let again = w.core.icon(&key).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    assert_eq!(w.core.icon_reads(), 1);

    // The helper reads the list, which forgets the picture, and the uninstall reads it anew
    // while the application is still there.
    w.removed(CALENDAR);
    assert_eq!(w.core.icon_reads(), 2);
    // The list is read again, without the application: its picture stays.
    assert!(!w.installed(CALENDAR));
    // The system has no picture of it any more. The app still has.
    assert_eq!(w.engine().adapter.icon(&key).unwrap(), None);
    let kept = w.core.icon(&key).unwrap();
    assert_eq!(kept.bytes(), first.bytes());
    assert!(Arc::ptr_eq(&kept, &w.core.icon(&key).unwrap()));
    assert_eq!(w.core.icon_reads(), 2);
}

#[test]
fn a_list_read_anew_forgets_the_icons_of_what_it_lists_and_keeps_the_others() {
    let w = world();
    let calendar = w.app(CALENDAR);
    let notes = w.app("Lumavane Notes");
    w.core.icon(&notes).unwrap();
    assert_eq!(w.core.icon_reads(), 1);
    w.removed(CALENDAR);
    assert_eq!(w.core.icon_reads(), 2);
    // Both are in memory now. The list is read anew: the notes are still in it.
    let listed = w.core.list_apps().unwrap().apps;
    assert!(listed.iter().any(|app| app.key == notes));
    assert!(listed.iter().all(|app| app.key != calendar));
    // The removed application keeps its picture, without a read.
    assert!(w.core.icon(&calendar).is_some());
    assert_eq!(w.core.icon_reads(), 2);
    // The listed one is read anew, once, so a replaced application gets its new picture.
    w.core.icon(&notes).unwrap();
    assert_eq!(w.core.icon_reads(), 3);
    w.core.icon(&notes).unwrap();
    assert_eq!(w.core.icon_reads(), 3);
}

#[test]
fn an_icon_read_that_hangs_does_not_hold_up_the_uninstall_and_is_not_started_twice() {
    use std::sync::mpsc;
    let w = world();
    let key = w.app(CALENDAR);
    // The read of this one icon hangs until the test lets go, as a picture on a dead network
    // path does.
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let (ended, has_ended) = mpsc::channel();
    let ended = Mutex::new(ended);
    let hangs = key.clone();
    w.core.test_before_icon_read(move |app| {
        if *app == hangs {
            released.lock().unwrap().recv().unwrap();
            ended.lock().unwrap().send(()).unwrap();
        }
    });
    // The uninstall runs and is verified, with the read still hanging.
    w.removed(CALENDAR);
    assert!(!w.installed(CALENDAR));
    assert_eq!(w.core.icon_reads(), 1);
    // Asked again and again meanwhile: "no icon" at once, and no second read.
    for _ in 0..5 {
        assert_eq!(w.core.icon(&key), None);
    }
    assert_eq!(w.core.icon_reads(), 1);
    // Another application is not held up.
    assert!(w.core.icon(&w.app("Lumavane Notes")).is_some());
    assert_eq!(w.core.icon_reads(), 2);

    // The helper ends later. The application is gone by then, so it has no icon to keep.
    release.send(()).unwrap();
    has_ended.recv().unwrap();
}

#[test]
fn the_wait_for_an_icon_before_an_uninstall_is_two_seconds() {
    assert_eq!(
        ICON_WAIT_BEFORE_UNINSTALL,
        std::time::Duration::from_secs(2)
    );
}

#[test]
fn the_icon_is_read_before_an_uninstall_starts_and_only_after_a_yes() {
    let w = world();
    let key = w.app(CALENDAR);
    // A plan reads no icon, and neither does a "no" in the dialog.
    w.consent.set(|_| false);
    assert!(matches!(
        w.uninstall(CALENDAR),
        RunOutcomeView::Declined { .. }
    ));
    assert_eq!(w.core.icon_reads(), 0);
    // The window never asked for this icon. The uninstall read it while the application
    // was still there, so the pages that follow can show it.
    w.consent.set(|_| true);
    w.removed(CALENDAR);
    assert_eq!(w.core.icon_reads(), 1);
    assert!(w.core.icon(&key).unwrap().bytes().starts_with(b"<svg "));
    assert_eq!(w.core.icon_reads(), 1);
    // An application without an icon is uninstalled as any other.
    let w = world();
    let key = w.app("Lumavane Notes");
    let mut gone = key.clone();
    gone.id = AppId::new("com.example.not-installed").unwrap();
    assert_eq!(w.core.icon(&gone), None);
    w.removed("Lumavane Notes");
    assert!(w.core.icon(&key).is_some());
}

#[test]
fn no_icon_is_an_answer_and_never_an_error() {
    let w = world();
    // The sample application without one. It is asked for again each time.
    let none = w.app(NO_ICON);
    assert_eq!(w.core.icon(&none), None);
    assert_eq!(w.core.icon(&none), None);
    assert_eq!(w.core.icon_reads(), 2);
    // An application the system does not know.
    let mut unknown = w.app(CALENDAR);
    unknown.id = AppId::new("com.example.not-installed").unwrap();
    assert_eq!(w.core.icon(&unknown), None);
    // Every other sample application has one, and they are not all the same.
    let apps = w.core.list_apps().unwrap().apps;
    let mut seen = std::collections::BTreeSet::new();
    for app in &apps {
        if app.name == NO_ICON {
            continue;
        }
        let icon = w
            .core
            .icon(&app.key)
            .unwrap_or_else(|| panic!("{}", app.name));
        assert!(icon.bytes().len() <= spidercleaner_platform::ICON_MAX_BYTES);
        seen.insert(icon.bytes().to_vec());
    }
    assert!(seen.len() >= 6);
    // Nothing was planned, run or written along the way.
    assert!(w.core.waiting_plans().is_empty());
    assert!(w.core.list_history(10).unwrap().jobs.is_empty());
    assert_eq!(w.consent.count(), 0);

    // A build without an engine has no icons, and says so the same way.
    let (tmp, base) = temp();
    let w = start(tmp, base.join("io.example.other"), "io.example.other", true);
    assert_eq!(code(w.core.list_apps()), ErrorCode::Unavailable);
    assert_eq!(w.core.icon(&unknown), None);
    assert_eq!(w.core.icon_reads(), 0);
}

#[test]
fn spidercleaner_shows_its_own_icon_in_every_mode() {
    use spidercleaner_platform::IconFormat;
    let w = world();
    let own = w.app("SpiderCleaner");
    let icon = w.core.icon(&own).unwrap();
    assert_eq!(icon.format(), IconFormat::Png);
    assert_eq!(icon.bytes(), OWN_ICON);
    // The adapter was not asked: the made-up system would have answered with a drawing.
    assert_eq!(w.core.icon_reads(), 0);
    assert!(w.engine().adapter.icon(&own).unwrap().is_some());

    // Also where there is no engine at all.
    let (tmp, base) = temp();
    let w = start(tmp, base.join("io.example.other"), "io.example.other", true);
    assert_eq!(w.core.icon(&own).unwrap().bytes(), OWN_ICON);
    assert_eq!(w.core.icon_reads(), 0);
}

#[test]
fn a_new_sample_system_forgets_the_icons_of_the_old_one() {
    let w = world();
    let key = w.app(CALENDAR);
    w.core.icon(&key).unwrap();
    assert_eq!(w.core.icon_reads(), 1);
    assert!(matches!(
        w.core.reset_sample_data().unwrap(),
        ConfirmedStateView::Done { .. }
    ));
    w.core.icon(&key).unwrap();
    assert_eq!(w.core.icon_reads(), 2);
}

// ---- sizes ----

/// The sample application that has no size, on every system: the one without an icon.
const NO_SIZE: &str = NO_ICON;
/// The sample application whose size is always "more than".
const SIZE_INCOMPLETE: &str = "Fennick Terminal";

/// Every file and folder below `dir` with its length and the time it was last written.
fn tree_of(dir: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut found = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                open.push(path.clone());
            }
            let length = if meta.is_file() { meta.len() } else { 0 };
            found.push((path, length, meta.modified().unwrap()));
        }
    }
    found.sort();
    found
}

#[test]
fn a_size_is_asked_for_once_and_served_from_memory_until_the_list_is_read_anew() {
    let w = world();
    let key = w.app(CALENDAR);
    assert_eq!(w.core.size_reads(), 0);
    let first = w.core.size(&key);
    let bytes = first.bytes.expect("the calendar has a size");
    assert!((20_000_000..=3_000_000_000).contains(&bytes), "{bytes}");
    assert!(first.complete);
    assert_eq!(w.core.size_reads(), 1);
    // The same answer again, and the adapter is not asked.
    assert_eq!(w.core.size(&key), first);
    assert_eq!(w.core.size(&key), first);
    assert_eq!(w.core.size_reads(), 1);
    let notes = w.app("Lumavane Notes");
    assert_ne!(w.core.size(&notes), first);
    assert_eq!(w.core.size_reads(), 2);
    // `w.app` read the list anew: the calendar is listed, so its size was forgotten.
    w.core.size(&key);
    assert_eq!(w.core.size_reads(), 3);
    // The list is read anew: what it lists is asked again, once.
    w.core.list_apps().unwrap();
    assert_eq!(w.core.size(&key), first);
    assert_eq!(w.core.size(&key), first);
    assert_eq!(w.core.size_reads(), 4);

    // Uninstalled: the system has no size for it any more, and "not known" is never kept.
    let kept = w.core.size(&notes);
    w.removed(CALENDAR);
    let after = w.core.size_reads();
    assert_eq!(w.core.size(&key), AppSizeView::NOT_KNOWN);
    assert_eq!(w.core.size(&key), AppSizeView::NOT_KNOWN);
    assert_eq!(w.core.size_reads(), after + 2);
    // The others answer as before.
    w.core.list_apps().unwrap();
    assert_eq!(w.core.size(&notes), kept);
}

#[test]
fn a_size_that_is_being_measured_is_not_known_at_once_and_is_not_measured_twice() {
    use std::sync::mpsc;
    let w = world();
    let key = w.app(CALENDAR);
    let other = w.app("Lumavane Notes");
    // The measurement of this one application hangs until the test lets go, as a walk through
    // a huge bundle does.
    let (started, has_started) = mpsc::channel();
    let started = Mutex::new(started);
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let hangs = key.clone();
    w.core.test_before_size_read(move |app| {
        if *app == hangs {
            started.lock().unwrap().send(()).unwrap();
            released.lock().unwrap().recv().unwrap();
        }
    });
    let first = {
        let (core, key) = (Arc::clone(&w.core), key.clone());
        std::thread::spawn(move || core.size(&key))
    };
    has_started.recv().unwrap();
    // Asked again and again meanwhile: "not known" at once, and no second measurement.
    for _ in 0..5 {
        assert_eq!(w.core.size(&key), AppSizeView::NOT_KNOWN);
    }
    assert_eq!(w.core.size_reads(), 1);
    // Another application is not held up.
    assert!(w.core.size(&other).bytes.is_some());
    assert_eq!(w.core.size_reads(), 2);

    release.send(()).unwrap();
    let measured = first.join().unwrap();
    assert!(measured.bytes.is_some());
    // The "not known" of the calls in between was not kept: the real answer is.
    assert_eq!(w.core.size(&key), measured);
    assert_eq!(w.core.size_reads(), 2);
}

#[test]
fn no_size_is_an_answer_and_never_an_error() {
    let w = world();
    let apps = w.core.list_apps().unwrap().apps;
    let before = tree_of(&w.dir);
    // The sample application without one. It is asked for again each time.
    let none = apps.iter().find(|app| app.name == NO_SIZE).unwrap();
    assert_eq!(w.core.size(&none.key), AppSizeView::NOT_KNOWN);
    assert_eq!(w.core.size(&none.key), AppSizeView::NOT_KNOWN);
    assert_eq!(w.core.size_reads(), 2);
    // An application the system does not know.
    let mut unknown = apps
        .iter()
        .find(|a| a.name == CALENDAR)
        .unwrap()
        .key
        .clone();
    unknown.id = AppId::new("com.example.not-installed").unwrap();
    assert_eq!(w.core.size(&unknown), AppSizeView::NOT_KNOWN);
    // Every other sample application has one, also SpiderCleaner itself, and no two are alike.
    let mut seen = std::collections::BTreeSet::new();
    for app in &apps {
        if app.name == NO_SIZE {
            continue;
        }
        let size = w.core.size(&app.key);
        let bytes = size.bytes.unwrap_or_else(|| panic!("{}", app.name));
        assert!(seen.insert(bytes), "{}", app.name);
        assert_eq!(size.complete, app.name != SIZE_INCOMPLETE, "{}", app.name);
    }
    assert!(seen.len() >= 12);
    // Nothing was planned, run, asked or written along the way.
    assert!(w.core.waiting_plans().is_empty());
    assert!(w.core.list_history(10).unwrap().jobs.is_empty());
    assert_eq!(w.consent.count(), 0);
    assert!(!w.core.slot_taken());
    assert_eq!(tree_of(&w.dir), before);

    // A build without an engine has no sizes, and says so the same way.
    let (tmp, base) = temp();
    let w = start(tmp, base.join("io.example.other"), "io.example.other", true);
    assert_eq!(code(w.core.list_apps()), ErrorCode::Unavailable);
    assert_eq!(w.core.size(&unknown), AppSizeView::NOT_KNOWN);
    assert_eq!(w.core.size_reads(), 0);
    assert_eq!(
        w.core.data(&unknown),
        AppDataView::without_places(DataState::Gone)
    );
    assert_eq!(w.core.data_reads(), 0);
}

#[test]
fn a_new_sample_system_forgets_the_sizes_of_the_old_one() {
    let w = world();
    let apps = w.core.list_apps().unwrap().apps;
    let key = apps
        .iter()
        .find(|a| a.name == CALENDAR)
        .unwrap()
        .key
        .clone();
    w.core.size(&key);
    w.core.size(&key);
    assert_eq!(w.core.size_reads(), 1);
    assert!(matches!(
        w.core.reset_sample_data().unwrap(),
        ConfirmedStateView::Done { .. }
    ));
    assert!(w.core.size(&key).bytes.is_some());
    assert_eq!(w.core.size_reads(), 2);
}

/// Makes every read of the given kind hang until the returned sender is used once per read.
/// The receiver gets the application of each read that began.
type Hung = (
    std::sync::mpsc::Receiver<AppKey>,
    std::sync::mpsc::Sender<()>,
);

fn hang_reads(install: impl FnOnce(Box<dyn Fn(&AppKey) + Send + Sync>)) -> Hung {
    use std::sync::mpsc;
    let (began, has_begun) = mpsc::channel();
    let began = Mutex::new(began);
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    install(Box::new(move |app| {
        began.lock().unwrap().send(app.clone()).unwrap();
        // One at a time takes a release. The lock is held only for the take.
        loop {
            let got = released
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_millis(5));
            match got {
                Ok(()) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }));
    (has_begun, release)
}

const SOON: std::time::Duration = std::time::Duration::from_millis(400);
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(120);

#[test]
fn a_fifth_size_is_measured_only_after_one_of_four_has_ended() {
    let w = world();
    let apps = w.core.list_apps().unwrap().apps;
    let keys: Vec<AppKey> = apps.iter().take(6).map(|a| a.key.clone()).collect();
    assert_eq!(keys.len(), 6);
    let core = Arc::clone(&w.core);
    let (has_begun, release) =
        hang_reads(move |hook| core.test_before_size_read(move |app| hook(app)));

    // The window is not asked to be polite: six requests at once.
    let threads: Vec<_> = keys
        .iter()
        .map(|key| {
            let (core, key) = (Arc::clone(&w.core), key.clone());
            std::thread::spawn(move || core.size(&key))
        })
        .collect();
    let mut begun = Vec::new();
    for _ in 0..4 {
        begun.push(has_begun.recv_timeout(PATIENCE).unwrap());
    }
    // Four run. The other two wait: the adapter is not asked for them.
    assert!(has_begun.recv_timeout(SOON).is_err());
    assert_eq!(w.core.size_reads(), 4);
    assert_eq!(w.core.measurements_running(), (4, 0));
    // Waiting holds no lock: the list, a state and "data it keeps" are answered meanwhile.
    assert!(w.core.list_apps().is_ok());
    assert!(!w.core.slot_taken());
    assert_ne!(w.core.data(&keys[0]).state, DataState::Busy);

    // One ends: exactly one more begins.
    release.send(()).unwrap();
    begun.push(has_begun.recv_timeout(PATIENCE).unwrap());
    assert!(has_begun.recv_timeout(SOON).is_err());
    assert_eq!(w.core.size_reads(), 5);
    assert_eq!(w.core.measurements_running(), (4, 0));
    release.send(()).unwrap();
    begun.push(has_begun.recv_timeout(PATIENCE).unwrap());
    for _ in 0..4 {
        release.send(()).unwrap();
    }
    for thread in threads {
        thread.join().unwrap();
    }
    // Each application was measured once, and no turn is held any more.
    begun.sort();
    let mut asked = keys.clone();
    asked.sort();
    assert_eq!(begun, asked);
    assert_eq!(w.core.size_reads(), 6);
    assert_eq!(w.core.measurements_running(), (0, 0));
}

#[test]
fn a_third_measurement_of_data_waits_until_one_of_two_has_ended() {
    let w = world();
    let apps = w.core.list_apps().unwrap().apps;
    let keys: Vec<AppKey> = apps.iter().take(3).map(|a| a.key.clone()).collect();
    let core = Arc::clone(&w.core);
    let (has_begun, release) =
        hang_reads(move |hook| core.test_before_data_read(move |app| hook(app)));
    let threads: Vec<_> = keys
        .iter()
        .map(|key| {
            let (core, key) = (Arc::clone(&w.core), key.clone());
            std::thread::spawn(move || core.data(&key))
        })
        .collect();
    has_begun.recv_timeout(PATIENCE).unwrap();
    has_begun.recv_timeout(PATIENCE).unwrap();
    assert!(has_begun.recv_timeout(SOON).is_err());
    assert_eq!(w.core.data_reads(), 2);
    assert_eq!(w.core.measurements_running(), (0, 2));
    // Sizes have their own turns.
    assert!(w.core.size(&keys[0]).bytes.is_some() || apps[0].name == NO_SIZE);

    // A job begins while the third waits: when its turn comes it is "busy", not measured.
    let slot = w.core.test_take_slot().unwrap();
    release.send(()).unwrap();
    release.send(()).unwrap();
    let answers: Vec<AppDataView> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    drop(slot);
    assert_eq!(w.core.data_reads(), 2);
    assert_eq!(w.core.measurements_running(), (0, 0));
    let busy = answers
        .iter()
        .filter(|answer| answer.state == DataState::Busy)
        .count();
    assert_eq!(busy, 1, "{answers:?}");
    // Without a job the next one is measured.
    drop(release);
    assert_ne!(w.core.data(&keys[2]).state, DataState::Busy);
    assert_eq!(w.core.data_reads(), 3);
}

#[test]
fn a_measurement_that_panics_holds_no_turn_and_no_mark() {
    let w = world();
    let apps = w.core.list_apps().unwrap().apps;
    let keys: Vec<AppKey> = apps.iter().map(|a| a.key.clone()).collect();
    assert!(keys.len() >= 8);
    w.core.test_before_size_read(|_| panic!("the size broke"));
    w.core.test_before_data_read(|_| panic!("the data broke"));
    // More panics than there are turns.
    for key in keys.iter().take(8) {
        for _ in 0..2 {
            let size = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.core.size(key)));
            assert!(size.is_err());
            let data = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.core.data(key)));
            assert!(data.is_err());
        }
    }
    assert_eq!(w.core.measurements_running(), (0, 0));
    // Nothing waits and nothing is "being measured": the next calls measure.
    w.core.test_before_size_read(|_| {});
    w.core.test_before_data_read(|_| {});
    let reads = (w.core.size_reads(), w.core.data_reads());
    let key = w.app(CALENDAR);
    assert!(w.core.size(&key).bytes.is_some());
    assert_ne!(w.core.data(&key).state, DataState::Busy);
    assert_eq!(
        (w.core.size_reads(), w.core.data_reads()),
        (reads.0 + 1, reads.1 + 1)
    );
}

#[test]
fn a_size_measured_while_the_list_is_read_anew_is_not_kept() {
    let w = world();
    let key = w.app(CALENDAR);
    let core = Arc::clone(&w.core);
    let (has_begun, release) =
        hang_reads(move |hook| core.test_before_size_read(move |app| hook(app)));
    let walk = {
        let (core, key) = (Arc::clone(&w.core), key.clone());
        std::thread::spawn(move || core.size(&key))
    };
    has_begun.recv_timeout(PATIENCE).unwrap();
    // The window reads the list anew while the walk runs: an update may have come between.
    w.core.list_apps().unwrap();
    release.send(()).unwrap();
    let old = walk.join().unwrap();
    assert!(old.bytes.is_some());
    assert_eq!(w.core.size_reads(), 1);
    // The old walk's answer was not kept: the next call measures anew, and that one is kept.
    drop(release);
    assert_eq!(w.core.size(&key), old);
    assert_eq!(w.core.size_reads(), 2);
    assert_eq!(w.core.size(&key), old);
    assert_eq!(w.core.size_reads(), 2);
}

// ---- data it keeps ----

/// Whether the made-up system of this computer's kind keeps data under the exact identifier
/// of the calendar: a bundle on macOS and a Flatpak application on Linux do, an entry of the
/// Windows registry does not.
const CALENDAR_HAS_DATA_PLACES: bool = !cfg!(windows);

#[test]
fn the_data_an_application_keeps_is_what_the_leftover_scan_finds_after_its_uninstall() {
    let w = world();
    let key = w.app(CALENDAR);
    let before = tree_of(&w.dir);
    let data = w.core.data(&key);
    assert_eq!(w.core.data_reads(), 1);
    // Measured anew each time: nothing of it is kept.
    assert_eq!(w.core.data(&key), data);
    assert_eq!(w.core.data_reads(), 2);
    // Nothing was planned, run, asked or written, and no job slot is held.
    assert_eq!(tree_of(&w.dir), before);
    assert!(w.core.waiting_plans().is_empty());
    assert!(w.core.list_history(10).unwrap().jobs.is_empty());
    assert!(w.core.list_recovery().unwrap().items.is_empty());
    assert_eq!(w.consent.count(), 0);
    assert!(!w.core.slot_taken());
    if !CALENDAR_HAS_DATA_PLACES {
        assert_eq!(data, AppDataView::without_places(DataState::Unsupported));
        return;
    }
    assert_eq!(data.state, DataState::Measured);
    assert!(!data.places.is_empty());
    // A container of macOS is named and never opened while its application is installed:
    // it has no numbers, and the sum is then "more than". Everything else is measured.
    let is_container =
        |place: &DataPlaceView| place.display_path.starts_with("~/Library/Containers/");
    let containers = data.places.iter().filter(|p| is_container(p)).count();
    assert_eq!(containers, usize::from(cfg!(target_os = "macos")));
    assert_eq!(data.complete, containers == 0);
    let known: u64 = data.places.iter().filter_map(|place| place.bytes).sum();
    assert_eq!(data.total_bytes, known);
    assert!(known > 0);
    for place in &data.places {
        assert!(place.display_path.starts_with(TILDE), "{place:?}");
        if is_container(place) {
            assert_eq!((place.bytes, place.entries), (None, None), "{place:?}");
        } else {
            assert!(
                place.bytes.is_some() && place.entries.unwrap() >= 1,
                "{place:?}"
            );
        }
    }

    // After the uninstall the scan names the same places with the same numbers.
    let job = w.removed(CALENDAR);
    let scan = w.core.scan_leftovers(job).unwrap();
    let mut found: Vec<DataPlaceView> = scan
        .candidates
        .iter()
        .filter(|candidate| candidate.place.is_some())
        .map(|candidate| DataPlaceView {
            display_path: candidate.display_path.clone(),
            bytes: candidate.bytes,
            entries: candidate.entries,
        })
        .collect();
    found.sort_by(|a, b| a.display_path.cmp(&b.display_path));
    let mut measured = data.places.clone();
    measured.sort_by(|a, b| a.display_path.cmp(&b.display_path));
    // The scan, which the person started with the uninstall, has read the container too.
    for (place, scanned) in measured.iter_mut().zip(&found) {
        if is_container(place) {
            assert_eq!(place.display_path, scanned.display_path);
            assert!(scanned.bytes.unwrap() > 0 && scanned.entries.unwrap() >= 1);
            *place = scanned.clone();
        }
    }
    assert_eq!(measured, found);

    // And now it is gone: nothing is said about an application that is not listed.
    assert_eq!(
        w.core.data(&key),
        AppDataView::without_places(DataState::Gone)
    );
}

#[test]
fn data_is_not_measured_while_a_job_holds_the_slot_or_the_same_application_is_measured() {
    use std::sync::mpsc;
    let w = world();
    let key = w.app(CALENDAR);
    let busy = AppDataView::without_places(DataState::Busy);
    let free = w.core.data(&key);
    assert_ne!(free.state, DataState::Busy);
    assert_eq!(w.core.data_reads(), 1);

    // A confirmation is open or a job runs: "busy", and the engine is not asked.
    let slot = w.core.test_take_slot().unwrap();
    assert_eq!(w.core.data(&key), busy);
    assert_eq!(w.core.data(&key), busy);
    assert_eq!(w.core.data_reads(), 1);
    // A size is still read: it touches nothing a job works on.
    assert!(w.core.size(&key).bytes.is_some());
    // Asking took no slot and gave none back.
    assert!(w.core.slot_taken());
    drop(slot);
    assert!(!w.core.slot_taken());
    assert_eq!(w.core.data(&key), free);
    assert_eq!(w.core.data_reads(), 2);

    // The same from inside the dialog of a real uninstall.
    let seen: Arc<Mutex<Vec<AppDataView>>> = Arc::default();
    let (core, asked, log) = (Arc::clone(&w.core), key.clone(), Arc::clone(&seen));
    w.consent.set(move |_| {
        log.lock().unwrap().push(core.data(&asked));
        false
    });
    assert!(matches!(
        w.uninstall(CALENDAR),
        RunOutcomeView::Declined { .. }
    ));
    assert_eq!(*seen.lock().unwrap(), std::slice::from_ref(&busy));
    // See the test of the open dialog: the answer above holds the core.
    w.consent.set(|_| true);
    assert_eq!(w.core.data_reads(), 2);

    // One measurement per application at a time. This one hangs until the test lets go.
    let (started, has_started) = mpsc::channel();
    let started = Mutex::new(started);
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let hangs = key.clone();
    w.core.test_before_data_read(move |app| {
        if *app == hangs {
            started.lock().unwrap().send(()).unwrap();
            released.lock().unwrap().recv().unwrap();
        }
    });
    let first = {
        let (core, key) = (Arc::clone(&w.core), key.clone());
        std::thread::spawn(move || core.data(&key))
    };
    has_started.recv().unwrap();
    for _ in 0..5 {
        assert_eq!(w.core.data(&key), busy);
    }
    assert_eq!(w.core.data_reads(), 3);
    // Another application is measured meanwhile.
    assert_ne!(w.core.data(&w.app("Lumavane Notes")).state, DataState::Busy);
    assert_eq!(w.core.data_reads(), 4);
    release.send(()).unwrap();
    assert_eq!(first.join().unwrap(), free);
    // The mark is gone with the measurement.
    w.core.test_before_data_read(|_| {});
    assert_eq!(w.core.data(&key), free);
}

#[test]
fn data_of_an_application_that_is_not_listed_is_gone_and_of_one_never_offered_unsupported() {
    let w = world();
    let apps = w.core.list_apps().unwrap().apps;
    let key = |name: &str| apps.iter().find(|a| a.name == name).unwrap().key.clone();
    let before = tree_of(&w.dir);
    let gone = AppDataView::without_places(DataState::Gone);
    let unsupported = AppDataView::without_places(DataState::Unsupported);
    let mut unknown = key(CALENDAR);
    unknown.id = AppId::new("com.example.not-installed").unwrap();
    assert_eq!(w.core.data(&unknown), gone);
    // Another source or scope is another application.
    let mut other = key(CALENDAR);
    other.scope = Scope::Machine;
    assert_eq!(w.core.data(&other), gone);
    // SpiderCleaner itself, a security product and a package of the system: nothing is said.
    for name in ["SpiderCleaner", "Ironbriar Shield", NO_SIZE] {
        assert_eq!(w.core.data(&key(name)), unsupported, "{name}");
    }
    assert_eq!(tree_of(&w.dir), before);
    assert_eq!(w.consent.count(), 0);
}
