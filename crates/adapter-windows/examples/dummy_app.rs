//! A made-up application's uninstaller, for the real tests on the Windows test machine
//! (`tests/real_windows.rs`). It shows no window and plays one of several endings.
//!
//! `dummy_app <mode> <key name> <install folder>`
//!
//! It removes only what a test made: a key below the uninstall list of the current user or of
//! the machine (64-bit view) whose name starts with `SpiderCleanerTest-`, and a folder that holds the file
//! `spidercleaner-test-dummy.txt`. Anything else is refused with exit code 90.
//!
//! On other systems it does nothing.

#[cfg(not(windows))]
fn main() {
    eprintln!("dummy_app does something on Windows only");
}

#[cfg(windows)]
fn main() {
    std::process::exit(windows_only::run());
}

#[cfg(windows)]
mod windows_only {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    const KEY_PREFIX: &str = "SpiderCleanerTest-";
    const MARKER: &str = "spidercleaner-test-dummy.txt";

    fn ours(key: &str, dir: &Path) -> bool {
        key.starts_with(KEY_PREFIX) && !key.contains('\\') && dir.join(MARKER).is_file()
    }

    /// Removes the key wherever the test made it. The list of the machine can be changed only
    /// when this program runs with administrator rights, as the test that made the key did.
    fn remove_key(key: &str) {
        for root in [
            windows_registry::CURRENT_USER,
            windows_registry::LOCAL_MACHINE,
        ] {
            if let Ok(parent) = root.options().read().write().open(UNINSTALL) {
                let _ = parent.remove_tree(key);
            }
        }
    }

    fn remove_folder(dir: &Path) {
        // The first program may need a moment to end before its own file can go.
        for _ in 0..50 {
            if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn run() -> i32 {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let [mode, key, dir] = args.as_slice() else {
            return 91;
        };
        let dir = PathBuf::from(dir);
        if !ours(key, &dir) {
            return 90;
        }
        match mode.as_str() {
            // Removes everything and ends.
            "remove" => {
                remove_folder(&dir);
                remove_key(key);
                0
            }
            // What many real uninstallers do: copy themselves to the temp folder, start the
            // copy and end at once. The copy does the work a few seconds later.
            "self-copy" => {
                let Ok(me) = std::env::current_exe() else {
                    return 92;
                };
                let temp = std::env::temp_dir().join(format!("{key}-copy"));
                if std::fs::create_dir_all(&temp).is_err() {
                    return 93;
                }
                let copy = temp.join("Un_A.exe");
                if std::fs::copy(&me, &copy).is_err() {
                    return 94;
                }
                match std::process::Command::new(&copy)
                    .arg("remove-late")
                    .arg(key)
                    .arg(&dir)
                    .current_dir(&temp)
                    .spawn()
                {
                    Ok(_) => 0,
                    Err(_) => 95,
                }
            }
            "remove-late" => {
                std::thread::sleep(Duration::from_secs(3));
                remove_folder(&dir);
                remove_key(key);
                0
            }
            // The person pressed Cancel in the uninstaller.
            "cancel" => 1,
            // Ends well and changes nothing, like a launcher that only passed the request on.
            "do-nothing" => 0,
            // Removes its entry and leaves its files.
            "keep-files" => {
                remove_key(key);
                0
            }
            // Removes everything and says that Windows must restart.
            "restart" => {
                remove_folder(&dir);
                remove_key(key);
                3010
            }
            _ => 91,
        }
    }
}
