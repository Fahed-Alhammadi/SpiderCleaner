//! Builds a fixture: a sandbox folder with made-up applications and what they left behind.

use super::{
    APPS, AppFile, Behaviour, DATA_DIR, FIXTURE_DIR, FIXTURE_MARKER, FIXTURE_MARKER_LINE, FORMAT,
    FixtureAdapter, FixtureApp, HOME_DIR, INCOMPLETE, PENDING, REMOVED, SYSTEM_FILE, SystemFile,
    bad, fixture_path, rel,
};
use crate::PlatformError;
use spidercleaner_core::exact_id::{self, ExactIdPlace, NameForm};
use spidercleaner_core::{
    AppId, AppKey, AppRecord, BlockReason, Category, InstallSource, InstalledWhen, MutationPermit,
    ObjectKind, PlaceId, Platform, RelPath, Scope,
};
use spidercleaner_fsops::{FsError, FsRoot};
use std::path::Path;
use std::sync::Arc;

/// No single made-up file is larger than this.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// One made-up application to put into a fixture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSpec {
    source: InstallSource,
    scope: Scope,
    id: String,
    name: String,
    version: Option<String>,
    publisher: Option<String>,
    blockers: Vec<BlockReason>,
    behaviour: Behaviour,
    delay_ms: u64,
    cancellable: bool,
    install_files: bool,
    standard_leftovers: bool,
    leftovers: Vec<(PlaceId, Option<String>)>,
    installed: Option<InstalledWhen>,
}

impl AppSpec {
    /// An application for the signed-in user whose uninstaller succeeds at once. It has install
    /// files and no leftovers. The identifier and the name are checked when the fixture is
    /// built.
    pub fn new(source: InstallSource, id: &str, name: &str) -> Self {
        Self {
            source,
            scope: Scope::CurrentUser,
            id: id.to_owned(),
            name: name.to_owned(),
            version: None,
            publisher: None,
            blockers: Vec::new(),
            behaviour: Behaviour::Succeeds,
            delay_ms: 0,
            cancellable: true,
            install_files: true,
            standard_leftovers: false,
            leftovers: Vec::new(),
            installed: None,
        }
    }

    pub fn scope(mut self, scope: Scope) -> Self {
        self.scope = scope;
        self
    }

    pub fn version(mut self, version: &str) -> Self {
        self.version = Some(version.to_owned());
        self
    }

    pub fn publisher(mut self, publisher: &str) -> Self {
        self.publisher = Some(publisher.to_owned());
        self
    }

    /// The day the made-up system says the application was installed. A day that does not
    /// exist leaves it "not known".
    pub fn installed_on(mut self, year: u16, month: u8, day: u8) -> Self {
        self.installed = InstalledWhen::day(year, month, day);
        self
    }

    /// Adds a reason why the application is not offered for uninstalling.
    pub fn blocked(mut self, reason: BlockReason) -> Self {
        if !self.blockers.contains(&reason) {
            self.blockers.push(reason);
        }
        self
    }

    pub fn behaviour(mut self, behaviour: Behaviour) -> Self {
        self.behaviour = behaviour;
        self
    }

    /// The uninstaller runs this long before it does what its behaviour says.
    pub fn slow(mut self, delay_ms: u64) -> Self {
        self.delay_ms = delay_ms;
        self
    }

    /// Once started, the uninstaller does not stop when asked.
    pub fn not_cancellable(mut self) -> Self {
        self.cancellable = false;
        self
    }

    /// The application has no files of its own in the sandbox, only its record.
    pub fn without_install_files(mut self) -> Self {
        self.install_files = false;
        self
    }

    /// Puts a leftover under the exact name into every place of the exact-identifier table
    /// that is made for this application's system and install source.
    pub fn standard_leftovers(mut self) -> Self {
        self.standard_leftovers = true;
        self
    }

    /// Puts a leftover under the exact name into one place of the table, whether the place is
    /// made for this application or not.
    pub fn leftover(mut self, place: PlaceId) -> Self {
        self.leftovers.push((place, None));
        self
    }

    /// Puts an entry with any name into one place of the table: a name that differs only in
    /// letter case, the identifier with something added, or something else.
    pub fn leftover_named(mut self, place: PlaceId, name: &str) -> Self {
        self.leftovers.push((place, Some(name.to_owned())));
        self
    }
}

/// Something in the made-up home folder that belongs to no single application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeEntry {
    /// A folder. The path is below the home folder, names separated by `/`.
    Dir(String),
    /// A file of `size` bytes.
    File { path: String, size: u64 },
}

/// Builds a sandbox with a made-up system in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureBuilder {
    platform: Platform,
    apps: Vec<AppSpec>,
    home: Vec<HomeEntry>,
    incomplete: bool,
}

impl FixtureBuilder {
    /// An empty system: no application, an empty home folder.
    pub fn new(platform: Platform) -> Self {
        Self {
            platform,
            apps: Vec::new(),
            home: Vec::new(),
            incomplete: false,
        }
    }

    /// About a dozen believable applications for the interface and for screenshots. Every
    /// name, publisher and identifier is invented. See `sample.rs` for the list.
    pub fn sample(platform: Platform) -> Self {
        super::sample::sample(platform)
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    pub fn app(mut self, app: AppSpec) -> Self {
        self.apps.push(app);
        self
    }

    pub fn home_entry(mut self, entry: HomeEntry) -> Self {
        self.home.push(entry);
        self
    }

    /// A folder in the home folder that more than one application uses, with files of the
    /// given sizes. Paths are separated by `/`.
    pub fn shared_folder(mut self, path: &str, files: &[(&str, u64)]) -> Self {
        self.home.push(HomeEntry::Dir(path.to_owned()));
        for (name, size) in files {
            self.home.push(HomeEntry::File {
                path: format!("{path}/{name}"),
                size: *size,
            });
        }
        self
    }

    /// The list of applications cannot be read completely, from the start.
    pub fn inventory_incomplete(mut self) -> Self {
        self.incomplete = true;
        self
    }

    /// Makes `empty_dir` a sandbox and writes the system into it. The folder must exist and be
    /// empty. Everything is written through the sandbox root with `permit`.
    pub fn build(
        self,
        empty_dir: &Path,
        permit: &MutationPermit,
    ) -> Result<Fixture, PlatformError> {
        let root = FsRoot::create_sandbox(empty_dir, permit)?;
        let w = Writer {
            root: &root,
            permit,
        };
        let home = rel(&[HOME_DIR])?;

        w.dir(&rel(&[FIXTURE_DIR])?)?;
        w.file(
            &fixture_path(&[FIXTURE_MARKER])?,
            format!("{FIXTURE_MARKER_LINE}\n").as_bytes(),
        )?;
        let system = SystemFile {
            v: FORMAT,
            platform: self.platform,
        };
        w.file(&fixture_path(&[SYSTEM_FILE])?, &json(&system)?)?;
        for name in [APPS, PENDING, REMOVED] {
            w.dir(&fixture_path(&[name])?)?;
        }
        if self.incomplete {
            w.file(&fixture_path(&[INCOMPLETE])?, b"")?;
        }
        w.dir(&home)?;
        w.dir(&rel(&[DATA_DIR])?)?;
        // The folders of the table exist on a real system whether an application used them or
        // not.
        for place in exact_id::places(self.platform) {
            w.dirs(&join_all(&home, place.base.iter().copied())?)?;
        }

        for (index, spec) in self.apps.iter().enumerate() {
            let same = |other: &AppSpec| {
                (other.source, other.scope, &other.id) == (spec.source, spec.scope, &spec.id)
            };
            if self.apps[..index].iter().any(same) {
                return Err(bad(format!("{} is in the fixture twice", spec.id)));
            }
            let app = self.write_app(&w, &home, spec)?;
            let file = format!("{:04}.json", index + 1);
            w.file(
                &fixture_path(&[APPS, &file])?,
                &json(&AppFile { v: FORMAT, app })?,
            )?;
        }

        for entry in &self.home {
            match entry {
                HomeEntry::Dir(path) => w.dirs(&join_slashed(&home, path)?)?,
                HomeEntry::File { path, size } => {
                    let path = join_slashed(&home, path)?;
                    w.file_in_dirs(&path, &filler(*size, "shared")?)?;
                }
            }
        }

        Ok(Fixture {
            root: Arc::new(root),
            platform: self.platform,
            home,
            data_dir: rel(&[DATA_DIR])?,
        })
    }

    /// Writes one application's install files and leftovers and returns its record.
    fn write_app(
        &self,
        w: &Writer<'_>,
        home: &RelPath,
        spec: &AppSpec,
    ) -> Result<FixtureApp, PlatformError> {
        let id = AppId::new(spec.id.clone()).map_err(|e| bad(format!("{}: {e}", spec.id)))?;
        if spec.source.platform() != self.platform {
            return Err(bad(format!(
                "{}: {:?} is not an install source of {:?}",
                spec.id, spec.source, self.platform
            )));
        }
        if spec.name.trim().is_empty() {
            return Err(bad(format!("{} has no name", spec.id)));
        }
        let seed = seed_of(&spec.id);

        // A program of Windows that leaves something in its install folder: its made-up
        // uninstaller takes its own files away and leaves the folder, as many real ones do.
        let keeps_folder = registry_entry(spec.source)
            && (spec.standard_leftovers
                || spec
                    .leftovers
                    .iter()
                    .any(|(place, _)| exact_id::place(*place).name == NameForm::Recorded));
        let mut install = Vec::new();
        if spec.install_files {
            for object in install_layout(home, spec)? {
                match &object.files {
                    None => w.file_in_dirs(&object.top, &filler(512, &spec.id)?)?,
                    Some(files) => w.tree(&object.top, files)?,
                }
                match (&object.files, keeps_folder) {
                    (Some(files), true) => {
                        for (path, _) in files {
                            install.push(join_slashed(&object.top, path)?);
                        }
                    }
                    _ => install.push(object.top),
                }
            }
        }

        // The name of a leftover in a row: made from the identifier, or the application's
        // name where the row is not named after the identifier (Windows).
        let name_in = |place: &ExactIdPlace| match place.name {
            NameForm::Id | NameForm::IdWithSuffix(_) => place.expected_name(&id),
            NameForm::Recorded | NameForm::AppOrPublisher => spec.name.clone(),
        };
        let mut entries: Vec<(&'static ExactIdPlace, String)> = Vec::new();
        if spec.standard_leftovers {
            for place in exact_id::places(self.platform) {
                if place.sources.contains(&spec.source) {
                    entries.push((place, name_in(place)));
                }
            }
        }
        for (place_id, name) in &spec.leftovers {
            let place = exact_id::place(*place_id);
            let name = name.clone().unwrap_or_else(|| name_in(place));
            entries.push((place, name));
        }
        for (place, name) in entries {
            if place.name == NameForm::Recorded {
                // What stays in the install folder, wherever that is for this application:
                // below the user's profile, or in the folder for all users.
                let dir = windows_install_dir(home, spec.scope, &name)?;
                for (path, bytes) in leftover_files(place.category, seed, &spec.id)? {
                    w.file_in_dirs(&join_slashed(&dir, &path)?, &bytes)?;
                }
                continue;
            }
            let base = join_all(home, place.base.iter().copied())?;
            let path = base.join(&name).map_err(bad)?;
            match place.kind {
                ObjectKind::File => {
                    w.file_in_dirs(&path, &filler(1024 + seed % 3072, &spec.id)?)?;
                }
                _ => w.tree(&path, &leftover_files(place.category, seed, &spec.id)?)?,
            }
        }

        Ok(FixtureApp {
            record: AppRecord {
                key: AppKey {
                    source: spec.source,
                    scope: spec.scope,
                    id,
                },
                name: spec.name.clone(),
                version: spec.version.clone(),
                publisher: spec.publisher.clone(),
                blockers: spec.blockers.clone(),
                installed_for: None,
                installed: spec.installed,
            },
            behaviour: spec.behaviour,
            delay_ms: spec.delay_ms,
            cancellable: spec.cancellable,
            install,
            restart_pending: false,
        })
    }
}

/// A built fixture: the opened sandbox and where things are in it.
#[derive(Debug, Clone)]
pub struct Fixture {
    root: Arc<FsRoot>,
    platform: Platform,
    home: RelPath,
    data_dir: RelPath,
}

impl Fixture {
    pub fn root(&self) -> &Arc<FsRoot> {
        &self.root
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// The made-up user's home folder, below the root.
    pub fn home(&self) -> &RelPath {
        &self.home
    }

    /// The empty folder for the engine's own data, below the root.
    pub fn data_dir(&self) -> &RelPath {
        &self.data_dir
    }

    /// A new adapter on this fixture. Its inventory generations start again at 1.
    pub fn adapter(&self) -> Result<FixtureAdapter, PlatformError> {
        FixtureAdapter::open(Arc::clone(&self.root), self.platform)
    }

    /// Where the exact-name leftover of `id` lies in `place`, below the root. Only for a row
    /// that is named after the identifier: the rows of Windows are not.
    pub fn leftover_path(&self, place: PlaceId, id: &AppId) -> Result<RelPath, PlatformError> {
        let place = exact_id::place(place);
        join_all(&self.home, place.base.iter().copied())?
            .join(&place.expected_name(id))
            .map_err(bad)
    }
}

/// Writes below the sandbox root, one name at a time.
struct Writer<'a> {
    root: &'a FsRoot,
    permit: &'a MutationPermit,
}

impl Writer<'_> {
    /// One new folder. Its parent must exist.
    fn dir(&self, path: &RelPath) -> Result<(), PlatformError> {
        match self.root.create_private_dir(self.permit, path) {
            Ok(_) => Ok(()),
            Err(FsError::AlreadyExists) => Err(bad(format!("{path} is made twice"))),
            Err(e) => Err(e.into()),
        }
    }

    /// A folder and every folder above it that is missing.
    fn dirs(&self, path: &RelPath) -> Result<(), PlatformError> {
        let mut current = RelPath::root();
        for name in path.components() {
            current = current.join(name).map_err(bad)?;
            match self.root.stat(&current) {
                Ok(stat) if stat.kind == ObjectKind::Directory => {}
                Ok(_) => return Err(bad(format!("{current} is not a folder"))),
                Err(FsError::NotFound) => {
                    self.root.create_private_dir(self.permit, &current)?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    /// One new file. Its folder must exist.
    fn file(&self, path: &RelPath, bytes: &[u8]) -> Result<(), PlatformError> {
        match self.root.write_new_file(self.permit, path, bytes) {
            Ok(()) => Ok(()),
            Err(FsError::AlreadyExists) => Err(bad(format!("{path} is made twice"))),
            Err(e) => Err(e.into()),
        }
    }

    fn file_in_dirs(&self, path: &RelPath, bytes: &[u8]) -> Result<(), PlatformError> {
        if let Some(parent) = path.parent() {
            self.dirs(&parent)?;
        }
        self.file(path, bytes)
    }

    /// A new folder `top` with files in it. Fails when `top` is there already: two
    /// applications never get the same folder by accident.
    fn tree(&self, top: &RelPath, files: &[(String, Vec<u8>)]) -> Result<(), PlatformError> {
        if let Some(parent) = top.parent() {
            self.dirs(&parent)?;
        }
        self.dir(top)?;
        for (path, bytes) in files {
            self.file_in_dirs(&join_slashed(top, path)?, bytes)?;
        }
        Ok(())
    }
}

fn json<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, PlatformError> {
    serde_json::to_vec_pretty(value).map_err(bad)
}

fn join_all<'a>(
    base: &RelPath,
    names: impl IntoIterator<Item = &'a str>,
) -> Result<RelPath, PlatformError> {
    let mut path = base.clone();
    for name in names {
        path = path.join(name).map_err(|e| bad(format!("{name:?}: {e}")))?;
    }
    Ok(path)
}

fn join_slashed(base: &RelPath, slashed: &str) -> Result<RelPath, PlatformError> {
    join_all(base, slashed.split('/'))
}

/// A small number that differs between applications, so their files are not all the same size.
fn seed_of(id: &str) -> u64 {
    id.bytes().fold(7u64, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(u64::from(b)) % 1_000_003
    })
}

/// `size` bytes of readable text.
fn filler(size: u64, tag: &str) -> Result<Vec<u8>, PlatformError> {
    if size > MAX_FILE_BYTES {
        return Err(bad(format!("a file of {size} bytes is too large")));
    }
    let line = format!("{tag} sample data, made up for tests\n");
    Ok(line.bytes().cycle().take(size as usize).collect())
}

/// What a leftover folder of one category holds.
fn leftover_files(
    category: Category,
    seed: u64,
    tag: &str,
) -> Result<Vec<(String, Vec<u8>)>, PlatformError> {
    let kb = 1024;
    let vary = (seed % 9) * kb;
    let list: &[(&str, u64)] = match category {
        Category::Cache => &[("Cache.db", 48 * kb), ("fsCachedData/0A1B2C3D", 24 * kb)],
        Category::Logs => &[("app.log", 28 * kb)],
        Category::Settings => &[("windows.plist", 6 * kb)],
        Category::Data => &[("settings.json", kb), ("Storage/store.db", 40 * kb)],
    };
    list.iter()
        .map(|(name, size)| Ok(((*name).to_owned(), filler(size + vary, tag)?)))
        .collect()
}

/// One thing the made-up uninstaller removes.
/// Whether an application of this kind has an entry in the made-up registry of Windows.
pub(super) fn registry_entry(source: InstallSource) -> bool {
    matches!(source, InstallSource::Msi | InstallSource::UninstallEntry)
}

/// Where a made-up program of Windows is installed, below the sandbox root: in the user's
/// `AppData\Local\Programs`, or in `Program Files` for all users.
pub(super) fn windows_install_dir(
    home: &RelPath,
    scope: Scope,
    name: &str,
) -> Result<RelPath, PlatformError> {
    match scope {
        Scope::CurrentUser => join_all(home, ["AppData", "Local", "Programs", name]),
        Scope::Machine => join_all(&RelPath::root(), ["Program Files", name]),
    }
}

struct InstallObject {
    /// Below the sandbox root.
    top: RelPath,
    /// `None` for a single file, else the files of a folder.
    files: Option<Vec<(String, Vec<u8>)>>,
}

fn folder(top: RelPath, tag: &str, files: &[(&str, u64)]) -> Result<InstallObject, PlatformError> {
    let files = files
        .iter()
        .map(|(name, size)| Ok(((*name).to_owned(), filler(*size, tag)?)))
        .collect::<Result<Vec<_>, PlatformError>>()?;
    Ok(InstallObject {
        top,
        files: Some(files),
    })
}

fn single(top: RelPath) -> InstallObject {
    InstallObject { top, files: None }
}

/// Where an application of this source and scope keeps its own files. The layout follows the
/// real systems closely enough to look right. Nothing depends on the details.
fn install_layout(home: &RelPath, spec: &AppSpec) -> Result<Vec<InstallObject>, PlatformError> {
    let root = RelPath::root();
    let user = spec.scope == Scope::CurrentUser;
    let (id, name) = (spec.id.as_str(), spec.name.as_str());
    let bundle = format!("{name}.app");
    let exe = format!("{name}.exe");
    let binary = format!("Contents/MacOS/{name}");
    let bundle_files: &[(&str, u64)] = &[("Contents/Info.plist", 1024), (&binary, 96 * 1024)];
    let mac_apps = if user {
        join_all(home, ["Applications"])?
    } else {
        join_all(&root, ["Applications"])?
    };
    Ok(match spec.source {
        InstallSource::AppBundle => {
            vec![folder(join_all(&mac_apps, [&*bundle])?, id, bundle_files)?]
        }
        InstallSource::PkgReceipt => {
            let receipts = if user {
                join_all(home, ["Library", "Receipts"])?
            } else {
                join_all(&root, ["var", "db", "receipts"])?
            };
            vec![
                folder(join_all(&mac_apps, [&*bundle])?, id, bundle_files)?,
                single(join_all(&receipts, [&*format!("{id}.plist")])?),
            ]
        }
        InstallSource::Homebrew => vec![
            folder(
                join_all(&root, ["opt", "homebrew", "Caskroom", id])?,
                id,
                &[(".metadata/INSTALL_RECEIPT.json", 2048)],
            )?,
            folder(join_all(&mac_apps, [&*bundle])?, id, bundle_files)?,
        ],
        InstallSource::Deb => vec![
            folder(
                join_all(&root, ["opt", id])?,
                id,
                &[
                    (&*format!("bin/{id}"), 96 * 1024),
                    ("resources/app.dat", 48 * 1024),
                ],
            )?,
            single(join_all(
                &root,
                ["usr", "share", "applications", &*format!("{id}.desktop")],
            )?),
            single(join_all(
                &root,
                ["var", "lib", "dpkg", "info", &*format!("{id}.list")],
            )?),
        ],
        InstallSource::Flatpak => {
            let base = if user {
                join_all(home, [".local", "share", "flatpak", "app"])?
            } else {
                join_all(&root, ["var", "lib", "flatpak", "app"])?
            };
            vec![folder(
                join_all(&base, [id])?,
                id,
                &[
                    ("current/active/metadata", 512),
                    (&*format!("current/active/files/bin/{id}"), 96 * 1024),
                ],
            )?]
        }
        InstallSource::Snap => vec![folder(
            join_all(&root, ["snap", id])?,
            id,
            &[
                ("current/meta/snap.yaml", 512),
                ("current/bin/app", 96 * 1024),
            ],
        )?],
        InstallSource::Msi | InstallSource::UninstallEntry => {
            vec![folder(
                windows_install_dir(home, spec.scope, name)?,
                id,
                &[(&*exe, 96 * 1024), ("unins000.exe", 24 * 1024)],
            )?]
        }
        InstallSource::Msix => vec![folder(
            join_all(&root, ["Program Files", "WindowsApps", id])?,
            id,
            &[("AppxManifest.xml", 2048), (&*exe, 96 * 1024)],
        )?],
    })
}
