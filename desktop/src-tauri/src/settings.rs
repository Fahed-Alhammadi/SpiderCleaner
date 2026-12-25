//! The two files the app keeps about itself: `settings.json` in the app's config folder and
//! `state.json` in its data folder. Both folders are keyed on the identifier, so a development
//! run has its own.
//!
//! A file is written as a new file next to it and renamed over it. A file that is missing,
//! cannot be read or has another `v` gives the defaults and is left as it is until the next
//! write.

use crate::dto::{ErrorCode, IpcError, Settings, SettingsChange};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const SETTINGS_FILE: &str = "settings.json";
pub const STATE_FILE: &str = "state.json";
const FORMAT: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct SettingsFile {
    v: u32,
    #[serde(flatten)]
    settings: Settings,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StateFile {
    v: u32,
    last_update_check_at_ms: Option<u64>,
}

/// The stored settings and the time of the last update check.
#[derive(Debug)]
pub struct SettingsStore {
    settings_path: PathBuf,
    state_path: PathBuf,
    settings: Mutex<Settings>,
    last_update_check_at_ms: Mutex<Option<u64>>,
}

impl SettingsStore {
    /// Reads both files. Never fails: what cannot be read is the default.
    pub fn open(config_dir: &Path, data_dir: &Path) -> Self {
        let settings_path = config_dir.join(SETTINGS_FILE);
        let state_path = data_dir.join(STATE_FILE);
        let settings = read::<SettingsFile>(&settings_path)
            .filter(|file| file.v == FORMAT)
            .map(|file| file.settings)
            .unwrap_or_default();
        let last = read::<StateFile>(&state_path)
            .filter(|file| file.v == FORMAT)
            .and_then(|file| file.last_update_check_at_ms);
        Self {
            settings_path,
            state_path,
            settings: Mutex::new(settings),
            last_update_check_at_ms: Mutex::new(last),
        }
    }

    pub fn get(&self) -> Settings {
        *self.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes the named fields and writes the file. A change that names no field is refused.
    pub fn set(&self, change: SettingsChange) -> Result<Settings, IpcError> {
        if change == SettingsChange::default() {
            return Err(IpcError::new(
                ErrorCode::BadArgument,
                "the change names no setting",
            ));
        }
        let mut settings = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        let next = settings.with(change);
        write(
            &self.settings_path,
            &SettingsFile {
                v: FORMAT,
                settings: next,
            },
        )
        .map_err(|e| {
            IpcError::new(
                ErrorCode::Storage,
                format!("the settings could not be written: {}", e.kind()),
            )
        })?;
        *settings = next;
        Ok(next)
    }

    pub fn last_update_check_at_ms(&self) -> Option<u64> {
        *self
            .last_update_check_at_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Remembers when the updater last asked. If the file cannot be written the time is kept
    /// in memory, so this run still asks only once a day.
    pub fn set_last_update_check_at_ms(&self, at_ms: u64) {
        let mut last = self
            .last_update_check_at_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *last = Some(at_ms);
        let _ = write(
            &self.state_path,
            &StateFile {
                v: FORMAT,
                last_update_check_at_ms: Some(at_ms),
            },
        );
    }
}

fn read<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    // The files are a few bytes. Anything larger is not ours.
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// A new file next to `path`, synced, then renamed over it. Mode `0600`.
fn write<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    std::fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?
        .to_string_lossy();
    let temp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let mut bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    let result = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::Appearance;
    use serde_json::{Value, json};

    fn dirs() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config");
        let data = tmp.path().join("data");
        (tmp, config, data)
    }

    fn json_of(path: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn automatic_updates_are_on_until_the_person_turns_them_off() {
        let (_tmp, config, data) = dirs();
        let store = SettingsStore::open(&config, &data);
        assert_eq!(store.get(), Settings::default());
        assert!(store.get().automatic_updates);
        assert_eq!(store.last_update_check_at_ms(), None);
        // Reading wrote nothing.
        assert!(!config.exists() && !data.exists());

        let changed = store
            .set(SettingsChange {
                automatic_updates: Some(false),
                appearance: None,
            })
            .unwrap();
        assert!(!changed.automatic_updates);
        assert_eq!(
            json_of(&config.join(SETTINGS_FILE)),
            json!({"v": 1, "automaticUpdates": false, "appearance": "system"})
        );
        // The next start reads it.
        let again = SettingsStore::open(&config, &data);
        assert!(!again.get().automatic_updates);
        let dark = again
            .set(SettingsChange {
                automatic_updates: None,
                appearance: Some(Appearance::Dark),
            })
            .unwrap();
        assert_eq!(dark.appearance, Appearance::Dark);
        assert!(!dark.automatic_updates);
        // No temporary file is left next to it.
        let names: Vec<String> = std::fs::read_dir(&config)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [SETTINGS_FILE]);
    }

    #[cfg(unix)]
    #[test]
    fn the_files_are_for_the_user_only() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, config, data) = dirs();
        let store = SettingsStore::open(&config, &data);
        store
            .set(SettingsChange {
                automatic_updates: Some(true),
                appearance: None,
            })
            .unwrap();
        store.set_last_update_check_at_ms(5);
        for path in [config.join(SETTINGS_FILE), data.join(STATE_FILE)] {
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_change_without_a_field_is_refused() {
        let (_tmp, config, data) = dirs();
        let store = SettingsStore::open(&config, &data);
        let refused = store.set(SettingsChange::default()).unwrap_err();
        assert_eq!(refused.code, ErrorCode::BadArgument);
        assert!(!config.exists());
    }

    #[test]
    fn a_file_that_cannot_be_used_gives_the_defaults_and_is_left_alone() {
        let (_tmp, config, data) = dirs();
        std::fs::create_dir_all(&config).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        for text in [
            "not json",
            r#"{"v":2,"automaticUpdates":false,"appearance":"dark"}"#,
            r#"{"v":1,"automaticUpdates":"no","appearance":"dark"}"#,
        ] {
            std::fs::write(config.join(SETTINGS_FILE), text).unwrap();
            std::fs::write(data.join(STATE_FILE), text).unwrap();
            let store = SettingsStore::open(&config, &data);
            assert_eq!(store.get(), Settings::default(), "{text}");
            assert_eq!(store.last_update_check_at_ms(), None);
            assert_eq!(
                std::fs::read_to_string(config.join(SETTINGS_FILE)).unwrap(),
                text
            );
        }
    }

    #[test]
    fn a_file_of_an_older_version_keeps_what_the_person_chose() {
        // A later version knows more settings than the file it finds. The fields that are
        // there count, the others take their defaults. Automatic updates stay off.
        let (_tmp, config, data) = dirs();
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join(SETTINGS_FILE),
            br#"{"v":1,"automaticUpdates":false}"#,
        )
        .unwrap();
        let store = SettingsStore::open(&config, &data);
        assert!(!store.get().automatic_updates);
        assert_eq!(store.get().appearance, crate::dto::Appearance::System);

        std::fs::write(
            config.join(SETTINGS_FILE),
            br#"{"v":1,"appearance":"dark"}"#,
        )
        .unwrap();
        let store = SettingsStore::open(&config, &data);
        assert!(store.get().automatic_updates);
        assert_eq!(store.get().appearance, crate::dto::Appearance::Dark);

        // A file from a newer version, with a setting this one does not know, is read too.
        std::fs::write(
            config.join(SETTINGS_FILE),
            br#"{"v":1,"automaticUpdates":false,"appearance":"light","later":7}"#,
        )
        .unwrap();
        let store = SettingsStore::open(&config, &data);
        assert!(!store.get().automatic_updates);
        assert_eq!(store.get().appearance, crate::dto::Appearance::Light);
    }

    #[test]
    fn the_time_of_the_last_update_check_is_kept() {
        let (_tmp, config, data) = dirs();
        let store = SettingsStore::open(&config, &data);
        store.set_last_update_check_at_ms(1_798_100_000_000);
        assert_eq!(
            json_of(&data.join(STATE_FILE)),
            json!({"v": 1, "lastUpdateCheckAtMs": 1_798_100_000_000u64})
        );
        let again = SettingsStore::open(&config, &data);
        assert_eq!(again.last_update_check_at_ms(), Some(1_798_100_000_000));
        // The settings file was not made by it.
        assert!(!config.exists());
    }
}
