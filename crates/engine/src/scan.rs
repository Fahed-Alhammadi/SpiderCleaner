//! The leftover scan: what an application that is verified gone has left in the places of the
//! exact-identifier table. It reads only, and it looks nowhere else.
//!
//! On Windows the rows are not named after the identifier. The adapter recorded the install
//! folder and the names of the application before the uninstall, and the rows say what such a
//! record is worth: the recorded install folder below `AppData\Local\Programs` is proof, a
//! folder called like the application or its publisher never is.

use crate::{Engine, EngineError};
use spidercleaner_core::exact_id::{
    self, OutsideLeftover, evidence_for, id_qualifies, known_name_is_usable, match_known_names,
    match_name, other_owner,
};
use spidercleaner_core::{
    AppId, AppKey, Candidate, CandidateId, Contradiction, ExactIdPlace, FileIdentity, Fingerprint,
    LeftoverScan, NameForm, NameMatch, NotRemoved, ObjectKind, PlaceId, RelPath, ScanId,
    SkipReason, VerifiedRemoval, classify,
};
use spidercleaner_fsops::{FsError, ObjectStat};
use spidercleaner_platform::RecordedDir;

pub(crate) fn scan(
    engine: &Engine,
    removal: &VerifiedRemoval,
) -> Result<LeftoverScan, EngineError> {
    let key = removal.key();
    // The proof is from the moment of the uninstall. Look again: the application may be back,
    // or another one with the same identifier, or one whose identifier starts with it.
    let inventory = engine.adapter.inventory()?;
    if inventory.find(key).is_some() {
        return Err(EngineError::NotRemoved(NotRemoved::StillInstalled));
    }
    let installed: Vec<AppId> = inventory.apps.iter().map(|a| a.key.id.clone()).collect();
    // The list reads fixed places. Where a second copy can lie outside them (macOS), the
    // adapter asks the system whether it knows the identifier anywhere else. Yes and "cannot
    // say" both mean another owner: everything is then shown and nothing can be chosen.
    let elsewhere = !matches!(engine.adapter.known_elsewhere(key), Ok(false));
    let view = View {
        engine,
        removal,
        complete: inventory.complete,
        new_owner: elsewhere || other_owner(&key.id, &installed).is_some(),
        own: engine.own_identities()?,
        // The folders the engine's own folder lies in. One of them is never a leftover.
        around_own: engine.root.identities_on_path(&engine.data_dir)?,
    };

    // What the adapter wrote down before the uninstall. Empty on a system whose leftovers
    // are named after the identifier.
    let traces = engine.adapter.recorded_traces(key)?;
    let known_names: Vec<String> = traces
        .names
        .iter()
        .filter(|name| known_name_is_usable(name))
        .cloned()
        .collect();

    let mut candidates = Vec::new();
    // The places that are there and gave "permission denied". They are reported, never taken
    // for empty.
    let mut unreadable: Vec<PlaceId> = Vec::new();
    for place in exact_id::places(engine.adapter.platform()) {
        // Worth a word only where this kind of installation can have leftovers.
        let applies = place.sources.contains(&key.source);
        let mut base = engine.adapter.home().clone();
        for name in place.base {
            base = base.join(name)?;
        }
        match place.name {
            NameForm::Id | NameForm::IdWithSuffix(_) => {}
            // One path, the recorded one, and only when it lies in this row's folder.
            NameForm::Recorded => {
                if let (true, Some(RecordedDir::Below { path, other_owner })) =
                    (applies, &traces.install_dir)
                    && lies_strictly_below(path, &base)
                {
                    match view.recorded(place, path, *other_owner) {
                        Ok(Some(candidate)) => candidates.push(candidate),
                        Ok(None) => {}
                        Err(Recorded::Unreadable) => unreadable.push(place.id),
                        Err(Recorded::Engine(e)) => return Err(e),
                    }
                }
                continue;
            }
            // Listed like the other rows below, with the names of the application.
            NameForm::AppOrPublisher => {
                if !applies || known_names.is_empty() {
                    continue;
                }
            }
        }
        // A place that is not there or is a link holds nothing for us. Any other error means
        // that nobody knows what the place holds: it is reported, never passed over.
        let on_path = match engine.root.identities_on_path(&base) {
            Ok(on_path) => on_path,
            Err(e) => {
                if applies && !place_is_not_there(&e) {
                    unreadable.push(place.id);
                }
                continue;
            }
        };
        if on_path.iter().any(|identity| view.own.contains(identity)) {
            continue;
        }
        let entries = match engine.root.list_dir(&base) {
            Ok(entries) => entries,
            Err(FsError::PermissionDenied) => {
                if applies {
                    unreadable.push(place.id);
                }
                continue;
            }
            Err(
                FsError::NotFound
                | FsError::SymlinkInPath
                | FsError::NotADirectory
                | FsError::IdentityChanged,
            ) => continue,
            Err(e) => return Err(e.into()),
        };
        for (name, stat) in entries {
            let matched = match place.name {
                NameForm::AppOrPublisher => match_known_names(&known_names, &name),
                _ => match_name(place, &key.id, &name),
            };
            if matched == NameMatch::None {
                continue;
            }
            let Ok(path) = base.join(&name) else {
                continue;
            };
            if let Some(candidate) = view.candidate(place, matched, path, stat, false)? {
                // The place could be listed and the entry itself is closed (macOS keeps the
                // inside of an application's container closed without Full Disk Access).
                // That is "could not be read" for the place too, so the window explains the
                // permission where it shows.
                if applies
                    && candidate.blocked == Some(SkipReason::PermissionDenied)
                    && !unreadable.contains(&place.id)
                {
                    unreadable.push(place.id);
                }
                candidates.push(candidate);
            }
        }
    }
    candidates.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(LeftoverScan {
        id: ScanId::from_u128(engine.new_id()),
        app: key.clone(),
        taken_at_ms: engine.now(),
        root: engine.root.identity(),
        candidates,
        unreadable,
    })
}

/// Whether an error of the look at a place says "the place is not there": missing, a link on
/// the way (never followed), or a file where a folder should be. Every other error says that
/// the place could not be read.
pub(crate) fn place_is_not_there(error: &FsError) -> bool {
    matches!(
        error,
        FsError::NotFound | FsError::SymlinkInPath | FsError::NotADirectory
    )
}

/// Whether `path` lies in `base` and is not `base` itself.
fn lies_strictly_below(path: &RelPath, base: &RelPath) -> bool {
    path.starts_with(base) && path.components().len() > base.components().len()
}

/// Why the recorded folder gave no candidate.
enum Recorded {
    /// It is there and could not be read.
    Unreadable,
    Engine(EngineError),
}

struct View<'a> {
    engine: &'a Engine,
    removal: &'a VerifiedRemoval,
    complete: bool,
    new_owner: bool,
    own: Vec<FileIdentity>,
    around_own: Vec<FileIdentity>,
}

impl View<'_> {
    /// The install folder the adapter recorded. `None` when it is gone, is not reached without
    /// a link, or is one of the engine's own folders.
    fn recorded(
        &self,
        place: &ExactIdPlace,
        path: &RelPath,
        other_owner: bool,
    ) -> Result<Option<Candidate>, Recorded> {
        let root = &self.engine.root;
        let on_path = match root.identities_on_path(path) {
            Ok(on_path) => on_path,
            Err(e) if place_is_not_there(&e) => return Ok(None),
            Err(_) => return Err(Recorded::Unreadable),
        };
        if on_path.iter().any(|identity| self.own.contains(identity)) {
            return Ok(None);
        }
        let stat = match root.stat(path) {
            Ok(stat) => stat,
            Err(e) if place_is_not_there(&e) => return Ok(None),
            Err(_) => return Err(Recorded::Unreadable),
        };
        let candidate = self
            .candidate(place, NameMatch::Exact, path.clone(), stat, other_owner)
            .map_err(Recorded::Engine)?;
        if candidate
            .as_ref()
            .is_some_and(|c| c.blocked == Some(SkipReason::PermissionDenied))
        {
            return Err(Recorded::Unreadable);
        }
        Ok(candidate)
    }

    /// One entry whose name fits. `None` when it is the engine's own folder, holds it, or went
    /// away while it was read.
    fn candidate(
        &self,
        place: &ExactIdPlace,
        matched: NameMatch,
        path: RelPath,
        stat: ObjectStat,
        other_owner: bool,
    ) -> Result<Option<Candidate>, EngineError> {
        let engine = self.engine;
        if self.own.contains(&stat.identity) || self.around_own.contains(&stat.identity) {
            return Ok(None);
        }
        let mut extra: Vec<Contradiction> = Vec::new();
        let mut blocked: Option<SkipReason> = None;
        let mut fingerprint: Option<Fingerprint> = None;
        // An entry of another kind than the table says was not understood: unknown.
        let mut inspected = self.complete && stat.kind == place.kind;
        if self.new_owner || other_owner {
            extra.push(Contradiction::OtherOwner);
        }
        match stat.kind {
            ObjectKind::Symlink => {
                extra.push(Contradiction::LinkOrMount);
                blocked = Some(SkipReason::IsSymlink);
            }
            ObjectKind::Other => blocked = Some(SkipReason::UnsupportedKind),
            // The recovery folder takes only what lies on its own volume.
            ObjectKind::File | ObjectKind::Directory
                if stat.identity.dev != engine.data_identity.dev =>
            {
                extra.push(Contradiction::LinkOrMount);
                blocked = Some(SkipReason::CrossVolume);
            }
            ObjectKind::File => {
                if stat.nlink > 1 {
                    blocked = Some(SkipReason::HardLinked);
                }
                fingerprint = Some(Fingerprint {
                    identity: stat.identity,
                    kind: ObjectKind::File,
                    size: stat.size,
                    mtime_ns: stat.mtime_ns,
                    tree: None,
                });
            }
            ObjectKind::Directory => match engine.root.snapshot_tree(&path, engine.limits) {
                Ok(snapshot) => {
                    if snapshot.hard_linked_files > 0 {
                        blocked = Some(SkipReason::HardLinked);
                    }
                    // The folder that was read must be the one that was listed.
                    match engine.root.stat(&path) {
                        Ok(now) if now.identity == stat.identity => {}
                        Ok(_) | Err(_) => return Ok(None),
                    }
                    fingerprint = Some(Fingerprint {
                        identity: stat.identity,
                        kind: ObjectKind::Directory,
                        size: 0,
                        mtime_ns: 0,
                        tree: Some(snapshot.summary),
                    });
                }
                Err(FsError::TooLarge) => {
                    blocked = Some(SkipReason::TooLarge);
                    inspected = false;
                }
                Err(FsError::CrossVolume) => {
                    extra.push(Contradiction::LinkOrMount);
                    blocked = Some(SkipReason::CrossesMount);
                }
                Err(FsError::PermissionDenied) => {
                    blocked = Some(SkipReason::PermissionDenied);
                    inspected = false;
                }
                // Windows: it holds a name that cannot be reached safely. It is there, so it
                // is shown, and it cannot be chosen.
                Err(FsError::UnsupportedName) => {
                    blocked = Some(SkipReason::Unsupported);
                    inspected = false;
                }
                // It changed or went away while it was read.
                Err(
                    FsError::NotFound
                    | FsError::IdentityChanged
                    | FsError::SymlinkInPath
                    | FsError::NotADirectory,
                ) => return Ok(None),
                Err(e) => return Err(e.into()),
            },
        }
        let evidence = evidence_for(place, self.removal, matched, inspected, &extra);
        let class = classify(&evidence);
        Ok(Some(Candidate {
            id: CandidateId::from_u128(engine.new_id()),
            place: Some(place.id),
            path,
            kind: stat.kind,
            category: place.category,
            evidence,
            class,
            fingerprint,
            blocked,
        }))
    }
}

/// The row of the exact-identifier table that makes `path` a leftover of `app`: the row is for
/// this system and this kind of installation, and `path` is the one path the row gives.
///
/// - A row named after the identifier: the identifier qualifies, and `path` is, name for name,
///   the home folder, the row's folder and the one name the row gives for the identifier.
/// - The row of the recorded install folder (Windows): the adapter is asked again, now. Its
///   record must name exactly `path`, inside the row's folder, and no other installed entry
///   may claim the folder.
/// - A row of names of the application: never.
///
/// `None` when no row does. It reads nothing from the disk and trusts nothing a scan says. A
/// plan is made only for a path that passes, and a move is made only for a path that passes
/// again.
pub(crate) fn exact_place(
    engine: &Engine,
    app: &AppKey,
    path: &RelPath,
) -> Result<Option<&'static ExactIdPlace>, EngineError> {
    // The one switch of the exact-identifier rule for real folders (`exact_id.rs`). Off: no
    // path is a place, so no cleanup plan is made and no move is done. A sandbox is not affected.
    if !exact_id::cleanup_enabled(engine.permit.scope()) {
        return Ok(None);
    }
    let platform = engine.adapter.platform();
    for place in exact_id::places(platform) {
        if !place.sources.contains(&app.source) || app.source.platform() != platform {
            continue;
        }
        let mut base = engine.adapter.home().clone();
        for name in place.base {
            base = base.join(name)?;
        }
        match place.name {
            NameForm::Id | NameForm::IdWithSuffix(_) => {
                if !id_qualifies(&app.id) {
                    continue;
                }
                // A name that cannot be part of a path is no place.
                let Ok(expected) = base.join(&place.expected_name(&app.id)) else {
                    continue;
                };
                if &expected == path {
                    return Ok(Some(place));
                }
            }
            // The adapter is asked again, now: its record must still name this very path,
            // inside this row's folder, and no other installed entry may claim it.
            NameForm::Recorded => {
                if let Some(RecordedDir::Below {
                    path: recorded,
                    other_owner: false,
                }) = engine.adapter.recorded_traces(app)?.install_dir
                    && &recorded == path
                    && lies_strictly_below(path, &base)
                {
                    return Ok(Some(place));
                }
            }
            // A name of the application is never a place to move from.
            NameForm::AppOrPublisher => {}
        }
    }
    Ok(None)
}

impl Engine {
    /// The install folder of an application that is verified gone, when it is still there and
    /// lies outside the folders this engine works in: for all users (`Program Files`), or
    /// somewhere else. It is only told: nothing here can be chosen, planned or moved. Empty on
    /// macOS and Linux.
    pub fn remains_outside(
        &self,
        removal: &VerifiedRemoval,
    ) -> Result<Vec<OutsideLeftover>, EngineError> {
        Ok(
            match self.adapter.recorded_traces(removal.key())?.install_dir {
                Some(RecordedDir::Outside(outside)) => vec![outside],
                Some(RecordedDir::Below { .. }) | None => Vec::new(),
            },
        )
    }

    /// The identities of the engine's own folder and of the recovery folder in it. A scan
    /// leaves out everything that is one of them or lies in one, whatever it is called.
    pub(crate) fn own_identities(&self) -> Result<Vec<FileIdentity>, EngineError> {
        let mut own = vec![self.data_identity];
        match self.root.stat(&self.recovery_dir) {
            Ok(stat) => own.push(stat.identity),
            Err(FsError::NotFound) => {}
            Err(e) => return Err(e.into()),
        }
        Ok(own)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;

    #[test]
    fn only_a_place_that_is_not_there_is_passed_over_without_a_word() {
        for quiet in [
            FsError::NotFound,
            FsError::SymlinkInPath,
            FsError::NotADirectory,
        ] {
            assert!(place_is_not_there(&quiet), "{quiet:?}");
        }
        // Everything else is "could not be read": no permission, and every error of the disk.
        for loud in [
            FsError::PermissionDenied,
            FsError::IdentityChanged,
            FsError::TooLarge,
            FsError::Io {
                op: "open",
                kind: ErrorKind::Other,
            },
            FsError::Io {
                op: "open",
                kind: ErrorKind::TimedOut,
            },
        ] {
            assert!(!place_is_not_there(&loud), "{loud:?}");
        }
    }
}
