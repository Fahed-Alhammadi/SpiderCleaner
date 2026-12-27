//! The logic against a made-up Windows: a list of entries in memory, a script that says when
//! the entry goes away and when the uninstaller ends, and a record of every start.

use super::*;
use crate::ports::{MsiInstance, RunningUninstall};
use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER};
use spidercleaner_platform::scripted::TestClock;
use std::sync::Mutex;

const CODE: &str = "{A1B2C3D4-1111-2222-3333-444455556666}";
const FOLDER: &str = r"C:\Program Files\Example Notes";

/// What the made-up uninstaller does, on the clock of slept milliseconds.
#[derive(Debug, Clone, Default)]
struct Script {
    /// When the entry leaves the registry. `None`: never.
    key_gone_at: Option<u64>,
    /// When the uninstaller ends. `None`: never.
    ends_at: Option<u64>,
    exit_code: Option<i32>,
    saw_everything: bool,
    /// What a look at the install folder finds, from which moment on. The last one that has
    /// begun counts. Before the first: `NotEmpty`.
    dir: Vec<(u64, DirState)>,
    /// From when on the registry cannot be read.
    registry_fails_at: Option<u64>,
    /// When the person asks to stop the wait.
    cancel_at: Option<u64>,
}

#[derive(Default)]
struct State {
    entries: Vec<RawEntry>,
    entries_error: Option<QueryError>,
    msix: Option<Result<Vec<MsixPackage>, QueryError>>,
    launch_error: Option<LaunchError>,
    script: Script,
    launches: Vec<(Launch, bool)>,
    /// What the made-up Windows says about SpiderCleaner's own rights. `None`: not elevated.
    elevated: Option<Result<bool, QueryError>>,
    launched_key: Option<EntryKey>,
    dir_looks: Vec<String>,
    slept_ms: u64,
    cancel: Option<CancelToken>,
    /// What the made-up Windows names as its folders for programs of all users.
    program_files: Vec<String>,
    /// Every folder whose identity was asked for.
    chain_looks: Vec<String>,
    /// What the made-up Windows Installer says about a product code (in upper case). A code
    /// that is not in here is a product for all users, as its place in the list says.
    msi: BTreeMap<String, Result<Vec<MsiInstance>, QueryError>>,
    /// Every product code Windows Installer was asked about.
    msi_asked: Vec<String>,
    /// How often the uninstall entries were read.
    entries_read: usize,
    /// The pictures the made-up Windows has, by file and number: width, height, points.
    icons: BTreeMap<(String, i32), (u32, u32, Vec<u8>)>,
    /// Every picture that was asked for: file, number, size.
    icons_asked: Vec<(String, i32, u32)>,
}

#[derive(Default)]
struct FakeSystem {
    state: Arc<Mutex<State>>,
}

struct FakeRunning {
    state: Arc<Mutex<State>>,
}

impl RunningUninstall for FakeRunning {
    fn poll(&mut self) -> RunState {
        let state = self.state.lock().unwrap();
        match state.script.ends_at {
            Some(at) if state.slept_ms >= at => RunState::Ended {
                exit_code: state.script.exit_code,
                saw_everything: state.script.saw_everything,
            },
            _ => RunState::Running,
        }
    }
}

impl WinSystem for FakeSystem {
    fn uninstall_entries(&self) -> Result<Vec<RawEntry>, QueryError> {
        let mut state = self.state.lock().unwrap();
        state.entries_read += 1;
        match &state.entries_error {
            Some(e) => Err(e.clone()),
            None => Ok(state.entries.clone()),
        }
    }

    fn entry_exists(&self, key: &EntryKey) -> Result<bool, QueryError> {
        let state = self.state.lock().unwrap();
        if state
            .script
            .registry_fails_at
            .is_some_and(|at| state.slept_ms >= at)
        {
            return Err(QueryError::Failed("made-up failure".into()));
        }
        Ok(state.entries.iter().any(|e| &e.key == key))
    }

    fn msix_packages(&self) -> Result<Vec<MsixPackage>, QueryError> {
        self.state
            .lock()
            .unwrap()
            .msix
            .clone()
            .unwrap_or(Err(QueryError::NotPresent))
    }

    fn dir_state(&self, path: &str) -> DirState {
        let mut state = self.state.lock().unwrap();
        state.dir_looks.push(path.to_owned());
        let now = state.slept_ms;
        state
            .script
            .dir
            .iter()
            .rev()
            .find(|(at, _)| now >= *at)
            .map_or(DirState::NotEmpty, |(_, found)| *found)
    }

    fn launch(
        &self,
        permit: &MutationPermit,
        launch: &Launch,
        may_ask_for_rights: bool,
        cancel: &CancelToken,
    ) -> Result<Box<dyn RunningUninstall>, LaunchError> {
        if permit.scope() != PermitScope::Sandbox {
            return Err(LaunchError::PermitMismatch);
        }
        if cancel.is_cancelled() {
            return Err(LaunchError::Cancelled);
        }
        let mut state = self.state.lock().unwrap();
        state.launches.push((launch.clone(), may_ask_for_rights));
        if let Some(e) = state.launch_error.clone() {
            return Err(e);
        }
        state.cancel = Some(cancel.clone());
        Self::apply(&mut state);
        Ok(Box::new(FakeRunning {
            state: Arc::clone(&self.state),
        }))
    }

    fn is_elevated(&self) -> Result<bool, QueryError> {
        self.state
            .lock()
            .unwrap()
            .elevated
            .clone()
            .unwrap_or(Ok(false))
    }

    fn sleep_ms(&self, ms: u64) {
        let mut state = self.state.lock().unwrap();
        state.slept_ms += ms;
        Self::apply(&mut state);
    }

    fn program_files_dirs(&self) -> Vec<String> {
        self.state.lock().unwrap().program_files.clone()
    }

    fn msi_instances(&self, product_code: &str) -> Result<Vec<MsiInstance>, QueryError> {
        let mut state = self.state.lock().unwrap();
        state.msi_asked.push(product_code.to_owned());
        state
            .msi
            .get(&product_code.to_ascii_uppercase())
            .cloned()
            .unwrap_or(Ok(vec![MsiInstance::Machine]))
    }

    fn icon_rgba(&self, path: &str, index: i32, pixels: u32) -> Option<(u32, u32, Vec<u8>)> {
        let mut state = self.state.lock().unwrap();
        state.icons_asked.push((path.to_owned(), index, pixels));
        state.icons.get(&(path.to_owned(), index)).cloned()
    }

    /// On Windows the folders of the test sandbox are real, so the look is the real one. On
    /// every other system no test asks: a path of Windows names nothing there.
    fn folder_chain(&self, path: &str) -> PathLook {
        self.state.lock().unwrap().chain_looks.push(path.to_owned());
        #[cfg(windows)]
        {
            crate::look::folder_chain(path)
        }
        #[cfg(not(windows))]
        {
            PathLook::Unknown
        }
    }
}

impl FakeSystem {
    /// Lets the script act for the present moment.
    fn apply(state: &mut State) {
        let now = state.slept_ms;
        if state.script.key_gone_at.is_some_and(|at| now >= at)
            && let Some(key) = state.launched_key.clone()
        {
            state.entries.retain(|e| e.key != key);
        }
        if state.script.cancel_at.is_some_and(|at| now >= at)
            && let Some(cancel) = &state.cancel
        {
            cancel.cancel();
        }
    }
}

struct World {
    clock: Arc<TestClock>,
    system: Arc<FakeSystem>,
    adapter: WindowsAdapter,
    permit: MutationPermit,
    /// Last, so that it is dropped last: Windows cannot remove a folder while a handle
    /// into it is open.
    _tmp: tempfile::TempDir,
}

const LIMITS: WaitLimits = WaitLimits {
    poll_ms: 100,
    limit_ms: 60_000,
    settle_ms: 1_000,
    handoff_ms: 10_000,
};

fn world(entries: Vec<RawEntry>) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    let root = Arc::new(FsRoot::create_sandbox(tmp.path(), &permit).unwrap());
    let system = Arc::new(FakeSystem::default());
    system.state.lock().unwrap().entries = entries;
    let clock = Arc::new(TestClock::at(1_700_000_000_000));
    let adapter = WindowsAdapter::new(
        root,
        RelPath::root(),
        Arc::clone(&system) as Arc<dyn WinSystem>,
        Arc::clone(&clock) as Arc<dyn Clock>,
    )
    .with_limits(LIMITS);
    World {
        _tmp: tmp,
        clock,
        system,
        adapter,
        permit,
    }
}

impl World {
    fn script(&self, script: Script) {
        self.system.state.lock().unwrap().script = script;
    }

    fn slept(&self) -> u64 {
        self.system.state.lock().unwrap().slept_ms
    }

    fn launches(&self) -> Vec<(Launch, bool)> {
        self.system.state.lock().unwrap().launches.clone()
    }

    /// What the made-up Windows Installer says about one product code from now on.
    fn says(&self, product_code: &str, said: Result<Vec<MsiInstance>, QueryError>) {
        self.system
            .state
            .lock()
            .unwrap()
            .msi
            .insert(product_code.to_ascii_uppercase(), said);
    }

    fn msi_asked(&self) -> Vec<String> {
        self.system.state.lock().unwrap().msi_asked.clone()
    }

    /// Uninstalls the one entry `entry` the way the app does: the preview first, then the
    /// run. A refused preview is the answer, as it is in the app.
    fn uninstall(&self, entry: &RawEntry) -> Result<NativeOutcome, PlatformError> {
        let record = self.record_of(entry);
        match self
            .adapter
            .prepare_uninstall(&record.key, &UninstallOptions::default())
        {
            // Blocked now: the run itself must refuse too, whatever the record says.
            Ok(_) | Err(PlatformError::Blocked(_)) => {}
            Err(e) => return Err(e),
        }
        self.run(entry)
    }

    /// The run alone, without a new preview.
    fn run(&self, entry: &RawEntry) -> Result<NativeOutcome, PlatformError> {
        self.system.state.lock().unwrap().launched_key = Some(entry.key.clone());
        let record = self.record_of(entry);
        self.adapter
            .native_uninstall(&self.permit, &record, &CancelToken::new())
    }

    fn record_of(&self, entry: &RawEntry) -> AppRecord {
        let listed = listed_entry(entry, &Context::default()).unwrap().unwrap();
        // The handed record claims that nothing stands in the way. The adapter must not
        // believe it.
        AppRecord {
            blockers: Vec::new(),
            ..listed.record
        }
    }
}

fn entry(hive: Hive, name: &str, display: &str) -> RawEntry {
    RawEntry {
        key: EntryKey {
            hive,
            name: name.to_owned(),
        },
        display_name: Some(display.to_owned()),
        display_version: Some("1.2.3".to_owned()),
        publisher: Some("Example Software".to_owned()),
        uninstall_string: Some(format!(r#""{FOLDER}\uninstall.exe""#)),
        install_location: Some(FOLDER.to_owned()),
        system_component: false,
        parent_key_name: None,
        windows_installer: false,
        release_type: None,
        other_paths: Vec::new(),
        display_icon: None,
        estimated_size_kib: None,
        install_date: None,
    }
}

fn notes() -> RawEntry {
    entry(Hive::CurrentUser, "ExampleNotes", "Example Notes")
}

fn key(source: InstallSource, scope: Scope, id: &str) -> AppKey {
    AppKey {
        source,
        scope,
        id: AppId::new(id).unwrap(),
    }
}

fn failed_message(outcome: &NativeOutcome) -> (&Option<i32>, &str) {
    match outcome {
        NativeOutcome::Failed { exit_code, message } => (exit_code, message.as_str()),
        other => panic!("not a failure: {other:?}"),
    }
}

// ---- the list ----

#[test]
fn entries_of_all_three_places_are_listed_with_their_scope_and_identifier() {
    let w = world(vec![
        entry(Hive::LocalMachine64, "ExampleNotes", "Example Notes"),
        entry(
            Hive::LocalMachine32,
            "ExampleNotes",
            "Example Notes (32-bit)",
        ),
        entry(Hive::CurrentUser, "ExampleNotes", "Example Notes for me"),
    ]);
    let inventory = w.adapter.inventory().unwrap();
    assert!(inventory.complete);
    assert_eq!(inventory.taken_at_ms, 1_700_000_000_000);
    let keys: Vec<&AppKey> = inventory.apps.iter().map(|a| &a.key).collect();
    assert_eq!(keys.len(), 3);
    let machine = key(
        InstallSource::UninstallEntry,
        Scope::Machine,
        "ExampleNotes",
    );
    let machine32 = key(
        InstallSource::UninstallEntry,
        Scope::Machine,
        r"WOW6432Node\ExampleNotes",
    );
    let user = key(
        InstallSource::UninstallEntry,
        Scope::CurrentUser,
        "ExampleNotes",
    );
    assert_eq!(inventory.find(&machine).unwrap().name, "Example Notes");
    assert_eq!(
        inventory.find(&machine32).unwrap().name,
        "Example Notes (32-bit)"
    );
    assert_eq!(inventory.find(&user).unwrap().name, "Example Notes for me");
    for app in &inventory.apps {
        assert!(app.blockers.is_empty(), "{app:?}");
        assert_eq!(app.version.as_deref(), Some("1.2.3"));
        assert_eq!(app.publisher.as_deref(), Some("Example Software"));
    }
    // An entry of the machine gets no "needs an administrator" blocker: its uninstaller asks
    // by itself.
    assert_eq!(
        w.adapter.detail(&machine).unwrap().method,
        Some(UninstallMethod::WindowsUninstaller)
    );
    assert_eq!(
        w.adapter.detail(&machine).unwrap().location.as_deref(),
        Some(FOLDER)
    );
}

#[test]
fn every_hidden_kind_stays_out_of_the_list() {
    let mut system_component = entry(Hive::LocalMachine64, "Part", "A Part Of Windows");
    system_component.system_component = true;
    let mut child = entry(Hive::LocalMachine64, "Child", "A Child");
    child.parent_key_name = Some("OperatingSystem".into());
    let mut update = entry(Hive::LocalMachine64, "KB123", "An Update");
    update.release_type = Some("Security Update".into());
    let mut nameless = entry(Hive::LocalMachine64, "Nameless", "");
    nameless.display_name = None;
    let blank = entry(Hive::CurrentUser, "Blank", "   ");
    let w = world(vec![
        system_component,
        child,
        update,
        nameless,
        blank,
        notes(),
    ]);
    let inventory = w.adapter.inventory().unwrap();
    assert!(inventory.complete);
    assert_eq!(inventory.apps.len(), 1);
    assert_eq!(inventory.apps[0].name, "Example Notes");
    // An empty parent or release type is the same as none.
    let mut plain = notes();
    plain.parent_key_name = Some(String::new());
    plain.release_type = Some("  ".into());
    assert_eq!(
        world(vec![plain]).adapter.inventory().unwrap().apps.len(),
        1
    );
}

#[test]
fn an_msi_product_is_named_by_its_product_code_and_removed_by_it() {
    let mut product = entry(Hive::LocalMachine32, CODE, "Example Suite");
    product.windows_installer = true;
    // Whatever its string says, the product code of the key name is what counts.
    product.uninstall_string = Some("cmd /c echo no".into());
    let mut not_a_code = entry(Hive::LocalMachine64, "ExampleTool", "Example Tool");
    not_a_code.windows_installer = true;
    not_a_code.uninstall_string = Some(format!("MsiExec.exe /I{CODE}"));
    let w = world(vec![product.clone(), not_a_code]);
    let suite = key(InstallSource::Msi, Scope::Machine, CODE);
    let detail = w.adapter.detail(&suite).unwrap();
    assert!(detail.read_only.is_empty());
    assert_eq!(detail.method, Some(UninstallMethod::WindowsMsi));
    // The other entry says it is an MSI product and its key is no product code: it is a plain
    // entry. Its string hands the removal to Windows Installer by a product code, and which
    // product that is cannot be known from this entry: it is listed only.
    let tool = key(InstallSource::UninstallEntry, Scope::Machine, "ExampleTool");
    let detail = w.adapter.detail(&tool).unwrap();
    assert_eq!(detail.method, None);
    assert_eq!(detail.read_only, [ReadOnlyReason::UnsafeUninstallCommand]);

    w.script(Script {
        key_gone_at: Some(300),
        ends_at: Some(300),
        exit_code: Some(0),
        saw_everything: true,
        dir: vec![(300, DirState::Gone)],
        ..Script::default()
    });
    assert_eq!(w.uninstall(&product), Ok(NativeOutcome::Succeeded));
    assert_eq!(
        w.launches(),
        [(
            Launch::Msi {
                product_code: CODE.to_owned()
            },
            true
        )]
    );
}

#[test]
fn the_deny_list_and_unreadable_commands_make_an_entry_read_only() {
    let mut no_string = entry(Hive::CurrentUser, "NoString", "No Uninstaller");
    no_string.uninstall_string = None;
    let mut empty_string = entry(Hive::CurrentUser, "EmptyString", "Empty Uninstaller");
    empty_string.uninstall_string = Some("  ".into());
    let mut shell = entry(Hive::CurrentUser, "Shell", "Shell Uninstaller");
    shell.uninstall_string = Some(r"cmd.exe /c rd /s /q C:\Example".into());
    let mut relative = entry(Hive::LocalMachine64, "Relative", "Relative Uninstaller");
    relative.uninstall_string = Some("uninstall.exe".into());
    let own = entry(Hive::CurrentUser, "SpiderCleaner", "SpiderCleaner");
    let runtime = entry(
        Hive::LocalMachine32,
        "Microsoft EdgeWebView",
        "Microsoft Edge WebView2 Runtime",
    );
    let edge = entry(Hive::LocalMachine32, "Microsoft Edge", "Microsoft Edge");
    let mut shield = entry(
        Hive::LocalMachine64,
        "Shield",
        "Example Endpoint Protection",
    );
    shield.uninstall_string = Some("powershell -File remove.ps1".into());
    let all = vec![
        no_string,
        empty_string,
        shell,
        relative,
        own,
        runtime,
        edge,
        shield,
    ];
    let w = world(all.clone());
    let expect: &[(&str, &[ReadOnlyReason], &[BlockReason])] = &[
        (
            "No Uninstaller",
            &[ReadOnlyReason::NoUninstaller],
            &[BlockReason::UnsupportedSource],
        ),
        (
            "Empty Uninstaller",
            &[ReadOnlyReason::NoUninstaller],
            &[BlockReason::UnsupportedSource],
        ),
        (
            "Shell Uninstaller",
            &[ReadOnlyReason::UnsafeUninstallCommand],
            &[BlockReason::UnsupportedSource],
        ),
        (
            "Relative Uninstaller",
            &[ReadOnlyReason::UnsafeUninstallCommand],
            &[BlockReason::UnsupportedSource],
        ),
        (
            "SpiderCleaner",
            &[ReadOnlyReason::Denied(BlockReason::SelfOrRuntime)],
            &[BlockReason::SelfOrRuntime],
        ),
        (
            "Microsoft Edge WebView2 Runtime",
            &[ReadOnlyReason::Denied(BlockReason::SelfOrRuntime)],
            &[BlockReason::SelfOrRuntime],
        ),
        (
            "Microsoft Edge",
            &[ReadOnlyReason::Denied(BlockReason::SystemComponent)],
            &[BlockReason::SystemComponent],
        ),
        (
            "Example Endpoint Protection",
            &[
                ReadOnlyReason::Denied(BlockReason::SecurityProduct),
                ReadOnlyReason::UnsafeUninstallCommand,
            ],
            &[BlockReason::SecurityProduct, BlockReason::UnsupportedSource],
        ),
    ];
    let inventory = w.adapter.inventory().unwrap();
    assert_eq!(inventory.apps.len(), expect.len());
    for (name, read_only, blockers) in expect {
        let record = inventory.apps.iter().find(|a| a.name == *name).unwrap();
        assert_eq!(record.blockers, *blockers, "{name}");
        let detail = w.adapter.detail(&record.key).unwrap();
        assert_eq!(detail.read_only, *read_only, "{name}");
        assert_eq!(detail.method, None, "{name}");
        let preflight = w.adapter.preflight(&record.key).unwrap();
        assert_eq!(preflight.blockers, *blockers, "{name}");
        // No preview and no uninstall for any of them, and nothing is ever started.
        assert_eq!(
            w.adapter
                .prepare_uninstall(&record.key, &UninstallOptions::default()),
            Err(PlatformError::Blocked(blockers[0])),
            "{name}"
        );
    }
    for raw in &all {
        let answer = w.uninstall(raw);
        assert!(
            matches!(answer, Err(PlatformError::Blocked(_))),
            "{:?}: {answer:?}",
            raw.display_name
        );
    }
    assert!(w.launches().is_empty());
    assert_eq!(w.slept(), 0);
}

#[test]
fn msix_packages_are_listed_and_never_offered() {
    let package = |family: &str, name: Option<&str>| MsixPackage {
        family_name: family.to_owned(),
        full_name: format!("{family}_1.0.0.0_x64"),
        display_name: name.map(str::to_owned),
        publisher: Some("Example Software".into()),
        version: Some("1.0.0.0".into()),
        framework: false,
        non_removable: false,
    };
    let w = world(vec![notes()]);
    w.system.state.lock().unwrap().msix = Some(Ok(vec![
        package("Example.Notes_abc123", Some("Example Notes Store")),
        package("Example.Nameless_abc123", None),
        MsixPackage {
            framework: true,
            ..package("Example.Framework_abc123", Some("A Framework"))
        },
        MsixPackage {
            non_removable: true,
            ..package("Example.Fixed_abc123", Some("A Fixed Part"))
        },
    ]));
    let inventory = w.adapter.inventory().unwrap();
    assert!(inventory.complete);
    assert_eq!(inventory.apps.len(), 3);
    let store = key(
        InstallSource::Msix,
        Scope::CurrentUser,
        "Example.Notes_abc123",
    );
    let record = inventory.find(&store).unwrap();
    assert_eq!(record.name, "Example Notes Store");
    assert_eq!(record.blockers, [BlockReason::UnsupportedSource]);
    let detail = w.adapter.detail(&store).unwrap();
    assert_eq!(detail.read_only, [ReadOnlyReason::Msix]);
    assert_eq!(detail.method, None);
    let nameless = key(
        InstallSource::Msix,
        Scope::CurrentUser,
        "Example.Nameless_abc123",
    );
    assert_eq!(
        inventory.find(&nameless).unwrap().name,
        "Example.Nameless_abc123"
    );
    assert_eq!(
        w.adapter
            .native_uninstall(&w.permit, record, &CancelToken::new()),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert!(w.launches().is_empty());
}

#[test]
fn a_missing_msix_list_is_an_answer_and_a_failed_one_makes_the_list_incomplete() {
    let w = world(vec![notes()]);
    // The default of the made-up system: "not present".
    assert!(w.adapter.inventory().unwrap().complete);
    w.system.state.lock().unwrap().msix = Some(Err(QueryError::PermissionDenied));
    let inventory = w.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert_eq!(inventory.apps.len(), 1);
}

#[test]
fn a_registry_that_cannot_be_read_is_never_an_empty_system() {
    let w = world(vec![notes()]);
    let user = key(
        InstallSource::UninstallEntry,
        Scope::CurrentUser,
        "ExampleNotes",
    );
    w.system.state.lock().unwrap().entries_error = Some(QueryError::PermissionDenied);
    let inventory = w.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert!(inventory.apps.is_empty());
    // Asked about one application, the answer is the error and not "not installed".
    let refused = PlatformError::Query(QueryError::PermissionDenied);
    assert_eq!(w.adapter.preflight(&user), Err(refused.clone()));
    assert_eq!(w.adapter.detail(&user).map(|_| ()), Err(refused.clone()));
    assert_eq!(w.uninstall(&notes()), Err(refused));
    assert!(w.launches().is_empty());
    w.system.state.lock().unwrap().entries_error = Some(QueryError::NotImplemented);
    assert_eq!(w.adapter.inventory(), Err(PlatformError::NotImplemented));
}

#[test]
fn an_entry_that_cannot_be_named_makes_the_list_incomplete() {
    let odd = entry(Hive::CurrentUser, "Odd Name ", "Odd");
    let long = entry(Hive::CurrentUser, &"x".repeat(600), "Long");
    let w = world(vec![odd, long, notes()]);
    let inventory = w.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert_eq!(inventory.apps.len(), 1);
}

#[test]
fn the_same_key_twice_is_one_read_only_record() {
    // The same product code in both views of the machine.
    let mut a = entry(Hive::LocalMachine64, CODE, "Example Suite");
    a.windows_installer = true;
    let mut b = entry(Hive::LocalMachine32, CODE, "Example Suite");
    b.windows_installer = true;
    let w = world(vec![a.clone(), b]);
    let inventory = w.adapter.inventory().unwrap();
    assert_eq!(inventory.apps.len(), 1);
    assert_eq!(inventory.apps[0].blockers, [BlockReason::UnsupportedSource]);
    let detail = w.adapter.detail(&inventory.apps[0].key).unwrap();
    assert_eq!(detail.read_only, [ReadOnlyReason::Duplicate]);
    assert_eq!(
        w.uninstall(&a),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert!(w.launches().is_empty());
}

#[test]
fn every_reading_has_a_higher_generation() {
    let w = world(vec![notes()]);
    let first = w.adapter.inventory().unwrap().generation;
    let second = w.adapter.inventory().unwrap().generation;
    let user = key(
        InstallSource::UninstallEntry,
        Scope::CurrentUser,
        "ExampleNotes",
    );
    let third = w.adapter.preflight(&user).unwrap().inventory_generation;
    assert!(first < second && second < third);
}

#[test]
fn text_from_the_registry_is_cleaned_before_it_is_shown() {
    let mut odd = notes();
    odd.display_name = Some("  Example\r\nNotes\u{7}  ".into());
    odd.display_version = Some("   ".into());
    odd.publisher = Some("x".repeat(1000));
    let w = world(vec![odd]);
    let record = &w.adapter.inventory().unwrap().apps[0];
    assert_eq!(record.name, "Example  Notes");
    assert_eq!(record.version, None);
    assert_eq!(record.publisher.as_ref().unwrap().chars().count(), 256);
}

#[test]
fn the_adapter_says_what_it_is() {
    let w = world(vec![]);
    assert_eq!(w.adapter.kind(), AdapterKind::System);
    assert_eq!(w.adapter.platform(), Platform::Windows);
    assert!(w.adapter.home().is_root());
    assert!(w.adapter.access_gaps().is_empty());
    fn shared<T: PlatformAdapter + Send + Sync>() {}
    shared::<WindowsAdapter>();
}

// ---- the preview ----

#[test]
fn the_preview_names_the_application_and_who_may_be_asked() {
    let w = world(vec![
        notes(),
        entry(Hive::LocalMachine64, "ExampleNotes", "Example Notes"),
    ]);
    let user = key(
        InstallSource::UninstallEntry,
        Scope::CurrentUser,
        "ExampleNotes",
    );
    let machine = key(
        InstallSource::UninstallEntry,
        Scope::Machine,
        "ExampleNotes",
    );
    let options = UninstallOptions::default();
    let preview = w.adapter.prepare_uninstall(&user, &options).unwrap();
    assert_eq!(preview.method, UninstallMethod::WindowsUninstaller);
    assert_eq!(preview.removes, ["Example Notes"]);
    assert_eq!(preview.elevation, Elevation::None);
    assert_eq!(
        w.adapter
            .prepare_uninstall(&machine, &options)
            .unwrap()
            .elevation,
        Elevation::UninstallerMayAsk
    );
    let missing = key(InstallSource::UninstallEntry, Scope::Machine, "Missing");
    assert_eq!(
        w.adapter.prepare_uninstall(&missing, &options),
        Err(PlatformError::NotFound)
    );
    // A preview starts nothing.
    assert!(w.launches().is_empty());
}

// ---- the uninstall ----

fn gone_and_ended(at: u64) -> Script {
    Script {
        key_gone_at: Some(at),
        ends_at: Some(at),
        exit_code: Some(0),
        saw_everything: true,
        dir: vec![(at, DirState::Gone)],
        ..Script::default()
    }
}

#[test]
fn the_exact_program_and_arguments_are_started_once_and_never_with_more_rights_for_a_user_entry() {
    let mut app = notes();
    app.uninstall_string = Some(format!(
        r#""{FOLDER}\unins000.exe" /LOG="C:\My Logs\u.log" -x"#
    ));
    let w = world(vec![app.clone()]);
    w.script(gone_and_ended(0));
    assert_eq!(w.uninstall(&app), Ok(NativeOutcome::Succeeded));
    assert_eq!(
        w.launches(),
        [(
            Launch::Program {
                program: format!(r"{FOLDER}\unins000.exe"),
                args: vec![r"/LOG=C:\My Logs\u.log".to_owned(), "-x".to_owned()],
            },
            false
        )]
    );
    // The key was gone at the first look: nothing was waited for.
    assert_eq!(w.slept(), 0);

    let machine = entry(Hive::LocalMachine32, "ExampleNotes", "Example Notes");
    let w = world(vec![machine.clone()]);
    w.script(gone_and_ended(0));
    assert_eq!(w.uninstall(&machine), Ok(NativeOutcome::Succeeded));
    assert!(w.launches()[0].1, "an entry of the machine may ask");
}

#[test]
fn a_cancel_before_the_start_starts_nothing() {
    let w = world(vec![notes()]);
    let cancel = CancelToken::new();
    cancel.cancel();
    let record = w.record_of(&notes());
    assert_eq!(
        w.adapter.native_uninstall(&w.permit, &record, &cancel),
        Ok(NativeOutcome::Cancelled)
    );
    assert!(w.launches().is_empty());
}

#[test]
fn an_application_that_is_not_in_the_list_any_more_is_not_found() {
    let w = world(vec![]);
    assert_eq!(w.uninstall(&notes()), Err(PlatformError::NotFound));
    assert!(w.launches().is_empty());
}

#[test]
fn an_entry_that_changed_into_a_refused_one_is_blocked_whatever_the_record_says() {
    // The record was made when the entry was fine. Now its string names a shell.
    let fine = notes();
    let mut now = notes();
    now.uninstall_string = Some(r"C:\Windows\System32\cmd.exe /c del /q C:\*".into());
    let w = world(vec![now]);
    assert_eq!(
        w.uninstall(&fine),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert!(w.launches().is_empty());
}

#[test]
fn every_way_a_start_can_fail_has_its_answer_and_nothing_else_is_tried() {
    // `Ok(None)`: cancelled. `Ok(Some(code))`: a failure with that exit code.
    type Expected = Result<Option<Option<i32>>, PlatformError>;
    let cases: &[(LaunchError, Expected)] = &[
        (LaunchError::Cancelled, Ok(None)),
        (LaunchError::NotFound, Ok(Some(None))),
        (LaunchError::PermissionDenied, Ok(Some(None))),
        (LaunchError::NeedsMoreRights, Ok(Some(None))),
        (LaunchError::NetworkDrive, Ok(Some(None))),
        (LaunchError::Os(193), Ok(Some(Some(193)))),
        (
            LaunchError::PermitMismatch,
            Err(PlatformError::PermitMismatch),
        ),
        (
            LaunchError::NotImplemented,
            Err(PlatformError::NotImplemented),
        ),
    ];
    for (error, expected) in cases {
        let w = world(vec![notes()]);
        w.system.state.lock().unwrap().launch_error = Some(error.clone());
        let answer = w.uninstall(&notes());
        match expected {
            Ok(None) => assert_eq!(answer, Ok(NativeOutcome::Cancelled), "{error:?}"),
            Ok(Some(code)) => {
                let outcome = answer.unwrap();
                let (exit_code, message) = failed_message(&outcome);
                assert_eq!(exit_code, code, "{error:?}");
                assert!(message.starts_with("Nothing was started"), "{message}");
            }
            Err(e) => assert_eq!(answer, Err(e.clone()), "{error:?}"),
        }
        // One start, no second method, no wait, and the entry is untouched.
        assert_eq!(w.launches().len(), 1, "{error:?}");
        assert_eq!(w.slept(), 0, "{error:?}");
        assert_eq!(w.adapter.inventory().unwrap().apps.len(), 1);
    }
}

#[test]
fn the_wait_ends_when_the_key_is_gone_and_the_folder_too() {
    // Gone late: the uninstaller copies itself, the first program ends at once, and the copy
    // removes everything 4 seconds later.
    let w = world(vec![notes()]);
    w.script(Script {
        key_gone_at: Some(4_000),
        ends_at: Some(4_200),
        exit_code: Some(0),
        saw_everything: true,
        dir: vec![(4_100, DirState::Gone)],
        ..Script::default()
    });
    assert_eq!(w.uninstall(&notes()), Ok(NativeOutcome::Succeeded));
    assert_eq!(w.slept(), 4_200);
    // The folder the entry named was looked at, and only that one.
    let looks = w.system.state.lock().unwrap().dir_looks.clone();
    assert!(!looks.is_empty() && looks.iter().all(|p| p == FOLDER));
    // The application is not in the list any more.
    assert!(w.adapter.inventory().unwrap().apps.is_empty());
}

#[test]
fn an_empty_folder_counts_as_removed_and_an_entry_without_a_folder_needs_no_look() {
    let w = world(vec![notes()]);
    w.script(Script {
        dir: vec![(0, DirState::Empty)],
        ..gone_and_ended(200)
    });
    assert_eq!(w.uninstall(&notes()), Ok(NativeOutcome::Succeeded));

    let mut no_folder = notes();
    no_folder.install_location = None;
    let w = world(vec![no_folder.clone()]);
    w.script(Script {
        dir: Vec::new(),
        ..gone_and_ended(200)
    });
    assert_eq!(w.uninstall(&no_folder), Ok(NativeOutcome::Succeeded));
    assert!(w.system.state.lock().unwrap().dir_looks.is_empty());
}

#[test]
fn files_that_are_still_on_their_way_out_are_waited_for() {
    let w = world(vec![notes()]);
    w.script(Script {
        dir: vec![(900, DirState::Gone)],
        ..gone_and_ended(200)
    });
    assert_eq!(w.uninstall(&notes()), Ok(NativeOutcome::Succeeded));
    assert_eq!(w.slept(), 900);
}

#[test]
fn a_key_that_is_gone_with_files_left_is_removed_and_the_folder_is_for_the_leftover_scan() {
    let w = world(vec![notes()]);
    w.script(Script {
        dir: Vec::new(),
        ..gone_and_ended(200)
    });
    // The entry is the system's record: it is gone, so the application is removed. What is
    // still in the folder is a leftover, not a failed uninstall.
    assert_eq!(w.uninstall(&notes()), Ok(NativeOutcome::Succeeded));
    // The files got the settle time to go away, and no longer.
    assert_eq!(w.slept(), 200 + LIMITS.settle_ms);
}

// ---- what stays behind ----

fn notes_key() -> AppKey {
    key(
        InstallSource::UninstallEntry,
        Scope::CurrentUser,
        "ExampleNotes",
    )
}

/// Uninstalls `entry` with an uninstaller that removes its key and leaves its folder.
fn uninstall_leaving_the_folder(w: &World, entry: &RawEntry) {
    w.script(Script {
        dir: Vec::new(),
        ..gone_and_ended(0)
    });
    assert_eq!(w.uninstall(entry), Ok(NativeOutcome::Succeeded));
}

#[test]
fn nothing_is_recorded_for_an_application_this_adapter_did_not_uninstall() {
    let w = world(vec![notes()]);
    assert_eq!(
        w.adapter.recorded_traces(&notes_key()),
        Ok(RecordedTraces::default())
    );
    // Gone from the list without us: still nothing.
    w.system.state.lock().unwrap().entries.clear();
    assert_eq!(
        w.adapter.recorded_traces(&notes_key()),
        Ok(RecordedTraces::default())
    );
}

#[test]
fn a_folder_for_all_users_that_stayed_is_named_with_the_reason_and_never_offered() {
    let w = world(vec![notes()]);
    w.system.state.lock().unwrap().program_files =
        vec![r"C:\Program Files".into(), r"C:\Program Files (x86)".into()];
    uninstall_leaving_the_folder(&w, &notes());
    let traces = w.adapter.recorded_traces(&notes_key()).unwrap();
    assert_eq!(traces.names, ["Example Notes", "Example Software"]);
    assert_eq!(
        traces.install_dir,
        Some(RecordedDir::Outside(OutsideLeftover {
            display_path: FOLDER.to_owned(),
            reason: OutsideReason::NeedsAdministrator,
        }))
    );
    // Gone or empty: there is nothing to tell.
    for state in [DirState::Gone, DirState::Empty, DirState::Unknown] {
        w.script(Script {
            dir: vec![(0, state)],
            ..gone_and_ended(0)
        });
        assert_eq!(
            w.adapter.recorded_traces(&notes_key()).unwrap().install_dir,
            None,
            "{state:?}"
        );
    }
}

#[test]
fn a_folder_in_another_place_is_named_as_such_and_system_folders_are_never_named() {
    for (location, expected) in [
        (
            r"D:\Games\Example Notes",
            Some(OutsideReason::OtherLocation),
        ),
        (
            r"C:\Program Files (x86)\Vendor\Example",
            Some(OutsideReason::NeedsAdministrator),
        ),
        // The folder for all users itself, a folder directly on a drive: never "the folder
        // of one application".
        (r"C:\Program Files", None),
        (r"C:\Windows", None),
        (r"D:\Games", None),
    ] {
        let mut app = notes();
        app.install_location = Some(location.into());
        let w = world(vec![app.clone()]);
        w.system.state.lock().unwrap().program_files =
            vec![r"C:\Program Files".into(), r"C:\Program Files (x86)".into()];
        uninstall_leaving_the_folder(&w, &app);
        let found = match w.adapter.recorded_traces(&notes_key()).unwrap().install_dir {
            Some(RecordedDir::Outside(outside)) => Some(outside.reason),
            Some(RecordedDir::Below { .. }) => panic!("{location} was offered"),
            None => None,
        };
        assert_eq!(found, expected, "{location}");
    }
}

#[test]
fn an_application_that_is_listed_again_has_no_record() {
    let w = world(vec![notes()]);
    uninstall_leaving_the_folder(&w, &notes());
    assert!(
        w.adapter
            .recorded_traces(&notes_key())
            .unwrap()
            .install_dir
            .is_some()
    );
    w.system.state.lock().unwrap().entries.push(notes());
    assert_eq!(
        w.adapter.recorded_traces(&notes_key()),
        Ok(RecordedTraces::default())
    );
}

#[test]
fn paths_are_compared_name_by_name_without_letter_case() {
    let p = |text: &str| parts(text);
    assert_eq!(p(r"C:\Users\Me\App"), ["c:", "users", "me", "app"]);
    let base = p(r"C:\Users\Me");
    assert_eq!(
        below(&p(r"c:\USERS\me\App\Sub"), &base),
        Some(&p(r"app\sub")[..])
    );
    assert_eq!(below(&base, &base), None);
    assert_eq!(below(&p(r"C:\Users\Meow\App"), &base), None);
    assert_eq!(below(&p(r"C:\Users"), &base), None);
    assert!(overlap(&p(r"C:\A\B"), &p(r"c:\a\b")));
    assert!(overlap(&p(r"C:\A\B\C"), &p(r"C:\A\B")));
    assert!(overlap(&p(r"C:\A"), &p(r"C:\A\B")));
    assert!(!overlap(&p(r"C:\A\B"), &p(r"C:\A\Bee")));
    assert!(!overlap(&p(r"C:\A\B"), &p(r"D:\A\B")));
}

/// The rules for the folder below the user's own programs need paths of Windows: the profile
/// of these tests is the test folder, and an entry names a folder in it by its full path.
#[cfg(windows)]
mod below_the_profile {
    use super::*;
    use std::fs;

    fn profile(w: &World) -> String {
        w._tmp.path().to_string_lossy().into_owned()
    }

    /// The full path of a folder below the made-up user's programs, made on the disk with one
    /// file in it.
    fn installed(w: &World, below_programs: &str) -> String {
        let path = format!(r"{}\AppData\Local\Programs\{below_programs}", profile(w));
        fs::create_dir_all(&path).unwrap();
        fs::write(format!(r"{path}\left.txt"), b"left").unwrap();
        path
    }

    /// `Example Notes` with `location` as its install folder and its uninstaller in that
    /// folder, as an installer writes it.
    fn at(location: &str) -> RawEntry {
        at_with(location, location)
    }

    /// The same with the install folder written as `written` and the uninstaller in `folder`.
    fn at_with(written: &str, folder: &str) -> RawEntry {
        let mut app = notes();
        app.install_location = Some(written.to_owned());
        app.uninstall_string = Some(format!(r#""{folder}\uninstall.exe" /remove"#));
        app
    }

    /// The short form (`8.3`) of a path that is there, as Windows gives it. `None` when the
    /// volume makes no short names or the path has none.
    fn short_path(path: &str) -> Option<String> {
        let system = std::env::var_os("SystemRoot").unwrap();
        let done = std::process::Command::new(
            std::path::Path::new(&system)
                .join("System32")
                .join("cmd.exe"),
        )
        .args([
            "/d",
            "/c",
            &format!(r#"for %I in ("{path}") do @echo %~sI"#),
        ])
        .output()
        .unwrap();
        let short = String::from_utf8_lossy(&done.stdout).trim().to_owned();
        (!short.is_empty() && !short.eq_ignore_ascii_case(path) && short.contains('~'))
            .then_some(short)
    }

    fn junction(target: &str, link: &str) {
        let system = std::env::var_os("SystemRoot").unwrap();
        let done = std::process::Command::new(
            std::path::Path::new(&system)
                .join("System32")
                .join("cmd.exe"),
        )
        .args(["/d", "/c", "mklink", "/J", link, target])
        .output()
        .unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    fn other(name: &str, location: Option<&str>) -> RawEntry {
        let mut app = entry(Hive::CurrentUser, name, name);
        app.install_location = location.map(str::to_owned);
        app
    }

    /// One world: `Example Notes` installed in `below_programs`, next to `others`.
    fn after_uninstall(below_programs: &str, others: &[(&str, Option<String>)]) -> (World, String) {
        let w = world(Vec::new());
        let path = installed(&w, below_programs);
        let app = at(&path);
        let mut entries = vec![app.clone()];
        for (name, location) in others {
            let location = location
                .as_ref()
                .map(|l| l.replace("{profile}", &profile(&w)));
            entries.push(other(name, location.as_deref()));
        }
        w.system.state.lock().unwrap().entries = entries;
        uninstall_leaving_the_folder(&w, &app);
        (w, path)
    }

    fn below_dir(w: &World) -> (RelPath, bool) {
        match w.adapter.recorded_traces(&notes_key()).unwrap().install_dir {
            Some(RecordedDir::Below { path, other_owner }) => (path, other_owner),
            other => panic!("not a folder below the profile: {other:?}"),
        }
    }

    #[test]
    fn the_recorded_folder_below_the_users_programs_is_offered() {
        let (w, _) = after_uninstall(
            "Example Notes",
            &[("Elsewhere", Some(r"D:\Elsewhere\App".into()))],
        );
        let (path, other_owner) = below_dir(&w);
        assert_eq!(path.to_string(), "AppData/Local/Programs/Example Notes");
        assert!(!other_owner);
        // More than one name deep is the recorded folder too, as a whole.
        let (w, _) = after_uninstall(r"Vendor\Example Notes", &[]);
        assert_eq!(
            below_dir(&w),
            (
                RelPath::parse("AppData/Local/Programs/Vendor/Example Notes").unwrap(),
                false
            )
        );
    }

    #[test]
    fn the_text_of_the_entry_may_differ_in_case_slashes_and_quotes() {
        let w = world(Vec::new());
        let path = installed(&w, "Example Notes");
        for written in [
            path.to_uppercase(),
            path.replace('\\', "/"),
            format!("\"{path}\\\""),
            format!("{path}\\"),
        ] {
            let app = at_with(&written, &path);
            w.system.state.lock().unwrap().entries = vec![app.clone()];
            uninstall_leaving_the_folder(&w, &app);
            let (rel, other_owner) = below_dir(&w);
            assert!(!other_owner, "{written}");
            // The names are the ones the entry wrote. The engine reaches the same folder.
            assert_eq!(
                w.adapter.root().stat(&rel).unwrap().identity,
                w.adapter
                    .root()
                    .stat(&RelPath::parse("AppData/Local/Programs/Example Notes").unwrap())
                    .unwrap()
                    .identity,
                "{written}"
            );
        }
    }

    #[test]
    fn the_shared_folders_themselves_are_never_offered() {
        for location in [
            r"{profile}\AppData\Local\Programs",
            r"{profile}\AppData\Local",
            r"{profile}\AppData",
            r"{profile}",
            r"{profile}\Documents\Example",
            r"{profile}\AppData\Roaming\Example",
        ] {
            let w = world(Vec::new());
            installed(&w, "Example Notes");
            let app = at(&location.replace("{profile}", &profile(&w)));
            w.system.state.lock().unwrap().entries = vec![app.clone()];
            uninstall_leaving_the_folder(&w, &app);
            let dir = w.adapter.recorded_traces(&notes_key()).unwrap().install_dir;
            assert!(
                !matches!(dir, Some(RecordedDir::Below { .. })),
                "{location} was offered: {dir:?}"
            );
            // The profile and what holds it are not even named.
            if !location.contains("Documents") && !location.contains("Roaming") {
                assert_eq!(dir, None, "{location}");
            }
        }
    }

    #[test]
    fn another_installed_entry_in_around_or_at_the_folder_protects_it() {
        let cases: [(&str, &str, Option<String>); 6] = [
            (
                "the same folder",
                "Example Notes",
                Some(r"{profile}\AppData\Local\Programs\Example Notes".into()),
            ),
            (
                "the same in another case",
                "Example Notes",
                Some(r"{profile}\APPDATA\local\programs\EXAMPLE NOTES\".into()),
            ),
            (
                "a folder inside",
                "Example Notes",
                Some(r"{profile}\AppData\Local\Programs\Example Notes\plugins\x".into()),
            ),
            (
                "a folder around",
                r"Vendor\Example Notes",
                Some(r"{profile}\AppData\Local\Programs\Vendor".into()),
            ),
            (
                "the folder of all programs",
                "Example Notes",
                Some(r"{profile}\AppData\Local\Programs".into()),
            ),
            (
                "a location that is no path",
                "Example Notes",
                Some(r"%LOCALAPPDATA%\Programs\Example Notes".into()),
            ),
        ];
        for (what, ours, theirs) in cases {
            let (w, _) = after_uninstall(ours, &[("OtherApp", theirs)]);
            assert!(below_dir(&w).1, "{what}");
        }
        // Entries that say nothing about a folder, or name another one, do not.
        let (w, _) = after_uninstall(
            "Example Notes",
            &[
                ("NoLocation", None),
                (
                    "Sibling",
                    Some(r"{profile}\AppData\Local\Programs\Example Notes 2".into()),
                ),
                ("Empty", Some("  ".into())),
            ],
        );
        assert!(!below_dir(&w).1);
    }

    #[test]
    fn a_hidden_entry_counts_and_a_registry_that_cannot_be_read_protects_everything() {
        let (w, path) = after_uninstall("Example Notes", &[]);
        assert!(!below_dir(&w).1);
        // A part of the system that the list does not show names the folder.
        let mut hidden = other("HiddenPart", Some(&path));
        hidden.system_component = true;
        w.system.state.lock().unwrap().entries.push(hidden);
        assert!(below_dir(&w).1);
    }

    #[test]
    fn the_same_folder_under_its_short_name_is_found_by_what_it_is() {
        let w = world(Vec::new());
        let path = installed(&w, "Example Notes Long Name");
        let short = format!(r"{}\AppData\Local\Programs\EXAMPL~1", profile(&w));
        if !std::path::Path::new(&short).join("left.txt").is_file() {
            println!("note: this volume makes no short names, nothing to test");
            return;
        }
        let app = at(&path);
        w.system.state.lock().unwrap().entries = vec![
            app.clone(),
            other("ShortName", Some(&format!(r"{short}\sub"))),
        ];
        uninstall_leaving_the_folder(&w, &app);
        assert!(
            below_dir(&w).1,
            "the short name was not seen as the same folder"
        );
    }

    #[test]
    fn a_link_in_the_way_of_another_entry_counts_as_a_claim() {
        let w = world(Vec::new());
        let path = installed(&w, "Example Notes");
        // `Programs\Alias` is a junction to the folder. Another entry is installed "there".
        let alias = format!(r"{}\AppData\Local\Programs\Alias", profile(&w));
        let system = std::env::var_os("SystemRoot").unwrap();
        let done = std::process::Command::new(
            std::path::Path::new(&system)
                .join("System32")
                .join("cmd.exe"),
        )
        .args(["/d", "/c", "mklink", "/J", &alias, &path])
        .output()
        .unwrap();
        assert!(done.status.success());
        let app = at(&path);
        w.system.state.lock().unwrap().entries = vec![
            app.clone(),
            other("ThroughALink", Some(&format!(r"{alias}\sub"))),
        ];
        uninstall_leaving_the_folder(&w, &app);
        assert!(below_dir(&w).1);
    }

    /// One world: `Example Notes` in `below_programs`, removed, next to the entries `others`
    /// makes from the profile path.
    fn next_to(below_programs: &str, others: impl Fn(&str) -> Vec<RawEntry>) -> World {
        let w = world(Vec::new());
        let path = installed(&w, below_programs);
        let app = at(&path);
        let mut entries = vec![app.clone()];
        entries.extend(others(&profile(&w)));
        w.system.state.lock().unwrap().entries = entries;
        uninstall_leaving_the_folder(&w, &app);
        w
    }

    /// An installed entry that names no install folder, as nine of ten real entries do.
    fn without_location(name: &str) -> RawEntry {
        let mut app = other(name, None);
        app.uninstall_string = None;
        app
    }

    #[test]
    fn an_entry_that_names_only_its_uninstaller_protects_the_folder_it_lies_in() {
        // A shared vendor folder: the removed program named `Programs\Vendor` itself, and
        // another program of the vendor lives in it and names only its uninstaller.
        let w = next_to("Vendor", |profile| {
            let mut tool = without_location("OtherTool");
            tool.uninstall_string = Some(format!(
                r#""{profile}\AppData\Local\Programs\Vendor\Other Tool\uninstall.exe" /S"#
            ));
            vec![tool]
        });
        assert_eq!(
            below_dir(&w),
            (
                RelPath::parse("AppData/Local/Programs/Vendor").unwrap(),
                true
            )
        );
        // Without quotes, with a space in the path, as many installers write it.
        let w = next_to("Example Notes", |profile| {
            let mut tool = without_location("Plugin");
            tool.uninstall_string = Some(format!(
                r"{profile}\AppData\Local\Programs\Example Notes\plugin\unins000.exe /SILENT"
            ));
            vec![tool]
        });
        assert!(below_dir(&w).1);
        // An uninstaller in a folder next to it claims nothing.
        let w = next_to("Example Notes", |profile| {
            let mut tool = without_location("Sibling");
            tool.uninstall_string = Some(format!(
                r#""{profile}\AppData\Local\Programs\Example Notes 2\uninstall.exe""#
            ));
            // Directly in the folder of all programs, and on the drive: no folder of one
            // application, and not ours.
            let mut loose = without_location("Loose");
            loose.uninstall_string = Some(format!(
                r#""{profile}\AppData\Local\Programs\setup-uninstall.exe""#
            ));
            let mut top = without_location("Top");
            top.uninstall_string = Some(r"C:\unins000.exe".into());
            vec![tool, loose, top]
        });
        assert!(!below_dir(&w).1);
    }

    #[test]
    fn an_icon_or_another_value_in_the_folder_protects_it() {
        for value in [
            r"{profile}\AppData\Local\Programs\Example Notes\app.exe,0",
            r#""{profile}\AppData\Local\Programs\Example Notes\app.ico""#,
            r#""{profile}\AppData\Local\Programs\Example Notes\bin\tool.exe" --modify"#,
            // Behind a variable: found as text.
            r"%LOCALAPPDATA%\Programs\Example Notes\app.exe,-2",
            // Inside an argument of a program that lies elsewhere.
            r#"C:\Windows\System32\rundll32.exe "C:\Users\Someone\AppData\Local\Programs\Example Notes\u.dll",Run"#,
        ] {
            let w = next_to("Example Notes", |profile| {
                let mut tool = without_location("Named");
                tool.other_paths = vec![value.replace("{profile}", profile)];
                vec![tool]
            });
            assert!(below_dir(&w).1, "{value}");
        }
        // The same as an uninstall string.
        let w = next_to("Example Notes", |_| {
            let mut tool = without_location("Variable");
            tool.uninstall_string =
                Some(r#""%LocalAppData%\programs\EXAMPLE NOTES\unins000.exe" /x"#.into());
            vec![tool]
        });
        assert!(below_dir(&w).1);
        // A value that names another folder protects nothing.
        let w = next_to("Example Notes", |profile| {
            let mut tool = without_location("Elsewhere");
            tool.other_paths = vec![
                format!(r"{profile}\AppData\Local\Programs\Example Notes Pro\app.exe,0"),
                r"C:\Program Files\Other\other.ico".into(),
                "not a path".into(),
            ];
            vec![tool]
        });
        assert!(!below_dir(&w).1);
    }

    #[test]
    fn a_folder_the_entrys_own_uninstaller_did_not_lie_in_is_never_offered() {
        // An entry of the current user is text any program can write. This one names the
        // folder of something else (`Programs\Python`) and has its uninstaller elsewhere.
        // The program that really lives there names no path at all, so nothing else could
        // protect it.
        let w = world(Vec::new());
        let path = installed(&w, "Python");
        fs::create_dir_all(format!(r"{path}\Python313")).unwrap();
        let app = at_with(&path, r"C:\Users\Public\Downloads\Fake Tool");
        w.system.state.lock().unwrap().entries = vec![app.clone(), without_location("Python 3.13")];
        uninstall_leaving_the_folder(&w, &app);
        assert_eq!(
            below_dir(&w),
            (
                RelPath::parse("AppData/Local/Programs/Python").unwrap(),
                true
            )
        );
        // An uninstaller in a folder inside the named one is the application's own.
        let w = world(Vec::new());
        let path = installed(&w, "Example Notes");
        let app = at_with(&path, &format!(r"{path}\uninstall"));
        w.system.state.lock().unwrap().entries = vec![app.clone()];
        uninstall_leaving_the_folder(&w, &app);
        assert!(!below_dir(&w).1);
        // One in a folder that only starts with the same letters is not.
        let w = world(Vec::new());
        let path = installed(&w, "Example Notes");
        let app = at_with(&path, &format!("{path} Tools"));
        w.system.state.lock().unwrap().entries = vec![app.clone()];
        uninstall_leaving_the_folder(&w, &app);
        assert!(below_dir(&w).1);
    }

    #[test]
    fn the_folder_of_an_msi_product_is_shown_and_never_offered() {
        let w = world(Vec::new());
        let path = installed(&w, "Example Notes");
        let mut app = entry(Hive::CurrentUser, CODE, "Example Notes");
        app.windows_installer = true;
        app.uninstall_string = Some(format!("MsiExec.exe /X{CODE}"));
        app.install_location = Some(path);
        w.system.state.lock().unwrap().entries = vec![app.clone()];
        uninstall_leaving_the_folder(&w, &app);
        let msi = key(InstallSource::Msi, Scope::CurrentUser, CODE);
        match w.adapter.recorded_traces(&msi).unwrap().install_dir {
            Some(RecordedDir::Below { other_owner, .. }) => assert!(other_owner),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn another_entry_through_the_short_name_of_the_profile_is_the_same_folder() {
        let w = world(Vec::new());
        let Some(short) = short_path(&profile(&w)) else {
            println!("note: the profile folder of this test has no short name, nothing to test");
            return;
        };
        assert!(!short.eq_ignore_ascii_case(&profile(&w)));
        for (what, make) in [
            (
                "its install folder",
                Box::new(|short: &str| {
                    other(
                        "ShortProfile",
                        Some(&format!(r"{short}\AppData\Local\Programs\Example Notes")),
                    )
                }) as Box<dyn Fn(&str) -> RawEntry>,
            ),
            (
                "a folder inside that is not there",
                Box::new(|short: &str| {
                    other(
                        "ShortInside",
                        Some(&format!(
                            r"{short}\AppData\Local\Programs\Example Notes\gone\x"
                        )),
                    )
                }),
            ),
            (
                "the folder around",
                Box::new(|short: &str| {
                    other(
                        "ShortAround",
                        Some(&format!(r"{short}\AppData\Local\Programs")),
                    )
                }),
            ),
            (
                "its uninstaller",
                Box::new(|short: &str| {
                    let mut tool = without_location("ShortUninstaller");
                    // The last names in their short form too, so that no text gives it away.
                    tool.uninstall_string = Some(format!(
                        r#""{short}\AppData\Local\PROGRA~1\EXAMPL~1\unins000.exe""#
                    ));
                    tool
                }),
            ),
        ] {
            let w = world(Vec::new());
            let path = installed(&w, "Example Notes");
            let short = short_path(&profile(&w)).unwrap();
            if what == "its uninstaller"
                && !std::path::Path::new(&format!(r"{short}\AppData\Local\PROGRA~1\EXAMPL~1"))
                    .is_dir()
            {
                println!("note: no short names below the profile, {what} not tested");
                continue;
            }
            let app = at(&path);
            w.system.state.lock().unwrap().entries = vec![app.clone(), make(&short)];
            uninstall_leaving_the_folder(&w, &app);
            assert!(below_dir(&w).1, "{what}");
        }
    }

    #[test]
    fn another_entry_through_a_junction_outside_the_profile_is_the_same_folder() {
        // As `C:\Documents and Settings` leads to `C:\Users` on every Windows.
        let elsewhere = tempfile::tempdir().unwrap();
        let w = world(Vec::new());
        let path = installed(&w, "Example Notes");
        let alias = format!(r"{}\alias", elsewhere.path().display());
        junction(&profile(&w), &alias);
        let app = at(&path);
        let mut by_uninstaller = without_location("AliasUninstaller");
        by_uninstaller.uninstall_string = Some(format!(
            r#""{alias}\AppData\Local\Programs\Example Notes\sub\unins000.exe""#
        ));
        for theirs in [
            other(
                "Alias",
                Some(&format!(r"{alias}\AppData\Local\Programs\Example Notes")),
            ),
            other("AliasAround", Some(&format!(r"{alias}\AppData\Local"))),
            other("AliasProfile", Some(&alias)),
        ] {
            let name = theirs.key.name.clone();
            w.system.state.lock().unwrap().entries = vec![app.clone(), theirs];
            uninstall_leaving_the_folder(&w, &app);
            assert!(below_dir(&w).1, "{name}");
        }
        // A junction to another place claims nothing.
        let other_place = tempfile::tempdir().unwrap();
        let aside = format!(r"{}\aside", elsewhere.path().display());
        junction(&other_place.path().to_string_lossy(), &aside);
        w.system.state.lock().unwrap().entries = vec![
            app.clone(),
            other("Aside", Some(&format!(r"{aside}\Programs\Example Notes"))),
        ];
        uninstall_leaving_the_folder(&w, &app);
        assert!(!below_dir(&w).1);
        // The junction goes before the folders: a temporary folder is removed with what a
        // junction in it points to on some versions of the library.
        fs::remove_dir(&alias).unwrap();
        fs::remove_dir(&aside).unwrap();
    }

    #[test]
    fn a_folder_that_cannot_be_compared_counts_as_a_claim() {
        // A drive that is not there names nothing of ours: no claim.
        let w = next_to("Example Notes", |_| {
            vec![other("OtherDrive", Some(r"Q:\Nowhere\App"))]
        });
        let claimed = below_dir(&w).1;
        let asked = w.system.state.lock().unwrap().chain_looks.clone();
        assert!(asked.iter().any(|p| p == r"Q:\Nowhere\App"), "{asked:?}");
        if !std::path::Path::new(r"Q:\").exists() {
            assert!(!claimed);
        }
    }
}

#[test]
fn a_folder_that_cannot_be_read_never_counts_as_gone() {
    let w = world(vec![notes()]);
    w.script(Script {
        dir: vec![(0, DirState::Unknown)],
        ..gone_and_ended(200)
    });
    let outcome = w.uninstall(&notes()).unwrap();
    let (_, message) = failed_message(&outcome);
    assert!(message.contains("could not be read"), "{message}");

    // An install folder that is no usable path is never looked at, and is no success either.
    for location in [r"C:\", r"\\server\share\Example", r"%ProgramFiles%\Example"] {
        let mut odd = notes();
        odd.install_location = Some(location.into());
        let w = world(vec![odd.clone()]);
        w.script(gone_and_ended(0));
        let outcome = w.uninstall(&odd).unwrap();
        let (_, message) = failed_message(&outcome);
        assert!(message.contains("cannot be checked"), "{message}");
        assert!(w.system.state.lock().unwrap().dir_looks.is_empty());
    }
}

#[test]
fn an_uninstaller_that_ended_with_an_error_and_left_the_key_is_a_failure_after_a_short_wait() {
    // It said itself that it failed: nothing more will happen.
    for (code, saw_everything) in [(2, true), (1, false)] {
        let w = world(vec![notes()]);
        w.script(Script {
            ends_at: Some(500),
            exit_code: Some(code),
            saw_everything,
            ..Script::default()
        });
        let outcome = w.uninstall(&notes()).unwrap();
        let (exit_code, message) = failed_message(&outcome);
        assert_eq!(*exit_code, Some(code));
        assert!(message.contains("still in the list"), "{message}");
        assert!(
            message.ends_with("It may have been cancelled."),
            "{message}"
        );
        assert_eq!(w.slept(), 500 + LIMITS.settle_ms, "{code:?}");
        assert_eq!(w.adapter.inventory().unwrap().apps.len(), 1);
    }
}

#[test]
fn an_uninstaller_that_ended_well_and_left_the_key_may_have_handed_the_work_on() {
    // Everything that was started has ended, without an error, and the entry is still there.
    // The work may be going on in a program that was already running (a launcher, a
    // service), so the registry is watched for a longer, separate time.
    for code in [Some(0), None] {
        // The entry goes 5 seconds later: removed, and seen.
        let w = world(vec![notes()]);
        w.script(Script {
            key_gone_at: Some(5_000),
            ends_at: Some(500),
            exit_code: code,
            saw_everything: true,
            dir: vec![(5_000, DirState::Gone)],
            ..Script::default()
        });
        assert_eq!(w.uninstall(&notes()), Ok(NativeOutcome::Succeeded));
        assert_eq!(w.slept(), 5_000);

        // The entry never goes: after the longer time a sentence that names both causes.
        let w = world(vec![notes()]);
        w.script(Script {
            ends_at: Some(500),
            exit_code: code,
            saw_everything: true,
            ..Script::default()
        });
        let outcome = w.uninstall(&notes()).unwrap();
        let (exit_code, message) = failed_message(&outcome);
        assert_eq!(*exit_code, code);
        assert!(message.contains("still in the list"), "{message}");
        assert!(
            message.contains("handed the work to another program"),
            "{message}"
        );
        assert!(message.contains("Look again later"), "{message}");
        assert_eq!(w.slept(), 500 + LIMITS.handoff_ms, "{code:?}");
        const { assert!(LIMITS.handoff_ms > LIMITS.settle_ms) };
        const { assert!(LIMITS.handoff_ms < LIMITS.limit_ms) };
    }
    // The person can end that wait. The answer says so and claims nothing.
    let w = world(vec![notes()]);
    w.script(Script {
        ends_at: Some(500),
        exit_code: Some(0),
        saw_everything: true,
        cancel_at: Some(2_000),
        ..Script::default()
    });
    let outcome = w.uninstall(&notes()).unwrap();
    let (_, message) = failed_message(&outcome);
    assert!(message.ends_with("The wait was stopped."), "{message}");
    assert_eq!(w.slept(), 2_000);
}

#[test]
fn a_first_program_that_ended_well_without_its_children_seen_is_waited_for_to_the_limit() {
    // Started with more rights: only the first program is watched. It ended with 0, so a copy
    // may be at work. The key goes after 20 seconds.
    let w = world(vec![notes()]);
    w.script(Script {
        key_gone_at: Some(20_000),
        ends_at: Some(100),
        exit_code: Some(0),
        saw_everything: false,
        dir: vec![(20_000, DirState::Gone)],
        ..Script::default()
    });
    assert_eq!(w.uninstall(&notes()), Ok(NativeOutcome::Succeeded));
    assert_eq!(w.slept(), 20_000);

    // And when the key never goes: the limit, then an honest "not verified".
    let w = world(vec![notes()]);
    w.script(Script {
        ends_at: Some(100),
        exit_code: Some(0),
        saw_everything: false,
        ..Script::default()
    });
    let outcome = w.uninstall(&notes()).unwrap();
    let (exit_code, message) = failed_message(&outcome);
    assert_eq!(*exit_code, Some(0));
    assert!(message.contains("may still be running"), "{message}");
    assert_eq!(w.slept(), LIMITS.limit_ms);
}

#[test]
fn an_uninstaller_that_never_ends_is_left_running_and_reported_as_not_verified() {
    let w = world(vec![notes()]);
    w.script(Script::default());
    let outcome = w.uninstall(&notes()).unwrap();
    let (exit_code, message) = failed_message(&outcome);
    assert_eq!(*exit_code, None);
    assert!(
        message.contains("still running after 1 minutes"),
        "{message}"
    );
    assert!(message.contains("Not verified"), "{message}");
    assert_eq!(w.slept(), LIMITS.limit_ms);
}

#[test]
fn a_key_that_is_gone_while_the_uninstaller_shows_its_last_window_is_judged_after_a_moment() {
    let w = world(vec![notes()]);
    w.script(Script {
        key_gone_at: Some(300),
        ends_at: None,
        dir: vec![(300, DirState::Gone)],
        ..Script::default()
    });
    assert_eq!(w.uninstall(&notes()), Ok(NativeOutcome::Succeeded));
    assert_eq!(w.slept(), 300 + LIMITS.settle_ms);
}

#[test]
fn restart_and_cancel_codes_have_their_own_answers() {
    for code in [3010, 1641] {
        // With the key gone and with the key still there.
        for key_gone_at in [Some(0), None] {
            let w = world(vec![notes()]);
            w.script(Script {
                key_gone_at,
                ends_at: Some(0),
                exit_code: Some(code),
                saw_everything: true,
                dir: vec![(0, DirState::NotEmpty)],
                ..Script::default()
            });
            assert_eq!(w.uninstall(&notes()), Ok(NativeOutcome::NeedsRestart));
        }
    }
    let w = world(vec![notes()]);
    w.script(Script {
        ends_at: Some(0),
        exit_code: Some(1602),
        saw_everything: true,
        ..Script::default()
    });
    assert_eq!(w.uninstall(&notes()), Ok(NativeOutcome::Cancelled));
    // 1602 with the key gone is not a cancel: the application is gone.
    let w = world(vec![notes()]);
    w.script(Script {
        exit_code: Some(1602),
        ..gone_and_ended(0)
    });
    assert_eq!(w.uninstall(&notes()), Ok(NativeOutcome::Succeeded));
}

#[test]
fn a_registry_that_fails_during_the_wait_is_not_verified() {
    let w = world(vec![notes()]);
    w.script(Script {
        ends_at: Some(200),
        exit_code: Some(0),
        saw_everything: true,
        registry_fails_at: Some(100),
        ..Script::default()
    });
    let outcome = w.uninstall(&notes()).unwrap();
    let (exit_code, message) = failed_message(&outcome);
    assert_eq!(*exit_code, Some(0));
    assert!(message.contains("registry could not be read"), "{message}");
}

#[test]
fn a_cancel_during_the_wait_ends_the_wait_and_claims_nothing() {
    let w = world(vec![notes()]);
    w.script(Script {
        cancel_at: Some(700),
        ..Script::default()
    });
    let outcome = w.uninstall(&notes()).unwrap();
    let (exit_code, message) = failed_message(&outcome);
    assert_eq!(*exit_code, None);
    assert!(message.contains("was not stopped"), "{message}");
    assert_eq!(w.slept(), 700);
    assert_eq!(w.launches().len(), 1);
}

#[test]
fn the_standard_wait_is_thirty_minutes() {
    assert_eq!(WaitLimits::STANDARD.limit_ms, 30 * 60 * 1000);
    assert_eq!(WaitLimits::STANDARD.handoff_ms, 3 * 60 * 1000);
    const { assert!(WaitLimits::STANDARD.poll_ms >= 100) };
    const { assert!(WaitLimits::STANDARD.settle_ms < WaitLimits::STANDARD.limit_ms) };
}

/// A sandbox root never takes a permit for real folders. A debug build cannot make such a
/// permit at all, so this test exists only in a release test build.
#[cfg(not(debug_assertions))]
#[test]
fn a_permit_for_real_folders_does_not_fit_a_sandbox_root() {
    use spidercleaner_core::RELEASE_IDENTIFIER;
    let w = world(vec![notes()]);
    let real = BuildSafety::current(RELEASE_IDENTIFIER)
        .real_roots_permit()
        .unwrap();
    let record = w.record_of(&notes());
    assert_eq!(
        w.adapter
            .native_uninstall(&real, &record, &CancelToken::new()),
        Err(PlatformError::PermitMismatch)
    );
    assert!(w.launches().is_empty());
}

// ---- what the reviewers found ----

const DENIED_CODE: &str = "{99999999-AAAA-BBBB-CCCC-000000000001}";

/// A product for all users that is never offered: a security product by its name.
fn endpoint_protection() -> RawEntry {
    let mut product = entry(
        Hive::LocalMachine64,
        DENIED_CODE,
        "Example Endpoint Protection",
    );
    product.windows_installer = true;
    product
}

#[test]
fn an_entry_cannot_borrow_the_product_code_of_another_product() {
    // An entry of the current user with a harmless name whose string names the product code
    // of the security product.
    let mut game = entry(Hive::CurrentUser, "FreeGame", "Free Game");
    game.uninstall_string = Some(format!("MsiExec.exe /X{DENIED_CODE}"));
    // An entry of the current user that is simply named like that product code.
    let mut twin = entry(Hive::CurrentUser, DENIED_CODE, "Harmless Twin");
    twin.windows_installer = true;
    // The same in another letter case: product codes are compared without it.
    let mut lower = entry(
        Hive::CurrentUser,
        &DENIED_CODE.to_ascii_lowercase(),
        "Harmless Twin In Lower Case",
    );
    lower.windows_installer = true;
    // An entry of the machine with such a string is listed only too.
    let mut wrapper = entry(Hive::LocalMachine64, "Wrapper", "Example Wrapper");
    wrapper.uninstall_string = Some(format!("MsiExec.exe /I{DENIED_CODE}"));
    let all = [game, twin, lower, wrapper];
    let mut entries = vec![endpoint_protection()];
    entries.extend(all.iter().cloned());
    let w = world(entries);

    let product = key(InstallSource::Msi, Scope::Machine, DENIED_CODE);
    assert_eq!(
        w.adapter.detail(&product).unwrap().read_only,
        [ReadOnlyReason::Denied(BlockReason::SecurityProduct)]
    );
    for raw in &all {
        let record = w.record_of(raw);
        let detail = w.adapter.detail(&record.key).unwrap();
        assert_eq!(
            detail.read_only,
            [ReadOnlyReason::UnsafeUninstallCommand],
            "{:?}",
            raw.display_name
        );
        assert_eq!(detail.method, None);
        assert_eq!(
            w.adapter
                .prepare_uninstall(&record.key, &UninstallOptions::default()),
            Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
        );
        assert_eq!(
            w.uninstall(raw),
            Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
        );
    }
    assert!(w.launches().is_empty(), "{:?}", w.launches());
}

#[test]
fn a_hidden_product_of_the_machine_also_keeps_its_code_from_a_user_entry() {
    // The product for all users is a part of the system and not shown. Its code is taken all
    // the same.
    let mut hidden = endpoint_protection();
    hidden.display_name = Some("Example Platform Component".into());
    hidden.system_component = true;
    hidden.key.hive = Hive::LocalMachine32;
    let mut twin = entry(Hive::CurrentUser, DENIED_CODE, "Harmless Twin");
    twin.windows_installer = true;
    let w = world(vec![hidden, twin.clone()]);
    assert_eq!(w.adapter.inventory().unwrap().apps.len(), 1);
    assert_eq!(
        w.uninstall(&twin),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert!(w.launches().is_empty());
}

/// An MSI entry in the current user's own list, under a product code no product of the
/// machine has. The Windows 11 test machine did not write such an entry for a product of one
/// user (it wrote it into the machine's list: architecture 13.18), but any program of the
/// user can write one, and an older Windows Installer may. What this protects: it is removed
/// by the code of its own key, it never gets more rights, and what Windows Installer says
/// about that code is not even asked.
#[test]
fn an_msi_entry_in_the_users_own_list_is_removed_by_its_code_and_never_with_more_rights() {
    let mut own = entry(Hive::CurrentUser, CODE, "Example Per-User Suite");
    own.windows_installer = true;
    // Whatever the made-up Windows Installer would say, for the machine or nothing at all.
    for said in [
        Ok(vec![MsiInstance::Machine]),
        Ok(vec![MsiInstance::UserUnmanaged]),
        Ok(Vec::new()),
        Err(QueryError::Failed("no answer".into())),
    ] {
        let w = world(vec![own.clone(), endpoint_protection()]);
        w.says(CODE, said.clone());
        let user = key(InstallSource::Msi, Scope::CurrentUser, CODE);
        let record = w.adapter.inventory().unwrap().find(&user).cloned().unwrap();
        assert!(record.blockers.is_empty(), "{said:?}");
        assert_eq!(record.installed_for, None, "{said:?}");
        let preview = w
            .adapter
            .prepare_uninstall(&user, &UninstallOptions::default())
            .unwrap();
        assert_eq!(preview.elevation, Elevation::None);
        assert_eq!(preview.installed_for, None);
        w.script(gone_and_ended(0));
        assert_eq!(w.uninstall(&own), Ok(NativeOutcome::Succeeded));
        assert_eq!(
            w.launches(),
            [(
                Launch::Msi {
                    product_code: CODE.to_owned()
                },
                false
            )],
            "{said:?}"
        );
        // Only the product of the machine's list was asked about.
        assert!(
            w.msi_asked().iter().all(|code| code == DENIED_CODE),
            "{:?}",
            w.msi_asked()
        );
    }
}

// ---- for whom Windows Installer has a product of the machine's list ----

/// An MSI product whose entry lies in the machine's list (64-bit view), as Windows Installer
/// writes it for a product for all users and for a product of one user alike.
fn listed_product() -> RawEntry {
    let mut product = entry(Hive::LocalMachine64, CODE, "Example Suite");
    product.windows_installer = true;
    product.uninstall_string = Some(format!("MsiExec.exe /I{CODE}"));
    product
}

fn suite_key() -> AppKey {
    key(InstallSource::Msi, Scope::Machine, CODE)
}

/// Everything about one product that must be the same whatever Windows Installer says about
/// its owner, as long as it is offered: its key, the command that is shown, and the one start
/// with the flag of an entry of the machine.
fn removed_as_an_entry_of_the_machine(w: &World, product: &RawEntry) {
    let preview = w
        .adapter
        .prepare_uninstall(&suite_key(), &UninstallOptions::default())
        .unwrap();
    assert_eq!(preview.app, suite_key());
    assert_eq!(preview.method, UninstallMethod::WindowsMsi);
    assert_eq!(
        preview.command.as_deref(),
        Some(format!("msiexec.exe /x {CODE}").as_str())
    );
    w.script(gone_and_ended(0));
    assert_eq!(w.uninstall(product), Ok(NativeOutcome::Succeeded));
    assert_eq!(
        w.launches(),
        [(
            Launch::Msi {
                product_code: CODE.to_owned()
            },
            true
        )]
    );
}

#[test]
fn a_product_for_all_users_stays_exactly_as_the_place_of_its_entry_says() {
    let product = listed_product();
    let w = world(vec![product.clone()]);
    w.says(CODE, Ok(vec![MsiInstance::Machine]));
    let record = w.adapter.inventory().unwrap().find(&suite_key()).cloned();
    let record = record.unwrap();
    assert!(record.blockers.is_empty());
    assert_eq!(record.installed_for, None);
    let detail = w.adapter.detail(&suite_key()).unwrap();
    assert!(detail.read_only.is_empty());
    assert_eq!(detail.method, Some(UninstallMethod::WindowsMsi));
    let preview = w
        .adapter
        .prepare_uninstall(&suite_key(), &UninstallOptions::default())
        .unwrap();
    assert_eq!(preview.elevation, Elevation::UninstallerMayAsk);
    assert_eq!(preview.installed_for, None);
    removed_as_an_entry_of_the_machine(&w, &product);
    // It was asked about under the name of its own key.
    assert!(w.msi_asked().iter().all(|code| code == CODE));
    assert!(!w.msi_asked().is_empty());
}

#[test]
fn a_product_of_this_user_alone_is_named_so_and_gets_no_hint_about_rights() {
    let product = listed_product();
    let w = world(vec![product.clone()]);
    w.says(CODE, Ok(vec![MsiInstance::UserUnmanaged]));
    // The key is the same as for any entry of the machine's list: the place of the entry.
    let record = w.adapter.inventory().unwrap().find(&suite_key()).cloned();
    let record = record.expect("listed under the key of the machine's list");
    assert!(record.blockers.is_empty());
    assert_eq!(record.installed_for, Some(InstalledFor::ThisUser));
    let detail = w.adapter.detail(&suite_key()).unwrap();
    assert!(detail.read_only.is_empty());
    assert_eq!(detail.method, Some(UninstallMethod::WindowsMsi));
    let preview = w
        .adapter
        .prepare_uninstall(&suite_key(), &UninstallOptions::default())
        .unwrap();
    assert_eq!(preview.elevation, Elevation::None);
    assert_eq!(preview.installed_for, Some(InstalledFor::ThisUser));
    // What is started, and how, is what it was before this fact was known.
    removed_as_an_entry_of_the_machine(&w, &product);

    // Installed for this user by an administrator's policy: named as this user's. What its
    // removal asks for is not known, so the hint about rights stays.
    let w = world(vec![product.clone()]);
    w.says(CODE, Ok(vec![MsiInstance::UserManaged]));
    let record = w.adapter.inventory().unwrap().find(&suite_key()).cloned();
    assert_eq!(record.unwrap().installed_for, Some(InstalledFor::ThisUser));
    let preview = w
        .adapter
        .prepare_uninstall(&suite_key(), &UninstallOptions::default())
        .unwrap();
    assert_eq!(preview.elevation, Elevation::UninstallerMayAsk);
    assert_eq!(preview.installed_for, Some(InstalledFor::ThisUser));
    removed_as_an_entry_of_the_machine(&w, &product);
}

#[test]
fn a_product_of_another_user_is_listed_with_the_reason_and_never_started() {
    let product = listed_product();
    let w = world(vec![product.clone()]);
    // Windows Installer has it neither for all users nor for this one.
    w.says(CODE, Ok(Vec::new()));
    let record = w.adapter.inventory().unwrap().find(&suite_key()).cloned();
    let record = record.expect("still listed");
    assert_eq!(record.blockers, [BlockReason::UnsupportedSource]);
    assert_eq!(record.installed_for, Some(InstalledFor::NotThisUser));
    let detail = w.adapter.detail(&suite_key()).unwrap();
    assert_eq!(detail.read_only, [ReadOnlyReason::NotInstalledForThisUser]);
    assert_eq!(detail.method, None);
    assert_eq!(
        w.adapter
            .prepare_uninstall(&suite_key(), &UninstallOptions::default()),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert_eq!(
        w.uninstall(&product),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert!(w.launches().is_empty());

    // A product that was this user's when it was confirmed and is not at the run (it was
    // removed and another user's entry is what is left): nothing is started.
    let w = world(vec![product.clone()]);
    w.says(CODE, Ok(vec![MsiInstance::UserUnmanaged]));
    w.adapter
        .prepare_uninstall(&suite_key(), &UninstallOptions::default())
        .unwrap();
    w.says(CODE, Ok(Vec::new()));
    assert_eq!(
        w.run(&product),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert!(w.launches().is_empty());

    // The deny list still comes first: its reason is the one that is recorded.
    let w = world(vec![endpoint_protection()]);
    w.says(DENIED_CODE, Ok(Vec::new()));
    let denied = key(InstallSource::Msi, Scope::Machine, DENIED_CODE);
    assert_eq!(
        w.adapter.detail(&denied).unwrap().read_only,
        [
            ReadOnlyReason::Denied(BlockReason::SecurityProduct),
            ReadOnlyReason::NotInstalledForThisUser
        ]
    );
}

/// The confirmation named for whom the product is installed. When Windows Installer says
/// something else at the run, nothing is started: the person is asked again with the new
/// facts. A product that was this user's alone and is one for all users now would be removed
/// for everybody on the strength of a confirmation that said "This user".
#[test]
fn a_product_whose_owner_changed_since_the_confirmation_is_not_removed() {
    let product = listed_product();
    let this_user = || Ok(vec![MsiInstance::UserUnmanaged]);
    let managed = || Ok(vec![MsiInstance::UserManaged]);
    let machine = || Ok(vec![MsiInstance::Machine]);
    let unknown = || Err(QueryError::Failed("no answer".into()));
    let both = || Ok(vec![MsiInstance::Machine, MsiInstance::UserUnmanaged]);
    for (confirmed, at_the_run) in [
        (this_user(), machine()),
        (this_user(), unknown()),
        (this_user(), both()),
        (this_user(), managed()),
        (managed(), machine()),
        (managed(), this_user()),
        (machine(), this_user()),
        (machine(), managed()),
        (unknown(), this_user()),
    ] {
        let w = world(vec![product.clone()]);
        w.says(CODE, confirmed.clone());
        w.adapter
            .prepare_uninstall(&suite_key(), &UninstallOptions::default())
            .unwrap();
        w.says(CODE, at_the_run.clone());
        assert_eq!(
            w.run(&product),
            Err(PlatformError::PreviewChanged),
            "{confirmed:?} then {at_the_run:?}"
        );
        assert!(w.launches().is_empty(), "{confirmed:?} then {at_the_run:?}");
        // The older answer is used up. A new confirmation with the new facts works.
        assert_eq!(w.run(&product), Err(PlatformError::NotPrepared));
        removed_as_an_entry_of_the_machine(&w, &product);
    }
    // "For all users" and "Windows Installer did not say" show the same and mean the same:
    // a change between those two stops nothing.
    for (confirmed, at_the_run) in [
        (machine(), unknown()),
        (unknown(), machine()),
        (machine(), both()),
    ] {
        let w = world(vec![product.clone()]);
        w.says(CODE, confirmed);
        w.adapter
            .prepare_uninstall(&suite_key(), &UninstallOptions::default())
            .unwrap();
        w.says(CODE, at_the_run);
        w.script(gone_and_ended(0));
        assert_eq!(w.run(&product), Ok(NativeOutcome::Succeeded));
        assert_eq!(w.launches().len(), 1);
    }
}

/// "Could not be read" and records that disagree are never an answer. Nothing is claimed
/// about this user, and everything stays as the place of the entry says.
#[test]
fn records_that_cannot_be_read_or_disagree_change_nothing() {
    let product = listed_product();
    for said in [
        Err(QueryError::Failed("Windows Installer did not say".into())),
        Err(QueryError::PermissionDenied),
        Err(QueryError::NotPresent),
        Err(QueryError::NotImplemented),
        // For all users and for this user at once.
        Ok(vec![MsiInstance::Machine, MsiInstance::UserUnmanaged]),
        Ok(vec![MsiInstance::UserUnmanaged, MsiInstance::Machine]),
        // Twice for this user.
        Ok(vec![MsiInstance::UserUnmanaged, MsiInstance::UserManaged]),
        Ok(vec![MsiInstance::UserUnmanaged, MsiInstance::UserUnmanaged]),
        Ok(vec![
            MsiInstance::Machine,
            MsiInstance::UserManaged,
            MsiInstance::UserUnmanaged,
        ]),
    ] {
        let w = world(vec![product.clone()]);
        w.says(CODE, said.clone());
        let inventory = w.adapter.inventory().unwrap();
        // An owner that is not known does not make the list incomplete: the list is whole.
        assert!(inventory.complete, "{said:?}");
        let record = inventory.find(&suite_key()).cloned().unwrap();
        assert!(record.blockers.is_empty(), "{said:?}");
        assert_eq!(record.installed_for, None, "{said:?}");
        assert!(w.adapter.detail(&suite_key()).unwrap().read_only.is_empty());
        let preview = w
            .adapter
            .prepare_uninstall(&suite_key(), &UninstallOptions::default())
            .unwrap();
        assert_eq!(preview.elevation, Elevation::UninstallerMayAsk, "{said:?}");
        assert_eq!(preview.installed_for, None, "{said:?}");
        removed_as_an_entry_of_the_machine(&w, &product);
    }
}

#[test]
fn the_answer_of_windows_installer_is_read_into_one_owner_or_none() {
    use MsiInstance::{Machine, UserManaged, UserUnmanaged};
    assert_eq!(MsiOwner::of(&Ok(vec![])), MsiOwner::NotThisUser);
    assert_eq!(MsiOwner::of(&Ok(vec![Machine])), MsiOwner::Machine);
    assert_eq!(
        MsiOwner::of(&Ok(vec![UserUnmanaged])),
        MsiOwner::ThisUser { managed: false }
    );
    assert_eq!(
        MsiOwner::of(&Ok(vec![UserManaged])),
        MsiOwner::ThisUser { managed: true }
    );
    assert_eq!(MsiOwner::of(&Ok(vec![Machine, Machine])), MsiOwner::Unknown);
    assert_eq!(
        MsiOwner::of(&Err(QueryError::PermissionDenied)),
        MsiOwner::Unknown
    );
    // Only "this user" and "not this user" are told to the window. The rest says nothing.
    assert_eq!(MsiOwner::Unknown.installed_for(), None);
    assert_eq!(MsiOwner::Machine.installed_for(), None);
    assert_eq!(MsiOwner::default(), MsiOwner::Unknown);
    // A product nobody asked about is not known.
    assert_eq!(Context::default().msi_owner(CODE), MsiOwner::Unknown);
}

#[test]
fn only_shown_products_of_the_machines_list_are_asked_about() {
    let product = listed_product();
    // The same product code in the 32-bit view, in lower case.
    let mut lower = entry(
        Hive::LocalMachine32,
        "{b1b2c3d4-1111-2222-3333-444455556666}",
        "Example Lower",
    );
    lower.windows_installer = true;
    // Hidden, no MSI product, a key that is no product code, and an entry of the user.
    let mut hidden_product = entry(Hive::LocalMachine64, DENIED_CODE, "Example Part");
    hidden_product.windows_installer = true;
    hidden_product.system_component = true;
    let plain = entry(Hive::LocalMachine64, "ExampleTool", "Example Tool");
    let mut no_code = entry(Hive::LocalMachine64, "ExampleOther", "Example Other");
    no_code.windows_installer = true;
    no_code.uninstall_string = None;
    let mut own = entry(
        Hive::CurrentUser,
        "{C1B2C3D4-1111-2222-3333-444455556666}",
        "Example Own",
    );
    own.windows_installer = true;
    let w = world(vec![
        product,
        lower.clone(),
        hidden_product,
        plain,
        no_code,
        own,
    ]);
    // The answer is found for a key name in another letter case.
    w.says(&lower.key.name, Ok(vec![MsiInstance::UserUnmanaged]));
    let inventory = w.adapter.inventory().unwrap();
    let mut asked = w.msi_asked();
    asked.sort();
    assert_eq!(asked, [CODE.to_owned(), lower.key.name.clone()]);
    let lower_key = key(InstallSource::Msi, Scope::Machine, &lower.key.name);
    assert_eq!(
        inventory.find(&lower_key).unwrap().installed_for,
        Some(InstalledFor::ThisUser)
    );
    assert!(
        inventory
            .apps
            .iter()
            .filter(|app| app.key != lower_key)
            .all(|app| app.installed_for.is_none())
    );
}

/// The rules about rights go by the place of an entry. What Windows Installer says about a
/// product of the machine's list changes none of them.
#[test]
fn the_owner_of_a_product_changes_no_rule_about_rights() {
    let product = listed_product();
    // An entry of the current user under the same product code, and a plain one.
    let mut twin = entry(Hive::CurrentUser, CODE, "Harmless Twin");
    twin.windows_installer = true;
    for said in [
        Ok(vec![MsiInstance::UserUnmanaged]),
        Ok(vec![MsiInstance::UserManaged]),
        Ok(vec![MsiInstance::Machine]),
        Err(QueryError::Failed("no answer".into())),
    ] {
        // The entry of the user under the code of a product in the machine's list is never
        // run, also when Windows Installer has that product for this user alone.
        let w = world(vec![product.clone(), twin.clone(), notes()]);
        w.says(CODE, said.clone());
        let twin_key = key(InstallSource::Msi, Scope::CurrentUser, CODE);
        assert_eq!(
            w.adapter.detail(&twin_key).unwrap().read_only,
            [ReadOnlyReason::UnsafeUninstallCommand],
            "{said:?}"
        );
        assert_eq!(
            w.uninstall(&twin),
            Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
        );
        assert!(w.launches().is_empty());
        // A plain entry of the user never may ask for rights.
        w.script(gone_and_ended(0));
        assert_eq!(w.uninstall(&notes()), Ok(NativeOutcome::Succeeded));
        assert!(!w.launches()[0].1, "{said:?}");

        // While SpiderCleaner is elevated: the entries of the user's own list are not run,
        // and the product in the machine's list is, exactly as before. That list can be
        // written only with administrator rights, whoever the product is installed for.
        for elevated in [Ok(true), Err(QueryError::Failed("no answer".into()))] {
            let w = world(vec![product.clone(), twin.clone(), notes()]);
            w.says(CODE, said.clone());
            w.system.state.lock().unwrap().elevated = Some(elevated);
            for raw in [&twin, &notes()] {
                let record = w.record_of(raw);
                let read_only = w.adapter.detail(&record.key).unwrap().read_only;
                assert!(
                    read_only.contains(&ReadOnlyReason::ElevatedProcess),
                    "{read_only:?}"
                );
                assert_eq!(
                    w.uninstall(raw),
                    Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
                );
            }
            assert!(w.launches().is_empty());
            let detail = w.adapter.detail(&suite_key()).unwrap();
            assert!(detail.read_only.is_empty(), "{said:?}");
            removed_as_an_entry_of_the_machine(&w, &product);
        }
    }
}

#[test]
fn while_spidercleaner_is_elevated_no_entry_of_the_current_user_is_run() {
    let machine = entry(Hive::LocalMachine64, "ExampleTool", "Example Tool");
    let mut own_msi = entry(Hive::CurrentUser, CODE, "Example Per-User Suite");
    own_msi.windows_installer = true;
    // "Yes", and "Windows would not say", which counts as yes.
    for answer in [Ok(true), Err(QueryError::Failed("no answer".into()))] {
        let w = world(vec![notes(), own_msi.clone(), machine.clone()]);
        w.system.state.lock().unwrap().elevated = Some(answer.clone());
        for raw in [&notes(), &own_msi] {
            let record = w.record_of(raw);
            let listed = w.adapter.inventory().unwrap();
            assert_eq!(
                listed.find(&record.key).unwrap().blockers,
                [BlockReason::UnsupportedSource]
            );
            let detail = w.adapter.detail(&record.key).unwrap();
            assert_eq!(detail.read_only, [ReadOnlyReason::ElevatedProcess]);
            assert_eq!(detail.method, None);
            assert_eq!(
                w.uninstall(raw),
                Err(PlatformError::Blocked(BlockReason::UnsupportedSource)),
                "{answer:?}"
            );
        }
        assert!(w.launches().is_empty());
        // An entry of the machine can be written only by an administrator. It is offered.
        w.script(gone_and_ended(0));
        assert_eq!(w.uninstall(&machine), Ok(NativeOutcome::Succeeded));
        assert_eq!(w.launches().len(), 1);
    }
    // An entry that was fine when it was confirmed is refused when SpiderCleaner turns out
    // to be elevated at the run.
    let w = world(vec![notes()]);
    let record = w.record_of(&notes());
    w.adapter
        .prepare_uninstall(&record.key, &UninstallOptions::default())
        .unwrap();
    w.system.state.lock().unwrap().elevated = Some(Ok(true));
    assert_eq!(
        w.run(&notes()),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert!(w.launches().is_empty());
}

#[test]
fn only_what_was_shown_and_confirmed_is_started() {
    let app = notes();
    let record_key = |w: &World| w.record_of(&app).key;

    // No preview: nothing is started.
    let w = world(vec![app.clone()]);
    assert_eq!(w.run(&app), Err(PlatformError::NotPrepared));
    assert!(w.launches().is_empty());

    // The preview shows the program and its arguments as one line.
    let mut spaced = notes();
    spaced.uninstall_string = Some(format!(
        r#""{FOLDER}\unins000.exe" /LOG="C:\My Logs\u.log" -x"#
    ));
    let w = world(vec![spaced.clone()]);
    let preview = w
        .adapter
        .prepare_uninstall(&record_key(&w), &UninstallOptions::default())
        .unwrap();
    assert_eq!(
        preview.command.as_deref(),
        Some(format!(r#""{FOLDER}\unins000.exe" "/LOG=C:\My Logs\u.log" -x"#).as_str())
    );

    // The entry names another command at the run than the one that was shown: not started.
    let w = world(vec![app.clone()]);
    w.adapter
        .prepare_uninstall(&record_key(&w), &UninstallOptions::default())
        .unwrap();
    w.system.state.lock().unwrap().entries[0].uninstall_string =
        Some(r"C:\Users\Public\Downloads\other.exe /S".into());
    assert_eq!(w.run(&app), Err(PlatformError::PreviewChanged));
    assert!(w.launches().is_empty());
    // The preview was used up by that refusal.
    w.system.state.lock().unwrap().entries[0].uninstall_string = app.uninstall_string.clone();
    assert_eq!(w.run(&app), Err(PlatformError::NotPrepared));

    // A preview is used once.
    let w = world(vec![app.clone()]);
    w.script(Script {
        ends_at: Some(0),
        exit_code: Some(1),
        saw_everything: true,
        ..Script::default()
    });
    assert!(matches!(
        w.uninstall(&app),
        Ok(NativeOutcome::Failed { .. })
    ));
    assert_eq!(w.run(&app), Err(PlatformError::NotPrepared));
    assert_eq!(w.launches().len(), 1);

    // A preview is good for as long as a plan lives, and not longer.
    let w = world(vec![app.clone()]);
    w.adapter
        .prepare_uninstall(&record_key(&w), &UninstallOptions::default())
        .unwrap();
    w.clock.advance(PLAN_TTL_MS + 1);
    assert_eq!(w.run(&app), Err(PlatformError::NotPrepared));
    assert!(w.launches().is_empty());

    // The preview of an MSI product names the fixed command.
    let mut product = entry(Hive::LocalMachine64, CODE, "Example Suite");
    product.windows_installer = true;
    let w = world(vec![product.clone()]);
    let preview = w
        .adapter
        .prepare_uninstall(&w.record_of(&product).key, &UninstallOptions::default())
        .unwrap();
    assert_eq!(
        preview.command.as_deref(),
        Some(format!("msiexec.exe /x {CODE}").as_str())
    );
}

// ---- the picture of an application ----

mod icons {
    use super::*;
    use spidercleaner_platform::{AppIcon, IconFormat};

    const NOTES_EXE: &str = r"C:\Program Files\Example Notes\notes.exe";
    const UNINSTALLER: &str = r"C:\Program Files\Example Notes\uninstall.exe";

    /// Two by two points: red, green, blue, and one that is see-through.
    const POINTS: [u8; 16] = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 0, 0, 0, 0];

    fn notes_key() -> AppKey {
        key(
            InstallSource::UninstallEntry,
            Scope::CurrentUser,
            "ExampleNotes",
        )
    }

    impl World {
        fn has_icon(&self, path: &str, index: i32) {
            self.system
                .state
                .lock()
                .unwrap()
                .icons
                .insert((path.to_owned(), index), (2, 2, POINTS.to_vec()));
        }

        fn icons_asked(&self) -> Vec<(String, i32, u32)> {
            self.system.state.lock().unwrap().icons_asked.clone()
        }

        fn entries_read(&self) -> usize {
            self.system.state.lock().unwrap().entries_read
        }
    }

    fn png(icon: &AppIcon) {
        assert_eq!(icon.format(), IconFormat::Png);
        assert_eq!(
            AppIcon::from_bytes(icon.bytes().to_vec()).as_ref(),
            Some(icon)
        );
    }

    #[test]
    fn the_icon_comes_from_the_file_and_number_display_icon_names() {
        let w = world(vec![RawEntry {
            display_icon: Some(format!("\"{NOTES_EXE}\",-101")),
            ..notes()
        }]);
        w.has_icon(NOTES_EXE, -101);
        // The uninstaller has a picture too. It is not the one that is asked for.
        w.has_icon(UNINSTALLER, 0);
        w.adapter.inventory().unwrap();
        let read_before = w.entries_read();
        let icon = w.adapter.icon(&notes_key()).unwrap().expect("an icon");
        png(&icon);
        assert_eq!(w.icons_asked(), vec![(NOTES_EXE.to_owned(), -101, 128)]);
        // The registry is not read again for a picture, and nothing is started.
        assert_eq!(w.entries_read(), read_before);
        assert!(w.launches().is_empty());
    }

    #[test]
    fn without_display_icon_the_uninstallers_own_file_is_asked() {
        let w = world(vec![notes()]);
        w.has_icon(UNINSTALLER, 0);
        w.adapter.inventory().unwrap();
        let icon = w.adapter.icon(&notes_key()).unwrap().expect("an icon");
        png(&icon);
        assert_eq!(w.icons_asked(), vec![(UNINSTALLER.to_owned(), 0, 128)]);
    }

    #[test]
    fn a_display_icon_that_cannot_be_used_falls_back_to_the_uninstaller() {
        for unusable in [
            r"%ProgramFiles%\Example Notes\notes.exe,0",
            r"\\server\share\notes.exe",
            r"C:\Program Files\Example Notes\readme.txt",
            "notes.exe",
        ] {
            let w = world(vec![RawEntry {
                display_icon: Some(unusable.to_owned()),
                ..notes()
            }]);
            w.adapter.inventory().unwrap();
            assert_eq!(w.adapter.icon(&notes_key()).unwrap(), None, "{unusable}");
            assert_eq!(
                w.icons_asked(),
                vec![(UNINSTALLER.to_owned(), 0, 128)],
                "{unusable}"
            );
        }
    }

    #[test]
    fn an_application_that_is_only_listed_still_has_its_icon() {
        // No uninstaller at all: read-only, and the picture from `DisplayIcon`.
        let w = world(vec![RawEntry {
            uninstall_string: None,
            display_icon: Some(format!("{NOTES_EXE},0")),
            ..notes()
        }]);
        w.has_icon(NOTES_EXE, 0);
        w.adapter.inventory().unwrap();
        assert!(w.adapter.icon(&notes_key()).unwrap().is_some());
        // An uninstall string that is refused names no file that is asked for a picture.
        let w = world(vec![RawEntry {
            uninstall_string: Some(r"C:\Windows\System32\cmd.exe /c del x".to_owned()),
            ..notes()
        }]);
        w.adapter.inventory().unwrap();
        assert_eq!(w.adapter.icon(&notes_key()).unwrap(), None);
        assert!(w.icons_asked().is_empty());
    }

    #[test]
    fn an_msi_product_has_an_icon_only_from_display_icon() {
        let product = key(InstallSource::Msi, Scope::Machine, CODE);
        let w = world(vec![RawEntry {
            windows_installer: true,
            uninstall_string: Some(format!("MsiExec.exe /X{CODE}")),
            ..entry(Hive::LocalMachine64, CODE, "Example Product")
        }]);
        w.adapter.inventory().unwrap();
        assert_eq!(w.adapter.icon(&product).unwrap(), None);
        assert!(w.icons_asked().is_empty());

        let cached = r"C:\Windows\Installer\{A1B2C3D4-1111-2222-3333-444455556666}\icon.ico";
        let w = world(vec![RawEntry {
            windows_installer: true,
            uninstall_string: Some(format!("MsiExec.exe /X{CODE}")),
            display_icon: Some(cached.to_owned()),
            ..entry(Hive::LocalMachine64, CODE, "Example Product")
        }]);
        w.has_icon(cached, 0);
        w.adapter.inventory().unwrap();
        assert!(w.adapter.icon(&product).unwrap().is_some());
        assert_eq!(w.icons_asked(), vec![(cached.to_owned(), 0, 128)]);
    }

    #[test]
    fn an_application_that_left_the_list_has_no_icon() {
        let w = world(vec![notes()]);
        w.has_icon(UNINSTALLER, 0);
        // Before the first list nothing is known.
        assert_eq!(w.adapter.icon(&notes_key()).unwrap(), None);
        w.adapter.inventory().unwrap();
        assert!(w.adapter.icon(&notes_key()).unwrap().is_some());
        // Gone from the registry, but the list was not read again: the memory still has it.
        w.system.state.lock().unwrap().entries.clear();
        assert!(w.adapter.icon(&notes_key()).unwrap().is_some());
        // The next list forgets it. No error, and Windows is not asked.
        w.adapter.inventory().unwrap();
        let asked_before = w.icons_asked().len();
        assert_eq!(w.adapter.icon(&notes_key()).unwrap(), None);
        assert_eq!(w.icons_asked().len(), asked_before);
        // An application nobody listed.
        let unknown = key(InstallSource::UninstallEntry, Scope::Machine, "Nobody");
        assert_eq!(w.adapter.icon(&unknown).unwrap(), None);
    }

    #[test]
    fn a_list_that_cannot_be_read_forgets_every_icon() {
        let w = world(vec![notes()]);
        w.has_icon(UNINSTALLER, 0);
        w.adapter.inventory().unwrap();
        assert!(w.adapter.icon(&notes_key()).unwrap().is_some());
        w.system.state.lock().unwrap().entries_error =
            Some(QueryError::Failed("made-up failure".into()));
        assert!(!w.adapter.inventory().unwrap().complete);
        assert_eq!(w.adapter.icon(&notes_key()).unwrap(), None);
    }

    #[test]
    fn no_picture_from_windows_is_no_icon_and_no_error() {
        // The made-up Windows has no picture for the file.
        let w = world(vec![notes()]);
        w.adapter.inventory().unwrap();
        assert_eq!(w.adapter.icon(&notes_key()).unwrap(), None);
        assert_eq!(w.icons_asked().len(), 1);
        // A picture whose points do not fit its size is refused, not shown broken.
        w.system
            .state
            .lock()
            .unwrap()
            .icons
            .insert((UNINSTALLER.to_owned(), 0), (2, 2, vec![0; 15]));
        assert_eq!(w.adapter.icon(&notes_key()).unwrap(), None);
    }

    /// A system that does not override the port has no pictures.
    #[test]
    fn the_port_answers_none_unless_a_system_says_otherwise() {
        struct Plain;
        impl WinSystem for Plain {
            fn uninstall_entries(&self) -> Result<Vec<RawEntry>, QueryError> {
                Ok(vec![notes()])
            }
            fn entry_exists(&self, _key: &EntryKey) -> Result<bool, QueryError> {
                Ok(true)
            }
            fn msix_packages(&self) -> Result<Vec<MsixPackage>, QueryError> {
                Err(QueryError::NotPresent)
            }
            fn dir_state(&self, _path: &str) -> DirState {
                DirState::Unknown
            }
            fn launch(
                &self,
                _permit: &MutationPermit,
                _launch: &Launch,
                _may_ask_for_rights: bool,
                _cancel: &CancelToken,
            ) -> Result<Box<dyn RunningUninstall>, LaunchError> {
                Err(LaunchError::NotFound)
            }
            fn is_elevated(&self) -> Result<bool, QueryError> {
                Ok(false)
            }
            fn sleep_ms(&self, _ms: u64) {}
            fn folder_chain(&self, _path: &str) -> PathLook {
                PathLook::Unknown
            }
            fn msi_instances(&self, _code: &str) -> Result<Vec<MsiInstance>, QueryError> {
                Ok(Vec::new())
            }
        }
        assert_eq!(Plain.icon_rgba(UNINSTALLER, 0, 128), None);
        let tmp = tempfile::tempdir().unwrap();
        let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
        let root = Arc::new(FsRoot::create_sandbox(tmp.path(), &permit).unwrap());
        let adapter = WindowsAdapter::new(
            root,
            RelPath::root(),
            Arc::new(Plain),
            Arc::new(TestClock::at(1_700_000_000_000)),
        );
        assert_eq!(adapter.inventory().unwrap().apps.len(), 1);
        assert_eq!(adapter.icon(&notes_key()).unwrap(), None);
        drop(adapter);
        drop(tmp);
    }
}

// ---- the size an entry states ----

mod sizes {
    use super::*;
    use spidercleaner_platform::AppSize;

    fn notes_key() -> AppKey {
        key(
            InstallSource::UninstallEntry,
            Scope::CurrentUser,
            "ExampleNotes",
        )
    }

    fn notes_with(kib: Option<u32>) -> RawEntry {
        RawEntry {
            estimated_size_kib: kib,
            install_date: None,
            ..notes()
        }
    }

    fn size_of(kib: Option<u32>) -> Option<AppSize> {
        let w = world(vec![notes_with(kib)]);
        w.adapter.inventory().unwrap();
        w.adapter.size(&notes_key()).unwrap()
    }

    #[test]
    fn the_stated_kibibytes_are_given_in_bytes_and_as_complete() {
        assert_eq!(
            size_of(Some(2048)),
            Some(AppSize {
                bytes: 2_097_152,
                complete: true
            })
        );
        assert_eq!(
            size_of(Some(1)),
            Some(AppSize {
                bytes: 1024,
                complete: true
            })
        );
        // The largest number that is still one: it does not fit 32 bits as bytes.
        assert_eq!(
            size_of(Some(u32::MAX - 1)),
            Some(AppSize {
                bytes: 4_398_046_509_056,
                complete: true
            })
        );
    }

    #[test]
    fn no_value_zero_and_all_bits_set_are_not_known() {
        assert_eq!(size_of(None), None);
        assert_eq!(size_of(Some(0)), None);
        assert_eq!(size_of(Some(u32::MAX)), None);
    }

    #[test]
    fn the_size_is_what_the_last_list_read_and_the_registry_is_not_asked_again() {
        let w = world(vec![notes_with(Some(100))]);
        // Before the first list nothing is known.
        assert_eq!(w.adapter.size(&notes_key()).unwrap(), None);
        w.adapter.inventory().unwrap();
        let read = w.system.state.lock().unwrap().entries_read;
        let hundred = Some(AppSize {
            bytes: 102_400,
            complete: true,
        });
        assert_eq!(w.adapter.size(&notes_key()).unwrap(), hundred);
        // The entry changed, but the list was not read again: the memory still says 100.
        w.system.state.lock().unwrap().entries = vec![notes_with(Some(300))];
        assert_eq!(w.adapter.size(&notes_key()).unwrap(), hundred);
        assert_eq!(w.system.state.lock().unwrap().entries_read, read);
        // The next list brings the new number.
        w.adapter.inventory().unwrap();
        assert_eq!(
            w.adapter.size(&notes_key()).unwrap(),
            Some(AppSize {
                bytes: 307_200,
                complete: true
            })
        );
        // The value is gone from the entry: not known.
        w.system.state.lock().unwrap().entries = vec![notes()];
        w.adapter.inventory().unwrap();
        assert_eq!(w.adapter.size(&notes_key()).unwrap(), None);
    }

    #[test]
    fn an_application_that_left_the_list_or_was_never_in_it_has_no_size() {
        let w = world(vec![notes_with(Some(100))]);
        w.adapter.inventory().unwrap();
        assert!(w.adapter.size(&notes_key()).unwrap().is_some());
        w.system.state.lock().unwrap().entries.clear();
        w.adapter.inventory().unwrap();
        assert_eq!(w.adapter.size(&notes_key()).unwrap(), None);
        let unknown = key(InstallSource::UninstallEntry, Scope::Machine, "Nobody");
        assert_eq!(w.adapter.size(&unknown).unwrap(), None);
    }

    #[test]
    fn a_list_that_cannot_be_read_forgets_every_size() {
        let w = world(vec![notes_with(Some(100))]);
        w.adapter.inventory().unwrap();
        assert!(w.adapter.size(&notes_key()).unwrap().is_some());
        w.system.state.lock().unwrap().entries_error =
            Some(QueryError::Failed("made-up failure".into()));
        assert!(!w.adapter.inventory().unwrap().complete);
        assert_eq!(w.adapter.size(&notes_key()).unwrap(), None);
    }

    #[test]
    fn an_msi_product_has_the_size_its_entry_states() {
        let product = key(InstallSource::Msi, Scope::Machine, CODE);
        let w = world(vec![RawEntry {
            windows_installer: true,
            uninstall_string: Some(format!("MsiExec.exe /X{CODE}")),
            estimated_size_kib: Some(51_200),
            install_date: None,
            ..entry(Hive::LocalMachine64, CODE, "Example Product")
        }]);
        w.adapter.inventory().unwrap();
        assert_eq!(
            w.adapter.size(&product).unwrap(),
            Some(AppSize {
                bytes: 52_428_800,
                complete: true
            })
        );
    }

    #[test]
    fn an_msix_package_has_no_size() {
        let w = world(vec![notes_with(Some(100))]);
        w.system.state.lock().unwrap().msix = Some(Ok(vec![MsixPackage {
            family_name: "Example.Notes_abc123".into(),
            full_name: "Example.Notes_abc123_1.0.0.0_x64".into(),
            display_name: Some("Example Notes Store".into()),
            publisher: Some("Example Software".into()),
            version: Some("1.0.0.0".into()),
            framework: false,
            non_removable: false,
        }]));
        let inventory = w.adapter.inventory().unwrap();
        let store = key(
            InstallSource::Msix,
            Scope::CurrentUser,
            "Example.Notes_abc123",
        );
        assert!(inventory.find(&store).is_some());
        assert_eq!(w.adapter.size(&store).unwrap(), None);
        // The entry next to it keeps its own.
        assert!(w.adapter.size(&notes_key()).unwrap().is_some());
    }

    #[test]
    fn an_entry_that_is_only_listed_keeps_its_size() {
        // Read-only: no uninstaller is named.
        let w = world(vec![RawEntry {
            uninstall_string: None,
            ..notes_with(Some(100))
        }]);
        let inventory = w.adapter.inventory().unwrap();
        assert!(!inventory.find(&notes_key()).unwrap().blockers.is_empty());
        assert!(w.adapter.size(&notes_key()).unwrap().is_some());

        // The same key in both views: one record, with the size of the first one read.
        let both = |hive, kib| RawEntry {
            windows_installer: true,
            estimated_size_kib: Some(kib),
            install_date: None,
            ..entry(hive, CODE, "Example Suite")
        };
        let w = world(vec![
            both(Hive::LocalMachine64, 10),
            both(Hive::LocalMachine32, 20),
        ]);
        let inventory = w.adapter.inventory().unwrap();
        assert_eq!(inventory.apps.len(), 1);
        assert_eq!(
            w.adapter.size(&inventory.apps[0].key).unwrap(),
            Some(AppSize {
                bytes: 10_240,
                complete: true
            })
        );
    }

    /// Asking for a size starts nothing and changes nothing.
    #[test]
    fn asking_for_a_size_starts_nothing() {
        let w = world(vec![notes_with(Some(100))]);
        w.adapter.inventory().unwrap();
        w.adapter.size(&notes_key()).unwrap();
        assert!(w.launches().is_empty());
        assert_eq!(w.slept(), 0);
    }
}

/// The install date of an entry, for showing only.
mod install_dates {
    use super::*;
    use spidercleaner_core::InstalledWhen;

    fn installed(written: Option<&str>) -> Option<InstalledWhen> {
        let w = world(vec![RawEntry {
            install_date: written.map(str::to_owned),
            ..notes()
        }]);
        let inventory = w.adapter.inventory().unwrap();
        let record = inventory.find(&notes_key()).unwrap();
        // The date decides nothing: the entry is offered with or without one.
        assert!(record.blockers.is_empty(), "{written:?}");
        record.installed
    }

    #[test]
    fn eight_digits_are_a_day() {
        assert_eq!(installed(Some("20260312")), InstalledWhen::day(2026, 3, 12));
        assert!(installed(Some("20260312")).is_some());
    }

    #[test]
    fn anything_else_is_not_known() {
        for written in [
            None,
            Some(""),
            Some("2026-03-12"),
            Some("12/03/2026"),
            Some("20260230"),
            Some("00000000"),
            Some(" 20260312"),
            Some("1798100000"),
        ] {
            assert_eq!(installed(written), None, "{written:?}");
        }
    }
}
