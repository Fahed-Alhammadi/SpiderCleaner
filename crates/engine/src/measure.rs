//! "Data it keeps": how large the folders are that an installed application keeps under its
//! exact identifier, in the places of the exact-identifier table. For showing only.
//!
//! This is the mirror image of the leftover scan. The scan works on an application that is
//! verified gone and makes candidates a plan can be made from. This works on an application
//! the list names right now and makes numbers: a place, a path as text, bytes and a count.
//!
//! **Nothing here can lead to a move.** It makes no candidate and no scan, takes no proof of
//! a removal and builds none, keeps nothing in the engine, writes nothing to the database, the
//! journal or the disk, and needs no permit and no lock. What it returns holds no path to act
//! on, no identity and no fingerprint. The switch of the exact-identifier rule is about
//! choosing and moving, so it is not read here: measuring is the same with either value.
//!
//! The system is not asked whether it knows the identifier elsewhere (the adapter's
//! `known_elsewhere`): for an installed application it would find the application itself.
//! That question belongs to the scan and to every move, and it is still asked there. Other
//! installed identifiers that start with this one are not looked at either: they speak
//! against moving a folder, not against how large it is.

use crate::scan::place_is_not_there;
use crate::{Engine, EngineError};
use spidercleaner_core::exact_id::{self, id_qualifies, match_name};
use spidercleaner_core::{
    AppKey, AppRecord, BlockReason, ExactIdPlace, NameForm, NameMatch, PlaceId, Platform, RelPath,
};
use spidercleaner_fsops::FsError;
use spidercleaner_platform::PlatformError;
use spidercleaner_platform::deny::{SELF_RULES, denied};

/// What an installed application keeps in the places of the exact-identifier table, as numbers
/// for showing. Made by [`Engine::measure_data`].
///
/// It is no scan. It names no candidate and no scan, so no cleanup can be planned from it:
///
/// ```compile_fail
/// fn forged(engine: &spidercleaner_engine::Engine, data: &spidercleaner_engine::DataMeasure) {
///     let _ = engine.plan_cleanup(data.id, &[]);
/// }
/// ```
///
/// ```compile_fail
/// fn forged(engine: &spidercleaner_engine::Engine, data: &spidercleaner_engine::DataMeasure) {
///     let _ = engine.scan_leftovers(data);
/// }
/// ```
///
/// The same lines with what the type does hold compile:
///
/// ```
/// fn shown(engine: &spidercleaner_engine::Engine, data: &spidercleaner_engine::DataMeasure) {
///     let _ = engine.plan_cleanup(spidercleaner_core::ScanId::from_u128(1), &[]);
///     let _ = (data.supported, data.places.len(), data.complete);
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataMeasure {
    /// False when nothing can be said for this application: no row of the table is made for
    /// its kind of installation, its identifier is too short to prove anything by name, or it
    /// is one that is never offered (SpiderCleaner itself, a system component, a security
    /// product). `places` is then empty and `complete` is true.
    pub supported: bool,
    /// The places that hold something under the exact identifier, sorted by path. A place
    /// that holds nothing is not listed.
    pub places: Vec<DataPlace>,
    /// False when the numbers are a lower bound: a listed place could not be measured or was
    /// measured in part, or a folder of the table could not be read at all.
    pub complete: bool,
}

/// One place that holds something under the application's exact identifier.
///
/// It holds a path as text for people and nothing to act on:
///
/// ```compile_fail
/// fn path(place: &spidercleaner_engine::DataPlace) -> &spidercleaner_core::RelPath {
///     &place.path
/// }
/// ```
///
/// ```
/// fn path(place: &spidercleaner_engine::DataPlace) -> &str {
///     &place.display_path
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataPlace {
    pub place: PlaceId,
    /// The path as the window writes a leftover's: `~/Library/Caches/com.example.notes`.
    pub display_path: String,
    /// The lengths of the files added up, as the leftover scan counts them. `None`: it is
    /// there and was not measured (a link, another kind than the table says, another volume,
    /// no permission, changed while it was read, or a container of macOS, which is never
    /// opened for an installed application).
    pub bytes: Option<u64>,
    /// What lies in it, over all levels. 1 for a file. `None` together with `bytes`.
    pub entries: Option<u64>,
}

impl DataMeasure {
    fn unsupported() -> Self {
        Self {
            supported: false,
            places: Vec::new(),
            complete: true,
        }
    }
}

/// Whether the application is one that is never offered, whatever its adapter said: the
/// adapter's own verdict from its deny list, and SpiderCleaner's own names once more.
fn refused(record: &AppRecord) -> bool {
    let by_adapter = record.blockers.iter().any(|reason| {
        matches!(
            reason,
            BlockReason::SelfOrRuntime
                | BlockReason::SystemComponent
                | BlockReason::SecurityProduct
        )
    });
    by_adapter
        || !denied(
            &[SELF_RULES],
            record.key.id.as_str(),
            &record.name,
            record.publisher.as_deref(),
        )
        .is_empty()
}

/// The rows that can say something about `app`: made for this system and this kind of
/// installation, and named after the identifier. A recorded install folder and a folder
/// called like the application (Windows) are never "data under the exact identifier".
fn rows(platform: Platform, app: &AppKey) -> Vec<&'static ExactIdPlace> {
    if app.source.platform() != platform {
        return Vec::new();
    }
    exact_id::places(platform)
        .iter()
        .filter(|place| place.platform == platform && place.sources.contains(&app.source))
        .filter(|place| matches!(place.name, NameForm::Id | NameForm::IdWithSuffix(_)))
        .collect()
}

/// A path below the home folder as the window writes it: `~`, then the names.
fn shown(platform: Platform, home: &RelPath, path: &RelPath) -> String {
    let separator = if platform == Platform::Windows {
        "\\"
    } else {
        "/"
    };
    let below = &path.components()[home.components().len()..];
    format!("~{separator}{}", below.join(separator))
}

/// Whether a folder in this place is opened only by the leftover scan, after an uninstall,
/// and never by a measurement.
///
/// `~/Library/Containers/<identifier>` belongs to an application that is installed. When
/// another program opens it, macOS may ask the user whether that program may reach the data
/// of other applications. The user only opened the details of an application: nothing he
/// did asks for that question, so the measurement must not cause it. Such a folder is named
/// from the listing of the folder it lies in, shown as "not measured", and makes the sum a
/// lower bound. It is not opened and nothing in it is read.
///
/// The leftover scan differs on purpose and stays as it is. The user starts it himself after
/// an uninstall, the application is gone by then, and the scan must read the folder to offer
/// it.
fn opens_only_after_uninstall(place: PlaceId) -> bool {
    matches!(place, PlaceId::MacContainers)
}

pub(crate) fn measure(engine: &Engine, app: &AppKey) -> Result<DataMeasure, EngineError> {
    // The opposite of the scan's first question: the application must be listed, now.
    let inventory = engine.adapter.inventory()?;
    let Some(record) = inventory.find(app) else {
        return Err(EngineError::Platform(PlatformError::NotFound));
    };
    let platform = engine.adapter.platform();
    let rows = rows(platform, app);
    if rows.is_empty() || !id_qualifies(&app.id) || refused(record) {
        return Ok(DataMeasure::unsupported());
    }
    // The engine's own folders, and the folders they lie in. None of them is anybody's data.
    let own = engine.own_identities()?;
    let around_own = engine.root.identities_on_path(&engine.data_dir)?;
    let home = engine.adapter.home();

    let mut complete = true;
    let mut found: Vec<(RelPath, DataPlace)> = Vec::new();
    for place in rows {
        let mut base = home.clone();
        for name in place.base {
            base = base.join(name)?;
        }
        // A folder of the table that is not there, or is reached only through a link, holds
        // nothing. Any other error: nobody knows what it holds, so the sum is a lower bound.
        let on_path = match engine.root.identities_on_path(&base) {
            Ok(on_path) => on_path,
            Err(e) => {
                complete &= place_is_not_there(&e);
                continue;
            }
        };
        if on_path.iter().any(|identity| own.contains(identity)) {
            continue;
        }
        let entries = match engine.root.list_dir(&base) {
            Ok(entries) => entries,
            Err(e) => {
                complete &= place_is_not_there(&e);
                continue;
            }
        };
        // Listed and compared byte for byte: a name that differs in letter case is not it,
        // also where the disk would open it under the expected name.
        for (name, stat) in entries {
            if match_name(place, &app.id, &name) != NameMatch::Exact {
                continue;
            }
            let Ok(path) = base.join(&name) else {
                continue;
            };
            if own.contains(&stat.identity) || around_own.contains(&stat.identity) {
                continue;
            }
            // Of the kind the table says (so never a link), and on the volume of the
            // engine's folder, as the scan asks.
            let readable = stat.kind == place.kind && stat.identity.dev == engine.data_identity.dev;
            // A container of an installed application is named and never opened.
            let measured = if readable && !opens_only_after_uninstall(place.id) {
                match engine.root.measure_tree(&path, engine.limits) {
                    // What was measured must still be what was listed.
                    Ok(measure) => match engine.root.stat(&path) {
                        Ok(now) if now.identity == stat.identity => Some(measure),
                        Err(FsError::NotFound) => continue,
                        Ok(_) | Err(_) => None,
                    },
                    // It went away while it was looked at: there is nothing to list.
                    Err(FsError::NotFound) => continue,
                    Err(_) => None,
                }
            } else {
                None
            };
            complete &= measured.is_some_and(|measure| measure.complete);
            let display_path = shown(platform, home, &path);
            found.push((
                path,
                DataPlace {
                    place: place.id,
                    display_path,
                    bytes: measured.map(|measure| measure.bytes),
                    entries: measured.map(|measure| measure.entries),
                },
            ));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(DataMeasure {
        supported: true,
        places: found.into_iter().map(|(_, place)| place).collect(),
        complete,
    })
}

impl Engine {
    /// How much an installed application keeps under its exact identifier, in the places of
    /// the exact-identifier table. For showing, before an uninstall. Reads only. See
    /// `measure.rs`.
    ///
    /// The application must be in the list the adapter gives now:
    /// `EngineError::Platform(PlatformError::NotFound)` when it is not. Every call reads the
    /// system's whole list of applications for that: it is how "listed right now" is known,
    /// and it is the cost of a call.
    ///
    /// A folder in `~/Library/Containers` is listed without a size and never opened (see
    /// `opens_only_after_uninstall`), so on macOS an application with a container always
    /// answers `complete: false`.
    ///
    /// Nothing is kept, stored or written, and nothing a plan could use is returned. No
    /// permit is needed and no lock is taken: it neither waits for a running job nor holds
    /// one up. The system is not asked whether it knows the identifier elsewhere
    /// (`known_elsewhere`): for an installed application that finds the application itself.
    /// The leftover scan and every move still ask.
    pub fn measure_data(&self, app: &AppKey) -> Result<DataMeasure, EngineError> {
        measure(self, app)
    }
}

#[cfg(test)]
mod tests {
    /// The code of this file, without comments and without these tests.
    fn code() -> String {
        let source = include_str!("measure.rs");
        let end = source.find("#[cfg(test)]").unwrap();
        source[..end]
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A tripwire, not the guard. It reads this file's code for words that would mean the
    /// measurement began to plan, move or store, and fails when one turns up, so that the
    /// change gets a second look. Code could do such a thing without any of these words.
    /// The guard is the type: `DataMeasure` and `DataPlace` hold nothing a plan can be made
    /// from, and the `compile_fail` doc tests on them (each with a twin that compiles) prove
    /// it.
    #[test]
    fn measuring_names_nothing_that_plans_moves_or_stores() {
        let code = code();
        // Each word is put together here, so that this list is not found in the file itself.
        for word in [
            // The switch: measuring is the same with either value because it is never read.
            concat!("cleanup", "_enabled"),
            concat!("EXACT_ID", "_CLEANUP"),
            // A permit, the proof of a removal, and what is made from one.
            concat!("per", "mit"),
            concat!("Verified", "Removal"),
            concat!("evidence", "_for"),
            concat!("Cand", "idate"),
            concat!("Leftover", "Scan"),
            concat!("Finger", "print"),
            concat!("snapshot", "_tree"),
            // The engine's memory, its database and its locks.
            concat!(".sc", "ans"),
            concat!("sto", "re("),
            concat!("sess", "ion"),
            concat!("lo", "cks("),
            concat!("new", "_id"),
            // The question that an installed application answers with itself.
            concat!("known", "_elsewhere"),
            concat!("other", "_owner"),
        ] {
            assert!(!code.contains(word), "measure.rs uses `{word}`");
        }
        assert!(code.contains("measure_tree"));
    }

    #[test]
    fn only_the_containers_of_macos_are_kept_closed_while_measuring() {
        use spidercleaner_core::PlaceId;
        for place in PlaceId::ALL {
            assert_eq!(
                super::opens_only_after_uninstall(place),
                place == PlaceId::MacContainers,
                "{place:?}"
            );
        }
        // No other row of the table lies in a folder that macOS guards this way. A new row
        // below a `Containers` folder must be decided here.
        for row in spidercleaner_core::exact_id::places(spidercleaner_core::Platform::Macos) {
            let guarded = row.base.iter().any(|name| name.contains("Containers"));
            assert_eq!(
                guarded,
                super::opens_only_after_uninstall(row.id),
                "{:?}",
                row.id
            );
        }
    }
}
