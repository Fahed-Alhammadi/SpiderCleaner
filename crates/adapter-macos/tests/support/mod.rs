//! What the real tests of this crate share: the guard, the permit, the adapter and the dummies.
//! Each test file is its own program. `real_macos_running.rs` must be one of its own, because
//! the system's list of running applications is read once per program without a run loop.

#![allow(dead_code)]

use spidercleaner_adapter_macos::real;
use spidercleaner_core::{
    AppId, AppKey, BuildSafety, CancelToken, InstallSource, MutationPermit, NativeOutcome,
    RELEASE_IDENTIFIER, Scope,
};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::system::SystemClock;
use spidercleaner_platform::{PlatformAdapter, PlatformError};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const ID_PREFIX: &str = "com.example.spidercleaner-real-test.";

/// True only on a throwaway machine. Says why not otherwise.
pub fn allowed(test: &str) -> bool {
    let asked = std::env::var("SPIDERCLEANER_REAL_TESTS").is_ok_and(|v| v == "throwaway-machine");
    let hosted = std::env::var("GITHUB_ACTIONS").is_ok_and(|v| v == "true");
    if asked && hosted {
        return true;
    }
    println!(
        "NOT RUN: {test}. Real tests run only on a GitHub-hosted runner with \
         SPIDERCLEANER_REAL_TESTS=throwaway-machine."
    );
    false
}

pub fn home_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("HOME is set"))
}

pub fn permit() -> MutationPermit {
    BuildSafety::current(RELEASE_IDENTIFIER)
        .real_roots_permit()
        .expect("a release build with the released identifier")
}

/// The adapter as the app would open it. Opened after the dummies are made, so that a new
/// `~/Applications` is seen.
pub fn adapter(permit: &MutationPermit) -> Arc<dyn PlatformAdapter> {
    let home = Arc::new(FsRoot::open_real(&home_dir(), permit).expect("the home folder opens"));
    real::open(home, permit, Arc::new(SystemClock)).expect("the adapter opens")
}

pub fn info_plist(id: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \t<key>CFBundleIdentifier</key>\n\t<string>{id}</string>\n\
         \t<key>CFBundleName</key>\n\t<string>Example</string>\n\
         \t<key>CFBundleShortVersionString</key>\n\t<string>1.0</string>\n\
         \t<key>CFBundlePackageType</key>\n\t<string>APPL</string>\n\
         </dict>\n</plist>\n"
    )
}

/// Makes a dummy bundle. Refuses to touch anything that is already there.
pub fn make_bundle(folder: &Path, name: &str, id: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let bundle = folder.join(name);
    assert!(
        std::fs::symlink_metadata(&bundle).is_err(),
        "{} is already there. The test makes its own dummy and touches nothing else.",
        bundle.display()
    );
    std::fs::create_dir(&bundle)?;
    std::fs::create_dir(bundle.join("Contents"))?;
    std::fs::write(bundle.join("Contents/Info.plist"), info_plist(id))?;
    std::fs::write(bundle.join("Contents/data.txt"), b"dummy content\n")?;
    Ok(bundle)
}

/// The name of the icon file a dummy with an icon of its own carries, without its ending.
pub const DUMMY_ICON: &str = "Example";

/// Gives a dummy an icon of its own: one plain colour, 128 pixels, as an `.icns` file with the
/// one entry `ic07` (a PNG), and the line in `Info.plist` that names it. The system then
/// hands the icon out as it does for a real application: with floats of 16 bits (macOS 27).
pub fn give_icon(bundle: &Path, id: &str) -> std::io::Result<()> {
    let side = 128_u32;
    let rgba = [30_u8, 120, 200, 255].repeat(usize::try_from(side * side).expect("fits"));
    let png = spidercleaner_platform::AppIcon::from_rgba(side, side, &rgba).expect("a PNG");
    let png = png.bytes();
    let entry_len = u32::try_from(8 + png.len()).expect("fits");
    let mut icns = Vec::new();
    icns.extend_from_slice(b"icns");
    icns.extend_from_slice(&(8 + entry_len).to_be_bytes());
    icns.extend_from_slice(b"ic07");
    icns.extend_from_slice(&entry_len.to_be_bytes());
    icns.extend_from_slice(png);
    std::fs::create_dir(bundle.join("Contents/Resources"))?;
    std::fs::write(
        bundle.join(format!("Contents/Resources/{DUMMY_ICON}.icns")),
        icns,
    )?;
    let plist = info_plist(id).replace(
        "\t<key>CFBundleName</key>",
        &format!("\t<key>CFBundleIconFile</key>\n\t<string>{DUMMY_ICON}</string>\n\t<key>CFBundleName</key>"),
    );
    assert!(plist.contains("CFBundleIconFile"));
    std::fs::write(bundle.join("Contents/Info.plist"), plist)
}

/// The name of the program inside a dummy that can be started.
pub const DUMMY_PROGRAM: &str = "example-runner";

/// A real application without a window and without a Dock icon. It writes its process number
/// into the file named by its first argument and ends by itself after five minutes.
const DUMMY_SOURCE: &str = r#"
#import <Cocoa/Cocoa.h>
int main(int argc, char **argv) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        if (argc > 1) {
            FILE *file = fopen(argv[1], "w");
            if (file) { fprintf(file, "%d\n", (int)getpid()); fclose(file); }
        }
        [NSTimer scheduledTimerWithTimeInterval:300 repeats:NO block:^(NSTimer *t) { exit(0); }];
        [NSApp run];
    }
    return 0;
}
"#;

/// The `Info.plist` of a dummy that the system takes for a whole application: it names its
/// program (`CFBundleExecutable`), and the program is there.
pub fn runnable_info_plist(id: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \t<key>CFBundleIdentifier</key>\n\t<string>{id}</string>\n\
         \t<key>CFBundleName</key>\n\t<string>Example</string>\n\
         \t<key>CFBundleExecutable</key>\n\t<string>{DUMMY_PROGRAM}</string>\n\
         \t<key>CFBundleShortVersionString</key>\n\t<string>1.0</string>\n\
         \t<key>CFBundlePackageType</key>\n\t<string>APPL</string>\n\
         \t<key>LSUIElement</key>\n\t<true/>\n\
         </dict>\n</plist>\n"
    )
}

/// Builds the program of the dummies in `scratch`, a folder the test made for itself, with the
/// system's own compiler. `None` when the machine has no compiler: the test then says "NOT
/// CHECKED" and proves nothing. A compiler that is there and fails is a failure.
pub fn build_dummy_program(scratch: &Path) -> Option<PathBuf> {
    let cc = Path::new("/usr/bin/cc");
    if !cc.is_file() {
        return None;
    }
    let source = scratch.join("runner.m");
    let program = scratch.join(DUMMY_PROGRAM);
    std::fs::write(&source, DUMMY_SOURCE).expect("the source of the dummy is written");
    let built = std::process::Command::new(cc)
        .args(["-fobjc-arc", "-framework", "Cocoa", "-o"])
        .arg(&program)
        .arg(&source)
        .status()
        .expect("the compiler starts");
    assert!(built.success(), "the dummy application was not built");
    Some(program)
}

/// Makes a dummy bundle that is a whole application: `make_bundle`, and in it an `Info.plist`
/// that names a program and a copy of `program` (from `build_dummy_program`) at
/// `Contents/MacOS`. Launch Services registers such a bundle as an application, and `open`
/// can start it.
pub fn make_runnable_bundle(
    folder: &Path,
    name: &str,
    id: &str,
    program: &Path,
) -> std::io::Result<PathBuf> {
    let bundle = make_bundle(folder, name, id)?;
    std::fs::write(bundle.join("Contents/Info.plist"), runnable_info_plist(id))?;
    std::fs::create_dir(bundle.join("Contents/MacOS"))?;
    // A copy keeps the permission to execute and the signature the linker gave the program.
    std::fs::copy(program, bundle.join("Contents/MacOS").join(DUMMY_PROGRAM))?;
    Ok(bundle)
}

pub fn key(scope: Scope, id: &str) -> AppKey {
    AppKey {
        source: InstallSource::AppBundle,
        scope,
        id: AppId::new(id).unwrap(),
    }
}

pub fn uninstall(
    adapter: &dyn PlatformAdapter,
    permit: &MutationPermit,
    key: &AppKey,
) -> Result<NativeOutcome, PlatformError> {
    let preflight = adapter.preflight(key)?;
    assert!(preflight.blockers.is_empty(), "{:?}", preflight.blockers);
    adapter.native_uninstall(permit, &preflight.app, &CancelToken::new())
}

/// Looks for the dummy in the user's Trash and removes it there. The Trash is a protected
/// folder: when the system does not let the test look, that is printed and is no failure.
pub fn find_in_trash_and_remove(name: &str) {
    let trashed = home_dir().join(".Trash").join(name);
    match std::fs::symlink_metadata(&trashed) {
        Ok(meta) => {
            assert!(meta.is_dir());
            assert!(trashed.join("Contents/data.txt").is_file());
            println!("in the Trash, with its content: {}", trashed.display());
            std::fs::remove_dir_all(&trashed).expect("the test removes its own dummy");
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            println!("NOT CHECKED: the system does not let this program look into the Trash ({e})");
        }
        Err(e) => panic!("{} is not in the Trash: {e}", trashed.display()),
    }
}
