//! One leftover as the review shows it, and why an object may be skipped.

use crate::app::AppKey;
use crate::classify::{Classification, Evidence, RootKind, classify};
use crate::exact_id::{self, PlaceId};
use crate::identity::{FileIdentity, Fingerprint, ObjectKind};
use crate::ids::{CandidateId, ScanId};
use crate::path::RelPath;
use serde::{Deserialize, Serialize};

/// What a leftover holds. Only a cache may start out selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    Cache,
    Logs,
    Settings,
    Data,
}

impl Category {
    pub const ALL: [Category; 4] = [
        Category::Cache,
        Category::Logs,
        Category::Settings,
        Category::Data,
    ];

    /// The kind of dedicated folder this category stands for in the classification table.
    pub const fn root_kind(self) -> RootKind {
        match self {
            Category::Cache | Category::Logs => RootKind::DedicatedTransient,
            Category::Settings | Category::Data => RootKind::DedicatedAppData,
        }
    }
}

/// Why one object was left where it is. A skip is never an error of the whole job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SkipReason {
    Missing,
    /// The object is not what was reviewed any more.
    Stale,
    IsSymlink,
    SymlinkInPath,
    /// It lies on another volume than the recovery folder. Nothing is copied.
    CrossVolume,
    /// A mount point lies inside it.
    CrossesMount,
    DestinationExists,
    ParentMissing,
    HardLinked,
    UnsupportedKind,
    TooLarge,
    InsideRecovery,
    PermissionDenied,
    Unsupported,
    /// Windows: a program is running from a file of it, or another program holds one of its
    /// files, or that could not be found out. Nothing was moved or removed.
    InUse,
    ChangedDuringMove,
    Interrupted,
    Cancelled,
}

/// One entry of the review.
///
/// It can be written as JSON for the interface and cannot be read back: what the interface
/// sends is a [`CandidateId`], never a candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: CandidateId,
    /// The row of the exact-identifier table that found it.
    pub place: Option<PlaceId>,
    pub path: RelPath,
    pub kind: ObjectKind,
    pub category: Category,
    pub evidence: Evidence,
    pub class: Classification,
    pub fingerprint: Option<Fingerprint>,
    pub blocked: Option<SkipReason>,
}

impl Candidate {
    /// Whether the user may choose it. Every condition must hold. The fields are public, so this
    /// does not trust them: it asks the rules again.
    ///
    /// This is about the class, the kind and the fingerprint. It does not know where the
    /// application's places are, so it cannot say that `path` is one of them. The engine checks
    /// that when it plans and again right before it moves anything, and it plans only from a
    /// scan it made and kept itself.
    ///
    /// - the class is a verified one, and it is the class the evidence really gives;
    /// - it was found by a row of the exact-identifier table, and its kind and category are the
    ///   ones of that row (no other source of proof exists yet);
    /// - it is a file or a folder, never a link or a special file;
    /// - it was fingerprinted, as that same kind and with a tree summary for a folder;
    /// - nothing blocks it, and it is not the root itself.
    pub fn selectable(&self) -> bool {
        if !self.class.selectable() || classify(&self.evidence) != self.class {
            return false;
        }
        let Some(place) = self.place.map(exact_id::place) else {
            return false;
        };
        // A row whose hits are names of the application can never be chosen from.
        if !place.name.can_prove() {
            return false;
        }
        if place.kind != self.kind
            || place.category != self.category
            || place.category.root_kind() != self.evidence.root
        {
            return false;
        }
        if !matches!(self.kind, ObjectKind::File | ObjectKind::Directory) {
            return false;
        }
        let Some(fingerprint) = &self.fingerprint else {
            return false;
        };
        if fingerprint.kind != self.kind
            || (self.kind == ObjectKind::Directory && fingerprint.tree.is_none())
        {
            return false;
        }
        self.blocked.is_none() && !self.path.is_root()
    }

    /// Whether it starts out selected: a selectable, verified cache and nothing else.
    pub fn preselected(&self) -> bool {
        self.selectable() && self.class.preselected(self.category, true)
    }
}

/// What one scan found for one removed application.
///
/// The engine keeps every scan it made and plans a cleanup from its own copy, named by
/// [`ScanId`]. A scan that comes from anywhere else is worth nothing, and it cannot be read
/// from JSON at all:
///
/// ```compile_fail
/// let _: spidercleaner_core::LeftoverScan = serde_json::from_str("{}").unwrap();
/// ```
///
/// ```compile_fail
/// let _: spidercleaner_core::Candidate = serde_json::from_str("{}").unwrap();
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverScan {
    pub id: ScanId,
    pub app: AppKey,
    pub taken_at_ms: u64,
    /// The root the paths are below.
    pub root: FileIdentity,
    pub candidates: Vec<Candidate>,
    /// The places of the table that are there and could not be read (no permission). What they
    /// hold is not known: a scan with an entry here never means "nothing was left".
    pub unreadable: Vec<PlaceId>,
}

impl LeftoverScan {
    pub fn find(&self, id: CandidateId) -> Option<&Candidate> {
        self.candidates.iter().find(|c| c.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::{Contradiction, IdentityProof};
    use crate::identity::TreeSummary;

    /// A verified folder found by `place`.
    fn verified(place: PlaceId) -> Candidate {
        let row = exact_id::place(place);
        let evidence = Evidence {
            inspection_complete: true,
            identity: IdentityProof::Authoritative,
            root: row.category.root_kind(),
            contradictions: vec![],
        };
        let tree = (row.kind == ObjectKind::Directory).then(|| TreeSummary {
            digest: "0".repeat(64),
            entries: 1,
            bytes: 1,
        });
        Candidate {
            id: CandidateId::from_u128(1),
            place: Some(place),
            path: RelPath::parse("home/x").unwrap(),
            kind: row.kind,
            category: row.category,
            class: classify(&evidence),
            evidence,
            fingerprint: Some(Fingerprint {
                identity: FileIdentity { dev: 1, ino: 2 },
                kind: row.kind,
                size: 0,
                mtime_ns: 0,
                tree,
            }),
            blocked: None,
        }
    }

    #[test]
    fn a_verified_candidate_of_every_place_is_selectable() {
        for place in PlaceId::ALL {
            // A row that only compares names of the application proves nothing, whatever
            // the candidate itself says.
            let proves = exact_id::place(place).name.can_prove();
            assert_eq!(verified(place).selectable(), proves, "{place:?}");
        }
    }

    #[test]
    fn only_cache_places_are_preselected() {
        for place in PlaceId::ALL {
            let c = verified(place);
            let is_cache = exact_id::place(place).category == Category::Cache;
            assert_eq!(c.preselected(), is_cache, "{place:?}");
        }
        // Logs are verified and transient, and still not preselected.
        let logs = verified(PlaceId::MacLogs);
        assert_eq!(logs.class, Classification::VerifiedTransient);
        assert!(!logs.preselected());
    }

    #[test]
    fn each_missing_condition_makes_it_unselectable() {
        type Change = (&'static str, fn(&mut Candidate));
        let changes: Vec<Change> = vec![
            ("no fingerprint", |c| c.fingerprint = None),
            ("blocked", |c| c.blocked = Some(SkipReason::CrossVolume)),
            ("no place", |c| c.place = None),
            ("root path", |c| c.path = RelPath::root()),
            ("class says more than the evidence", |c| {
                c.evidence.identity = IdentityProof::Supporting;
            }),
            ("contradiction with a stale class", |c| {
                c.evidence.contradictions.push(Contradiction::OtherOwner);
            }),
            ("incomplete inspection with a stale class", |c| {
                c.evidence.inspection_complete = false;
            }),
            ("kind differs from the table", |c| c.kind = ObjectKind::File),
            ("a link", |c| {
                c.kind = ObjectKind::Symlink;
                if let Some(f) = c.fingerprint.as_mut() {
                    f.kind = ObjectKind::Symlink;
                }
            }),
            ("category differs from the table", |c| {
                c.category = Category::Data
            }),
            ("fingerprint of another kind", |c| {
                if let Some(f) = c.fingerprint.as_mut() {
                    f.kind = ObjectKind::File;
                }
            }),
            ("folder without a tree summary", |c| {
                if let Some(f) = c.fingerprint.as_mut() {
                    f.tree = None;
                }
            }),
            ("another place with another category", |c| {
                c.place = Some(PlaceId::MacContainers)
            }),
        ];
        for (what, change) in changes {
            let mut c = verified(PlaceId::MacCaches);
            change(&mut c);
            assert!(!c.selectable(), "{what}");
            assert!(!c.preselected(), "{what}");
        }
    }

    #[test]
    fn classes_that_are_not_verified_are_never_selectable() {
        for (identity, contradictions, complete) in [
            (IdentityProof::Supporting, vec![], true),
            (IdentityProof::Weak, vec![], true),
            (IdentityProof::None, vec![], true),
            (
                IdentityProof::Authoritative,
                vec![Contradiction::LinkOrMount],
                true,
            ),
            (IdentityProof::Authoritative, vec![], false),
        ] {
            let mut c = verified(PlaceId::MacCaches);
            c.evidence.identity = identity;
            c.evidence.contradictions = contradictions;
            c.evidence.inspection_complete = complete;
            c.class = classify(&c.evidence);
            assert!(!c.class.selectable());
            assert!(!c.selectable(), "{c:?}");
            assert!(!c.preselected(), "{c:?}");
        }
    }

    #[test]
    fn names_in_json_are_stable() {
        assert_eq!(
            serde_json::to_string(&Category::Cache).unwrap(),
            "\"cache\""
        );
        assert_eq!(serde_json::to_string(&Category::Logs).unwrap(), "\"logs\"");
        assert_eq!(
            serde_json::to_string(&SkipReason::ChangedDuringMove).unwrap(),
            "\"changed-during-move\""
        );
        assert_eq!(
            serde_json::to_string(&SkipReason::IsSymlink).unwrap(),
            "\"is-symlink\""
        );
        let c = verified(PlaceId::MacCaches);
        let json = serde_json::to_string(&c).unwrap();
        assert!(json.starts_with(r#"{"id":"00000000000000000000000000000001","place":"mac-caches","path":["home","x"],"kind":"directory","category":"cache","#), "{json}");
    }

    #[test]
    fn a_scan_finds_its_candidates_by_id() {
        let scan = LeftoverScan {
            id: ScanId::from_u128(1),
            app: AppKey {
                source: crate::InstallSource::AppBundle,
                scope: crate::Scope::CurrentUser,
                id: crate::AppId::new("com.example.notes").unwrap(),
            },
            taken_at_ms: 0,
            root: FileIdentity { dev: 1, ino: 1 },
            candidates: vec![verified(PlaceId::MacCaches)],
            unreadable: vec![PlaceId::MacContainers],
        };
        // A place that could not be read is part of what a scan says.
        assert!(
            serde_json::to_string(&scan)
                .unwrap()
                .ends_with(r#""unreadable":["mac-containers"]}"#)
        );
        assert!(scan.find(CandidateId::from_u128(1)).is_some());
        assert!(scan.find(CandidateId::from_u128(2)).is_none());
    }
}
