//! Plans: what the user reviewed, sealed so that nothing else can be run.
//!
//! A plan cannot be changed after it was sealed. It is bound to a digest over one fixed byte
//! form, it must be started within [`PLAN_TTL_MS`] of its creation, and it is run once (the
//! single use is enforced where plans are stored, see [`PlanState`](crate::state::PlanState)).

use crate::app::AppKey;
use crate::candidate::Category;
use crate::classify::Classification;
use crate::identity::{FileIdentity, Fingerprint, ObjectKind};
use crate::ids::{ItemId, PlanId};
use crate::path::RelPath;
use crate::platform::Platform;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::str::FromStr;

/// The version of the canonical form.
pub const PLAN_FORMAT: u32 = 1;
/// How long a plan may wait, from its creation to the start of its execution. A plan that is
/// executing is consumed and does not expire.
pub const PLAN_TTL_MS: u64 = 300_000;
pub const MAX_ACTIONS: usize = 10_000;

/// What is hashed in front of the canonical form.
const DIGEST_PREFIX: &[u8] = b"spidercleaner-plan-v1\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlanKind {
    Uninstall,
    Cleanup,
    Restore,
    Purge,
}

impl PlanKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            PlanKind::Uninstall => "uninstall",
            PlanKind::Cleanup => "cleanup",
            PlanKind::Restore => "restore",
            PlanKind::Purge => "purge",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum PlanAction {
    /// Run the system's own uninstaller for one application.
    NativeUninstall {
        app: AppKey,
        version: Option<String>,
    },
    /// Move one leftover into the recovery folder.
    Quarantine {
        item: ItemId,
        path: RelPath,
        category: Category,
        class: Classification,
        expect: Fingerprint,
    },
    /// Move one item back to where it came from.
    Restore {
        item: ItemId,
        to: RelPath,
        expect: Fingerprint,
    },
    /// Delete one item from the recovery folder for good.
    Purge {
        item: ItemId,
        /// What was moved in, as the journal records it.
        expect: Fingerprint,
        /// What the user agreed to delete. It is looked at again right before the delete.
        content: PurgeContent,
    },
}

/// What a purge deletes. The plan's digest covers it, so the confirmation and the delete are
/// about the same thing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum PurgeContent {
    /// The object exactly as it was moved in. Anything else in its place is skipped as stale.
    AsRecorded,
    /// Not what was moved in: the item needs attention, or its content changed while it lay in
    /// the recovery folder. The confirmation must say so. `found` is what lay in the item
    /// folder when the plan was made (`None`: no object), and only exactly that is deleted.
    Changed { found: Option<Fingerprint> },
}

/// Everything a plan says. The order of the fields is part of the canonical form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanBody {
    pub format: u32,
    pub id: PlanId,
    pub kind: PlanKind,
    pub created_at_ms: u64,
    pub expires_at_ms: u64,
    pub platform: Platform,
    /// The root the paths are below.
    pub root: FileIdentity,
    pub app: Option<AppKey>,
    pub inventory_generation: Option<u64>,
    pub actions: Vec<PlanAction>,
}

/// SHA-256 as 64 lowercase hexadecimal digits.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PlanDigest(String);

impl PlanDigest {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PlanDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for PlanDigest {
    type Err = PlanError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let canonical = s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if canonical {
            Ok(Self(s.to_owned()))
        } else {
            Err(PlanError::BadFormat)
        }
    }
}

impl TryFrom<String> for PlanDigest {
    type Error = PlanError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<PlanDigest> for String {
    fn from(d: PlanDigest) -> Self {
        d.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PlanError {
    #[error("the plan has no action")]
    Empty,
    #[error("the plan has too many actions")]
    TooManyActions,
    #[error("an action or the application does not fit the kind of plan")]
    WrongActionForKind,
    #[error("an object in the plan may not be chosen")]
    NotSelectable,
    #[error("the actions are not in order, or one is there twice")]
    Unsorted,
    #[error("one path in the plan lies inside another")]
    Overlap,
    #[error("the expiry is not the creation time plus the time limit")]
    BadExpiry,
    #[error("the plan is not in the canonical form of this version")]
    BadFormat,
    #[error("the digest does not belong to this plan")]
    DigestMismatch,
    #[error("the plan was not started in time")]
    Expired,
    #[error("the clock is earlier than the plan's creation")]
    ClockWentBack,
}

/// A sealed plan. It has no setters and cannot be read from JSON: the only ways to get one are
/// [`Plan::seal`] and [`Plan::from_stored`], and both check everything.
///
/// ```compile_fail
/// let plan: spidercleaner_core::Plan = serde_json::from_str("{}").unwrap();
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    body: PlanBody,
    digest: PlanDigest,
    #[serde(skip)]
    canonical: Vec<u8>,
}

impl Plan {
    /// Checks the body and binds it to its digest.
    ///
    /// Refused: an unknown format, an empty or too long plan, an action or application that does
    /// not fit the kind, a quarantine of something that is not selectable (class, kind, or the
    /// root itself), actions out of order or twice, a path inside another, a wrong expiry.
    pub fn seal(body: PlanBody) -> Result<Plan, PlanError> {
        validate(&body)?;
        let canonical = serde_json::to_vec(&body).map_err(|_| PlanError::BadFormat)?;
        let digest = digest_of(&canonical);
        Ok(Plan {
            body,
            digest,
            canonical,
        })
    }

    /// Reads a plan back from its stored bytes. The bytes must have the stored digest, must be
    /// exactly the canonical form of what they say, and must pass every check of `seal`.
    pub fn from_stored(canonical: &[u8], digest: &PlanDigest) -> Result<Plan, PlanError> {
        if &digest_of(canonical) != digest {
            return Err(PlanError::DigestMismatch);
        }
        let body: PlanBody = serde_json::from_slice(canonical).map_err(|_| PlanError::BadFormat)?;
        let plan = Plan::seal(body)?;
        if plan.canonical != canonical {
            return Err(PlanError::BadFormat);
        }
        Ok(plan)
    }

    pub fn body(&self) -> &PlanBody {
        &self.body
    }

    pub fn digest(&self) -> &PlanDigest {
        &self.digest
    }

    /// The one byte form of this plan: JSON with the fields in their declared order, no white
    /// space, `null` for nothing, whole numbers only.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        self.canonical.clone()
    }

    /// Whether execution may start now with the digest the user confirmed. The time limit runs
    /// from creation to this moment, and the last allowed millisecond is `expires_at_ms - 1`.
    pub fn check_start(&self, presented: &PlanDigest, now_ms: u64) -> Result<(), PlanError> {
        if presented != &self.digest {
            return Err(PlanError::DigestMismatch);
        }
        if now_ms < self.body.created_at_ms {
            return Err(PlanError::ClockWentBack);
        }
        if now_ms >= self.body.expires_at_ms {
            return Err(PlanError::Expired);
        }
        Ok(())
    }
}

fn digest_of(canonical: &[u8]) -> PlanDigest {
    let mut hasher = Sha256::new();
    hasher.update(DIGEST_PREFIX);
    hasher.update(canonical);
    PlanDigest(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    out
}

fn validate(body: &PlanBody) -> Result<(), PlanError> {
    if body.format != PLAN_FORMAT {
        return Err(PlanError::BadFormat);
    }
    if body.actions.is_empty() {
        return Err(PlanError::Empty);
    }
    if body.actions.len() > MAX_ACTIONS {
        return Err(PlanError::TooManyActions);
    }
    if body.created_at_ms.checked_add(PLAN_TTL_MS) != Some(body.expires_at_ms) {
        return Err(PlanError::BadExpiry);
    }
    if let Some(app) = &body.app
        && app.source.platform() != body.platform
    {
        return Err(PlanError::WrongActionForKind);
    }
    let mut items: Vec<ItemId> = Vec::new();
    let mut paths: Vec<&RelPath> = Vec::new();
    match body.kind {
        PlanKind::Uninstall => {
            // One application per plan, and it is the one the plan names.
            let [PlanAction::NativeUninstall { app, .. }] = body.actions.as_slice() else {
                return Err(PlanError::WrongActionForKind);
            };
            if body.app.as_ref() != Some(app) {
                return Err(PlanError::WrongActionForKind);
            }
        }
        PlanKind::Cleanup => {
            // Leftovers always belong to one removed application.
            if body.app.is_none() {
                return Err(PlanError::WrongActionForKind);
            }
            for action in &body.actions {
                let PlanAction::Quarantine {
                    item,
                    path,
                    class,
                    expect,
                    ..
                } = action
                else {
                    return Err(PlanError::WrongActionForKind);
                };
                let known = match expect.kind {
                    ObjectKind::File => true,
                    ObjectKind::Directory => expect.tree.is_some(),
                    ObjectKind::Symlink | ObjectKind::Other => false,
                };
                if !class.selectable() || !known || path.is_root() {
                    return Err(PlanError::NotSelectable);
                }
                items.push(*item);
                paths.push(path);
            }
            if !paths.is_sorted_by(|a, b| a < b) {
                return Err(PlanError::Unsorted);
            }
        }
        PlanKind::Restore => {
            for action in &body.actions {
                let PlanAction::Restore { item, to, .. } = action else {
                    return Err(PlanError::WrongActionForKind);
                };
                if to.is_root() {
                    return Err(PlanError::NotSelectable);
                }
                items.push(*item);
                paths.push(to);
            }
            if !items.is_sorted_by(|a, b| a < b) {
                return Err(PlanError::Unsorted);
            }
        }
        PlanKind::Purge => {
            for action in &body.actions {
                let PlanAction::Purge { item, .. } = action else {
                    return Err(PlanError::WrongActionForKind);
                };
                items.push(*item);
            }
            if !items.is_sorted_by(|a, b| a < b) {
                return Err(PlanError::Unsorted);
            }
        }
    }
    // No item twice. (For restore and purge the order check above already says so.)
    items.sort_unstable();
    if items.windows(2).any(|w| w[0] == w[1]) {
        return Err(PlanError::Unsorted);
    }
    // No path equal to or inside another. In sorted order a folder comes right before what lies
    // inside it, so looking at neighbours is enough.
    paths.sort_unstable();
    if paths.windows(2).any(|w| w[1].starts_with(w[0])) {
        return Err(PlanError::Overlap);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::TreeSummary;
    use crate::ids::AppId;
    use crate::platform::{InstallSource, Scope};

    fn app() -> AppKey {
        AppKey {
            source: InstallSource::AppBundle,
            scope: Scope::CurrentUser,
            id: AppId::new("com.example.notes").unwrap(),
        }
    }

    fn folder_print(ino: u64) -> Fingerprint {
        Fingerprint {
            identity: FileIdentity { dev: 1, ino },
            kind: ObjectKind::Directory,
            size: 0,
            mtime_ns: 0,
            tree: Some(TreeSummary {
                digest: "ab".repeat(32),
                entries: 3,
                bytes: 42,
            }),
        }
    }

    fn file_print(ino: u64) -> Fingerprint {
        Fingerprint {
            identity: FileIdentity { dev: 1, ino },
            kind: ObjectKind::File,
            size: 10,
            mtime_ns: -5,
            tree: None,
        }
    }

    fn quarantine(item: u128, path: &str) -> PlanAction {
        PlanAction::Quarantine {
            item: ItemId::from_u128(item),
            path: RelPath::parse(path).unwrap(),
            category: Category::Cache,
            class: Classification::VerifiedTransient,
            expect: folder_print(99),
        }
    }

    fn restore(item: u128, to: &str) -> PlanAction {
        PlanAction::Restore {
            item: ItemId::from_u128(item),
            to: RelPath::parse(to).unwrap(),
            expect: file_print(5),
        }
    }

    fn purge(item: u128) -> PlanAction {
        PlanAction::Purge {
            item: ItemId::from_u128(item),
            expect: file_print(5),
            content: PurgeContent::AsRecorded,
        }
    }

    fn body(kind: PlanKind, actions: Vec<PlanAction>) -> PlanBody {
        PlanBody {
            format: PLAN_FORMAT,
            id: PlanId::from_u128(0xa1),
            kind,
            created_at_ms: 1_000,
            expires_at_ms: 1_000 + PLAN_TTL_MS,
            platform: Platform::Macos,
            root: FileIdentity { dev: 1, ino: 2 },
            app: Some(app()),
            inventory_generation: Some(7),
            actions,
        }
    }

    fn cleanup() -> PlanBody {
        body(
            PlanKind::Cleanup,
            vec![quarantine(0xb2, "home/Library/Caches/com.example.notes")],
        )
    }

    fn uninstall() -> PlanBody {
        body(
            PlanKind::Uninstall,
            vec![PlanAction::NativeUninstall {
                app: app(),
                version: Some("1.2".into()),
            }],
        )
    }

    /// The canonical form of `cleanup()`, written by hand. If this test fails, the form changed:
    /// stored plans of older versions would no longer be read. Do not just update the text.
    const GOLDEN: &str = concat!(
        r#"{"format":1,"id":"000000000000000000000000000000a1","kind":"cleanup","#,
        r#""createdAtMs":1000,"expiresAtMs":301000,"platform":"macos","#,
        r#""root":{"dev":1,"ino":2},"#,
        r#""app":{"source":"app-bundle","scope":"current-user","id":"com.example.notes"},"#,
        r#""inventoryGeneration":7,"#,
        r#""actions":[{"type":"quarantine","item":"000000000000000000000000000000b2","#,
        r#""path":["home","Library","Caches","com.example.notes"],"#,
        r#""category":"cache","class":"verified-transient","#,
        r#""expect":{"identity":{"dev":1,"ino":99},"kind":"directory","size":0,"mtimeNs":0,"#,
        r#""tree":{"digest":"abababababababababababababababababababababababababababababababab","#,
        r#""entries":3,"bytes":42}}}]}"#,
    );
    /// `printf 'spidercleaner-plan-v1\n%s' "$GOLDEN" | shasum -a 256`, computed outside Rust.
    const GOLDEN_DIGEST: &str = "a328fd815f048653d76889a09a7dce3b9fc9196ebe3c8bc9ffb00578cbe72022";

    #[test]
    fn golden_bytes_and_digest() {
        let plan = Plan::seal(cleanup()).unwrap();
        assert_eq!(String::from_utf8(plan.canonical_bytes()).unwrap(), GOLDEN);
        assert_eq!(plan.digest().as_str(), GOLDEN_DIGEST);
        let stored = Plan::from_stored(GOLDEN.as_bytes(), &GOLDEN_DIGEST.parse().unwrap()).unwrap();
        assert_eq!(stored, plan);
        assert_eq!(stored.body(), &cleanup());
    }

    #[test]
    fn golden_form_of_the_other_actions() {
        let plan = Plan::seal(uninstall()).unwrap();
        let text = String::from_utf8(plan.canonical_bytes()).unwrap();
        assert!(
            text.ends_with(concat!(
                r#""actions":[{"type":"native-uninstall","app":{"source":"app-bundle","#,
                r#""scope":"current-user","id":"com.example.notes"},"version":"1.2"}]}"#
            )),
            "{text}"
        );

        let mut b = body(PlanKind::Restore, vec![restore(1, "home/a")]);
        b.app = None;
        b.inventory_generation = None;
        let text = String::from_utf8(Plan::seal(b).unwrap().canonical_bytes()).unwrap();
        assert!(
            text.contains(r#""app":null,"inventoryGeneration":null,"#),
            "{text}"
        );
        assert!(text.ends_with(concat!(
            r#"[{"type":"restore","item":"00000000000000000000000000000001","to":["home","a"],"#,
            r#""expect":{"identity":{"dev":1,"ino":5},"kind":"file","size":10,"mtimeNs":-5,"tree":null}}]}"#
        )), "{text}");

        let text = String::from_utf8(
            Plan::seal(body(PlanKind::Purge, vec![purge(1)]))
                .unwrap()
                .canonical_bytes(),
        )
        .unwrap();
        assert!(
            text.contains(
                r#"[{"type":"purge","item":"00000000000000000000000000000001","expect":{"#
            ),
            "{text}"
        );
        assert!(
            text.ends_with(r#""tree":null},"content":{"is":"as-recorded"}}]}"#),
            "{text}"
        );
        let changed = |found: Option<Fingerprint>| {
            let action = PlanAction::Purge {
                item: ItemId::from_u128(1),
                expect: file_print(5),
                content: PurgeContent::Changed { found },
            };
            let plan = Plan::seal(body(PlanKind::Purge, vec![action])).unwrap();
            (
                String::from_utf8(plan.canonical_bytes()).unwrap(),
                plan.digest().clone(),
            )
        };
        let (nothing, digest_nothing) = changed(None);
        assert!(
            nothing.ends_with(r#""content":{"is":"changed","found":null}}]}"#),
            "{nothing}"
        );
        let (something, digest_something) = changed(Some(file_print(6)));
        assert!(
            something
                .contains(r#""content":{"is":"changed","found":{"identity":{"dev":1,"ino":6},"#),
            "{something}"
        );
        // What is deleted is part of what the user confirms.
        assert_ne!(digest_nothing, digest_something);
        let plain = Plan::seal(body(PlanKind::Purge, vec![purge(1)])).unwrap();
        assert_ne!(&digest_nothing, plain.digest());
    }

    #[test]
    fn every_kind_round_trips_through_its_stored_form() {
        let bodies = [
            cleanup(),
            uninstall(),
            body(
                PlanKind::Restore,
                vec![restore(1, "home/a"), restore(2, "home/b")],
            ),
            body(PlanKind::Purge, vec![purge(1), purge(2)]),
        ];
        for b in bodies {
            let plan = Plan::seal(b.clone()).unwrap();
            let again = Plan::from_stored(&plan.canonical_bytes(), plan.digest()).unwrap();
            assert_eq!(again, plan);
            assert_eq!(again.body(), &b);
        }
    }

    #[test]
    fn any_change_of_the_body_changes_the_digest() {
        let base = Plan::seal(cleanup()).unwrap();
        let changes: [fn(&mut PlanBody); 8] = [
            |b| b.id = PlanId::from_u128(0xa2),
            |b| {
                b.created_at_ms += 1;
                b.expires_at_ms += 1;
            },
            |b| b.root.ino += 1,
            |b| b.inventory_generation = None,
            |b| b.inventory_generation = Some(8),
            |b| b.actions = vec![quarantine(0xb3, "home/Library/Caches/com.example.notes")],
            |b| b.actions = vec![quarantine(0xb2, "home/Library/Caches/com.example.other")],
            |b| {
                b.actions
                    .push(quarantine(0xb4, "home/Library/Logs/com.example.notes"))
            },
        ];
        for change in changes {
            let mut b = cleanup();
            change(&mut b);
            let plan = Plan::seal(b).unwrap();
            assert_ne!(plan.digest(), base.digest());
            assert_ne!(plan.canonical_bytes(), base.canonical_bytes());
        }
    }

    fn sealed_err(b: PlanBody) -> PlanError {
        Plan::seal(b).unwrap_err()
    }

    #[test]
    fn seal_refuses_a_bad_shape() {
        let mut b = cleanup();
        b.format = 2;
        assert_eq!(sealed_err(b), PlanError::BadFormat);

        assert_eq!(
            sealed_err(body(PlanKind::Cleanup, vec![])),
            PlanError::Empty
        );

        let many: Vec<PlanAction> = (0..=MAX_ACTIONS as u128).map(purge).collect();
        assert_eq!(many.len(), MAX_ACTIONS + 1);
        assert_eq!(
            sealed_err(body(PlanKind::Purge, many.clone())),
            PlanError::TooManyActions
        );
        assert!(Plan::seal(body(PlanKind::Purge, many[..MAX_ACTIONS].to_vec())).is_ok());
    }

    #[test]
    fn seal_refuses_a_wrong_expiry() {
        for expires in [
            0,
            1_000,
            1_000 + PLAN_TTL_MS - 1,
            1_000 + PLAN_TTL_MS + 1,
            u64::MAX,
        ] {
            let mut b = cleanup();
            b.expires_at_ms = expires;
            assert_eq!(sealed_err(b), PlanError::BadExpiry, "{expires}");
        }
        // A creation time so late that the expiry cannot be written.
        let mut b = cleanup();
        b.created_at_ms = u64::MAX - 5;
        b.expires_at_ms = u64::MAX;
        assert_eq!(sealed_err(b), PlanError::BadExpiry);
    }

    #[test]
    fn seal_refuses_actions_of_the_wrong_kind() {
        let one_of_each = [
            uninstall().actions.remove(0),
            quarantine(1, "home/a"),
            restore(1, "home/a"),
            purge(1),
        ];
        let kinds = [
            PlanKind::Uninstall,
            PlanKind::Cleanup,
            PlanKind::Restore,
            PlanKind::Purge,
        ];
        for (k, kind) in kinds.into_iter().enumerate() {
            for (a, action) in one_of_each.iter().enumerate() {
                let result = Plan::seal(body(kind, vec![action.clone()]));
                if k == a {
                    assert!(result.is_ok(), "{kind:?}");
                } else {
                    assert_eq!(
                        result.unwrap_err(),
                        PlanError::WrongActionForKind,
                        "{kind:?} {a}"
                    );
                }
            }
        }
        // A wrong action hidden behind a right one.
        let mixed = body(PlanKind::Cleanup, vec![quarantine(1, "home/a"), purge(2)]);
        assert_eq!(sealed_err(mixed), PlanError::WrongActionForKind);
    }

    #[test]
    fn an_uninstall_plan_names_one_application_and_the_same_one() {
        let mut two = uninstall();
        two.actions.push(two.actions[0].clone());
        assert_eq!(sealed_err(two), PlanError::WrongActionForKind);

        let mut none = uninstall();
        none.app = None;
        assert_eq!(sealed_err(none), PlanError::WrongActionForKind);

        let mut other = uninstall();
        other.app = Some(AppKey {
            id: AppId::new("com.example.other").unwrap(),
            ..app()
        });
        assert_eq!(sealed_err(other), PlanError::WrongActionForKind);
    }

    #[test]
    fn a_cleanup_plan_needs_its_application_and_the_right_system() {
        let mut b = cleanup();
        b.app = None;
        assert_eq!(sealed_err(b), PlanError::WrongActionForKind);
        let mut b = cleanup();
        b.platform = Platform::Linux;
        assert_eq!(sealed_err(b), PlanError::WrongActionForKind);
    }

    #[test]
    fn seal_refuses_a_quarantine_of_something_not_selectable() {
        for class in [
            Classification::Protected,
            Classification::Uncertain,
            Classification::Unknown,
        ] {
            let mut b = cleanup();
            if let PlanAction::Quarantine { class: c, .. } = &mut b.actions[0] {
                *c = class;
            }
            assert_eq!(sealed_err(b), PlanError::NotSelectable, "{class:?}");
        }
        let prints: [fn(&mut Fingerprint); 3] = [
            |f| f.kind = ObjectKind::Symlink,
            |f| f.kind = ObjectKind::Other,
            |f| f.tree = None,
        ];
        for change in prints {
            let mut b = cleanup();
            if let PlanAction::Quarantine { expect, .. } = &mut b.actions[0] {
                change(expect);
            }
            assert_eq!(sealed_err(b), PlanError::NotSelectable);
        }
        // The root itself can never be moved, in either direction.
        let mut b = cleanup();
        if let PlanAction::Quarantine { path, .. } = &mut b.actions[0] {
            *path = RelPath::root();
        }
        assert_eq!(sealed_err(b), PlanError::NotSelectable);
        let mut b = body(PlanKind::Restore, vec![restore(1, "home/a")]);
        if let PlanAction::Restore { to, .. } = &mut b.actions[0] {
            *to = RelPath::root();
        }
        assert_eq!(sealed_err(b), PlanError::NotSelectable);
        // Verified settings and data may be chosen.
        let mut b = cleanup();
        if let PlanAction::Quarantine {
            class, category, ..
        } = &mut b.actions[0]
        {
            *class = Classification::VerifiedAppData;
            *category = Category::Data;
        }
        assert!(Plan::seal(b).is_ok());
    }

    #[test]
    fn seal_refuses_actions_out_of_order_or_twice() {
        let unsorted = body(
            PlanKind::Cleanup,
            vec![quarantine(1, "home/b"), quarantine(2, "home/a")],
        );
        assert_eq!(sealed_err(unsorted), PlanError::Unsorted);
        let same_path = body(
            PlanKind::Cleanup,
            vec![quarantine(1, "home/a"), quarantine(2, "home/a")],
        );
        assert_eq!(sealed_err(same_path), PlanError::Unsorted);
        let same_item = body(
            PlanKind::Cleanup,
            vec![quarantine(1, "home/a"), quarantine(1, "home/b")],
        );
        assert_eq!(sealed_err(same_item), PlanError::Unsorted);
        // Cleanup is ordered by path, so the items may come in any order.
        let by_path = body(
            PlanKind::Cleanup,
            vec![quarantine(2, "home/a"), quarantine(1, "home/b")],
        );
        assert!(Plan::seal(by_path).is_ok());

        let restore_unsorted = body(
            PlanKind::Restore,
            vec![restore(2, "home/a"), restore(1, "home/b")],
        );
        assert_eq!(sealed_err(restore_unsorted), PlanError::Unsorted);
        let restore_twice = body(
            PlanKind::Restore,
            vec![restore(1, "home/a"), restore(1, "home/b")],
        );
        assert_eq!(sealed_err(restore_twice), PlanError::Unsorted);
        let purge_unsorted = body(PlanKind::Purge, vec![purge(2), purge(1)]);
        assert_eq!(sealed_err(purge_unsorted), PlanError::Unsorted);
        let purge_twice = body(PlanKind::Purge, vec![purge(1), purge(1)]);
        assert_eq!(sealed_err(purge_twice), PlanError::Unsorted);
    }

    #[test]
    fn seal_refuses_a_path_inside_another() {
        let nested = body(
            PlanKind::Cleanup,
            vec![quarantine(1, "home/a"), quarantine(2, "home/a/b")],
        );
        assert_eq!(sealed_err(nested), PlanError::Overlap);
        // Something sorts between the folder and its content: still found.
        let apart = body(
            PlanKind::Cleanup,
            vec![
                quarantine(1, "home/a"),
                quarantine(2, "home/a/b/c"),
                quarantine(3, "home/a/b/d"),
            ],
        );
        assert_eq!(sealed_err(apart), PlanError::Overlap);
        // A name that only starts with the same letters is another folder.
        let siblings = body(
            PlanKind::Cleanup,
            vec![quarantine(1, "home/a"), quarantine(2, "home/ab")],
        );
        assert!(Plan::seal(siblings).is_ok());
        // Restore targets, which are ordered by item and not by path.
        let restore_nested = body(
            PlanKind::Restore,
            vec![restore(1, "home/a/b"), restore(2, "home/a")],
        );
        assert_eq!(sealed_err(restore_nested), PlanError::Overlap);
        let restore_same = body(
            PlanKind::Restore,
            vec![restore(1, "home/a"), restore(2, "home/a")],
        );
        assert_eq!(sealed_err(restore_same), PlanError::Overlap);
    }

    #[test]
    fn check_start_at_the_exact_millisecond() {
        let plan = Plan::seal(cleanup()).unwrap();
        let digest = plan.digest().clone();
        assert_eq!(plan.check_start(&digest, 1_000), Ok(()));
        assert_eq!(plan.check_start(&digest, 1_000 + PLAN_TTL_MS - 1), Ok(()));
        assert_eq!(
            plan.check_start(&digest, 1_000 + PLAN_TTL_MS),
            Err(PlanError::Expired)
        );
        assert_eq!(plan.check_start(&digest, u64::MAX), Err(PlanError::Expired));
        assert_eq!(
            plan.check_start(&digest, 999),
            Err(PlanError::ClockWentBack)
        );
        assert_eq!(plan.check_start(&digest, 0), Err(PlanError::ClockWentBack));
    }

    #[test]
    fn check_start_refuses_another_digest_first() {
        let plan = Plan::seal(cleanup()).unwrap();
        let other = Plan::seal(uninstall()).unwrap();
        assert_eq!(
            plan.check_start(other.digest(), 1_000),
            Err(PlanError::DigestMismatch)
        );
        // Also when the plan is expired: a wrong digest says nothing about this plan.
        assert_eq!(
            plan.check_start(other.digest(), u64::MAX),
            Err(PlanError::DigestMismatch)
        );
    }

    #[test]
    fn from_stored_refuses_changed_bytes() {
        let plan = Plan::seal(cleanup()).unwrap();
        let bytes = plan.canonical_bytes();
        // One byte changed, digest kept.
        let mut changed = bytes.clone();
        let at = changed.iter().position(|b| *b == b'9').unwrap();
        changed[at] = b'8';
        assert_eq!(
            Plan::from_stored(&changed, plan.digest()),
            Err(PlanError::DigestMismatch)
        );
        // Bytes kept, another digest.
        let other = Plan::seal(uninstall()).unwrap();
        assert_eq!(
            Plan::from_stored(&bytes, other.digest()),
            Err(PlanError::DigestMismatch)
        );
        assert_eq!(
            Plan::from_stored(b"", plan.digest()),
            Err(PlanError::DigestMismatch)
        );
    }

    #[test]
    fn from_stored_refuses_bytes_that_are_not_the_canonical_form() {
        let plan = Plan::seal(cleanup()).unwrap();
        let text = String::from_utf8(plan.canonical_bytes()).unwrap();
        let variants = [
            // white space
            text.replacen(":", ": ", 1),
            format!("{text}\n"),
            // another order of fields
            text.replacen(
                r#""format":1,"id":"000000000000000000000000000000a1","#,
                r#""id":"000000000000000000000000000000a1","format":1,"#,
                1,
            ),
            // an unknown field
            text.replacen(r#"{"format":1,"#, r#"{"format":1,"extra":true,"#, 1),
            // a number written another way
            text.replacen(r#""createdAtMs":1000"#, r#""createdAtMs":1e3"#, 1),
            // not JSON
            "{".to_owned(),
        ];
        for variant in variants {
            assert_ne!(variant, text);
            let digest = digest_of(variant.as_bytes());
            assert_eq!(
                Plan::from_stored(variant.as_bytes(), &digest),
                Err(PlanError::BadFormat),
                "{variant}"
            );
        }
    }

    #[test]
    fn from_stored_runs_every_check_of_seal() {
        // Valid JSON with a matching digest, but a plan that seal would refuse.
        let mut b = cleanup();
        b.expires_at_ms += 1;
        let bytes = serde_json::to_vec(&b).unwrap();
        assert_eq!(
            Plan::from_stored(&bytes, &digest_of(&bytes)),
            Err(PlanError::BadExpiry)
        );

        let mut b = cleanup();
        if let PlanAction::Quarantine { class, .. } = &mut b.actions[0] {
            *class = Classification::Uncertain;
        }
        let bytes = serde_json::to_vec(&b).unwrap();
        assert_eq!(
            Plan::from_stored(&bytes, &digest_of(&bytes)),
            Err(PlanError::NotSelectable)
        );

        // A path that tries to leave the root cannot even be read.
        let text = String::from_utf8(Plan::seal(cleanup()).unwrap().canonical_bytes()).unwrap();
        let escaped = text.replacen(
            r#"["home","Library","Caches","com.example.notes"]"#,
            r#"["home","..","..","etc"]"#,
            1,
        );
        assert_ne!(escaped, text);
        assert_eq!(
            Plan::from_stored(escaped.as_bytes(), &digest_of(escaped.as_bytes())),
            Err(PlanError::BadFormat)
        );
    }

    #[test]
    fn a_digest_is_64_lowercase_hex_digits() {
        assert!("0".repeat(64).parse::<PlanDigest>().is_ok());
        for bad in [
            "",
            "abc",
            &"A".repeat(64),
            &"g".repeat(64),
            &"0".repeat(63),
            &"0".repeat(65),
        ] {
            assert_eq!(
                bad.parse::<PlanDigest>(),
                Err(PlanError::BadFormat),
                "{bad:?}"
            );
        }
        assert!(serde_json::from_str::<PlanDigest>("\"xyz\"").is_err());
        let d = Plan::seal(cleanup()).unwrap().digest().clone();
        let json = serde_json::to_string(&d).unwrap();
        assert_eq!(serde_json::from_str::<PlanDigest>(&json).unwrap(), d);
    }

    #[test]
    fn the_digest_is_sha_256_with_the_prefix() {
        // SHA-256 of "spidercleaner-plan-v1\n" alone, computed outside Rust.
        assert_eq!(
            digest_of(b"").as_str(),
            "dcc2c0a390fd8279304a08130506c9b52ee8f10b663a799f0e07cbf545275e65"
        );
    }

    #[test]
    fn a_plan_serialises_as_body_and_digest_for_the_interface() {
        let plan = Plan::seal(cleanup()).unwrap();
        let json = serde_json::to_string(&plan).unwrap();
        assert_eq!(
            json,
            format!(r#"{{"body":{GOLDEN},"digest":"{GOLDEN_DIGEST}"}}"#)
        );
    }
}
