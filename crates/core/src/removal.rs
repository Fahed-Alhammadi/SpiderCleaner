//! Proof that an application is gone. The only door to a leftover scan.

use crate::app::{AppKey, Inventory, NativeOutcome};
use crate::ids::AppId;
use serde::Serialize;

/// An application whose removal was verified: the uninstaller reported success, and a complete
/// inventory taken afterwards no longer lists it.
///
/// The fields are private and the type cannot be read from JSON, so the only way to get one is
/// [`verify_removal`]. It is kept in memory only. Without it there is no leftover scan and no
/// cleanup plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedRemoval {
    key: AppKey,
    verified_at_ms: u64,
    inventory_generation: u64,
    installed_ids: Vec<AppId>,
}

impl VerifiedRemoval {
    pub fn key(&self) -> &AppKey {
        &self.key
    }

    pub fn verified_at_ms(&self) -> u64 {
        self.verified_at_ms
    }

    /// The generation of the inventory that no longer listed the application.
    pub fn inventory_generation(&self) -> u64 {
        self.inventory_generation
    }

    /// The identifiers of everything still installed when the removal was verified, from every
    /// source and scope, sorted, each once.
    pub fn installed_ids(&self) -> &[AppId] {
        &self.installed_ids
    }
}

/// Why no cleanup may follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, thiserror::Error)]
#[serde(rename_all = "kebab-case")]
pub enum NotRemoved {
    #[error("the system's uninstaller reported a failure")]
    NativeFailed,
    #[error("the uninstall was cancelled")]
    Cancelled,
    #[error("the uninstall finishes only after a restart")]
    NeedsRestart,
    #[error("the application is still installed")]
    StillInstalled,
    #[error("the list of installed applications could not be read completely")]
    InventoryIncomplete,
}

/// Decides whether `app` is verified removed.
///
/// `after` must be an inventory taken after the native uninstall returned. This function cannot
/// see when it was taken: the caller reads a new one and passes it here. The uninstaller's word
/// alone is never enough, and neither is an inventory with gaps.
pub fn verify_removal(
    app: &AppKey,
    native: &NativeOutcome,
    after: &Inventory,
    now_ms: u64,
) -> Result<VerifiedRemoval, NotRemoved> {
    match native {
        NativeOutcome::Succeeded => {}
        NativeOutcome::Failed { .. } => return Err(NotRemoved::NativeFailed),
        NativeOutcome::Cancelled => return Err(NotRemoved::Cancelled),
        NativeOutcome::NeedsRestart => return Err(NotRemoved::NeedsRestart),
    }
    if after.find(app).is_some() {
        return Err(NotRemoved::StillInstalled);
    }
    if !after.complete {
        return Err(NotRemoved::InventoryIncomplete);
    }
    let mut installed_ids: Vec<AppId> = after.apps.iter().map(|a| a.key.id.clone()).collect();
    installed_ids.sort();
    installed_ids.dedup();
    Ok(VerifiedRemoval {
        key: app.clone(),
        verified_at_ms: now_ms,
        inventory_generation: after.generation,
        installed_ids,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppRecord;
    use crate::platform::{InstallSource, Scope};

    fn key(id: &str) -> AppKey {
        AppKey {
            source: InstallSource::AppBundle,
            scope: Scope::CurrentUser,
            id: AppId::new(id).unwrap(),
        }
    }

    fn inventory(keys: &[AppKey], complete: bool) -> Inventory {
        Inventory {
            generation: 9,
            taken_at_ms: 50,
            complete,
            apps: keys
                .iter()
                .map(|k| AppRecord {
                    key: k.clone(),
                    name: k.id.to_string(),
                    version: None,
                    publisher: None,
                    blockers: vec![],
                    installed_for: None,
                    installed: None,
                })
                .collect(),
        }
    }

    #[test]
    fn success_and_a_complete_inventory_without_the_app_verify_it() {
        let app = key("com.example.notes");
        let other_scope = AppKey {
            scope: Scope::Machine,
            ..key("org.b.b")
        };
        let after = inventory(&[key("org.b.b"), key("org.a.a"), other_scope], true);
        let removal = verify_removal(&app, &NativeOutcome::Succeeded, &after, 77).unwrap();
        assert_eq!(removal.key(), &app);
        assert_eq!(removal.verified_at_ms(), 77);
        assert_eq!(removal.inventory_generation(), 9);
        let ids: Vec<&str> = removal.installed_ids().iter().map(AppId::as_str).collect();
        assert_eq!(ids, ["org.a.a", "org.b.b"]);
    }

    #[test]
    fn every_other_native_outcome_stops_it_even_when_the_app_is_gone() {
        let app = key("com.example.notes");
        let after = inventory(&[], true);
        let cases = [
            (
                NativeOutcome::Failed {
                    exit_code: Some(1),
                    message: String::new(),
                },
                NotRemoved::NativeFailed,
            ),
            (
                NativeOutcome::Failed {
                    exit_code: None,
                    message: "x".into(),
                },
                NotRemoved::NativeFailed,
            ),
            (NativeOutcome::Cancelled, NotRemoved::Cancelled),
            (NativeOutcome::NeedsRestart, NotRemoved::NeedsRestart),
        ];
        for (native, expected) in cases {
            assert_eq!(
                verify_removal(&app, &native, &after, 0),
                Err(expected),
                "{native:?}"
            );
        }
    }

    #[test]
    fn an_uninstaller_that_says_done_while_the_app_stays_is_not_believed() {
        let app = key("com.example.notes");
        let after = inventory(&[key("org.a.a"), app.clone()], true);
        assert_eq!(
            verify_removal(&app, &NativeOutcome::Succeeded, &after, 0),
            Err(NotRemoved::StillInstalled)
        );
        // Also when the inventory is incomplete: what it does list is still true.
        let after = inventory(std::slice::from_ref(&app), false);
        assert_eq!(
            verify_removal(&app, &NativeOutcome::Succeeded, &after, 0),
            Err(NotRemoved::StillInstalled)
        );
    }

    #[test]
    fn an_incomplete_inventory_proves_nothing() {
        let app = key("com.example.notes");
        let after = inventory(&[key("org.a.a")], false);
        assert_eq!(
            verify_removal(&app, &NativeOutcome::Succeeded, &after, 0),
            Err(NotRemoved::InventoryIncomplete)
        );
    }

    #[test]
    fn the_same_identifier_from_another_source_stays_in_the_installed_list() {
        let app = key("com.example.notes");
        let brew = AppKey {
            source: InstallSource::Homebrew,
            ..app.clone()
        };
        let after = inventory(&[brew], true);
        let removal = verify_removal(&app, &NativeOutcome::Succeeded, &after, 0).unwrap();
        assert_eq!(removal.installed_ids(), std::slice::from_ref(&app.id));
    }

    #[test]
    fn it_is_written_as_json_but_cannot_be_read_back() {
        let app = key("com.example.notes");
        let removal =
            verify_removal(&app, &NativeOutcome::Succeeded, &inventory(&[], true), 5).unwrap();
        let json = serde_json::to_string(&removal).unwrap();
        assert!(json.contains("\"verifiedAtMs\":5"), "{json}");
        assert_eq!(
            serde_json::to_string(&NotRemoved::StillInstalled).unwrap(),
            "\"still-installed\""
        );
    }
}
