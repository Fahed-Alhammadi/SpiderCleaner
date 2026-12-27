//! The binding to real Windows, on the Windows test machine only.
//!
//! This file is built only by `cargo test --release` on Windows. Every test returns at once,
//! with a note on its output, unless `SPIDERCLEANER_REAL_TESTS=throwaway-machine` is set. Never
//! set it on a computer somebody works on.
//!
//! What the tests touch: keys named `SpiderCleanerTest-...` in the uninstall list, which they
//! make and remove themselves, and folders below a temporary folder. **Where the keys are
//! made depends on the rights of the test program**, because SpiderCleaner runs no entry of
//! the current user while it is elevated: a test program without administrator rights makes
//! them for the current user, an elevated one (an SSH session of an administrator, a hosted
//! runner) makes them for the machine, in the 64-bit view. The uninstallers are a dummy program built with the tests
//! (`examples/dummy_app.rs`) and, if `makensis` is installed, one real NSIS installer made on
//! the spot. No test asks for administrator rights and none shows a window on the desktop.

#![cfg(all(not(debug_assertions), target_os = "windows"))]

use spidercleaner_adapter_windows::real::{self, RealSystem};
use spidercleaner_adapter_windows::{WaitLimits, WinSystem, WindowsAdapter};
use spidercleaner_core::{
    AppId, AppKey, BlockReason, BuildSafety, CancelToken, InstallSource, InstalledFor,
    MutationPermit, NativeOutcome, RELEASE_IDENTIFIER, RelPath, Scope,
};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::system::SystemClock;
use spidercleaner_platform::{
    Elevation, PlatformAdapter, PlatformError, ReadOnlyReason, UninstallMethod, UninstallOptions,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const MARKER: &str = "spidercleaner-test-dummy.txt";
/// `EstimatedSize` of every dummy, in kibibytes, as an installer writes it.
const DUMMY_SIZE_KIB: u32 = 4321;

/// Shorter waits than the app's, so a failing case does not take half an hour.
const LIMITS: WaitLimits = WaitLimits {
    poll_ms: 200,
    limit_ms: 120_000,
    settle_ms: 4_000,
    handoff_ms: 8_000,
};

/// Whether this test program runs with administrator rights.
fn elevated() -> bool {
    spidercleaner_winsys::is_elevated().expect("Windows says whether this program is elevated")
}

/// The root the dummies are registered under: the machine when elevated, the user otherwise.
fn root() -> &'static Key {
    if elevated() {
        LOCAL_MACHINE
    } else {
        CURRENT_USER
    }
}

fn scope() -> Scope {
    if elevated() {
        Scope::Machine
    } else {
        Scope::CurrentUser
    }
}

fn enabled() -> bool {
    if std::env::var("SPIDERCLEANER_REAL_TESTS").as_deref() == Ok("throwaway-machine") {
        return true;
    }
    println!("not run: set SPIDERCLEANER_REAL_TESTS=throwaway-machine on a test machine");
    false
}

fn permit() -> MutationPermit {
    BuildSafety::current(RELEASE_IDENTIFIER)
        .real_roots_permit()
        .expect("a release build with the released identifier")
}

/// The dummy uninstaller, built with the tests. Cargo puts examples into `examples` of the
/// profile folder, which is some levels above the test program.
fn dummy_exe() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    test.ancestors()
        .map(|dir| dir.join("examples").join("dummy_app.exe"))
        .find(|exe| exe.is_file())
        .unwrap_or_else(|| panic!("dummy_app.exe is not built near {}", test.display()))
}

/// One made-up installed application. Dropping it removes whatever is left of it.
struct Dummy {
    key_name: String,
    adapter: WindowsAdapter,
    permit: MutationPermit,
    /// Last, so that it is dropped last: Windows cannot remove a folder while a handle
    /// into it is open.
    tmp: tempfile::TempDir,
}

static NEXT: AtomicU32 = AtomicU32::new(0);

impl Dummy {
    /// "Installs" it: a folder with two files, and the entry. `mode` is the ending the
    /// uninstaller plays. `inside` puts the uninstaller into the install folder, as real
    /// applications have it.
    fn install(mode: &str, inside: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let key_name = format!("SpiderCleanerTest-{}-{n}", std::process::id());
        let install = tmp.path().join("Example Dummy");
        std::fs::create_dir(&install).unwrap();
        std::fs::write(install.join(MARKER), b"made by a test\n").unwrap();
        std::fs::write(install.join("data.bin"), [0u8; 64]).unwrap();
        let tools = tmp.path().join("tools");
        std::fs::create_dir(&tools).unwrap();
        let uninstaller = if inside { &install } else { &tools }.join("uninstall.exe");
        std::fs::copy(dummy_exe(), &uninstaller).unwrap();
        let dummy = Self::with_adapter(tmp, key_name);
        dummy.write_entry(&[
            ("DisplayName", &dummy.display_name()),
            ("DisplayVersion", "1.0.0"),
            ("Publisher", "Example Software"),
            (
                "UninstallString",
                &format!(
                    "\"{}\" {mode} {} \"{}\"",
                    uninstaller.display(),
                    dummy.key_name,
                    install.display()
                ),
            ),
            ("InstallLocation", &install.display().to_string()),
        ]);
        dummy
            .entry_key()
            .set_u32("EstimatedSize", DUMMY_SIZE_KIB)
            .unwrap();
        dummy
    }

    fn with_adapter(tmp: tempfile::TempDir, key_name: String) -> Self {
        let permit = permit();
        // The adapter's root is a made-up profile folder. The real one is not opened.
        let profile = tmp.path().join("profile");
        std::fs::create_dir(&profile).unwrap();
        let root = Arc::new(FsRoot::open_real(&profile, &permit).unwrap());
        let adapter = WindowsAdapter::new(
            root,
            RelPath::root(),
            Arc::new(RealSystem::new(&permit).unwrap()),
            Arc::new(SystemClock),
        )
        .with_limits(LIMITS);
        Self {
            tmp,
            key_name,
            adapter,
            permit,
        }
    }

    fn display_name(&self) -> String {
        format!(
            "Example Dummy {}",
            &self.key_name["SpiderCleanerTest-".len()..]
        )
    }

    fn write_entry(&self, values: &[(&str, &str)]) {
        self.write_entry_in(root(), values);
    }

    /// The dummy's own entry, open for writing.
    fn entry_key(&self) -> Key {
        root()
            .create(format!("{UNINSTALL}\\{}", self.key_name))
            .unwrap()
    }

    fn write_entry_in(&self, root: &Key, values: &[(&str, &str)]) {
        let key = root
            .create(format!("{UNINSTALL}\\{}", self.key_name))
            .unwrap();
        for (name, value) in values {
            key.set_string(name, value).unwrap();
        }
    }

    fn install_dir(&self) -> PathBuf {
        self.tmp.path().join("Example Dummy")
    }

    fn app_key(&self) -> AppKey {
        AppKey {
            source: InstallSource::UninstallEntry,
            scope: scope(),
            id: AppId::new(self.key_name.clone()).unwrap(),
        }
    }

    fn key_exists(&self) -> bool {
        root()
            .open(format!("{UNINSTALL}\\{}", self.key_name))
            .is_ok()
    }

    fn listed(&self) -> bool {
        self.adapter
            .inventory()
            .unwrap()
            .find(&self.app_key())
            .is_some()
    }

    /// The way the app does it: the preview, then the run.
    fn uninstall(&self) -> Result<NativeOutcome, PlatformError> {
        let preflight = self.adapter.preflight(&self.app_key())?;
        self.adapter
            .prepare_uninstall(&self.app_key(), &UninstallOptions::default())?;
        self.adapter
            .native_uninstall(&self.permit, &preflight.app, &CancelToken::new())
    }
}

impl Drop for Dummy {
    fn drop(&mut self) {
        // Only ever a key this test made.
        if self.key_name.starts_with("SpiderCleanerTest-") {
            for root in [CURRENT_USER, LOCAL_MACHINE] {
                if let Ok(parent) = root.options().read().write().open(UNINSTALL) {
                    let _ = parent.remove_tree(&self.key_name);
                }
            }
        }
        let copy = std::env::temp_dir().join(format!("{}-copy", self.key_name));
        if copy.join("Un_A.exe").is_file() {
            for _ in 0..50 {
                if std::fs::remove_dir_all(&copy).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn failed(outcome: &NativeOutcome) -> (Option<i32>, &str) {
    match outcome {
        NativeOutcome::Failed { exit_code, message } => (*exit_code, message.as_str()),
        other => panic!("not a failure: {other:?}"),
    }
}

#[test]
fn the_real_list_of_this_machine_can_be_read() {
    if !enabled() {
        return;
    }
    let dummy = Dummy::install("remove", false);
    let inventory = dummy.adapter.inventory().unwrap();
    assert!(inventory.complete);
    assert!(inventory.generation > 0);
    assert!(!inventory.apps.is_empty());
    let offered = inventory
        .apps
        .iter()
        .filter(|a| a.blockers.is_empty())
        .count();
    println!(
        "{} applications listed, {offered} offered, {} read-only",
        inventory.apps.len(),
        inventory.apps.len() - offered
    );
    // Nothing that is denied is ever offered, on the real list too.
    for app in &inventory.apps {
        let detail = dummy.adapter.detail(&app.key).unwrap();
        assert_eq!(detail.method.is_some(), app.blockers.is_empty(), "{app:?}");
        if app.name.to_lowercase().contains("webview2") || app.name == "Microsoft Edge" {
            assert!(!app.blockers.is_empty(), "{app:?}");
        }
    }
    // For whom each MSI product of the machine's list is installed was asked from Windows
    // Installer. What it said is printed, and it never contradicts the offer.
    let begin = Instant::now();
    let again = dummy.adapter.inventory().unwrap();
    let took = begin.elapsed();
    let products: Vec<_> = again
        .apps
        .iter()
        .filter(|a| a.key.source == InstallSource::Msi && a.key.scope == Scope::Machine)
        .collect();
    let of = |wanted| {
        products
            .iter()
            .filter(|a| a.installed_for == wanted)
            .count()
    };
    println!(
        "{} MSI products in the machine's list: {} for all users or not known, {} for this \
         user, {} not for this user. One reading of the list took {took:?}",
        products.len(),
        of(None),
        of(Some(InstalledFor::ThisUser)),
        of(Some(InstalledFor::NotThisUser))
    );
    for app in &again.apps {
        if app.installed_for.is_some() {
            assert_eq!(
                (app.key.source, app.key.scope),
                (InstallSource::Msi, Scope::Machine),
                "{app:?}"
            );
        }
        if app.installed_for == Some(InstalledFor::NotThisUser) {
            assert!(!app.blockers.is_empty(), "{app:?}");
        }
    }
    // No MSIX package is listed: the binding says "not present".
    assert!(
        inventory
            .apps
            .iter()
            .all(|a| a.key.source != InstallSource::Msix)
    );
}

#[test]
fn a_dummy_application_is_listed_uninstalled_and_verified_gone() {
    if !enabled() {
        return;
    }
    let dummy = Dummy::install("remove", false);
    let inventory = dummy.adapter.inventory().unwrap();
    let record = inventory
        .find(&dummy.app_key())
        .expect("the dummy is listed");
    assert_eq!(record.name, dummy.display_name());
    assert_eq!(record.version.as_deref(), Some("1.0.0"));
    assert_eq!(record.publisher.as_deref(), Some("Example Software"));
    assert!(record.blockers.is_empty());
    let detail = dummy.adapter.detail(&dummy.app_key()).unwrap();
    assert_eq!(detail.method, Some(UninstallMethod::WindowsUninstaller));
    assert_eq!(
        detail.location.as_deref(),
        Some(dummy.install_dir().to_str().unwrap())
    );
    let preview = dummy
        .adapter
        .prepare_uninstall(&dummy.app_key(), &UninstallOptions::default())
        .unwrap();
    assert_eq!(
        preview.elevation,
        if elevated() {
            Elevation::UninstallerMayAsk
        } else {
            Elevation::None
        }
    );
    assert_eq!(preview.removes, [dummy.display_name()]);
    // The confirmation can show exactly what will be started.
    let command = preview.command.expect("the command is shown");
    assert!(command.contains("uninstall.exe"), "{command}");
    assert!(command.contains(&dummy.key_name), "{command}");
    // The preview started nothing.
    assert!(dummy.key_exists() && dummy.install_dir().is_dir());

    assert_eq!(dummy.uninstall(), Ok(NativeOutcome::Succeeded));
    assert!(!dummy.key_exists());
    assert!(!dummy.install_dir().exists());
    assert!(!dummy.listed());
    // A second try finds nothing to uninstall.
    assert_eq!(dummy.uninstall(), Err(PlatformError::NotFound));
}

#[test]
fn an_uninstaller_that_copies_itself_to_temp_and_ends_is_waited_for() {
    if !enabled() {
        return;
    }
    // The uninstaller lies in the install folder, copies itself to the temp folder, starts
    // the copy and ends at once with code 0. The copy removes everything 3 seconds later.
    let dummy = Dummy::install("self-copy", true);
    let begin = Instant::now();
    let outcome = dummy.uninstall();
    let took = begin.elapsed();
    assert_eq!(outcome, Ok(NativeOutcome::Succeeded));
    assert!(took >= Duration::from_secs(3), "answered after {took:?}");
    assert!(took < Duration::from_secs(60), "answered after {took:?}");
    assert!(!dummy.key_exists());
    assert!(!dummy.install_dir().exists());
    assert!(!dummy.listed());
}

#[test]
fn a_cancelled_uninstaller_is_a_failure_and_nothing_is_touched() {
    if !enabled() {
        return;
    }
    let dummy = Dummy::install("cancel", false);
    let outcome = dummy.uninstall().unwrap();
    let (exit_code, message) = failed(&outcome);
    assert_eq!(exit_code, Some(1));
    assert!(message.contains("still in the list"), "{message}");
    // No second method: the entry and every file are still there.
    assert!(dummy.key_exists());
    assert!(dummy.install_dir().join("data.bin").is_file());
    assert!(dummy.listed());
}

#[test]
fn an_uninstaller_that_leaves_its_files_is_removed_and_its_folder_is_told() {
    if !enabled() {
        return;
    }
    let dummy = Dummy::install("keep-files", false);
    // The entry is gone: that is "removed" on Windows. The folder is not a failed uninstall.
    assert_eq!(dummy.uninstall(), Ok(NativeOutcome::Succeeded));
    assert!(!dummy.key_exists());
    // SpiderCleaner removed nothing by itself.
    assert!(dummy.install_dir().join("data.bin").is_file());
    // The folder lies in a temporary folder, not below the programs of this adapter's
    // profile: it is named as being somewhere else and can never be chosen.
    let traces = dummy.adapter.recorded_traces(&dummy.app_key()).unwrap();
    match traces.install_dir {
        Some(spidercleaner_platform::RecordedDir::Outside(outside)) => {
            assert!(
                outside.display_path.ends_with("Example Dummy"),
                "{outside:?}"
            );
            assert_eq!(
                outside.reason,
                spidercleaner_core::exact_id::OutsideReason::OtherLocation
            );
        }
        other => panic!("not named as outside: {other:?}"),
    }
    assert_eq!(traces.names[0], dummy.display_name());
    // Windows itself names its folders for all users.
    let dirs = RealSystem::new(&dummy.permit).unwrap().program_files_dirs();
    println!("folders for all users: {dirs:?}");
    assert!(
        dirs.iter().any(|dir| dir.ends_with("Program Files")),
        "{dirs:?}"
    );
}

#[test]
fn an_uninstaller_that_asks_for_a_restart_is_reported_as_such() {
    if !enabled() {
        return;
    }
    let dummy = Dummy::install("restart", false);
    assert_eq!(dummy.uninstall(), Ok(NativeOutcome::NeedsRestart));
}

#[test]
fn an_uninstaller_that_is_not_there_starts_nothing() {
    if !enabled() {
        return;
    }
    let dummy = Dummy::install("remove", false);
    std::fs::remove_file(dummy.tmp.path().join("tools").join("uninstall.exe")).unwrap();
    let outcome = dummy.uninstall().unwrap();
    let (exit_code, message) = failed(&outcome);
    assert_eq!(exit_code, None);
    assert!(message.starts_with("Nothing was started"), "{message}");
    assert!(dummy.key_exists());
    assert!(dummy.install_dir().join("data.bin").is_file());
}

#[test]
fn entries_the_registry_marks_or_that_name_a_shell_are_hidden_or_read_only() {
    if !enabled() {
        return;
    }
    // A shell as the uninstaller: listed, never run. The command would make a file.
    let tmp = tempfile::tempdir().unwrap();
    let proof = tmp.path().join("ran.txt");
    let shell = Dummy::with_adapter(
        tmp,
        format!("SpiderCleanerTest-{}-shell", std::process::id()),
    );
    shell.write_entry(&[
        ("DisplayName", "Example Shell Dummy"),
        (
            "UninstallString",
            &format!("cmd.exe /c echo ran>{}", proof.display()),
        ),
    ]);
    let record = shell
        .adapter
        .inventory()
        .unwrap()
        .find(&shell.app_key())
        .cloned()
        .expect("listed");
    assert_eq!(record.blockers, [BlockReason::UnsupportedSource]);
    assert_eq!(
        shell.adapter.detail(&shell.app_key()).unwrap().read_only,
        [ReadOnlyReason::UnsafeUninstallCommand]
    );
    assert_eq!(
        shell
            .adapter
            .native_uninstall(&shell.permit, &record, &CancelToken::new()),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(!proof.exists(), "the shell command ran");
    assert!(shell.key_exists());

    // `SystemComponent = 1` as a number: not in the list at all.
    let hidden = Dummy::install("remove", false);
    root()
        .create(format!("{UNINSTALL}\\{}", hidden.key_name))
        .unwrap()
        .set_u32("SystemComponent", 1)
        .unwrap();
    assert!(!hidden.listed());
    assert_eq!(hidden.uninstall(), Err(PlatformError::NotFound));
    assert!(hidden.key_exists() && hidden.install_dir().is_dir());
}

#[test]
fn a_sandbox_permit_cannot_drive_the_real_system() {
    if !enabled() {
        return;
    }
    let sandbox = BuildSafety::current(spidercleaner_core::DEV_IDENTIFIER).sandbox_permit();
    assert!(matches!(
        RealSystem::new(&sandbox),
        Err(PlatformError::PermitMismatch)
    ));
    let dummy = Dummy::install("remove", false);
    let record = dummy.adapter.preflight(&dummy.app_key()).unwrap().app;
    dummy
        .adapter
        .prepare_uninstall(&dummy.app_key(), &UninstallOptions::default())
        .unwrap();
    assert_eq!(
        dummy
            .adapter
            .native_uninstall(&sandbox, &record, &CancelToken::new()),
        Err(PlatformError::PermitMismatch)
    );
    assert!(dummy.key_exists() && dummy.install_dir().is_dir());
    // `real::open` wants a real root and a real permit.
    let tmp = tempfile::tempdir().unwrap();
    let root = Arc::new(FsRoot::open_real(tmp.path(), &permit()).unwrap());
    assert!(matches!(
        real::open(Arc::clone(&root), &sandbox, Arc::new(SystemClock)),
        Err(PlatformError::PermitMismatch)
    ));
    assert!(real::open(root, &permit(), Arc::new(SystemClock)).is_ok());
}

/// One real installer technology: an NSIS installer made on the spot, installed for the
/// current user and uninstalled through the adapter. Its uninstaller really copies itself to
/// the temp folder and ends. Skipped, with a note, when `makensis` is not installed.
#[test]
fn a_real_nsis_uninstaller_is_waited_for() {
    if !enabled() {
        return;
    }
    let makensis = PathBuf::from(r"C:\Program Files (x86)\NSIS\makensis.exe");
    if !makensis.is_file() {
        println!("not run: makensis is not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let key_name = format!("SpiderCleanerTest-{}-nsis", std::process::id());
    let install = tmp.path().join("Example NSIS Dummy");
    let setup = tmp.path().join("setup.exe");
    let script = tmp.path().join("dummy.nsi");
    let key_path = format!("{UNINSTALL}\\{key_name}");
    std::fs::write(
        &script,
        format!(
            r#"Unicode true
Name "Example NSIS Dummy"
OutFile "{setup}"
RequestExecutionLevel user
InstallDir "{install}"
Function .onInit
  SetRegView 64
FunctionEnd
Function un.onInit
  SetRegView 64
FunctionEnd
AutoCloseWindow true
Page instfiles
UninstPage instfiles
Section
  SetOutPath "$INSTDIR"
  FileOpen $0 "$INSTDIR\data.txt" w
  FileWrite $0 "made by a test"
  FileClose $0
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr {hive} "{key_path}" "DisplayName" "Example NSIS Dummy"
  WriteRegStr {hive} "{key_path}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr {hive} "{key_path}" "InstallLocation" "$INSTDIR"
SectionEnd
Section Uninstall
  SetAutoClose true
  Delete "$INSTDIR\data.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey {hive} "{key_path}"
SectionEnd
"#,
            setup = setup.display(),
            install = install.display(),
            hive = if elevated() { "HKLM" } else { "HKCU" },
        ),
    )
    .unwrap();
    let built = std::process::Command::new(&makensis)
        .arg("/V2")
        .arg(&script)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "makensis: {}",
        String::from_utf8_lossy(&built.stdout)
    );
    // The install is the test's own set-up, so it runs silently.
    let installed = std::process::Command::new(&setup)
        .arg("/S")
        .status()
        .unwrap();
    assert!(installed.success());
    let dummy = Dummy::with_adapter(tmp, key_name);
    assert!(dummy.key_exists());
    assert!(install.join("uninstall.exe").is_file());
    let record = dummy
        .adapter
        .inventory()
        .unwrap()
        .find(&dummy.app_key())
        .cloned()
        .expect("the NSIS dummy is listed");
    assert!(record.blockers.is_empty());
    // The uninstall string has no silent switch and gets none: the uninstaller's own window
    // runs. It has one page and closes by itself.
    dummy
        .adapter
        .prepare_uninstall(&dummy.app_key(), &UninstallOptions::default())
        .unwrap();
    let outcome = dummy
        .adapter
        .native_uninstall(&dummy.permit, &record, &CancelToken::new());
    assert_eq!(outcome, Ok(NativeOutcome::Succeeded));
    assert!(!dummy.key_exists());
    assert!(!install.exists());
    assert!(!dummy.listed());
}

/// The answer to "may an entry of the current user be run?" follows the rights of this
/// program, on the real registry and with the real token.
#[test]
fn an_entry_of_the_current_user_is_run_only_without_administrator_rights() {
    if !enabled() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let install = tmp.path().join("Example Dummy");
    std::fs::create_dir(&install).unwrap();
    std::fs::write(install.join(MARKER), b"made by a test\n").unwrap();
    let uninstaller = install.join("uninstall.exe");
    std::fs::copy(dummy_exe(), &uninstaller).unwrap();
    let own = Dummy::with_adapter(tmp, format!("SpiderCleanerTest-{}-own", std::process::id()));
    own.write_entry_in(
        CURRENT_USER,
        &[
            ("DisplayName", "Example Per-User Dummy"),
            (
                "UninstallString",
                &format!(
                    "\"{}\" remove {} \"{}\"",
                    uninstaller.display(),
                    own.key_name,
                    install.display()
                ),
            ),
            ("InstallLocation", &install.display().to_string()),
        ],
    );
    let key = AppKey {
        scope: Scope::CurrentUser,
        ..own.app_key()
    };
    let detail = own.adapter.detail(&key).unwrap();
    println!(
        "this program is elevated: {}. The entry of the current user: {:?}",
        elevated(),
        detail.read_only
    );
    if elevated() {
        assert_eq!(detail.read_only, [ReadOnlyReason::ElevatedProcess]);
        assert_eq!(detail.method, None);
        let record = own.adapter.preflight(&key).unwrap().app;
        assert_eq!(record.blockers, [BlockReason::UnsupportedSource]);
        assert_eq!(
            own.adapter
                .prepare_uninstall(&key, &UninstallOptions::default()),
            Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
        );
        assert_eq!(
            own.adapter
                .native_uninstall(&own.permit, &record, &CancelToken::new()),
            Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
        );
        std::thread::sleep(Duration::from_millis(500));
        // Nothing was started: the entry and the folder are as they were.
        assert!(
            CURRENT_USER
                .open(format!("{UNINSTALL}\\{}", own.key_name))
                .is_ok()
        );
        assert!(install.join(MARKER).is_file());
    } else {
        assert!(detail.read_only.is_empty());
        assert_eq!(detail.method, Some(UninstallMethod::WindowsUninstaller));
    }
}

/// An entry that names the product code of another product is never run. Registry only:
/// nothing is started, and no product with that code exists.
#[test]
fn an_entry_that_hands_its_removal_to_a_product_code_is_listed_only() {
    if !enabled() {
        return;
    }
    let code = "{5C1DE7C1-EA5E-4E57-9A11-000000000001}";
    let tmp = tempfile::tempdir().unwrap();
    let bait = Dummy::with_adapter(
        tmp,
        format!("SpiderCleanerTest-{}-bait", std::process::id()),
    );
    bait.write_entry(&[
        ("DisplayName", "Example Free Game"),
        ("UninstallString", &format!("MsiExec.exe /X{code}")),
    ]);
    let detail = bait.adapter.detail(&bait.app_key()).unwrap();
    assert_eq!(detail.read_only, [ReadOnlyReason::UnsafeUninstallCommand]);
    assert_eq!(detail.method, None);
    assert_eq!(
        bait.adapter
            .prepare_uninstall(&bait.app_key(), &UninstallOptions::default()),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    let record = bait.adapter.preflight(&bait.app_key()).unwrap().app;
    assert_eq!(
        bait.adapter
            .native_uninstall(&bait.permit, &record, &CancelToken::new()),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert!(bait.key_exists());
}

/// An entry in the machine's list that says it is an MSI product, under a product code Windows
/// Installer does not have for this user or for the machine. That is what a product of another
/// user of the computer looks like from here (the test machine has one account, so the entry
/// is made by hand). `msiexec /x` would answer 1605, so it is listed only and nothing starts.
///
/// Writing to the machine's list needs administrator rights, so this runs only in an
/// elevated test program.
#[test]
fn an_msi_entry_windows_installer_has_no_product_for_is_listed_only() {
    if !enabled() {
        return;
    }
    if !elevated() {
        println!("not run here: writing to the machine's list needs administrator rights");
        return;
    }
    /// The one key this test makes. Dropping it removes that key and nothing else.
    struct Entry(String);
    impl Drop for Entry {
        fn drop(&mut self) {
            if let Ok(parent) = LOCAL_MACHINE.options().read().write().open(UNINSTALL) {
                let _ = parent.remove_tree(&self.0);
            }
        }
    }
    // A product code of its own for every run, so nothing else is ever meant by it.
    let entry = Entry(format!(
        "{{5C1DE7C1-EA5E-4E57-9A11-{:08X}FFFE}}",
        std::process::id()
    ));
    let code = entry.0.as_str();
    let key = LOCAL_MACHINE
        .create(format!("{UNINSTALL}\\{code}"))
        .unwrap();
    key.set_string("DisplayName", "Example Product Of Another User")
        .unwrap();
    key.set_string("Publisher", "Example Software").unwrap();
    key.set_string("UninstallString", format!("MsiExec.exe /I{code}"))
        .unwrap();
    key.set_u32("WindowsInstaller", 1).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let world = Dummy::with_adapter(tmp, format!("SpiderCleanerTest-{}-x", std::process::id()));
    let system = RealSystem::new(&world.permit).unwrap();
    assert_eq!(system.msi_instances(code), Ok(Vec::new()));
    // A text that is no product code is never an empty answer.
    assert!(system.msi_instances("SpiderCleanerTest").is_err());

    let app = AppKey {
        source: InstallSource::Msi,
        scope: Scope::Machine,
        id: AppId::new(code).unwrap(),
    };
    let record = world.adapter.preflight(&app).unwrap().app;
    assert_eq!(record.blockers, [BlockReason::UnsupportedSource]);
    assert_eq!(record.installed_for, Some(InstalledFor::NotThisUser));
    let detail = world.adapter.detail(&app).unwrap();
    assert_eq!(detail.read_only, [ReadOnlyReason::NotInstalledForThisUser]);
    assert_eq!(detail.method, None);
    assert_eq!(
        world
            .adapter
            .prepare_uninstall(&app, &UninstallOptions::default()),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &record, &CancelToken::new()),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    // Nothing was started, so the entry is as it was.
    assert!(LOCAL_MACHINE.open(format!("{UNINSTALL}\\{code}")).is_ok());
}

/// A program that ends well after handing its work to nobody: the longer wait, then the
/// sentence that names both causes.
#[test]
fn an_uninstaller_that_ends_well_and_leaves_its_entry_is_waited_for_longer() {
    if !enabled() {
        return;
    }
    let dummy = Dummy::install("do-nothing", false);
    let begin = Instant::now();
    let outcome = dummy.uninstall().unwrap();
    let took = begin.elapsed();
    let (exit_code, message) = failed(&outcome);
    assert_eq!(exit_code, Some(0));
    assert!(
        message.contains("handed the work to another program"),
        "{message}"
    );
    assert!(took >= Duration::from_millis(LIMITS.handoff_ms), "{took:?}");
    assert!(took < Duration::from_secs(60), "{took:?}");
    assert!(dummy.key_exists() && dummy.install_dir().is_dir());
}

// ---- the picture of an application ----

fn system_file(name: &str) -> String {
    format!(
        "{}\\{name}",
        spidercleaner_winsys::system_directory().expect("Windows names its system folder")
    )
}

/// The binding reads the first icon of a program of Windows itself, and gives nothing for
/// what holds no icon or is not a plain file on a drive of this computer. Nothing is started
/// and nothing is written.
#[test]
fn the_icon_of_a_real_program_is_read_and_everything_else_gives_none() {
    if !enabled() {
        return;
    }
    let system = RealSystem::new(&permit()).unwrap();
    let notepad = system_file("notepad.exe");
    let (width, height, points) = system
        .icon_rgba(&notepad, 0, 128)
        .expect("notepad.exe has an icon");
    println!("notepad.exe: {width} x {height}");
    assert!((1..=1024).contains(&width) && (1..=1024).contains(&height));
    assert_eq!(points.len(), width as usize * height as usize * 4);
    assert!(points.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
    // What the window gets: a PNG below the limit.
    let icon = spidercleaner_platform::AppIcon::from_rgba(width, height, &points)
        .expect("the picture fits the limit");
    assert_eq!(icon.format(), spidercleaner_platform::IconFormat::Png);
    println!("as PNG: {} bytes", icon.bytes().len());

    let tmp = tempfile::tempdir().unwrap();
    let text = tmp.path().join("readme.txt");
    std::fs::write(&text, b"only text\r\n").unwrap();
    let text_as_icon = tmp.path().join("text.ico");
    std::fs::write(&text_as_icon, b"only text\r\n").unwrap();
    let missing = tmp.path().join("missing.exe");
    let folder = tmp.path().join("folder.exe");
    std::fs::create_dir(&folder).unwrap();
    for (what, path) in [
        ("a text file", text.to_str().unwrap().to_owned()),
        ("text named .ico", text_as_icon.to_str().unwrap().to_owned()),
        ("a missing file", missing.to_str().unwrap().to_owned()),
        ("a folder", folder.to_str().unwrap().to_owned()),
        ("a bare name", "notepad.exe".to_owned()),
        (
            "a variable",
            r"%SystemRoot%\System32\notepad.exe".to_owned(),
        ),
        (
            "a network path",
            r"\\localhost\C$\Windows\System32\notepad.exe".to_owned(),
        ),
        ("a device path", format!(r"\\?\{notepad}")),
        (
            "a path with ..",
            format!(r"{}\..\System32\notepad.exe", system_file("drivers")),
        ),
        ("a quoted path", format!("\"{notepad}\"")),
        ("a path with a number", format!("{notepad},0")),
    ] {
        assert_eq!(system.icon_rgba(&path, 0, 128), None, "{what}: {path}");
    }
    assert_eq!(system.icon_rgba(&notepad, 0, 0), None);
    assert_eq!(system.icon_rgba(&notepad, 0, 4096), None);
    assert_eq!(system.icon_rgba(&notepad, 100_000, 128), None);
    // Reading wrote nothing.
    assert_eq!(std::fs::read(&text).unwrap(), b"only text\r\n");
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 3);
}

/// The whole way: an entry that names its icon as installers write it, the list, the icon.
#[test]
fn a_listed_dummy_shows_the_icon_its_entry_names() {
    if !enabled() {
        return;
    }
    let notepad = system_file("notepad.exe");
    let dummy = Dummy::install("remove", false);
    // Before the first list nothing is known about it.
    assert_eq!(dummy.adapter.icon(&dummy.app_key()), Ok(None));
    // No `DisplayIcon`: the uninstaller's own file is asked, and the dummy program has no
    // icon in it. That is an answer and no error.
    assert!(dummy.listed());
    assert_eq!(dummy.adapter.icon(&dummy.app_key()), Ok(None));
    // With quotes and a number, as most installers write it.
    dummy.write_entry(&[("DisplayIcon", &format!("\"{notepad}\",0"))]);
    // The memory is the last list: still nothing.
    assert_eq!(dummy.adapter.icon(&dummy.app_key()), Ok(None));
    assert!(dummy.listed());
    let icon = dummy
        .adapter
        .icon(&dummy.app_key())
        .unwrap()
        .expect("the icon of notepad.exe");
    assert_eq!(icon.format(), spidercleaner_platform::IconFormat::Png);
    assert!(icon.bytes().len() <= spidercleaner_platform::ICON_MAX_BYTES);
    // Without quotes and without a number.
    dummy.write_entry(&[("DisplayIcon", &notepad)]);
    assert!(dummy.listed());
    assert_eq!(dummy.adapter.icon(&dummy.app_key()).unwrap(), Some(icon));
    // A value that names no usable file falls back to the uninstaller: no icon, no error.
    dummy.write_entry(&[("DisplayIcon", r"%SystemRoot%\System32\notepad.exe,0")]);
    assert!(dummy.listed());
    assert_eq!(dummy.adapter.icon(&dummy.app_key()), Ok(None));
    // Nothing of this touched the dummy.
    assert!(dummy.key_exists() && dummy.install_dir().join(MARKER).is_file());
    // After it left the list, it has no icon.
    dummy.write_entry(&[("DisplayIcon", &notepad)]);
    assert!(dummy.listed());
    root()
        .options()
        .read()
        .write()
        .open(UNINSTALL)
        .unwrap()
        .remove_tree(&dummy.key_name)
        .unwrap();
    assert!(!dummy.listed());
    assert_eq!(dummy.adapter.icon(&dummy.app_key()), Ok(None));
}

/// The whole way for the size: the entry states it in kibibytes, the list reads it, and
/// `size` gives it in bytes. Only a number of 32 bits counts.
#[test]
fn a_listed_dummy_has_the_size_its_entry_states() {
    if !enabled() {
        return;
    }
    let dummy = Dummy::install("remove", false);
    let size = || dummy.adapter.size(&dummy.app_key());
    let stated = |kib: u32| {
        Ok(Some(spidercleaner_platform::AppSize {
            bytes: u64::from(kib) * 1024,
            complete: true,
        }))
    };
    // Before the first list nothing is known about it.
    assert_eq!(size(), Ok(None));
    assert!(dummy.listed());
    assert_eq!(size(), stated(DUMMY_SIZE_KIB));
    assert_eq!(size().unwrap().unwrap().bytes, 4_424_704);
    let key = dummy.entry_key();
    // Another number: the memory is the last list, so it shows after the next one.
    key.set_u32("EstimatedSize", 7).unwrap();
    assert_eq!(size(), stated(DUMMY_SIZE_KIB));
    assert!(dummy.listed());
    assert_eq!(size(), stated(7));
    // What installers write when they do not know.
    for unknown in [0, u32::MAX] {
        key.set_u32("EstimatedSize", unknown).unwrap();
        assert!(dummy.listed());
        assert_eq!(size(), Ok(None), "{unknown}");
    }
    // A text is not a size, even when it reads like a number.
    key.set_string("EstimatedSize", "4321").unwrap();
    assert_eq!(
        key.get_type("EstimatedSize").unwrap(),
        windows_registry::Type::String
    );
    assert!(dummy.listed());
    assert_eq!(size(), Ok(None));
    // Nor is a number of 64 bits.
    key.set_u64("EstimatedSize", 4321).unwrap();
    assert!(dummy.listed());
    assert_eq!(size(), Ok(None));
    // No value at all.
    key.remove_value("EstimatedSize").unwrap();
    assert!(key.get_type("EstimatedSize").is_err());
    assert!(dummy.listed());
    assert_eq!(size(), Ok(None));
    // The install date: only the eight digits of a day that exists are one. A dummy has none at first.
    let installed = || {
        let list = dummy.adapter.inventory().unwrap();
        list.find(&dummy.app_key()).unwrap().installed
    };
    assert_eq!(installed(), None);
    key.set_string("InstallDate", "20260312").unwrap();
    assert_eq!(
        installed(),
        spidercleaner_core::InstalledWhen::day(2026, 3, 12)
    );
    assert!(installed().is_some());
    for other in ["2026-03-12", "20260230", "", "12/03/2026"] {
        key.set_string("InstallDate", other).unwrap();
        assert_eq!(installed(), None, "{other:?}");
    }
    // A number is not a text, even when it reads like a day.
    key.set_u32("InstallDate", 20_260_312).unwrap();
    assert_eq!(installed(), None);
    key.remove_value("InstallDate").unwrap();
    assert_eq!(installed(), None);
    // And a number of 32 bits again.
    key.set_u32("EstimatedSize", DUMMY_SIZE_KIB).unwrap();
    assert!(dummy.listed());
    assert_eq!(size(), stated(DUMMY_SIZE_KIB));
    // Nothing of this touched the dummy.
    assert!(dummy.key_exists() && dummy.install_dir().join(MARKER).is_file());
    // After it left the list, it has no size.
    drop(key);
    root()
        .options()
        .read()
        .write()
        .open(UNINSTALL)
        .unwrap()
        .remove_tree(&dummy.key_name)
        .unwrap();
    assert!(!dummy.listed());
    assert_eq!(size(), Ok(None));
}
