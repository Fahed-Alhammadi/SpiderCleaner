//! The test folder of a development run: where it is, building it, opening it, setting it aside.
//!
//! This is the only code in the app that deletes by path. It deletes one kind of folder only:
//! a test folder that an earlier reset set aside. Every check is in [`may_remove`].
//!
//! ```text
//! <app data folder>/            ends in io.spidercleaner.desktop.dev
//!   sandbox/                    the root of the made-up system
//!     .spidercleaner-sandbox    the marker
//!     fixture/  home/  data/
//!   sandbox.old-<unix ms>/      set aside by a reset, removed afterwards or at the next start
//!   sandbox.unknown-<unix ms>/  a "sandbox" without the marker. Never deleted.
//! ```

use crate::dto::UnavailableReason;
use spidercleaner_core::{BuildSafety, Platform};
use spidercleaner_engine::{Engine, EngineConfig, EngineError, EnginePorts};
use spidercleaner_fsops::FsError;
use spidercleaner_platform::{FixtureAdapter, FixtureBuilder, PlatformAdapter, PlatformError};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const SANDBOX_DIR: &str = "sandbox";
const OLD_PREFIX: &str = "sandbox.old-";
const UNKNOWN_PREFIX: &str = "sandbox.unknown-";
/// The marker of a test sandbox and its first line, as `spidercleaner-fsops` writes them. A
/// test builds a sandbox and checks that these are the ones.
const MARKER: &str = ".spidercleaner-sandbox";
const MARKER_LINE: &str = "spidercleaner-sandbox v1";

/// A system the engine is open on: the made-up one of a development run, or, in a released
/// build, the real one of this computer (`system_mode.rs`, release builds only).
pub struct Opened {
    /// The folder the root was opened on: the test folder, or the user's home folder.
    pub dir: PathBuf,
    pub platform: Platform,
    pub adapter: Arc<dyn PlatformAdapter>,
    /// The fixture adapter itself, in sample mode. `None` on a real system.
    pub fixture: Option<Arc<FixtureAdapter>>,
    pub engine: Engine,
}

impl Opened {
    /// True when the applications are made up.
    pub fn sample(&self) -> bool {
        self.fixture.is_some()
    }
}

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opened")
            .field("dir", &self.dir)
            .field("sample", &self.sample())
            .finish_non_exhaustive()
    }
}

/// True only for the data folder of a development identifier: the gate says it is one, and the
/// folder is named after it. Nothing is created, opened or removed anywhere else.
pub fn is_dev_data_dir(safety: &BuildSafety, app_data_dir: &Path) -> bool {
    safety.dev_identifier()
        && app_data_dir.is_absolute()
        && app_data_dir.file_name().and_then(|name| name.to_str()) == Some(safety.identifier())
}

fn has_marker(dir: &Path) -> bool {
    let marker = dir.join(MARKER);
    let regular_file = std::fs::symlink_metadata(&marker).is_ok_and(|meta| meta.is_file());
    regular_file
        && std::fs::read_to_string(&marker)
            .is_ok_and(|text| text.lines().next() == Some(MARKER_LINE))
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !meta.is_symlink())
}

fn digits_after<'a>(name: &'a str, prefix: &str) -> Option<&'a str> {
    let digits = name.strip_prefix(prefix)?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some(digits)
}

/// Whether `path` is a test folder that a reset set aside and that may be deleted. All of this
/// must hold: a development data folder; `path` lies directly in it; its name is `sandbox.old-`
/// and digits; it is a real folder, not a link; it holds the marker file with the right first
/// line.
pub fn may_remove(safety: &BuildSafety, app_data_dir: &Path, path: &Path) -> bool {
    is_dev_data_dir(safety, app_data_dir)
        && path.parent() == Some(app_data_dir)
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| digits_after(name, OLD_PREFIX).is_some())
        && is_real_dir(path)
        && has_marker(path)
}

/// Removes what earlier resets set aside. Returns what was removed. A folder that fails a check
/// or cannot be removed stays and is tried again at the next start.
pub fn remove_old(safety: &BuildSafety, app_data_dir: &Path) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    let Ok(entries) = std::fs::read_dir(app_data_dir) else {
        return removed;
    };
    for entry in entries.flatten() {
        let path = app_data_dir.join(entry.file_name());
        if may_remove(safety, app_data_dir, &path) && std::fs::remove_dir_all(&path).is_ok() {
            removed.push(path);
        }
    }
    removed
}

/// Renames `sandbox` out of the way: to `sandbox.old-<ms>` when it is a test sandbox, to
/// `sandbox.unknown-<ms>` when it is anything else (that one is never deleted). `Ok(None)` when
/// there is no `sandbox`.
pub fn set_aside(
    safety: &BuildSafety,
    app_data_dir: &Path,
    now_ms: u64,
) -> std::io::Result<Option<PathBuf>> {
    if !is_dev_data_dir(safety, app_data_dir) {
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    }
    let sandbox = app_data_dir.join(SANDBOX_DIR);
    if std::fs::symlink_metadata(&sandbox).is_err() {
        return Ok(None);
    }
    let prefix = if is_real_dir(&sandbox) && has_marker(&sandbox) {
        OLD_PREFIX
    } else {
        UNKNOWN_PREFIX
    };
    // A name that is free: two resets within one millisecond must not meet.
    let mut stamp = now_ms;
    let target = loop {
        let candidate = app_data_dir.join(format!("{prefix}{stamp}"));
        if std::fs::symlink_metadata(&candidate).is_err() {
            break candidate;
        }
        stamp = stamp.saturating_add(1);
    };
    std::fs::rename(&sandbox, &target)?;
    Ok(Some(target))
}

/// Why the window has no engine after the engine refused to open. A full disk, or a full
/// quota, is named as that: the cure is to free space, not to look for damage. Every other
/// error keeps the reason the caller names. Both modes ask here, so they cannot differ.
pub(crate) fn open_refusal(error: &EngineError, other: UnavailableReason) -> UnavailableReason {
    if error.disk_is_full() {
        UnavailableReason::DiskFull
    } else {
        other
    }
}

/// [`open_refusal`] for a file operation that failed before the engine was asked.
pub(crate) fn fs_refusal(error: FsError, other: UnavailableReason) -> UnavailableReason {
    open_refusal(&EngineError::Fs(error), other)
}

/// [`open_refusal`] for a step the standard library made by path (only the test folder of a
/// development run is made that way).
fn io_refusal(error: &std::io::Error, other: UnavailableReason) -> UnavailableReason {
    match error.kind() {
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => {
            UnavailableReason::DiskFull
        }
        _ => other,
    }
}

/// Opens the test folder of a development run, building it first when it is not there.
///
/// Refuses everything that is not the data folder of a development identifier. The permit is
/// always the sandbox permit: this function cannot reach a real folder.
pub fn open(
    safety: &BuildSafety,
    app_data_dir: &Path,
    ports: EnginePorts,
) -> Result<Opened, UnavailableReason> {
    // A system the app has no made-up applications for gets no test folder.
    let platform = match Platform::current() {
        Some(platform) if crate::core_state::CAN_SANDBOX => platform,
        _ => return Err(UnavailableReason::SampleUnsupported),
    };
    open_on(safety, app_data_dir, ports, platform)
}

/// [`open`] with the made-up applications of the named system. The app always names the
/// system it runs on. A test names macOS to compare the sample with what the stand-in of the
/// web interface plays (`desktop/contract/sample.json`).
fn open_on(
    safety: &BuildSafety,
    app_data_dir: &Path,
    ports: EnginePorts,
    platform: Platform,
) -> Result<Opened, UnavailableReason> {
    if !is_dev_data_dir(safety, app_data_dir) {
        return Err(UnavailableReason::OpenFailed);
    }
    std::fs::create_dir_all(app_data_dir)
        .map_err(|e| io_refusal(&e, UnavailableReason::OpenFailed))?;
    remove_old(safety, app_data_dir);

    let dir = app_data_dir.join(SANDBOX_DIR);
    let permit = safety.sandbox_permit();
    let reason = |e: PlatformError| match e {
        PlatformError::Unsupported => UnavailableReason::SampleUnsupported,
        // A disk that filled up while the test folder was built or read.
        PlatformError::Fs(e) => fs_refusal(e, UnavailableReason::SampleDamaged),
        _ => UnavailableReason::SampleDamaged,
    };
    let missing = std::fs::symlink_metadata(&dir).is_err();
    if missing {
        std::fs::create_dir(&dir).map_err(|e| io_refusal(&e, UnavailableReason::SampleDamaged))?;
    }
    // Also an empty folder that a start left behind when it stopped right after making it.
    let empty = is_real_dir(&dir)
        && std::fs::read_dir(&dir).is_ok_and(|mut entries| entries.next().is_none());
    if empty {
        FixtureBuilder::sample(platform)
            .build(&dir, &permit)
            .map_err(reason)?;
    }
    if !is_real_dir(&dir) {
        return Err(UnavailableReason::SampleDamaged);
    }
    let adapter = Arc::new(FixtureAdapter::open_dir(&dir, platform).map_err(reason)?);
    let data_dir = adapter.data_dir().map_err(reason)?;
    let engine = Engine::open(
        EngineConfig::new(data_dir),
        Arc::clone(&adapter) as Arc<dyn PlatformAdapter>,
        permit,
        ports,
    )
    .map_err(|e| open_refusal(&e, UnavailableReason::SampleDamaged))?;
    Ok(Opened {
        dir,
        platform,
        adapter: Arc::clone(&adapter) as Arc<dyn PlatformAdapter>,
        fixture: Some(adapter),
        engine,
    })
}

/// For the tests that fill a disk to the last byte, here and in the `system` mode. They run
/// only where `SPIDERCLEANER_TEST_SMALL_ROOT` names a folder on a volume of a few megabytes
/// (CI on Linux, and the test container with `--tmpfs /small:size=6m`). The tests of one
/// program run side by side and would fill the volume under each other: each takes [`turn`]
/// first. The test programs of the workspace run one after the other.
#[cfg(test)]
pub(crate) mod small_volume {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard};

    /// One test at a time on the small volume. Held to the end of the test.
    pub(crate) fn turn() -> MutexGuard<'static, ()> {
        static TURN: Mutex<()> = Mutex::new(());
        // A test that failed while it held the turn has cleaned up (`OnSmallVolume`).
        TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The folder on the small volume, or `None` where none was prepared.
    pub(crate) fn root() -> Option<PathBuf> {
        let small = std::env::var_os("SPIDERCLEANER_TEST_SMALL_ROOT")?;
        Some(PathBuf::from(small).canonicalize().unwrap())
    }

    /// Removes what a test made on the small volume, also when it fails.
    pub(crate) struct OnSmallVolume(pub(crate) Vec<PathBuf>);

    impl Drop for OnSmallVolume {
        fn drop(&mut self) {
            for path in &self.0 {
                if path.is_dir() {
                    let _ = fs::remove_dir_all(path);
                } else if path.is_file() {
                    empty_the_volume(path);
                }
            }
        }
    }

    /// Writes one file until the volume takes no byte more.
    pub(crate) fn fill_the_volume(filler: &Path) {
        use std::io::Write;
        let mut file = fs::File::create(filler).unwrap();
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
    /// back with the delete. On Windows it can come a moment later (seen on NTFS: up to half
    /// a second, and seconds where a virus scanner reads the file first). A test that went on
    /// at once would find a disk that is still full. Asked with a file of nearly the filler's
    /// size, which a file system that keeps room for a file's whole length refuses while the
    /// room is not there.
    pub(crate) fn empty_the_volume(filler: &Path) {
        let size = fs::metadata(filler).map(|m| m.len()).unwrap_or(0);
        let _ = fs::remove_file(filler);
        let probe = filler.with_extension("room");
        let wanted = size.saturating_sub(64 * 1024);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let room = fs::File::create(&probe)
                .and_then(|file| file.set_len(wanted))
                .is_ok();
            let _ = fs::remove_file(&probe);
            if room || std::time::Instant::now() > until {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// Every file named `reserve` below the folder: the room the engine keeps for a full disk.
    pub(crate) fn reserves_below(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                found.extend(reserves_below(&entry.path()));
            } else if kind.is_file() && entry.file_name() == "reserve" {
                found.push(entry.path());
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_core::{DEV_IDENTIFIER, RELEASE_IDENTIFIER};
    use std::fs;

    fn dev() -> BuildSafety {
        BuildSafety::current(DEV_IDENTIFIER)
    }

    /// `<temp>/io.spidercleaner.desktop.dev`, not created.
    fn data_dir() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        // The temp folder may be reached through a link (macOS): compare real paths.
        let base = tmp.path().canonicalize().unwrap();
        let dir = base.join(DEV_IDENTIFIER);
        (tmp, dir)
    }

    /// A link to a folder or to a file. On Windows the test user needs the right to make
    /// links (an administrator, or Developer Mode).
    fn make_link(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            let made = if target.is_dir() {
                std::os::windows::fs::symlink_dir(target, link)
            } else {
                std::os::windows::fs::symlink_file(target, link)
            };
            made.expect("the test user may make links (administrator or Developer Mode)");
        }
    }

    /// The leftovers of every sample application of the macOS column that uninstalls cleanly,
    /// each uninstalled alone from a new sample system, as the window is told them: the
    /// candidates without their identifier (it is random) and the folders outside.
    fn sample_leftovers() -> serde_json::Value {
        use crate::dto::AppLabel;
        use crate::views::{Paths, ScanContext, scan_view};
        use spidercleaner_core::CancelToken;

        let names: Vec<(spidercleaner_core::AppKey, String)> = {
            let (_tmp, dir) = data_dir();
            let system = open_on(&dev(), &dir, EnginePorts::system(), Platform::Macos).unwrap();
            let apps = system.engine.inventory().unwrap().apps;
            apps.into_iter().map(|app| (app.key, app.name)).collect()
        };
        let mut by_id = serde_json::Map::new();
        for (key, name) in names {
            let (_tmp, dir) = data_dir();
            let system = open_on(&dev(), &dir, EnginePorts::system(), Platform::Macos).unwrap();
            // An application that may not be uninstalled has no plan.
            let Ok(plan) = system.engine.plan_uninstall(&key) else {
                continue;
            };
            let summary = system
                .engine
                .run_uninstall(plan.body().id, plan.digest(), &CancelToken::new())
                .unwrap();
            // Only a verified removal has leftovers to show.
            let Some(proof) = summary.removal else {
                continue;
            };
            let scan = system.engine.scan_leftovers(&proof).unwrap();
            let outside = system.engine.remains_outside(&proof).unwrap();
            let paths = Paths {
                base: system.dir.clone(),
                home: system.adapter.home().clone(),
                backslash: false,
            };
            let label = AppLabel {
                key: key.clone(),
                name: Some(name),
                version: None,
            };
            let view = scan_view(
                &scan,
                summary.job,
                label,
                &paths,
                ScanContext::SAMPLE,
                outside,
            );
            assert!(view.unreadable.is_empty());
            let mut candidates = serde_json::to_value(&view.candidates).unwrap();
            for candidate in candidates.as_array_mut().unwrap() {
                candidate.as_object_mut().unwrap().remove("id");
            }
            by_id.insert(
                key.id.to_string(),
                serde_json::json!({ "candidates": candidates, "outside": view.outside }),
            );
        }
        serde_json::json!({ "macos": by_id })
    }

    /// The stand-in of the web interface (`desktop/src/mock/`) draws the pictures of the README
    /// and the website. It plays the leftovers written in `desktop/contract/sample.json`, and
    /// this test holds that file to what the sample system of a development run really shows,
    /// so those pictures show what the app shows. After a change of the sample system, write
    /// the file again: run this test with `SPIDERCLEANER_WRITE_SAMPLE_CONTRACT` set to a file
    /// name and copy that file to `desktop/contract/sample.json`.
    #[test]
    fn the_stand_in_of_the_web_interface_plays_the_leftovers_of_the_sample_system() {
        let actual = sample_leftovers();
        if let Some(file) = std::env::var_os("SPIDERCLEANER_WRITE_SAMPLE_CONTRACT") {
            let mut text = serde_json::to_string_pretty(&actual).unwrap();
            text.push('\n');
            fs::write(file, text).unwrap();
            return;
        }
        let written: serde_json::Value =
            serde_json::from_str(include_str!("../../contract/sample.json")).unwrap();
        // The one the pictures show is there, with something to choose.
        let calendar = &actual["macos"]["com.example.brightmere.calendar"]["candidates"];
        assert!(
            calendar
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["preselected"] == true)
        );
        assert_eq!(actual, written);
    }

    /// The icon of every sample application on every system, as the window gets it: the text
    /// of the drawing, `null` for the one without an icon, and the word "self" for
    /// SpiderCleaner, whose icon is the one the app carries.
    fn sample_icons() -> serde_json::Value {
        use spidercleaner_platform::IconFormat;

        let mut all = serde_json::Map::new();
        for platform in Platform::ALL {
            let (_tmp, dir) = data_dir();
            let system = open_on(&dev(), &dir, EnginePorts::system(), platform).unwrap();
            let mut by_id = serde_json::Map::new();
            for app in system.engine.inventory().unwrap().apps {
                let icon = if crate::icons::is_own(&app.key) {
                    serde_json::json!("self")
                } else {
                    match system.adapter.icon(&app.key).unwrap() {
                        Some(icon) => {
                            assert_eq!(icon.format(), IconFormat::Svg, "{}", app.name);
                            serde_json::json!(std::str::from_utf8(icon.bytes()).unwrap())
                        }
                        None => serde_json::Value::Null,
                    }
                };
                // One identifier, one row: the stand-in looks an icon up by it.
                let before = by_id.insert(app.key.id.to_string(), icon);
                assert!(before.is_none(), "{platform:?}: {} twice", app.key.id);
            }
            let name = serde_json::to_value(platform).unwrap();
            all.insert(name.as_str().unwrap().to_owned(), by_id.into());
        }
        all.into()
    }

    /// The stand-in of the web interface shows the icons written in
    /// `desktop/contract/icons.json`. This test holds that file to what the sample system
    /// really answers. After a change of the sample system or of its drawings, write the file
    /// again: run this test with `SPIDERCLEANER_WRITE_ICON_CONTRACT` set to a file name and
    /// copy that file to `desktop/contract/icons.json`.
    #[test]
    fn the_stand_in_of_the_web_interface_shows_the_icons_of_the_sample_system() {
        let actual = sample_icons();
        if let Some(file) = std::env::var_os("SPIDERCLEANER_WRITE_ICON_CONTRACT") {
            let mut text = serde_json::to_string_pretty(&actual).unwrap();
            text.push('\n');
            fs::write(file, text).unwrap();
            return;
        }
        for (platform, without) in [
            ("macos", "com.example.maplewick.printdriver"),
            ("linux", "maplewick-printdriver"),
            ("windows", "{91D3E6B7-0A5C-4C28-8F4E-D7B2A6193E05}"),
        ] {
            let icons = actual[platform].as_object().unwrap();
            assert!(icons.len() >= 12, "{platform}");
            // One without an icon, one that is SpiderCleaner, a drawing for every other.
            let none: Vec<&String> = icons
                .iter()
                .filter(|(_, i)| i.is_null())
                .map(|(id, _)| id)
                .collect();
            assert_eq!(none, [without], "{platform}");
            let own = icons.values().filter(|icon| *icon == "self").count();
            assert_eq!(own, 1, "{platform}");
            let drawn = icons
                .values()
                .filter(|icon| icon.as_str().is_some_and(|text| text.starts_with("<svg ")))
                .count();
            assert_eq!(drawn, icons.len() - 2, "{platform}");
        }
        let written: serde_json::Value =
            serde_json::from_str(include_str!("../../contract/icons.json")).unwrap();
        assert_eq!(actual, written);
    }

    /// The size of every sample application on every system and the data it keeps, as the
    /// window gets them from `app_size` and `app_data` while nothing else goes on.
    fn sample_sizes() -> serde_json::Value {
        use crate::dto::{AppDataView, AppSizeView};

        let mut all = serde_json::Map::new();
        for platform in Platform::ALL {
            let (_tmp, dir) = data_dir();
            let system = open_on(&dev(), &dir, EnginePorts::system(), platform).unwrap();
            let mut by_id = serde_json::Map::new();
            for app in system.engine.inventory().unwrap().apps {
                let size = AppSizeView::from(system.adapter.size(&app.key).unwrap());
                let data = AppDataView::from(system.engine.measure_data(&app.key).unwrap());
                // One identifier, one row: the stand-in looks both up by it.
                let before = by_id.insert(
                    app.key.id.to_string(),
                    serde_json::json!({ "size": size, "data": data, "installed": app.installed }),
                );
                assert!(before.is_none(), "{platform:?}: {} twice", app.key.id);
            }
            let name = serde_json::to_value(platform).unwrap();
            all.insert(name.as_str().unwrap().to_owned(), by_id.into());
        }
        all.into()
    }

    /// The stand-in of the web interface shows the sizes and the kept data written in
    /// `desktop/contract/sizes.json`. This test holds that file to what the sample system
    /// really answers. After a change of the sample system, write the file again: run this
    /// test with `SPIDERCLEANER_WRITE_SIZE_CONTRACT` set to a file name and copy that file to
    /// `desktop/contract/sizes.json`.
    #[test]
    fn the_stand_in_of_the_web_interface_shows_the_sizes_of_the_sample_system() {
        let actual = sample_sizes();
        if let Some(file) = std::env::var_os("SPIDERCLEANER_WRITE_SIZE_CONTRACT") {
            let mut text = serde_json::to_string_pretty(&actual).unwrap();
            text.push('\n');
            fs::write(file, text).unwrap();
            return;
        }
        let unsupported = serde_json::json!(
            {"state": "unsupported", "places": [], "totalBytes": 0, "complete": true}
        );
        for (platform, without, incomplete, deb_or_entry, own) in [
            (
                "macos",
                "com.example.maplewick.printdriver",
                "fennick-terminal",
                // A package receipt: no folder is this application's by its name alone.
                "com.example.ironbriar.shield",
                "io.spidercleaner.desktop",
            ),
            (
                "linux",
                "maplewick-printdriver",
                "fennick-terminal",
                "quillmoor-writer",
                "spidercleaner",
            ),
            (
                "windows",
                "{91D3E6B7-0A5C-4C28-8F4E-D7B2A6193E05}",
                "FennickTerminal",
                "BrightmereCalendar",
                "io.spidercleaner.desktop",
            ),
        ] {
            let apps = actual[platform].as_object().unwrap();
            assert!(apps.len() >= 12, "{platform}");
            // Made-up days of installing: most have one, at least one has none, and the day
            // is the same on every system.
            let dated = apps
                .values()
                .filter(|app| app["installed"]["kind"] == "day")
                .count();
            assert!(dated >= 10 && dated < apps.len(), "{platform}: {dated}");
            assert!(
                apps.values()
                    .all(|app| { app["installed"].is_null() || app["installed"]["kind"] == "day" }),
                "{platform}"
            );
            assert!(
                apps.values().any(|app| app["installed"]
                    == serde_json::json!({"kind": "day", "year": 2026, "month": 3, "day": 12})),
                "{platform}"
            );
            // One without a size, one that is "more than", a whole size for every other.
            let none: Vec<&String> = apps
                .iter()
                .filter(|(_, app)| app["size"]["bytes"].is_null())
                .map(|(id, _)| id)
                .collect();
            assert_eq!(none, [without], "{platform}");
            let cut: Vec<&String> = apps
                .iter()
                .filter(|(_, app)| app["size"]["complete"] == false)
                .map(|(id, _)| id)
                .collect();
            assert_eq!(cut, [incomplete], "{platform}");
            // SpiderCleaner has a size, and nothing is said about what it keeps.
            assert!(apps[own]["size"]["bytes"].is_u64(), "{platform}");
            assert_eq!(apps[own]["data"], unsupported, "{platform}");
            // A package of the system and an entry of the Windows registry keep nothing
            // under a name that proves whose it is.
            assert_eq!(apps[deb_or_entry]["data"], unsupported, "{platform}");
            for (id, app) in apps {
                let data = &app["data"];
                let state = data["state"].as_str().unwrap();
                // On Windows no application gets the line. Never "busy" or "gone" here.
                let expected: &[&str] = if platform == "windows" {
                    &["unsupported"]
                } else {
                    &["measured", "unsupported"]
                };
                assert!(expected.contains(&state), "{platform} {id}: {state}");
                let known: u64 = data["places"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|place| place["bytes"].as_u64())
                    .sum();
                assert_eq!(data["totalBytes"], known, "{platform} {id}");
            }
        }
        // The one the pictures show keeps something on macOS, and so does a Flatpak one.
        for (platform, id) in [
            ("macos", "com.example.brightmere.calendar"),
            ("linux", "com.example.brightmere.Calendar"),
        ] {
            let data = &actual[platform][id]["data"];
            assert_eq!(data["state"], "measured", "{platform}");
            assert!(!data["places"].as_array().unwrap().is_empty(), "{platform}");
            assert!(data["totalBytes"].as_u64().unwrap() > 0, "{platform}");
        }
        let written: serde_json::Value =
            serde_json::from_str(include_str!("../../contract/sizes.json")).unwrap();
        assert_eq!(actual, written);
    }

    /// What `app_data` says about an installed application of the macOS sample system is what
    /// the leftover scan says once it is uninstalled: the same paths with the same bytes and
    /// counts. `sample.json` holds the scans, `sizes.json` the measurements.
    ///
    /// The one difference is meant: a folder in `~/Library/Containers` is named without
    /// numbers while its application is installed, because it is never opened then. The scan
    /// after the uninstall has its numbers.
    #[test]
    fn the_data_a_sample_application_keeps_is_what_its_leftover_scan_shows() {
        let sizes = sample_sizes();
        let leftovers = sample_leftovers();
        let scans = leftovers["macos"].as_object().unwrap();
        let mut compared = 0;
        let mut with_container = 0;
        for (id, scan) in scans {
            let data = &sizes["macos"][id]["data"];
            // An application of a kind that has no place of the table (Homebrew) says
            // "unsupported", and its scan then finds nothing in such a place either.
            let supported = data["state"] == "measured";
            assert!(supported || data["state"] == "unsupported", "{id}");
            let is_container = |place: &serde_json::Value| {
                place["displayPath"]
                    .as_str()
                    .unwrap()
                    .starts_with("~/Library/Containers/")
            };
            let named_only = data["places"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|place| is_container(place))
                .count();
            assert!(named_only <= 1, "{id}");
            assert_eq!(data["complete"], named_only == 0, "{id}");
            with_container += named_only;
            // The candidates of a place of the table that carry the exact identifier. A
            // folder with a similar name is shown after the uninstall and is nobody's data
            // before it.
            let mut found: Vec<serde_json::Value> = scan["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|candidate| {
                    let path = candidate["displayPath"].as_str().unwrap();
                    let name = path.rsplit('/').next().unwrap();
                    !candidate["place"].is_null()
                        && (name == id
                            || name.strip_suffix(".plist") == Some(id)
                            || name.strip_suffix(".savedState") == Some(id)
                            || name.strip_suffix(".binarycookies") == Some(id))
                })
                .map(|candidate| {
                    serde_json::json!({
                        "displayPath": candidate["displayPath"],
                        "bytes": candidate["bytes"],
                        "entries": candidate["entries"],
                    })
                })
                .collect();
            let by_path = |a: &serde_json::Value, b: &serde_json::Value| {
                a["displayPath"]
                    .as_str()
                    .unwrap()
                    .cmp(b["displayPath"].as_str().unwrap())
            };
            found.sort_by(by_path);
            let mut measured = data["places"].as_array().unwrap().clone();
            measured.sort_by(by_path);
            assert_eq!(measured.is_empty(), !supported, "{id}");
            assert_eq!(measured.len(), found.len(), "{id}");
            for (place, scanned) in measured.iter_mut().zip(&found) {
                if is_container(place) {
                    // Named, not measured. The scan read it.
                    assert_eq!(place["displayPath"], scanned["displayPath"], "{id}");
                    assert!(place["bytes"].is_null() && place["entries"].is_null());
                    assert!(scanned["bytes"].as_u64().unwrap() > 0, "{id}");
                    *place = scanned.clone();
                } else {
                    assert!(place["bytes"].is_u64() && place["entries"].is_u64());
                }
            }
            assert_eq!(measured, found, "{id}");
            compared += usize::from(supported);
        }
        assert!(compared >= 4);
        assert!(with_container >= 4);
    }

    fn sandbox_like(dir: &Path) {
        fs::create_dir_all(dir.join("home")).unwrap();
        fs::write(dir.join(MARKER), format!("{MARKER_LINE}\n")).unwrap();
        fs::write(dir.join("home/file.txt"), b"x").unwrap();
    }

    #[test]
    fn only_the_data_folder_of_a_development_identifier_is_used() {
        let (_tmp, dir) = data_dir();
        assert!(is_dev_data_dir(&dev(), &dir));
        let parent = dir.parent().unwrap();
        // Another folder name, the released identifier, a relative path.
        assert!(!is_dev_data_dir(&dev(), &parent.join(RELEASE_IDENTIFIER)));
        assert!(!is_dev_data_dir(&dev(), parent));
        assert!(!is_dev_data_dir(&dev(), Path::new(DEV_IDENTIFIER)));
        let released = BuildSafety::current(RELEASE_IDENTIFIER);
        assert!(!is_dev_data_dir(&released, &dir));
        assert!(!is_dev_data_dir(
            &released,
            &parent.join(RELEASE_IDENTIFIER)
        ));
    }

    #[test]
    fn the_first_start_builds_the_sample_system_and_the_second_opens_it() {
        let (_tmp, dir) = data_dir();
        let first = open(&dev(), &dir, EnginePorts::system()).unwrap();
        assert_eq!(first.dir, dir.join(SANDBOX_DIR));
        // The marker this module looks for is the one the sandbox really has.
        assert!(has_marker(&first.dir));
        let apps = first.engine.inventory().unwrap().apps;
        assert!(apps.len() >= 12);
        let names: Vec<String> = apps.iter().map(|a| a.name.clone()).collect();
        drop(first);

        fs::write(dir.join(SANDBOX_DIR).join("home/kept.txt"), b"kept").unwrap();
        let second = open(&dev(), &dir, EnginePorts::system()).unwrap();
        let again: Vec<String> = second
            .engine
            .inventory()
            .unwrap()
            .apps
            .iter()
            .map(|a| a.name.clone())
            .collect();
        assert_eq!(names, again);
        // It was opened, not built again.
        assert!(dir.join(SANDBOX_DIR).join("home/kept.txt").exists());
    }

    #[test]
    fn nothing_is_created_for_a_released_identifier_or_another_folder() {
        let (_tmp, dir) = data_dir();
        let released = BuildSafety::current(RELEASE_IDENTIFIER);
        let other = dir.parent().unwrap().join(RELEASE_IDENTIFIER);
        for (safety, folder) in [(&released, &other), (&released, &dir), (&dev(), &other)] {
            let refused = open(safety, folder, EnginePorts::system()).unwrap_err();
            assert_eq!(refused, UnavailableReason::OpenFailed);
            assert!(!folder.exists());
            assert_eq!(set_aside(safety, folder, 1).unwrap_err().kind(), {
                std::io::ErrorKind::PermissionDenied
            });
        }
    }

    #[test]
    fn half_a_test_folder_is_damaged_and_an_empty_one_is_built() {
        let (_tmp, dir) = data_dir();
        let sandbox = dir.join(SANDBOX_DIR);
        // A start that stopped after the marker was written.
        fs::create_dir_all(&sandbox).unwrap();
        fs::write(sandbox.join(MARKER), format!("{MARKER_LINE}\n")).unwrap();
        let damaged = open(&dev(), &dir, EnginePorts::system()).unwrap_err();
        assert_eq!(damaged, UnavailableReason::SampleDamaged);
        // A folder that is not a sandbox at all.
        fs::remove_file(sandbox.join(MARKER)).unwrap();
        fs::write(sandbox.join("notes.txt"), b"mine").unwrap();
        let damaged = open(&dev(), &dir, EnginePorts::system()).unwrap_err();
        assert_eq!(damaged, UnavailableReason::SampleDamaged);
        assert_eq!(fs::read(sandbox.join("notes.txt")).unwrap(), b"mine");
        // A start that stopped right after it made the folder.
        fs::remove_file(sandbox.join("notes.txt")).unwrap();
        assert!(open(&dev(), &dir, EnginePorts::system()).is_ok());
    }

    #[test]
    fn a_link_named_sandbox_is_never_opened() {
        let (tmp, dir) = data_dir();
        fs::create_dir_all(&dir).unwrap();
        let elsewhere = tmp.path().canonicalize().unwrap().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        make_link(&elsewhere, &dir.join(SANDBOX_DIR));
        let refused = open(&dev(), &dir, EnginePorts::system()).unwrap_err();
        assert_eq!(refused, UnavailableReason::SampleDamaged);
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    }

    #[test]
    fn a_sandbox_is_set_aside_as_old_and_anything_else_as_unknown() {
        let (_tmp, dir) = data_dir();
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(set_aside(&dev(), &dir, 5).unwrap(), None);

        sandbox_like(&dir.join(SANDBOX_DIR));
        let old = set_aside(&dev(), &dir, 5).unwrap().unwrap();
        assert_eq!(old, dir.join("sandbox.old-5"));
        assert!(old.join("home/file.txt").exists());
        // The same millisecond again: another name, nothing is replaced.
        sandbox_like(&dir.join(SANDBOX_DIR));
        let next = set_aside(&dev(), &dir, 5).unwrap().unwrap();
        assert_eq!(next, dir.join("sandbox.old-6"));

        // No marker: kept under a name that is never removed.
        fs::create_dir(dir.join(SANDBOX_DIR)).unwrap();
        fs::write(dir.join(SANDBOX_DIR).join("notes.txt"), b"mine").unwrap();
        let unknown = set_aside(&dev(), &dir, 9).unwrap().unwrap();
        assert_eq!(unknown, dir.join("sandbox.unknown-9"));

        let removed = remove_old(&dev(), &dir);
        assert_eq!(removed.len(), 2);
        assert!(!old.exists() && !next.exists());
        assert_eq!(fs::read(unknown.join("notes.txt")).unwrap(), b"mine");
    }

    #[test]
    fn each_check_keeps_a_folder_from_being_removed() {
        let (tmp, dir) = data_dir();
        fs::create_dir_all(&dir).unwrap();
        let good = dir.join("sandbox.old-1");
        sandbox_like(&good);
        assert!(may_remove(&dev(), &dir, &good));

        // Not a development identifier.
        assert!(!may_remove(
            &BuildSafety::current(RELEASE_IDENTIFIER),
            &dir,
            &good
        ));
        // The data folder is not named after the identifier.
        let other_home = tmp.path().canonicalize().unwrap().join("other");
        sandbox_like(&other_home.join("sandbox.old-1"));
        assert!(!may_remove(
            &dev(),
            &other_home,
            &other_home.join("sandbox.old-1")
        ));
        // Not a direct child.
        let nested = dir.join("deeper").join("sandbox.old-1");
        sandbox_like(&nested);
        assert!(!may_remove(&dev(), &dir, &nested));
        // Other names.
        for name in [
            "sandbox",
            "sandbox.old-",
            "sandbox.old-1a",
            "sandbox.old--1",
            "sandbox.unknown-1",
            "xsandbox.old-1",
            "sandbox.old-1 ",
        ] {
            let path = dir.join(name);
            sandbox_like(&path);
            assert!(!may_remove(&dev(), &dir, &path), "{name}");
        }
        // No marker, a marker with another first line, a marker that is a folder or a link.
        let no_marker = dir.join("sandbox.old-2");
        fs::create_dir(&no_marker).unwrap();
        assert!(!may_remove(&dev(), &dir, &no_marker));
        fs::write(no_marker.join(MARKER), "something else\n").unwrap();
        assert!(!may_remove(&dev(), &dir, &no_marker));
        fs::remove_file(no_marker.join(MARKER)).unwrap();
        fs::create_dir(no_marker.join(MARKER)).unwrap();
        assert!(!may_remove(&dev(), &dir, &no_marker));
        let linked_marker = dir.join("sandbox.old-3");
        fs::create_dir(&linked_marker).unwrap();
        make_link(&good.join(MARKER), &linked_marker.join(MARKER));
        assert!(!may_remove(&dev(), &dir, &linked_marker));
        // A file with the right name.
        fs::write(dir.join("sandbox.old-4"), b"file").unwrap();
        assert!(!may_remove(&dev(), &dir, &dir.join("sandbox.old-4")));

        // Only the one good folder goes.
        let removed = remove_old(&dev(), &dir);
        assert_eq!(removed, vec![good.clone()]);
        assert!(!good.exists());
        assert!(nested.exists() && no_marker.exists() && linked_marker.exists());
        assert!(dir.join("sandbox.old-1a").exists());
    }

    /// A full disk and a full quota get their own reason, from the database, the journal or a
    /// file operation. Every other refusal keeps the reason the caller names.
    #[test]
    fn a_full_disk_is_named_and_nothing_else_is_called_one() {
        use UnavailableReason::{DiskFull, OpenFailed, SampleDamaged};
        use spidercleaner_engine::StoreError;
        use std::io::ErrorKind;

        let io = |kind| FsError::Io { op: "write", kind };
        for other in [OpenFailed, SampleDamaged] {
            assert_eq!(
                open_refusal(&EngineError::Store(StoreError::Full), other),
                DiskFull
            );
            for kind in [ErrorKind::StorageFull, ErrorKind::QuotaExceeded] {
                assert_eq!(open_refusal(&EngineError::Fs(io(kind)), other), DiskFull);
                assert_eq!(fs_refusal(io(kind), other), DiskFull);
                assert_eq!(io_refusal(&std::io::Error::from(kind), other), DiskFull);
            }
            for error in [
                EngineError::Busy,
                EngineError::BadDataDir,
                EngineError::NotASandbox,
                EngineError::Lock(ErrorKind::StorageFull),
                EngineError::Fs(FsError::NotFound),
                EngineError::Fs(io(ErrorKind::PermissionDenied)),
            ] {
                assert_eq!(open_refusal(&error, other), other, "{error:?}");
            }
            assert_eq!(fs_refusal(FsError::NotLocal, other), other);
            assert_eq!(
                io_refusal(&std::io::Error::from(ErrorKind::PermissionDenied), other),
                other
            );
        }
    }

    /// A start on a disk without one free byte, through the function the app starts with. Runs
    /// only where a small volume was prepared: `SPIDERCLEANER_TEST_SMALL_ROOT` names a folder
    /// on a volume of a few megabytes (CI on Linux, and the test container with
    /// `--tmpfs /small:size=6m`). The test folder is built while there is room. Then the
    /// engine's reserve is taken away, as on a disk that was full before the first start, and
    /// the volume is filled. The start must name the full disk, and the next start with room
    /// must work with the same data.
    #[test]
    fn a_start_on_a_full_disk_says_that_the_disk_is_full() {
        use super::small_volume::{
            OnSmallVolume, empty_the_volume, fill_the_volume, reserves_below,
        };

        let Some(small) = super::small_volume::root() else {
            eprintln!(
                "SPIDERCLEANER_TEST_SMALL_ROOT is not set: the full-disk start test did not run"
            );
            return;
        };
        let _turn = super::small_volume::turn();
        let base = small.join(format!("app-{}", std::process::id()));
        let filler = small.join(format!("app-filler-{}", std::process::id()));
        let _made = OnSmallVolume(vec![filler.clone(), base.clone()]);
        let dir = base.join(DEV_IDENTIFIER);

        let names = |system: &Opened| -> Vec<String> {
            let apps = system.engine.inventory().unwrap().apps;
            apps.into_iter().map(|app| app.name).collect()
        };
        let first = open(&dev(), &dir, EnginePorts::system()).unwrap();
        let before = names(&first);
        assert!(!before.is_empty());
        drop(first);

        let reserves = reserves_below(&dir);
        assert_eq!(reserves.len(), 1, "{reserves:?}");
        fs::remove_file(&reserves[0]).unwrap();
        fill_the_volume(&filler);

        let refused = open(&dev(), &dir, EnginePorts::system()).unwrap_err();
        assert_eq!(refused, UnavailableReason::DiskFull);

        // Room again: the same start works, with the applications it had.
        empty_the_volume(&filler);
        let again = open(&dev(), &dir, EnginePorts::system()).unwrap();
        assert_eq!(names(&again), before);
    }

    #[test]
    fn a_link_named_like_an_old_sandbox_is_left_alone_with_what_it_points_to() {
        let (tmp, dir) = data_dir();
        fs::create_dir_all(&dir).unwrap();
        // What the link points to is a whole sandbox with the marker: only the link saves it.
        let target = tmp.path().canonicalize().unwrap().join("precious");
        sandbox_like(&target);
        let link = dir.join("sandbox.old-1");
        make_link(&target, &link);

        assert!(!may_remove(&dev(), &dir, &link));
        assert!(remove_old(&dev(), &dir).is_empty());
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(target.join("home/file.txt")).unwrap(), b"x");
        assert!(target.join(MARKER).exists());
    }
}
