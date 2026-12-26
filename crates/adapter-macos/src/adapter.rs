//! The macOS logic: the list of applications, the checks before an uninstall, the move to the
//! Trash and nothing else. Plain code over [`MacRoots`] and [`MacSystem`].
//!
//! What it keeps to (`docs/architecture.md`, 13.2 and 13.5):
//!
//! - It reads the two application folders through opened roots. It never deletes, moves or
//!   writes a file itself. The one changing step is [`MacSystem::trash_bundle`], for one bundle.
//!   When that fails nothing else is tried.
//! - Only a bundle that the user owns, without an App Store receipt, without a package receipt,
//!   that is no Homebrew cask, no duplicate and not on a deny list is offered. Everything else
//!   is listed with its reasons.
//! - After a removal the system is asked whether it knows the identifier anywhere else
//!   ([`known_elsewhere`]): the leftovers of an application that has a second copy outside
//!   the two folders are not offered.
//! - A running application is never closed. One that runs, or whose state cannot be read, is
//!   refused.
//! - An uninstall starts only for a bundle that was checked by [`preflight`] or
//!   [`prepare_uninstall`] shortly before, and only while the object at its place is still the
//!   one that was checked.
//!
//! [`preflight`]: PlatformAdapter::preflight
//! [`prepare_uninstall`]: PlatformAdapter::prepare_uninstall
//! [`known_elsewhere`]: PlatformAdapter::known_elsewhere

use crate::ports::{BundlePlace, MacRoots, MacSystem, TrashError};
use crate::scan::{self, Found, PackageAnswers, Reading};
use spidercleaner_core::{
    AppKey, AppRecord, BlockReason, CancelToken, Clock, FileIdentity, Inventory, MutationPermit,
    NativeOutcome, PLAN_TTL_MS, PermitScope, Platform, Preflight, RelPath,
};
use spidercleaner_fsops::{FsError, FsRoot, RootMode, TreeLimits};
use spidercleaner_platform::{
    AccessGap, AdapterKind, AppDetail, AppIcon, AppSize, Elevation, PlatformAdapter, PlatformError,
    ReadOnlyReason, UninstallMethod, UninstallOptions, UninstallPreview,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// The bundle that was checked for one application, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Checked {
    place: BundlePlace,
    identity: FileIdentity,
    at_ms: u64,
}

#[derive(Default)]
struct State {
    checked: HashMap<AppKey, Checked>,
    gaps: Vec<AccessGap>,
    /// Where the bundle of each application of the last whole list lies. Written anew by every
    /// `inventory`, and read only by `icon` and `size`. A key from outside is so never turned
    /// into a path, and neither of the two reads the application folders for it.
    places: HashMap<AppKey, BundlePlace>,
}

/// The sizes an icon is asked for, in pixels. The first is the one the window wants (64 points
/// on a screen with two pixels for a point). The smaller ones are asked only when the picture
/// of the size before could not be taken.
const ICON_PIXELS: [u32; 3] = [128, 64, 32];

/// The adapter for macOS. Made with [`MacAdapter::new`] from roots and a system: sandbox roots
/// and a made-up system in a test, real ones from `real::open` in a release build.
pub struct MacAdapter {
    roots: MacRoots,
    home: RelPath,
    system: Arc<dyn MacSystem>,
    clock: Arc<dyn Clock>,
    generation: AtomicU64,
    state: Mutex<State>,
    /// What `pkgutil` answered for the bundles of the last reading. See [`PackageAnswers`].
    packages: Mutex<PackageAnswers>,
    /// One uninstall at a time.
    busy: Mutex<()>,
}

impl MacAdapter {
    /// `home` is the user's home folder inside `roots.home`: empty for a real root, the made-up
    /// home folder for a sandbox. All roots must have the same mode: `PermitMismatch` otherwise.
    pub fn new(
        roots: MacRoots,
        home: RelPath,
        system: Arc<dyn MacSystem>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, PlatformError> {
        let mode = roots.home.mode();
        let others = [&roots.applications, &roots.user_applications];
        if others.into_iter().flatten().any(|root| root.mode() != mode) {
            return Err(PlatformError::PermitMismatch);
        }
        Ok(Self {
            roots,
            home,
            system,
            clock,
            generation: AtomicU64::new(0),
            state: Mutex::new(State::default()),
            packages: Mutex::new(PackageAnswers::default()),
            busy: Mutex::new(()),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reads the folders. Every reading has a higher generation.
    ///
    /// `ask_again` is the one application the caller shows alone or is about to act on: the
    /// receipts of installer packages are asked anew for it. For every other bundle the answer
    /// of an earlier reading is used while the bundle is the same object at the same place. A
    /// reading of the whole list (`None`) therefore starts `pkgutil` only for what is new.
    fn read(&self, ask_again: Option<&AppKey>) -> (Reading, u64) {
        // The lock is not held while the folders are read and `pkgutil` runs: a slow answer
        // must not make another reading wait. Two readings at the same time can then ask the
        // same question twice, and the later one's answers are kept. Both are harmless.
        let mut packages = self
            .packages
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let reading = scan::read(&self.roots, self.system.as_ref(), &mut packages, ask_again);
        *self.packages.lock().unwrap_or_else(|e| e.into_inner()) = packages;
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        (reading, generation)
    }

    /// The path of a bundle as a person writes it. For showing and for comparing with what the
    /// system says is running. No file operation takes it.
    fn shown_path(&self, place: &BundlePlace) -> Option<String> {
        let root = self.roots.folder(place.folder)?;
        root.display_path(&place.path).to_str().map(str::to_owned)
    }

    /// Whether the application runs now. "Cannot say" is yes.
    fn is_running(&self, app: &Found) -> bool {
        let Ok(running) = self.system.running_apps() else {
            return true;
        };
        let Some(bundle) = self.shown_path(&app.place) else {
            return true;
        };
        let bundle = bundle.trim_end_matches('/').to_lowercase();
        let inside = format!("{bundle}/");
        running.iter().any(|process| {
            let same_id = process
                .bundle_id
                .as_deref()
                .is_some_and(|id| id.eq_ignore_ascii_case(app.key.id.as_str()));
            // The bundle itself, or a helper that lives inside it.
            let same_place = process.bundle_path.as_deref().is_some_and(|path| {
                let path = path.trim_end_matches('/').to_lowercase();
                path == bundle || path.starts_with(&inside)
            });
            same_id || same_place
        })
    }

    /// Every reason why `app` is not offered now, the running check included.
    fn reasons_now(&self, app: &Found) -> Vec<ReadOnlyReason> {
        let mut reasons = app.reasons.clone();
        if self.is_running(app) {
            reasons.push(ReadOnlyReason::Running);
        }
        reasons
    }

    fn remember(&self, app: &Found) {
        let checked = Checked {
            place: app.place.clone(),
            identity: app.identity,
            at_ms: self.clock.now_unix_ms(),
        };
        self.state().checked.insert(app.key.clone(), checked);
    }

    fn note_gap(&self, gap: AccessGap) {
        let mut state = self.state();
        if !state.gaps.contains(&gap) {
            state.gaps.push(gap);
        }
    }

    /// Adds up the bundle of an application of the last whole list, through the opened root of
    /// its folder. A read only: metadata of what lies in the bundle, no link followed, nothing
    /// outside the bundle's volume. `None` for an application the last list did not hold and
    /// for a bundle that is not there as a folder any more.
    fn measure(&self, app: &AppKey, limits: TreeLimits) -> Option<AppSize> {
        // The place is copied out and the lock given back before the walk: a large bundle
        // takes seconds, and a list or an icon must not wait for it.
        let place = self.state().places.get(app).cloned()?;
        let root = self.roots.folder(place.folder)?;
        let measured = root.measure_tree(&place.path, limits).ok()?;
        Some(AppSize {
            bytes: measured.bytes,
            complete: measured.complete,
        })
    }

    /// Looks at the place again after the system's move. This is the adapter's own look. The
    /// engine's new inventory is what proves a removal.
    fn after_the_move(&self, place: &BundlePlace, moved: FileIdentity) -> NativeOutcome {
        let Some(root) = self.roots.folder(place.folder) else {
            return not_verified("The application folder could not be looked at again.");
        };
        match root.stat(&place.path) {
            Err(FsError::NotFound) => NativeOutcome::Succeeded,
            // Another object is at the place now. The one that was moved is not.
            Ok(stat) if stat.identity != moved => NativeOutcome::Succeeded,
            Ok(_) => not_verified(
                "The system reported no error, but the application is still in its folder.",
            ),
            Err(_) => not_verified(
                "The system reported no error, but the application folder could not be looked at again.",
            ),
        }
    }
}

fn not_verified(message: &str) -> NativeOutcome {
    NativeOutcome::Failed {
        exit_code: None,
        message: message.to_owned(),
    }
}

impl PlatformAdapter for MacAdapter {
    fn kind(&self) -> AdapterKind {
        AdapterKind::System
    }

    fn platform(&self) -> Platform {
        Platform::Macos
    }

    fn root(&self) -> &Arc<FsRoot> {
        &self.roots.home
    }

    fn home(&self) -> &RelPath {
        &self.home
    }

    fn inventory(&self) -> Result<Inventory, PlatformError> {
        let (reading, generation) = self.read(None);
        // Only what this list holds can get an icon: an application that is gone is forgotten.
        self.state().places = reading
            .apps
            .iter()
            .map(|found| (found.key.clone(), found.place.clone()))
            .collect();
        Ok(Inventory {
            generation,
            taken_at_ms: self.clock.now_unix_ms(),
            complete: reading.complete,
            apps: reading.apps.iter().map(Found::record).collect(),
        })
    }

    fn preflight(&self, app: &AppKey) -> Result<Preflight, PlatformError> {
        let (reading, generation) = self.read(Some(app));
        let found = reading.find(app).ok_or(PlatformError::NotFound)?;
        let record = found.record();
        let mut blockers = record.blockers.clone();
        if self.is_running(found) && !blockers.contains(&BlockReason::Running) {
            blockers.push(BlockReason::Running);
        }
        self.remember(found);
        Ok(Preflight {
            app: record,
            inventory_generation: generation,
            blockers,
        })
    }

    fn native_uninstall(
        &self,
        permit: &MutationPermit,
        app: &AppRecord,
        cancel: &CancelToken,
    ) -> Result<NativeOutcome, PlatformError> {
        // 1. The permit must fit the roots.
        let fits = matches!(
            (self.roots.home.mode(), permit.scope()),
            (RootMode::Sandbox, PermitScope::Sandbox) | (RootMode::Real, PermitScope::RealRoots)
        );
        if !fits {
            return Err(PlatformError::PermitMismatch);
        }
        let _one_at_a_time = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        // 2. A cancel request is read once, before anything starts.
        if cancel.is_cancelled() {
            return Ok(NativeOutcome::Cancelled);
        }
        // 3. The list is read again. The record that was handed in decides nothing.
        let (reading, _) = self.read(Some(&app.key));
        let found = reading.find(&app.key).ok_or(PlatformError::NotFound)?;
        if let Some(reason) = self.reasons_now(found).first() {
            return Err(PlatformError::Blocked(reason.block_reason()));
        }
        // 4. Only a bundle that was checked shortly before, and only while it is still that one.
        let checked = self.state().checked.get(&app.key).cloned();
        let checked = checked.ok_or(PlatformError::NotPrepared)?;
        if self.clock.now_unix_ms().saturating_sub(checked.at_ms) > PLAN_TTL_MS {
            self.state().checked.remove(&app.key);
            return Err(PlatformError::NotPrepared);
        }
        if checked.place != found.place || checked.identity != found.identity {
            return Err(PlatformError::PreviewChanged);
        }
        // 5. The system's own move to the Trash. The check is used up, whatever the answer.
        self.state().checked.remove(&app.key);
        match self
            .system
            .trash_bundle(permit, &found.place, found.identity)
        {
            Ok(()) => Ok(self.after_the_move(&found.place, found.identity)),
            Err(TrashError::PermissionDenied) => {
                self.note_gap(AccessGap::MacAppManagement);
                Err(PlatformError::Access(AccessGap::MacAppManagement))
            }
            Err(TrashError::NotFound) => Err(PlatformError::NotFound),
            Err(TrashError::IdentityChanged) => Err(PlatformError::PreviewChanged),
            Err(TrashError::TrashedOther { trash_path }) => Ok(NativeOutcome::Failed {
                exit_code: None,
                message: format!(
                    "Another object was put in the application's place at the last moment. \
                     The system moved that object to the Trash, not the application. It is \
                     in the Trash and can be put back: {}",
                    crate::info::clean(&trash_path, 1024).unwrap_or_default()
                ),
            }),
            Err(TrashError::Other { domain, code }) => Ok(NativeOutcome::Failed {
                exit_code: i32::try_from(code).ok(),
                message: format!(
                    "The system could not move the application to the Trash ({domain}, error {code})."
                ),
            }),
            Err(TrashError::NotImplemented) => Err(PlatformError::NotImplemented),
        }
    }

    fn detail(&self, app: &AppKey) -> Result<AppDetail, PlatformError> {
        let (reading, _) = self.read(Some(app));
        let found = reading.find(app).ok_or(PlatformError::NotFound)?;
        let read_only = self.reasons_now(found);
        Ok(AppDetail {
            key: found.key.clone(),
            method: read_only.is_empty().then_some(UninstallMethod::MacTrash),
            read_only,
            location: self.shown_path(&found.place),
        })
    }

    /// The move to the Trash takes the bundle and nothing else, so the preview names the bundle.
    /// There are no system-wide settings to remove on macOS: the option is answered as "no".
    fn prepare_uninstall(
        &self,
        app: &AppKey,
        _options: &UninstallOptions,
    ) -> Result<UninstallPreview, PlatformError> {
        let (reading, _) = self.read(Some(app));
        let found = reading.find(app).ok_or(PlatformError::NotFound)?;
        if let Some(reason) = self.reasons_now(found).first() {
            return Err(PlatformError::Blocked(reason.block_reason()));
        }
        self.remember(found);
        Ok(UninstallPreview {
            app: found.key.clone(),
            method: UninstallMethod::MacTrash,
            options: UninstallOptions::default(),
            removes: vec![found.file_name().to_owned()],
            elevation: Elevation::None,
            installed_for: None,
            command: None,
        })
    }

    /// The icon the system shows for the bundle, of an application of the last whole list. The
    /// folders are not read again for it. Nothing is an error here: an application the last
    /// list did not hold, and a picture that cannot be had, are both "no icon".
    fn icon(&self, app: &AppKey) -> Result<Option<AppIcon>, PlatformError> {
        let Some(place) = self.state().places.get(app).cloned() else {
            return Ok(None);
        };
        let mut before = None;
        for pixels in ICON_PIXELS {
            let Some((width, height, rgba)) = self.system.icon_rgba(&place, pixels) else {
                return Ok(None);
            };
            if let Some(icon) = AppIcon::from_rgba(width, height, &rgba) {
                return Ok(Some(icon));
            }
            // Too large as a file, or not a picture. A smaller one is asked for, unless the
            // system has none: it then answers with the same size again.
            if before == Some((width, height)) {
                break;
            }
            before = Some((width, height));
        }
        Ok(None)
    }

    /// How large the bundle is: the lengths of its files added up, as the Leftovers page
    /// counts. For an application of the last whole list only, as with the icon. Nothing is an
    /// error here: a bundle that went away, or that a link replaced, has no size. A bundle
    /// over the limits of a walk, or with a part that could not be read, gives what was
    /// counted with `complete: false`.
    fn size(&self, app: &AppKey) -> Result<Option<AppSize>, PlatformError> {
        Ok(self.measure(app, TreeLimits::default()))
    }

    fn access_gaps(&self) -> Vec<AccessGap> {
        self.state().gaps.clone()
    }

    /// The list reads `/Applications`, `~/Applications` and one level below. A second copy of
    /// an application can lie anywhere else and still use the same folders in `~/Library`. So
    /// the system's own register of applications is asked for the identifier. Every bundle it
    /// names that is not in a Trash counts, wherever it is: if the list had it under this key,
    /// the application would not be gone, and under another key the engine sees it already.
    /// "Cannot say" is an error, and the engine reads an error as yes. The real system has no
    /// error of its own for this question, so the binding asks a control question along with
    /// it (`queries::register_answer`).
    fn known_elsewhere(&self, app: &AppKey) -> Result<bool, PlatformError> {
        let known = self.system.bundles_with_identifier(app.id.as_str())?;
        Ok(known.iter().any(|path| !crate::queries::in_a_trash(path)))
    }
}

#[cfg(all(test, unix))]
mod tests;
