//! Engine and core values to the views of `dto`. Display paths and sizes as text.
//!
//! Nothing here reads the disk or asks the engine. Each function takes what Rust already holds
//! and makes the shape the window gets. No file identity is copied into a view.

use crate::dto::{
    AccessGapId, ActionResultView, ActionsResultView, AppLabel, CandidateView, FoundObject,
    HistoryActionView, HistoryJobView, JobResultView, PlanActionView, PlanView, PurgeContentView,
    RecoveryEntryView, ScanView, UninstallResultView, UnreadablePlaceView,
};
use spidercleaner_core::exact_id::{self, OutsideLeftover};
use spidercleaner_core::{
    AppKey, Candidate, Category, Fingerprint, ItemId, JobId, LeftoverScan, ObjectKind, Plan,
    PlanAction, PlanKind, PurgeContent, RelPath,
};
use spidercleaner_engine::{
    ActionReport, HistoryEntry, RecoveryItem, RemovedAppRow, Summary, UninstallSummary,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// How a path below the root is written for people. The home folder is `~`: the made-up one in
/// sample mode, so a path reads as it would on a real system, and the user's own on a real
/// system, where it is the root. The window never joins path parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// The folder the root was opened on. Only for paths that are not below the home folder.
    pub base: PathBuf,
    /// The home folder below the root.
    pub home: RelPath,
    /// True where the system writes paths with `\` (Windows): `~\AppData\Local\Programs`.
    pub backslash: bool,
}

impl Paths {
    pub fn shown(&self, path: &RelPath) -> String {
        // On a real system the root is the home folder itself, so every path is below it.
        if path.starts_with(&self.home) {
            let below = &path.components()[self.home.components().len()..];
            let separator = if self.backslash { "\\" } else { "/" };
            if below.is_empty() {
                String::from("~")
            } else {
                format!("~{separator}{}", below.join(separator))
            }
        } else {
            let mut full = self.base.clone();
            full.extend(path.components());
            full.display().to_string()
        }
    }

    /// The made-up home folder as a full path, for the first line of a dialog.
    pub fn home_shown(&self) -> String {
        let mut full = self.base.clone();
        full.extend(self.home.components());
        full.display().to_string()
    }

    /// A path the system gave as text (where an application is installed), for showing in
    /// the window: below the home folder it starts with `~`, as every other place does.
    /// Anything else stays as it was told. Only for showing, never a path to act on.
    pub fn shown_text(&self, text: &str) -> String {
        let home = self.home_shown();
        let home = home.trim_end_matches(['/', '\\']);
        if home.is_empty() {
            return text.to_owned();
        }
        // Windows writes one folder in more than one letter case.
        let same = |a: &str, b: &str| {
            if self.backslash {
                a.eq_ignore_ascii_case(b)
            } else {
                a == b
            }
        };
        let Some((start, rest)) = text.split_at_checked(home.len()) else {
            return text.to_owned();
        };
        let separator = |c: char| c == '/' || (self.backslash && c == '\\');
        if same(start, home) && (rest.is_empty() || rest.starts_with(separator)) {
            format!("~{rest}")
        } else {
            text.to_owned()
        }
    }
}

/// Bytes and entries of an object as its fingerprint records them. A file is one entry.
pub fn size_of(fingerprint: &Fingerprint) -> (u64, u64) {
    match (&fingerprint.kind, &fingerprint.tree) {
        (ObjectKind::Directory, Some(tree)) => (tree.bytes, tree.entries),
        (ObjectKind::Directory, None) => (0, 0),
        _ => (fingerprint.size, 1),
    }
}

fn found(fingerprint: &Fingerprint) -> FoundObject {
    let (bytes, entries) = size_of(fingerprint);
    FoundObject {
        kind: fingerprint.kind,
        bytes,
        entries,
    }
}

/// A size as text: `512 bytes`, `1.5 kB`, `48 kB`, `2.3 GB`.
///
/// **One rule for the dialogs and the window.** Decimal units. Tenths of the unit, rounded
/// down, so a size is never shown larger than it is. A tenth of zero is left out. The window
/// has the same rule in `desktop/src/format.ts` (`formatBytes`), and both sides are tested
/// against the cases in `desktop/contract/words.json`, so the dialog and the window never
/// name two sizes for one folder.
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["kB", "MB", "GB", "TB", "PB"];
    if bytes == 1 {
        return String::from("1 byte");
    }
    if bytes < 1000 {
        return format!("{bytes} bytes");
    }
    let mut tenths = bytes / 100;
    let mut unit = 0;
    while tenths >= 10_000 && unit + 1 < UNITS.len() {
        tenths /= 1000;
        unit += 1;
    }
    if tenths % 10 == 0 {
        format!("{} {}", tenths / 10, UNITS[unit])
    } else {
        format!("{}.{} {}", tenths / 10, tenths % 10, UNITS[unit])
    }
}

/// What Rust knows about the applications by name: the installed ones and the removed ones.
#[derive(Debug, Clone, Default)]
pub struct Names {
    known: BTreeMap<AppKey, (String, Option<String>)>,
}

impl Names {
    /// Later calls win, so add the removed applications first and the installed ones last.
    pub fn add(&mut self, key: &AppKey, name: &str, version: Option<&str>) {
        self.known
            .insert(key.clone(), (name.to_owned(), version.map(str::to_owned)));
    }

    pub fn add_removed(&mut self, rows: &[RemovedAppRow]) {
        // Oldest first, so the newest record of an application is the one that stays.
        let mut rows: Vec<&RemovedAppRow> = rows.iter().collect();
        rows.sort_by_key(|row| row.verified_at_ms);
        for row in rows {
            self.add(&row.app, &row.name, row.version.as_deref());
        }
    }

    pub fn name(&self, key: &AppKey) -> Option<String> {
        self.known.get(key).map(|(name, _)| name.clone())
    }

    pub fn label(&self, key: &AppKey) -> AppLabel {
        let known = self.known.get(key);
        AppLabel {
            key: key.clone(),
            name: known.map(|(name, _)| name.clone()),
            version: known.and_then(|(_, version)| version.clone()),
        }
    }
}

/// Where the items of a purge plan came from. A purge action names only its item.
pub type Originals = BTreeMap<ItemId, RelPath>;

/// The application and the category of each item of the recovery folder. For the dialogs.
pub type Owners = BTreeMap<ItemId, (AppKey, Category)>;

/// The review of a plan. `None` when a purge action names an item whose original place Rust
/// does not know: such a plan is not shown and cannot be run.
pub fn plan_view(
    plan: &Plan,
    names: &Names,
    originals: &Originals,
    paths: &Paths,
) -> Option<PlanView> {
    let body = plan.body();
    let mut actions = Vec::with_capacity(body.actions.len());
    let mut total: u64 = 0;
    for action in &body.actions {
        let view = match action {
            PlanAction::NativeUninstall { app, version } => PlanActionView::NativeUninstall {
                app: app.clone(),
                name: names.name(app),
                version: version.clone(),
            },
            PlanAction::Quarantine {
                item,
                path,
                category,
                class,
                expect,
            } => {
                let (bytes, entries) = size_of(expect);
                total = total.saturating_add(bytes);
                PlanActionView::Quarantine {
                    item: *item,
                    path: path.clone(),
                    display_path: paths.shown(path),
                    kind: expect.kind,
                    category: *category,
                    class: *class,
                    bytes,
                    entries,
                }
            }
            PlanAction::Restore { item, to, expect } => {
                let (bytes, entries) = size_of(expect);
                total = total.saturating_add(bytes);
                PlanActionView::Restore {
                    item: *item,
                    to: to.clone(),
                    display_path: paths.shown(to),
                    kind: expect.kind,
                    bytes,
                    entries,
                }
            }
            PlanAction::Purge {
                item,
                expect,
                content,
            } => {
                let original = originals.get(item)?;
                let (bytes, entries) = size_of(expect);
                total = total.saturating_add(bytes);
                PlanActionView::Purge {
                    item: *item,
                    original: original.clone(),
                    display_path: paths.shown(original),
                    kind: expect.kind,
                    bytes,
                    entries,
                    content: match content {
                        PurgeContent::AsRecorded => PurgeContentView::AsRecorded,
                        PurgeContent::Changed { found: now } => PurgeContentView::Changed {
                            found: now.as_ref().map(found),
                        },
                    },
                }
            }
        };
        actions.push(view);
    }
    let app = body.app.as_ref().map(|key| {
        let mut label = names.label(key);
        // The version the plan was made for is the one the person confirms.
        if let [PlanAction::NativeUninstall { version, .. }] = body.actions.as_slice() {
            label.version = version.clone();
        }
        label
    });
    Some(PlanView {
        id: body.id,
        kind: body.kind,
        digest: plan.digest().clone(),
        created_at_ms: body.created_at_ms,
        expires_at_ms: body.expires_at_ms,
        app,
        actions,
        bytes: total,
        // Put in by the caller, which holds the preview of an uninstall.
        preview: None,
    })
}

pub fn candidate_view(candidate: &Candidate, paths: &Paths) -> CandidateView {
    let size = candidate.fingerprint.as_ref().map(size_of);
    CandidateView {
        id: candidate.id,
        place: candidate.place,
        path: candidate.path.clone(),
        display_path: paths.shown(&candidate.path),
        kind: candidate.kind,
        category: candidate.category,
        class: candidate.class,
        evidence: candidate.evidence.clone(),
        selectable: candidate.selectable(),
        preselected: candidate.preselected(),
        blocked: candidate.blocked,
        bytes: size.map(|(bytes, _)| bytes),
        entries: size.map(|(_, entries)| entries),
    }
}

/// What the app layer knows about a scan beyond the scan itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanContext {
    /// False where leftovers are only shown. No candidate can be chosen then.
    pub cleanup_available: bool,
    /// The permission that would let an unreadable place be read, on this system.
    pub access_gap: Option<AccessGapId>,
}

impl ScanContext {
    /// The made-up system: everything can be read and moved.
    pub const SAMPLE: ScanContext = ScanContext {
        cleanup_available: true,
        access_gap: None,
    };
}

pub fn scan_view(
    scan: &LeftoverScan,
    removal: JobId,
    app: AppLabel,
    paths: &Paths,
    context: ScanContext,
    outside: Vec<OutsideLeftover>,
) -> ScanView {
    let unreadable: Vec<UnreadablePlaceView> = scan
        .unreadable
        .iter()
        .map(|id| {
            let mut path = paths.home.clone();
            for name in exact_id::place(*id).base {
                // The names of the table are plain names. One that is not is left out.
                path = path.join(name).unwrap_or(path);
            }
            UnreadablePlaceView {
                place: *id,
                display_path: paths.shown(&path),
            }
        })
        .collect();
    ScanView {
        id: scan.id,
        removal,
        app,
        taken_at_ms: scan.taken_at_ms,
        candidates: scan
            .candidates
            .iter()
            .map(|candidate| {
                let mut view = candidate_view(candidate, paths);
                if !context.cleanup_available {
                    view.selectable = false;
                    view.preselected = false;
                }
                view
            })
            .collect(),
        access_gap: context.access_gap.filter(|_| !unreadable.is_empty()),
        unreadable,
        outside,
        cleanup_available: context.cleanup_available,
    }
}

pub fn recovery_entry(item: &RecoveryItem, names: &Names, paths: &Paths) -> RecoveryEntryView {
    let (bytes, entries) = size_of(&item.fingerprint);
    RecoveryEntryView {
        item: item.item,
        state: item.state,
        app: item.app.clone(),
        app_name: names.name(&item.app),
        category: item.category,
        original: item.original.clone(),
        display_path: paths.shown(&item.original),
        kind: item.fingerprint.kind,
        bytes,
        entries,
        quarantined_at_ms: item.quarantined_at_ms,
        plan: item.plan,
    }
}

/// `shown` holds the display path of an action, by its index, where Rust knows one.
pub fn history_job(
    entry: &HistoryEntry,
    app: Option<AppLabel>,
    shown: &BTreeMap<u32, String>,
) -> HistoryJobView {
    HistoryJobView {
        id: entry.job.id,
        kind: entry.job.kind.into(),
        plan: entry.job.plan,
        state: entry.job.state,
        outcome: entry.job.outcome,
        started_at_ms: entry.job.started_at_ms,
        finished_at_ms: entry.job.finished_at_ms,
        app,
        actions: entry
            .actions
            .iter()
            .map(|(index, row)| HistoryActionView {
                index: *index,
                action: row.action.into(),
                result: row.result.into(),
                reason: row.reason.clone(),
                item: row.item,
                display_path: shown.get(index).cloned(),
            })
            .collect(),
    }
}

fn action_result(report: &ActionReport, paths: &Paths) -> ActionResultView {
    ActionResultView {
        index: report.index,
        action: report.action.into(),
        item: report.item,
        path: report.path.clone(),
        display_path: report.path.as_ref().map(|path| paths.shown(path)),
        result: report.result.into(),
        reason: report.reason.map(Into::into),
    }
}

pub fn uninstall_result(summary: &UninstallSummary, app: AppLabel) -> JobResultView {
    JobResultView::Uninstall(UninstallResultView {
        job: summary.job,
        plan: summary.plan,
        outcome: summary.outcome,
        app,
        native: summary.native.clone(),
        verified_removed: summary.removal.is_some(),
        verified_at_ms: summary.removal.as_ref().map(|r| r.verified_at_ms()),
        reason: summary.reason.map(Into::into),
    })
}

pub fn actions_result(summary: &Summary, paths: &Paths) -> JobResultView {
    let view = ActionsResultView {
        job: summary.job,
        plan: summary.plan,
        outcome: summary.outcome,
        actions: summary
            .actions
            .iter()
            .map(|report| action_result(report, paths))
            .collect(),
        done: summary.done,
        bytes: summary.bytes,
        needs_attention: summary.needs_attention.clone(),
    };
    match summary.kind {
        // An uninstall is never run through `apply`. If it ever is, it is shown as what it did.
        PlanKind::Uninstall | PlanKind::Cleanup => JobResultView::Cleanup(view),
        PlanKind::Restore => JobResultView::Restore(view),
        PlanKind::Purge => JobResultView::Purge(view),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_core::exact_id::OutsideReason;

    fn paths() -> Paths {
        Paths {
            base: PathBuf::from("/data/sandbox"),
            home: RelPath::parse("home").unwrap(),
            backslash: false,
        }
    }

    #[test]
    fn a_path_below_the_made_up_home_starts_with_a_tilde() {
        let p = paths();
        let rel = |text: &str| RelPath::parse(text).unwrap();
        assert_eq!(
            p.shown(&rel("home/Library/Caches/a.b")),
            "~/Library/Caches/a.b"
        );
        assert_eq!(p.shown(&rel("home")), "~");
        // "homework" only starts with the same letters. It is not below the home folder.
        // Outside the home folder: the full path, with the separators of the system.
        let full = |parts: &[&str]| {
            let mut path = PathBuf::from("/data/sandbox");
            path.extend(parts);
            path.display().to_string()
        };
        assert_eq!(p.shown(&rel("homework/x")), full(&["homework", "x"]));
        assert_eq!(p.shown(&rel("fixture/apps")), full(&["fixture", "apps"]));
        assert_eq!(p.home_shown(), full(&["home"]));
        #[cfg(unix)]
        assert_eq!(p.home_shown(), "/data/sandbox/home");
    }

    #[test]
    fn on_a_real_system_the_root_is_the_home_folder() {
        let p = Paths {
            base: PathBuf::from("/home/example"),
            home: RelPath::root(),
            backslash: false,
        };
        let rel = |text: &str| RelPath::parse(text).unwrap();
        assert_eq!(
            p.shown(&rel(".var/app/org.example.App")),
            "~/.var/app/org.example.App"
        );
        assert_eq!(p.shown(&RelPath::root()), "~");
        assert_eq!(
            PathBuf::from(p.home_shown()),
            PathBuf::from("/home/example")
        );
    }

    #[test]
    fn a_scan_names_the_places_it_could_not_read_and_offers_nothing_where_cleanup_is_off() {
        use spidercleaner_core::{PlaceId, ScanId};
        let key = AppKey {
            source: spidercleaner_core::InstallSource::AppBundle,
            scope: spidercleaner_core::Scope::CurrentUser,
            id: spidercleaner_core::AppId::new("com.example.lumavane.notes").unwrap(),
        };
        let scan = LeftoverScan {
            id: ScanId::from_u128(1),
            app: key.clone(),
            taken_at_ms: 5,
            root: spidercleaner_core::FileIdentity { dev: 1, ino: 2 },
            candidates: Vec::new(),
            unreadable: vec![PlaceId::MacContainers],
        };
        let label = AppLabel {
            key,
            name: None,
            version: None,
        };
        let real = Paths {
            base: PathBuf::from("/Users/example"),
            home: RelPath::root(),
            backslash: false,
        };
        let context = ScanContext {
            cleanup_available: false,
            access_gap: Some(AccessGapId::MacFullDiskAccess),
        };
        let view = scan_view(
            &scan,
            JobId::from_u128(9),
            label.clone(),
            &real,
            context,
            Vec::new(),
        );
        assert_eq!(
            view.unreadable,
            [UnreadablePlaceView {
                place: PlaceId::MacContainers,
                display_path: "~/Library/Containers".into(),
            }]
        );
        assert_eq!(view.access_gap, Some(AccessGapId::MacFullDiskAccess));
        assert!(!view.cleanup_available);
        // Nothing unreadable: no permission is named, whatever the system.
        let whole = LeftoverScan {
            unreadable: Vec::new(),
            ..scan
        };
        let view = scan_view(
            &whole,
            JobId::from_u128(9),
            label.clone(),
            &real,
            context,
            Vec::new(),
        );
        assert!(view.unreadable.is_empty());
        assert_eq!(view.access_gap, None);
        assert!(view.outside.is_empty());
        // A folder outside the places that are read is passed on as it was told, and it is
        // no candidate.
        let outside = vec![OutsideLeftover {
            display_path: String::from("C:\\Program Files\\Example Mail"),
            reason: OutsideReason::NeedsAdministrator,
        }];
        let view = scan_view(
            &whole,
            JobId::from_u128(9),
            label,
            &real,
            context,
            outside.clone(),
        );
        assert_eq!(view.outside, outside);
        assert!(view.candidates.is_empty());
    }

    #[test]
    fn windows_paths_are_written_with_backslashes() {
        let p = Paths {
            base: PathBuf::from("C:\\Users\\example"),
            home: RelPath::root(),
            backslash: true,
        };
        let rel = |text: &str| RelPath::parse(text).unwrap();
        assert_eq!(
            p.shown(&rel("AppData/Local/Programs/Example Notes")),
            "~\\AppData\\Local\\Programs\\Example Notes"
        );
        assert_eq!(p.shown(&RelPath::root()), "~");
    }

    #[test]
    fn sizes_are_decimal_with_one_digit_and_never_rounded_up() {
        assert_eq!(size_text(0), "0 bytes");
        assert_eq!(size_text(1), "1 byte");
        assert_eq!(size_text(999), "999 bytes");
        assert_eq!(size_text(1000), "1 kB");
        assert_eq!(size_text(1500), "1.5 kB");
        assert_eq!(size_text(1999), "1.9 kB");
        assert_eq!(size_text(48_000), "48 kB");
        assert_eq!(size_text(999_999), "999.9 kB");
        assert_eq!(size_text(1_000_000), "1 MB");
        assert_eq!(size_text(2_340_000_000), "2.3 GB");
        assert_eq!(size_text(u64::MAX), "18446.7 PB");
    }

    /// The window writes a size with the same rule (`formatBytes` in `desktop/src/format.ts`)
    /// and is tested against the same cases, so both name one size for one folder.
    #[test]
    fn a_size_is_written_as_the_contract_says_for_the_dialog_and_the_window() {
        let words: serde_json::Value =
            serde_json::from_str(include_str!("../../contract/words.json")).unwrap();
        let cases = words["sizes"].as_array().unwrap();
        assert!(cases.len() >= 10);
        for case in cases {
            let bytes = case[0].as_u64().unwrap();
            assert_eq!(size_text(bytes), case[1].as_str().unwrap(), "{bytes}");
        }
    }

    #[test]
    fn where_an_application_is_installed_is_shown_from_the_home_folder() {
        let windows = Paths {
            base: PathBuf::from("C:\\Users\\example"),
            home: RelPath::root(),
            backslash: true,
        };
        assert_eq!(
            windows.shown_text("C:\\Users\\example\\AppData\\Local\\Programs\\Example Notes"),
            "~\\AppData\\Local\\Programs\\Example Notes"
        );
        // Windows writes one folder in more than one letter case, and with either slash.
        assert_eq!(
            windows.shown_text("c:\\users\\EXAMPLE/AppData"),
            "~/AppData"
        );
        assert_eq!(windows.shown_text("C:\\Users\\example"), "~");
        // Only a whole name is the home folder, and what is not below it stays as told.
        for other in [
            "C:\\Users\\example2\\AppData",
            "C:\\Program Files\\Example Notes",
            "D:\\Users\\example\\x",
            "",
        ] {
            assert_eq!(windows.shown_text(other), other);
        }
        let unix = Paths {
            base: PathBuf::from("/home/example"),
            home: RelPath::root(),
            backslash: false,
        };
        assert_eq!(
            unix.shown_text("/home/example/Applications/Example Notes.app"),
            "~/Applications/Example Notes.app"
        );
        for other in [
            "/Home/example/x",
            "/home/example2",
            "/Applications/Example Notes.app",
        ] {
            assert_eq!(unix.shown_text(other), other);
        }
        // A character of more than one byte where the home folder would end is no error.
        assert_eq!(
            unix.shown_text("/home/exampl\u{e9}/x"),
            "/home/exampl\u{e9}/x"
        );
    }

    #[test]
    fn the_newest_record_of_an_application_names_it() {
        let key = AppKey {
            source: spidercleaner_core::InstallSource::AppBundle,
            scope: spidercleaner_core::Scope::CurrentUser,
            id: spidercleaner_core::AppId::new("com.example.lumavane.notes").unwrap(),
        };
        let row = |name: &str, at: u64| RemovedAppRow {
            app: key.clone(),
            name: name.into(),
            version: Some("1".into()),
            verified_at_ms: at,
            job: JobId::from_u128(u128::from(at)),
        };
        let mut names = Names::default();
        names.add_removed(&[row("New", 20), row("Old", 10)]);
        assert_eq!(names.name(&key).as_deref(), Some("New"));
        let other = AppKey {
            id: spidercleaner_core::AppId::new("com.other").unwrap(),
            ..key.clone()
        };
        assert_eq!(names.label(&other).name, None);
    }

    // ---- real plans become the plan cases of the contract ----

    use serde_json::Value;
    use spidercleaner_core::{
        AppId, Category, Classification, FileIdentity, InstallSource, PLAN_FORMAT, PLAN_TTL_MS,
        PlanBody, PlanId, Platform, Scope, TreeSummary,
    };

    const T: u64 = 1_798_100_000_000;

    fn notes() -> AppKey {
        AppKey {
            source: InstallSource::AppBundle,
            scope: Scope::CurrentUser,
            id: AppId::new("com.example.lumavane.notes").unwrap(),
        }
    }

    fn cache() -> RelPath {
        RelPath::parse("home/Library/Caches/com.example.lumavane.notes").unwrap()
    }

    fn prefs() -> RelPath {
        RelPath::parse("home/Library/Preferences/com.example.lumavane.notes.plist").unwrap()
    }

    fn folder(bytes: u64, entries: u64) -> Fingerprint {
        Fingerprint {
            identity: FileIdentity { dev: 7, ino: 70 },
            kind: ObjectKind::Directory,
            size: 0,
            mtime_ns: 0,
            tree: Some(TreeSummary {
                digest: "c".repeat(64),
                entries,
                bytes,
            }),
        }
    }

    fn file(size: u64) -> Fingerprint {
        Fingerprint {
            identity: FileIdentity { dev: 7, ino: 71 },
            kind: ObjectKind::File,
            size,
            mtime_ns: 9,
            tree: None,
        }
    }

    fn sealed(id: u128, kind: PlanKind, app: Option<AppKey>, actions: Vec<PlanAction>) -> Plan {
        Plan::seal(PlanBody {
            format: PLAN_FORMAT,
            id: PlanId::from_u128(id),
            kind,
            created_at_ms: T,
            expires_at_ms: T + PLAN_TTL_MS,
            platform: Platform::Macos,
            root: FileIdentity { dev: 7, ino: 1 },
            app,
            inventory_generation: None,
            actions,
        })
        .unwrap()
    }

    /// The view of a sealed plan is, as JSON, the named case of `contract/plans.json`. Only the
    /// digest differs: the case has a made-up one, the plan has its own.
    #[track_caller]
    fn is_case(case: &str, plan: &Plan) {
        let contract: Value =
            serde_json::from_str(include_str!("../../contract/plans.json")).unwrap();
        let mut names = Names::default();
        names.add(&notes(), "Lumavane Notes", Some("4.2.1"));
        let mut originals = Originals::new();
        originals.insert(ItemId::from_u128(0x31), cache());
        originals.insert(ItemId::from_u128(0x32), prefs());
        let view = plan_view(plan, &names, &originals, &paths()).unwrap();
        assert_eq!(&view.digest, plan.digest());
        let mut json = serde_json::to_value(&view).unwrap();
        let mut expected = contract[case].clone();
        assert!(expected.is_object(), "plans.json has no case {case}");
        json["digest"] = Value::Null;
        expected["digest"] = Value::Null;
        assert_eq!(json, expected, "{case}");
        // No file identity is in the view.
        let text = serde_json::to_string(&view).unwrap();
        assert!(!text.contains("ino") && !text.contains("mtime") && !text.contains("identity"));
    }

    #[test]
    fn sealed_plans_are_shown_as_the_contract_says() {
        let item = ItemId::from_u128;
        is_case(
            "uninstall",
            &sealed(
                0x21,
                PlanKind::Uninstall,
                Some(notes()),
                vec![PlanAction::NativeUninstall {
                    app: notes(),
                    version: Some("4.2.1".into()),
                }],
            ),
        );
        is_case(
            "cleanup",
            &sealed(
                0x22,
                PlanKind::Cleanup,
                Some(notes()),
                vec![
                    PlanAction::Quarantine {
                        item: item(0x31),
                        path: cache(),
                        category: Category::Cache,
                        class: Classification::VerifiedTransient,
                        expect: folder(48_000, 12),
                    },
                    PlanAction::Quarantine {
                        item: item(0x32),
                        path: prefs(),
                        category: Category::Settings,
                        class: Classification::VerifiedAppData,
                        expect: file(1_500),
                    },
                ],
            ),
        );
        is_case(
            "restore",
            &sealed(
                0x22,
                PlanKind::Restore,
                None,
                vec![PlanAction::Restore {
                    item: item(0x31),
                    to: cache(),
                    expect: folder(48_000, 12),
                }],
            ),
        );
        is_case(
            "purge",
            &sealed(
                0x22,
                PlanKind::Purge,
                None,
                vec![PlanAction::Purge {
                    item: item(0x31),
                    expect: folder(48_000, 12),
                    content: PurgeContent::AsRecorded,
                }],
            ),
        );
        let changed = sealed(
            0x22,
            PlanKind::Purge,
            None,
            vec![
                PlanAction::Purge {
                    item: item(0x31),
                    expect: folder(48_000, 12),
                    content: PurgeContent::Changed {
                        found: Some(folder(48_512, 13)),
                    },
                },
                PlanAction::Purge {
                    item: item(0x32),
                    expect: file(1_500),
                    content: PurgeContent::Changed { found: None },
                },
            ],
        );
        is_case("purgeChanged", &changed);
        // A purge of an item Rust cannot place is not shown at all, so it cannot be confirmed.
        assert!(plan_view(&changed, &Names::default(), &Originals::new(), &paths()).is_none());
    }
}
