//! Starting the installed version after an update, on macOS.
//!
//! Tauri's own restart opens the new copy while the old one still runs. The Dock then gives
//! the new copy an icon of its own beside the one the person keeps in the Dock, and it stays
//! until the app is closed and opened again. So on a Mac the app does it in two steps: a small
//! shell of its own waits until this process has ended, then opens the bundle. The app itself
//! only exits.
//!
//! Nothing here is asked in a build whose gate says no: the only caller is the updater's
//! backend, after a good install.

use std::path::Path;
use std::process::Command;

/// The `.app` folder a Mac program runs from, or nothing when it does not run from one (a
/// development build).
pub fn bundle_of(program: &Path) -> Option<&Path> {
    let macos = program.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    (macos.ends_with("Contents/MacOS") && bundle.extension().is_some_and(|e| e == "app"))
        .then_some(bundle)
}

/// How the installed version is opened: the system's `open` with the bundle, nothing else.
pub fn open_command(bundle: &Path) -> Command {
    let mut open = Command::new("/usr/bin/open");
    open.arg(bundle);
    open
}

/// The waiting shell. It gets the process number, then the program and its arguments, as
/// arguments: nothing is ever put into the script's text. It waits at most 30 seconds for the
/// process to end. The command is tried up to ten times: the system may need a moment to
/// notice that the old copy is gone, and without a new try the app would stay closed.
#[cfg(unix)]
const WAIT_THEN_RUN: &str = r#"id=$1; shift; n=0; while kill -0 "$id" 2>/dev/null && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done; n=0; until "$@"; do n=$((n+1)); [ $n -ge 10 ] && exit 1; sleep 0.5; done"#;

/// Runs `command` once the process `id` has ended. Returns at once: the shell that waits is in
/// a process group of its own and outlives this process.
#[cfg(unix)]
pub fn start_after(id: u32, command: &Command) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    Command::new("/bin/sh")
        .args(["-c", WAIT_THEN_RUN, "sh", &id.to_string()])
        .arg(command.get_program())
        .args(command.get_args())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| ())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_for(what: impl Fn() -> bool, at_most: Duration) -> bool {
        let end = Instant::now() + at_most;
        while !what() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        what()
    }

    #[test]
    fn the_new_version_starts_only_when_the_old_one_has_ended() {
        // The Dock gives a second copy an icon of its own beside the one kept in the Dock.
        let folder = tempfile::tempdir().unwrap();
        // A name with a space and quotes: it is an argument, never a part of the script.
        let started = folder.path().join("started 'here' \"now\"");
        let mut old = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let mut new = Command::new("/usr/bin/touch");
        new.arg(&started);
        start_after(old.id(), &new).unwrap();
        std::thread::sleep(Duration::from_millis(800));
        assert!(!started.exists(), "the old one still runs");
        old.kill().unwrap();
        old.wait().unwrap();
        assert!(
            wait_for(|| started.exists(), Duration::from_secs(10)),
            "started once it had ended"
        );
    }

    #[test]
    fn a_start_that_fails_is_tried_again() {
        let folder = tempfile::tempdir().unwrap();
        let tried = folder.path().join("tried");
        let mut old = Command::new("/usr/bin/true").spawn().unwrap();
        let id = old.id();
        old.wait().unwrap();
        // Fails the first time and works the second.
        let mut new = Command::new("/bin/sh");
        new.args(["-c", r#"echo x >> "$0"; [ $(wc -l < "$0") -ge 2 ]"#])
            .arg(&tried);
        start_after(id, &new).unwrap();
        let twice = || std::fs::read_to_string(&tried).is_ok_and(|text| text == "x\nx\n");
        assert!(wait_for(twice, Duration::from_secs(10)));
        // And not a third time.
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(std::fs::read_to_string(&tried).unwrap(), "x\nx\n");
    }

    #[test]
    fn only_a_program_in_an_app_is_opened_as_one() {
        let bundle =
            |path: &str| bundle_of(Path::new(path)).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(
            bundle("/Applications/SpiderCleaner.app/Contents/MacOS/spidercleaner").as_deref(),
            Some("/Applications/SpiderCleaner.app")
        );
        assert_eq!(
            bundle(
                "/Users/someone/Applications/Tools/SpiderCleaner.app/Contents/MacOS/spidercleaner"
            )
            .as_deref(),
            Some("/Users/someone/Applications/Tools/SpiderCleaner.app")
        );
        assert_eq!(bundle("/work/target/debug/spidercleaner"), None);
        assert_eq!(bundle("/work/Contents/MacOS/spidercleaner"), None);
        assert_eq!(bundle("/work/SpiderCleaner.app/spidercleaner"), None);
        assert_eq!(bundle(""), None);
    }

    #[test]
    fn the_installed_version_is_opened_by_the_system_and_by_its_folder_only() {
        let open = open_command(Path::new("/Applications/SpiderCleaner.app"));
        assert_eq!(open.get_program(), "/usr/bin/open");
        let arguments: Vec<_> = open.get_args().collect();
        assert_eq!(arguments, ["/Applications/SpiderCleaner.app"]);
    }
}
