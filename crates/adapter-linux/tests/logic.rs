//! The Linux logic against scripted command output and made-up folders. No program is started
//! and nothing outside a temporary folder is read: these tests run in every build, on every
//! system that has folders the way unix has them.
#![cfg(unix)]

use spidercleaner_adapter_linux::{IconFiles, LinuxAdapter, LinuxPorts, ToolPaths, icons};
use spidercleaner_core::{
    AppId, AppKey, AppRecord, BlockReason, BuildSafety, CancelToken, DEV_IDENTIFIER, InstallSource,
    InstalledWhen, MutationPermit, NativeOutcome, PLAN_TTL_MS, Platform, RelPath, Scope,
};
use spidercleaner_fsops::FsRoot;
use spidercleaner_platform::scripted::{Call, ScriptedRunner, TestClock};
use spidercleaner_platform::{
    AdapterKind, AppSize, CommandEnd, CommandError, CommandOutput, CommandRunner, CommandSpec,
    Elevation, ICON_MAX_BYTES, IconFormat, PlatformAdapter, PlatformError, QueryError,
    ReadOnlyReason, UninstallMethod, UninstallOptions,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const DPKG: &str = "/usr/bin/dpkg-query";
const APT: &str = "/usr/bin/apt-get";
const DPKG_TOOL: &str = "/usr/bin/dpkg";
const FLATPAK: &str = "/usr/bin/flatpak";
const SNAP: &str = "/usr/bin/snap";
const PKEXEC: &str = "/usr/bin/pkexec";

// The exact arguments, written out here and not taken from the crate: a change of a command
// must fail a test.
const LIST: &[&str] = &[
    "-W",
    "-f",
    "${binary:Package}\\t${Version}\\t${db:Status-Abbrev}\\t${Essential}\\t${Protected}\\t${Priority}\\t${Maintainer}\\t${Installed-Size}\\n",
];
const DATES: &[&str] = &[
    "-W",
    "-f",
    "${binary:Package}\\t${db-fsys:Last-Modified}\\n",
];
const OWNERS: &[&str] = &["-S", "/usr/share/applications/*.desktop"];
const FLATPAK_LIST: &[&str] = &[
    "list",
    "--app",
    "--columns=application,name,version,branch,arch,installation,size",
];
const SNAP_LIST: &[&str] = &["list", "--color=never", "--unicode=never"];

/// The simulation. A plain remove also tells apt not to purge, whatever its settings say.
fn sim_args<'a>(verb: &'a str, package: &'a str) -> Vec<&'a str> {
    let mut args = vec!["-s", "-o", "APT::Get::AutomaticRemove=false"];
    if verb == "remove" {
        args.extend(["-o", "APT::Get::Purge=false"]);
    }
    args.extend([verb, package]);
    args
}

/// What reaches the password prompt: dpkg, one verb, one package.
fn run_args<'a>(verb: &'a str, package: &'a str) -> [&'a str; 3] {
    let verb = match verb {
        "remove" => "--remove",
        "purge" => "--purge",
        other => panic!("{other}"),
    };
    [DPKG_TOOL, verb, package]
}

fn status_args(package: &str) -> [&str; 4] {
    ["-W", "-f", "${db:Status-Abbrev}\\t${Version}\\n", package]
}

fn flatpak_run_args(reference: &str) -> [&str; 5] {
    ["uninstall", "--user", "--noninteractive", "-y", reference]
}

/// A scripted runner in which some tools do not exist, or end in a way a script cannot say.
#[derive(Default)]
struct Runner {
    script: ScriptedRunner,
    missing: Mutex<Vec<PathBuf>>,
    /// The end the next changing call reports instead of an exit code.
    act_end: Mutex<Option<CommandEnd>>,
    /// Every reading call answers with this flag.
    truncate: Mutex<bool>,
}

impl Runner {
    fn is_missing(&self, spec: &CommandSpec) -> bool {
        self.missing.lock().unwrap().contains(&spec.program)
    }
}

impl CommandRunner for Runner {
    fn query(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError> {
        if self.is_missing(spec) {
            return Err(CommandError::NotFound);
        }
        let mut out = self.script.query(spec)?;
        out.truncated = *self.truncate.lock().unwrap();
        Ok(out)
    }

    fn act(
        &self,
        permit: &MutationPermit,
        spec: &CommandSpec,
        cancel: &CancelToken,
    ) -> Result<CommandOutput, CommandError> {
        if self.is_missing(spec) {
            return Err(CommandError::NotFound);
        }
        let mut out = self.script.act(permit, spec, cancel)?;
        if let Some(end) = self.act_end.lock().unwrap().take() {
            out.end = end;
        }
        Ok(out)
    }
}

/// Made-up icon files: a path and what is in it. Nothing is read from a disk. It hands out
/// the whole content whatever `max` says, so the tests see that the logic itself checks the
/// size, and it writes down every path it was asked for.
#[derive(Default)]
struct FakeIcons {
    files: Mutex<HashMap<String, Vec<u8>>>,
    asked: Mutex<Vec<(String, usize)>>,
}

impl IconFiles for FakeIcons {
    fn read(&self, path: &str, max: usize) -> Option<Vec<u8>> {
        self.asked.lock().unwrap().push((path.to_owned(), max));
        self.files.lock().unwrap().get(path).cloned()
    }
}

/// A made-up Linux: a home folder, a folder of desktop files, and scripted tools.
struct World {
    _home_dir: tempfile::TempDir,
    desktop_dir: tempfile::TempDir,
    /// The home folder as the adapter writes it.
    home_text: String,
    icons: Arc<FakeIcons>,
    runner: Arc<Runner>,
    clock: Arc<TestClock>,
    adapter: LinuxAdapter,
    permit: MutationPermit,
}

impl World {
    fn new() -> Self {
        Self::build(true)
    }

    fn build(with_desktop_root: bool) -> Self {
        Self::build_with(with_desktop_root, true)
    }

    fn build_with(with_desktop_root: bool, with_icons: bool) -> Self {
        let icons = Arc::new(FakeIcons::default());
        let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
        let home_dir = tempfile::tempdir().unwrap();
        let desktop_dir = tempfile::tempdir().unwrap();
        let home = Arc::new(FsRoot::create_sandbox(home_dir.path(), &permit).unwrap());
        let home_text = home
            .display_path(&RelPath::root())
            .to_str()
            .unwrap()
            .to_owned();
        let desktop = Arc::new(FsRoot::create_sandbox(desktop_dir.path(), &permit).unwrap());
        let runner = Arc::new(Runner::default());
        let clock = Arc::new(TestClock::at(1_000_000));
        let ports = LinuxPorts {
            home,
            desktop_files: with_desktop_root.then_some(desktop),
            runner: Arc::clone(&runner) as Arc<dyn CommandRunner>,
            tools: ToolPaths::standard(),
            user_env: vec![("HOME".to_owned(), "/home/sam".to_owned())],
            icons: with_icons.then(|| Arc::clone(&icons) as Arc<dyn IconFiles>),
        };
        let adapter = LinuxAdapter::new(
            ports,
            RelPath::root(),
            Arc::clone(&clock) as Arc<dyn spidercleaner_core::Clock>,
        )
        .unwrap();
        Self {
            _home_dir: home_dir,
            desktop_dir,
            home_text,
            icons,
            runner,
            clock,
            adapter,
            permit,
        }
    }

    fn script(&self) -> &ScriptedRunner {
        &self.runner.script
    }

    fn desktop(&self, file: &str, content: &str) {
        std::fs::write(self.desktop_dir.path().join(file), content).unwrap();
    }

    /// A system with nothing installed: every tool is there and lists nothing.
    fn empty(self) -> Self {
        self.script()
            .always(DPKG, LIST, ScriptedRunner::ok(""))
            .always(
                DPKG,
                OWNERS,
                ScriptedRunner::exit(
                    1,
                    "",
                    "dpkg-query: no path found matching pattern /usr/share/applications/*.desktop\n",
                ),
            )
            .always(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(""))
            .always(SNAP, SNAP_LIST, ScriptedRunner::ok(""));
        self
    }

    /// A usual desktop: applications of every row of the table in the design.
    fn usual(self) -> Self {
        self.script()
            .always(DPKG, LIST, ScriptedRunner::ok(USUAL_DPKG))
            .always(DPKG, OWNERS, ScriptedRunner::ok(USUAL_OWNERS))
            .always(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(USUAL_FLATPAK))
            .always(SNAP, SNAP_LIST, ScriptedRunner::ok(USUAL_SNAP));
        for (file, name) in [
            ("org.gnome.Calculator.desktop", "Calculator"),
            ("viewer.desktop", "Picture Viewer"),
            ("b-notes-second.desktop", "Notes (second window)"),
            ("a-notes.desktop", "Example Notes"),
            ("coretool.desktop", "Core Tool"),
            ("stdtool.desktop", "Standard Tool"),
            ("guard.desktop", "Guard"),
            ("gufw.desktop", "Firewall Configuration"),
            ("spidercleaner.desktop", "SpiderCleaner"),
            ("webkit.desktop", "Web View Inspector"),
        ] {
            self.desktop(
                file,
                &format!("[Desktop Entry]\nType=Application\nName={name}\n"),
            );
        }
        self.desktop(
            "helper.desktop",
            "[Desktop Entry]\nType=Application\nNoDisplay=true\nName=Helper\n",
        );
        self.desktop("link.desktop", "[Desktop Entry]\nType=Link\nName=A Link\n");
        self.desktop("noname.desktop", "[Desktop Entry]\nType=Application\n");
        self
    }

    /// A desktop file of a shown application with this `Icon=` line.
    fn desktop_with_icon(&self, file: &str, icon: &str) {
        self.desktop(
            file,
            &format!("[Desktop Entry]\nType=Application\nName=Named\nIcon={icon}\n"),
        );
    }

    fn icon_file(&self, path: &str, content: &[u8]) {
        self.icons
            .files
            .lock()
            .unwrap()
            .insert(path.to_owned(), content.to_vec());
    }

    /// Every path the adapter asked the icon files for, in order.
    fn asked_icons(&self) -> Vec<String> {
        let asked = self.icons.asked.lock().unwrap();
        // Never more than the limit of one icon is asked for.
        assert!(asked.iter().all(|(_, max)| *max == ICON_MAX_BYTES));
        asked.iter().map(|(path, _)| path.clone()).collect()
    }

    fn calls(&self) -> Vec<Call> {
        self.script().calls()
    }

    fn changing(&self) -> Vec<Call> {
        self.script().changing_calls()
    }

    fn ready(&self, id: &str, verb: &str, version: &str) {
        let line = if verb == "purge" { "Purg" } else { "Remv" };
        self.script().always(
            APT,
            &sim_args(verb, id),
            ScriptedRunner::ok(&format!(
                "NOTE: This is only a simulation!\nReading package lists...\n{line} {id} [{version}]\n"
            )),
        );
    }

    fn uninstall(&self, key: &AppKey) -> Result<NativeOutcome, PlatformError> {
        self.adapter
            .native_uninstall(&self.permit, &record(key), &CancelToken::new())
    }
}

impl Drop for World {
    /// Whatever a test did, these hold for every call the adapter ever made.
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        for call in self.calls() {
            let program = call.program.to_str().unwrap();
            for arg in &call.args {
                assert!(
                    ![
                        "--auto-remove",
                        "--autoremove",
                        "autoremove",
                        "--delete-data"
                    ]
                    .contains(&arg.as_str()),
                    "{call:?}"
                );
            }
            let has_user_env = call.env.iter().any(|(n, _)| n == "HOME");
            // One locale per call. flatpak alone gets the one that keeps letters outside
            // ASCII: in the plain C locale it prints them as question marks.
            let locales: Vec<&str> = call
                .env
                .iter()
                .filter(|(n, _)| n == "LC_ALL")
                .map(|(_, v)| v.as_str())
                .collect();
            let wanted = if program == FLATPAK { "C.UTF-8" } else { "C" };
            assert_eq!(locales, [wanted], "{call:?}");
            match program {
                // The tools that act for the whole machine learn nothing about the user.
                DPKG | APT | PKEXEC => assert_eq!(call.env.len(), 1, "{call:?}"),
                FLATPAK | SNAP => assert!(has_user_env && call.env.len() == 2, "{call:?}"),
                other => panic!("an unknown program was started: {other}"),
            }
            if call.changing {
                let args: Vec<&str> = call.args.iter().map(String::as_str).collect();
                match program {
                    PKEXEC => {
                        // dpkg, one verb, one package. Never apt, never a force option.
                        assert_eq!(args.len(), 3, "{call:?}");
                        assert_eq!(args[0], DPKG_TOOL, "{call:?}");
                        assert!(["--remove", "--purge"].contains(&args[1]), "{call:?}");
                        assert!(!args[2].starts_with('-'), "{call:?}");
                    }
                    FLATPAK => {
                        assert_eq!(args.len(), 5, "{call:?}");
                        assert_eq!(args[..4], flatpak_run_args("x")[..4], "{call:?}");
                        assert!(!args[4].starts_with('-'), "{call:?}");
                    }
                    other => panic!("{other} was started as a changing command"),
                }
            } else {
                // A reading call is a list, a status or a simulation.
                assert_ne!(program, PKEXEC, "{call:?}");
                assert_ne!(program, DPKG_TOOL, "{call:?}");
                if program == APT {
                    // apt only ever answers. A plain remove is simulated as a plain remove.
                    assert_eq!(call.args[0], "-s", "{call:?}");
                    let no_purge = call.args.iter().any(|a| a == "APT::Get::Purge=false");
                    let verb = &call.args[call.args.len() - 2];
                    assert_eq!(no_purge, verb == "remove", "{call:?}");
                }
                if program == FLATPAK || program == SNAP {
                    assert_eq!(call.args[0], "list", "{call:?}");
                }
            }
        }
    }
}

const USUAL_DPKG: &str = "\
gnome-calculator\t1:48.1-2+b1\tii \tno\tno\toptional\tDebian GNOME Maintainers <pkg-gnome@example.org>\t2534
viewer:amd64\t3.2-1\tii \tno\tno\toptional\tViewer Team <viewer@example.org>\t120
example-notes\t2.1.0\tii \tno\tno\toptional\tExample Org <notes@example.org>\t
coretool\t1.0\tii \tyes\tno\toptional\tCore People <core@example.org>\t88
stdtool\t1.0\tii \tno\tno\tstandard\tCore People <core@example.org>\t88
guard\t1.0\tii \tno\tyes\toptional\tCore People <core@example.org>\t88
gufw\t24.04\tii \tno\tno\toptional\tFirewall People <fw@example.org>\t3310
spidercleaner\t0.1.0\tii \tno\tno\toptional\tFahed Alhammadi <f@example.org>\t14200
libwebkit2gtk-4.1-0:amd64\t2.48\tii \tno\tno\toptional\tWebKit Team <w@example.org>\t98765
helper-only\t1.0\tii \tno\tno\toptional\tSomeone <s@example.org>\t10
link-only\t1.0\tii \tno\tno\toptional\tSomeone <s@example.org>\t10
noname\t0.9\tii \tno\tno\toptional\tSomeone <s@example.org>\t0
old-notes\t1.0\trc \tno\tno\toptional\tSomeone <s@example.org>\t
libc6:amd64\t2.41-12\tii \tno\tno\toptional\tGNU Libc Maintainers <libc@example.org>\t13364
bash\t5.2.37\tii \tyes\tno\trequired\tMatthias Klose <doko@example.org>\t7273
";

const USUAL_OWNERS: &str = "\
gnome-calculator: /usr/share/applications/org.gnome.Calculator.desktop
viewer:amd64: /usr/share/applications/viewer.desktop
example-notes: /usr/share/applications/b-notes-second.desktop
example-notes: /usr/share/applications/a-notes.desktop
coretool: /usr/share/applications/coretool.desktop
stdtool: /usr/share/applications/stdtool.desktop
guard: /usr/share/applications/guard.desktop
gufw: /usr/share/applications/gufw.desktop
spidercleaner: /usr/share/applications/spidercleaner.desktop
libwebkit2gtk-4.1-0:amd64: /usr/share/applications/webkit.desktop
helper-only: /usr/share/applications/helper.desktop
link-only: /usr/share/applications/link.desktop
noname: /usr/share/applications/noname.desktop
old-notes: /usr/share/applications/old-notes.desktop
one, two: /usr/share/applications/shared.desktop
diversion by other from: /usr/share/applications/moved.desktop
";

const USUAL_FLATPAK: &str = "\
org.example.Notes\tExample Notes\t2.1\tstable\tx86_64\tuser\t1.5\u{a0}MB
org.example.Draw\tDraw\t\tstable\tx86_64\tsystem\t250.0\u{a0}MB
org.example.Twice\tTwice\t1\tstable\tx86_64\tuser\t4.1\u{a0}kB
org.example.Twice\tTwice\t2\tbeta\tx86_64\tuser\t2.0\u{a0}kB
io.spidercleaner.desktop\tSpiderCleaner\t0.1.0\tstable\tx86_64\tuser\t14.2\u{a0}MB
";

const USUAL_SNAP: &str = "\
Name      Version   Rev    Tracking       Publisher    Notes
core22    20240111  1122   latest/stable  canonical**  base
firefox   121.0-2   3626   latest/stable  mozilla**    -
snapd     2.60.4    20290  latest/stable  canonical**  snapd
";

fn deb(id: &str) -> AppKey {
    key(InstallSource::Deb, Scope::Machine, id)
}

fn flatpak_user(id: &str) -> AppKey {
    key(InstallSource::Flatpak, Scope::CurrentUser, id)
}

fn key(source: InstallSource, scope: Scope, id: &str) -> AppKey {
    AppKey {
        source,
        scope,
        id: AppId::new(id).unwrap(),
    }
}

/// What a caller might hand in. The adapter must not trust anything of it but the key.
fn record(key: &AppKey) -> AppRecord {
    AppRecord {
        key: key.clone(),
        name: "whatever the caller says".to_owned(),
        version: Some("0".to_owned()),
        publisher: None,
        blockers: Vec::new(),
        installed_for: None,
        installed: None,
    }
}

const NOTES_REF: &str = "org.example.Notes/x86_64/stable";

// ---- the list ----

#[test]
fn an_empty_system_is_a_complete_empty_list() {
    let world = World::new().empty();
    let first = world.adapter.inventory().unwrap();
    assert!(first.complete);
    assert!(first.apps.is_empty());
    assert_eq!(first.taken_at_ms, 1_000_000);
    let second = world.adapter.inventory().unwrap();
    assert!(second.generation > first.generation);
    assert_eq!(world.adapter.kind(), AdapterKind::System);
    assert_eq!(world.adapter.platform(), Platform::Linux);
    assert!(world.adapter.home().is_root());
    assert!(world.adapter.access_gaps().is_empty());
    assert!(world.changing().is_empty());
    // Four reading commands per look, nothing else.
    assert_eq!(world.calls().len(), 8);
}

#[test]
fn a_usual_system_lists_every_kind_with_its_reasons() {
    let world = World::new().usual();
    let inventory = world.adapter.inventory().unwrap();
    assert!(inventory.complete);
    let ids: Vec<(InstallSource, Scope, &str)> = inventory
        .apps
        .iter()
        .map(|a| (a.key.source, a.key.scope, a.key.id.as_str()))
        .collect();
    use InstallSource::{Deb, Flatpak, Snap};
    use Scope::{CurrentUser, Machine};
    assert_eq!(
        ids,
        [
            (Deb, Machine, "coretool"),
            (Deb, Machine, "example-notes"),
            (Deb, Machine, "gnome-calculator"),
            (Deb, Machine, "guard"),
            (Deb, Machine, "gufw"),
            (Deb, Machine, "libwebkit2gtk-4.1-0:amd64"),
            (Deb, Machine, "noname"),
            (Deb, Machine, "spidercleaner"),
            (Deb, Machine, "stdtool"),
            (Deb, Machine, "viewer:amd64"),
            (Flatpak, CurrentUser, "io.spidercleaner.desktop"),
            (Flatpak, CurrentUser, "org.example.Notes"),
            (Flatpak, CurrentUser, "org.example.Twice"),
            (Flatpak, Machine, "org.example.Draw"),
            (Snap, Machine, "firefox"),
        ]
    );
    let find = |key: &AppKey| inventory.find(key).unwrap().clone();

    let calculator = find(&deb("gnome-calculator"));
    assert_eq!(calculator.name, "Calculator");
    assert_eq!(calculator.version.as_deref(), Some("1:48.1-2+b1"));
    // The address of the maintainer is not shown.
    assert_eq!(
        calculator.publisher.as_deref(),
        Some("Debian GNOME Maintainers")
    );
    assert!(calculator.blockers.is_empty());

    // The name comes from the first desktop file by file name. Without a name it is the package.
    assert_eq!(find(&deb("example-notes")).name, "Example Notes");
    assert_eq!(find(&deb("noname")).name, "noname");
    assert!(find(&deb("viewer:amd64")).blockers.is_empty());

    for (id, blocker) in [
        ("coretool", BlockReason::SystemComponent),
        ("stdtool", BlockReason::SystemComponent),
        ("guard", BlockReason::SystemComponent),
        ("gufw", BlockReason::SecurityProduct),
        ("spidercleaner", BlockReason::SelfOrRuntime),
        ("libwebkit2gtk-4.1-0:amd64", BlockReason::SelfOrRuntime),
    ] {
        assert_eq!(find(&deb(id)).blockers, [blocker], "{id}");
    }

    assert!(find(&flatpak_user("org.example.Notes")).blockers.is_empty());
    assert_eq!(
        find(&flatpak_user("org.example.Twice")).blockers,
        [BlockReason::UnsupportedSource]
    );
    assert_eq!(
        find(&flatpak_user("io.spidercleaner.desktop")).blockers,
        [BlockReason::SelfOrRuntime]
    );
    let draw = find(&key(Flatpak, Machine, "org.example.Draw"));
    assert_eq!(draw.blockers, [BlockReason::UnsupportedSource]);
    assert_eq!(draw.version, None);
    let firefox = find(&key(Snap, Machine, "firefox"));
    assert_eq!(firefox.blockers, [BlockReason::UnsupportedSource]);
    assert_eq!(firefox.publisher.as_deref(), Some("mozilla"));
    assert!(world.changing().is_empty());
}

#[test]
fn the_detail_names_the_fine_reason_and_the_method() {
    let world = World::new().usual();
    world.ready("gnome-calculator", "remove", "1:48.1-2+b1");
    let detail = |key: &AppKey| world.adapter.detail(key).unwrap();

    let calculator = detail(&deb("gnome-calculator"));
    assert!(calculator.read_only.is_empty());
    assert_eq!(calculator.method, Some(UninstallMethod::AptRemove));
    assert_eq!(
        calculator.location.as_deref(),
        Some("/usr/share/applications/org.gnome.Calculator.desktop")
    );

    let notes = detail(&flatpak_user("org.example.Notes"));
    assert!(notes.read_only.is_empty());
    assert_eq!(notes.method, Some(UninstallMethod::FlatpakUser));

    use ReadOnlyReason::*;
    for (key, reasons) in [
        (deb("coretool"), vec![EssentialPackage]),
        (deb("stdtool"), vec![EssentialPackage]),
        (deb("guard"), vec![EssentialPackage]),
        (deb("gufw"), vec![Denied(BlockReason::SecurityProduct)]),
        (
            deb("spidercleaner"),
            vec![Denied(BlockReason::SelfOrRuntime)],
        ),
        (
            key(InstallSource::Flatpak, Scope::Machine, "org.example.Draw"),
            vec![FlatpakSystemWide],
        ),
        (flatpak_user("org.example.Twice"), vec![Duplicate]),
        (
            key(InstallSource::Snap, Scope::Machine, "firefox"),
            vec![Snap],
        ),
    ] {
        let detail = detail(&key);
        assert_eq!(detail.read_only, reasons, "{key:?}");
        assert_eq!(detail.method, None, "{key:?}");
    }
    assert_eq!(
        world.adapter.detail(&deb("no-such-package")),
        Err(PlatformError::NotFound)
    );
    assert!(world.changing().is_empty());
}

#[test]
fn a_multi_architecture_package_keeps_its_full_name_as_the_id() {
    let world = World::new().usual();
    // apt writes the machine's own architecture without the suffix.
    world.script().always(
        APT,
        &sim_args("remove", "viewer:amd64"),
        ScriptedRunner::ok("Remv viewer [3.2-1]\n"),
    );
    let preview = world
        .adapter
        .prepare_uninstall(&deb("viewer:amd64"), &UninstallOptions::default())
        .unwrap();
    assert_eq!(preview.removes, ["viewer"]);
    world
        .script()
        .always(
            PKEXEC,
            &run_args("remove", "viewer:amd64"),
            ScriptedRunner::ok(""),
        )
        .always(
            DPKG,
            &status_args("viewer:amd64"),
            ScriptedRunner::ok("rc \t3.2-1\n"),
        );
    assert_eq!(
        world.uninstall(&deb("viewer:amd64")),
        Ok(NativeOutcome::Succeeded)
    );
    assert_eq!(world.changing().len(), 1);
}

#[test]
fn a_name_without_architecture_is_not_trusted_when_two_architectures_are_installed() {
    let world = World::new();
    world
        .script()
        .always(
            DPKG,
            LIST,
            ScriptedRunner::ok(
                "viewer:amd64\t3.2-1\tii \tno\tno\toptional\tV <v@example.org>\t120\n\
                 viewer:i386\t3.2-1\tii \tno\tno\toptional\tV <v@example.org>\t120\n",
            ),
        )
        .always(
            DPKG,
            OWNERS,
            ScriptedRunner::ok("viewer:i386: /usr/share/applications/viewer.desktop\n"),
        )
        .always(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(""))
        .always(SNAP, SNAP_LIST, ScriptedRunner::ok(""))
        .always(
            APT,
            &sim_args("remove", "viewer:i386"),
            ScriptedRunner::ok("Remv viewer [3.2-1]\n"),
        );
    world.desktop(
        "viewer.desktop",
        "[Desktop Entry]\nType=Application\nName=Viewer\n",
    );
    assert_eq!(
        world
            .adapter
            .prepare_uninstall(&deb("viewer:i386"), &UninstallOptions::default()),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert!(world.changing().is_empty());
}

#[test]
fn missing_tools_are_an_answer_and_the_list_is_complete() {
    let world = World::new().usual();
    *world.runner.missing.lock().unwrap() = vec![FLATPAK.into(), SNAP.into()];
    let inventory = world.adapter.inventory().unwrap();
    assert!(inventory.complete);
    assert_eq!(inventory.apps.len(), 10);
    assert!(
        inventory
            .apps
            .iter()
            .all(|a| a.key.source == InstallSource::Deb)
    );
    // An application of a kind that does not exist here is simply not installed.
    assert_eq!(
        world.adapter.preflight(&flatpak_user("org.example.Notes")),
        Err(PlatformError::NotFound)
    );

    *world.runner.missing.lock().unwrap() = vec![DPKG.into(), FLATPAK.into(), SNAP.into()];
    let inventory = world.adapter.inventory().unwrap();
    assert!(inventory.complete);
    assert!(inventory.apps.is_empty());
}

#[test]
fn a_system_with_snapd_and_no_snap_is_a_complete_list_without_snaps() {
    // What real snap 2.78 does when nothing is installed (Ubuntu 24.04 and 26.04): exit code
    // 0, nothing on the standard output, one line on the error output.
    let world = World::new();
    world
        .script()
        .always(DPKG, LIST, ScriptedRunner::ok(""))
        .always(
            DPKG,
            OWNERS,
            ScriptedRunner::exit(
                1,
                "",
                "dpkg-query: no path found matching pattern /usr/share/applications/*.desktop\n",
            ),
        )
        .always(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(""))
        .always(
            SNAP,
            SNAP_LIST,
            ScriptedRunner::exit(
                0,
                "",
                "No snaps are installed yet. Try 'snap install hello-world'.\n",
            ),
        );
    let list = world.adapter.inventory().unwrap();
    assert!(list.complete, "{list:?}");
    assert!(list.apps.is_empty(), "{list:?}");
}

#[test]
fn a_tool_that_fails_makes_the_list_incomplete_and_never_empty_by_mistake() {
    let world = World::new();
    world
        .script()
        .always(DPKG, LIST, ScriptedRunner::ok(USUAL_DPKG))
        .always(DPKG, OWNERS, ScriptedRunner::ok(USUAL_OWNERS))
        .always(
            FLATPAK,
            FLATPAK_LIST,
            ScriptedRunner::exit(1, "", "error: Unable to load summary\n"),
        )
        .always(
            SNAP,
            SNAP_LIST,
            ScriptedRunner::exit(1, "", "error: cannot communicate with server\n"),
        );
    world.desktop(
        "org.gnome.Calculator.desktop",
        "[Desktop Entry]\nType=Application\nName=Calculator\n",
    );
    let inventory = world.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert!(inventory.find(&deb("gnome-calculator")).is_some());
    // "Could not be read" is not "not installed".
    for key in [
        flatpak_user("org.example.Notes"),
        key(InstallSource::Snap, Scope::Machine, "firefox"),
    ] {
        assert!(matches!(
            world.adapter.preflight(&key),
            Err(PlatformError::Query(QueryError::Failed(_)))
        ));
        assert!(matches!(
            world.adapter.detail(&key),
            Err(PlatformError::Query(QueryError::Failed(_)))
        ));
        assert!(matches!(
            world
                .adapter
                .prepare_uninstall(&key, &UninstallOptions::default()),
            Err(PlatformError::Query(QueryError::Failed(_)))
        ));
        assert!(matches!(
            world.uninstall(&key),
            Err(PlatformError::Query(QueryError::Failed(_)))
        ));
    }
    assert!(world.changing().is_empty());
}

#[test]
fn a_failing_dpkg_is_not_an_empty_system() {
    for (list, owners) in [
        (
            ScriptedRunner::exit(2, "", "dpkg-query: error: cannot open database\n"),
            ScriptedRunner::ok(USUAL_OWNERS),
        ),
        (
            ScriptedRunner::ok(USUAL_DPKG),
            ScriptedRunner::exit(2, "", "dpkg-query: error: something else\n"),
        ),
        (
            // Exit code 1 with any other message is not "no such file".
            ScriptedRunner::ok(USUAL_DPKG),
            ScriptedRunner::exit(1, "", "dpkg-query: error: something else\n"),
        ),
        (
            ScriptedRunner::ok("apt\t3.0.4\tii \n"),
            ScriptedRunner::ok(USUAL_OWNERS),
        ),
    ] {
        let world = World::new();
        world
            .script()
            .always(DPKG, LIST, list)
            .always(DPKG, OWNERS, owners)
            .always(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(""))
            .always(SNAP, SNAP_LIST, ScriptedRunner::ok(""));
        let inventory = world.adapter.inventory().unwrap();
        assert!(!inventory.complete);
        assert!(inventory.apps.is_empty());
        assert!(matches!(
            world.adapter.preflight(&deb("gnome-calculator")),
            Err(PlatformError::Query(_))
        ));
        assert!(matches!(
            world.uninstall(&deb("gnome-calculator")),
            Err(PlatformError::Query(_))
        ));
        assert!(world.changing().is_empty());
    }
}

#[test]
fn a_command_that_was_not_expected_or_was_cut_off_is_not_an_answer() {
    // Nothing is scripted: every tool answers "not scripted", which is a failure.
    let world = World::new();
    let inventory = world.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert!(inventory.apps.is_empty());

    let world = World::new().usual();
    *world.runner.truncate.lock().unwrap() = true;
    let inventory = world.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert!(inventory.apps.is_empty());
}

#[test]
fn desktop_files_that_cannot_be_looked_at_make_the_list_incomplete() {
    // The folder could not be opened, and dpkg names files in it.
    let world = World::build(false).usual();
    let inventory = world.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert!(
        inventory
            .apps
            .iter()
            .all(|a| a.key.source != InstallSource::Deb)
    );
    assert!(matches!(
        world.adapter.preflight(&deb("gnome-calculator")),
        Err(PlatformError::Query(QueryError::Failed(_)))
    ));

    // Without the folder and without any file named by dpkg, nothing is missing.
    let world = World::build(false).empty();
    assert!(world.adapter.inventory().unwrap().complete);

    // One file is larger than the limit: the others are listed, the list is incomplete.
    let world = World::new().usual();
    world.desktop(
        "org.gnome.Calculator.desktop",
        &format!(
            "[Desktop Entry]\nType=Application\nName=Big\n#{}\n",
            "x".repeat(300_000)
        ),
    );
    let inventory = world.adapter.inventory().unwrap();
    assert!(!inventory.complete);
    assert!(inventory.find(&deb("gnome-calculator")).is_none());
    assert!(inventory.find(&deb("example-notes")).is_some());
}

#[test]
fn a_desktop_file_that_is_gone_or_a_link_does_not_count_and_is_not_followed() {
    let world = World::new().usual();
    std::fs::remove_file(world.desktop_dir.path().join("viewer.desktop")).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("real.desktop");
    std::fs::write(&target, "[Desktop Entry]\nType=Application\nName=Outside\n").unwrap();
    let link = world
        .desktop_dir
        .path()
        .join("org.gnome.Calculator.desktop");
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let inventory = world.adapter.inventory().unwrap();
    assert!(inventory.complete);
    assert!(inventory.find(&deb("viewer:amd64")).is_none());
    assert!(inventory.find(&deb("gnome-calculator")).is_none());
    assert!(inventory.find(&deb("example-notes")).is_some());
}

#[test]
fn names_that_could_be_read_as_options_are_never_listed_and_never_passed_on() {
    let world = World::new();
    world
        .script()
        .always(
            DPKG,
            LIST,
            ScriptedRunner::ok(
                "-o\t1\tii \tno\tno\toptional\tEvil <e@example.org>\t1\n\
                 --auto-remove\t1\tii \tno\tno\toptional\tEvil <e@example.org>\t1\n\
                 Evil Name\t1\tii \tno\tno\toptional\tEvil <e@example.org>\t1\n\
                 good-one\t1\tii \tno\tno\toptional\tGood <g@example.org>\t1\n",
            ),
        )
        .always(
            DPKG,
            OWNERS,
            ScriptedRunner::ok(
                "-o: /usr/share/applications/evil.desktop\n\
                 --auto-remove: /usr/share/applications/evil2.desktop\n\
                 Evil Name: /usr/share/applications/evil3.desktop\n\
                 good-one: /usr/share/applications/../../../etc/passwd.desktop\n\
                 good-one: /usr/share/applications/good.desktop\n",
            ),
        )
        .always(
            FLATPAK,
            FLATPAK_LIST,
            ScriptedRunner::ok(
                "--delete-data\tEvil\t1\tstable\tx86_64\tuser\t1.0\u{a0}kB\n\
                 -evil.App\tEvil\t1\tstable\tx86_64\tuser\t1.0\u{a0}kB\n\
                 org.example.Ok\tOk\t1\t--delete-data\tx86_64\tuser\t1.0\u{a0}kB\n",
            ),
        )
        .always(SNAP, SNAP_LIST, ScriptedRunner::ok(""));
    for file in [
        "evil.desktop",
        "evil2.desktop",
        "evil3.desktop",
        "good.desktop",
    ] {
        world.desktop(file, "[Desktop Entry]\nType=Application\nName=X\n");
    }
    let inventory = world.adapter.inventory().unwrap();
    let ids: Vec<&str> = inventory.apps.iter().map(|a| a.key.id.as_str()).collect();
    assert_eq!(ids, ["good-one"]);
    // Asked for by hand, such a name is not installed. No command is built from it.
    let before = world.calls().len();
    for id in ["-o", "--auto-remove"] {
        assert_eq!(
            world
                .adapter
                .prepare_uninstall(&deb(id), &UninstallOptions::default()),
            Err(PlatformError::NotFound)
        );
        assert_eq!(world.uninstall(&deb(id)), Err(PlatformError::NotFound));
    }
    assert_eq!(
        world.uninstall(&flatpak_user("--delete-data")),
        Err(PlatformError::NotFound)
    );
    for call in &world.calls()[before..] {
        assert!(
            call.args == LIST
                || call.args == OWNERS
                || call.args == DATES
                || call.args == FLATPAK_LIST
                || call.args == SNAP_LIST,
            "{call:?}"
        );
    }
    assert!(world.changing().is_empty());
}

// ---- the simulation ----

#[test]
fn a_preview_lists_exactly_what_the_simulation_named() {
    let world = World::new().usual();
    world.ready("gnome-calculator", "remove", "1:48.1-2+b1");
    world.ready("gnome-calculator", "purge", "1:48.1-2+b1");
    let app = deb("gnome-calculator");
    let preview = world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    assert_eq!(preview.app, app);
    assert_eq!(preview.method, UninstallMethod::AptRemove);
    assert_eq!(preview.removes, ["gnome-calculator"]);
    assert_eq!(preview.elevation, Elevation::SystemPrompt);
    assert!(!preview.options.remove_system_settings);
    let purge = UninstallOptions {
        remove_system_settings: true,
    };
    let preview = world.adapter.prepare_uninstall(&app, &purge).unwrap();
    assert!(preview.options.remove_system_settings);
    // A simulation is a reading call. Nothing was started that changes anything.
    assert!(world.changing().is_empty());
    let sims: Vec<Call> = world
        .calls()
        .into_iter()
        .filter(|c| c.program.as_path() == Path::new(APT))
        .collect();
    assert_eq!(sims.len(), 2);
    assert_eq!(sims[0].args, sim_args("remove", "gnome-calculator"));
    assert_eq!(sims[1].args, sim_args("purge", "gnome-calculator"));
}

#[test]
fn a_simulation_that_does_more_than_remove_the_one_package_blocks_it() {
    let cases = [
        // A second package goes along.
        "Remv gnome-calculator [1:48.1-2+b1]\nRemv gnome-core [1:48+1]\n",
        // Only another package is named.
        "Remv other-package [1.0]\n",
        // Something would be installed or configured.
        "Remv gnome-calculator [1:48.1-2+b1]\nInst replacement [2.0] (2.1 Debian:13 [amd64])\n",
        "Remv gnome-calculator [1:48.1-2+b1]\nConf replacement (2.1 Debian:13 [amd64])\n",
        // A purge where a remove was asked for.
        "Purg gnome-calculator [1:48.1-2+b1]\n",
        // Another version than dpkg has.
        "Remv gnome-calculator [1:49.0-1]\n",
        // Another architecture of it.
        "Remv gnome-calculator:i386 [1:48.1-2+b1]\n",
    ];
    for text in cases {
        let world = World::new().usual();
        let app = deb("gnome-calculator");
        world.script().always(
            APT,
            &sim_args("remove", "gnome-calculator"),
            ScriptedRunner::ok(text),
        );
        assert_eq!(
            world
                .adapter
                .prepare_uninstall(&app, &UninstallOptions::default()),
            Err(PlatformError::Blocked(BlockReason::UnsupportedSource)),
            "{text:?}"
        );
        // The detail says why, and the list shows it as blocked from now on.
        assert_eq!(
            world.adapter.detail(&app).unwrap().read_only,
            [ReadOnlyReason::WouldRemoveOthers]
        );
        assert_eq!(
            world
                .adapter
                .inventory()
                .unwrap()
                .find(&app)
                .unwrap()
                .blockers,
            [BlockReason::UnsupportedSource]
        );
        assert_eq!(
            world.adapter.preflight(&app).unwrap().blockers,
            [BlockReason::UnsupportedSource]
        );
        // No preview was made, so nothing can be started.
        assert_eq!(world.uninstall(&app), Err(PlatformError::NotPrepared));
        assert!(world.changing().is_empty(), "{text:?}");
    }
}

#[test]
fn the_detail_alone_finds_out_that_a_removal_would_take_more() {
    let world = World::new().usual();
    let app = deb("gnome-calculator");
    world.script().once(
        APT,
        &sim_args("remove", "gnome-calculator"),
        ScriptedRunner::ok("Remv gnome-calculator [1:48.1-2+b1]\nRemv gnome-core [1:48+1]\n"),
    );
    let detail = world.adapter.detail(&app).unwrap();
    assert_eq!(detail.read_only, [ReadOnlyReason::WouldRemoveOthers]);
    assert_eq!(detail.method, None);
    assert_eq!(
        world
            .adapter
            .inventory()
            .unwrap()
            .find(&app)
            .unwrap()
            .blockers,
        [BlockReason::UnsupportedSource]
    );
    assert_eq!(
        world.adapter.preflight(&app).unwrap().blockers,
        [BlockReason::UnsupportedSource]
    );
    // The other package is removed later. The next look asks apt again, and the old answer
    // does not decide. (Found by the test on a real system.)
    world.ready("gnome-calculator", "remove", "1:48.1-2+b1");
    let preview = world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    assert_eq!(preview.removes, ["gnome-calculator"]);
    assert!(
        world
            .adapter
            .inventory()
            .unwrap()
            .find(&app)
            .unwrap()
            .blockers
            .is_empty()
    );
    assert!(world.adapter.detail(&app).unwrap().read_only.is_empty());
    assert!(world.changing().is_empty());
}

#[test]
fn a_simulation_that_fails_or_names_nothing_is_an_error_and_no_preview() {
    for output in [
        ScriptedRunner::exit(100, "", "E: Unable to locate package gnome-calculator\n"),
        ScriptedRunner::ok("Package 'gnome-calculator' is not installed, so not removed\n"),
        ScriptedRunner::ok("Remv --evil [1]\n"),
        CommandOutput {
            end: CommandEnd::TimedOut,
            stdout: Vec::new(),
            stderr: Vec::new(),
            truncated: false,
        },
    ] {
        let world = World::new().usual();
        let app = deb("gnome-calculator");
        world
            .script()
            .always(APT, &sim_args("remove", "gnome-calculator"), output);
        assert!(matches!(
            world
                .adapter
                .prepare_uninstall(&app, &UninstallOptions::default()),
            Err(PlatformError::Query(_))
        ));
        assert_eq!(world.uninstall(&app), Err(PlatformError::NotPrepared));
        assert!(world.changing().is_empty());
    }
}

// ---- the uninstall ----

#[test]
fn nothing_is_uninstalled_without_a_preview() {
    let world = World::new().usual();
    world.ready("gnome-calculator", "remove", "1:48.1-2+b1");
    assert_eq!(
        world.uninstall(&deb("gnome-calculator")),
        Err(PlatformError::NotPrepared)
    );
    assert_eq!(
        world.uninstall(&flatpak_user("org.example.Notes")),
        Err(PlatformError::NotPrepared)
    );
    assert!(world.changing().is_empty());
}

#[test]
fn a_preview_is_too_old_after_the_time_a_plan_lives() {
    let world = World::new().usual();
    world.ready("gnome-calculator", "remove", "1:48.1-2+b1");
    let app = deb("gnome-calculator");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    world.clock.advance(PLAN_TTL_MS + 1);
    assert_eq!(world.uninstall(&app), Err(PlatformError::NotPrepared));
    assert!(world.changing().is_empty());
}

#[test]
fn the_exact_command_is_started_once_and_the_preview_is_used_up() {
    let world = World::new().usual();
    world.ready("gnome-calculator", "remove", "1:48.1-2+b1");
    let app = deb("gnome-calculator");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    world.clock.advance(PLAN_TTL_MS);
    world
        .script()
        .once(
            PKEXEC,
            &run_args("remove", "gnome-calculator"),
            ScriptedRunner::ok("Removing gnome-calculator (1:48.1-2+b1) ...\n"),
        )
        .always(
            DPKG,
            &status_args("gnome-calculator"),
            ScriptedRunner::exit(
                1,
                "",
                "dpkg-query: no packages found matching gnome-calculator\n",
            ),
        );
    assert_eq!(world.uninstall(&app), Ok(NativeOutcome::Succeeded));
    let changing = world.changing();
    assert_eq!(changing.len(), 1);
    assert_eq!(changing[0].program, PathBuf::from(PKEXEC));
    assert_eq!(
        changing[0].args,
        ["/usr/bin/dpkg", "--remove", "gnome-calculator"]
    );
    assert_eq!(changing[0].env, [("LC_ALL".to_owned(), "C".to_owned())]);
    // The simulation ran again right before the run: once for the preview, once now.
    let sims = world
        .calls()
        .iter()
        .filter(|c| c.args == sim_args("remove", "gnome-calculator"))
        .count();
    assert_eq!(sims, 2);
    // A second uninstall needs a new preview.
    assert_eq!(world.uninstall(&app), Err(PlatformError::NotPrepared));
    assert_eq!(world.changing().len(), 1);
}

#[test]
fn the_purge_option_changes_one_word_of_the_command() {
    let world = World::new().usual();
    world.ready("gnome-calculator", "purge", "1:48.1-2+b1");
    let app = deb("gnome-calculator");
    let purge = UninstallOptions {
        remove_system_settings: true,
    };
    world.adapter.prepare_uninstall(&app, &purge).unwrap();
    world
        .script()
        .once(
            PKEXEC,
            &run_args("purge", "gnome-calculator"),
            ScriptedRunner::ok(""),
        )
        .always(
            DPKG,
            &status_args("gnome-calculator"),
            ScriptedRunner::ok("un \t\n"),
        );
    assert_eq!(world.uninstall(&app), Ok(NativeOutcome::Succeeded));
    assert_eq!(
        world.changing()[0].args,
        ["/usr/bin/dpkg", "--purge", "gnome-calculator"]
    );
    // No simulation of a plain remove was made for this purge.
    assert!(
        !world
            .calls()
            .iter()
            .any(|c| c.args == sim_args("remove", "gnome-calculator"))
    );
}

#[test]
fn a_simulation_that_differs_the_second_time_stops_the_uninstall() {
    let second_answers = [
        ScriptedRunner::ok("Remv gnome-calculator [1:48.1-2+b1]\nRemv gnome-core [1:48+1]\n"),
        ScriptedRunner::ok(
            "Remv gnome-calculator [1:48.1-2+b1]\nInst other [1] (2 Debian:13 [amd64])\n",
        ),
        ScriptedRunner::ok("Remv gnome-calculator [1:49.0-1]\n"),
    ];
    for second in second_answers {
        let world = World::new().usual();
        let app = deb("gnome-calculator");
        world
            .script()
            .once(
                APT,
                &sim_args("remove", "gnome-calculator"),
                ScriptedRunner::ok("Remv gnome-calculator [1:48.1-2+b1]\n"),
            )
            .once(APT, &sim_args("remove", "gnome-calculator"), second);
        world
            .adapter
            .prepare_uninstall(&app, &UninstallOptions::default())
            .unwrap();
        assert_eq!(world.uninstall(&app), Err(PlatformError::PreviewChanged));
        assert!(world.changing().is_empty());
        // The preview is gone with the refusal.
        assert!(matches!(
            world.uninstall(&app),
            Err(PlatformError::Blocked(_) | PlatformError::NotPrepared)
        ));
        assert!(world.changing().is_empty());
    }
}

#[test]
fn a_second_simulation_that_fails_stops_the_uninstall() {
    let world = World::new().usual();
    let app = deb("gnome-calculator");
    world
        .script()
        .once(
            APT,
            &sim_args("remove", "gnome-calculator"),
            ScriptedRunner::ok("Remv gnome-calculator [1:48.1-2+b1]\n"),
        )
        .once(
            APT,
            &sim_args("remove", "gnome-calculator"),
            ScriptedRunner::exit(
                100,
                "",
                "E: Could not get lock /var/lib/dpkg/lock-frontend\n",
            ),
        );
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    assert!(matches!(
        world.uninstall(&app),
        Err(PlatformError::Query(QueryError::Failed(_)))
    ));
    assert!(world.changing().is_empty());
}

#[test]
fn another_version_than_the_previewed_one_is_not_uninstalled() {
    let world = World::new().usual();
    world.ready("example-notes", "remove", "2.1.0");
    let app = deb("example-notes");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    // The package is upgraded between the preview and the uninstall. The newer answer for the
    // list is scripted in front of the standing one.
    world.script().once(
        DPKG,
        LIST,
        ScriptedRunner::ok(&USUAL_DPKG.replace("example-notes\t2.1.0", "example-notes\t2.2.0")),
    );
    assert_eq!(world.uninstall(&app), Err(PlatformError::PreviewChanged));
    assert!(world.changing().is_empty());
}

/// Prepares the calculator, scripts the end of the run and what dpkg says afterwards.
fn run_with(
    end: CommandOutput,
    status: Option<CommandOutput>,
) -> (World, Result<NativeOutcome, PlatformError>) {
    let world = World::new().usual();
    world.ready("gnome-calculator", "remove", "1:48.1-2+b1");
    let app = deb("gnome-calculator");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    world
        .script()
        .once(PKEXEC, &run_args("remove", "gnome-calculator"), end);
    if let Some(status) = status {
        world
            .script()
            .always(DPKG, &status_args("gnome-calculator"), status);
    }
    let outcome = world.uninstall(&app);
    (world, outcome)
}

#[test]
fn exit_code_zero_is_a_success_only_when_dpkg_says_the_package_is_gone() {
    for gone in [
        ScriptedRunner::ok("rc \t1:48.1-2+b1\n"),
        ScriptedRunner::ok("un \t\n"),
        ScriptedRunner::exit(
            1,
            "",
            "dpkg-query: no packages found matching gnome-calculator\n",
        ),
    ] {
        let (_world, outcome) = run_with(ScriptedRunner::ok(""), Some(gone));
        assert_eq!(outcome, Ok(NativeOutcome::Succeeded));
    }
    for still in [
        "ii \t1:48.1-2+b1\n",
        "iU \t1:48.1-2+b1\n",
        "iF \t1:48.1-2+b1\n",
        "iH \t1:48.1-2+b1\n",
    ] {
        let (_world, outcome) = run_with(ScriptedRunner::ok(""), Some(ScriptedRunner::ok(still)));
        let Ok(NativeOutcome::Failed { exit_code, message }) = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(exit_code, Some(0));
        assert!(message.contains("still installed"), "{message}");
    }
    // dpkg cannot be asked: not verified, so not a success.
    for unknown in [
        ScriptedRunner::exit(2, "", "dpkg-query: error: database is locked\n"),
        ScriptedRunner::ok(""),
        ScriptedRunner::ok("rc \t1:48.1-2+b1\nii \t1:48.1-2+b1\n"),
    ] {
        let (_world, outcome) = run_with(ScriptedRunner::ok(""), Some(unknown));
        let Ok(NativeOutcome::Failed { exit_code, message }) = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(exit_code, Some(0));
        assert!(message.contains("Not verified"), "{message}");
    }
}

#[test]
fn an_error_of_dpkg_is_a_failure_with_its_message() {
    let long = "E: Sub-process /usr/bin/dpkg returned an error code (1)\u{7}\n".repeat(200);
    let (world, outcome) = run_with(
        ScriptedRunner::exit(100, "Removing gnome-calculator ...\n", &long),
        Some(ScriptedRunner::ok("ii \t1:48.1-2+b1\n")),
    );
    let Ok(NativeOutcome::Failed { exit_code, message }) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(exit_code, Some(100));
    assert!(message.contains("Sub-process /usr/bin/dpkg returned an error code"));
    assert!(message.chars().count() <= 2000);
    assert!(!message.chars().any(|c| c.is_control() && c != '\n'));
    assert_eq!(world.changing().len(), 1);

    // Without error output the end of the normal output is shown.
    let (_world, outcome) = run_with(
        ScriptedRunner::exit(100, "line one\nlast line of apt\n", ""),
        None,
    );
    let Ok(NativeOutcome::Failed { message, .. }) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(message.contains("last line of apt"));
}

#[test]
fn a_dismissed_password_prompt_is_a_cancel_and_a_missing_one_a_failure() {
    let (world, outcome) = run_with(
        ScriptedRunner::exit(
            126,
            "",
            "Error executing command as another user: Request dismissed\n",
        ),
        Some(ScriptedRunner::ok("ii \t1:48.1-2+b1\n")),
    );
    assert_eq!(outcome, Ok(NativeOutcome::Cancelled));
    assert_eq!(world.changing().len(), 1);

    let (_world, outcome) = run_with(
        ScriptedRunner::exit(
            127,
            "",
            "Error getting authority: Error initializing authority\n",
        ),
        Some(ScriptedRunner::ok("ii \t1:48.1-2+b1\n")),
    );
    let Ok(NativeOutcome::Failed { exit_code, message }) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(exit_code, Some(127));
    assert!(message.contains("Nothing was changed"));
    assert!(message.contains("Error getting authority"));
}

/// What the real pkexec printed with exit code 127 in the containers (polkit 124, 126 and 127):
/// each text gets its own sentence, and none of them is a cancel.
#[test]
fn what_pkexec_says_with_127_decides_the_sentence() {
    for (said, sentence) in [
        (
            "Error executing command as another user: Not authorized\n\nThis incident has been reported.\n",
            "the password was not accepted, or this account may not act as an administrator",
        ),
        (
            "Error creating textual authentication agent: Error opening current controlling terminal for the process (`/dev/tty'): No such device or address\n",
            "no polkit agent is running in this session",
        ),
        (
            "Error checking for authorization io.spidercleaner.desktop.run-dpkg: something else\n",
            "could not show its password prompt, or it refused the request",
        ),
    ] {
        let (world, outcome) = run_with(
            ScriptedRunner::exit(127, "", said),
            Some(ScriptedRunner::ok("ii \t1:48.1-2+b1\n")),
        );
        let Ok(NativeOutcome::Failed { exit_code, message }) = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(exit_code, Some(127));
        assert!(message.contains(sentence), "{message}");
        assert!(message.contains("Nothing was changed"), "{message}");
        // pkexec's own words follow ours.
        assert!(message.contains(said.lines().next().unwrap()), "{message}");
        assert_eq!(world.changing().len(), 1);
    }
}

// pkexec's own codes 126 and 127 say that dpkg was not started. Its word is not taken for it:
// dpkg is asked for the state of the package before anything is said about "no change".

const DISMISSED: &str = "Error executing command as another user: Request dismissed\n";
const NOT_AUTHORIZED: &str = "Error executing command as another user: Not authorized\n";

/// `paint` listed with the state `before`, the prompt ends with `code`, and dpkg then answers
/// `after` for the package.
fn pkexec_ends(
    before: &str,
    code: i32,
    after: CommandOutput,
) -> (World, Result<NativeOutcome, PlatformError>) {
    let world = one_package(before);
    let app = deb("paint");
    world.ready("paint", "remove", "1.0");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    let said = if code == 126 {
        DISMISSED
    } else {
        NOT_AUTHORIZED
    };
    world
        .script()
        .once(
            PKEXEC,
            &run_args("remove", "paint"),
            ScriptedRunner::exit(code, "", said),
        )
        .always(DPKG, &status_args("paint"), after);
    let outcome = world.uninstall(&app);
    (world, outcome)
}

/// The state was asked exactly once, after the one changing call, and through dpkg-query.
fn asked_the_state_after_the_prompt(world: &World) {
    let calls = world.calls();
    let asked: Vec<usize> = calls
        .iter()
        .enumerate()
        .filter(|(_, c)| c.program == Path::new(DPKG) && c.args == status_args("paint"))
        .map(|(at, _)| at)
        .collect();
    let ran = calls
        .iter()
        .position(|c| c.program == Path::new(PKEXEC))
        .expect("pkexec was started");
    assert_eq!(asked.len(), 1, "{calls:?}");
    assert!(asked[0] > ran, "{calls:?}");
    // The pkexec rule: one call, dpkg --remove of the one package, nothing else.
    let changing = world.changing();
    assert_eq!(changing.len(), 1);
    assert_eq!(changing[0].program, Path::new(PKEXEC));
    assert_eq!(changing[0].args, run_args("remove", "paint"));
}

fn failed(outcome: Result<NativeOutcome, PlatformError>) -> (Option<i32>, String) {
    let Ok(NativeOutcome::Failed { exit_code, message }) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(message.chars().count() <= 2000);
    (exit_code, message)
}

#[test]
fn a_dismissed_prompt_with_an_unchanged_package_is_a_cancel() {
    // Also a package that was `ri` before and is `ri` now has not changed.
    for state in ["ii ", "ri ", "pi "] {
        let (world, outcome) =
            pkexec_ends(state, 126, ScriptedRunner::ok(&format!("{state}\t1.0\n")));
        assert_eq!(outcome, Ok(NativeOutcome::Cancelled), "{state}");
        asked_the_state_after_the_prompt(&world);
    }
}

#[test]
fn a_dismissed_prompt_with_a_changed_package_is_not_a_cancel() {
    let gone = || {
        [
            ScriptedRunner::ok("rc \t1.0\n"),
            ScriptedRunner::ok("un \t\n"),
            ScriptedRunner::exit(1, "", "dpkg-query: no packages found matching paint\n"),
        ]
    };
    for after in gone() {
        let (world, outcome) = pkexec_ends("ii ", 126, after);
        let (exit_code, message) = failed(outcome);
        assert_eq!(exit_code, Some(126));
        assert!(message.contains("not installed any more"), "{message}");
        assert!(message.contains("Not verified"), "{message}");
        assert!(!message.contains("Nothing was changed"), "{message}");
        assert!(message.contains("Request dismissed"), "{message}");
        asked_the_state_after_the_prompt(&world);
    }
    // Still installed, but dpkg now keeps a note of a removal, or lost the one it had.
    for (before, after, note) in [
        ("ii ", "ri \t1.0\n", true),
        ("ii ", "pi \t1.0\n", true),
        ("ri ", "ii \t1.0\n", false),
    ] {
        let (world, outcome) = pkexec_ends(before, 126, ScriptedRunner::ok(after));
        let (exit_code, message) = failed(outcome);
        assert_eq!(exit_code, Some(126));
        assert!(
            message.contains("record of the package changed"),
            "{message}"
        );
        assert!(message.contains("still installed"), "{message}");
        assert_eq!(message.contains("keeps a note"), note, "{message}");
        assert!(message.contains("Not verified"), "{message}");
        assert!(!message.contains("Nothing was changed"), "{message}");
        asked_the_state_after_the_prompt(&world);
    }
}

#[test]
fn a_refused_prompt_with_an_unchanged_package_says_that_nothing_was_changed() {
    for state in ["ii ", "ri "] {
        let (world, outcome) =
            pkexec_ends(state, 127, ScriptedRunner::ok(&format!("{state}\t1.0\n")));
        let (exit_code, message) = failed(outcome);
        assert_eq!(exit_code, Some(127));
        assert!(message.contains("Nothing was changed"), "{message}");
        assert!(!message.contains("Not verified"), "{message}");
        assert!(message.contains("Not authorized"), "{message}");
        asked_the_state_after_the_prompt(&world);
    }
}

#[test]
fn a_refused_prompt_with_a_changed_package_does_not_say_that_nothing_was_changed() {
    for (after, words) in [
        (ScriptedRunner::ok("rc \t1.0\n"), "not installed any more"),
        (
            ScriptedRunner::exit(1, "", "dpkg-query: no packages found matching paint\n"),
            "not installed any more",
        ),
        (ScriptedRunner::ok("ri \t1.0\n"), "keeps a note"),
    ] {
        let (world, outcome) = pkexec_ends("ii ", 127, after);
        let (exit_code, message) = failed(outcome);
        assert_eq!(exit_code, Some(127));
        assert!(message.contains(words), "{message}");
        assert!(message.contains("Not verified"), "{message}");
        assert!(!message.contains("Nothing was changed"), "{message}");
        // pkexec's reason is still told, and its own words follow.
        assert!(
            message.contains("the password was not accepted"),
            "{message}"
        );
        assert!(message.contains("Not authorized"), "{message}");
        asked_the_state_after_the_prompt(&world);
    }
}

#[test]
fn a_state_that_cannot_be_read_after_the_prompt_is_unknown_and_never_unchanged() {
    let unreadable = || {
        [
            ScriptedRunner::exit(2, "", "dpkg-query: error: database is locked\n"),
            ScriptedRunner::ok(""),
            ScriptedRunner::ok("ii \t1.0\nii \t1.0\n"),
        ]
    };
    for code in [126, 127] {
        for after in unreadable() {
            let (world, outcome) = pkexec_ends("ii ", code, after);
            // Not a cancel and not "nothing was changed": it is not known.
            let (exit_code, message) = failed(outcome);
            assert_eq!(exit_code, Some(code));
            assert!(message.contains("could not be asked"), "{message}");
            assert!(message.contains("Not verified"), "{message}");
            assert!(!message.contains("Nothing was changed"), "{message}");
            assert!(!message.contains("not installed any more"), "{message}");
            asked_the_state_after_the_prompt(&world);
        }
    }
    // A cut-off answer and a question that was never answered are unknown too.
    let (world, outcome) = run_with(ScriptedRunner::exit(126, "", DISMISSED), None);
    let (_, message) = failed(outcome);
    assert!(message.contains("could not be asked"), "{message}");
    assert_eq!(world.changing().len(), 1);
}

// "As it was" means the three status letters and the version, letter for letter. The cases
// below are still installed and would have passed the older comparison (installed or not, and
// the removal note): each of them must now be told and never be "nothing was changed".

/// (the row before, dpkg's answer after, what the sentence must name)
const QUIET_CHANGES: [(&str, &str, &[&str]); 8] = [
    // Another version was installed meanwhile.
    ("ii ", "ii \t1.1\n", &["its version is 1.1 now and was 1.0"]),
    // A hold was set, or lifted. (A held package is never offered, so only "set" can be
    // reached through the uninstall; the other direction is the comparison's own test.)
    (
        "ii ",
        "hi \t1.0\n",
        &["its state is \"hi\" now and was \"ii\""],
    ),
    // The error mark (reinstall required) appeared.
    (
        "ii ",
        "iiR\t1.0\n",
        &["its state is \"iiR\" now and was \"ii\""],
    ),
    // Half done: unpacked, half configured, half installed.
    (
        "ii ",
        "iU \t1.0\n",
        &["its state is \"iU\" now and was \"ii\""],
    ),
    (
        "ii ",
        "iF \t1.0\n",
        &["its state is \"iF\" now and was \"ii\""],
    ),
    (
        "ii ",
        "iH \t1.0\n",
        &["its state is \"iH\" now and was \"ii\""],
    ),
    // A removal note that turned into a purge note: both are "noted", and still a change.
    (
        "ri ",
        "pi \t1.0\n",
        &["its state is \"pi\" now and was \"ri\""],
    ),
    // Both at once.
    (
        "ii ",
        "hi \t2.0~rc1\n",
        &[
            "its state is \"hi\" now and was \"ii\"",
            "its version is 2.0~rc1 now and was 1.0",
        ],
    ),
];

#[test]
fn a_dismissed_prompt_with_another_version_or_other_status_letters_is_not_a_cancel() {
    for (before, after, named) in QUIET_CHANGES {
        let (world, outcome) = pkexec_ends(before, 126, ScriptedRunner::ok(after));
        let (exit_code, message) = failed(outcome);
        assert_eq!(exit_code, Some(126), "{after:?}");
        assert!(
            message.contains("record of the package changed"),
            "{message}"
        );
        for words in named {
            assert!(message.contains(words), "{after:?}: {message}");
        }
        assert!(message.contains("Not verified"), "{message}");
        assert!(!message.contains("Nothing was changed"), "{message}");
        asked_the_state_after_the_prompt(&world);
    }
}

#[test]
fn a_refused_prompt_with_another_version_or_other_status_letters_does_not_say_nothing_was_changed()
{
    for (before, after, named) in QUIET_CHANGES {
        let (world, outcome) = pkexec_ends(before, 127, ScriptedRunner::ok(after));
        let (exit_code, message) = failed(outcome);
        assert_eq!(exit_code, Some(127), "{after:?}");
        for words in named {
            assert!(message.contains(words), "{after:?}: {message}");
        }
        assert!(message.contains("Not verified"), "{message}");
        assert!(!message.contains("Nothing was changed"), "{message}");
        assert!(message.contains("Not authorized"), "{message}");
        asked_the_state_after_the_prompt(&world);
    }
}

/// The same when pkexec could not be started at all.
#[test]
fn without_pkexec_another_version_or_other_status_letters_is_told() {
    for (before, after, named) in QUIET_CHANGES {
        let world = one_package(before);
        let app = deb("paint");
        world.ready("paint", "remove", "1.0");
        world
            .adapter
            .prepare_uninstall(&app, &UninstallOptions::default())
            .unwrap();
        world
            .script()
            .always(DPKG, &status_args("paint"), ScriptedRunner::ok(after));
        *world.runner.missing.lock().unwrap() = vec![PKEXEC.into()];
        let (exit_code, message) = failed(world.uninstall(&app));
        assert_eq!(exit_code, None);
        for words in named {
            assert!(message.contains(words), "{after:?}: {message}");
        }
        assert!(message.contains("Not verified"), "{message}");
        assert!(!message.contains("Nothing was changed"), "{message}");
        assert!(world.changing().is_empty());
    }
}

/// Every status that is the same letter for letter, with the same version, is "as it was":
/// also one with an error mark or a note that was there before.
#[test]
fn the_same_three_letters_and_the_same_version_are_as_it_was() {
    for state in ["ii ", "ri ", "pi ", "iiR", "iU "] {
        let same = format!("{state}\t1.0\n");
        let (_world, outcome) = pkexec_ends(state, 126, ScriptedRunner::ok(&same));
        assert_eq!(outcome, Ok(NativeOutcome::Cancelled), "{state}");
        let (_world, outcome) = pkexec_ends(state, 127, ScriptedRunner::ok(&same));
        let (_, message) = failed(outcome);
        assert!(
            message.contains("Nothing was changed"),
            "{state}: {message}"
        );
        assert!(!message.contains("Not verified"), "{state}: {message}");
    }
}

/// An answer without the version, in the older one-field form, or with an empty version for
/// an installed package cannot be compared: it is unknown, never unchanged.
#[test]
fn a_state_answer_without_a_version_is_unknown_and_never_unchanged() {
    for code in [126, 127] {
        for after in ["ii \n", "ii \t\n", "ii \t   \n", "i\t1.0\n", "\t1.0\n"] {
            let (world, outcome) = pkexec_ends("ii ", code, ScriptedRunner::ok(after));
            let (exit_code, message) = failed(outcome);
            assert_eq!(exit_code, Some(code), "{after:?}");
            assert!(
                message.contains("could not be asked"),
                "{after:?}: {message}"
            );
            assert!(message.contains("Not verified"), "{message}");
            assert!(!message.contains("Nothing was changed"), "{message}");
            asked_the_state_after_the_prompt(&world);
        }
    }
}

/// A version that only differs in a part a shortened text would hide is still a change, and
/// odd characters in what dpkg wrote do not reach the message.
#[test]
fn the_version_is_compared_as_written_and_shown_cleaned() {
    let long = format!("1.0{}", "9".repeat(400));
    let (_world, outcome) = pkexec_ends("ii ", 127, ScriptedRunner::ok(&format!("ii \t{long}\n")));
    let (_, message) = failed(outcome);
    assert!(message.contains("its version is 1.09999"), "{message}");
    assert!(!message.contains("Nothing was changed"), "{message}");

    let (_world, outcome) = pkexec_ends("ii ", 127, ScriptedRunner::ok("ii \t1.0\u{1b}[31m\n"));
    let (_, message) = failed(outcome);
    assert!(!message.contains('\u{1b}'), "{message:?}");
    assert!(!message.contains("Nothing was changed"), "{message}");
}

#[test]
fn a_run_without_an_exit_code_is_never_a_success() {
    for end in [CommandEnd::Signalled, CommandEnd::TimedOut] {
        let world = World::new().usual();
        world.ready("gnome-calculator", "remove", "1:48.1-2+b1");
        let app = deb("gnome-calculator");
        world
            .adapter
            .prepare_uninstall(&app, &UninstallOptions::default())
            .unwrap();
        world
            .script()
            .once(
                PKEXEC,
                &run_args("remove", "gnome-calculator"),
                ScriptedRunner::ok(""),
            )
            .always(
                DPKG,
                &status_args("gnome-calculator"),
                ScriptedRunner::ok("rc \t1:48.1-2+b1\n"),
            );
        *world.runner.act_end.lock().unwrap() = Some(end);
        let outcome = world.uninstall(&app);
        assert!(
            matches!(
                outcome,
                Ok(NativeOutcome::Failed {
                    exit_code: None,
                    ..
                })
            ),
            "{outcome:?}"
        );
    }
}

/// pkexec could not be started at all. SpiderCleaner changed nothing, and the sentence "Nothing
/// was changed" is still said only after dpkg confirmed that the package is as it was.
#[test]
fn without_pkexec_nothing_is_started_and_the_answer_says_so() {
    let start = |after: Option<CommandOutput>| {
        let world = one_package("ii ");
        let app = deb("paint");
        world.ready("paint", "remove", "1.0");
        world
            .adapter
            .prepare_uninstall(&app, &UninstallOptions::default())
            .unwrap();
        if let Some(after) = after {
            world.script().always(DPKG, &status_args("paint"), after);
        }
        *world.runner.missing.lock().unwrap() = vec![PKEXEC.into()];
        let outcome = world.uninstall(&app);
        let (exit_code, message) = failed(outcome);
        assert_eq!(exit_code, None);
        assert!(message.contains("pkexec"), "{message}");
        assert!(world.changing().is_empty());
        message
    };
    let message = start(Some(ScriptedRunner::ok("ii \t1.0\n")));
    assert!(message.contains("Nothing was changed"), "{message}");
    assert!(!message.contains("Not verified"), "{message}");
    // Another program removed the package meanwhile, or dpkg cannot be asked: not "nothing".
    for (after, words) in [
        (
            Some(ScriptedRunner::ok("rc \t1.0\n")),
            "not installed any more",
        ),
        (Some(ScriptedRunner::ok("ri \t1.0\n")), "keeps a note"),
        (
            Some(ScriptedRunner::exit(
                2,
                "",
                "dpkg-query: error: database is locked\n",
            )),
            "could not be asked",
        ),
        (None, "could not be asked"),
    ] {
        let message = start(after);
        assert!(message.contains(words), "{message}");
        assert!(message.contains("Not verified"), "{message}");
        assert!(!message.contains("Nothing was changed"), "{message}");
    }
}

#[test]
fn a_cancel_before_the_start_starts_nothing() {
    let world = World::new().usual();
    world.ready("gnome-calculator", "remove", "1:48.1-2+b1");
    let app = deb("gnome-calculator");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let before = world.calls().len();
    assert_eq!(
        world
            .adapter
            .native_uninstall(&world.permit, &record(&app), &cancel),
        Ok(NativeOutcome::Cancelled)
    );
    assert_eq!(world.calls().len(), before);
}

#[test]
fn every_blocked_application_is_refused_without_any_changing_call() {
    let world = World::new().usual();
    use BlockReason::*;
    for (key, reason) in [
        (deb("coretool"), SystemComponent),
        (deb("stdtool"), SystemComponent),
        (deb("guard"), SystemComponent),
        (deb("gufw"), SecurityProduct),
        (deb("spidercleaner"), SelfOrRuntime),
        (deb("libwebkit2gtk-4.1-0:amd64"), SelfOrRuntime),
        (flatpak_user("io.spidercleaner.desktop"), SelfOrRuntime),
        (flatpak_user("org.example.Twice"), UnsupportedSource),
        (
            key(InstallSource::Flatpak, Scope::Machine, "org.example.Draw"),
            UnsupportedSource,
        ),
        (
            key(InstallSource::Snap, Scope::Machine, "firefox"),
            UnsupportedSource,
        ),
    ] {
        assert_eq!(
            world.adapter.preflight(&key).unwrap().blockers,
            [reason],
            "{key:?}"
        );
        for options in [false, true] {
            assert_eq!(
                world.adapter.prepare_uninstall(
                    &key,
                    &UninstallOptions {
                        remove_system_settings: options
                    }
                ),
                Err(PlatformError::Blocked(reason)),
                "{key:?}"
            );
        }
        // The caller's record says "no blockers". The adapter looks for itself.
        assert_eq!(
            world.uninstall(&key),
            Err(PlatformError::Blocked(reason)),
            "{key:?}"
        );
    }
    // Not one simulation was made for any of them, and nothing was changed.
    assert!(
        !world
            .calls()
            .iter()
            .any(|c| c.program.as_path() == Path::new(APT))
    );
    assert!(world.changing().is_empty());
}

#[test]
fn an_application_that_is_not_installed_is_not_found() {
    let world = World::new().usual();
    for key in [
        deb("no-such-package"),
        deb("old-notes"),
        deb("helper-only"),
        deb("link-only"),
        deb("bash"),
        flatpak_user("org.example.Draw"),
        key(InstallSource::Deb, Scope::CurrentUser, "gnome-calculator"),
        key(
            InstallSource::AppBundle,
            Scope::CurrentUser,
            "com.example.notes",
        ),
    ] {
        assert_eq!(world.adapter.preflight(&key), Err(PlatformError::NotFound));
        assert_eq!(world.adapter.detail(&key), Err(PlatformError::NotFound));
        assert_eq!(
            world
                .adapter
                .prepare_uninstall(&key, &UninstallOptions::default()),
            Err(PlatformError::NotFound)
        );
        assert_eq!(world.uninstall(&key), Err(PlatformError::NotFound));
    }
    assert!(world.changing().is_empty());
}

#[test]
fn a_preflight_reads_the_list_again_and_counts_as_a_newer_reading() {
    let world = World::new().usual();
    let first = world.adapter.inventory().unwrap();
    let preflight = world.adapter.preflight(&deb("gnome-calculator")).unwrap();
    assert!(preflight.inventory_generation > first.generation);
    assert_eq!(preflight.app.name, "Calculator");
    assert!(preflight.blockers.is_empty());
    let after = world.adapter.inventory().unwrap();
    assert!(after.generation > preflight.inventory_generation);
}

// ---- flatpak ----

#[test]
fn a_flatpak_of_the_user_is_uninstalled_without_a_password_and_keeps_its_data() {
    let world = World::new().usual();
    let app = flatpak_user("org.example.Notes");
    // The option for system settings means nothing for Flatpak. The preview says so.
    let preview = world
        .adapter
        .prepare_uninstall(
            &app,
            &UninstallOptions {
                remove_system_settings: true,
            },
        )
        .unwrap();
    assert_eq!(preview.method, UninstallMethod::FlatpakUser);
    assert_eq!(preview.elevation, Elevation::None);
    assert_eq!(preview.removes, [NOTES_REF]);
    assert!(!preview.options.remove_system_settings);

    world
        .script()
        .once(
            FLATPAK,
            &flatpak_run_args(NOTES_REF),
            ScriptedRunner::ok(""),
        )
        // After the run the list no longer has it.
        .once(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(USUAL_FLATPAK))
        .once(
            FLATPAK,
            FLATPAK_LIST,
            ScriptedRunner::ok("org.example.Draw\tDraw\t\tstable\tx86_64\tsystem\t1.0\u{a0}kB\n"),
        );
    assert_eq!(world.uninstall(&app), Ok(NativeOutcome::Succeeded));
    let changing = world.changing();
    assert_eq!(changing.len(), 1);
    assert_eq!(changing[0].program, PathBuf::from(FLATPAK));
    assert_eq!(
        changing[0].args,
        [
            "uninstall",
            "--user",
            "--noninteractive",
            "-y",
            "org.example.Notes/x86_64/stable"
        ]
    );
    assert!(
        !world
            .calls()
            .iter()
            .any(|c| c.program.as_path() == Path::new(PKEXEC))
    );
}

#[test]
fn a_flatpak_that_is_still_listed_or_ended_with_an_error_is_a_failure() {
    let world = World::new().usual();
    let app = flatpak_user("org.example.Notes");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    world.script().once(
        FLATPAK,
        &flatpak_run_args(NOTES_REF),
        ScriptedRunner::ok(""),
    );
    let outcome = world.uninstall(&app);
    assert!(
        matches!(&outcome, Ok(NativeOutcome::Failed { exit_code: Some(0), message }) if message.contains("still installed")),
        "{outcome:?}"
    );

    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    world.script().once(
        FLATPAK,
        &flatpak_run_args(NOTES_REF),
        ScriptedRunner::exit(1, "", "error: org.example.Notes/x86_64/stable is in use\n"),
    );
    let outcome = world.uninstall(&app);
    assert!(
        matches!(&outcome, Ok(NativeOutcome::Failed { exit_code: Some(1), message }) if message.contains("is in use")),
        "{outcome:?}"
    );
}

#[test]
fn a_flatpak_whose_branch_changed_since_the_preview_is_not_uninstalled() {
    let world = World::new().usual();
    let app = flatpak_user("org.example.Notes");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    world.script().once(
        FLATPAK,
        FLATPAK_LIST,
        ScriptedRunner::ok(
            "org.example.Notes\tExample Notes\t2.1\tbeta\tx86_64\tuser\t1.0\u{a0}kB\n",
        ),
    );
    assert_eq!(world.uninstall(&app), Err(PlatformError::PreviewChanged));
    assert!(world.changing().is_empty());
}

// ---- how the adapter is made ----

#[test]
fn a_tool_must_be_named_by_an_absolute_path() {
    let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    let dir = tempfile::tempdir().unwrap();
    let home = Arc::new(FsRoot::create_sandbox(dir.path(), &permit).unwrap());
    let mut tools = ToolPaths::standard();
    tools.pkexec = PathBuf::from("pkexec");
    let ports = LinuxPorts {
        home,
        desktop_files: None,
        runner: Arc::new(ScriptedRunner::new()),
        tools,
        user_env: Vec::new(),
        icons: None,
    };
    let made = LinuxAdapter::new(ports, RelPath::root(), Arc::new(TestClock::at(0)));
    assert!(matches!(
        made,
        Err(PlatformError::Command(CommandError::NotAbsolute))
    ));
}

#[test]
fn the_adapter_can_be_shared_as_the_engine_needs_it() {
    let world = World::new().empty();
    fn shared<T: Send + Sync>(_: &T) {}
    shared(&world.adapter);
    let _: &dyn PlatformAdapter = &world.adapter;
}

/// A release build can hold a permit for the real system. It must not fit a sandbox, and the
/// scripted runner must not take it. (A debug build cannot make such a permit at all.)
#[cfg(not(debug_assertions))]
#[test]
fn a_real_roots_permit_does_not_fit_a_sandbox_adapter() {
    let world = World::new().usual();
    world.ready("gnome-calculator", "remove", "1:48.1-2+b1");
    let app = deb("gnome-calculator");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    let real = BuildSafety::current(spidercleaner_core::RELEASE_IDENTIFIER)
        .real_roots_permit()
        .unwrap();
    let before = world.calls().len();
    assert_eq!(
        world
            .adapter
            .native_uninstall(&real, &record(&app), &CancelToken::new()),
        Err(PlatformError::PermitMismatch)
    );
    assert_eq!(world.calls().len(), before);
}

/// The two roots of one adapter must be of the same kind.
#[cfg(not(debug_assertions))]
#[test]
fn a_real_root_and_a_sandbox_root_cannot_be_mixed() {
    let sandbox_permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
    let real_permit = BuildSafety::current(spidercleaner_core::RELEASE_IDENTIFIER)
        .real_roots_permit()
        .unwrap();
    let home_dir = tempfile::tempdir().unwrap();
    let desktop_dir = tempfile::tempdir().unwrap();
    // A temporary folder opened as a real root: nothing of the system is behind it.
    let home = Arc::new(
        FsRoot::open_real(&home_dir.path().canonicalize().unwrap(), &real_permit).unwrap(),
    );
    let desktop = Arc::new(FsRoot::create_sandbox(desktop_dir.path(), &sandbox_permit).unwrap());
    let ports = LinuxPorts {
        home,
        desktop_files: Some(desktop),
        runner: Arc::new(ScriptedRunner::new()),
        tools: ToolPaths::standard(),
        user_env: Vec::new(),
        icons: None,
    };
    let made = LinuxAdapter::new(ports, RelPath::root(), Arc::new(TestClock::at(0)));
    assert!(matches!(made, Err(PlatformError::PermitMismatch)));
}

// ---- what the reviewers found ----

/// A system with one application, `paint`, whose row of dpkg is `status`.
fn one_package(status: &str) -> World {
    let world = World::new();
    world
        .script()
        .always(
            DPKG,
            LIST,
            ScriptedRunner::ok(&format!(
                "paint\t1.0\t{status}\tno\tno\toptional\tSomeone <s@example.org>\t10\n\
                 bash\t5.2.37\tii \tyes\tno\trequired\tSomeone <s@example.org>\t10\n"
            )),
        )
        .always(
            DPKG,
            OWNERS,
            ScriptedRunner::ok("paint: /usr/share/applications/paint.desktop\n"),
        )
        .always(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(""))
        .always(SNAP, SNAP_LIST, ScriptedRunner::ok(""));
    world.desktop(
        "paint.desktop",
        "[Desktop Entry]\nType=Application\nName=Paint\n",
    );
    world
}

#[test]
fn a_package_on_hold_is_listed_and_never_offered() {
    let world = one_package("hi ");
    let app = deb("paint");
    let inventory = world.adapter.inventory().unwrap();
    assert!(inventory.complete);
    assert_eq!(
        inventory.find(&app).expect("listed").blockers,
        [BlockReason::UnsupportedSource]
    );
    let detail = world.adapter.detail(&app).unwrap();
    assert_eq!(detail.read_only, [ReadOnlyReason::HeldPackage]);
    assert_eq!(detail.method, None);
    assert_eq!(
        world
            .adapter
            .prepare_uninstall(&app, &UninstallOptions::default()),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    assert_eq!(
        world.uninstall(&app),
        Err(PlatformError::Blocked(BlockReason::UnsupportedSource))
    );
    // Not even apt was asked: the hold is in dpkg's own list.
    assert!(world.calls().iter().all(|c| c.program != Path::new(APT)));
    assert!(world.changing().is_empty());
}

#[test]
fn a_package_whose_removal_was_refused_before_is_still_installed() {
    // `ri`: removal wanted, still installed. That is what a refused `dpkg --remove` leaves.
    let world = one_package("ri ");
    let app = deb("paint");
    world.ready("paint", "remove", "1.0");
    assert!(world.adapter.inventory().unwrap().find(&app).is_some());
    assert!(world.adapter.detail(&app).unwrap().read_only.is_empty());
}

#[test]
fn the_warnings_of_apt_make_a_package_read_only() {
    let cases = [
        (
            "WARNING: The following essential packages will be removed.\n\
             This should NOT be done unless you know exactly what you are doing!\n  paint\n\
             Remv paint [1.0]\n",
            ReadOnlyReason::EssentialPackage,
            BlockReason::SystemComponent,
        ),
        (
            "The following held packages will be changed:\n  paint\nRemv paint [1.0]\n",
            ReadOnlyReason::HeldPackage,
            BlockReason::UnsupportedSource,
        ),
    ];
    for (simulation, reason, blocker) in cases {
        let world = one_package("ii ");
        let app = deb("paint");
        world.script().always(
            APT,
            &sim_args("remove", "paint"),
            ScriptedRunner::ok(simulation),
        );
        assert_eq!(world.adapter.detail(&app).unwrap().read_only, [reason]);
        assert_eq!(
            world
                .adapter
                .prepare_uninstall(&app, &UninstallOptions::default()),
            Err(PlatformError::Blocked(blocker))
        );
        // The list remembers it, and nothing is started.
        assert_eq!(
            world
                .adapter
                .inventory()
                .unwrap()
                .find(&app)
                .unwrap()
                .blockers,
            [blocker]
        );
        assert_eq!(world.uninstall(&app), Err(PlatformError::NotPrepared));
        assert!(world.changing().is_empty());
    }
}

#[test]
fn a_simulation_that_could_not_read_all_settings_is_no_answer() {
    let world = one_package("ii ");
    let app = deb("paint");
    world.script().always(
        APT,
        &sim_args("remove", "paint"),
        ScriptedRunner::exit(
            0,
            "Remv paint [1.0]\n",
            "W: Unable to read /etc/apt/apt.conf.d/99secret - open (13: Permission denied)\n",
        ),
    );
    for answer in [
        world.adapter.detail(&app).map(|_| ()),
        world
            .adapter
            .prepare_uninstall(&app, &UninstallOptions::default())
            .map(|_| ()),
    ] {
        let Err(PlatformError::Query(QueryError::Failed(why))) = answer else {
            panic!("{answer:?}");
        };
        assert!(why.contains("administrator rights"), "{why}");
        assert!(why.contains("99secret"), "{why}");
    }
    assert_eq!(world.uninstall(&app), Err(PlatformError::NotPrepared));
    assert!(world.changing().is_empty());

    // The warning appears only at the second question, right before the run: nothing starts.
    let world = one_package("ii ");
    world
        .script()
        .once(
            APT,
            &sim_args("remove", "paint"),
            ScriptedRunner::ok("Remv paint [1.0]\n"),
        )
        .always(
            APT,
            &sim_args("remove", "paint"),
            ScriptedRunner::exit(0, "Remv paint [1.0]\n", "E: something is wrong\n"),
        );
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    assert!(matches!(
        world.uninstall(&app),
        Err(PlatformError::Query(QueryError::Failed(_)))
    ));
    assert!(world.changing().is_empty());
}

#[test]
fn a_refusal_of_dpkg_changes_nothing_and_is_a_failure() {
    // Another package that needs this one was installed while the password prompt was open.
    let world = one_package("ii ");
    let app = deb("paint");
    world.ready("paint", "remove", "1.0");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    world
        .script()
        .once(
            PKEXEC,
            &run_args("remove", "paint"),
            ScriptedRunner::exit(
                1,
                "",
                "dpkg: dependency problems prevent removal of paint:\n late depends on paint.\n",
            ),
        )
        .always(
            DPKG,
            &status_args("paint"),
            ScriptedRunner::ok("ri \t1.0\n"),
        );
    let outcome = world.uninstall(&app);
    let Ok(NativeOutcome::Failed { exit_code, message }) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(exit_code, Some(1));
    assert!(message.contains("late depends on paint"), "{message}");
    // dpkg left the state `ri`: the result says that the package is still there and that the
    // note removes nothing. It comes right after our first sentence, before dpkg's own text.
    assert!(
        message.starts_with(
            "dpkg ended with an error. The package is still installed. dpkg keeps a note"
        ),
        "{message}"
    );
    assert!(message.contains("removes nothing by itself"), "{message}");
    assert_eq!(world.changing().len(), 1);
}

#[test]
fn a_failure_of_dpkg_without_a_note_of_removal_does_not_claim_one() {
    // `ii`: dpkg failed and did not even record the wish. And `pi` after a refused purge.
    for (state, noted) in [
        ("ii \t1.0\n", false),
        ("pi \t1.0\n", true),
        ("hi \t1.0\n", false),
    ] {
        let world = one_package("ii ");
        let app = deb("paint");
        world.ready("paint", "remove", "1.0");
        world
            .adapter
            .prepare_uninstall(&app, &UninstallOptions::default())
            .unwrap();
        world
            .script()
            .once(
                PKEXEC,
                &run_args("remove", "paint"),
                ScriptedRunner::exit(2, "", "dpkg: error: the status database is locked\n"),
            )
            .always(DPKG, &status_args("paint"), ScriptedRunner::ok(state));
        let Ok(NativeOutcome::Failed { exit_code, message }) = world.uninstall(&app) else {
            panic!("{state}");
        };
        assert_eq!(exit_code, Some(2));
        assert_eq!(
            message.contains("keeps a note"),
            noted,
            "{state}: {message}"
        );
        assert!(message.contains("status database is locked"), "{message}");
        assert!(message.chars().count() <= 2000);
    }
}

#[test]
fn a_long_error_of_dpkg_does_not_push_the_note_out() {
    let world = one_package("ii ");
    let app = deb("paint");
    world.ready("paint", "remove", "1.0");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    let long = "dpkg: a very long line about a problem\n".repeat(200);
    world
        .script()
        .once(
            PKEXEC,
            &run_args("remove", "paint"),
            ScriptedRunner::exit(1, "", &long),
        )
        .always(
            DPKG,
            &status_args("paint"),
            ScriptedRunner::ok("ri \t1.0\n"),
        );
    let Ok(NativeOutcome::Failed { message, .. }) = world.uninstall(&app) else {
        panic!();
    };
    assert!(message.contains("removes nothing by itself"), "{message}");
    assert!(message.chars().count() <= 2000);
}

#[test]
fn a_flatpak_name_with_letters_outside_ascii_is_kept_and_flatpak_runs_in_a_utf8_locale() {
    // What real flatpak 1.16 printed for a dummy with this name under LC_ALL=C.UTF-8. Under
    // LC_ALL=C the same row was "Sp?der D?mmy ??" and "1.0-?".
    let world = World::new();
    world
        .script()
        .always(DPKG, LIST, ScriptedRunner::ok(""))
        .always(
            DPKG,
            OWNERS,
            ScriptedRunner::exit(
                1,
                "",
                "dpkg-query: no path found matching pattern /usr/share/applications/*.desktop\n",
            ),
        )
        .always(SNAP, SNAP_LIST, ScriptedRunner::ok(""))
        .always(
            FLATPAK,
            FLATPAK_LIST,
            ScriptedRunner::ok(
                "org.example.SpiderUmlaut\tSp\u{ef}der D\u{fc}mmy \u{65e5}\u{672c}\t1.0-\u{e9}\tstable\tx86_64\tuser\t1.0\u{a0}kB\n",
            ),
        );
    let list = world.adapter.inventory().unwrap();
    assert!(list.complete);
    let app = list
        .find(&flatpak_user("org.example.SpiderUmlaut"))
        .expect("listed");
    assert_eq!(app.name, "Sp\u{ef}der D\u{fc}mmy \u{65e5}\u{672c}");
    assert_eq!(app.version.as_deref(), Some("1.0-\u{e9}"));
    let calls = world.calls();
    let flatpak: Vec<&Call> = calls
        .iter()
        .filter(|c| c.program == Path::new(FLATPAK))
        .collect();
    assert!(!flatpak.is_empty());
    assert!(
        flatpak[0]
            .env
            .contains(&("LC_ALL".to_owned(), "C.UTF-8".to_owned())),
        "{:?}",
        flatpak[0]
    );
    // The uninstall of a Flatpak runs in the same locale.
    world.script().once(
        FLATPAK,
        &flatpak_run_args("org.example.SpiderUmlaut/x86_64/stable"),
        ScriptedRunner::ok(""),
    );
    world
        .adapter
        .prepare_uninstall(
            &flatpak_user("org.example.SpiderUmlaut"),
            &UninstallOptions::default(),
        )
        .unwrap();
    let _ = world.uninstall(&flatpak_user("org.example.SpiderUmlaut"));
    let changing = world.changing();
    assert_eq!(changing.len(), 1);
    assert!(
        changing[0]
            .env
            .contains(&("LC_ALL".to_owned(), "C.UTF-8".to_owned())),
        "{:?}",
        changing[0]
    );
}

#[test]
fn another_package_that_went_away_during_the_run_is_named_and_nothing_is_called_verified() {
    let list = |rows: &[&str]| {
        let text: String = rows
            .iter()
            .map(|name| {
                format!("{name}\t1.0\tii \tno\tno\toptional\tSomeone <s@example.org>\t10\n")
            })
            .collect();
        ScriptedRunner::ok(&text)
    };
    let world = World::new();
    world
        .script()
        // The preview, then the reading at the start of the uninstall: three packages.
        .once(DPKG, LIST, list(&["paint", "late", "other"]))
        .once(DPKG, LIST, list(&["paint", "late", "other"]))
        // After the run: `late` is gone too, although nobody asked dpkg for it.
        .always(DPKG, LIST, list(&["other"]))
        .always(
            DPKG,
            OWNERS,
            ScriptedRunner::ok("paint: /usr/share/applications/paint.desktop\n"),
        )
        .always(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(""))
        .always(SNAP, SNAP_LIST, ScriptedRunner::ok(""));
    world.desktop(
        "paint.desktop",
        "[Desktop Entry]\nType=Application\nName=Paint\n",
    );
    let app = deb("paint");
    world.ready("paint", "remove", "1.0");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    world
        .script()
        .once(PKEXEC, &run_args("remove", "paint"), ScriptedRunner::ok(""))
        .always(DPKG, &status_args("paint"), ScriptedRunner::ok("un \t\n"));
    let outcome = world.uninstall(&app);
    let Ok(NativeOutcome::Failed { exit_code, message }) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(exit_code, Some(0));
    assert!(message.contains("late"), "{message}");
    assert!(!message.contains("other,"), "{message}");
    assert!(message.contains("Not verified"), "{message}");
}

#[test]
fn a_snap_tool_that_fails_keeps_a_removed_package_from_being_called_verified() {
    // snapd is stopped: `snap list` fails. dpkg removes the package and says so, but the list
    // as a whole is incomplete, and an incomplete list proves nothing: no leftovers follow.
    let row =
        |name: &str| format!("{name}\t1.0\tii \tno\tno\toptional\tSomeone <s@example.org>\t10\n");
    let world = World::new();
    world
        .script()
        .once(
            DPKG,
            LIST,
            ScriptedRunner::ok(&(row("paint") + &row("other"))),
        )
        .once(
            DPKG,
            LIST,
            ScriptedRunner::ok(&(row("paint") + &row("other"))),
        )
        .always(DPKG, LIST, ScriptedRunner::ok(&row("other")))
        .always(
            DPKG,
            OWNERS,
            ScriptedRunner::ok("paint: /usr/share/applications/paint.desktop\n"),
        )
        .always(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(""))
        .always(
            SNAP,
            SNAP_LIST,
            ScriptedRunner::exit(1, "", "error: cannot communicate with server\n"),
        );
    world.desktop(
        "paint.desktop",
        "[Desktop Entry]\nType=Application\nName=Paint\n",
    );
    let app = deb("paint");
    world.ready("paint", "remove", "1.0");
    world
        .adapter
        .prepare_uninstall(&app, &UninstallOptions::default())
        .unwrap();
    world
        .script()
        .once(PKEXEC, &run_args("remove", "paint"), ScriptedRunner::ok(""))
        .always(DPKG, &status_args("paint"), ScriptedRunner::ok("un \t\n"));
    // The adapter's own claim: dpkg ended well and no longer has the package.
    let outcome = world.uninstall(&app).unwrap();
    assert_eq!(outcome, NativeOutcome::Succeeded);
    let after = world.adapter.inventory().unwrap();
    assert!(after.find(&app).is_none());
    assert!(!after.complete);
    // What the engine makes of it.
    assert_eq!(
        spidercleaner_core::verify_removal(&app, &outcome, &after, 0),
        Err(spidercleaner_core::NotRemoved::InventoryIncomplete)
    );
}

// ---- the pictures of applications ----

/// Enough of a PNG for the check: its eight signature bytes, a header chunk of 16 x 16
/// pixels and something after them.
fn png(mark: &str) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(
        b"\x00\x00\x00\x0dIHDR\x00\x00\x00\x10\x00\x00\x00\x10\x08\x06\x00\x00\x00",
    );
    bytes.extend_from_slice(mark.as_bytes());
    bytes
}

const SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"/>";
const CALCULATOR_ICONS: &str = "/usr/share/icons/hicolor";

#[test]
fn the_icon_of_a_package_is_found_by_the_name_in_its_desktop_file() {
    let world = World::new().usual();
    world.desktop_with_icon("org.gnome.Calculator.desktop", "org.gnome.Calculator");
    let wanted = format!("{CALCULATOR_ICONS}/48x48/apps/org.gnome.Calculator.png");
    world.icon_file(&wanted, &png("48"));
    world.icon_file(
        "/usr/share/pixmaps/org.gnome.Calculator.png",
        &png("pixmap"),
    );
    world.adapter.inventory().unwrap();
    let commands = world.calls().len();

    let icon = world
        .adapter
        .icon(&deb("gnome-calculator"))
        .unwrap()
        .unwrap();
    assert_eq!(icon.format(), IconFormat::Png);
    assert_eq!(icon.bytes(), png("48"));
    // It asked for the candidates in their order and stopped at the first picture.
    let all = icons::candidates("org.gnome.Calculator", &world.home_text);
    assert_eq!(all.len(), 26);
    let stop = all.iter().position(|path| path == &wanted).unwrap();
    assert_eq!(world.asked_icons(), all[..=stop]);
    assert!(all[0].starts_with(&format!("{}/.local/share/icons/", world.home_text)));
    // No tool was started for it: the name came from the list.
    assert_eq!(world.calls().len(), commands);
}

#[test]
fn the_first_candidate_that_can_be_read_wins() {
    let world = World::new().usual();
    world.desktop_with_icon("viewer.desktop", "viewer");
    world.icon_file(
        &format!("{CALCULATOR_ICONS}/64x64/apps/viewer.png"),
        &png("64"),
    );
    world.icon_file(
        &format!("{CALCULATOR_ICONS}/256x256/apps/viewer.png"),
        &png("256"),
    );
    world.icon_file(&format!("{CALCULATOR_ICONS}/scalable/apps/viewer.svg"), SVG);
    // The user's own icon folder comes before the system's.
    let own = format!(
        "{}/.local/share/icons/hicolor/scalable/apps/viewer.svg",
        world.home_text
    );
    world.adapter.inventory().unwrap();
    let app = deb("viewer:amd64");
    assert_eq!(
        world.adapter.icon(&app).unwrap().unwrap().bytes(),
        png("256")
    );
    world.icon_file(&own, SVG);
    let icon = world.adapter.icon(&app).unwrap().unwrap();
    assert_eq!(icon.format(), IconFormat::Svg);
    assert_eq!(icon.bytes(), SVG);
}

#[test]
fn a_file_that_is_too_large_or_no_picture_is_passed_over() {
    let world = World::new().usual();
    world.desktop_with_icon("viewer.desktop", "viewer");
    let mut huge = png("huge");
    huge.resize(ICON_MAX_BYTES + 1, 0);
    world.icon_file(
        &format!("{CALCULATOR_ICONS}/128x128/apps/viewer.png"),
        &huge,
    );
    // Named .png, but an old X pixmap, a GIF, nothing, and bytes that are no text.
    world.icon_file(
        &format!("{CALCULATOR_ICONS}/256x256/apps/viewer.png"),
        b"/* XPM */\nstatic char *viewer[] = {};",
    );
    world.icon_file(
        &format!("{CALCULATOR_ICONS}/96x96/apps/viewer.png"),
        b"GIF89a",
    );
    world.icon_file(&format!("{CALCULATOR_ICONS}/64x64/apps/viewer.png"), b"");
    world.icon_file(
        &format!("{CALCULATOR_ICONS}/48x48/apps/viewer.png"),
        &[0xff, 0xfe, 0x00],
    );
    world.adapter.inventory().unwrap();
    let app = deb("viewer:amd64");
    // Nothing usable anywhere: no picture, and no error.
    assert_eq!(world.adapter.icon(&app), Ok(None));
    assert_eq!(world.asked_icons().len(), 26);

    world.icon_file("/usr/share/pixmaps/viewer.png", &png("pixmap"));
    assert_eq!(
        world.adapter.icon(&app).unwrap().unwrap().bytes(),
        png("pixmap")
    );
    // A picture of exactly the limit is taken.
    let mut largest = png("largest");
    largest.resize(ICON_MAX_BYTES, 0);
    world.icon_file(
        &format!("{CALCULATOR_ICONS}/128x128/apps/viewer.png"),
        &largest,
    );
    assert_eq!(
        world.adapter.icon(&app).unwrap().unwrap().bytes().len(),
        ICON_MAX_BYTES
    );
}

#[test]
fn a_package_without_an_icon_line_has_no_picture() {
    let world = World::new().usual();
    // A file with the name of the package is there, but the desktop file names no icon.
    world.icon_file("/usr/share/pixmaps/gnome-calculator.png", &png("x"));
    world.icon_file("/usr/share/pixmaps/org.gnome.Calculator.png", &png("x"));
    world.adapter.inventory().unwrap();
    assert_eq!(world.adapter.icon(&deb("gnome-calculator")), Ok(None));
    assert!(world.asked_icons().is_empty());
}

#[test]
fn an_icon_line_that_could_leave_the_icon_folders_reads_nothing() {
    for refused in [
        "../x",
        "a/b",
        "",
        "/opt/viewer/viewer.xpm",
        "..",
        "/opt/../etc/x.png",
    ] {
        let world = World::new().usual();
        world.desktop_with_icon("viewer.desktop", refused);
        world.adapter.inventory().unwrap();
        assert_eq!(
            world.adapter.icon(&deb("viewer:amd64")),
            Ok(None),
            "{refused:?}"
        );
        assert!(world.asked_icons().is_empty(), "{refused:?}");
    }
}

#[test]
fn an_icon_line_with_a_path_reads_that_one_file() {
    let world = World::new().usual();
    world.desktop_with_icon("viewer.desktop", "/opt/viewer/share/viewer.svg");
    world.icon_file("/opt/viewer/share/viewer.svg", SVG);
    world.icon_file("/usr/share/pixmaps/viewer.png", &png("pixmap"));
    world.adapter.inventory().unwrap();
    let app = deb("viewer:amd64");
    assert_eq!(world.adapter.icon(&app).unwrap().unwrap().bytes(), SVG);
    assert_eq!(world.asked_icons(), ["/opt/viewer/share/viewer.svg"]);

    // The file is gone: no picture, and nothing else is tried.
    world.icons.files.lock().unwrap().clear();
    world.icon_file("/usr/share/pixmaps/viewer.png", &png("pixmap"));
    assert_eq!(world.adapter.icon(&app), Ok(None));
    assert_eq!(world.asked_icons().len(), 2);
}

#[test]
fn a_flatpak_application_is_looked_up_by_its_id() {
    let world = World::new().usual();
    let shared = "/var/lib/flatpak/exports/share/icons/hicolor/128x128/apps/org.example.Draw.png";
    world.icon_file(shared, &png("draw"));
    world.icon_file(
        "/var/lib/flatpak/exports/share/icons/hicolor/128x128/apps/org.example.Notes.png",
        &png("notes for all"),
    );
    let own = format!(
        "{}/.local/share/flatpak/exports/share/icons/hicolor/128x128/apps/org.example.Notes.png",
        world.home_text
    );
    world.icon_file(&own, &png("notes of the user"));
    world.adapter.inventory().unwrap();
    let commands = world.calls().len();

    let draw = key(InstallSource::Flatpak, Scope::Machine, "org.example.Draw");
    assert_eq!(
        world.adapter.icon(&draw).unwrap().unwrap().bytes(),
        png("draw")
    );
    assert_eq!(world.asked_icons().last().map(String::as_str), Some(shared));
    // The user's own installation is asked before the one for all users.
    let notes = flatpak_user("org.example.Notes");
    assert_eq!(
        world.adapter.icon(&notes).unwrap().unwrap().bytes(),
        png("notes of the user")
    );
    assert_eq!(world.calls().len(), commands);
}

#[test]
fn a_snap_has_no_picture() {
    let world = World::new().usual();
    world.icon_file("/usr/share/pixmaps/firefox.png", &png("x"));
    world.icon_file(
        "/usr/share/icons/hicolor/128x128/apps/firefox.png",
        &png("x"),
    );
    let list = world.adapter.inventory().unwrap();
    let firefox = key(InstallSource::Snap, Scope::Machine, "firefox");
    assert!(list.find(&firefox).is_some());
    assert_eq!(world.adapter.icon(&firefox), Ok(None));
    assert!(world.asked_icons().is_empty());
}

#[test]
fn without_a_reader_of_icon_files_nothing_has_a_picture() {
    let world = World::build_with(true, false).usual();
    world.desktop_with_icon("viewer.desktop", "viewer");
    world.icon_file("/usr/share/pixmaps/viewer.png", &png("x"));
    world.adapter.inventory().unwrap();
    assert_eq!(world.adapter.icon(&deb("viewer:amd64")), Ok(None));
    assert_eq!(
        world.adapter.icon(&flatpak_user("org.example.Notes")),
        Ok(None)
    );
    assert!(world.asked_icons().is_empty());
}

#[test]
fn only_an_application_of_the_last_list_has_a_picture() {
    let world = World::new();
    world
        .script()
        .once(DPKG, LIST, ScriptedRunner::ok(USUAL_DPKG))
        .once(DPKG, OWNERS, ScriptedRunner::ok(USUAL_OWNERS))
        .once(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(USUAL_FLATPAK))
        .once(SNAP, SNAP_LIST, ScriptedRunner::ok(""));
    let world = world.empty();
    world.desktop_with_icon("viewer.desktop", "viewer");
    world.icon_file("/usr/share/pixmaps/viewer.png", &png("x"));
    world.icon_file("/usr/share/pixmaps/org.example.Notes.png", &png("x"));
    let viewer = deb("viewer:amd64");
    let notes = flatpak_user("org.example.Notes");

    // Before any list: nothing is known, and nothing is read or started.
    assert_eq!(world.adapter.icon(&viewer), Ok(None));
    assert!(world.asked_icons().is_empty());
    assert!(world.calls().is_empty());

    world.adapter.inventory().unwrap();
    assert!(world.adapter.icon(&viewer).unwrap().is_some());
    assert!(world.adapter.icon(&notes).unwrap().is_some());
    // An application nobody listed, and a key of another kind with a listed name.
    assert_eq!(world.adapter.icon(&deb("no-such-package")), Ok(None));
    assert_eq!(world.adapter.icon(&flatpak_user("viewer")), Ok(None));
    assert_eq!(
        world
            .adapter
            .icon(&key(InstallSource::Snap, Scope::Machine, "viewer:amd64")),
        Ok(None)
    );

    // The next list has neither: both were removed in between. Their files are still there.
    assert!(world.adapter.inventory().unwrap().apps.is_empty());
    let asked = world.asked_icons().len();
    assert_eq!(world.adapter.icon(&viewer), Ok(None));
    assert_eq!(world.adapter.icon(&notes), Ok(None));
    assert_eq!(world.asked_icons().len(), asked);
}

// ---- sizes ----

fn whole(bytes: u64) -> Result<Option<AppSize>, PlatformError> {
    Ok(Some(AppSize {
        bytes,
        complete: true,
    }))
}

/// A system with one package `paint`, whose row ends with `size`, and one Flatpak application
/// `org.example.Paint`, whose row ends with `flatpak_size`. Each list is answered once.
fn sized(size: &str, flatpak_size: &str) -> World {
    let world = World::new();
    world
        .script()
        .once(
            DPKG,
            LIST,
            ScriptedRunner::ok(&format!(
                "paint\t1.0\tii \tno\tno\toptional\tSomeone <s@example.org>\t{size}\n"
            )),
        )
        .once(
            DPKG,
            OWNERS,
            ScriptedRunner::ok("paint: /usr/share/applications/paint.desktop\n"),
        )
        .once(
            FLATPAK,
            FLATPAK_LIST,
            ScriptedRunner::ok(&format!(
                "org.example.Paint\tPaint\t1\tstable\tx86_64\tuser\t{flatpak_size}\n"
            )),
        )
        .once(SNAP, SNAP_LIST, ScriptedRunner::ok(""));
    world.desktop(
        "paint.desktop",
        "[Desktop Entry]\nType=Application\nName=Paint\n",
    );
    world
}

#[test]
fn the_size_of_a_package_is_its_installed_size_in_units_of_1024_bytes() {
    let world = World::new().usual();
    let list = world.adapter.inventory().unwrap();
    let commands = world.calls().len();
    assert_eq!(
        world.adapter.size(&deb("gnome-calculator")),
        whole(2534 * 1024)
    );
    assert_eq!(world.adapter.size(&deb("viewer:amd64")), whole(120 * 1024));
    // A read-only package has a size like any other.
    assert_eq!(world.adapter.size(&deb("coretool")), whole(88 * 1024));
    // A package that names no size, and one that says 0: listed, and the size is not known.
    for unknown in ["example-notes", "noname"] {
        assert!(list.find(&deb(unknown)).is_some(), "{unknown}");
        assert_eq!(world.adapter.size(&deb(unknown)), Ok(None), "{unknown}");
    }
    // Asking for a size starts no program and reads no file.
    assert_eq!(world.calls().len(), commands);
    assert!(world.asked_icons().is_empty());
    assert!(world.changing().is_empty());
}

#[test]
fn a_size_dpkg_did_not_write_as_a_plain_number_is_not_known() {
    for (field, expected) in [
        ("42", whole(42 * 1024)),
        ("1", whole(1024)),
        // The largest number of units that still is a number of bytes.
        ("18014398509481983", whole(u64::MAX - 1023)),
        ("", Ok(None)),
        (" ", Ok(None)),
        ("0", Ok(None)),
        ("-5", Ok(None)),
        ("4.5", Ok(None)),
        ("12 kB", Ok(None)),
        ("many", Ok(None)),
        ("0x20", Ok(None)),
        // One unit more would not fit, and neither does a number that is no u64 at all.
        ("18014398509481984", Ok(None)),
        ("18446744073709551615", Ok(None)),
        ("99999999999999999999999999", Ok(None)),
    ] {
        let world = sized(field, "1.0\u{a0}kB");
        let list = world.adapter.inventory().unwrap();
        assert!(list.complete, "{field:?}");
        // Whatever the size says, the package is listed and can be offered.
        let paint = list.find(&deb("paint")).unwrap();
        assert!(paint.blockers.is_empty(), "{field:?}");
        assert_eq!(world.adapter.size(&deb("paint")), expected, "{field:?}");
    }
}

#[test]
fn a_dpkg_list_with_seven_or_nine_fields_is_still_refused() {
    for row in [
        "paint\t1.0\tii \tno\tno\toptional\tSomeone <s@example.org>\n",
        "paint\t1.0\tii \tno\tno\toptional\tSomeone <s@example.org>\t10\t10\n",
    ] {
        let world = World::new();
        world
            .script()
            .always(DPKG, LIST, ScriptedRunner::ok(row))
            .always(
                DPKG,
                OWNERS,
                ScriptedRunner::ok("paint: /usr/share/applications/paint.desktop\n"),
            )
            .always(
                FLATPAK,
                FLATPAK_LIST,
                ScriptedRunner::ok(
                    "org.example.Paint\tPaint\t1\tstable\tx86_64\tuser\t1.0\u{a0}kB\n",
                ),
            )
            .always(SNAP, SNAP_LIST, ScriptedRunner::ok(""));
        world.desktop(
            "paint.desktop",
            "[Desktop Entry]\nType=Application\nName=Paint\n",
        );
        let list = world.adapter.inventory().unwrap();
        assert!(!list.complete, "{row:?}");
        assert!(list.find(&deb("paint")).is_none(), "{row:?}");
        assert_eq!(world.adapter.size(&deb("paint")), Ok(None), "{row:?}");
        assert_eq!(
            world.adapter.detail(&deb("paint")).unwrap_err(),
            PlatformError::Query(QueryError::BadAnswer(
                "a row of dpkg-query does not have eight fields".to_owned()
            )),
            "{row:?}"
        );
        // The other source is still read.
        assert_eq!(
            world.adapter.size(&flatpak_user("org.example.Paint")),
            whole(1_000)
        );
    }
}

#[test]
fn the_size_of_a_flatpak_application_is_what_flatpak_printed() {
    for (text, expected) in [
        // As flatpak 1.14.6 and 1.16.6 printed it in the three test systems.
        ("1.0\u{a0}kB", whole(1_000)),
        ("2.0\u{a0}kB", whole(2_000)),
        ("5.1\u{a0}kB", whole(5_100)),
        ("1.0\u{a0}MB", whole(1_000_000)),
        ("1.5\u{a0}MB", whole(1_500_000)),
        ("250.0\u{a0}MB", whole(250_000_000)),
        // The other forms of the same formatter.
        ("512 bytes", whole(512)),
        ("1 byte", whole(1)),
        ("3.2\u{a0}GB", whole(3_200_000_000)),
        ("1.2\u{a0}TB", whole(1_200_000_000_000)),
        ("1.5 MB", whole(1_500_000)),
        // Anything else is not known.
        ("", Ok(None)),
        ("0 bytes", Ok(None)),
        ("1.5?MB", Ok(None)),
        ("1,5\u{a0}MB", Ok(None)),
        ("1.5\u{a0}MiB", Ok(None)),
        ("1.50\u{a0}MB", Ok(None)),
        ("2\u{a0}MB", Ok(None)),
        ("1500000", Ok(None)),
        ("big", Ok(None)),
        ("99.9\u{a0}EB", Ok(None)),
    ] {
        let world = sized("10", text);
        let list = world.adapter.inventory().unwrap();
        assert!(list.complete, "{text:?}");
        // The application is listed and can be offered, whatever its size says.
        let paint = list.find(&flatpak_user("org.example.Paint")).unwrap();
        assert!(paint.blockers.is_empty(), "{text:?}");
        assert_eq!(
            world.adapter.size(&flatpak_user("org.example.Paint")),
            expected,
            "{text:?}"
        );
    }
}

#[test]
fn a_flatpak_list_with_six_or_eight_fields_is_still_refused() {
    for row in [
        "org.example.Paint\tPaint\t1\tstable\tx86_64\tuser\n",
        "org.example.Paint\tPaint\t1\tstable\tx86_64\tuser\t1.0\u{a0}kB\tmore\n",
    ] {
        let world = World::new();
        world
            .script()
            .always(DPKG, LIST, ScriptedRunner::ok(USUAL_DPKG))
            .always(DPKG, OWNERS, ScriptedRunner::ok(USUAL_OWNERS))
            .always(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(row))
            .always(SNAP, SNAP_LIST, ScriptedRunner::ok(""));
        world.desktop(
            "org.gnome.Calculator.desktop",
            "[Desktop Entry]\nType=Application\nName=Calculator\n",
        );
        let list = world.adapter.inventory().unwrap();
        assert!(!list.complete, "{row:?}");
        assert_eq!(
            world
                .adapter
                .detail(&flatpak_user("org.example.Paint"))
                .unwrap_err(),
            PlatformError::Query(QueryError::BadAnswer(
                "a row of flatpak list does not have seven fields".to_owned()
            )),
            "{row:?}"
        );
        assert!(
            list.apps
                .iter()
                .all(|a| a.key.source != InstallSource::Flatpak),
            "{row:?}"
        );
        assert_eq!(
            world.adapter.size(&flatpak_user("org.example.Paint")),
            Ok(None)
        );
        assert_eq!(
            world.adapter.size(&deb("gnome-calculator")),
            whole(2534 * 1024)
        );
    }
}

#[test]
fn the_sizes_of_the_usual_flatpak_applications() {
    let world = World::new().usual();
    world.adapter.inventory().unwrap();
    assert_eq!(
        world.adapter.size(&flatpak_user("org.example.Notes")),
        whole(1_500_000)
    );
    // For all users: read-only, with a size.
    assert_eq!(
        world.adapter.size(&key(
            InstallSource::Flatpak,
            Scope::Machine,
            "org.example.Draw"
        )),
        whole(250_000_000)
    );
    // Two branches of one ID are both installed: their sizes are added.
    assert_eq!(
        world.adapter.size(&flatpak_user("org.example.Twice")),
        whole(6_100)
    );
}

#[test]
fn two_branches_of_which_one_size_cannot_be_read_are_more_than_the_other() {
    let both = |first: &str, second: &str| {
        let world = World::new();
        world.script().once(
            FLATPAK,
            FLATPAK_LIST,
            ScriptedRunner::ok(&format!(
                "org.example.Twice\tTwice\t1\tstable\tx86_64\tuser\t{first}\n\
                     org.example.Twice\tTwice\t2\tbeta\tx86_64\tuser\t{second}\n"
            )),
        );
        let world = world.empty();
        let list = world.adapter.inventory().unwrap();
        assert!(list.find(&flatpak_user("org.example.Twice")).is_some());
        world.adapter.size(&flatpak_user("org.example.Twice"))
    };
    let more_than = |bytes| {
        Ok(Some(AppSize {
            bytes,
            complete: false,
        }))
    };
    assert_eq!(both("4.1\u{a0}kB", "2.0\u{a0}kB"), whole(6_100));
    assert_eq!(both("4.1\u{a0}kB", "?"), more_than(4_100));
    assert_eq!(both("", "2.0\u{a0}kB"), more_than(2_000));
    assert_eq!(both("", "big"), Ok(None));
    // A sum that is no number of bytes is not known.
    assert_eq!(both("18.4\u{a0}EB", "18.4\u{a0}EB"), Ok(None));
}

#[test]
fn a_snap_has_no_size() {
    let world = World::new().usual();
    let list = world.adapter.inventory().unwrap();
    let firefox = key(InstallSource::Snap, Scope::Machine, "firefox");
    assert!(list.find(&firefox).is_some());
    assert_eq!(world.adapter.size(&firefox), Ok(None));
}

#[test]
fn only_an_application_of_the_last_list_has_a_size() {
    let world = World::new();
    world
        .script()
        .once(DPKG, LIST, ScriptedRunner::ok(USUAL_DPKG))
        .once(DPKG, OWNERS, ScriptedRunner::ok(USUAL_OWNERS))
        .once(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(USUAL_FLATPAK))
        .once(SNAP, SNAP_LIST, ScriptedRunner::ok(""));
    let world = world.empty();
    world.desktop(
        "viewer.desktop",
        "[Desktop Entry]\nType=Application\nName=Viewer\n",
    );
    let viewer = deb("viewer:amd64");
    let notes = flatpak_user("org.example.Notes");

    // Before any list: nothing is known, and nothing is started.
    assert_eq!(world.adapter.size(&viewer), Ok(None));
    assert_eq!(world.adapter.size(&notes), Ok(None));
    assert!(world.calls().is_empty());

    world.adapter.inventory().unwrap();
    let commands = world.calls().len();
    assert_eq!(world.adapter.size(&viewer), whole(120 * 1024));
    assert_eq!(world.adapter.size(&notes), whole(1_500_000));
    // A package that is installed but is no application, one nobody listed, and a key of
    // another kind with a listed name.
    assert_eq!(world.adapter.size(&deb("libc6:amd64")), Ok(None));
    assert_eq!(world.adapter.size(&deb("no-such-package")), Ok(None));
    assert_eq!(world.adapter.size(&flatpak_user("viewer")), Ok(None));
    assert_eq!(
        world.adapter.size(&key(
            InstallSource::Flatpak,
            Scope::Machine,
            "org.example.Notes"
        )),
        Ok(None)
    );
    assert_eq!(
        world
            .adapter
            .size(&key(InstallSource::Snap, Scope::Machine, "viewer:amd64")),
        Ok(None)
    );
    assert_eq!(world.calls().len(), commands);

    // The next list has neither: both were removed in between.
    assert!(world.adapter.inventory().unwrap().apps.is_empty());
    let commands = world.calls().len();
    assert_eq!(world.adapter.size(&viewer), Ok(None));
    assert_eq!(world.adapter.size(&notes), Ok(None));
    assert_eq!(world.calls().len(), commands);
}

#[test]
fn a_look_at_one_application_does_not_change_the_remembered_sizes() {
    // `detail` and `preflight` read the lists again. What `size` answers stays that of the
    // last `inventory`, as it is for the pictures.
    let world = World::new();
    world
        .script()
        .once(DPKG, LIST, ScriptedRunner::ok(USUAL_DPKG))
        .once(DPKG, OWNERS, ScriptedRunner::ok(USUAL_OWNERS))
        .once(FLATPAK, FLATPAK_LIST, ScriptedRunner::ok(USUAL_FLATPAK))
        .once(SNAP, SNAP_LIST, ScriptedRunner::ok(""));
    let world = world.empty();
    world.desktop(
        "viewer.desktop",
        "[Desktop Entry]\nType=Application\nName=Viewer\n",
    );
    world.adapter.inventory().unwrap();
    assert!(world.adapter.preflight(&deb("viewer:amd64")).is_err());
    assert_eq!(world.adapter.size(&deb("viewer:amd64")), whole(120 * 1024));
}

/// dpkg is asked once more, for the day each package's files were last written. The answer is
/// for showing only.
#[test]
fn the_day_a_package_was_last_written_is_in_its_record() {
    let world = World::new().usual();
    world.script().always(
        DPKG,
        DATES,
        ScriptedRunner::ok(
            "example-notes\t1798100000\ngnome-calculator\t5\ncoretool\tsoon\nnot-listed\t1798100000\n",
        ),
    );
    let inventory = world.adapter.inventory().unwrap();
    assert!(inventory.complete);
    let installed = |id: &str| inventory.find(&deb(id)).unwrap().installed;
    assert_eq!(
        installed("example-notes"),
        InstalledWhen::at_ms(1_798_100_000_000)
    );
    assert!(installed("example-notes").is_some());
    // Before 1980, not a number, not named: not known.
    assert_eq!(installed("gnome-calculator"), None);
    assert_eq!(installed("coretool"), None);
    assert_eq!(installed("guard"), None);
    // Flatpaks and snaps have no date in this version.
    assert!(
        inventory
            .apps
            .iter()
            .filter(|app| app.key.source != InstallSource::Deb)
            .all(|app| app.installed.is_none())
    );
}

/// A dpkg that does not answer the question about the dates changes nothing else: the same
/// list, complete, without dates.
#[test]
fn a_dpkg_that_gives_no_dates_leaves_the_list_as_it_is() {
    let plain = World::new().usual();
    let expected = plain.adapter.inventory().unwrap();
    assert!(expected.complete);
    assert!(expected.apps.iter().all(|app| app.installed.is_none()));

    for answer in [
        ScriptedRunner::exit(2, "", "dpkg-query: error: unknown field\n"),
        ScriptedRunner::ok(""),
        ScriptedRunner::ok("this is not a table\n"),
    ] {
        let world = World::new().usual();
        world.script().always(DPKG, DATES, answer);
        let inventory = world.adapter.inventory().unwrap();
        assert!(inventory.complete);
        assert_eq!(inventory.apps, expected.apps);
    }
}
