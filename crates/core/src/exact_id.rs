//! The exact-identifier rule, as data.
//!
//! A folder or file whose name is exactly the removed application's identifier, in one of the
//! places of the table below, counts as proof of ownership. The table is the whole list: nothing
//! is searched outside it. A name that is only similar is shown and can never be chosen.
//!
//! **Windows** has no identifier that names folders, so its rows work differently
//! ([`NameForm::Recorded`] and [`NameForm::AppOrPublisher`]):
//!
//! - The folder an application was installed into counts as its own when the entry of the
//!   application named it (`InstallLocation`) at the moment before the uninstall, the folder
//!   lies below `AppData\Local\Programs` of the user, and no other installed entry names the
//!   same folder, one inside it or one around it. The adapter keeps that record and checks the
//!   other entries. This module only says what the record is worth.
//! - A folder in `AppData\Roaming` or `AppData\Local` that is called like the application or
//!   its publisher is shown and can never be chosen. A name proves nothing.
//!
//! This module reads nothing. It is given names and answers.

use crate::candidate::Category;
use crate::classify::{Contradiction, Evidence, IdentityProof};
use crate::identity::ObjectKind;
use crate::ids::AppId;
use crate::platform::{InstallSource, Platform};
use crate::removal::VerifiedRemoval;
use crate::safety::PermitScope;
use serde::{Deserialize, Serialize};

/// The one switch for cleanup by the exact-identifier rule on real user folders.
///
/// `true`: a release build with the released identifier may plan and move leftovers that the
/// table of this module proves. `false`: on real folders such leftovers are still found and
/// shown, but no cleanup plan is made and no move is done. A test sandbox is never affected.
///
/// The owner of the project decided on 2026-12-25 that the rule stays switched on. This
/// constant is the only place to change.
pub const EXACT_ID_CLEANUP_ON_REAL_ROOTS: bool = true;

/// May leftovers be planned and moved by the exact-identifier rule, for this kind of permit?
/// The engine asks this before every cleanup plan and again before every move.
pub const fn cleanup_enabled(scope: PermitScope) -> bool {
    cleanup_enabled_with(EXACT_ID_CLEANUP_ON_REAL_ROOTS, scope)
}

/// [`cleanup_enabled`] for a given value of the switch. Only for the test of both values.
pub const fn cleanup_enabled_with(on_real_roots: bool, scope: PermitScope) -> bool {
    match scope {
        PermitScope::Sandbox => true,
        PermitScope::RealRoots => on_real_roots,
    }
}

/// The rows of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlaceId {
    MacCaches,
    MacHttpStorages,
    MacWebKit,
    MacLogs,
    MacPreferences,
    MacSavedState,
    MacContainers,
    MacApplicationSupport,
    FlatpakAppData,
    /// Windows: the install folder that stayed behind, below `AppData\Local\Programs`.
    WinInstallFolder,
    /// Windows: a folder in `AppData\Roaming` named like the application or its publisher.
    WinRoamingAppData,
    /// Windows: a folder in `AppData\Local` named like the application or its publisher.
    WinLocalAppData,
}

impl PlaceId {
    pub const ALL: [PlaceId; 12] = [
        PlaceId::MacCaches,
        PlaceId::MacHttpStorages,
        PlaceId::MacWebKit,
        PlaceId::MacLogs,
        PlaceId::MacPreferences,
        PlaceId::MacSavedState,
        PlaceId::MacContainers,
        PlaceId::MacApplicationSupport,
        PlaceId::FlatpakAppData,
        PlaceId::WinInstallFolder,
        PlaceId::WinRoamingAppData,
        PlaceId::WinLocalAppData,
    ];
}

/// How the entry's name is made from the identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameForm {
    /// The identifier itself.
    Id,
    /// The identifier followed by a fixed ending, for example `.plist`.
    IdWithSuffix(&'static str),
    /// Not made from the identifier at all: the path below the row's folder that the adapter
    /// recorded for the application before it was uninstalled. It can be more than one name
    /// deep. Only the adapter's record makes a hit, and the record is the proof.
    Recorded,
    /// The application's name or its publisher's name, compared without letter case. Never
    /// proof: such an entry is shown and cannot be chosen.
    AppOrPublisher,
}

impl NameForm {
    /// Whether a hit of this form can prove ownership at all.
    pub const fn can_prove(self) -> bool {
        match self {
            NameForm::Id | NameForm::IdWithSuffix(_) | NameForm::Recorded => true,
            NameForm::AppOrPublisher => false,
        }
    }
}

/// One row: where to look, for which applications, and what a hit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExactIdPlace {
    pub id: PlaceId,
    pub platform: Platform,
    pub sources: &'static [InstallSource],
    /// The folder to look in, below the user's home folder.
    pub base: &'static [&'static str],
    pub name: NameForm,
    pub kind: ObjectKind,
    pub category: Category,
}

impl ExactIdPlace {
    /// The one name that is an exact hit for `id` in this place.
    ///
    /// Only for the rows that are named after the identifier. The two other forms have no
    /// such name: a scan gets theirs from the adapter. For them this answers the identifier,
    /// which no scan uses.
    pub fn expected_name(&self, id: &AppId) -> String {
        match self.name {
            NameForm::Id | NameForm::Recorded | NameForm::AppOrPublisher => id.as_str().to_owned(),
            NameForm::IdWithSuffix(suffix) => format!("{}{suffix}", id.as_str()),
        }
    }
}

const MAC: &[InstallSource] = &[InstallSource::AppBundle];
const FLATPAK: &[InstallSource] = &[InstallSource::Flatpak];

const fn mac(
    id: PlaceId,
    folder: &'static [&'static str],
    name: NameForm,
    kind: ObjectKind,
    category: Category,
) -> ExactIdPlace {
    ExactIdPlace {
        id,
        platform: Platform::Macos,
        sources: MAC,
        base: folder,
        name,
        kind,
        category,
    }
}

static MAC_PLACES: [ExactIdPlace; 8] = [
    mac(
        PlaceId::MacCaches,
        &["Library", "Caches"],
        NameForm::Id,
        ObjectKind::Directory,
        Category::Cache,
    ),
    mac(
        PlaceId::MacHttpStorages,
        &["Library", "HTTPStorages"],
        NameForm::Id,
        ObjectKind::Directory,
        Category::Cache,
    ),
    mac(
        PlaceId::MacWebKit,
        &["Library", "WebKit"],
        NameForm::Id,
        ObjectKind::Directory,
        Category::Data,
    ),
    mac(
        PlaceId::MacLogs,
        &["Library", "Logs"],
        NameForm::Id,
        ObjectKind::Directory,
        Category::Logs,
    ),
    mac(
        PlaceId::MacPreferences,
        &["Library", "Preferences"],
        NameForm::IdWithSuffix(".plist"),
        ObjectKind::File,
        Category::Settings,
    ),
    mac(
        PlaceId::MacSavedState,
        &["Library", "Saved Application State"],
        NameForm::IdWithSuffix(".savedState"),
        ObjectKind::Directory,
        Category::Settings,
    ),
    mac(
        PlaceId::MacContainers,
        &["Library", "Containers"],
        NameForm::Id,
        ObjectKind::Directory,
        Category::Data,
    ),
    mac(
        PlaceId::MacApplicationSupport,
        &["Library", "Application Support"],
        NameForm::Id,
        ObjectKind::Directory,
        Category::Data,
    ),
];

static LINUX_PLACES: [ExactIdPlace; 1] = [ExactIdPlace {
    id: PlaceId::FlatpakAppData,
    platform: Platform::Linux,
    sources: FLATPAK,
    base: &[".var", "app"],
    name: NameForm::Id,
    kind: ObjectKind::Directory,
    category: Category::Data,
}];

const WINDOWS: &[InstallSource] = &[InstallSource::UninstallEntry, InstallSource::Msi];

const fn windows(id: PlaceId, folder: &'static [&'static str], name: NameForm) -> ExactIdPlace {
    ExactIdPlace {
        id,
        platform: Platform::Windows,
        sources: WINDOWS,
        base: folder,
        name,
        kind: ObjectKind::Directory,
        // Program files and whatever the application wrote next to them. Never a cache, so
        // never selected from the start.
        category: Category::Data,
    }
}

static WINDOWS_PLACES: [ExactIdPlace; 3] = [
    windows(
        PlaceId::WinInstallFolder,
        &["AppData", "Local", "Programs"],
        NameForm::Recorded,
    ),
    windows(
        PlaceId::WinRoamingAppData,
        &["AppData", "Roaming"],
        NameForm::AppOrPublisher,
    ),
    windows(
        PlaceId::WinLocalAppData,
        &["AppData", "Local"],
        NameForm::AppOrPublisher,
    ),
];

/// The places of one system.
pub fn places(platform: Platform) -> &'static [ExactIdPlace] {
    match platform {
        Platform::Macos => &MAC_PLACES,
        Platform::Linux => &LINUX_PLACES,
        Platform::Windows => &WINDOWS_PLACES,
    }
}

/// The row with this ID.
pub fn place(id: PlaceId) -> &'static ExactIdPlace {
    match id {
        PlaceId::MacCaches => &MAC_PLACES[0],
        PlaceId::MacHttpStorages => &MAC_PLACES[1],
        PlaceId::MacWebKit => &MAC_PLACES[2],
        PlaceId::MacLogs => &MAC_PLACES[3],
        PlaceId::MacPreferences => &MAC_PLACES[4],
        PlaceId::MacSavedState => &MAC_PLACES[5],
        PlaceId::MacContainers => &MAC_PLACES[6],
        PlaceId::MacApplicationSupport => &MAC_PLACES[7],
        PlaceId::FlatpakAppData => &LINUX_PLACES[0],
        PlaceId::WinInstallFolder => &WINDOWS_PLACES[0],
        PlaceId::WinRoamingAppData => &WINDOWS_PLACES[1],
        PlaceId::WinLocalAppData => &WINDOWS_PLACES[2],
    }
}

/// How an entry's name relates to the names an application is known by (its own name and its
/// publisher's). Equal without letter case is `CaseOnly`, which is never proof. Anything else
/// is no candidate. For the rows of the form [`NameForm::AppOrPublisher`].
pub fn match_known_names(names: &[String], entry_name: &str) -> NameMatch {
    let entry = entry_name.to_lowercase();
    if names.iter().any(|name| name.to_lowercase() == entry) {
        NameMatch::CaseOnly
    } else {
        NameMatch::None
    }
}

/// Whether a name of an application or a publisher is worth looking for: at least three
/// characters after trimming, and not a name every Windows has in these folders.
pub fn known_name_is_usable(name: &str) -> bool {
    const COMMON: [&str; 8] = [
        "microsoft",
        "windows",
        "packages",
        "programs",
        "temp",
        "google",
        "apple",
        "common files",
    ];
    let name = name.trim().to_lowercase();
    name.chars().count() >= 3 && !COMMON.contains(&name.as_str())
}

/// Why a folder that stayed behind is only named and can never be chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutsideReason {
    /// It lies in a folder for all users (`Program Files`). Changing it needs administrator
    /// rights, and SpiderCleaner never asks for them.
    NeedsAdministrator,
    /// It lies outside the places SpiderCleaner looks at.
    OtherLocation,
}

/// A folder an uninstalled application named as its own that is still there and lies outside
/// the folders SpiderCleaner works in. It is told to the person and nothing else: it has no
/// candidate, no plan and no move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutsideLeftover {
    /// The path as the system writes it. For showing only.
    pub display_path: String,
    pub reason: OutsideReason,
}

/// Whether an identifier is specific enough for the rule: at least three parts separated by dots,
/// none empty, each made only of ASCII letters, digits, `-` and `_`.
///
/// This is what a bundle identifier and a Flatpak application ID look like. A short or unusual
/// name such as `notes` or `Example Notes 2` never gives proof by name.
pub fn id_qualifies(id: &AppId) -> bool {
    let mut parts = 0;
    for part in id.as_str().split('.') {
        let ok = !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !ok {
            return false;
        }
        parts += 1;
    }
    parts >= 3
}

/// How an entry's name relates to the name expected for `id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NameMatch {
    /// Byte for byte the expected name.
    Exact,
    /// Equal only when letter case is ignored.
    CaseOnly,
    /// The identifier followed by `.`, `-`, `_` or a space and more text.
    Extended,
    /// Not a candidate.
    None,
}

pub fn match_name(place: &ExactIdPlace, id: &AppId, entry_name: &str) -> NameMatch {
    let expected = place.expected_name(id);
    if entry_name == expected {
        return NameMatch::Exact;
    }
    let entry = entry_name.to_lowercase();
    if entry == expected.to_lowercase() {
        return NameMatch::CaseOnly;
    }
    if let Some(rest) = entry.strip_prefix(&id.as_str().to_lowercase()) {
        let mut rest = rest.chars();
        let separated = matches!(rest.next(), Some('.' | '-' | '_' | ' '));
        if separated && rest.next().is_some() {
            return NameMatch::Extended;
        }
    }
    NameMatch::None
}

/// An installed identifier that speaks against the removed one owning its folders alone: one
/// that equals it, or that starts with it. Compared in lower case, as plain text, so
/// `com.example.notes` is blocked by `com.example.notesync` and by `com.example.notes.helper`.
///
/// `installed` must come from a complete inventory taken after the uninstall.
pub fn other_owner(removed: &AppId, installed: &[AppId]) -> Option<AppId> {
    let removed = removed.as_str().to_lowercase();
    installed
        .iter()
        .find(|other| other.as_str().to_lowercase().starts_with(&removed))
        .cloned()
}

/// Builds the evidence for one entry found in `place`.
///
/// - `name` is the result of [`match_name`] for the entry.
/// - `inspected` is whether the caller could read everything it must: the entry itself, and
///   that it is of the kind the row names. The caller passes `false` for an entry of another
///   kind. (`Candidate::selectable` checks the kind again.)
/// - `extra` are contradictions the caller found on disk, such as a link or the recovery folder.
///
/// Proof is authoritative only for an exact name, an identifier that qualifies, and a row made
/// for this application's system and source. A similar name gives supporting signs at most.
/// Another installed owner is added as a contradiction here, from the removal itself.
pub fn evidence_for(
    place: &ExactIdPlace,
    removal: &VerifiedRemoval,
    name: NameMatch,
    inspected: bool,
    extra: &[Contradiction],
) -> Evidence {
    let key = removal.key();
    let row_applies =
        place.sources.contains(&key.source) && key.source.platform() == place.platform;
    // What makes an exact hit proof: for a row named after the identifier, an identifier that
    // is specific enough. For a recorded path, the record itself: the caller passes `Exact`
    // only for the path the adapter recorded. For a name of the application, nothing.
    let proven = match place.name {
        NameForm::Id | NameForm::IdWithSuffix(_) => id_qualifies(&key.id),
        NameForm::Recorded => true,
        NameForm::AppOrPublisher => false,
    };
    let identity = match name {
        _ if !row_applies => IdentityProof::None,
        NameMatch::Exact if proven => IdentityProof::Authoritative,
        NameMatch::Exact | NameMatch::CaseOnly | NameMatch::Extended => IdentityProof::Supporting,
        NameMatch::None => IdentityProof::None,
    };
    let mut contradictions: Vec<Contradiction> = Vec::new();
    let other = other_owner(&key.id, removal.installed_ids()).map(|_| Contradiction::OtherOwner);
    for c in extra.iter().copied().chain(other) {
        if !contradictions.contains(&c) {
            contradictions.push(c);
        }
    }
    Evidence {
        inspection_complete: inspected,
        identity,
        root: place.category.root_kind(),
        contradictions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_decides_for_real_roots_only() {
        // Both values of the switch, both kinds of permit.
        assert!(cleanup_enabled_with(true, PermitScope::RealRoots));
        assert!(!cleanup_enabled_with(false, PermitScope::RealRoots));
        assert!(cleanup_enabled_with(true, PermitScope::Sandbox));
        assert!(cleanup_enabled_with(false, PermitScope::Sandbox));
        // What this build does: the switch as it is written above.
        assert_eq!(
            cleanup_enabled(PermitScope::RealRoots),
            EXACT_ID_CLEANUP_ON_REAL_ROOTS
        );
        assert!(cleanup_enabled(PermitScope::Sandbox));
    }
    use crate::app::{AppKey, AppRecord, Inventory, NativeOutcome};
    use crate::classify::{Classification, RootKind, classify};
    use crate::platform::Scope;
    use crate::removal::verify_removal;
    use std::collections::HashSet;

    fn id(text: &str) -> AppId {
        AppId::new(text).unwrap()
    }

    fn removal_of(source: InstallSource, removed: &str, installed: &[&str]) -> VerifiedRemoval {
        let key = |text: &str| AppKey {
            source,
            scope: Scope::CurrentUser,
            id: id(text),
        };
        let after = Inventory {
            generation: 2,
            taken_at_ms: 0,
            complete: true,
            apps: installed
                .iter()
                .map(|i| AppRecord {
                    key: key(i),
                    name: (*i).into(),
                    version: None,
                    publisher: None,
                    blockers: vec![],
                    installed_for: None,
                    installed: None,
                })
                .collect(),
        };
        verify_removal(&key(removed), &NativeOutcome::Succeeded, &after, 0).unwrap()
    }

    fn removal(installed: &[&str]) -> VerifiedRemoval {
        removal_of(InstallSource::AppBundle, "com.example.notes", installed)
    }

    #[test]
    fn the_table_is_the_decided_list() {
        let expected: [(PlaceId, &str, &str, ObjectKind, Category); 9] = [
            (
                PlaceId::MacCaches,
                "Library/Caches",
                "",
                ObjectKind::Directory,
                Category::Cache,
            ),
            (
                PlaceId::MacHttpStorages,
                "Library/HTTPStorages",
                "",
                ObjectKind::Directory,
                Category::Cache,
            ),
            (
                PlaceId::MacWebKit,
                "Library/WebKit",
                "",
                ObjectKind::Directory,
                Category::Data,
            ),
            (
                PlaceId::MacLogs,
                "Library/Logs",
                "",
                ObjectKind::Directory,
                Category::Logs,
            ),
            (
                PlaceId::MacPreferences,
                "Library/Preferences",
                ".plist",
                ObjectKind::File,
                Category::Settings,
            ),
            (
                PlaceId::MacSavedState,
                "Library/Saved Application State",
                ".savedState",
                ObjectKind::Directory,
                Category::Settings,
            ),
            (
                PlaceId::MacContainers,
                "Library/Containers",
                "",
                ObjectKind::Directory,
                Category::Data,
            ),
            (
                PlaceId::MacApplicationSupport,
                "Library/Application Support",
                "",
                ObjectKind::Directory,
                Category::Data,
            ),
            (
                PlaceId::FlatpakAppData,
                ".var/app",
                "",
                ObjectKind::Directory,
                Category::Data,
            ),
        ];
        for (place_id, base, form) in [
            (
                PlaceId::WinInstallFolder,
                "AppData/Local/Programs",
                NameForm::Recorded,
            ),
            (
                PlaceId::WinRoamingAppData,
                "AppData/Roaming",
                NameForm::AppOrPublisher,
            ),
            (
                PlaceId::WinLocalAppData,
                "AppData/Local",
                NameForm::AppOrPublisher,
            ),
        ] {
            let row = place(place_id);
            assert_eq!(row.id, place_id);
            assert_eq!(row.platform, Platform::Windows);
            assert_eq!(row.base.join("/"), base);
            assert_eq!(row.name, form);
            assert_eq!(row.kind, ObjectKind::Directory);
            // Never a cache: nothing on Windows starts out selected.
            assert_eq!(row.category, Category::Data);
            assert_eq!(
                row.sources,
                [InstallSource::UninstallEntry, InstallSource::Msi]
            );
        }
        for (place_id, base, suffix, kind, category) in expected {
            let row = place(place_id);
            assert_eq!(row.id, place_id);
            assert_eq!(row.base.join("/"), base);
            let form = if suffix.is_empty() {
                NameForm::Id
            } else {
                NameForm::IdWithSuffix(suffix)
            };
            assert_eq!(row.name, form, "{place_id:?}");
            assert_eq!(row.kind, kind, "{place_id:?}");
            assert_eq!(row.category, category, "{place_id:?}");
        }
    }

    #[test]
    fn the_table_has_no_duplicate_and_every_row_is_reachable() {
        let mut ids = HashSet::new();
        let mut folders = HashSet::new();
        let mut rows = 0;
        for platform in Platform::ALL {
            for row in places(platform) {
                rows += 1;
                assert_eq!(row.platform, platform);
                assert!(ids.insert(row.id), "{:?} twice", row.id);
                assert!(folders.insert((platform, row.base)), "{:?} twice", row.base);
                assert_eq!(place(row.id), row);
                assert!(!row.sources.is_empty());
                for source in row.sources {
                    assert_eq!(source.platform(), platform);
                }
                // The folder is a valid path below home, and never home itself.
                assert!(!row.base.is_empty());
                assert!(crate::RelPath::new(row.base.iter().copied()).is_ok());
            }
        }
        assert_eq!(rows, PlaceId::ALL.len());
        assert_eq!(places(Platform::Macos).len(), 8);
        assert_eq!(places(Platform::Linux).len(), 1);
        assert_eq!(places(Platform::Windows).len(), 3);
        // Only one row of Windows can prove anything, and no row there is for MSIX.
        let proving: Vec<PlaceId> = places(Platform::Windows)
            .iter()
            .filter(|row| row.name.can_prove())
            .map(|row| row.id)
            .collect();
        assert_eq!(proving, [PlaceId::WinInstallFolder]);
        for row in places(Platform::Windows) {
            assert!(!row.sources.contains(&InstallSource::Msix));
        }
        let all: HashSet<PlaceId> = PlaceId::ALL.into_iter().collect();
        assert_eq!(all, ids);
    }

    #[test]
    fn a_recorded_install_folder_is_proof_whatever_the_identifier_looks_like() {
        let row = place(PlaceId::WinInstallFolder);
        for key_name in [
            "LumavaneNotes",
            "{7B1F4C2E-52A9-4D7C-9E61-0C3A5D8F2B14}",
            "a",
        ] {
            for source in [InstallSource::UninstallEntry, InstallSource::Msi] {
                let r = removal_of(source, key_name, &["Other"]);
                let e = evidence_for(row, &r, NameMatch::Exact, true, &[]);
                assert_eq!(e.identity, IdentityProof::Authoritative, "{key_name}");
                assert_eq!(classify(&e), Classification::VerifiedAppData);
            }
        }
        let r = removal_of(InstallSource::UninstallEntry, "LumavaneNotes", &[]);
        // Not inspected, another owner, a link: never selectable.
        let e = evidence_for(row, &r, NameMatch::Exact, false, &[]);
        assert!(!classify(&e).selectable());
        for against in [Contradiction::OtherOwner, Contradiction::LinkOrMount] {
            let e = evidence_for(row, &r, NameMatch::Exact, true, &[against]);
            assert_eq!(classify(&e), Classification::Protected);
        }
        // An installed entry whose key name starts with the removed one counts as an owner.
        let helper = removal_of(
            InstallSource::UninstallEntry,
            "LumavaneNotes",
            &["LumavaneNotesHelper"],
        );
        let e = evidence_for(row, &helper, NameMatch::Exact, true, &[]);
        assert_eq!(classify(&e), Classification::Protected);
        // The row is for entries of the registry only.
        for source in [InstallSource::Msix, InstallSource::AppBundle] {
            let r = removal_of(source, "LumavaneNotes", &[]);
            let e = evidence_for(row, &r, NameMatch::Exact, true, &[]);
            assert_eq!(e.identity, IdentityProof::None, "{source:?}");
        }
    }

    #[test]
    fn a_folder_named_like_the_application_is_never_proof() {
        let names = vec!["Lumavane Notes".to_owned(), "Lumavane Labs".to_owned()];
        for (entry, expected) in [
            ("Lumavane Notes", NameMatch::CaseOnly),
            ("lumavane notes", NameMatch::CaseOnly),
            ("LUMAVANE LABS", NameMatch::CaseOnly),
            ("Lumavane", NameMatch::None),
            ("Lumavane Notes 2", NameMatch::None),
            ("", NameMatch::None),
        ] {
            assert_eq!(match_known_names(&names, entry), expected, "{entry:?}");
        }
        assert_eq!(match_known_names(&[], "Lumavane Notes"), NameMatch::None);
        let r = removal_of(InstallSource::UninstallEntry, "LumavaneNotes", &[]);
        for row in [
            place(PlaceId::WinRoamingAppData),
            place(PlaceId::WinLocalAppData),
        ] {
            assert!(!row.name.can_prove());
            // Whatever the caller says about the name, it never becomes proof.
            for name in [NameMatch::Exact, NameMatch::CaseOnly, NameMatch::Extended] {
                let e = evidence_for(row, &r, name, true, &[]);
                assert_eq!(e.identity, IdentityProof::Supporting);
                assert_eq!(classify(&e), Classification::Uncertain);
                assert!(!classify(&e).selectable());
            }
        }
    }

    #[test]
    fn names_every_windows_has_are_not_looked_for() {
        for usable in ["Lumavane Notes", "Lumavane Labs", "abc"] {
            assert!(known_name_is_usable(usable), "{usable}");
        }
        for not in [
            "",
            "  ",
            "ab",
            "Microsoft",
            "WINDOWS",
            " Temp ",
            "Programs",
            "Packages",
        ] {
            assert!(!known_name_is_usable(not), "{not:?}");
        }
    }

    #[test]
    fn an_identifier_needs_three_plain_parts() {
        for good in [
            "com.example.notes",
            "org.gnome.Maps",
            "io.github.some-one.App_2",
            "a.b.c.d",
        ] {
            assert!(id_qualifies(&id(good)), "{good}");
        }
        for bad in [
            "notes",
            "com.example",
            "com..notes",
            ".com.example",
            "com.example.",
            "Example Notes 2",
            "com.example.my notes",
            "com.example.nötes",
            "com.example.a/b",
            "{1B2C3D4E-0000-4000-8000-123456789ABC}",
            "com.example.*",
        ] {
            assert!(!id_qualifies(&id(bad)), "{bad}");
        }
    }

    #[test]
    fn name_matching_in_a_plain_place() {
        let caches = place(PlaceId::MacCaches);
        let app = id("com.example.notes");
        let cases = [
            ("com.example.notes", NameMatch::Exact),
            ("com.example.Notes", NameMatch::CaseOnly),
            ("COM.EXAMPLE.NOTES", NameMatch::CaseOnly),
            ("com.example.notes.helper", NameMatch::Extended),
            ("com.example.notes-beta", NameMatch::Extended),
            ("com.example.notes_old", NameMatch::Extended),
            ("com.example.notes 2", NameMatch::Extended),
            ("com.example.Notes.Helper", NameMatch::Extended),
            ("com.example.notes.plist", NameMatch::Extended),
            ("com.example.notesync", NameMatch::None),
            ("com.example.notes.", NameMatch::None),
            ("com.example.note", NameMatch::None),
            ("com.example", NameMatch::None),
            ("xcom.example.notes", NameMatch::None),
            ("", NameMatch::None),
        ];
        for (entry, expected) in cases {
            assert_eq!(match_name(caches, &app, entry), expected, "{entry:?}");
        }
    }

    #[test]
    fn name_matching_in_a_place_with_an_ending() {
        let prefs = place(PlaceId::MacPreferences);
        let app = id("com.example.notes");
        let cases = [
            ("com.example.notes.plist", NameMatch::Exact),
            ("com.example.notes.PLIST", NameMatch::CaseOnly),
            ("com.example.Notes.plist", NameMatch::CaseOnly),
            ("com.example.notes.helper.plist", NameMatch::Extended),
            ("com.example.notes.plist.lockfile", NameMatch::Extended),
            // The bare identifier is not the expected name here.
            ("com.example.notes", NameMatch::None),
            ("com.example.notesync.plist", NameMatch::None),
        ];
        for (entry, expected) in cases {
            assert_eq!(match_name(prefs, &app, entry), expected, "{entry:?}");
        }
        let state = place(PlaceId::MacSavedState);
        assert_eq!(
            match_name(state, &app, "com.example.notes.savedState"),
            NameMatch::Exact
        );
        assert_eq!(
            match_name(state, &app, "com.example.notes.savedstate"),
            NameMatch::CaseOnly
        );
    }

    #[test]
    fn another_owner_is_an_equal_or_longer_identifier() {
        let removed = id("com.example.notes");
        let hit = |installed: &[&str]| {
            let list: Vec<AppId> = installed.iter().map(|i| id(i)).collect();
            other_owner(&removed, &list).map(|o| o.to_string())
        };
        assert_eq!(hit(&[]), None);
        assert_eq!(hit(&["com.example.mail", "org.other.app"]), None);
        // equal, also from another source or in another letter case
        assert_eq!(
            hit(&["com.example.notes"]),
            Some("com.example.notes".into())
        );
        assert_eq!(
            hit(&["Com.Example.Notes"]),
            Some("Com.Example.Notes".into())
        );
        // prefix: a helper, and a plain text prefix without a dot
        assert_eq!(
            hit(&["a.b.c", "com.example.notes.helper"]),
            Some("com.example.notes.helper".into())
        );
        assert_eq!(
            hit(&["com.example.notesync"]),
            Some("com.example.notesync".into())
        );
        assert_eq!(
            hit(&["COM.EXAMPLE.NOTES.HELPER"]),
            Some("COM.EXAMPLE.NOTES.HELPER".into())
        );
        // A shorter identifier does not block: the rule is one way.
        assert_eq!(hit(&["com.example"]), None);
        assert_eq!(hit(&["com.example.note"]), None);
    }

    #[test]
    fn an_exact_name_with_nothing_against_it_is_verified() {
        for row in places(Platform::Macos) {
            let e = evidence_for(
                row,
                &removal(&["org.other.app"]),
                NameMatch::Exact,
                true,
                &[],
            );
            assert_eq!(e.identity, IdentityProof::Authoritative);
            assert!(e.contradictions.is_empty());
            let class = classify(&e);
            let expected = match row.category {
                Category::Cache | Category::Logs => Classification::VerifiedTransient,
                Category::Settings | Category::Data => Classification::VerifiedAppData,
            };
            assert_eq!(class, expected, "{:?}", row.id);
        }
        let flatpak = removal_of(InstallSource::Flatpak, "org.example.Notes", &[]);
        let e = evidence_for(
            place(PlaceId::FlatpakAppData),
            &flatpak,
            NameMatch::Exact,
            true,
            &[],
        );
        assert_eq!(classify(&e), Classification::VerifiedAppData);
        assert_eq!(e.root, RootKind::DedicatedAppData);
    }

    #[test]
    fn a_similar_name_is_shown_and_never_selectable() {
        let caches = place(PlaceId::MacCaches);
        for name in [NameMatch::CaseOnly, NameMatch::Extended] {
            let e = evidence_for(caches, &removal(&[]), name, true, &[]);
            assert_eq!(e.identity, IdentityProof::Supporting);
            assert_eq!(classify(&e), Classification::Uncertain);
        }
        let e = evidence_for(caches, &removal(&[]), NameMatch::None, true, &[]);
        assert_eq!(classify(&e), Classification::Unknown);
    }

    #[test]
    fn another_installed_owner_protects_the_folder() {
        let caches = place(PlaceId::MacCaches);
        for installed in [
            "com.example.notes.helper",
            "com.example.notesync",
            "COM.example.NOTES",
        ] {
            let e = evidence_for(caches, &removal(&[installed]), NameMatch::Exact, true, &[]);
            assert_eq!(e.contradictions, [Contradiction::OtherOwner], "{installed}");
            assert_eq!(classify(&e), Classification::Protected);
        }
    }

    #[test]
    fn contradictions_from_the_caller_are_kept_once() {
        let caches = place(PlaceId::MacCaches);
        let extra = [
            Contradiction::LinkOrMount,
            Contradiction::OtherOwner,
            Contradiction::LinkOrMount,
        ];
        let e = evidence_for(
            caches,
            &removal(&["com.example.notes.x"]),
            NameMatch::Exact,
            true,
            &extra,
        );
        assert_eq!(
            e.contradictions,
            [Contradiction::LinkOrMount, Contradiction::OtherOwner]
        );
        let e = evidence_for(
            caches,
            &removal(&[]),
            NameMatch::Exact,
            true,
            &[Contradiction::ProtectedLocation],
        );
        assert_eq!(classify(&e), Classification::Protected);
    }

    #[test]
    fn an_entry_that_was_not_inspected_is_unknown() {
        let e = evidence_for(
            place(PlaceId::MacCaches),
            &removal(&[]),
            NameMatch::Exact,
            false,
            &[],
        );
        assert_eq!(classify(&e), Classification::Unknown);
    }

    #[test]
    fn an_identifier_that_does_not_qualify_gives_no_proof() {
        for short in ["notes", "com.example", "Example Notes 2"] {
            let r = removal_of(InstallSource::AppBundle, short, &[]);
            let e = evidence_for(place(PlaceId::MacCaches), &r, NameMatch::Exact, true, &[]);
            assert_eq!(e.identity, IdentityProof::Supporting, "{short}");
            assert_eq!(classify(&e), Classification::Uncertain);
        }
    }

    #[test]
    fn a_row_does_not_apply_to_another_source_or_system() {
        // A Homebrew or pkg application gets nothing from the bundle rows.
        for source in [
            InstallSource::Homebrew,
            InstallSource::PkgReceipt,
            InstallSource::Flatpak,
            InstallSource::Deb,
        ] {
            let r = removal_of(source, "com.example.notes", &[]);
            let e = evidence_for(place(PlaceId::MacCaches), &r, NameMatch::Exact, true, &[]);
            assert_eq!(e.identity, IdentityProof::None, "{source:?}");
            assert!(!classify(&e).selectable());
        }
        let bundle = removal(&[]);
        let e = evidence_for(
            place(PlaceId::FlatpakAppData),
            &bundle,
            NameMatch::Exact,
            true,
            &[],
        );
        assert_eq!(e.identity, IdentityProof::None);
    }
}
