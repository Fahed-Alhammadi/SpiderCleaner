//! Installed applications as an adapter reports them.

use crate::ids::AppId;
use crate::platform::{InstallSource, InstalledFor, Scope};
use serde::{Deserialize, Serialize};

/// What names one installed application: where it came from, for whom, and its native identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppKey {
    pub source: InstallSource,
    pub scope: Scope,
    pub id: AppId,
}

/// Why an application is not offered for uninstalling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BlockReason {
    /// SpiderCleaner itself, or something it runs on.
    SelfOrRuntime,
    SystemComponent,
    SecurityProduct,
    NeedsAdmin,
    UnsupportedSource,
    Running,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRecord {
    pub key: AppKey,
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub blockers: Vec<BlockReason>,
    /// Set only where the system's own records name another owner than `key.scope` does.
    /// `None`: the application is installed for whom `key.scope` says. See [`InstalledFor`].
    pub installed_for: Option<InstalledFor>,
}

/// One reading of the list of installed applications.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Inventory {
    /// Grows with every reading of one adapter.
    pub generation: u64,
    pub taken_at_ms: u64,
    /// False when a part of the system could not be read. An incomplete list proves nothing
    /// about what is not in it.
    pub complete: bool,
    pub apps: Vec<AppRecord>,
}

impl Inventory {
    pub fn find(&self, key: &AppKey) -> Option<&AppRecord> {
        self.apps.iter().find(|a| &a.key == key)
    }
}

/// The check right before an uninstall.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preflight {
    pub app: AppRecord,
    pub inventory_generation: u64,
    pub blockers: Vec<BlockReason>,
}

/// What the system's own uninstaller said. It is a claim: only a new inventory proves a removal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum NativeOutcome {
    Succeeded,
    Failed {
        exit_code: Option<i32>,
        message: String,
    },
    Cancelled,
    NeedsRestart,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str) -> AppKey {
        AppKey {
            source: InstallSource::AppBundle,
            scope: Scope::CurrentUser,
            id: AppId::new(id).unwrap(),
        }
    }

    #[test]
    fn keys_differ_by_source_scope_and_id() {
        let a = key("com.example.notes");
        assert_eq!(a, key("com.example.notes"));
        assert_ne!(a, key("com.example.Notes"));
        assert_ne!(
            a,
            AppKey {
                scope: Scope::Machine,
                ..a.clone()
            }
        );
        assert_ne!(
            a,
            AppKey {
                source: InstallSource::Homebrew,
                ..a.clone()
            }
        );
        let mut keys = [key("b.b.b"), key("a.a.a")];
        keys.sort();
        assert_eq!(keys[0].id.as_str(), "a.a.a");
    }

    #[test]
    fn an_inventory_finds_by_the_whole_key() {
        let record = AppRecord {
            key: key("com.example.notes"),
            name: "Notes".into(),
            version: Some("1.0".into()),
            publisher: None,
            blockers: vec![],
            installed_for: None,
        };
        let inv = Inventory {
            generation: 1,
            taken_at_ms: 0,
            complete: true,
            apps: vec![record],
        };
        assert!(inv.find(&key("com.example.notes")).is_some());
        assert!(inv.find(&key("com.example.other")).is_none());
        let machine = AppKey {
            scope: Scope::Machine,
            ..key("com.example.notes")
        };
        assert!(inv.find(&machine).is_none());
    }

    #[test]
    fn names_in_json_are_stable() {
        assert_eq!(
            serde_json::to_string(&key("com.example.notes")).unwrap(),
            r#"{"source":"app-bundle","scope":"current-user","id":"com.example.notes"}"#
        );
        assert_eq!(
            serde_json::to_string(&BlockReason::SelfOrRuntime).unwrap(),
            "\"self-or-runtime\""
        );
        assert_eq!(
            serde_json::to_string(&NativeOutcome::Succeeded).unwrap(),
            r#"{"outcome":"succeeded"}"#
        );
        let failed = NativeOutcome::Failed {
            exit_code: Some(3),
            message: "no".into(),
        };
        let json = serde_json::to_string(&failed).unwrap();
        assert_eq!(json, r#"{"outcome":"failed","exitCode":3,"message":"no"}"#);
        assert_eq!(
            serde_json::from_str::<NativeOutcome>(&json).unwrap(),
            failed
        );
        // A key with a bad identifier is refused when read.
        assert!(
            serde_json::from_str::<AppKey>(
                r#"{"source":"app-bundle","scope":"current-user","id":""}"#
            )
            .is_err()
        );
    }
}
