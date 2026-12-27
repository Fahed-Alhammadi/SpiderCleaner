//! The binding to real macOS. **Compiled only into a release build for macOS.**
//!
//! It opens `/Applications` and `~/Applications` with `FsRoot::open_real` and implements
//! [`MacSystem`] over the system's own interfaces: the list of running applications
//! (`NSWorkspace`), the receipts of installer packages (`pkgutil`), Homebrew's folder of casks,
//! the icon of a bundle (`NSWorkspace`) and the move to the Trash (`NSFileManager`). No decision
//! is made here: every rule is in `adapter`, and every part that is plain code is in `queries`
//! and `icon`, where it is tested.
//!
//! **This file has run on a hosted test Mac (first on 2026-12-25) and, inside the released
//! app, on one Mac in daily use** (the author's test by hand of version 0.1.0:
//! `docs/architecture.md`, 13.25). Its tests are `tests/real_macos.rs`. They
//! exist only in a release test build, work only on dummy applications they make themselves,
//! and run on GitHub-hosted macOS runners. They never run on a developer's Mac.
//!
//! Known limits of the binding:
//!
//! - `NSWorkspace` renews its list of running applications when the main run loop runs. The app
//!   has one. A program without one (a test) sees the list as it was at its first question.
//! - `NSWorkspace` lists the applications of the user's own login session that registered
//!   with the system. A bundle that runs in another user's session, and a background program
//!   that launchd started from inside a bundle, are not in the list.
//! - `bundles_with_identifier` asks Launch Services, which knows a bundle once Finder, the
//!   Dock, Spotlight or `open` has seen it. A copy that was only ever started as a plain
//!   program from a terminal is not known to it.
//!   Its question has no error of its own: an empty list can also mean that the register did
//!   not answer. So Finder is asked for in the same call, and a register that does not name
//!   Finder counts as "cannot say" (`queries::register_answer`). That a register which cannot
//!   be asked really answers with an empty list is an assumption. It was not seen in a run.
//! - The system's move takes a path. See [`MacSystem::trash_bundle`] and the known gap in
//!   `docs/architecture.md` 13.5.

use crate::adapter::MacAdapter;
use crate::ports::{AppFolder, BundlePlace, MacRoots, MacSystem, RunningApp, TrashError};
use crate::{icon, queries};
use objc2::AnyThread as _;
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::{NSImage, NSTIFFCompression, NSWorkspace};
use objc2_foundation::{NSArray, NSDate, NSFileManager, NSString, NSURL};
use spidercleaner_core::{Clock, FileIdentity, MutationPermit, ObjectKind, PermitScope, RelPath};
use spidercleaner_fsops::{FsError, FsRoot, RootMode};
use spidercleaner_platform::system::RealCommandRunner;
use spidercleaner_platform::{PlatformAdapter, PlatformError, QueryError};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

/// The folder of applications for all users.
pub const APPLICATIONS: &str = "/Applications";

/// Opens the adapter for this Mac. `home` is the user's home folder, opened as a real root.
/// `PermitMismatch` unless the permit is a `RealRoots` permit and `home` is a real root.
///
/// Opening reads nothing but the folders themselves. A folder that cannot be opened is not an
/// error here: the inventory then says that it is incomplete.
pub fn open(
    home: Arc<FsRoot>,
    permit: &MutationPermit,
    clock: Arc<dyn Clock>,
) -> Result<Arc<dyn PlatformAdapter>, PlatformError> {
    if permit.scope() != PermitScope::RealRoots || home.mode() != RootMode::Real {
        return Err(PlatformError::PermitMismatch);
    }
    let applications = FsRoot::open_real(Path::new(APPLICATIONS), permit)
        .ok()
        .map(Arc::new);
    let user_folder = home.display_path(&RelPath::root()).join("Applications");
    let (user_applications, user_applications_unreadable) =
        match FsRoot::open_real(&user_folder, permit) {
            Ok(root) => (Some(Arc::new(root)), false),
            Err(FsError::NotFound) => (None, false),
            Err(_) => (None, true),
        };
    let mut caskroom = Caskroom::None;
    for folder in queries::CASKROOMS {
        match FsRoot::open_real(Path::new(folder), permit) {
            Ok(root) => {
                caskroom = Caskroom::Opened(root);
                break;
            }
            Err(FsError::NotFound) => {}
            Err(_) => caskroom = Caskroom::Unreadable,
        }
    }
    let system = RealMacSystem {
        runner: RealCommandRunner::new(permit)?,
        applications: applications.clone(),
        user_applications: user_applications.clone(),
        caskroom,
        one_icon_at_a_time: Mutex::new(()),
    };
    let roots = MacRoots {
        home,
        applications,
        user_applications,
        user_applications_unreadable,
    };
    let adapter = MacAdapter::new(roots, RelPath::root(), Arc::new(system), clock)?;
    Ok(Arc::new(adapter))
}

/// So many sizes of one icon are drawn at most, when the ones before gave no picture.
const ICON_TRIES: usize = 3;

enum Caskroom {
    /// No Homebrew on this Mac.
    None,
    Opened(FsRoot),
    /// A Caskroom is there and could not be opened.
    Unreadable,
}

struct RealMacSystem {
    runner: RealCommandRunner,
    applications: Option<Arc<FsRoot>>,
    user_applications: Option<Arc<FsRoot>>,
    caskroom: Caskroom,
    /// Held while AppKit is asked for an icon, so that one icon is read at a time.
    ///
    /// Why: the window asks for several icons at once, each on its own thread. The system
    /// hands out picture representations that it shares between the icons of many
    /// applications, and those are not known to be safe on several threads. The lock is for
    /// the AppKit calls of [`MacSystem::icon_rgba`] only. Nothing else of the adapter runs
    /// while it is held, and no other lock is taken inside it.
    one_icon_at_a_time: Mutex<()>,
}

impl RealMacSystem {
    fn one_icon_at_a_time(&self) -> MutexGuard<'_, ()> {
        // The lock guards no data, so a thread that panicked while holding it broke nothing.
        self.one_icon_at_a_time
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn folder(&self, folder: AppFolder) -> Option<&Arc<FsRoot>> {
        match folder {
            AppFolder::System => self.applications.as_ref(),
            AppFolder::User => self.user_applications.as_ref(),
        }
    }
}

/// The text of the system's key for "the day this was put into its folder".
const ADDED_TO_DIRECTORY_DATE_KEY: &str = "NSURLAddedToDirectoryDateKey";

impl MacSystem for RealMacSystem {
    fn current_uid(&self) -> u32 {
        rustix::process::getuid().as_raw()
    }

    fn running_apps(&self) -> Result<Vec<RunningApp>, QueryError> {
        Ok(autoreleasepool(|_| {
            NSWorkspace::sharedWorkspace()
                .runningApplications()
                .to_vec()
                .into_iter()
                .map(|app| RunningApp {
                    bundle_id: app.bundleIdentifier().map(|id| id.to_string()),
                    bundle_path: app
                        .bundleURL()
                        .and_then(|url| url.path())
                        .map(|path| path.to_string()),
                })
                .collect()
        }))
    }

    fn bundles_with_identifier(&self, bundle_id: &str) -> Result<Vec<String>, QueryError> {
        autoreleasepool(|_| {
            let workspace = NSWorkspace::sharedWorkspace();
            let registered = |id: &str| -> Vec<String> {
                workspace
                    .URLsForApplicationsWithBundleIdentifier(&NSString::from_str(id))
                    .to_vec()
                    .into_iter()
                    .filter_map(|url| url.path())
                    .map(|path| path.to_string())
                    .collect()
            };
            let named = registered(bundle_id);
            // The control question comes second: when it is answered, the register could be
            // asked at the time of the first question or after it. Its list is taken as the
            // system gives it.
            let control = registered(queries::CONTROL_IDENTIFIER);
            let named = queries::register_answer(&control, named)?;
            // The register can still name a bundle that was deleted. Only "not there" is left
            // out: a path that cannot be looked at counts as there.
            Ok(named
                .into_iter()
                .filter(|path| {
                    !matches!(
                        std::fs::symlink_metadata(path),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound
                    )
                })
                .collect())
        })
    }

    fn added_ms(&self, place: &BundlePlace) -> Option<u64> {
        let root = self.folder(place.folder)?;
        if !queries::is_bundle_place(&place.path) {
            return None;
        }
        let path = root.display_path(&place.path);
        let path = path.to_str()?;
        autoreleasepool(|_| {
            let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path), true);
            // The key by its text, which is the name of the system's constant
            // `NSURLAddedToDirectoryDateKey`: reading the constant itself is not a safe call.
            let key = NSString::from_str(ADDED_TO_DIRECTORY_DATE_KEY);
            let values = url
                .resourceValuesForKeys_error(&NSArray::from_slice(&[&*key]))
                .ok()?;
            let value = values.objectForKey(&key)?;
            let seconds = value.downcast_ref::<NSDate>()?.timeIntervalSince1970();
            queries::whole_ms(seconds)
        })
    }

    fn icon_rgba(&self, place: &BundlePlace, pixels: u32) -> Option<(u32, u32, Vec<u8>)> {
        let root = self.folder(place.folder)?;
        if !queries::is_bundle_place(&place.path) {
            return None;
        }
        // Only for a folder that is there now. For a path with nothing at it the system would
        // answer with its picture for an unknown file.
        match root.stat(&place.path) {
            Ok(stat) if stat.kind == ObjectKind::Directory => {}
            _ => return None,
        }
        let path = root.display_path(&place.path);
        let path = path.to_str()?;
        // The system reads the icon the bundle names, or takes its general one. It runs nothing
        // from the bundle and writes nothing.
        autoreleasepool(|_| {
            // The lock is taken for each group of AppKit calls and let go before the bytes
            // are decoded, which is plain code and may run on several threads.
            let (sizes, pixel_sizes) = {
                let _one = self.one_icon_at_a_time();
                let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
                // The icon has many sizes, up to 2048 pixels. Only one is drawn: a picture
                // that holds that size alone is written as a TIFF, not compressed, so that
                // plain code can read it. The system's own picture is not changed by this.
                let sizes = image.representations().to_vec();
                let pixel_sizes: Vec<(u32, u32)> = sizes
                    .iter()
                    .map(|size| {
                        let side = |pixels: isize| u32::try_from(pixels).unwrap_or(0);
                        (side(size.pixelsWide()), side(size.pixelsHigh()))
                    })
                    .collect();
                (sizes, pixel_sizes)
            };
            icon::order(&pixel_sizes, pixels)
                .into_iter()
                .take(ICON_TRIES)
                .find_map(|index| {
                    let size = sizes.get(index)?;
                    let tiff: Vec<u8> = {
                        let _one = self.one_icon_at_a_time();
                        let one = NSImage::initWithSize(NSImage::alloc(), size.size());
                        one.addRepresentation(size);
                        let data = one.TIFFRepresentationUsingCompression_factor(
                            NSTIFFCompression::None,
                            0.0,
                        )?;
                        if data.len() > icon::TIFF_MAX_BYTES {
                            return None;
                        }
                        data.to_vec()
                    };
                    icon::from_tiff(&tiff, pixels)
                })
        })
    }

    fn installed_by_package(&self, place: &BundlePlace) -> Result<bool, QueryError> {
        let root = self.folder(place.folder).ok_or(QueryError::NotPresent)?;
        queries::installed_by_package(&self.runner, &root.display_path(&place.path))
    }

    fn cask_app_names(&self) -> Result<Vec<String>, QueryError> {
        match &self.caskroom {
            Caskroom::None => Err(QueryError::NotPresent),
            Caskroom::Opened(root) => queries::cask_app_names(root),
            Caskroom::Unreadable => Err(QueryError::PermissionDenied),
        }
    }

    fn trash_bundle(
        &self,
        permit: &MutationPermit,
        place: &BundlePlace,
        expect: FileIdentity,
    ) -> Result<(), TrashError> {
        // The logic checked all of this already. The binding checks again, because this is the
        // one place that changes something.
        if permit.scope() != PermitScope::RealRoots {
            return Err(TrashError::Other {
                domain: "SpiderCleaner: the permit does not fit".into(),
                code: 0,
            });
        }
        let root = self.folder(place.folder).ok_or(TrashError::NotFound)?;
        if !queries::is_bundle_place(&place.path) {
            return Err(TrashError::NotFound);
        }
        match root.stat(&place.path) {
            Ok(stat) if stat.identity == expect && stat.kind == ObjectKind::Directory => {}
            Ok(_) => return Err(TrashError::IdentityChanged),
            Err(FsError::NotFound) => return Err(TrashError::NotFound),
            Err(_) => return Err(TrashError::IdentityChanged),
        }
        let path = root.display_path(&place.path);
        let Some(path) = path.to_str() else {
            return Err(TrashError::NotFound);
        };
        autoreleasepool(|_| {
            let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path), true);
            let mut resulting: Option<Retained<NSURL>> = None;
            // The system's own move to the user's Trash. Nothing else is ever tried.
            NSFileManager::defaultManager()
                .trashItemAtURL_resultingItemURL_error(&url, Some(&mut resulting))
                .map_err(|error| {
                    queries::trash_error(
                        &error.domain().to_string(),
                        i64::try_from(error.code()).unwrap_or(i64::MAX),
                    )
                })?;
            let Some(trash_path) = resulting
                .and_then(|url| url.path())
                .map(|path| path.to_string())
            else {
                return Ok(());
            };
            let found = std::fs::symlink_metadata(&trash_path).ok().map(|meta| {
                use std::os::unix::fs::MetadataExt as _;
                FileIdentity {
                    dev: meta.dev(),
                    ino: meta.ino(),
                }
            });
            queries::check_trashed(expect, found, &trash_path)
        })
    }
}
