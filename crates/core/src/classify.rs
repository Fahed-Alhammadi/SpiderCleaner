//! How a leftover candidate is classified.
//!
//! The rule is a fixed table, not a score. A high number of matching signals never turns into
//! permission: one contradiction blocks the candidate, and only authoritative proof of identity
//! together with a folder that belongs to that application alone makes it "verified".
//!
//! This module only decides from evidence it is given. The exact-identifier rule in
//! [`exact_id`](crate::exact_id) builds the evidence for the fixed list of places. Reading
//! package records and signatures is not built yet.

use crate::candidate::Category;
use serde::{Deserialize, Serialize};

/// The class of a leftover candidate. It decides what the user may do with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Classification {
    /// Must not be touched: something speaks against it, or it is in a protected place.
    Protected,
    /// Proven to belong to the application, and safe to lose: caches and logs.
    VerifiedTransient,
    /// Proven to belong to the application, but it is the user's settings or data.
    VerifiedAppData,
    /// There are signs that it belongs to the application, but no proof.
    Uncertain,
    /// Nothing reliable is known about it.
    Unknown,
}

impl Classification {
    /// Whether the user may choose this candidate for the recovery folder at all.
    pub const fn selectable(self) -> bool {
        matches!(
            self,
            Classification::VerifiedTransient | Classification::VerifiedAppData
        )
    }

    /// Whether the candidate starts out selected in the review. Only a verified cache does, and
    /// only when it can be restored. Logs, settings and data are never selected for the user.
    pub const fn preselected(self, category: Category, recovery_supported: bool) -> bool {
        matches!(self, Classification::VerifiedTransient)
            && matches!(category, Category::Cache)
            && recovery_supported
    }

    /// Whether choosing it needs the user's separate consent to lose data.
    pub const fn needs_data_loss_consent(self) -> bool {
        matches!(self, Classification::VerifiedAppData)
    }
}

/// How strongly the candidate is tied to the removed application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IdentityProof {
    /// Proof from the system itself: the package manager's owner record for this object, or the
    /// application's exact identifier and signer matched by a reviewed rule.
    Authoritative,
    /// Signs that fit but prove nothing alone: the install location, publisher, or an identifier
    /// in the path.
    Supporting,
    /// A similar name, a date or the same vendor.
    Weak,
    /// Nothing.
    None,
}

/// What kind of place the candidate is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RootKind {
    /// A cache or log folder that belongs to this application alone.
    DedicatedTransient,
    /// A settings or data folder that belongs to this application alone.
    DedicatedAppData,
    /// Any other place, or a place whose kind is not known.
    Other,
}

/// A fact that speaks against touching the candidate. One is enough to protect it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Contradiction {
    /// Another installed application or package also owns or uses it.
    OtherOwner,
    /// It is shared between applications: a group container or a shared runtime.
    SharedContainer,
    /// It lies in a place the system protects or that SpiderCleaner never changes.
    ProtectedLocation,
    /// It is not clear whether it belongs to the user or to the machine.
    AmbiguousScope,
    /// The path leads through a link or a mount point.
    LinkOrMount,
    /// It holds personal files or credentials.
    PersonalOrCredentialData,
    /// It is managed by the system or by an organisation's policy.
    Managed,
}

/// Everything the rule looks at for one candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    /// The candidate could be read, and every ownership question got an answer.
    pub inspection_complete: bool,
    pub identity: IdentityProof,
    pub root: RootKind,
    pub contradictions: Vec<Contradiction>,
}

/// Classifies one candidate. Pure: the same evidence always gives the same class.
///
/// The order matters and fails closed:
/// 1. Any contradiction protects the candidate, whatever else is known.
/// 2. A candidate that could not be inspected completely is unknown: a missing answer might
///    have been a contradiction.
/// 3. Authoritative proof and a dedicated folder make it verified.
/// 4. Authoritative proof elsewhere, or supporting signs, make it uncertain.
/// 5. Everything else is unknown.
pub fn classify(evidence: &Evidence) -> Classification {
    if !evidence.contradictions.is_empty() {
        return Classification::Protected;
    }
    if !evidence.inspection_complete {
        return Classification::Unknown;
    }
    match (evidence.identity, evidence.root) {
        (IdentityProof::Authoritative, RootKind::DedicatedTransient) => {
            Classification::VerifiedTransient
        }
        (IdentityProof::Authoritative, RootKind::DedicatedAppData) => {
            Classification::VerifiedAppData
        }
        (IdentityProof::Authoritative, RootKind::Other) | (IdentityProof::Supporting, _) => {
            Classification::Uncertain
        }
        (IdentityProof::Weak | IdentityProof::None, _) => Classification::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITIES: [IdentityProof; 4] = [
        IdentityProof::Authoritative,
        IdentityProof::Supporting,
        IdentityProof::Weak,
        IdentityProof::None,
    ];
    const ROOTS: [RootKind; 3] = [
        RootKind::DedicatedTransient,
        RootKind::DedicatedAppData,
        RootKind::Other,
    ];
    const CONTRADICTIONS: [Contradiction; 7] = [
        Contradiction::OtherOwner,
        Contradiction::SharedContainer,
        Contradiction::ProtectedLocation,
        Contradiction::AmbiguousScope,
        Contradiction::LinkOrMount,
        Contradiction::PersonalOrCredentialData,
        Contradiction::Managed,
    ];

    fn evidence(identity: IdentityProof, root: RootKind) -> Evidence {
        Evidence {
            inspection_complete: true,
            identity,
            root,
            contradictions: Vec::new(),
        }
    }

    #[test]
    fn the_decision_table() {
        use Classification::*;
        use IdentityProof::*;
        use RootKind::*;
        let table = [
            (Authoritative, DedicatedTransient, VerifiedTransient),
            (Authoritative, DedicatedAppData, VerifiedAppData),
            (Authoritative, Other, Uncertain),
            (Supporting, DedicatedTransient, Uncertain),
            (Supporting, DedicatedAppData, Uncertain),
            (Supporting, Other, Uncertain),
            (Weak, DedicatedTransient, Unknown),
            (Weak, DedicatedAppData, Unknown),
            (Weak, Other, Unknown),
            (None, DedicatedTransient, Unknown),
            (None, DedicatedAppData, Unknown),
            (None, Other, Unknown),
        ];
        assert_eq!(table.len(), IDENTITIES.len() * ROOTS.len());
        for (identity, root, expected) in table {
            assert_eq!(
                classify(&evidence(identity, root)),
                expected,
                "{identity:?} {root:?}"
            );
        }
    }

    #[test]
    fn one_contradiction_protects_whatever_else_is_known() {
        for contradiction in CONTRADICTIONS {
            for identity in IDENTITIES {
                for root in ROOTS {
                    for inspection_complete in [true, false] {
                        let e = Evidence {
                            inspection_complete,
                            identity,
                            root,
                            contradictions: vec![contradiction],
                        };
                        assert_eq!(classify(&e), Classification::Protected, "{e:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn an_incomplete_inspection_is_never_verified_or_uncertain() {
        for identity in IDENTITIES {
            for root in ROOTS {
                let e = Evidence {
                    inspection_complete: false,
                    ..evidence(identity, root)
                };
                assert_eq!(classify(&e), Classification::Unknown, "{e:?}");
            }
        }
    }

    #[test]
    fn verified_needs_authoritative_proof_and_a_dedicated_folder() {
        for identity in IDENTITIES {
            for root in ROOTS {
                let class = classify(&evidence(identity, root));
                let proven = identity == IdentityProof::Authoritative && root != RootKind::Other;
                assert_eq!(class.selectable(), proven, "{identity:?} {root:?}");
            }
        }
    }

    #[test]
    fn only_verified_classes_can_be_selected() {
        assert!(Classification::VerifiedTransient.selectable());
        assert!(Classification::VerifiedAppData.selectable());
        assert!(!Classification::Protected.selectable());
        assert!(!Classification::Uncertain.selectable());
        assert!(!Classification::Unknown.selectable());
    }

    #[test]
    fn only_a_restorable_verified_cache_starts_selected() {
        let all = [
            Classification::Protected,
            Classification::VerifiedTransient,
            Classification::VerifiedAppData,
            Classification::Uncertain,
            Classification::Unknown,
        ];
        for class in all {
            for category in Category::ALL {
                assert!(
                    !class.preselected(category, false),
                    "{class:?} {category:?}"
                );
                assert_eq!(
                    class.preselected(category, true),
                    class == Classification::VerifiedTransient && category == Category::Cache,
                    "{class:?} {category:?}"
                );
            }
            assert_eq!(
                class.needs_data_loss_consent(),
                class == Classification::VerifiedAppData,
                "{class:?}"
            );
        }
    }

    #[test]
    fn names_in_json_are_stable() {
        assert_eq!(
            serde_json::to_string(&Classification::VerifiedTransient).unwrap(),
            "\"verified-transient\""
        );
        assert_eq!(
            serde_json::to_string(&Classification::VerifiedAppData).unwrap(),
            "\"verified-app-data\""
        );
        let e: Evidence = serde_json::from_str(
            r#"{"inspectionComplete":true,"identity":"authoritative","root":"dedicated-transient","contradictions":["link-or-mount"]}"#,
        )
        .unwrap();
        assert_eq!(classify(&e), Classification::Protected);
    }
}
