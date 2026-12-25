//! One real Windows Installer (MSI) product, on the Windows test machine only.
//!
//! This file is built only by `cargo test --release` on Windows. Every test returns at once,
//! with a note on its output, unless two variables are set:
//! `SPIDERCLEANER_REAL_TESTS=throwaway-machine` and `SPIDERCLEANER_REAL_DESKTOP=signed-in`.
//! Never set them on a computer somebody works on.
//!
//! **Why the second variable:** SpiderCleaner starts `msiexec.exe /x {product code}` with no
//! quiet switch, so Windows Installer asks its own question, "Are you sure you want to
//! uninstall this product?", in a window. In a session without a desktop (SSH, a service)
//! nobody can answer it and the uninstall waits for ever. The tests therefore need a signed-in
//! desktop, and they play the person themselves: `tests/real/press-msi-button.ps1` presses
//! Yes or No in that one window. The app's rule "never the quiet uninstall" is not touched.
//!
//! What the tests touch: a product they build themselves with `tests/real/dummy-msi.ps1`
//! (name "Example MSI Dummy ...", publisher "Example Software", one text file), installed into
//! a temporary folder: for the machine when the test program has administrator rights, for the
//! current user otherwise. The install and the clean-up are the test's own and run quietly.
//! Only the uninstall under test goes through the adapter.
//!
//! **For whom the product is installed** is asserted too. Windows Installer writes the entry
//! of a product for one user into the machine's list, so the key of the application says
//! `Scope::Machine` in both cases. The adapter asks Windows Installer itself
//! (`WinSystem::msi_instances`) and tells the window "this user" for the product of the
//! current user, with no hint about administrator rights.
//!
//! Not covered: a product of another user of the computer (the test machine has one account;
//! `tests/real_windows.rs` has an entry that Windows Installer does not know instead), the
//! prompt for administrator rights (UAC) that Windows Installer shows when a
//! product for all users is removed by a program without those rights, and a vendor's real
//! product with its own dialogs and actions.

#![cfg(all(not(debug_assertions), target_os = "windows"))]

use spidercleaner_adapter_windows::real::RealSystem;
use spidercleaner_adapter_windows::{MsiInstance, WaitLimits, WinSystem, WindowsAdapter};
use spidercleaner_core::{
    AppId, AppKey, BuildSafety, CancelToken, InstallSource, InstalledFor, MutationPermit,
    NativeOutcome, RELEASE_IDENTIFIER, RelPath, Scope,
};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::system::SystemClock;
use spidercleaner_platform::{
    Elevation, PlatformAdapter, PlatformError, UninstallMethod, UninstallOptions,
};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const MARKER: &str = "spidercleaner-test-dummy.txt";
/// What Windows Installer answers for a product code it does not know.
const UNKNOWN_PRODUCT: i32 = 1605;

/// Shorter waits than the app's, so a failing case does not take half an hour.
const LIMITS: WaitLimits = WaitLimits {
    poll_ms: 200,
    limit_ms: 120_000,
    settle_ms: 4_000,
    handoff_ms: 8_000,
};

fn enabled() -> bool {
    if std::env::var("SPIDERCLEANER_REAL_TESTS").as_deref() != Ok("throwaway-machine") {
        println!("not run: set SPIDERCLEANER_REAL_TESTS=throwaway-machine on a test machine");
        return false;
    }
    if std::env::var("SPIDERCLEANER_REAL_DESKTOP").as_deref() != Ok("signed-in") {
        println!(
            "not run: Windows Installer asks its question in a window. Start this test in a \
             signed-in desktop session and set SPIDERCLEANER_REAL_DESKTOP=signed-in"
        );
        return false;
    }
    true
}

fn elevated() -> bool {
    spidercleaner_winsys::is_elevated().expect("Windows says whether this program is elevated")
}

fn permit() -> MutationPermit {
    BuildSafety::current(RELEASE_IDENTIFIER)
        .real_roots_permit()
        .expect("a release build with the released identifier")
}

fn msiexec() -> PathBuf {
    let system = spidercleaner_winsys::system_directory().expect("Windows names its folder");
    PathBuf::from(system).join("msiexec.exe")
}

fn script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("real")
        .join(name)
}

fn powershell(script_name: &str) -> Command {
    let mut command = Command::new("pwsh");
    command
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(script(script_name));
    command
}

static NEXT: AtomicU32 = AtomicU32::new(0);

/// One installed dummy product. Dropping it removes whatever is left of it, quietly.
struct Product {
    code: String,
    name: String,
    adapter: WindowsAdapter,
    permit: MutationPermit,
    /// Last, so that it is dropped last: Windows cannot remove a folder while a handle
    /// into it is open.
    tmp: tempfile::TempDir,
}

impl Product {
    fn install() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        // A product code of its own for every run, so nothing else is ever meant by it.
        let code = format!(
            "{{5C1DE7C1-EA5E-4E57-9A11-{:08X}{:04X}}}",
            std::process::id(),
            n & 0xFFFF
        );
        let name = format!("Example MSI Dummy {}-{n}", std::process::id());
        let package = tmp.path().join("package");
        let built = powershell("dummy-msi.ps1")
            .arg("-Out")
            .arg(&package)
            .args(["-ProductCode", &code, "-Name", &name])
            .output()
            .expect("pwsh is installed");
        assert!(
            built.status.success(),
            "dummy-msi.ps1: {} {}",
            String::from_utf8_lossy(&built.stdout),
            String::from_utf8_lossy(&built.stderr)
        );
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
        let product = Self {
            tmp,
            code,
            name,
            adapter,
            permit,
        };
        // The install is the test's own set-up, so it runs quietly. For the machine when this
        // program may do that, for the current user otherwise.
        let mut install = Command::new(msiexec());
        install
            .arg("/i")
            .arg(package.join("dummy.msi"))
            .arg("/qn")
            // Windows Installer reads `NAME="value"`. The standard quoting would put the
            // quotes around the whole argument, which it does not understand.
            .raw_arg(format!(
                "INSTALLDIR=\"{}\"",
                product.install_dir().display()
            ));
        if elevated() {
            install.arg("ALLUSERS=1");
        } else {
            install.args(["ALLUSERS=2", "MSIINSTALLPERUSER=1"]);
        }
        let status = install.status().unwrap();
        assert!(status.success(), "msiexec /i ended with {status}");
        assert!(product.install_dir().join(MARKER).is_file());
        product
    }

    fn install_dir(&self) -> PathBuf {
        self.tmp.path().join("Example MSI Dummy")
    }

    /// Windows Installer writes the entry of a product below the machine's list, also for a
    /// product of one user. So the key says "machine" for both: it is the place of the entry.
    /// For whom the product is installed is `AppRecord::installed_for`.
    fn app_key(&self) -> AppKey {
        AppKey {
            source: InstallSource::Msi,
            scope: Scope::Machine,
            id: AppId::new(self.code.clone()).unwrap(),
        }
    }

    /// What Windows Installer itself says about the product, asked the way the adapter asks.
    fn instances(&self) -> Vec<MsiInstance> {
        RealSystem::new(&self.permit)
            .unwrap()
            .msi_instances(&self.code)
            .expect("Windows Installer answers")
    }

    fn key_exists(&self) -> bool {
        LOCAL_MACHINE
            .open(format!("{UNINSTALL}\\{}", self.code))
            .is_ok()
    }

    fn listed(&self) -> bool {
        self.adapter
            .inventory()
            .unwrap()
            .find(&self.app_key())
            .is_some()
    }

    /// Starts the stand-in for the person, who answers the question of Windows Installer.
    fn person(&self, button: &str) -> Child {
        powershell("press-msi-button.ps1")
            .args(["-ProductCode", &self.code, "-Button", button])
            .args(["-TimeoutSeconds", "90"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("pwsh is installed")
    }

    /// The way the app does it: the preview, then the run. Meanwhile the person answers.
    fn uninstall(&self, button: &str) -> Result<NativeOutcome, PlatformError> {
        let preflight = self.adapter.preflight(&self.app_key())?;
        self.adapter
            .prepare_uninstall(&self.app_key(), &UninstallOptions::default())?;
        let person = self.person(button);
        let outcome =
            self.adapter
                .native_uninstall(&self.permit, &preflight.app, &CancelToken::new());
        let said = person.wait_with_output().unwrap();
        let text = String::from_utf8_lossy(&said.stdout);
        println!("the person: {}", text.trim());
        assert!(
            said.status.success(),
            "the question was not answered: {text} {}",
            String::from_utf8_lossy(&said.stderr)
        );
        outcome
    }

    /// Asks Windows Installer itself, quietly, to remove the product. The exit code says
    /// whether it knew the product.
    fn quiet_removal(&self) -> Option<i32> {
        Command::new(msiexec())
            .args(["/x", &self.code, "/qn"])
            // It writes its sentence for an unknown product to the output. The code is enough.
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .code()
    }
}

impl Drop for Product {
    fn drop(&mut self) {
        // Only ever the product this test built: its code is made from this program's number.
        let _ = self.quiet_removal();
    }
}

#[test]
fn a_real_msi_product_is_listed_removed_by_its_product_code_and_verified_gone() {
    if !enabled() {
        return;
    }
    let product = Product::install();
    println!(
        "this program is elevated: {}. Product {} installed {}",
        elevated(),
        product.code,
        if elevated() {
            "for the machine"
        } else {
            "for the current user"
        }
    );
    // Where Windows Installer wrote the entry.
    assert!(product.key_exists());
    assert!(
        CURRENT_USER
            .open(format!("{UNINSTALL}\\{}", product.code))
            .is_err()
    );

    let inventory = product.adapter.inventory().unwrap();
    assert!(inventory.complete);
    let record = inventory
        .find(&product.app_key())
        .expect("the product is listed as an MSI product");
    assert_eq!(record.name, product.name);
    assert_eq!(record.version.as_deref(), Some("1.0.0"));
    assert_eq!(record.publisher.as_deref(), Some("Example Software"));
    assert!(record.blockers.is_empty(), "{record:?}");
    // For whom it is installed, from Windows Installer's own records. The test installed it
    // for the machine when it had the rights, and for the current user otherwise.
    let (instances, installed_for, elevation) = if elevated() {
        (
            vec![MsiInstance::Machine],
            None,
            Elevation::UninstallerMayAsk,
        )
    } else {
        (
            vec![MsiInstance::UserUnmanaged],
            Some(InstalledFor::ThisUser),
            Elevation::None,
        )
    };
    println!("Windows Installer has it as {:?}", product.instances());
    assert_eq!(product.instances(), instances);
    assert_eq!(record.installed_for, installed_for);
    let detail = product.adapter.detail(&product.app_key()).unwrap();
    assert_eq!(detail.method, Some(UninstallMethod::WindowsMsi));
    assert!(detail.read_only.is_empty());
    assert_eq!(
        detail.location.as_deref().map(|l| l.trim_end_matches('\\')),
        Some(product.install_dir().to_str().unwrap())
    );

    let preview = product
        .adapter
        .prepare_uninstall(&product.app_key(), &UninstallOptions::default())
        .unwrap();
    assert_eq!(preview.method, UninstallMethod::WindowsMsi);
    assert_eq!(preview.elevation, elevation);
    assert_eq!(preview.installed_for, installed_for);
    assert_eq!(preview.removes, std::slice::from_ref(&product.name));
    // The confirmation shows the fixed command with the product code of the entry's own key,
    // whatever the entry's string says (Windows Installer writes `MsiExec.exe /I{code}`).
    assert_eq!(
        preview.command.as_deref(),
        Some(format!("msiexec.exe /x {}", product.code).as_str())
    );
    // The preview started nothing.
    assert!(product.key_exists() && product.install_dir().join(MARKER).is_file());

    assert_eq!(product.uninstall("Yes"), Ok(NativeOutcome::Succeeded));
    assert!(!product.key_exists());
    assert!(!product.install_dir().exists());
    assert!(!product.listed());
    // A second try finds nothing to uninstall, and starts nothing.
    assert_eq!(
        product
            .adapter
            .preflight(&product.app_key())
            .map(|p| p.app.name),
        Err(PlatformError::NotFound)
    );
    // Windows Installer itself does not know the product any more.
    assert_eq!(product.instances(), []);
    assert_eq!(product.quiet_removal(), Some(UNKNOWN_PRODUCT));
}

#[test]
fn a_no_to_windows_installer_is_a_cancel_and_the_product_stays() {
    if !enabled() {
        return;
    }
    let product = Product::install();
    // Windows Installer ends with 1602 when the person says no.
    assert_eq!(product.uninstall("No"), Ok(NativeOutcome::Cancelled));
    assert!(product.key_exists());
    assert!(product.install_dir().join(MARKER).is_file());
    assert!(product.listed());
    // The product is whole: Windows Installer still knows it and removes it (the clean-up).
    assert_eq!(product.quiet_removal(), Some(0));
    assert!(!product.key_exists());
    assert!(!product.install_dir().exists());
}
