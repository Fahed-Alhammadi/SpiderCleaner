//! The whole way on real Windows, on the Windows test machine only: a dummy application in
//! the user's own `AppData\Local\Programs` whose uninstaller removes its entry and leaves its
//! folder. It is uninstalled through the real adapter and the engine, verified, its folder is
//! shown as a leftover, moved into the recovery folder, restored, moved again and purged.
//!
//! This file is built only by `cargo test --release` on Windows, and its test returns at once
//! unless `SPIDERCLEANER_REAL_TESTS=throwaway-machine` is set. Never set it on a computer
//! somebody works on: the engine of this test opens the real profile folder of the signed-in
//! user.
//!
//! What it touches, all named `SpiderCleanerTest-<process>` and all made by the test itself:
//! one key in the uninstall list (of the machine when the test runs with administrator
//! rights, of the user otherwise), the folder `AppData\Local\Programs\SpiderCleanerTest-...`,
//! one folder in `AppData\Roaming` named like the dummy, and the engine's own data folder
//! `AppData\Local\SpiderCleanerTest-...-data`. Everything is removed at the end, also when
//! the test fails.

#![cfg(all(not(debug_assertions), target_os = "windows"))]

use spidercleaner_adapter_windows::real::RealSystem;
use spidercleaner_adapter_windows::{WaitLimits, WindowsAdapter};
use spidercleaner_core::{
    AppId, AppKey, BuildSafety, CancelToken, Classification, InstallSource, JobOutcome,
    NativeOutcome, PlaceId, RELEASE_IDENTIFIER, RelPath, Scope,
};
use spidercleaner_engine::{Engine, EngineConfig, EnginePorts};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::system::SystemClock;
use spidercleaner_platform::{PlatformAdapter, UninstallOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const MARKER: &str = "spidercleaner-test-dummy.txt";

const LIMITS: WaitLimits = WaitLimits {
    poll_ms: 200,
    limit_ms: 120_000,
    settle_ms: 3_000,
    handoff_ms: 8_000,
};

fn elevated() -> bool {
    spidercleaner_winsys::is_elevated().expect("Windows says whether this program is elevated")
}

fn registry() -> &'static Key {
    if elevated() {
        LOCAL_MACHINE
    } else {
        CURRENT_USER
    }
}

fn dummy_exe() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    test.ancestors()
        .map(|dir| dir.join("examples").join("dummy_app.exe"))
        .find(|exe| exe.is_file())
        .unwrap_or_else(|| panic!("dummy_app.exe is not built near {}", test.display()))
}

/// Everything the test makes outside its temporary folder. Dropping it removes all of it.
struct Made {
    key_name: String,
    install: PathBuf,
    roaming: PathBuf,
    data: PathBuf,
}

impl Drop for Made {
    fn drop(&mut self) {
        if !self.key_name.starts_with("SpiderCleanerTest-") {
            return;
        }
        for root in [CURRENT_USER, LOCAL_MACHINE] {
            if let Ok(parent) = root.options().read().write().open(UNINSTALL) {
                let _ = parent.remove_tree(&self.key_name);
            }
        }
        for dir in [&self.install, &self.roaming, &self.data] {
            // Only ever a folder this test named.
            if dir.to_string_lossy().contains("SpiderCleanerTest-") {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

/// Every file below `top` with its content, by its path below `top`.
fn content(top: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(dir: &Path, top: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, top, out);
            } else {
                let name = path
                    .strip_prefix(top)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                out.push((name, std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(top, top, &mut out);
    out.sort();
    out
}

#[test]
fn a_dummy_in_the_users_programs_is_uninstalled_and_its_folder_cleaned_restored_and_purged() {
    if std::env::var("SPIDERCLEANER_REAL_TESTS").as_deref() != Ok("throwaway-machine") {
        println!("not run: set SPIDERCLEANER_REAL_TESTS=throwaway-machine on a test machine");
        return;
    }
    let permit = BuildSafety::current(RELEASE_IDENTIFIER)
        .real_roots_permit()
        .expect("a release build with the released identifier");
    let profile = PathBuf::from(std::env::var_os("USERPROFILE").expect("USERPROFILE is set"));
    let tag = format!("SpiderCleanerTest-{}", std::process::id());
    let display_name = format!("{tag} Dummy");
    let made = Made {
        key_name: tag.clone(),
        install: profile.join(r"AppData\Local\Programs").join(&tag),
        roaming: profile.join(r"AppData\Roaming").join(&display_name),
        data: profile.join(r"AppData\Local").join(format!("{tag}-data")),
    };
    println!("elevated: {}, profile: {}", elevated(), profile.display());

    // "Install" it: the folder with files, the entry, and a folder named like it.
    std::fs::create_dir_all(made.install.join("data").join("deep")).unwrap();
    std::fs::write(made.install.join(MARKER), b"made by a test\n").unwrap();
    std::fs::write(made.install.join("settings.ini"), b"[dummy]\nleft=1\n").unwrap();
    std::fs::write(
        made.install.join("data").join("deep").join("blob.bin"),
        [7u8; 4096],
    )
    .unwrap();
    let locked = made.install.join("data").join("read-only.txt");
    std::fs::write(&locked, b"read only").unwrap();
    let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&locked, permissions).unwrap();
    std::fs::create_dir_all(&made.roaming).unwrap();
    std::fs::write(made.roaming.join("profile.json"), b"{}").unwrap();
    // The uninstaller lies in the folder, as an installer puts it there. Only then can the
    // folder be chosen afterwards: an entry must prove the folder by its own uninstaller.
    let uninstaller = made.install.join("uninstall.exe");
    std::fs::copy(dummy_exe(), &uninstaller).unwrap();
    let key = registry().create(format!("{UNINSTALL}\\{tag}")).unwrap();
    for (name, value) in [
        ("DisplayName", display_name.clone()),
        ("DisplayVersion", "1.0.0".to_owned()),
        ("Publisher", "SpiderCleaner Test Publisher".to_owned()),
        (
            "UninstallString",
            format!(
                "\"{}\" keep-files {tag} \"{}\"",
                uninstaller.display(),
                made.install.display()
            ),
        ),
        ("InstallLocation", made.install.display().to_string()),
    ] {
        key.set_string(name, &value).unwrap();
    }
    drop(key);
    let before = content(&made.install);
    assert_eq!(before.len(), 5);

    // The real adapter on the real profile, and an engine with its own data folder.
    let root = Arc::new(FsRoot::open_real(&profile, &permit).unwrap());
    let adapter: Arc<dyn PlatformAdapter> = Arc::new(
        WindowsAdapter::new(
            root,
            RelPath::root(),
            Arc::new(RealSystem::new(&permit).unwrap()),
            Arc::new(SystemClock),
        )
        .with_limits(LIMITS),
    );
    let data_dir = RelPath::parse(&format!("AppData/Local/{tag}-data")).unwrap();
    let engine = Engine::open(
        EngineConfig::new(data_dir),
        Arc::clone(&adapter),
        permit,
        EnginePorts::system(),
    )
    .unwrap();
    let app = AppKey {
        source: InstallSource::UninstallEntry,
        scope: if elevated() {
            Scope::Machine
        } else {
            Scope::CurrentUser
        },
        id: AppId::new(tag.clone()).unwrap(),
    };
    let cancel = CancelToken::new();

    // 1. Uninstall with the dummy's own uninstaller, and verify.
    adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    let plan = engine.plan_uninstall(&app).unwrap();
    let summary = engine
        .run_uninstall(plan.body().id, plan.digest(), &cancel)
        .unwrap();
    assert_eq!(
        summary.native,
        Some(NativeOutcome::Succeeded),
        "{summary:?}"
    );
    let removal = summary.removal.expect("verified removed");
    assert!(registry().open(format!("{UNINSTALL}\\{tag}")).is_err());
    assert_eq!(
        content(&made.install),
        before,
        "the uninstaller left its folder"
    );
    println!("1 uninstalled and verified: the entry is gone, the folder stayed");

    // 2. The leftover scan shows the folder, and the folder named like the dummy.
    let scan = engine.scan_leftovers(&removal).unwrap();
    for candidate in &scan.candidates {
        println!(
            "  found {} ({:?}, {:?}, selectable: {})",
            candidate.path,
            candidate.place,
            candidate.class,
            candidate.selectable()
        );
    }
    let folder = scan
        .candidates
        .iter()
        .find(|c| c.place == Some(PlaceId::WinInstallFolder))
        .expect("the install folder is a leftover");
    assert_eq!(
        folder.path,
        RelPath::parse(&format!("AppData/Local/Programs/{tag}")).unwrap()
    );
    assert_eq!(folder.class, Classification::VerifiedAppData);
    assert!(folder.selectable() && !folder.preselected());
    let named = scan
        .candidates
        .iter()
        .find(|c| c.place == Some(PlaceId::WinRoamingAppData))
        .expect("the folder named like the dummy is shown");
    assert_eq!(named.class, Classification::Uncertain);
    assert!(!named.selectable());
    assert!(engine.plan_cleanup(scan.id, &[named.id]).is_err());
    assert!(engine.remains_outside(&removal).unwrap().is_empty());
    println!(
        "2 leftover shown: 1 may be chosen, {} in all",
        scan.candidates.len()
    );

    // 3. Moved into the recovery folder.
    let plan = engine.plan_cleanup(scan.id, &[folder.id]).unwrap();
    let moved = engine
        .apply(plan.body().id, plan.digest(), &cancel)
        .unwrap();
    assert_eq!(
        (moved.outcome, moved.done),
        (JobOutcome::Completed, 1),
        "{moved:?}"
    );
    assert!(!made.install.exists());
    let items = engine.recovery_items().unwrap();
    assert_eq!(items.len(), 1);
    let in_recovery = made
        .data
        .join("recovery")
        .join("items")
        .join(items[0].item.to_string())
        .join("object");
    assert_eq!(content(&in_recovery), before);
    assert!(made.roaming.join("profile.json").is_file());
    println!("3 moved to recovery: {} bytes", moved.bytes);

    // 4. Restored to where it was, as it was.
    let ids: Vec<_> = items.iter().map(|item| item.item).collect();
    let plan = engine.plan_restore(&ids).unwrap();
    let restored = engine
        .apply(plan.body().id, plan.digest(), &cancel)
        .unwrap();
    assert_eq!(
        (restored.outcome, restored.done),
        (JobOutcome::Completed, 1)
    );
    assert_eq!(content(&made.install), before);
    assert!(std::fs::metadata(&locked).unwrap().permissions().readonly());
    assert!(engine.recovery_items().unwrap().is_empty());
    println!("4 restored: the same {} files", before.len());

    // 5. Moved again and purged for good.
    let scan = engine.scan_leftovers(&removal).unwrap();
    let folder = scan
        .candidates
        .iter()
        .find(|c| c.place == Some(PlaceId::WinInstallFolder))
        .unwrap();
    let plan = engine.plan_cleanup(scan.id, &[folder.id]).unwrap();
    let moved = engine
        .apply(plan.body().id, plan.digest(), &cancel)
        .unwrap();
    assert_eq!(moved.done, 1);
    let ids: Vec<_> = engine
        .recovery_items()
        .unwrap()
        .iter()
        .map(|item| item.item)
        .collect();
    let plan = engine.plan_purge(&ids).unwrap();
    let purged = engine
        .apply(plan.body().id, plan.digest(), &cancel)
        .unwrap();
    assert_eq!(
        (purged.outcome, purged.done),
        (JobOutcome::Completed, 1),
        "{purged:?}"
    );
    assert!(engine.recovery_items().unwrap().is_empty());
    assert!(!made.install.exists());
    assert!(!in_recovery.exists());
    // The folder that was only named like the dummy was never touched.
    assert!(made.roaming.join("profile.json").is_file());
    println!("5 moved again and purged: nothing of the folder is left");
    drop(engine);
}
