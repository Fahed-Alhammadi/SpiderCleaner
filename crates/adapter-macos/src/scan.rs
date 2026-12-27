//! One reading of the application folders: which bundles are there, and for each one every
//! reason why it is not offered. Reading only. Nothing here changes anything.

use crate::deny::MACOS_RULES;
use crate::info::{BundleInfo, MAX_INFO_PLIST_BYTES, MAX_NAME_CHARS, clean, parse_info_plist};
use crate::ports::{AppFolder, BundlePlace, MacRoots, MacSystem};
use crate::queries::is_bundle_name;
use spidercleaner_core::{
    AppKey, AppRecord, BlockReason, FileIdentity, InstallSource, InstalledWhen, ObjectKind,
    RelPath, Scope,
};
use spidercleaner_fsops::{FsError, FsRoot};
use spidercleaner_platform::deny::{SELF_RULES, denied};
use spidercleaner_platform::{QueryError, ReadOnlyReason};
use std::collections::HashMap;

/// One application bundle as it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub key: AppKey,
    pub name: String,
    pub version: Option<String>,
    pub place: BundlePlace,
    /// The identity of the bundle folder when it was read.
    pub identity: FileIdentity,
    /// Why it is not offered. Empty: it is offered.
    pub reasons: Vec<ReadOnlyReason>,
    /// Further bundles with exactly the same key. They are shown as one application, which is
    /// then never offered (`Duplicate`).
    pub copies: Vec<BundlePlace>,
    /// When the system says the bundle was put into its folder. For showing only.
    pub installed: Option<InstalledWhen>,
}

impl Found {
    pub fn blockers(&self) -> Vec<BlockReason> {
        let mut out = Vec::new();
        for reason in &self.reasons {
            let blocker = reason.block_reason();
            if !out.contains(&blocker) {
                out.push(blocker);
            }
        }
        out
    }

    pub fn record(&self) -> AppRecord {
        AppRecord {
            key: self.key.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            publisher: None,
            blockers: self.blockers(),
            installed_for: None,
            installed: self.installed,
        }
    }

    /// The name of the bundle folder: `Name.app`.
    pub fn file_name(&self) -> &str {
        self.place.path.file_name().unwrap_or_default()
    }
}

/// Everything one reading found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reading {
    /// False when anything could not be read. Such a list proves nothing about what is not in
    /// it.
    pub complete: bool,
    /// Sorted by key. Every key once.
    pub apps: Vec<Found>,
}

impl Reading {
    pub fn find(&self, key: &AppKey) -> Option<&Found> {
        self.apps.iter().find(|found| &found.key == key)
    }
}

pub(crate) fn scope_of(folder: AppFolder) -> Scope {
    match folder {
        AppFolder::System => Scope::Machine,
        AppFolder::User => Scope::CurrentUser,
    }
}

/// What the receipts of installer packages said about the bundles of earlier readings.
///
/// One question is one start of `pkgutil`, which looks through every receipt. The answer for a
/// bundle is kept under its place and its identity, so a later reading asks only for a bundle
/// that is new, that was replaced, or that the caller names. Only a clear answer is kept: an
/// error is asked again at the next reading. The answers live as long as the adapter does and
/// are never written anywhere.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PackageAnswers {
    known: HashMap<(BundlePlace, FileIdentity), bool>,
}

/// Reads the application folders once.
///
/// `packages` holds the answers of earlier readings and is brought up to date: what this
/// reading did not see is dropped. `ask_again` names the one application a caller is about to
/// act on or show alone. For it the receipts are asked anew, whatever was kept, so an answer
/// that went out of date is corrected before anything is decided from it. Only scope and
/// identifier are compared: the source of the key is what the answer decides.
pub(crate) fn read(
    roots: &MacRoots,
    system: &dyn MacSystem,
    packages: &mut PackageAnswers,
    ask_again: Option<&AppKey>,
) -> Reading {
    let mut complete = !roots.user_applications_unreadable;
    let mut candidates = Vec::new();

    for folder in [AppFolder::System, AppFolder::User] {
        let Some(root) = roots.folder(folder) else {
            // `/Applications` always exists. A missing `~/Applications` is usual.
            complete &= folder == AppFolder::User;
            continue;
        };
        complete &= bundles_in(root, folder, &mut candidates);
    }

    // Homebrew's casks, by file name. "No Homebrew" is an answer. Anything else is not.
    let casks: Vec<String> = match system.cask_app_names() {
        Ok(names) => names.iter().map(|name| name.to_lowercase()).collect(),
        Err(QueryError::NotPresent) => Vec::new(),
        Err(_) => {
            complete = false;
            Vec::new()
        }
    };

    let uid = system.current_uid();
    let mut found = Vec::new();
    for (place, identity) in candidates {
        let Some(root) = roots.folder(place.folder) else {
            continue;
        };
        match inspect(root, &place, identity, uid, &casks) {
            Inspected::App(app) => found.push(*app),
            Inspected::NotAnApplication => {}
            Inspected::Unreadable => complete = false,
        }
    }

    // The same identifier twice for the same scope: which copy is meant cannot be told. The
    // system compares identifiers without letter case, so this does too.
    let mut seen: HashMap<(Scope, String), usize> = HashMap::new();
    for app in &found {
        *seen
            .entry((app.key.scope, app.key.id.as_str().to_lowercase()))
            .or_default() += 1;
    }
    for app in &mut found {
        if seen[&(app.key.scope, app.key.id.as_str().to_lowercase())] > 1 {
            app.reasons.push(ReadOnlyReason::Duplicate);
        }
    }

    // The receipts of installer packages are asked last, and only for a bundle that would
    // otherwise be offered. "Cannot say" counts as yes for the reason, and only for the reason:
    // the key changes only on a clear yes. A passing error must not give the application
    // another key than the one the window holds.
    let mut still_known = HashMap::new();
    for app in &mut found {
        if !app.reasons.is_empty() {
            continue;
        }
        let slot = (app.place.clone(), app.identity);
        let anew = ask_again.is_some_and(|key| key.scope == app.key.scope && key.id == app.key.id);
        let answer = match packages.known.get(&slot) {
            Some(kept) if !anew => Ok(*kept),
            _ => system.installed_by_package(&app.place),
        };
        match answer {
            Ok(false) => {
                still_known.insert(slot, false);
            }
            Ok(true) => {
                still_known.insert(slot, true);
                app.reasons.push(ReadOnlyReason::InstalledByPackage);
                app.key.source = InstallSource::PkgReceipt;
            }
            Err(_) => app.reasons.push(ReadOnlyReason::InstalledByPackage),
        }
    }
    packages.known = still_known;

    // One row per key. Copies with exactly the same key are folded into the first one.
    found.sort_by(|a, b| (&a.key, &a.place).cmp(&(&b.key, &b.place)));
    let mut apps: Vec<Found> = Vec::new();
    for app in found {
        match apps.last_mut() {
            Some(last) if last.key == app.key => last.copies.push(app.place),
            _ => apps.push(app),
        }
    }
    // When each one was put there, for showing. Asked for the row that is shown, after the
    // copies were folded. No answer is "not known" and decides nothing.
    for app in &mut apps {
        app.installed = system.added_ms(&app.place).and_then(InstalledWhen::at_ms);
    }
    Reading { complete, apps }
}

/// The bundles of one application folder: directly in it, and one level down in every other
/// folder. A link is never a bundle and never a folder. Returns false when a folder could not
/// be read.
fn bundles_in(
    root: &FsRoot,
    folder: AppFolder,
    out: &mut Vec<(BundlePlace, FileIdentity)>,
) -> bool {
    let top = match root.list_dir(&RelPath::root()) {
        Ok(entries) => entries,
        Err(_) => return false,
    };
    let mut complete = true;
    for (name, stat) in top {
        if stat.kind != ObjectKind::Directory {
            continue;
        }
        // A name that cannot be written as a path cannot be acted on. It is left out.
        let Ok(path) = RelPath::new([name.as_str()]) else {
            continue;
        };
        if is_bundle_name(&name) {
            out.push((BundlePlace { folder, path }, stat.identity));
            continue;
        }
        match root.list_dir(&path) {
            Ok(entries) => {
                for (inner, stat) in entries {
                    if stat.kind == ObjectKind::Directory
                        && is_bundle_name(&inner)
                        && let Ok(path) = path.join(&inner)
                    {
                        out.push((BundlePlace { folder, path }, stat.identity));
                    }
                }
            }
            // Gone since the listing above.
            Err(FsError::NotFound) => {}
            Err(_) => complete = false,
        }
    }
    complete
}

enum Inspected {
    App(Box<Found>),
    /// A folder named `.app` without an `Info.plist` that names an application.
    NotAnApplication,
    /// Something of it could not be read. The list is incomplete.
    Unreadable,
}

fn inspect(
    root: &FsRoot,
    place: &BundlePlace,
    identity: FileIdentity,
    uid: u32,
    casks: &[String],
) -> Inspected {
    let Ok(contents) = place.path.join("Contents") else {
        return Inspected::NotAnApplication;
    };
    let Ok(info_path) = contents.join("Info.plist") else {
        return Inspected::NotAnApplication;
    };
    let bytes = match root.read_file(&info_path, MAX_INFO_PLIST_BYTES) {
        Ok(bytes) => bytes,
        Err(FsError::NotFound | FsError::NotADirectory) => return Inspected::NotAnApplication,
        Err(_) => return Inspected::Unreadable,
    };
    let Some(BundleInfo { id, name, version }) = parse_info_plist(&bytes) else {
        return Inspected::NotAnApplication;
    };
    let file_name = place.path.file_name().unwrap_or_default();
    let name = name
        .or_else(|| {
            clean(
                &file_name[..file_name.len().saturating_sub(4)],
                MAX_NAME_CHARS,
            )
        })
        .unwrap_or_else(|| id.as_str().to_owned());

    let mut reasons = Vec::new();
    let mut source = InstallSource::AppBundle;

    for reason in denied(&[SELF_RULES, MACOS_RULES], id.as_str(), &name, None) {
        reasons.push(ReadOnlyReason::Denied(reason));
    }
    // An App Store receipt. Anything at that place that is not plainly "nothing" counts.
    let receipt = contents
        .join("_MASReceipt")
        .and_then(|folder| folder.join("receipt"));
    let from_store = match receipt {
        Ok(receipt) => !matches!(
            root.stat(&receipt),
            Err(FsError::NotFound | FsError::NotADirectory)
        ),
        Err(_) => true,
    };
    if from_store {
        reasons.push(ReadOnlyReason::AppStore);
    }
    // A system extension inside the bundle (a network filter, a driver, an endpoint agent).
    // macOS takes it out only when the application is removed in Finder or by its own
    // uninstaller: a plain move would leave it active, or the system would refuse the move.
    // This holds for every vendor, so it is a rule of form and not a list. Anything at that
    // place that is not plainly "nothing" counts.
    let extensions = contents
        .join("Library")
        .and_then(|library| library.join("SystemExtensions"));
    let holds_extension = match extensions {
        Ok(extensions) => !matches!(
            root.stat(&extensions),
            Err(FsError::NotFound | FsError::NotADirectory)
        ),
        Err(_) => true,
    };
    if holds_extension {
        reasons.push(ReadOnlyReason::SystemExtension);
    }
    // The owner. An owner that cannot be read is not the user.
    if root.owner_uid(&place.path) != Ok(uid) {
        reasons.push(ReadOnlyReason::NotOwnedByUser);
    }
    if casks.contains(&file_name.to_lowercase()) {
        reasons.push(ReadOnlyReason::Homebrew);
        source = InstallSource::Homebrew;
    }

    Inspected::App(Box::new(Found {
        key: AppKey {
            source,
            scope: scope_of(place.folder),
            id,
        },
        name,
        version,
        place: place.clone(),
        identity,
        reasons,
        copies: Vec::new(),
        installed: None,
    }))
}
