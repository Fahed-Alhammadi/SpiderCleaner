//! The binding to real Linux, on a real system: real dpkg, apt and Flatpak, with dummy packages.
//!
//! **Only in a release test build for Linux, and only in a throwaway container.** The test
//! returns at once unless `SPIDERCLEANER_REAL_TESTS=throwaway-machine` is set and the marker
//! file that `tests/real/in-container.sh` writes is there. It touches only the dummy packages
//! that script built and installed. Start it with `tests/real/run.sh`, never by hand on a
//! computer you use.
//!
//! Two tests, for two runs in the same container (`in-container.sh` switches between them):
//!
//! 1. `real_dpkg_apt_and_flatpak_in_a_throwaway_container`: `/usr/bin/pkexec` is a stand-in that
//!    runs its arguments as root and can play another package tool that gets in while the
//!    prompt is open. It proves the exact command that reaches pkexec.
//! 2. `real_pkexec_and_polkit_in_a_throwaway_container`: the real, setuid pkexec of the
//!    distribution, a running polkitd and the action file SpiderCleaner ships. A rule that
//!    exists only in the container answers yes or no. With neither, an agent must answer: one
//!    that presses Cancel, and polkit's own terminal agent typing a password.
//!
//! What neither can show: the graphical password dialog of a desktop.
#![cfg(all(not(debug_assertions), target_os = "linux"))]

use spidercleaner_adapter_linux::{IconFiles, real};
use spidercleaner_core::{
    AppId, AppKey, AppRecord, BlockReason, BuildSafety, CancelToken, InstallSource, JobOutcome,
    MutationPermit, NativeOutcome, PermitScope, RELEASE_IDENTIFIER, RelPath, Scope,
};
use spidercleaner_engine::{Engine, EngineConfig, EnginePorts};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::system::SystemClock;
use spidercleaner_platform::{
    AdapterKind, AppSize, Elevation, ICON_MAX_BYTES, IconFormat, PlatformAdapter, PlatformError,
    QueryError, ReadOnlyReason, UninstallMethod, UninstallOptions,
};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

const MARKER: &str = "/etc/spidercleaner-throwaway";
const PKEXEC_LOG: &str = "/tmp/spidercleaner-pkexec.log";
const PKEXEC_MODE: &str = "/tmp/spidercleaner-pkexec-mode";
const DUMMIES: &str = "/opt/spidercleaner-dummies";

const NOTES: &str = "spidercleaner-dummy-notes";
const ADDON: &str = "spidercleaner-dummy-addon";
const SOLO: &str = "spidercleaner-dummy-solo";
const PAINT: &str = "spidercleaner-dummy-paint";
const LATE: &str = "spidercleaner-dummy-late";
const CORE: &str = "spidercleaner-dummy-core";
const HELD: &str = "spidercleaner-dummy-held";
const VITAL: &str = "spidercleaner-dummy-vital";
const INK: &str = "spidercleaner-dummy-ink";
const QUILL: &str = "spidercleaner-dummy-quill";
const SECRET_SETTINGS: &str = "/etc/apt/apt.conf.d/99spidercleaner-secret";
const FLATPAK_ID: &str = "org.example.SpiderDummy";
const FLATPAK_SHARED_ID: &str = "org.example.SpiderShared";
const FLATPAK_UMLAUT_ID: &str = "org.example.SpiderUmlaut";
const FLATPAK_ICON_ID: &str = "org.example.SpiderIcon";
/// The picture `in-container.sh` gives the dummy notes and the dummy Flatpak with an icon.
const NOTES_ICON: &str = "/usr/share/icons/hicolor/128x128/apps/spidercleaner-dummy-notes.png";

// The run with the real pkexec.
const PKEXEC: &str = "/usr/bin/pkexec";
const ACTION: &str = "io.spidercleaner.desktop.run-dpkg";
const POLKIT_ANSWER: &str = "/etc/spidercleaner-polkit-answer";
const POLKIT_ASKED: &str = "/var/lib/spidercleaner-polkit/asked.log";
const AGENT: &str = "/usr/local/lib/spidercleaner/agent.py";
const PASSWORD_FILE: &str = ".spidercleaner-test-password";
const PK_KEEP: &str = "spidercleaner-dummy-pk-keep";
const PK_PURGE: &str = "spidercleaner-dummy-pk-purge";
const PK_TYPED: &str = "spidercleaner-dummy-pk-typed";

fn deb(id: &str) -> AppKey {
    AppKey {
        source: InstallSource::Deb,
        scope: Scope::Machine,
        id: AppId::new(id).unwrap(),
    }
}

fn flatpak(id: &str, scope: Scope) -> AppKey {
    AppKey {
        source: InstallSource::Flatpak,
        scope,
        id: AppId::new(id).unwrap(),
    }
}

fn record(key: &AppKey) -> AppRecord {
    AppRecord {
        key: key.clone(),
        name: String::new(),
        version: None,
        publisher: None,
        blockers: Vec::new(),
        installed_for: None,
        installed: None,
    }
}

fn permit() -> MutationPermit {
    BuildSafety::current(RELEASE_IDENTIFIER)
        .real_roots_permit()
        .expect("a release build with the released identifier")
}

/// What dpkg says about a package: `ii `, `rc `, or empty when it does not know it.
fn dpkg_state(package: &str) -> String {
    let out = Command::new("/usr/bin/dpkg-query")
        .args(["-W", "-f", "${db:Status-Abbrev}", package])
        .output()
        .unwrap();
    if out.status.success() {
        String::from_utf8_lossy(&out.stdout).into_owned()
    } else {
        String::new()
    }
}

/// On the system: the second letter of the state is not `n` (not installed) or `c` (settings
/// only).
fn installed(package: &str) -> bool {
    matches!(dpkg_state(package).as_bytes(), [_, present, ..] if !matches!(present, b'n' | b'c'))
}

/// Runs a short line as root, the way another program of an administrator could.
fn as_root(line: &str) {
    let out = Command::new("/usr/bin/sudo")
        .args(["-n", "/bin/sh", "-c", line])
        .output()
        .unwrap();
    assert!(out.status.success(), "{line}: {out:?}");
}

fn pkexec_log() -> Vec<String> {
    std::fs::read_to_string(PKEXEC_LOG)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn step(text: &str) {
    println!("--- {text}");
}

struct Machine {
    home: PathBuf,
    adapter: Arc<dyn PlatformAdapter>,
    permit: MutationPermit,
    features: String,
}

impl Machine {
    fn uninstall(&self, key: &AppKey) -> Result<NativeOutcome, PlatformError> {
        self.adapter
            .native_uninstall(&self.permit, &record(key), &CancelToken::new())
    }

    fn prepare(&self, key: &AppKey, purge: bool) -> Result<Vec<String>, PlatformError> {
        let options = UninstallOptions {
            remove_system_settings: purge,
        };
        let preview = self.adapter.prepare_uninstall(key, &options)?;
        assert_eq!(&preview.app, key);
        Ok(preview.removes)
    }

    fn has(&self, feature: &str) -> bool {
        self.features.split_whitespace().any(|f| f == feature)
    }
}

/// The prepared container, or `None` with the reason printed. `real_pkexec` says which of the
/// two runs the caller is: the marker names the one the container is set up for.
fn machine(real_pkexec: bool) -> Option<Machine> {
    if std::env::var("SPIDERCLEANER_REAL_TESTS").as_deref() != Ok("throwaway-machine") {
        println!("NOT RUN: SPIDERCLEANER_REAL_TESTS is not 'throwaway-machine'.");
        return None;
    }
    let Ok(features) = std::fs::read_to_string(MARKER) else {
        println!("NOT RUN: {MARKER} is missing. This is not a prepared test container.");
        return None;
    };
    assert!(
        Path::new("/.dockerenv").exists(),
        "not a container: refusing"
    );
    if features.split_whitespace().any(|f| f == "real-pkexec") != real_pkexec {
        println!(
            "NOT RUN in this pass: the container is set up for the run with the {} pkexec.",
            if real_pkexec { "stand-in" } else { "real" }
        );
        return None;
    }

    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let permit = permit();
    assert_eq!(permit.scope(), PermitScope::RealRoots);
    let root = Arc::new(FsRoot::open_real(&home, &permit).unwrap());
    let adapter = real::open(Arc::clone(&root), &permit, Arc::new(SystemClock)).unwrap();
    assert_eq!(adapter.kind(), AdapterKind::System);
    Some(Machine {
        home,
        adapter,
        permit,
        features,
    })
}

#[test]
fn real_dpkg_apt_and_flatpak_in_a_throwaway_container() {
    let Some(m) = machine(false) else {
        return;
    };

    the_list(&m);
    the_icons(&m);
    the_sizes(&m);
    the_reader_of_icon_files(&m);
    refusals(&m);
    let engine = open_engine(&m);
    uninstall_through_the_engine(&m, &engine);
    remove_keeps_settings(&m);
    a_change_between_preview_and_run(&m);
    hold_and_apts_own_warnings(&m);
    settings_only_root_can_read(&m);
    a_change_while_the_prompt_is_open(&m);
    the_prompt_and_the_purge(&m);
    if m.has("flatpak-user") {
        flatpak_and_its_leftovers(&m, &engine);
    } else {
        println!("NOT RUN: the Flatpak steps. No dummy Flatpak could be installed here.");
    }
    println!("--- all steps passed");
}

/// The date of something that was put on this machine a moment ago: an instant of the last day,
/// and not later than now (a minute is allowed for a clock that is read twice).
fn assert_installed_just_now(installed: Option<spidercleaner_core::InstalledWhen>, what: &str) {
    let Some(spidercleaner_core::InstalledWhen::At { ms }) = installed else {
        panic!("{what}: no instant: {installed:?}");
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let ms = u128::from(ms);
    assert!(ms <= now + 60_000, "{what}: {ms} is after now, {now}");
    assert!(
        now - ms.min(now) < 86_400_000,
        "{what}: {ms} is older than a day"
    );
    println!(
        "{what}: put there {} s ago, as the system says",
        (now - ms.min(now)) / 1000
    );
}

fn the_list(m: &Machine) {
    step("the list: real dpkg-query and the real desktop files");
    let first = m.adapter.inventory().unwrap();
    assert!(first.complete, "{first:?}");
    for (id, name, version) in [
        (NOTES, "Dummy Notes", "1.2.3"),
        (ADDON, "Dummy Addon", "0.5"),
        (SOLO, "Dummy Solo", "2.0-1"),
        (PAINT, "Dummy Paint", "3.1"),
    ] {
        let app = first.find(&deb(id)).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(app.name, name);
        assert_eq!(app.version.as_deref(), Some(version));
        assert_eq!(app.publisher.as_deref(), Some("SpiderCleaner Tests"));
        assert!(app.blockers.is_empty(), "{app:?}");
        // dpkg wrote the files of the dummy when this run installed it.
        assert_installed_just_now(app.installed, id);
    }
    // Not installed, so not listed.
    assert!(first.find(&deb(LATE)).is_none());
    // What dpkg's own fields and the deny list make read-only.
    assert_eq!(
        first.find(&deb(CORE)).unwrap().blockers,
        [BlockReason::SystemComponent]
    );
    assert_eq!(
        first.find(&deb("gufw")).unwrap().blockers,
        [BlockReason::SecurityProduct]
    );
    // Nothing of the system's own packages is offered: every other package in the list, if
    // there is one, is one we did not install and must not be touched by this test.
    let second = m.adapter.inventory().unwrap();
    assert!(second.generation > first.generation);

    if m.has("flatpak-user") {
        let user = first
            .find(&flatpak(FLATPAK_ID, Scope::CurrentUser))
            .expect("the user's Flatpak");
        assert!(user.blockers.is_empty(), "{user:?}");
        let detail = m.adapter.detail(&user.key).unwrap();
        assert_eq!(detail.method, Some(UninstallMethod::FlatpakUser));
    }
    if m.has("flatpak-system") {
        let key = flatpak(FLATPAK_SHARED_ID, Scope::Machine);
        assert_eq!(
            first
                .find(&key)
                .expect("the Flatpak for all users")
                .blockers,
            [BlockReason::UnsupportedSource]
        );
        assert_eq!(
            m.adapter.detail(&key).unwrap().read_only,
            [ReadOnlyReason::FlatpakSystemWide]
        );
    }
    if m.has("flatpak-umlaut") {
        // flatpak runs in a UTF-8 locale: in the plain C locale it printed this name as
        // "Sp?der D?mmy ??" and the version as "1.0-?".
        let app = first
            .find(&flatpak(FLATPAK_UMLAUT_ID, Scope::CurrentUser))
            .expect("the Flatpak with letters outside ASCII");
        println!("    name: {:?}, version: {:?}", app.name, app.version);
        assert_eq!(app.name, "Sp\u{ef}der D\u{fc}mmy \u{65e5}\u{672c}");
        assert_eq!(app.version.as_deref(), Some("1.0-\u{e9}"));
    } else {
        println!("NOT RUN: the Flatpak with letters outside ASCII is not installed here.");
    }
    // No snap tool in the container: that is an answer, and the list is still complete.
    assert!(
        !first
            .apps
            .iter()
            .any(|a| a.key.source == InstallSource::Snap)
    );
}

fn the_icons(m: &Machine) {
    step("the icons: the real icon theme folders, read through the adapter");
    let picture = std::fs::read(NOTES_ICON).expect("the picture the dummy package ships");
    assert!(picture.starts_with(b"\x89PNG\r\n\x1a\n"));
    m.adapter.inventory().unwrap();
    // The package names its icon in its desktop file, and the file is in the hicolor theme.
    let icon = m
        .adapter
        .icon(&deb(NOTES))
        .unwrap()
        .expect("the icon of the dummy notes");
    assert_eq!(icon.format(), IconFormat::Png);
    assert_eq!(icon.bytes(), picture);
    // A package whose desktop file names no icon, and one that is not installed.
    assert_eq!(m.adapter.icon(&deb(SOLO)), Ok(None));
    assert_eq!(m.adapter.icon(&deb(LATE)), Ok(None));

    if m.has("flatpak-user") {
        // This dummy exports no picture.
        let plain = flatpak(FLATPAK_ID, Scope::CurrentUser);
        assert_eq!(m.adapter.icon(&plain), Ok(None));
    }
    if m.has("flatpak-icon") {
        let exported = m
            .home
            .join(".local/share/flatpak/exports/share/icons/hicolor/128x128/apps")
            .join(format!("{FLATPAK_ICON_ID}.png"));
        let kind = std::fs::symlink_metadata(&exported).unwrap().file_type();
        println!(
            "    flatpak exported {} as a {}",
            exported.display(),
            if kind.is_symlink() { "link" } else { "file" }
        );
        let icon = m
            .adapter
            .icon(&flatpak(FLATPAK_ICON_ID, Scope::CurrentUser))
            .unwrap()
            .expect("the icon the dummy Flatpak exports");
        assert_eq!(icon.format(), IconFormat::Png);
        assert_eq!(icon.bytes(), picture);
    } else {
        println!("NOT RUN: the Flatpak that exports an icon is not installed here.");
    }
}

/// How many bytes flatpak itself says an installed application of the user takes
/// (`flatpak info --show-size` prints the plain number).
fn flatpak_exact_size(id: &str) -> u64 {
    let out = Command::new("/usr/bin/flatpak")
        .args(["info", "--user", "--show-size", id])
        .env("LC_ALL", "C.UTF-8")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim()
        .parse()
        .unwrap_or_else(|_| panic!("flatpak info --show-size said {text:?}"))
}

fn the_sizes(m: &Machine) {
    step("the sizes: dpkg's Installed-Size and flatpak's size column, read through the adapter");
    // What the dummy's own control file says, in units of 1024 bytes.
    let control = std::fs::read_to_string(format!("{DUMMIES}/{NOTES}/DEBIAN/control")).unwrap();
    let units: u64 = control
        .lines()
        .find_map(|line| line.strip_prefix("Installed-Size:"))
        .expect("the dummy notes name their size")
        .trim()
        .parse()
        .unwrap();
    assert!(units > 0);
    m.adapter.inventory().unwrap();
    let size = m.adapter.size(&deb(NOTES)).unwrap();
    println!("    {NOTES}: Installed-Size {units}, the adapter says {size:?}");
    assert_eq!(
        size,
        Some(AppSize {
            bytes: units * 1024,
            complete: true
        })
    );
    // A package that names no size (dpkg-deb adds none), and one that is not installed.
    assert_eq!(m.adapter.size(&deb(SOLO)), Ok(None));
    assert_eq!(m.adapter.size(&deb(LATE)), Ok(None));

    let mut flatpaks = Vec::new();
    if m.has("flatpak-user") {
        flatpaks.push(FLATPAK_ID);
    }
    if m.has("flatpak-icon") {
        flatpaks.push(FLATPAK_ICON_ID);
    }
    for id in flatpaks {
        let size = m
            .adapter
            .size(&flatpak(id, Scope::CurrentUser))
            .unwrap()
            .unwrap_or_else(|| panic!("the size of {id}"));
        let exact = flatpak_exact_size(id);
        println!("    {id}: flatpak info says {exact} bytes, the adapter says {size:?}");
        assert!(size.complete && size.bytes > 0, "{size:?}");
        // flatpak rounds what it lists to one decimal of the unit, so the two differ by half
        // of that decimal at most: 5 percent of the size, or 50 bytes for the smallest unit.
        assert!(
            size.bytes.abs_diff(exact) <= exact / 20 + 50,
            "{size:?} and {exact}"
        );
    }
    if m.has("flatpak-system") {
        let size = m
            .adapter
            .size(&flatpak(FLATPAK_SHARED_ID, Scope::Machine))
            .unwrap()
            .expect("the size of the Flatpak for all users");
        println!("    {FLATPAK_SHARED_ID}: the adapter says {size:?}");
        assert!(size.complete && size.bytes > 0, "{size:?}");
    }
    if !m.has("flatpak-user") {
        println!("NOT RUN: the size of a Flatpak. No dummy Flatpak could be installed here.");
    }
}

/// The reader itself, on files made here in the tester's home folder and on two files of the
/// system that are no plain files.
fn the_reader_of_icon_files(m: &Machine) {
    step("the reader of icon files: links, loops, pipes, devices and files that are too large");
    let files = real::RealIconFiles;
    let dir = m.home.join("spidercleaner-icon-reader");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let at = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    let link = |to: &str, name: &str| std::os::unix::fs::symlink(to, dir.join(name)).unwrap();

    std::fs::write(dir.join("plain.png"), b"0123456789").unwrap();
    assert_eq!(
        files.read(&at("plain.png"), 10).as_deref(),
        Some(&b"0123456789"[..])
    );
    // One byte more than asked for: not read, whatever the content is.
    assert_eq!(files.read(&at("plain.png"), 9), None);
    assert_eq!(files.read(&at("plain.png"), 0), None);
    std::fs::write(dir.join("empty.png"), b"").unwrap();
    assert_eq!(files.read(&at("empty.png"), 10), Some(Vec::new()));

    // Links are followed, also a link to a link and a link with a relative target.
    link(&at("plain.png"), "link.png");
    link("link.png", "second.png");
    assert_eq!(
        files.read(&at("second.png"), 10).as_deref(),
        Some(&b"0123456789"[..])
    );
    // A loop, a link to nothing, a folder, a link to a folder, nothing at all.
    link("b.png", "a.png");
    link("a.png", "b.png");
    link("gone.png", "dangling.png");
    std::fs::create_dir(dir.join("folder.png")).unwrap();
    link("folder.png", "to-folder.png");
    for name in [
        "a.png",
        "dangling.png",
        "folder.png",
        "to-folder.png",
        "missing.png",
    ] {
        assert_eq!(files.read(&at(name), ICON_MAX_BYTES), None, "{name}");
    }

    // A pipe nobody writes to, also behind a link: the answer comes at once.
    let made = Command::new("/usr/bin/mkfifo")
        .arg(dir.join("pipe.png"))
        .status()
        .unwrap();
    assert!(made.success());
    link("pipe.png", "to-pipe.png");
    let started = std::time::Instant::now();
    assert_eq!(files.read(&at("pipe.png"), ICON_MAX_BYTES), None);
    assert_eq!(files.read(&at("to-pipe.png"), ICON_MAX_BYTES), None);
    // Devices: one that never ends, and a link to it.
    link("/dev/zero", "zero.png");
    assert_eq!(files.read("/dev/zero", ICON_MAX_BYTES), None);
    assert_eq!(files.read(&at("zero.png"), ICON_MAX_BYTES), None);
    assert_eq!(files.read("/dev/null", ICON_MAX_BYTES), None);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));

    // A file of the system that says it is empty and is not: what is read is counted.
    let cmdline = files.read("/proc/self/cmdline", ICON_MAX_BYTES).unwrap();
    assert!(!cmdline.is_empty());
    assert_eq!(files.read("/proc/self/cmdline", cmdline.len() - 1), None);

    // The limit of an icon: exactly that many bytes are read, one more is not. A large file
    // is refused by its size (sparse here: 300 MiB that take no room).
    let limit = vec![7_u8; ICON_MAX_BYTES];
    std::fs::write(dir.join("limit.png"), &limit).unwrap();
    assert_eq!(files.read(&at("limit.png"), ICON_MAX_BYTES), Some(limit));
    std::fs::write(dir.join("over.png"), vec![7_u8; ICON_MAX_BYTES + 1]).unwrap();
    assert_eq!(files.read(&at("over.png"), ICON_MAX_BYTES), None);
    let huge = std::fs::File::create(dir.join("huge.png")).unwrap();
    huge.set_len(300 * 1024 * 1024).unwrap();
    drop(huge);
    assert_eq!(files.read(&at("huge.png"), ICON_MAX_BYTES), None);

    // Only a whole path is taken.
    assert_eq!(files.read("plain.png", 10), None);
    assert_eq!(files.read("", 10), None);
    // A file the tester may not read.
    assert_eq!(files.read("/etc/shadow", ICON_MAX_BYTES), None);

    std::fs::remove_dir_all(&dir).unwrap();
}

fn refusals(m: &Machine) {
    step("refusals: nothing reaches pkexec");
    // Removing the notes would take the add-on along: the real simulation says so.
    assert_eq!(
        m.prepare(&deb(NOTES), false),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert_eq!(
        m.adapter.detail(&deb(NOTES)).unwrap().read_only,
        [ReadOnlyReason::WouldRemoveOthers]
    );
    assert_eq!(m.uninstall(&deb(NOTES)), Err(PlatformError::NotPrepared));
    assert_eq!(
        m.adapter.preflight(&deb(NOTES)).unwrap().blockers,
        [BlockReason::UnsupportedSource]
    );
    for (id, reason, fine) in [
        (
            CORE,
            BlockReason::SystemComponent,
            ReadOnlyReason::EssentialPackage,
        ),
        (
            "gufw",
            BlockReason::SecurityProduct,
            ReadOnlyReason::Denied(BlockReason::SecurityProduct),
        ),
    ] {
        assert_eq!(
            m.prepare(&deb(id), false),
            Err(PlatformError::Blocked(reason))
        );
        assert_eq!(m.uninstall(&deb(id)), Err(PlatformError::Blocked(reason)));
        assert_eq!(m.adapter.detail(&deb(id)).unwrap().read_only, [fine]);
    }
    // No preview, no uninstall.
    assert_eq!(m.uninstall(&deb(ADDON)), Err(PlatformError::NotPrepared));
    // A package that is not installed, and one that is no application.
    assert_eq!(m.prepare(&deb(LATE), false), Err(PlatformError::NotFound));
    assert_eq!(m.prepare(&deb("apt"), false), Err(PlatformError::NotFound));
    assert_eq!(m.uninstall(&deb("apt")), Err(PlatformError::NotFound));
    assert!(pkexec_log().is_empty(), "{:?}", pkexec_log());
    for id in [NOTES, ADDON, SOLO, PAINT, CORE, "gufw", "apt"] {
        assert!(installed(id), "{id}");
    }
}

fn open_engine(m: &Machine) -> Engine {
    step("the engine opens on the real home folder");
    let data_parent = m.home.join(".local/share/io.spidercleaner.desktop");
    std::fs::create_dir_all(&data_parent).unwrap();
    Engine::open(
        EngineConfig::new(RelPath::parse(".local/share/io.spidercleaner.desktop/data").unwrap()),
        Arc::clone(&m.adapter),
        permit(),
        EnginePorts::system(),
    )
    .unwrap()
}

fn uninstall_through_the_engine(m: &Machine, engine: &Engine) {
    step("apt remove through the engine: preview, plan, run, verified by a new list");
    let app = deb(ADDON);
    assert_eq!(m.prepare(&app, false).unwrap(), [ADDON]);
    let plan = engine.plan_uninstall(&app).unwrap();
    let summary = engine
        .run_uninstall(plan.body().id, plan.digest(), &CancelToken::new())
        .unwrap();
    assert_eq!(
        summary.native,
        Some(NativeOutcome::Succeeded),
        "{summary:?}"
    );
    assert_eq!(summary.outcome, JobOutcome::Completed, "{summary:?}");
    assert!(summary.removal.is_some(), "{summary:?}");
    assert!(!installed(ADDON));
    assert_eq!(pkexec_log(), [format!("/usr/bin/dpkg --remove {ADDON}")]);
    // Nothing else went along.
    for id in [NOTES, SOLO, PAINT, CORE, "gufw"] {
        assert!(installed(id), "{id}");
    }
    let after = m.adapter.inventory().unwrap();
    assert!(after.complete);
    assert!(after.find(&app).is_none());
}

fn remove_keeps_settings(m: &Machine) {
    step("apt remove: the package goes, its system settings stay");
    let app = deb(NOTES);
    // With the add-on gone the real simulation now names only the notes.
    assert_eq!(m.prepare(&app, false).unwrap(), [NOTES]);
    assert_eq!(m.uninstall(&app), Ok(NativeOutcome::Succeeded));
    assert_eq!(dpkg_state(NOTES), "rc ");
    assert!(Path::new("/etc/spidercleaner-dummy-notes.conf").exists());
    let after = m.adapter.inventory().unwrap();
    assert!(after.complete);
    assert!(after.find(&app).is_none());
    assert_eq!(pkexec_log().len(), 2);
    // The preview was used up.
    assert_eq!(m.uninstall(&app), Err(PlatformError::NotFound));
}

fn a_change_between_preview_and_run(m: &Machine) {
    step("a package that appears between the preview and the run stops the uninstall");
    let app = deb(PAINT);
    assert_eq!(m.prepare(&app, false).unwrap(), [PAINT]);
    // Somebody installs a package that needs the paint program. (The test does it, as root.)
    let status = Command::new("/usr/bin/sudo")
        .args(["-n", "/usr/bin/dpkg", "-i"])
        .arg(format!("{DUMMIES}/{LATE}.deb"))
        .output()
        .unwrap();
    assert!(status.status.success(), "{status:?}");
    assert!(installed(LATE));
    let before = pkexec_log().len();
    assert_eq!(m.uninstall(&app), Err(PlatformError::PreviewChanged));
    assert_eq!(pkexec_log().len(), before);
    assert!(installed(PAINT) && installed(LATE));
    assert_eq!(
        m.adapter.detail(&app).unwrap().read_only,
        [ReadOnlyReason::WouldRemoveOthers]
    );
    assert_eq!(
        m.prepare(&app, false),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
}

fn hold_and_apts_own_warnings(m: &Machine) {
    step("a package on hold is in the list and is not offered");
    assert_eq!(dpkg_state(HELD), "hi ");
    let held = deb(HELD);
    let list = m.adapter.inventory().unwrap();
    assert!(list.complete);
    assert_eq!(
        list.find(&held).expect("a held package is listed").blockers,
        [BlockReason::UnsupportedSource]
    );
    assert_eq!(
        m.adapter.detail(&held).unwrap().read_only,
        [ReadOnlyReason::HeldPackage]
    );
    assert_eq!(
        m.prepare(&held, false),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );

    step("a package marked 'Important: yes': apt's own warning makes it read-only");
    let vital = deb(VITAL);
    assert_eq!(
        m.adapter.detail(&vital).unwrap().read_only,
        [ReadOnlyReason::EssentialPackage]
    );
    assert_eq!(
        m.prepare(&vital, false),
        Err(PlatformError::Blocked(BlockReason::SystemComponent))
    );
    assert_eq!(m.uninstall(&vital), Err(PlatformError::NotPrepared));
    assert!(installed(HELD) && installed(VITAL));
}

fn settings_only_root_can_read(m: &Machine) {
    step("a settings file of apt that only root can read: the simulation is not relied on");
    let ink = deb(INK);
    assert!(m.adapter.detail(&ink).unwrap().read_only.is_empty());
    as_root(&format!(
        "umask 077; printf 'APT::Get::Purge \"true\";\\n' > {SECRET_SETTINGS}"
    ));
    let detail = m.adapter.detail(&ink);
    let prepared = m.prepare(&ink, false);
    as_root(&format!("rm -f {SECRET_SETTINGS}"));
    println!("detail: {detail:?}");
    assert!(
        matches!(&detail, Err(PlatformError::Query(QueryError::Failed(why))) if why.contains("Unable to read")),
        "{detail:?}"
    );
    assert!(
        matches!(prepared, Err(PlatformError::Query(_))),
        "{prepared:?}"
    );
    assert!(m.adapter.detail(&ink).unwrap().read_only.is_empty());
}

fn a_change_while_the_prompt_is_open(m: &Machine) {
    step("a package that appears while the password prompt is open: dpkg refuses, nothing goes");
    let ink = deb(INK);
    assert_eq!(m.prepare(&ink, false).unwrap(), [INK]);
    // The stand-in installs a package that needs the ink, after both simulations and right
    // before it starts the command: what another package tool could do while a person types.
    std::fs::write(PKEXEC_MODE, "race").unwrap();
    let outcome = m.uninstall(&ink);
    std::fs::remove_file(PKEXEC_MODE).unwrap();
    println!(
        "outcome: {outcome:?}, state of the ink: {:?}",
        dpkg_state(INK)
    );
    assert_eq!(
        pkexec_log().last().unwrap(),
        &format!("/usr/bin/dpkg --remove {INK}")
    );
    assert!(
        matches!(
            &outcome,
            Ok(NativeOutcome::Failed { exit_code: Some(1), message })
                if message.contains("depends on") && message.contains("removes nothing by itself")
        ),
        "{outcome:?}"
    );
    // Both are still there. The one that was asked for is still in the list.
    assert!(installed(INK) && installed(QUILL));
    // What the refusal leaves, and what the result just said: dpkg keeps the wish (`r`), the
    // package stays installed (`i`), and apt's usual commands do not act on the wish.
    assert_eq!(dpkg_state(INK), "ri ");
    for verb in ["upgrade", "dist-upgrade", "autoremove"] {
        let out = Command::new("/usr/bin/apt-get")
            .args(["-s", verb])
            .env("LC_ALL", "C")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{verb}: {out:?}");
        assert!(
            !text
                .lines()
                .any(|l| l.starts_with("Remv") || l.starts_with("Purg")),
            "apt-get -s {verb} would remove something:\n{text}"
        );
    }
    let after = m.adapter.inventory().unwrap();
    assert!(after.complete);
    assert!(after.find(&ink).is_some());
    assert_eq!(
        m.adapter.detail(&ink).unwrap().read_only,
        [ReadOnlyReason::WouldRemoveOthers]
    );
}

fn the_prompt_and_the_purge(m: &Machine) {
    let app = deb(SOLO);
    step("the stand-in prompt is dismissed: cancelled, nothing changed");
    std::fs::write(PKEXEC_MODE, "dismiss").unwrap();
    assert_eq!(m.prepare(&app, true).unwrap(), [SOLO]);
    assert_eq!(m.uninstall(&app), Ok(NativeOutcome::Cancelled));
    assert!(installed(SOLO));

    step("the stand-in prompt cannot be shown: failed with 127, nothing changed");
    std::fs::write(PKEXEC_MODE, "noagent").unwrap();
    assert_eq!(m.prepare(&app, true).unwrap(), [SOLO]);
    let outcome = m.uninstall(&app);
    assert!(
        matches!(
            &outcome,
            Ok(NativeOutcome::Failed { exit_code: Some(127), message }) if message.contains("Error getting authority")
        ),
        "{outcome:?}"
    );
    assert!(installed(SOLO));
    std::fs::remove_file(PKEXEC_MODE).unwrap();

    step("apt purge: the package and its system settings go");
    assert!(Path::new("/etc/spidercleaner-dummy-solo.conf").exists());
    assert_eq!(m.prepare(&app, true).unwrap(), [SOLO]);
    assert_eq!(m.uninstall(&app), Ok(NativeOutcome::Succeeded));
    assert!(!installed(SOLO));
    assert_ne!(dpkg_state(SOLO), "rc ");
    assert!(!Path::new("/etc/spidercleaner-dummy-solo.conf").exists());
    assert_eq!(
        pkexec_log().last().unwrap(),
        &format!("/usr/bin/dpkg --purge {SOLO}")
    );
    // Every line that ever reached the stand-in is the one command, for one dummy package.
    for line in pkexec_log() {
        let words: Vec<&str> = line.split(' ').collect();
        assert_eq!(words.len(), 3, "{line}");
        assert_eq!(words[0], "/usr/bin/dpkg");
        assert!(["--remove", "--purge"].contains(&words[1]), "{line}");
        assert!(words[2].starts_with("spidercleaner-dummy-"), "{line}");
    }
    // What the test never asked for is still there.
    for id in [
        PAINT, LATE, CORE, HELD, VITAL, INK, QUILL, "gufw", "apt", "dpkg", "sudo", "flatpak",
    ] {
        assert!(installed(id), "{id}");
    }
}

// ---- the run with the real pkexec ----

/// What the rule of the container answers for SpiderCleaner's action: "yes", "no", or "ask"
/// (the action's own `auth_admin` stays in force and an agent must answer).
fn polkit_answers(answer: &str) {
    as_root(&format!("echo {answer} > {POLKIT_ANSWER}"));
}

/// One of the agents of `in-container.sh`, registered for this process: pkexec asks polkit
/// about its parent, and that is this test, as it is the app in a real run.
struct Agent {
    child: Child,
}

impl Agent {
    fn start(mode: &str, home: &Path) -> Self {
        let mut child = Command::new("/usr/bin/python3")
            .args([AGENT, mode, &std::process::id().to_string()])
            .arg(home.join(PASSWORD_FILE))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line.trim(), "registered", "the {mode} agent did not start");
        Self { child }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // polkitd notices on its own that the agent's connection is gone.
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

fn asked() -> Vec<String> {
    std::fs::read_to_string(POLKIT_ASKED)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn real_pkexec_and_polkit_in_a_throwaway_container() {
    let Some(m) = machine(true) else {
        return;
    };

    step("the real pkexec: a setuid program of the distribution, and we are not root");
    let pkexec = std::fs::metadata(PKEXEC).unwrap();
    assert_eq!(pkexec.uid(), 0);
    assert_ne!(pkexec.mode() & 0o4000, 0, "{:o}", pkexec.mode());
    assert_eq!(std::fs::read(PKEXEC).unwrap()[..4], *b"\x7fELF");
    let me = std::fs::metadata("/proc/self").unwrap().uid();
    assert_ne!(me, 0);
    assert!(!Path::new(PKEXEC_LOG).exists(), "the stand-in is gone");
    let list = m.adapter.inventory().unwrap();
    assert!(list.complete, "{list:?}");
    for id in [PK_KEEP, PK_PURGE, PK_TYPED] {
        assert!(list.find(&deb(id)).unwrap().blockers.is_empty(), "{id}");
    }
    let purge = deb(PK_PURGE);
    let settings = Path::new("/etc/spidercleaner-dummy-pk-purge.conf");

    step("polkit says no (a rule of the administrator): refused with 127, nothing changed");
    polkit_answers("no");
    assert_eq!(m.prepare(&purge, true).unwrap(), [PK_PURGE]);
    let outcome = m.uninstall(&purge);
    println!("    {outcome:?}");
    assert!(
        matches!(
            &outcome,
            Ok(NativeOutcome::Failed { exit_code: Some(127), message })
                if message.contains("did not allow the uninstall")
                    && message.contains("Nothing was changed")
                    && message.contains("Not authorized")
        ),
        "{outcome:?}"
    );
    assert_eq!(dpkg_state(PK_PURGE), "ii ");
    assert!(settings.exists());

    step("no rule and no agent in the session: refused with 127, nothing changed");
    polkit_answers("ask");
    assert_eq!(m.prepare(&purge, true).unwrap(), [PK_PURGE]);
    let outcome = m.uninstall(&purge);
    println!("    {outcome:?}");
    assert!(
        matches!(
            &outcome,
            Ok(NativeOutcome::Failed { exit_code: Some(127), message })
                if message.contains("no polkit agent is running")
                    && message.contains("Nothing was changed")
        ),
        "{outcome:?}"
    );
    assert_eq!(dpkg_state(PK_PURGE), "ii ");

    step("an agent that answers as a pressed Cancel: pkexec ends with 126, a cancel");
    {
        let _agent = Agent::start("cancel", &m.home);
        assert_eq!(m.prepare(&purge, true).unwrap(), [PK_PURGE]);
        let outcome = m.uninstall(&purge);
        println!("    {outcome:?}");
        assert_eq!(outcome, Ok(NativeOutcome::Cancelled));
    }
    assert_eq!(dpkg_state(PK_PURGE), "ii ");
    assert!(settings.exists());

    // polkit checks a password with a helper that must run as root. Where that helper is
    // started by systemd (polkit 127), a container without systemd cannot check one.
    if m.has("polkit-password") {
        step("polkit's terminal agent types a wrong password: refused with 127, nothing changed");
        {
            let _agent = Agent::start("wrong", &m.home);
            assert_eq!(m.prepare(&purge, true).unwrap(), [PK_PURGE]);
            let outcome = m.uninstall(&purge);
            println!("    {outcome:?}");
            assert!(
                matches!(
                    &outcome,
                    Ok(NativeOutcome::Failed { exit_code: Some(127), message })
                        if message.contains("the password was not accepted")
                            && message.contains("Not authorized")
                ),
                "{outcome:?}"
            );
        }
        assert_eq!(dpkg_state(PK_PURGE), "ii ");

        step(
            "polkit's terminal agent types the administrator's password: dpkg removes the package",
        );
        {
            let typed = deb(PK_TYPED);
            let _agent = Agent::start("typed", &m.home);
            assert_eq!(m.prepare(&typed, false).unwrap(), [PK_TYPED]);
            assert_eq!(m.uninstall(&typed), Ok(NativeOutcome::Succeeded));
            assert!(!installed(PK_TYPED));
            assert!(m.adapter.inventory().unwrap().find(&typed).is_none());
        }
    } else {
        println!(
            "NOT RUN: the two steps that type a password. polkit's password helper needs \
             systemd on this distribution, and the container has none."
        );
    }

    step("polkit says yes: remove keeps the system settings");
    polkit_answers("yes");
    let keep = deb(PK_KEEP);
    assert_eq!(m.prepare(&keep, false).unwrap(), [PK_KEEP]);
    assert_eq!(m.uninstall(&keep), Ok(NativeOutcome::Succeeded));
    assert_eq!(dpkg_state(PK_KEEP), "rc ");
    assert!(Path::new("/etc/spidercleaner-dummy-pk-keep.conf").exists());

    step("polkit says yes: purge, and what the package's own script saw");
    assert_eq!(m.prepare(&purge, true).unwrap(), [PK_PURGE]);
    assert_eq!(m.uninstall(&purge), Ok(NativeOutcome::Succeeded));
    assert!(!installed(PK_PURGE));
    assert_ne!(dpkg_state(PK_PURGE), "rc ");
    assert!(!settings.exists());
    // The script ran as root, with a PATH that has the administrator's programs, and it knows
    // who asked. It reached the end: a missing /usr/sbin would have failed the removal.
    let started = std::fs::read_to_string("/var/lib/spidercleaner-dummy-pk-purge.started").unwrap();
    println!("{started}");
    let has = |line: &str| started.lines().any(|l| l == line);
    assert!(has("uid=0"), "{started}");
    assert!(has(&format!("PKEXEC_UID={me}")), "{started}");
    assert!(has("stdin=/dev/null"), "{started}");
    let path = started
        .lines()
        .find_map(|l| l.strip_prefix("PATH="))
        .expect("a PATH");
    assert!(path.split(':').any(|p| p == "/usr/sbin"), "{path}");
    // Nothing of the user's session went along: no HOME of the user, no session bus.
    assert!(!started.contains("DBUS_SESSION_BUS_ADDRESS"), "{started}");
    assert!(!started.contains("/home/tester"), "{started}");

    step("which action polkit chose, and for which command line");
    polkit_answers("ask");
    let asked = asked();
    for line in &asked {
        println!("    {line}");
    }
    // Every question was about SpiderCleaner's action, never the general one of pkexec
    // (org.freedesktop.policykit.exec), and each names dpkg, one verb and one dummy package.
    assert!(!asked.is_empty());
    for line in &asked {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), 3, "{line}");
        assert_eq!(fields[0], ACTION, "{line}");
        let words: Vec<&str> = fields[1].split(' ').collect();
        assert_eq!(words.len(), 3, "{line}");
        assert_eq!(words[0], "/usr/bin/dpkg", "{line}");
        assert!(["--remove", "--purge"].contains(&words[1]), "{line}");
        assert!(words[2].starts_with("spidercleaner-dummy-pk-"), "{line}");
    }
    let mut wanted = vec![
        format!("{ACTION}\t/usr/bin/dpkg --purge {PK_PURGE}\tno"),
        format!("{ACTION}\t/usr/bin/dpkg --purge {PK_PURGE}\task"),
        format!("{ACTION}\t/usr/bin/dpkg --remove {PK_KEEP}\tyes"),
        format!("{ACTION}\t/usr/bin/dpkg --purge {PK_PURGE}\tyes"),
    ];
    if m.has("polkit-password") {
        wanted.push(format!("{ACTION}\t/usr/bin/dpkg --remove {PK_TYPED}\task"));
    }
    for wanted in wanted {
        assert!(asked.contains(&wanted), "{wanted:?} is not in {asked:?}");
    }
    // What the test never asked for is still there.
    for id in [
        PAINT, LATE, CORE, HELD, VITAL, INK, QUILL, "gufw", "apt", "dpkg", "sudo", "polkitd",
        "pkexec",
    ] {
        assert!(installed(id), "{id}");
    }
    println!("--- all steps with the real pkexec passed");
}

fn flatpak_and_its_leftovers(m: &Machine, engine: &Engine) {
    step("flatpak uninstall --user through the engine, without the prompt");
    let app = flatpak(FLATPAK_ID, Scope::CurrentUser);
    // What the application left in the user's folder.
    let data = m.home.join(".var/app").join(FLATPAK_ID);
    std::fs::create_dir_all(data.join("cache")).unwrap();
    std::fs::create_dir_all(data.join("config")).unwrap();
    std::fs::write(data.join("cache/blob"), b"cached").unwrap();
    std::fs::write(data.join("config/settings.ini"), b"theme=dark\n").unwrap();

    let options = UninstallOptions::default();
    let preview = m.adapter.prepare_uninstall(&app, &options).unwrap();
    assert_eq!(preview.method, UninstallMethod::FlatpakUser);
    assert_eq!(preview.elevation, Elevation::None);
    assert_eq!(preview.removes.len(), 1);
    assert!(preview.removes[0].starts_with("org.example.SpiderDummy/"));
    assert!(preview.removes[0].ends_with("/stable"));

    let before = pkexec_log().len();
    let plan = engine.plan_uninstall(&app).unwrap();
    let summary = engine
        .run_uninstall(plan.body().id, plan.digest(), &CancelToken::new())
        .unwrap();
    assert_eq!(
        summary.native,
        Some(NativeOutcome::Succeeded),
        "{summary:?}"
    );
    let removal = summary.removal.clone().expect("a verified removal");
    assert_eq!(pkexec_log().len(), before);
    let after = m.adapter.inventory().unwrap();
    assert!(after.complete);
    assert!(after.find(&app).is_none());
    // The uninstall itself keeps the user's data: no --delete-data.
    assert!(data.join("config/settings.ini").exists());
    if m.has("flatpak-system") {
        assert!(
            after
                .find(&flatpak(FLATPAK_SHARED_ID, Scope::Machine))
                .is_some()
        );
    }

    step("the exact-identifier place of Linux on a real home folder: ~/.var/app/<id>");
    let scan = engine.scan_leftovers(&removal).unwrap();
    let place = RelPath::parse(&format!(".var/app/{FLATPAK_ID}")).unwrap();
    let found: Vec<_> = scan.candidates.iter().map(|c| c.path.clone()).collect();
    assert_eq!(found, std::slice::from_ref(&place), "{scan:?}");
    let chosen: Vec<_> = scan
        .candidates
        .iter()
        .filter(|c| c.selectable())
        .map(|c| c.id)
        .collect();
    assert_eq!(chosen.len(), 1, "{scan:?}");
    // Nothing is preselected here: it is the application's data, and the person decides.
    assert!(!scan.candidates[0].preselected());

    let on = spidercleaner_core::EXACT_ID_CLEANUP_ON_REAL_ROOTS;
    println!("    EXACT_ID_CLEANUP_ON_REAL_ROOTS = {on}");
    if !on {
        // Switched off: found and shown, and no plan is made.
        assert!(engine.plan_cleanup(scan.id, &chosen).is_err());
        assert!(data.exists());
        return;
    }
    let plan = engine.plan_cleanup(scan.id, &chosen).unwrap();
    let summary = engine
        .apply(plan.body().id, plan.digest(), &CancelToken::new())
        .unwrap();
    assert_eq!(summary.outcome, JobOutcome::Completed, "{summary:?}");
    assert_eq!(summary.done, 1);
    assert!(!data.exists(), "moved to the recovery folder");
    let items = engine.recovery_items().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].original, place);

    step("restore puts it back");
    let plan = engine.plan_restore(&[items[0].item]).unwrap();
    let summary = engine
        .apply(plan.body().id, plan.digest(), &CancelToken::new())
        .unwrap();
    assert_eq!(summary.outcome, JobOutcome::Completed, "{summary:?}");
    assert_eq!(std::fs::read(data.join("cache/blob")).unwrap(), b"cached");
    assert_eq!(
        std::fs::read(data.join("config/settings.ini")).unwrap(),
        b"theme=dark\n"
    );
    assert!(engine.recovery_items().unwrap().is_empty());
}
