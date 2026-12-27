//! The contract tests of the Rust side. Each value is built here as the commands will build it
//! and must be, as JSON, exactly the case of the same name in `desktop/contract/`. The web UI
//! tests read the same files, so both sides are held to one set of shapes.

use super::*;
use serde_json::{Value, json};
use spidercleaner_core::exact_id::OutsideReason;
use spidercleaner_core::{
    AppId, AppRecord, Contradiction, IdentityProof, InstallSource, InstalledFor, InstalledWhen,
    PlanState, RootKind, Scope,
};
use spidercleaner_engine::DataPlace;
use spidercleaner_platform::{CommandError, Elevation, QueryError};

fn contract(file: &str) -> Value {
    let text = match file {
        "apps" => include_str!("../../../contract/apps.json"),
        "commands" => include_str!("../../../contract/commands.json"),
        "enums" => include_str!("../../../contract/enums.json"),
        "errors" => include_str!("../../../contract/errors.json"),
        "plans" => include_str!("../../../contract/plans.json"),
        "recovery" => include_str!("../../../contract/recovery.json"),
        "results" => include_str!("../../../contract/results.json"),
        "scan" => include_str!("../../../contract/scan.json"),
        "settings" => include_str!("../../../contract/settings.json"),
        "state" => include_str!("../../../contract/state.json"),
        "updates" => include_str!("../../../contract/updates.json"),
        other => panic!("no contract file {other}"),
    };
    serde_json::from_str(text).unwrap()
}

/// The value is, as JSON, the named case of the file.
#[track_caller]
fn same<T: Serialize>(file: &str, case: &str, value: &T) {
    let expected = &contract(file)[case];
    assert!(!expected.is_null(), "{file}.json has no case {case}");
    assert_eq!(
        &serde_json::to_value(value).unwrap(),
        expected,
        "{file}.json: {case}"
    );
}

/// Every case of the file was compared: a case nobody builds would prove nothing.
#[track_caller]
fn covers(file: &str, cases: &[&str]) {
    let contract = contract(file);
    let mut in_file: Vec<&str> = contract
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut built = cases.to_vec();
    in_file.sort_unstable();
    built.sort_unstable();
    assert_eq!(built, in_file, "{file}.json");
}

const T: u64 = 1_798_100_000_000;

fn job(n: u128) -> JobId {
    JobId::from_u128(n)
}
fn plan_id(n: u128) -> PlanId {
    PlanId::from_u128(n)
}
fn item(n: u128) -> ItemId {
    ItemId::from_u128(n)
}
fn key(source: InstallSource, scope: Scope, id: &str) -> AppKey {
    AppKey {
        source,
        scope,
        id: AppId::new(id).unwrap(),
    }
}
fn notes() -> AppKey {
    key(
        InstallSource::AppBundle,
        Scope::CurrentUser,
        "com.example.lumavane.notes",
    )
}
fn label() -> AppLabel {
    AppLabel {
        key: notes(),
        name: Some("Lumavane Notes".into()),
        version: Some("4.2.1".into()),
    }
}
fn path(text: &str) -> RelPath {
    RelPath::parse(text).unwrap()
}
/// As the commands will show a path below the made-up home folder.
fn shown(path: &RelPath) -> String {
    format!("~/{}", path.components()[1..].join("/"))
}
fn cache() -> RelPath {
    path("home/Library/Caches/com.example.lumavane.notes")
}
fn prefs() -> RelPath {
    path("home/Library/Preferences/com.example.lumavane.notes.plist")
}
fn webkit() -> RelPath {
    path("home/Library/WebKit/com.example.lumavane.notes")
}
fn digest() -> PlanDigest {
    "ab".repeat(32).parse().unwrap()
}

// ---- names ----

#[test]
fn the_commands_are_the_ones_of_the_contract_the_build_script_and_the_capability() {
    let contract = contract("commands");
    assert_eq!(json!(COMMANDS), contract["commands"]);
    assert_eq!(json!(EVENTS), contract["events"]);

    // build.rs cannot read this crate, so it repeats the list.
    let build = include_str!("../../build.rs");
    let list = build
        .split_once("const COMMANDS: &[&str] = &[")
        .and_then(|(_, rest)| rest.split_once("];"))
        .map(|(list, _)| list)
        .expect("build.rs has no COMMANDS list");
    let declared: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    assert_eq!(declared, COMMANDS);

    let capability: Value =
        serde_json::from_str(include_str!("../../capabilities/main.json")).unwrap();
    let granted: Vec<String> = capability["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p.as_str()?.strip_prefix("allow-"))
        .map(|name| name.replace('-', "_"))
        .collect();
    assert_eq!(granted, COMMANDS);
}

fn names<T: Serialize>(values: &[T]) -> Value {
    json!(values.iter().map(text).collect::<Vec<_>>())
}

/// The names of all values of an enum. The `match` does not compile when a value is missing,
/// so a new value cannot be added without the contract.
macro_rules! all {
    ($ty:ty: $($v:ident),+ $(,)?) => {{
        #[allow(dead_code)]
        fn every_value_is_listed(v: $ty) {
            match v { $(<$ty>::$v => {}),+ }
        }
        names(&[$(<$ty>::$v),+])
    }};
}

#[test]
fn every_list_of_values_is_the_one_of_the_contract() {
    let lists = [
        ("platform", all!(Platform: Macos, Linux, Windows)),
        (
            "installSource",
            all!(InstallSource: AppBundle, PkgReceipt, Homebrew, Deb, Flatpak, Snap, Msi, UninstallEntry, Msix),
        ),
        ("scope", all!(Scope: CurrentUser, Machine)),
        ("installedFor", all!(InstalledFor: ThisUser, NotThisUser)),
        (
            "blockReason",
            all!(BlockReason: SelfOrRuntime, SystemComponent, SecurityProduct, NeedsAdmin, UnsupportedSource, Running),
        ),
        ("category", all!(Category: Cache, Logs, Settings, Data)),
        (
            "classification",
            all!(Classification: Protected, VerifiedTransient, VerifiedAppData, Uncertain, Unknown),
        ),
        (
            "identityProof",
            all!(IdentityProof: Authoritative, Supporting, Weak, None),
        ),
        (
            "rootKind",
            all!(RootKind: DedicatedTransient, DedicatedAppData, Other),
        ),
        (
            "contradiction",
            all!(Contradiction: OtherOwner, SharedContainer, ProtectedLocation, AmbiguousScope, LinkOrMount,
                PersonalOrCredentialData, Managed),
        ),
        (
            "objectKind",
            all!(ObjectKind: File, Directory, Symlink, Other),
        ),
        (
            "placeId",
            all!(PlaceId: MacCaches, MacHttpStorages, MacWebKit, MacLogs, MacPreferences, MacSavedState,
                MacContainers, MacApplicationSupport, FlatpakAppData, WinInstallFolder, WinRoamingAppData,
                WinLocalAppData),
        ),
        (
            "outsideReason",
            all!(OutsideReason: NeedsAdministrator, OtherLocation),
        ),
        (
            "skipReason",
            all!(SkipReason: Missing, Stale, IsSymlink, SymlinkInPath, CrossVolume, CrossesMount, DestinationExists,
                ParentMissing, HardLinked, UnsupportedKind, TooLarge, InsideRecovery, PermissionDenied, Unsupported,
                InUse, ChangedDuringMove, Interrupted, Cancelled),
        ),
        (
            "notRemoved",
            all!(NotRemoved: NativeFailed, Cancelled, NeedsRestart, StillInstalled, InventoryIncomplete),
        ),
        (
            "planKind",
            all!(PlanKind: Uninstall, Cleanup, Restore, Purge),
        ),
        (
            "planState",
            all!(PlanState: Ready, Executing, Finished, Expired, Discarded),
        ),
        (
            "jobKind",
            all!(JobKindView: Uninstall, Cleanup, Restore, Purge, Reconcile),
        ),
        (
            "jobState",
            all!(JobState: Running, CancelRequested, Finished),
        ),
        (
            "jobOutcome",
            all!(JobOutcome: Completed, Partial, Failed, Skipped, Cancelled, Interrupted),
        ),
        (
            "stage",
            all!(StageView: Preflight, NativeUninstall, Verify, Quarantine, Restore, Purge),
        ),
        (
            "actionKind",
            all!(ActionKindView: NativeUninstall, Quarantine, Restore, Purge),
        ),
        (
            "actionOutcome",
            all!(ActionOutcomeView: Done, Skipped, RolledBack, Failed, Cancelled),
        ),
        (
            "entryState",
            all!(EntryState: Intended, Moved, Committed, Skipped, RolledBack, RestoreIntended, Restored,
                PurgeIntended, Purged, NeedsAttention),
        ),
        (
            "unavailableReason",
            all!(UnavailableReason: NoAdapter, SampleUnsupported, SampleDamaged, HomeNotLocal, DiskFull, OpenFailed),
        ),
        ("readOnlyReason", {
            use ReadOnlyReason::*;
            // Every reason but `Denied`, which carries the blocker and is written as an
            // object. The `match` does not compile when a reason is missing here.
            #[allow(dead_code)]
            fn every_reason_is_listed(reason: ReadOnlyReason) {
                match reason {
                    Denied(_)
                    | AppStore
                    | NotOwnedByUser
                    | InstalledByPackage
                    | Homebrew
                    | SystemExtension
                    | Duplicate
                    | Snap
                    | FlatpakSystemWide
                    | EssentialPackage
                    | HeldPackage
                    | WouldRemoveOthers
                    | Msix
                    | NoUninstaller
                    | UnsafeUninstallCommand
                    | ElevatedProcess
                    | NotInstalledForThisUser
                    | Running => {}
                }
            }
            names(&[
                AppStore,
                NotOwnedByUser,
                InstalledByPackage,
                Homebrew,
                SystemExtension,
                Duplicate,
                Snap,
                FlatpakSystemWide,
                EssentialPackage,
                HeldPackage,
                WouldRemoveOthers,
                Msix,
                NoUninstaller,
                UnsafeUninstallCommand,
                ElevatedProcess,
                NotInstalledForThisUser,
                Running,
            ])
        }),
        (
            "uninstallMethod",
            all!(UninstallMethod: MacTrash, AptRemove, FlatpakUser, WindowsUninstaller, WindowsMsi),
        ),
        (
            "elevation",
            all!(Elevation: None, SystemPrompt, UninstallerMayAsk),
        ),
        (
            "accessGap",
            all!(AccessGapId: MacAppManagement, MacFullDiskAccess),
        ),
        (
            "dataState",
            all!(DataState: Measured, Unsupported, Busy, Gone),
        ),
        ("navTarget", all!(NavTarget: Settings, About)),
        ("appearance", all!(Appearance: System, Light, Dark)),
        (
            "linkId",
            all!(LinkId: Help, Feedback, Website, Source, Privacy, Releases),
        ),
        (
            "documentId",
            all!(DocumentId: License, WhatsNew, ThirdParty),
        ),
        ("updateStep", all!(UpdateStep: Check, Download, Install)),
        (
            "updateUnsupportedReason",
            all!(UpdateUnsupportedReason: DevelopmentBuild),
        ),
        ("errorCode", names(&ErrorCode::ALL)),
    ];
    let contract = contract("enums");
    for (name, values) in &lists {
        assert_eq!(values, &contract[*name], "{name}");
    }
    let listed: Vec<&str> = lists.iter().map(|(name, _)| *name).collect();
    covers("enums", &listed);
}

#[test]
fn the_view_enums_have_the_texts_of_the_engine() {
    for kind in JobKind::ALL {
        assert_eq!(text(&JobKindView::from(kind)), kind.as_str());
    }
    for kind in ActionKind::ALL {
        assert_eq!(text(&ActionKindView::from(kind)), kind.as_str());
    }
    for outcome in ActionOutcome::ALL {
        assert_eq!(text(&ActionOutcomeView::from(outcome)), outcome.as_str());
    }
    for stage in [
        Stage::Preflight,
        Stage::NativeUninstall,
        Stage::Verify,
        Stage::Quarantine,
        Stage::Restore,
        Stage::Purge,
    ] {
        assert_eq!(text(&StageView::from(stage)), stage.as_str());
    }
    // What the history stores as the reason of an action is the text of the view's code.
    for reason in [
        Reason::Skip(SkipReason::Stale),
        Reason::NotRemoved(NotRemoved::StillInstalled),
        Reason::Blocked(BlockReason::Running),
    ] {
        let view = serde_json::to_value(ReasonView::from(reason)).unwrap();
        assert_eq!(view["code"], reason.text());
    }
    for reason in [Reason::NeedsAttention, Reason::ChangedInRecovery] {
        let view = serde_json::to_value(ReasonView::from(reason)).unwrap();
        assert_eq!(view, json!({ "kind": reason.text() }));
    }
    assert_eq!(ErrorCode::ALL.len(), {
        let unique: std::collections::HashSet<_> = ErrorCode::ALL.iter().collect();
        unique.len()
    });
}

// ---- errors ----

#[test]
fn errors_have_the_codes_and_details_of_the_contract() {
    let built = vec![
        IpcError::from(EngineError::Busy),
        IpcError::from(EngineError::UnknownPlan),
        IpcError::from(EngineError::PlanNotReady(PlanState::Discarded)),
        IpcError::from(EngineError::Blocked(BlockReason::Running)),
        IpcError::from(EngineError::NotRemoved(NotRemoved::StillInstalled)),
        IpcError::from(EngineError::UnknownScan),
        IpcError::from(EngineError::ItemNotReady(EntryState::Purged)),
        IpcError::from(EngineError::NotChanged),
        IpcError::from(EngineError::Recovery(RecoveryError::JournalCorrupt {
            line: 12,
        })),
        IpcError::from(EngineError::Platform(PlatformError::NotFound)),
        IpcError::from(EngineError::Stopped),
        IpcError::new(ErrorCode::JobRunning, "a job is running"),
        IpcError::new(ErrorCode::Unavailable, "this build has no engine"),
        IpcError::new(
            ErrorCode::TooManyItems,
            "more items than one confirmation can name",
        )
        .with_detail(crate::consent::MAX_LISTED.to_string()),
        IpcError::from(EngineError::Platform(PlatformError::Access(
            AccessGap::MacAppManagement,
        ))),
        IpcError::from(EngineError::Platform(PlatformError::PreviewChanged)),
        IpcError::from(EngineError::Platform(PlatformError::NotPrepared)),
        IpcError::from(EngineError::Platform(PlatformError::Query(
            QueryError::Failed("dpkg-query ended with 2".into()),
        ))),
    ];
    // The message of a failed question is the adapter's own text. Only its code is fixed.
    let mut built = built;
    built.last_mut().unwrap().message = "the system did not answer: dpkg-query ended with 2".into();
    same("errors", "errors", &built);
    covers("errors", &["errors"]);
}

#[test]
fn engine_errors_map_to_the_codes_the_window_decides_from() {
    let code = |e: EngineError| IpcError::from(e).code;
    assert_eq!(
        code(EngineError::Plan(PlanError::Expired)),
        ErrorCode::PlanExpired
    );
    assert_eq!(
        code(EngineError::Plan(PlanError::Overlap)),
        ErrorCode::PlanInvalid
    );
    assert_eq!(code(EngineError::WrongRoot), ErrorCode::WrongRoot);
    assert_eq!(
        code(EngineError::UnknownCandidate),
        ErrorCode::UnknownCandidate
    );
    assert_eq!(code(EngineError::NotSelectable), ErrorCode::NotSelectable);
    assert_eq!(code(EngineError::UnknownItem), ErrorCode::UnknownItem);
    assert_eq!(
        code(EngineError::Recovery(RecoveryError::UnknownItem)),
        ErrorCode::UnknownItem
    );
    let blocked = IpcError::from(EngineError::Platform(PlatformError::Blocked(
        BlockReason::SecurityProduct,
    )));
    assert_eq!(blocked.code, ErrorCode::Blocked);
    assert_eq!(blocked.detail.as_deref(), Some("security-product"));
    let wrong_state = IpcError::from(EngineError::Recovery(RecoveryError::WrongState {
        state: EntryState::Restored,
    }));
    assert_eq!(wrong_state.code, ErrorCode::ItemNotReady);
    assert_eq!(wrong_state.detail.as_deref(), Some("restored"));
    for storage in [
        EngineError::BadDataDir,
        EngineError::NotASandbox,
        EngineError::Lock(std::io::ErrorKind::PermissionDenied),
        EngineError::Recovery(RecoveryError::NotRecoveryDir),
        EngineError::Platform(PlatformError::Unsupported),
    ] {
        assert_eq!(code(storage), ErrorCode::Storage);
    }
    assert_eq!(code(EngineError::InjectedCrash), ErrorCode::Internal);
    // A full disk is said in plain words, wherever it showed.
    let full = spidercleaner_fsops::FsError::Io {
        op: "write",
        kind: std::io::ErrorKind::StorageFull,
    };
    for disk_full in [
        EngineError::Store(spidercleaner_engine::StoreError::Full),
        EngineError::Fs(full),
        EngineError::Recovery(RecoveryError::Fs(full)),
        EngineError::Recovery(RecoveryError::JournalWrite(full)),
    ] {
        assert_eq!(code(disk_full), ErrorCode::DiskFull);
    }
    let other = spidercleaner_fsops::FsError::Io {
        op: "write",
        kind: std::io::ErrorKind::Other,
    };
    assert_eq!(code(EngineError::Fs(other)), ErrorCode::Storage);
    // What a real system can answer. A missing permission names itself, so the window can
    // explain it where it happened. A failed question is never "nothing is there".
    let access = IpcError::from(EngineError::Platform(PlatformError::Access(
        AccessGap::MacFullDiskAccess,
    )));
    assert_eq!(access.code, ErrorCode::PermissionNeeded);
    assert_eq!(access.detail.as_deref(), Some("mac-full-disk-access"));
    for failed in [
        PlatformError::Query(QueryError::PermissionDenied),
        PlatformError::Query(QueryError::BadAnswer("x".into())),
        PlatformError::Command(CommandError::NotFound),
    ] {
        assert_eq!(code(EngineError::Platform(failed)), ErrorCode::SystemFailed);
    }
    // The name the window sends for a settings page is the name the adapter reports.
    for gap in [AccessGap::MacAppManagement, AccessGap::MacFullDiskAccess] {
        assert_eq!(text(&AccessGapId::from(gap)), text(&gap));
        assert_eq!(AccessGap::from(AccessGapId::from(gap)), gap);
    }
    // What the window may choose for an uninstall: one yes or no, "no" when left out.
    let choice: UninstallChoice = serde_json::from_value(json!({})).unwrap();
    assert!(!UninstallOptions::from(choice).remove_system_settings);
    let choice: UninstallChoice =
        serde_json::from_value(json!({"removeSystemSettings": true})).unwrap();
    assert!(UninstallOptions::from(choice).remove_system_settings);
    assert!(serde_json::from_value::<UninstallChoice>(json!({"package": "x"})).is_err());
}

// ---- state ----

fn sample(read_only: bool, journal_damaged: Option<u64>, report: StartupView) -> EngineStateView {
    EngineStateView::Sample {
        platform: Platform::Macos,
        read_only,
        journal_damaged,
        sandbox_path:
            "/Users/example/Library/Application Support/io.spidercleaner.desktop.dev/sandbox".into(),
        report: Box::new(report),
    }
}

fn idle() -> AppStateView {
    AppStateView {
        engine: sample(false, None, StartupView::default()),
        job: None,
    }
}

#[test]
fn the_state_of_the_app_has_the_shapes_of_the_contract() {
    same("state", "sample", &idle());
    let running = RunningJobView {
        plan: plan_id(0x22),
        kind: PlanKind::Cleanup.into(),
        job: Some(job(0x12)),
        stage: Some(Stage::Quarantine.into()),
        done: 1,
        total: 3,
        cancel_requested: true,
        started_at_ms: T,
    };
    same(
        "state",
        "running",
        &AppStateView {
            job: Some(running),
            ..idle()
        },
    );
    let starting = RunningJobView {
        plan: plan_id(0x21),
        kind: JobKindView::Uninstall,
        job: None,
        stage: None,
        done: 0,
        total: 1,
        cancel_requested: false,
        started_at_ms: T,
    };
    same(
        "state",
        "starting",
        &AppStateView {
            job: Some(starting),
            ..idle()
        },
    );
    same(
        "state",
        "readOnly",
        &AppStateView {
            engine: sample(true, None, StartupView::default()),
            job: None,
        },
    );
    same(
        "state",
        "journalDamaged",
        &AppStateView {
            engine: sample(false, Some(12), StartupView::default()),
            job: None,
        },
    );

    // The report goes through the conversion the commands will use.
    let report = StartupReport {
        read_only: false,
        interrupted_jobs: vec![job(1)],
        interrupted_plans: vec![plan_id(1)],
        changed: vec![
            (item(0x31), EntryState::Intended, EntryState::Committed),
            (item(0x32), EntryState::Moved, EntryState::NeedsAttention),
        ],
        needs_attention: vec![item(0x32)],
        orphans: vec!["not-an-item".into()],
        adopted: vec![item(0x31)],
        expired_plans: 1,
        index_rebuilt: true,
        journal_damaged: None,
        journal_rebuilt: Some(spidercleaner_engine::JournalSetAside {
            line: 12,
            kept_as: "journal.corrupt-1798100000000.jsonl".into(),
        }),
    };
    same(
        "state",
        "afterRebuild",
        &AppStateView {
            engine: sample(false, None, StartupView::from(&report)),
            job: None,
        },
    );

    let unavailable = |reason, can_reset_sample| AppStateView {
        engine: EngineStateView::Unavailable {
            reason,
            can_reset_sample,
        },
        job: None,
    };
    same(
        "state",
        "unavailableRelease",
        &unavailable(UnavailableReason::NoAdapter, false),
    );
    same(
        "state",
        "unavailableDamaged",
        &unavailable(UnavailableReason::SampleDamaged, true),
    );
    same(
        "state",
        "unavailableDiskFull",
        &unavailable(UnavailableReason::DiskFull, false),
    );

    let progress = Progress {
        job: job(0x12),
        kind: JobKind::Cleanup,
        stage: Stage::Quarantine,
        done: 1,
        total: 3,
    };
    same("state", "jobProgress", &JobProgressView::from(&progress));
    same(
        "state",
        "navigate",
        &NavigateView {
            to: NavTarget::About,
        },
    );
    same("state", "confirmedDeclined", &ConfirmedStateView::Declined);
    same(
        "state",
        "confirmedDone",
        &ConfirmedStateView::Done {
            state: Box::new(idle()),
        },
    );
    let system = |platform, home: &str, cleanup_available| AppStateView {
        engine: EngineStateView::System {
            platform,
            read_only: false,
            journal_damaged: None,
            home_path: home.into(),
            report: Box::new(StartupView::default()),
            cleanup_available,
        },
        job: None,
    };
    same(
        "state",
        "system",
        &system(Platform::Linux, "/home/example", true),
    );
    same(
        "state",
        "systemWindows",
        &system(Platform::Windows, r"C:\Users\example", true),
    );
    covers(
        "state",
        &[
            "system",
            "systemWindows",
            "sample",
            "running",
            "starting",
            "readOnly",
            "journalDamaged",
            "afterRebuild",
            "unavailableRelease",
            "unavailableDamaged",
            "unavailableDiskFull",
            "jobProgress",
            "navigate",
            "confirmedDeclined",
            "confirmedDone",
        ],
    );
}

// ---- applications and leftovers ----

#[test]
fn applications_and_removals_have_the_shapes_of_the_contract() {
    let record =
        |key, name: &str, version: Option<&str>, publisher: Option<&str>, blockers| AppRecord {
            key,
            name: name.into(),
            version: version.map(String::from),
            publisher: publisher.map(String::from),
            blockers,
            installed_for: None,
            installed: None,
        };
    let installed = |record: AppRecord, installed| AppRecord {
        installed,
        ..record
    };
    let apps = AppsView {
        generation: 3,
        taken_at_ms: T,
        complete: true,
        sample: true,
        apps: vec![
            // A calendar day, as Windows records it.
            installed(
                record(
                    notes(),
                    "Lumavane Notes",
                    Some("4.2.1"),
                    Some("Lumavane Labs"),
                    vec![],
                ),
                InstalledWhen::day(2026, 3, 12),
            ),
            // An instant, as macOS and dpkg give it.
            installed(
                record(
                    key(
                        InstallSource::PkgReceipt,
                        Scope::Machine,
                        "com.example.ironbriar.shield",
                    ),
                    "Ironbriar Shield",
                    Some("11.4"),
                    Some("Ironbriar Security"),
                    vec![BlockReason::SecurityProduct, BlockReason::NeedsAdmin],
                ),
                InstalledWhen::at_ms(1_754_300_000_000),
            ),
            record(
                key(
                    InstallSource::Homebrew,
                    Scope::CurrentUser,
                    "fennick-terminal",
                ),
                "Fennick Terminal",
                None,
                None,
                vec![],
            ),
        ],
    };
    same("apps", "apps", &apps);
    // Windows: three MSI products whose entries lie in the machine's list. Windows Installer
    // has the first for all users, the second for this user, the third for neither.
    let product = |id: &str, name: &str, blockers, installed_for| AppRecord {
        installed_for,
        installed: None,
        ..record(
            key(InstallSource::Msi, Scope::Machine, id),
            name,
            Some("1.9.2"),
            Some("Brightmere"),
            blockers,
        )
    };
    same(
        "apps",
        "appsWindowsMsi",
        &AppsView {
            generation: 4,
            taken_at_ms: T,
            complete: true,
            sample: false,
            apps: vec![
                product(
                    "{6F1D2C3B-4A5E-4F60-8B7A-9C0D1E2F3A4B}",
                    "Brightmere Calendar",
                    vec![],
                    None,
                ),
                product(
                    "{1B2C3D4E-5F60-4172-8394-A5B6C7D8E9F0}",
                    "Brightmere Tasks",
                    vec![],
                    Some(InstalledFor::ThisUser),
                ),
                product(
                    "{2C3D4E5F-6071-4283-94A5-B6C7D8E9F0A1}",
                    "Brightmere Notes",
                    vec![BlockReason::UnsupportedSource],
                    Some(InstalledFor::NotThisUser),
                ),
            ],
        },
    );
    let removals = RemovalsView {
        removed: vec![
            RemovedAppView {
                job: job(0x11),
                app: notes(),
                name: "Lumavane Notes".into(),
                version: Some("4.2.1".into()),
                verified_at_ms: T,
                can_scan: true,
            },
            RemovedAppView {
                job: job(0x13),
                app: key(
                    InstallSource::AppBundle,
                    Scope::CurrentUser,
                    "com.example.brightmere.calendar",
                ),
                name: "Brightmere Calendar".into(),
                version: None,
                verified_at_ms: T - 86_400_000,
                can_scan: false,
            },
        ],
    };
    same("apps", "removals", &removals);
    same(
        "apps",
        "detailOffered",
        &AppDetailView {
            key: notes(),
            read_only: Vec::new(),
            method: Some(UninstallMethod::MacTrash),
            location: Some("/Applications/Lumavane Notes.app".into()),
        },
    );
    same(
        "apps",
        "detailReadOnly",
        &AppDetailView {
            key: key(
                InstallSource::PkgReceipt,
                Scope::Machine,
                "com.example.ironbriar.shield",
            ),
            read_only: vec![
                ReadOnlyReason::Denied(BlockReason::SecurityProduct),
                ReadOnlyReason::NotOwnedByUser,
                ReadOnlyReason::InstalledByPackage,
            ],
            method: None,
            location: Some("/Applications/Ironbriar Shield.app".into()),
        },
    );
    same(
        "apps",
        "detailNotThisUser",
        &AppDetailView {
            key: key(
                InstallSource::Msi,
                Scope::Machine,
                "{2C3D4E5F-6071-4283-94A5-B6C7D8E9F0A1}",
            ),
            read_only: vec![ReadOnlyReason::NotInstalledForThisUser],
            method: None,
            location: Some("C:\\Users\\Public\\Brightmere Notes".into()),
        },
    );
    same(
        "apps",
        "detailSample",
        &AppDetailView {
            key: notes(),
            read_only: Vec::new(),
            method: None,
            location: None,
        },
    );
    same(
        "apps",
        "sizeMeasured",
        &AppSizeView::from(Some(AppSize {
            bytes: 148_312_774,
            complete: true,
        })),
    );
    same(
        "apps",
        "sizeIncomplete",
        &AppSizeView::from(Some(AppSize {
            bytes: 9_007_199_254_740_991,
            complete: false,
        })),
    );
    same("apps", "sizeNotKnown", &AppSizeView::from(None));
    // The data an application keeps, through the conversion the command uses. One place
    // could not be measured: it is listed, it adds nothing, and the sum says "more than".
    let place = |place: PlaceId, path: &str, size: Option<(u64, u64)>| DataPlace {
        place,
        display_path: path.into(),
        bytes: size.map(|(bytes, _)| bytes),
        entries: size.map(|(_, entries)| entries),
    };
    let measured = AppDataView::from(DataMeasure {
        supported: true,
        places: vec![
            place(
                PlaceId::MacApplicationSupport,
                "~/Library/Application Support/com.example.lumavane.notes",
                Some((61_824, 3)),
            ),
            place(
                PlaceId::MacCaches,
                "~/Library/Caches/com.example.lumavane.notes",
                None,
            ),
        ],
        complete: false,
    });
    assert_eq!(measured.total_bytes, 61_824);
    same("apps", "dataMeasured", &measured);
    // Sizes that do not fit are held at the largest number, never wrapped around.
    let large = AppDataView::from(DataMeasure {
        supported: true,
        places: vec![
            place(PlaceId::MacCaches, "~/a", Some((u64::MAX, 1))),
            place(PlaceId::MacLogs, "~/b", Some((2, 1))),
        ],
        complete: true,
    });
    assert_eq!(large.total_bytes, u64::MAX);
    same(
        "apps",
        "dataNothingKept",
        &AppDataView::from(DataMeasure {
            supported: true,
            places: Vec::new(),
            complete: true,
        }),
    );
    // "Unsupported" carries no places, whatever the engine sent along.
    same(
        "apps",
        "dataUnsupported",
        &AppDataView::from(DataMeasure {
            supported: false,
            places: Vec::new(),
            complete: true,
        }),
    );
    same(
        "apps",
        "dataBusy",
        &AppDataView::without_places(DataState::Busy),
    );
    same(
        "apps",
        "dataGone",
        &AppDataView::without_places(DataState::Gone),
    );
    covers(
        "apps",
        &[
            "apps",
            "appsWindowsMsi",
            "removals",
            "detailOffered",
            "detailReadOnly",
            "detailNotThisUser",
            "sizeMeasured",
            "sizeIncomplete",
            "sizeNotKnown",
            "dataMeasured",
            "dataNothingKept",
            "dataUnsupported",
            "dataBusy",
            "dataGone",
            "detailSample",
        ],
    );
}

#[test]
fn a_scan_has_the_shape_of_the_contract() {
    let evidence = |identity, root, contradictions: &[Contradiction]| Evidence {
        inspection_complete: true,
        identity,
        root,
        contradictions: contradictions.to_vec(),
    };
    #[allow(clippy::too_many_arguments)]
    fn candidate(
        n: u128,
        place: PlaceId,
        path: RelPath,
        kind: ObjectKind,
        category: Category,
        class: Classification,
        evidence: Evidence,
        selectable: bool,
        preselected: bool,
        blocked: Option<SkipReason>,
        size: Option<(u64, u64)>,
    ) -> CandidateView {
        CandidateView {
            id: CandidateId::from_u128(n),
            place: Some(place),
            display_path: shown(&path),
            path,
            kind,
            category,
            class,
            evidence,
            selectable,
            preselected,
            blocked,
            bytes: size.map(|(bytes, _)| bytes),
            entries: size.map(|(_, entries)| entries),
        }
    }
    use Classification::{Protected, Uncertain, VerifiedAppData, VerifiedTransient};
    use ObjectKind::{Directory, File};
    let authoritative = IdentityProof::Authoritative;
    let scan = ScanView {
        id: ScanId::from_u128(0x41),
        removal: job(0x11),
        app: label(),
        taken_at_ms: T,
        candidates: vec![
            candidate(
                0x51,
                PlaceId::MacCaches,
                cache(),
                Directory,
                Category::Cache,
                VerifiedTransient,
                evidence(authoritative, RootKind::DedicatedTransient, &[]),
                true,
                true,
                None,
                Some((48_000, 12)),
            ),
            candidate(
                0x52,
                PlaceId::MacPreferences,
                prefs(),
                File,
                Category::Settings,
                VerifiedAppData,
                evidence(authoritative, RootKind::DedicatedAppData, &[]),
                true,
                false,
                None,
                Some((1_500, 1)),
            ),
            candidate(
                0x53,
                PlaceId::MacLogs,
                path("home/Library/Logs/com.example.lumavane.Notes"),
                Directory,
                Category::Logs,
                Uncertain,
                evidence(IdentityProof::Supporting, RootKind::DedicatedTransient, &[]),
                false,
                false,
                None,
                Some((900, 2)),
            ),
            candidate(
                0x54,
                PlaceId::MacApplicationSupport,
                path("home/Library/Application Support/com.example.lumavane.notes"),
                Directory,
                Category::Data,
                Protected,
                evidence(
                    authoritative,
                    RootKind::DedicatedAppData,
                    &[Contradiction::OtherOwner],
                ),
                false,
                false,
                None,
                None,
            ),
            candidate(
                0x55,
                PlaceId::MacWebKit,
                webkit(),
                Directory,
                Category::Data,
                VerifiedAppData,
                evidence(authoritative, RootKind::DedicatedAppData, &[]),
                false,
                false,
                Some(SkipReason::HardLinked),
                Some((20_000, 4)),
            ),
        ],
        unreadable: Vec::new(),
        access_gap: None,
        outside: Vec::new(),
        cleanup_available: true,
    };
    same("scan", "scan", &scan);
    let unreadable = ScanView {
        id: ScanId::from_u128(0x42),
        removal: job(0x11),
        app: label(),
        taken_at_ms: T,
        candidates: Vec::new(),
        unreadable: vec![UnreadablePlaceView {
            place: PlaceId::MacContainers,
            display_path: "~/Library/Containers".into(),
        }],
        access_gap: Some(AccessGapId::MacFullDiskAccess),
        outside: Vec::new(),
        cleanup_available: true,
    };
    same("scan", "scanUnreadable", &unreadable);
    // Windows: the install folder of the user is offered, a folder named like the application
    // is only shown, and a folder in Program Files is only named.
    let windows_app = AppLabel {
        key: AppKey {
            source: InstallSource::UninstallEntry,
            scope: Scope::CurrentUser,
            id: AppId::new("ExampleNotes").unwrap(),
        },
        name: Some("Example Notes".into()),
        version: Some("1.0.0".into()),
    };
    let windows = ScanView {
        id: ScanId::from_u128(0x43),
        removal: job(0x12),
        app: windows_app,
        taken_at_ms: T,
        candidates: vec![
            CandidateView {
                id: CandidateId::from_u128(0x56),
                place: Some(PlaceId::WinInstallFolder),
                display_path: "~\\AppData\\Local\\Programs\\Example Notes".into(),
                path: path("AppData/Local/Programs/Example Notes"),
                kind: Directory,
                category: Category::Data,
                class: VerifiedAppData,
                evidence: evidence(authoritative, RootKind::DedicatedAppData, &[]),
                selectable: true,
                preselected: false,
                blocked: None,
                bytes: Some(4_135),
                entries: Some(4),
            },
            CandidateView {
                id: CandidateId::from_u128(0x57),
                place: Some(PlaceId::WinRoamingAppData),
                display_path: "~\\AppData\\Roaming\\Example Notes".into(),
                path: path("AppData/Roaming/Example Notes"),
                kind: Directory,
                category: Category::Data,
                class: Uncertain,
                evidence: evidence(IdentityProof::Supporting, RootKind::DedicatedAppData, &[]),
                selectable: false,
                preselected: false,
                blocked: None,
                bytes: Some(820),
                entries: Some(2),
            },
        ],
        unreadable: Vec::new(),
        access_gap: None,
        outside: vec![OutsideLeftover {
            display_path: "C:\\Program Files\\Example Notes".into(),
            reason: OutsideReason::NeedsAdministrator,
        }],
        cleanup_available: true,
    };
    same("scan", "scanWindows", &windows);
    covers("scan", &["scan", "scanUnreadable", "scanWindows"]);
}

// ---- plans ----

fn plan(
    id: u128,
    kind: PlanKind,
    app: Option<AppLabel>,
    actions: Vec<PlanActionView>,
    bytes: u64,
) -> PlanView {
    PlanView {
        id: plan_id(id),
        kind,
        digest: digest(),
        created_at_ms: T,
        expires_at_ms: T + spidercleaner_core::PLAN_TTL_MS,
        app,
        actions,
        bytes,
        preview: None,
    }
}

fn purge(
    n: u128,
    original: RelPath,
    kind: ObjectKind,
    bytes: u64,
    entries: u64,
    content: PurgeContentView,
) -> PlanActionView {
    PlanActionView::Purge {
        item: item(n),
        display_path: shown(&original),
        original,
        kind,
        bytes,
        entries,
        content,
    }
}

#[test]
fn plans_have_the_shapes_of_the_contract() {
    let uninstall = PlanActionView::NativeUninstall {
        app: notes(),
        name: Some("Lumavane Notes".into()),
        version: Some("4.2.1".into()),
    };
    same(
        "plans",
        "uninstall",
        &plan(0x21, PlanKind::Uninstall, Some(label()), vec![uninstall], 0),
    );
    let cleanup = vec![
        PlanActionView::Quarantine {
            item: item(0x31),
            path: cache(),
            display_path: shown(&cache()),
            kind: ObjectKind::Directory,
            category: Category::Cache,
            class: Classification::VerifiedTransient,
            bytes: 48_000,
            entries: 12,
        },
        PlanActionView::Quarantine {
            item: item(0x32),
            path: prefs(),
            display_path: shown(&prefs()),
            kind: ObjectKind::File,
            category: Category::Settings,
            class: Classification::VerifiedAppData,
            bytes: 1_500,
            entries: 1,
        },
    ];
    same(
        "plans",
        "cleanup",
        &plan(0x22, PlanKind::Cleanup, Some(label()), cleanup, 49_500),
    );
    let restore = PlanActionView::Restore {
        item: item(0x31),
        to: cache(),
        display_path: shown(&cache()),
        kind: ObjectKind::Directory,
        bytes: 48_000,
        entries: 12,
    };
    same(
        "plans",
        "restore",
        &plan(0x22, PlanKind::Restore, None, vec![restore], 48_000),
    );
    let as_recorded = purge(
        0x31,
        cache(),
        ObjectKind::Directory,
        48_000,
        12,
        PurgeContentView::AsRecorded,
    );
    same(
        "plans",
        "purge",
        &plan(0x22, PlanKind::Purge, None, vec![as_recorded], 48_000),
    );
    let changed = vec![
        purge(
            0x31,
            cache(),
            ObjectKind::Directory,
            48_000,
            12,
            PurgeContentView::Changed {
                found: Some(FoundObject {
                    kind: ObjectKind::Directory,
                    bytes: 48_512,
                    entries: 13,
                }),
            },
        ),
        purge(
            0x32,
            prefs(),
            ObjectKind::File,
            1_500,
            1,
            PurgeContentView::Changed { found: None },
        ),
    ];
    same(
        "plans",
        "purgeChanged",
        &plan(0x22, PlanKind::Purge, None, changed, 49_500),
    );
    let package = key(InstallSource::Deb, Scope::Machine, "lumavane-notes");
    let mut apt = plan(
        0x23,
        PlanKind::Uninstall,
        Some(AppLabel {
            key: package.clone(),
            name: Some("Lumavane Notes".into()),
            version: Some("4.2.1-1".into()),
        }),
        vec![PlanActionView::NativeUninstall {
            app: package.clone(),
            name: Some("Lumavane Notes".into()),
            version: Some("4.2.1-1".into()),
        }],
        0,
    );
    apt.preview = Some(UninstallPreview {
        app: package,
        method: UninstallMethod::AptRemove,
        options: UninstallOptions {
            remove_system_settings: true,
        },
        removes: vec!["lumavane-notes".into()],
        elevation: Elevation::SystemPrompt,
        installed_for: None,
        command: None,
    });
    same("plans", "uninstallApt", &apt);
    // Windows: an MSI product of this user, whose entry lies in the machine's list.
    let product = key(
        InstallSource::Msi,
        Scope::Machine,
        "{1B2C3D4E-5F60-4172-8394-A5B6C7D8E9F0}",
    );
    let mut msi = plan(
        0x24,
        PlanKind::Uninstall,
        Some(AppLabel {
            key: product.clone(),
            name: Some("Brightmere Tasks".into()),
            version: Some("1.9.2".into()),
        }),
        vec![PlanActionView::NativeUninstall {
            app: product.clone(),
            name: Some("Brightmere Tasks".into()),
            version: Some("1.9.2".into()),
        }],
        0,
    );
    msi.preview = Some(UninstallPreview {
        app: product,
        method: UninstallMethod::WindowsMsi,
        options: UninstallOptions::default(),
        removes: vec!["Brightmere Tasks".into()],
        elevation: Elevation::None,
        installed_for: Some(InstalledFor::ThisUser),
        command: Some("msiexec.exe /x {1B2C3D4E-5F60-4172-8394-A5B6C7D8E9F0}".into()),
    });
    same("plans", "uninstallMsiOwn", &msi);
    covers(
        "plans",
        &[
            "uninstall",
            "cleanup",
            "restore",
            "purge",
            "purgeChanged",
            "uninstallApt",
            "uninstallMsiOwn",
        ],
    );
}

// ---- results ----

fn action(
    index: u32,
    kind: ActionKind,
    item_id: u128,
    path: Option<RelPath>,
    result: ActionOutcome,
    reason: Option<Reason>,
) -> ActionResultView {
    ActionResultView {
        index,
        action: kind.into(),
        item: Some(item(item_id)),
        display_path: path.as_ref().map(shown),
        path,
        result: result.into(),
        reason: reason.map(ReasonView::from),
    }
}

fn finished(result: JobResultView) -> RunOutcomeView {
    RunOutcomeView::Finished {
        result: Box::new(result),
    }
}

#[test]
fn results_have_the_shapes_of_the_contract() {
    same(
        "results",
        "declined",
        &RunOutcomeView::Declined {
            plan: plan_id(0x21),
        },
    );
    let uninstall = |outcome, native, verified_at_ms: Option<u64>, reason: Option<Reason>| {
        finished(JobResultView::Uninstall(UninstallResultView {
            job: job(0x11),
            plan: plan_id(0x21),
            outcome,
            app: label(),
            native,
            verified_removed: verified_at_ms.is_some(),
            verified_at_ms,
            reason: reason.map(ReasonView::from),
        }))
    };
    same(
        "results",
        "uninstallVerified",
        &uninstall(
            JobOutcome::Completed,
            Some(NativeOutcome::Succeeded),
            Some(T),
            None,
        ),
    );
    same(
        "results",
        "uninstallFailed",
        &uninstall(
            JobOutcome::Failed,
            Some(NativeOutcome::Failed {
                exit_code: Some(1),
                message: "exit code 1".into(),
            }),
            None,
            Some(Reason::NotRemoved(NotRemoved::NativeFailed)),
        ),
    );
    same(
        "results",
        "uninstallBlocked",
        &uninstall(
            JobOutcome::Failed,
            None,
            None,
            Some(Reason::Blocked(BlockReason::Running)),
        ),
    );

    let actions = |outcome, actions, done, bytes, needs_attention| ActionsResultView {
        job: job(0x12),
        plan: plan_id(0x22),
        outcome,
        actions,
        done,
        bytes,
        needs_attention,
    };
    let cleanup = actions(
        JobOutcome::Partial,
        vec![
            action(
                0,
                ActionKind::Quarantine,
                0x31,
                Some(cache()),
                ActionOutcome::Done,
                None,
            ),
            action(
                1,
                ActionKind::Quarantine,
                0x32,
                Some(prefs()),
                ActionOutcome::Skipped,
                Some(Reason::Skip(SkipReason::Stale)),
            ),
            action(
                2,
                ActionKind::Quarantine,
                0x33,
                Some(webkit()),
                ActionOutcome::Done,
                Some(Reason::NeedsAttention),
            ),
        ],
        2,
        68_000,
        vec![item(0x33)],
    );
    same(
        "results",
        "cleanupPartial",
        &finished(JobResultView::Cleanup(cleanup)),
    );
    // Nothing moved because a program runs from the folder: skipped with its reason, not failed.
    let in_use = actions(
        JobOutcome::Skipped,
        vec![action(
            0,
            ActionKind::Quarantine,
            0x31,
            Some(cache()),
            ActionOutcome::Skipped,
            Some(Reason::Skip(SkipReason::InUse)),
        )],
        0,
        0,
        vec![],
    );
    same(
        "results",
        "cleanupSkipped",
        &finished(JobResultView::Cleanup(in_use)),
    );
    let restore = actions(
        JobOutcome::Completed,
        vec![action(
            0,
            ActionKind::Restore,
            0x31,
            Some(cache()),
            ActionOutcome::Done,
            Some(Reason::ChangedInRecovery),
        )],
        1,
        48_000,
        vec![],
    );
    same(
        "results",
        "restoreChanged",
        &finished(JobResultView::Restore(restore)),
    );
    let purge = actions(
        JobOutcome::Skipped,
        vec![action(
            0,
            ActionKind::Purge,
            0x31,
            None,
            ActionOutcome::Skipped,
            Some(Reason::Skip(SkipReason::Stale)),
        )],
        0,
        0,
        vec![],
    );
    same(
        "results",
        "purgeSkipped",
        &finished(JobResultView::Purge(purge)),
    );
    covers(
        "results",
        &[
            "declined",
            "uninstallVerified",
            "uninstallFailed",
            "uninstallBlocked",
            "cleanupPartial",
            "cleanupSkipped",
            "restoreChanged",
            "purgeSkipped",
        ],
    );
}

// ---- recovery and history ----

#[allow(clippy::too_many_arguments)]
fn entry(
    n: u128,
    state: EntryState,
    name: Option<&str>,
    category: Category,
    original: RelPath,
    kind: ObjectKind,
    bytes: u64,
    entries: u64,
) -> RecoveryEntryView {
    RecoveryEntryView {
        item: item(n),
        state,
        app: notes(),
        app_name: name.map(String::from),
        category,
        display_path: shown(&original),
        original,
        kind,
        bytes,
        entries,
        quarantined_at_ms: T,
        plan: plan_id(0x22),
    }
}

#[test]
fn the_recovery_folder_and_the_history_have_the_shapes_of_the_contract() {
    let whole = || {
        entry(
            0x31,
            EntryState::Committed,
            Some("Lumavane Notes"),
            Category::Cache,
            cache(),
            ObjectKind::Directory,
            48_000,
            12,
        )
    };
    let journal = RecoveryView {
        source: RecoverySource::Journal,
        items: vec![
            whole(),
            entry(
                0x32,
                EntryState::NeedsAttention,
                None,
                Category::Settings,
                prefs(),
                ObjectKind::File,
                1_500,
                1,
            ),
        ],
        unreadable: vec![],
        orphans: vec!["not-an-item".into()],
    };
    same("recovery", "journal", &journal);
    let manifests = RecoveryView {
        source: RecoverySource::Manifests,
        items: vec![whole()],
        unreadable: vec![item(0x33).to_string()],
        orphans: vec![],
    };
    same("recovery", "manifests", &manifests);

    let row = |index, action: ActionKind, result: ActionOutcome, reason: Option<&str>, item| {
        HistoryActionView {
            index,
            action: action.into(),
            result: result.into(),
            reason: reason.map(String::from),
            item,
            display_path: match action {
                ActionKind::NativeUninstall => None,
                _ if index == 0 => Some("~/Library/Caches/com.example.lumavane.notes".into()),
                _ => Some("~/Library/Preferences/com.example.lumavane.notes.plist".into()),
            },
        }
    };
    let history = HistoryView {
        jobs: vec![
            HistoryJobView {
                id: job(0x13),
                kind: JobKindView::Reconcile,
                plan: None,
                state: JobState::Running,
                outcome: None,
                started_at_ms: T + 2_000,
                finished_at_ms: None,
                app: None,
                actions: vec![],
            },
            HistoryJobView {
                id: job(0x12),
                kind: JobKindView::Cleanup,
                plan: Some(plan_id(0x22)),
                state: JobState::Finished,
                outcome: Some(JobOutcome::Partial),
                started_at_ms: T + 1_000,
                finished_at_ms: Some(T + 1_500),
                app: Some(label()),
                actions: vec![
                    row(
                        0,
                        ActionKind::Quarantine,
                        ActionOutcome::Done,
                        None,
                        Some(item(0x31)),
                    ),
                    row(
                        1,
                        ActionKind::Quarantine,
                        ActionOutcome::Skipped,
                        Some("stale"),
                        None,
                    ),
                ],
            },
            HistoryJobView {
                id: job(0x11),
                kind: JobKindView::Uninstall,
                plan: Some(plan_id(0x21)),
                state: JobState::Finished,
                outcome: Some(JobOutcome::Completed),
                started_at_ms: T,
                finished_at_ms: Some(T + 600),
                app: Some(label()),
                actions: vec![row(
                    0,
                    ActionKind::NativeUninstall,
                    ActionOutcome::Done,
                    None,
                    None,
                )],
            },
        ],
    };
    same("recovery", "history", &history);
    covers("recovery", &["journal", "manifests", "history"]);
}

// ---- settings, about, updates ----

#[test]
fn settings_and_about_have_the_shapes_of_the_contract() {
    // Automatic updates are on until the person turns them off.
    assert!(Settings::default().automatic_updates);
    same("settings", "defaults", &Settings::default());
    let change: SettingsChange =
        serde_json::from_value(contract("settings")["change"].clone()).unwrap();
    let changed = Settings::default().with(change);
    same("settings", "changed", &changed);
    // What is not named stays, and an unknown name is refused.
    let one: SettingsChange = serde_json::from_value(json!({ "appearance": "light" })).unwrap();
    assert_eq!(
        changed.with(one),
        Settings {
            automatic_updates: false,
            appearance: Appearance::Light
        }
    );
    assert!(serde_json::from_value::<SettingsChange>(json!({ "telemetry": true })).is_err());
    // The stored file reads back.
    let stored: Settings = serde_json::from_value(contract("settings")["changed"].clone()).unwrap();
    assert_eq!(stored, changed);

    let about = |links: Vec<LinkId>, documents: Vec<DocumentId>| AboutInfo {
        name: "SpiderCleaner".into(),
        version: "0.1.0".into(),
        tagline: None,
        license_name: "MIT".into(),
        year: 2026,
        links,
        documents,
    };
    same(
        "settings",
        "about",
        &about(
            vec![],
            vec![
                DocumentId::License,
                DocumentId::WhatsNew,
                DocumentId::ThirdParty,
            ],
        ),
    );
    same(
        "settings",
        "aboutWithLinks",
        &about(
            vec![
                LinkId::Help,
                LinkId::Feedback,
                LinkId::Website,
                LinkId::Source,
                LinkId::Privacy,
                LinkId::Releases,
            ],
            vec![
                DocumentId::License,
                DocumentId::WhatsNew,
                DocumentId::ThirdParty,
            ],
        ),
    );
    same(
        "settings",
        "document",
        &AboutDocument {
            document: DocumentId::License,
            text: "MIT License\n\nCopyright (c) 2026 Fahed Alhammadi\n".into(),
        },
    );
    covers(
        "settings",
        &[
            "defaults",
            "change",
            "changed",
            "about",
            "aboutWithLinks",
            "document",
        ],
    );

    // What the window sends for a link or a document reads as the value.
    assert_eq!(
        serde_json::from_value::<LinkId>(json!("releases")).unwrap(),
        LinkId::Releases
    );
    assert_eq!(
        serde_json::from_value::<DocumentId>(json!("whats-new")).unwrap(),
        DocumentId::WhatsNew
    );
    assert!(serde_json::from_value::<LinkId>(json!("https://example.com")).is_err());
}

#[test]
fn the_states_of_the_updater_have_the_shapes_of_the_contract() {
    let version = || String::from("0.2.0");
    let states = vec![
        UpdateStateView::Unsupported {
            reason: UpdateUnsupportedReason::DevelopmentBuild,
        },
        UpdateStateView::Idle {
            last_checked_at_ms: None,
        },
        UpdateStateView::Idle {
            last_checked_at_ms: Some(T),
        },
        UpdateStateView::Checking { manual: true },
        UpdateStateView::UpToDate { checked_at_ms: T },
        UpdateStateView::Available { version: version() },
        UpdateStateView::Downloading {
            version: version(),
            downloaded_bytes: 1_048_576,
            total_bytes: None,
        },
        UpdateStateView::Downloading {
            version: version(),
            downloaded_bytes: 1_048_576,
            total_bytes: Some(8_388_608),
        },
        UpdateStateView::Ready { version: version() },
        UpdateStateView::Failed {
            step: UpdateStep::Download,
            last_checked_at_ms: Some(T),
        },
    ];
    same("updates", "states", &states);
    covers("updates", &["states"]);
}
