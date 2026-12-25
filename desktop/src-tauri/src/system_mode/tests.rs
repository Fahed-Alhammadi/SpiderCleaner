//! The tests of the `system` mode. They exist only in a release test build, because the file
//! they test does.
//!
//! The first tests use made-up folders and open nothing of the computer they run on. The last
//! one opens the real system through the whole app layer. It returns at once unless
//! `SPIDERCLEANER_REAL_TESTS=throwaway-machine` is set: it is for throwaway containers and
//! test machines, never for a computer somebody uses.

use super::*;
use spidercleaner_core::{DEV_IDENTIFIER, RELEASE_IDENTIFIER};
use std::path::PathBuf;

fn rel(text: &str) -> RelPath {
    RelPath::parse(text).unwrap()
}

#[test]
fn the_data_folder_must_lie_below_the_home_folder() {
    #[cfg(unix)]
    {
        let home = Path::new("/home/example");
        assert_eq!(
            data_below_home(
                home,
                Path::new("/home/example/.local/share/io.spidercleaner.desktop/data")
            ),
            Some(rel(".local/share/io.spidercleaner.desktop/data"))
        );
        for elsewhere in [
            "/home/example",
            "/home/example2/data",
            "/srv/data/io.spidercleaner.desktop/data",
            "/home/example/../other/data",
            "relative/data",
        ] {
            assert_eq!(
                data_below_home(home, Path::new(elsewhere)),
                None,
                "{elsewhere}"
            );
        }
        assert_eq!(
            data_below_home(Path::new("home"), Path::new("home/data")),
            None
        );
    }
    #[cfg(windows)]
    {
        let home = Path::new(r"C:\Users\example");
        assert_eq!(
            data_below_home(
                home,
                Path::new(r"C:\Users\example\AppData\Local\io.spidercleaner.desktop\data")
            ),
            Some(rel("AppData/Local/io.spidercleaner.desktop/data"))
        );
        for elsewhere in [r"C:\Users\example", r"D:\data", r"C:\Users\other\data"] {
            assert_eq!(
                data_below_home(home, Path::new(elsewhere)),
                None,
                "{elsewhere}"
            );
        }
    }
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn made_up_dirs(tmp: &tempfile::TempDir) -> SystemDirs {
    let home = tmp.path().canonicalize().unwrap().join("home");
    std::fs::create_dir(&home).unwrap();
    SystemDirs {
        data: home.join("data-parent").join("data"),
        home,
    }
}

/// Without the released identifier there is no permit, and without a permit nothing is opened
/// and nothing is created, also in a release build.
#[test]
fn another_identifier_opens_nothing_and_creates_nothing() {
    let Some(platform) = Platform::current() else {
        return;
    };
    for identifier in [DEV_IDENTIFIER, "io.example.other"] {
        let tmp = tempfile::tempdir().unwrap();
        let dirs = made_up_dirs(&tmp);
        let safety = BuildSafety::current(identifier);
        assert!(!safety.may_act_on_real_roots());
        let refused = open(&safety, platform, &dirs, EnginePorts::system()).unwrap_err();
        assert_eq!(refused, UnavailableReason::NoAdapter, "{identifier}");
        assert!(names_in(&dirs.home).is_empty());
    }
}

/// A data folder that is not below the home folder is refused before anything is opened.
#[test]
fn a_data_folder_elsewhere_opens_nothing() {
    let Some(platform) = Platform::current() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let mut dirs = made_up_dirs(&tmp);
    dirs.data = tmp.path().canonicalize().unwrap().join("elsewhere");
    let safety = BuildSafety::current(RELEASE_IDENTIFIER);
    let refused = open(&safety, platform, &dirs, EnginePorts::system()).unwrap_err();
    assert_eq!(refused, UnavailableReason::OpenFailed);
    assert!(names_in(&dirs.home).is_empty());
    assert_eq!(names_in(&tmp.path().canonicalize().unwrap()), ["home"]);
}

/// True only on a machine that was made for these tests.
fn throwaway_machine() -> bool {
    let allowed = std::env::var("SPIDERCLEANER_REAL_TESTS").as_deref() == Ok("throwaway-machine");
    if !allowed {
        println!(
            "NOT RUN: this test opens the real system. It runs only on a throwaway machine, \
             with SPIDERCLEANER_REAL_TESTS=throwaway-machine."
        );
    }
    allowed
}

/// A start of the `system` mode on a disk without one free byte: the reason is the full disk,
/// not the general one, and the next start with room works. The home folder is a made-up one
/// on a small volume, so nothing of the test user is touched. But the adapter that is opened
/// is the real one of this system, so the test runs only on a throwaway machine, and only
/// where a small volume was prepared (`SPIDERCLEANER_TEST_SMALL_ROOT`, see
/// `sample::small_volume`).
#[test]
fn a_start_on_a_full_disk_says_that_the_disk_is_full() {
    use crate::sample::small_volume::{
        OnSmallVolume, empty_the_volume, fill_the_volume, reserves_below,
    };

    let Some(platform) = Platform::current() else {
        return;
    };
    let Some(small) = crate::sample::small_volume::root() else {
        println!("NOT RUN: SPIDERCLEANER_TEST_SMALL_ROOT is not set.");
        return;
    };
    if !throwaway_machine() {
        return;
    }
    let _turn = crate::sample::small_volume::turn();
    let base = small.join(format!("system-{}", std::process::id()));
    let filler = small.join(format!("system-filler-{}", std::process::id()));
    let _made = OnSmallVolume(vec![filler.clone(), base.clone()]);
    let home = base.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let dirs = SystemDirs {
        data: home
            .join("data-parent")
            .join(RELEASE_IDENTIFIER)
            .join(crate::SYSTEM_DATA_DIR),
        home,
    };
    let safety = BuildSafety::current(RELEASE_IDENTIFIER);
    let start = || open(&safety, platform, &dirs, EnginePorts::system());

    // With room: the levels of the data folder are made and the engine opens.
    drop(start().unwrap_or_else(|reason| panic!("the first start was refused: {reason:?}")));
    assert!(dirs.data.is_dir());

    let reserves = reserves_below(&dirs.data);
    assert_eq!(reserves.len(), 1, "{reserves:?}");
    std::fs::remove_file(&reserves[0]).unwrap();
    fill_the_volume(&filler);
    let refused = start().map(drop).unwrap_err();
    assert_eq!(refused, UnavailableReason::DiskFull);

    // Room again: the same start works.
    empty_the_volume(&filler);
    drop(start().unwrap_or_else(|reason| panic!("the start with room was refused: {reason:?}")));
    println!("RAN: the system mode named the full disk and opened again with room.");
}

/// The real home folder of the test user. The engine's folder goes into a folder of its own
/// below it, which the test removes again.
fn real_dirs() -> SystemDirs {
    let home = PathBuf::from(
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .expect("the test user has a home folder"),
    );
    let data = home
        .join("spidercleaner-app-test")
        .join(crate::SYSTEM_DATA_DIR);
    SystemDirs { home, data }
}

/// The whole app layer on the real system of a throwaway machine: the mode, the list, the
/// detail of every application, and that nothing is changed by looking.
#[test]
fn the_app_lists_the_real_system_of_a_throwaway_machine() {
    use crate::consent::{Consent, Prompt};
    use crate::core_state::{AppCore, CoreParts};
    use crate::dto::{AppStateView, EngineStateView, JobProgressView, UpdateStateView};
    use crate::events::Events;

    struct NeverAsked;
    impl Consent for NeverAsked {
        fn ask(&self, prompt: &Prompt) -> bool {
            panic!("a list must not ask: {prompt:?}")
        }
        fn tell(&self, _: &str) {}
    }
    struct Silent;
    impl Events for Silent {
        fn app_state(&self, _: &AppStateView) {}
        fn job_progress(&self, _: &JobProgressView) {}
        fn update_state(&self, _: &UpdateStateView) {}
    }

    if !throwaway_machine() {
        return;
    }
    let dirs = real_dirs();
    let core = AppCore::start(CoreParts {
        safety: BuildSafety::current(RELEASE_IDENTIFIER),
        app_data_dir: dirs.home.join("spidercleaner-app-test-unused"),
        system_dirs: Some(dirs.clone()),
        consent: Arc::new(NeverAsked),
        events: Arc::new(Silent),
        clock: Arc::new(spidercleaner_engine::SystemClock),
    });
    let state = core.state();
    let EngineStateView::System {
        platform,
        read_only,
        journal_damaged,
        cleanup_available,
        ..
    } = &state.engine
    else {
        panic!("not the system mode: {state:?}")
    };
    assert_eq!(Some(*platform), Platform::current());
    assert!(!read_only && journal_damaged.is_none());
    // Leftovers can be moved on every system where the exact-identifier rule is on.
    assert_eq!(
        *cleanup_available,
        spidercleaner_core::exact_id::EXACT_ID_CLEANUP_ON_REAL_ROOTS
    );

    let apps = core.list_apps().unwrap();
    assert!(
        !apps.sample,
        "real applications are never called sample data"
    );
    println!(
        "listed {} applications, complete: {}",
        apps.apps.len(),
        apps.complete
    );
    let mut offered = 0;
    for app in &apps.apps {
        let detail = core.app_detail(&app.key).unwrap();
        assert_eq!(detail.key, app.key);
        // An application is offered with a method, or is read-only with a reason. Never both
        // and never neither.
        assert_eq!(
            detail.method.is_some(),
            detail.read_only.is_empty(),
            "{detail:?}"
        );
        offered += usize::from(detail.method.is_some());
    }
    println!(
        "offered: {offered}, read-only: {}",
        apps.apps.len() - offered
    );
    // Looking made the engine's own folder and nothing else of ours.
    assert!(dirs.data.join("engine.lock").exists());
    assert!(core.list_removals().unwrap().removed.is_empty());
    drop(core);
    std::fs::remove_dir_all(dirs.data.parent().unwrap()).unwrap();
}

/// The whole app layer on a prepared Linux container: the dummy packages and the stand-in for
/// `pkexec` of `crates/adapter-linux/tests/real/in-container.sh`. It uninstalls one dummy
/// package and one dummy Flatpak through `AppCore`, exactly as the window would, and checks
/// what the native dialog was asked, which command reached the stand-in, and what the system
/// says afterwards.
///
/// What it cannot show: the password prompt of polkit, and the native dialog itself (the
/// consent here answers by itself and keeps what it was asked).
#[cfg(target_os = "linux")]
#[test]
fn the_app_uninstalls_dummies_through_the_real_flow_in_a_prepared_container() {
    use crate::consent::{Consent, Prompt};
    use crate::core_state::{AppCore, CoreParts};
    use crate::dto::{
        AppStateView, ErrorCode, JobProgressView, JobResultView, RunOutcomeView, UninstallChoice,
        UpdateStateView,
    };
    use crate::events::Events;
    use spidercleaner_core::{AppId, AppKey, InstallSource, Scope};
    use spidercleaner_platform::{Elevation, ReadOnlyReason, UninstallMethod};
    use std::sync::Mutex;

    const MARKER: &str = "/etc/spidercleaner-throwaway";
    const PKEXEC_LOG: &str = "/tmp/spidercleaner-pkexec.log";

    #[derive(Default)]
    struct Yes(Mutex<Vec<Prompt>>);
    impl Consent for Yes {
        fn ask(&self, prompt: &Prompt) -> bool {
            self.0.lock().unwrap().push(prompt.clone());
            true
        }
        fn tell(&self, _: &str) {}
    }
    struct Silent;
    impl Events for Silent {
        fn app_state(&self, _: &AppStateView) {}
        fn job_progress(&self, _: &JobProgressView) {}
        fn update_state(&self, _: &UpdateStateView) {}
    }

    if !throwaway_machine() {
        return;
    }
    let Ok(marker) = std::fs::read_to_string(MARKER) else {
        println!("NOT RUN: {MARKER} is missing. This is not a prepared container.");
        return;
    };
    let deb = |id: &str| AppKey {
        source: InstallSource::Deb,
        scope: Scope::Machine,
        id: AppId::new(id).unwrap(),
    };
    let dirs = real_dirs();
    let consent = Arc::new(Yes::default());
    let core = AppCore::start(CoreParts {
        safety: BuildSafety::current(RELEASE_IDENTIFIER),
        app_data_dir: dirs.home.join("spidercleaner-app-test-unused"),
        system_dirs: Some(dirs.clone()),
        consent: Arc::clone(&consent) as Arc<dyn Consent>,
        events: Arc::new(Silent),
        clock: Arc::new(spidercleaner_engine::SystemClock),
    });
    let installed = |core: &AppCore, key: &AppKey| {
        core.list_apps()
            .unwrap()
            .apps
            .iter()
            .any(|app| &app.key == key)
    };

    // Read-only entries: listed, with their reason, and no plan is made for them.
    let core_package = deb("spidercleaner-dummy-core");
    let detail = core.app_detail(&core_package).unwrap();
    assert_eq!(detail.read_only, [ReadOnlyReason::EssentialPackage]);
    assert_eq!(detail.method, None);
    let needed = deb("spidercleaner-dummy-notes");
    let detail = core.app_detail(&needed).unwrap();
    assert_eq!(detail.read_only, [ReadOnlyReason::WouldRemoveOthers]);
    for key in [&core_package, &needed] {
        let refused = core
            .plan_uninstall(key, UninstallChoice::default())
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::Blocked, "{key:?}");
    }
    assert!(consent.0.lock().unwrap().is_empty());

    // One package through the whole flow, with "also remove system settings".
    let solo = deb("spidercleaner-dummy-solo");
    assert!(installed(&core, &solo));
    let detail = core.app_detail(&solo).unwrap();
    assert_eq!(detail.method, Some(UninstallMethod::AptRemove));
    assert!(detail.read_only.is_empty());
    let plan = core
        .plan_uninstall(
            &solo,
            UninstallChoice {
                remove_system_settings: true,
            },
        )
        .unwrap();
    let preview = plan.preview.clone().expect("a preview on a real system");
    assert_eq!(preview.method, UninstallMethod::AptRemove);
    assert_eq!(preview.removes, ["spidercleaner-dummy-solo"]);
    assert_eq!(preview.elevation, Elevation::SystemPrompt);
    assert!(preview.options.remove_system_settings);
    let outcome = core.run_plan(plan.id).unwrap();
    let RunOutcomeView::Finished { result } = outcome else {
        panic!("the consent said yes: {outcome:?}")
    };
    let JobResultView::Uninstall(result) = *result else {
        panic!("not an uninstall")
    };
    assert!(result.verified_removed, "{result:?}");
    // The dialog was written from the adapter's answer.
    let asked = consent.0.lock().unwrap().last().cloned().unwrap();
    assert!(
        asked
            .body
            .contains("asks the package system to remove this package:\nspidercleaner-dummy-solo")
    );
    assert!(
        asked
            .body
            .contains("The system asks for your password once.")
    );
    assert!(
        asked
            .body
            .contains("Settings of the package for the whole system are removed too.")
    );
    assert!(!asked.body.contains("Sample data"));
    // Exactly one command reached the stand-in for pkexec, and it is the one the design names.
    let log = std::fs::read_to_string(PKEXEC_LOG).unwrap();
    assert_eq!(
        log.lines().last(),
        Some("/usr/bin/dpkg --purge spidercleaner-dummy-solo")
    );
    assert!(!installed(&core, &solo));
    assert!(!Path::new("/etc/spidercleaner-dummy-solo.conf").exists());
    let removals = core.list_removals().unwrap().removed;
    assert!(removals.iter().any(|row| row.app == solo && row.can_scan));
    // A Debian package has no place in the table: nothing is found, and nothing was unreadable.
    let scan = core.scan_leftovers(result.job).unwrap();
    assert!(scan.candidates.is_empty() && scan.unreadable.is_empty());
    assert!(scan.cleanup_available);

    // A Flatpak of the user: no password, then its data folder is found, moved and put back.
    if marker.contains("flatpak-user") {
        let flatpak = AppKey {
            source: InstallSource::Flatpak,
            scope: Scope::CurrentUser,
            id: AppId::new("org.example.SpiderDummy").unwrap(),
        };
        let data = dirs.home.join(".var/app/org.example.SpiderDummy");
        std::fs::create_dir_all(data.join("config")).unwrap();
        std::fs::write(data.join("config/settings.ini"), b"kept=1\n").unwrap();
        let before = log.lines().count();
        let plan = core
            .plan_uninstall(&flatpak, UninstallChoice::default())
            .unwrap();
        let preview = plan.preview.clone().unwrap();
        assert_eq!(preview.method, UninstallMethod::FlatpakUser);
        assert_eq!(preview.elevation, Elevation::None);
        let RunOutcomeView::Finished { result } = core.run_plan(plan.id).unwrap() else {
            panic!("the consent said yes")
        };
        let JobResultView::Uninstall(result) = *result else {
            panic!("not an uninstall")
        };
        assert!(result.verified_removed, "{result:?}");
        let asked = consent.0.lock().unwrap().last().cloned().unwrap();
        assert!(
            asked
                .body
                .contains("asks Flatpak to remove this application for your user")
        );
        assert!(!asked.body.contains("password"));
        // Nothing went through pkexec.
        assert_eq!(
            std::fs::read_to_string(PKEXEC_LOG).unwrap().lines().count(),
            before
        );
        let scan = core.scan_leftovers(result.job).unwrap();
        let [candidate] = scan.candidates.as_slice() else {
            panic!("one leftover: {:?}", scan.candidates)
        };
        assert_eq!(candidate.display_path, "~/.var/app/org.example.SpiderDummy");
        assert!(candidate.selectable && !candidate.preselected);
        let plan = core.plan_cleanup(scan.id, &[candidate.id]).unwrap();
        let RunOutcomeView::Finished { .. } = core.run_plan(plan.id).unwrap() else {
            panic!("the consent said yes")
        };
        assert!(!data.exists(), "the leftover was moved");
        let items = core.list_recovery().unwrap().items;
        let [item] = items.as_slice() else {
            panic!("one item: {items:?}")
        };
        let plan = core.plan_restore(&[item.item]).unwrap();
        let RunOutcomeView::Finished { .. } = core.run_plan(plan.id).unwrap() else {
            panic!("the consent said yes")
        };
        assert_eq!(
            std::fs::read(data.join("config/settings.ini")).unwrap(),
            b"kept=1\n"
        );
        println!("flatpak: uninstalled, leftover moved and put back");
    } else {
        println!("NOT RUN: the Flatpak steps. The container has no dummy Flatpak.");
    }
    drop(core);
    std::fs::remove_dir_all(dirs.data.parent().unwrap()).unwrap();
}
