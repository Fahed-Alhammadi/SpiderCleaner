//! "Data it keeps": the size of what an installed application keeps under its exact
//! identifier. It reads only, and nothing it returns can lead to a plan.

use crate::common::*;
use crate::compat::symlink;
use spidercleaner_core::{
    AppKey, BlockReason, Candidate, InstallSource, ObjectKind, PlaceId, Platform, ScanId,
};
use spidercleaner_engine::{DataMeasure, DataPlace, Engine, EngineConfig, EngineError};
use spidercleaner_fsops::TreeLimits;
use spidercleaner_platform::{AppSpec, FixtureBuilder, PlatformError};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const GONE: EngineError = EngineError::Platform(PlatformError::NotFound);

/// A leftover's path as the window writes it: `~`, then the names below the home folder.
fn shown(w: &World, candidate: &Candidate) -> String {
    let below = &candidate.path.components()[w.fixture.home().components().len()..];
    format!("~/{}", below.join("/"))
}

/// Bytes and entries of a candidate as the Leftovers page counts them.
fn size_of(candidate: &Candidate) -> (u64, u64) {
    let fingerprint = candidate.fingerprint.as_ref().unwrap();
    match (fingerprint.kind, &fingerprint.tree) {
        (ObjectKind::Directory, Some(tree)) => (tree.bytes, tree.entries),
        (ObjectKind::Directory, None) => (0, 0),
        _ => (fingerprint.size, 1),
    }
}

fn by_path(data: &DataMeasure) -> BTreeMap<String, (Option<u64>, Option<u64>)> {
    data.places
        .iter()
        .map(|p| (p.display_path.clone(), (p.bytes, p.entries)))
        .collect()
}

fn place(data: &DataMeasure, id: PlaceId) -> &DataPlace {
    data.places.iter().find(|p| p.place == id).unwrap()
}

const UNSUPPORTED: DataMeasure = DataMeasure {
    supported: false,
    places: Vec::new(),
    complete: true,
};

/// Measures `app`, uninstalls it, scans, and holds the two against each other: the same
/// paths, and for each the same bytes and the same count. The one exception is a container
/// of macOS: the measurement names it and never opens it, the scan reads it.
fn measured_equals_scanned(w: &World, engine: &Engine, app: &AppKey, places: usize) {
    let data = engine.measure_data(app).unwrap();
    assert!(data.supported, "{data:?}");
    assert_eq!(data.places.len(), places);
    // Whole, unless a container is among the places.
    let containers = data
        .places
        .iter()
        .filter(|p| p.place == PlaceId::MacContainers)
        .count();
    assert_eq!(data.complete, containers == 0, "{data:?}");
    let removal = removed(engine, app);
    let scan = engine.scan_leftovers(&removal).unwrap();
    // The scan also shows names that only start with the identifier. They are not its data.
    let exact: Vec<&Candidate> = scan
        .candidates
        .iter()
        .filter(|c| c.path == w.leftover(c.place.unwrap(), app.id.as_str()))
        .collect();
    let scanned: BTreeMap<_, _> = exact
        .iter()
        .map(|c| {
            let (bytes, entries) = size_of(c);
            (shown(w, c), (Some(bytes), Some(entries)))
        })
        .collect();
    let mut measured = by_path(&data);
    for p in &data.places {
        if p.place == PlaceId::MacContainers {
            // Not measured. The scan has its size, so put that in for the comparison.
            assert_eq!((p.bytes, p.entries), (None, None), "{p:?}");
            let read_by_the_scan = scanned[&p.display_path];
            assert!(read_by_the_scan.0.unwrap() > 0);
            measured.insert(p.display_path.clone(), read_by_the_scan);
        } else {
            assert!(p.bytes.unwrap() > 0, "{p:?}");
        }
    }
    assert_eq!(measured, scanned);
    // In the order of the scan, and each with the row the scan names.
    let order: Vec<_> = exact.iter().map(|c| c.place.unwrap()).collect();
    assert_eq!(
        data.places.iter().map(|p| p.place).collect::<Vec<_>>(),
        order
    );
}

#[test]
fn the_sizes_are_those_the_leftover_scan_reports_after_the_uninstall() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let data = engine.measure_data(&mac(NOTES)).unwrap();
    assert_eq!(
        place(&data, PlaceId::MacCaches).display_path,
        "~/Library/Caches/com.example.notes"
    );
    assert_eq!(
        place(&data, PlaceId::MacPreferences).display_path,
        "~/Library/Preferences/com.example.notes.plist"
    );
    assert_eq!(place(&data, PlaceId::MacPreferences).entries, Some(1));
    measured_equals_scanned(&w, &engine, &mac(NOTES), 8);
}

#[test]
fn the_sample_systems_say_where_data_can_be_told() {
    // macOS: an application bundle has the eight places.
    let w = world(FixtureBuilder::sample(Platform::Macos));
    let engine = w.engine();
    let notes = mac("com.example.lumavane.notes");
    measured_equals_scanned(&w, &engine, &notes, 8);

    // Linux: a Flatpak has its one folder, a package of the system has no place at all.
    let w = world(FixtureBuilder::sample(Platform::Linux));
    let engine = w.engine();
    let inventory = engine.inventory().unwrap();
    let mut debs = 0;
    for app in &inventory.apps {
        let data = engine.measure_data(&app.key).unwrap();
        if app.key.source != InstallSource::Flatpak {
            assert_eq!(data, UNSUPPORTED, "{:?}", app.key);
            debs += usize::from(app.key.source == InstallSource::Deb);
        }
    }
    assert!(debs > 0);
    let notes = key(InstallSource::Flatpak, "com.example.lumavane.Notes");
    let data = engine.measure_data(&notes).unwrap();
    assert_eq!(
        data.places[0].display_path,
        "~/.var/app/com.example.lumavane.Notes"
    );
    assert_eq!(data.places[0].place, PlaceId::FlatpakAppData);
    measured_equals_scanned(&w, &engine, &notes, 1);

    // Windows: no folder is named after an identifier. Nothing is said for any program.
    let w = world(FixtureBuilder::sample(Platform::Windows));
    let engine = w.engine();
    let inventory = engine.inventory().unwrap();
    assert!(!inventory.apps.is_empty());
    for app in &inventory.apps {
        assert_eq!(engine.measure_data(&app.key).unwrap(), UNSUPPORTED);
    }
}

#[test]
fn an_application_without_data_has_no_places() {
    let builder = FixtureBuilder::new(Platform::Macos)
        .app(AppSpec::new(InstallSource::AppBundle, NOTES, "Notes"))
        // Names that only look like it are not its data: another letter case, the
        // identifier with more text, and the other application's folders.
        .app(
            AppSpec::new(InstallSource::AppBundle, "com.example.sketch", "Sketch")
                .leftover_named(PlaceId::MacLogs, "com.example.Sketch")
                .leftover_named(PlaceId::MacCaches, "com.example.sketch.helper")
                .leftover_named(PlaceId::MacWebKit, "com.example.sketch-old"),
        )
        .app(mac_app(PAINT, "Paint"));
    let w = world(builder);
    let engine = w.engine();
    let nothing = DataMeasure {
        supported: true,
        places: Vec::new(),
        complete: true,
    };
    assert_eq!(engine.measure_data(&mac(NOTES)).unwrap(), nothing);
    assert_eq!(
        engine.measure_data(&mac("com.example.sketch")).unwrap(),
        nothing
    );
    assert_eq!(engine.measure_data(&mac(PAINT)).unwrap().places.len(), 8);
}

#[test]
fn an_identifier_that_proves_nothing_by_name_is_not_supported() {
    // Two parts only: the scan would never take a folder of that name as proof.
    let builder = FixtureBuilder::new(Platform::Macos).app(
        AppSpec::new(InstallSource::AppBundle, "example.notes", "Notes")
            .leftover(PlaceId::MacCaches),
    );
    let w = world(builder);
    let engine = w.engine();
    assert_eq!(
        engine.measure_data(&mac("example.notes")).unwrap(),
        UNSUPPORTED
    );
}

#[test]
fn a_link_or_another_kind_is_listed_without_a_size() {
    let w = world(two_mac_apps());
    let library = w.dir().join("home/Library");
    let engine = w.engine();
    let whole = engine.measure_data(&mac(NOTES)).unwrap();

    // The cache folder is replaced by a link that leaves the sandbox.
    let caches = library.join("Caches").join(NOTES);
    fs::remove_dir_all(&caches).unwrap();
    symlink(w.outside(), &caches).unwrap();
    // A file where the table says folder.
    let storages = library.join("HTTPStorages").join(NOTES);
    fs::remove_dir_all(&storages).unwrap();
    fs::write(&storages, b"not a folder").unwrap();

    let data = engine.measure_data(&mac(NOTES)).unwrap();
    assert!(data.supported);
    assert!(!data.complete);
    assert_eq!(data.places.len(), 8);
    for id in [PlaceId::MacCaches, PlaceId::MacHttpStorages] {
        let odd = place(&data, id);
        assert_eq!((odd.bytes, odd.entries), (None, None), "{id:?}");
    }
    // The six others are as before.
    for before in &whole.places {
        if !matches!(before.place, PlaceId::MacCaches | PlaceId::MacHttpStorages) {
            assert_eq!(place(&data, before.place), before);
        }
    }
    // What the link points to was not read into any number, and nothing was touched.
    assert!(caches.is_symlink());
    w.outside_is_untouched();
}

#[test]
fn a_walk_that_ends_at_a_limit_gives_a_lower_bound() {
    let w = world(two_mac_apps());
    let mut config = EngineConfig::new(w.fixture.data_dir().clone());
    config.tree_limits = TreeLimits {
        max_entries: 1,
        max_depth: 1,
    };
    let small = Engine::open(config, w.adapter(), permit(), w.ports()).unwrap();
    // A container is never measured (it has its own test). Without one the sum is whole, so
    // that only the limit can make it a lower bound.
    fs::remove_dir_all(w.path(&w.leftover(PlaceId::MacContainers, NOTES))).unwrap();
    let whole = w.engine().measure_data(&mac(NOTES)).unwrap();
    let data = small.measure_data(&mac(NOTES)).unwrap();
    assert!(whole.complete);
    assert!(!data.complete);
    assert_eq!(data.places.len(), 7);
    for (part, all) in data.places.iter().zip(&whole.places) {
        assert_eq!(part.display_path, all.display_path);
        assert!(part.bytes.unwrap() <= all.bytes.unwrap());
        assert!(part.entries.unwrap() <= all.entries.unwrap());
    }
    assert!(
        data.places
            .iter()
            .zip(&whole.places)
            .any(|(part, all)| part.entries < all.entries)
    );
}

/// A folder of the table that cannot be listed: nobody knows whether it holds something.
// Closing a folder with mode bits is a Unix thing.
#[cfg(unix)]
#[test]
fn a_closed_folder_makes_the_sum_a_lower_bound() {
    use std::os::unix::fs::PermissionsExt;
    let w = world(two_mac_apps());
    let engine = w.engine();
    let lock = |path: &Path, test: &dyn Fn() -> DataMeasure| {
        let before = fs::metadata(path).unwrap().permissions();
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
        let locked = fs::read_dir(path).is_err();
        let data = test();
        fs::set_permissions(path, before).unwrap();
        locked.then_some(data)
    };
    let measure = || engine.measure_data(&mac(NOTES)).unwrap();

    // The folder all containers lie in is closed: the place is not listed, and it is not
    // passed over without a word.
    let container = w.path(&w.leftover(PlaceId::MacContainers, NOTES));
    let Some(data) = lock(container.parent().unwrap(), &measure) else {
        // A test that runs as root can read every folder.
        println!("not checked: this user can read a folder without permissions");
        return;
    };
    assert!(data.supported && !data.complete);
    assert_eq!(data.places.len(), 7);
    assert!(
        data.places
            .iter()
            .all(|p| p.place != PlaceId::MacContainers)
    );

    // The application's own container, closed or open (macOS without Full Disk Access or
    // with it): it is there, so it is listed, without a size. It is never opened.
    let open = measure();
    let data = lock(&container, &measure).unwrap();
    assert_eq!(data, open);
    assert!(!data.complete);
    assert_eq!(data.places.len(), 8);
    let closed = place(&data, PlaceId::MacContainers);
    assert_eq!((closed.bytes, closed.entries), (None, None));

    // The other places are measured. Without the container the sum is whole, so that each
    // closed folder shows.
    fs::remove_dir_all(&container).unwrap();
    let support = w.path(&w.leftover(PlaceId::MacApplicationSupport, NOTES));
    let inner = support.join("inner");
    fs::create_dir(&inner).unwrap();
    fs::write(inner.join("data.bin"), vec![1u8; 4_000]).unwrap();
    let whole = measure();
    assert!(whole.complete);
    assert_eq!(whole.places.len(), 7);

    // The folder the place lies in is closed: not listed, and not passed over without a word.
    let data = lock(support.parent().unwrap(), &measure).unwrap();
    assert!(!data.complete);
    assert_eq!(data.places.len(), 6);

    // The application's own folder is closed: listed without a size.
    let data = lock(&support, &measure).unwrap();
    assert!(!data.complete);
    assert_eq!(data.places.len(), 7);
    let closed = place(&data, PlaceId::MacApplicationSupport);
    assert_eq!((closed.bytes, closed.entries), (None, None));

    // A closed folder deeper inside: the rest is counted and the sum is a lower bound.
    let data = lock(&inner, &measure).unwrap();
    assert!(!data.complete);
    let part = place(&data, PlaceId::MacApplicationSupport);
    let all = place(&whole, PlaceId::MacApplicationSupport);
    assert_eq!(part.bytes, all.bytes.map(|bytes| bytes - 4_000));
    assert_eq!(part.entries, all.entries.map(|entries| entries - 1));
    assert_eq!(measure(), whole);
}

/// Opening the container of an installed application can make macOS ask the user about access
/// to the data of other applications. Opening the details of an application must not do that:
/// the container is named from the listing of `~/Library/Containers` and never opened. The
/// leftover scan after an uninstall reads it, as before.
#[test]
fn a_container_is_named_and_never_opened_while_the_application_is_installed() {
    // The sample system of macOS: every application with a container says so, without a size.
    let w = world(FixtureBuilder::sample(Platform::Macos));
    let engine = w.engine();
    let (mut with, mut without) = (0, 0);
    for app in engine.inventory().unwrap().apps {
        let data = engine.measure_data(&app.key).unwrap();
        let mut containers = 0;
        for p in &data.places {
            if p.place == PlaceId::MacContainers {
                containers += 1;
                assert_eq!((p.bytes, p.entries), (None, None), "{p:?}");
                assert_eq!(
                    p.display_path,
                    format!("~/Library/Containers/{}", app.key.id)
                );
            } else {
                // Every other place is measured.
                assert!(p.bytes.unwrap() > 0 && p.entries.unwrap() > 0, "{p:?}");
            }
        }
        assert!(containers <= 1);
        assert_eq!(data.complete, containers == 0, "{:?}", app.key);
        with += containers;
        without += usize::from(data.supported && containers == 0 && !data.places.is_empty());
    }
    assert!(with >= 5, "{with} sample applications have a container");
    // One that keeps data and has no container gives a whole sum.
    assert!(without >= 1);

    // A marker a walk would count: a large file and a deep folder in the container.
    let w = world(two_mac_apps());
    let engine = w.engine();
    let before = engine.measure_data(&mac(NOTES)).unwrap();
    let container = w.path(&w.leftover(PlaceId::MacContainers, NOTES));
    fs::create_dir_all(container.join("Data/Library/deep")).unwrap();
    fs::write(
        container.join("Data/Library/deep/marker.bin"),
        vec![9u8; 123_456],
    )
    .unwrap();
    fs::write(container.join("marker.bin"), vec![9u8; 654_321]).unwrap();
    let data = engine.measure_data(&mac(NOTES)).unwrap();
    // Not a byte and not an entry of it is in any number.
    assert_eq!(data, before);
    assert!(!data.complete);
    assert_eq!(data.places.len(), 8);
    let named = place(&data, PlaceId::MacContainers);
    assert_eq!((named.bytes, named.entries), (None, None));
    assert_eq!(named.display_path, format!("~/Library/Containers/{NOTES}"));
    assert_eq!(data.places.iter().filter(|p| p.bytes.is_some()).count(), 7);

    // Whether it could be opened makes no difference: nobody tries.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let open = fs::metadata(&container).unwrap().permissions();
        fs::set_permissions(&container, fs::Permissions::from_mode(0o000)).unwrap();
        let closed = engine.measure_data(&mac(NOTES));
        fs::set_permissions(&container, open).unwrap();
        assert_eq!(closed.unwrap(), before);
    }

    // On purpose the scan differs: after the uninstall, which the user asked for, the
    // container is read, marker and all.
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let read = scan
        .candidates
        .iter()
        .find(|c| c.place == Some(PlaceId::MacContainers))
        .unwrap();
    let (bytes, entries) = size_of(read);
    assert!(bytes >= 123_456 + 654_321, "{bytes}");
    assert!(entries >= 5, "{entries}");
    assert!(read.selectable());
}

#[test]
fn an_application_that_is_not_listed_is_gone() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    // Never there, there under another kind of installation, and there for another scope.
    assert_eq!(engine.measure_data(&mac("com.example.nobody")), Err(GONE));
    assert_eq!(
        engine.measure_data(&key(InstallSource::Flatpak, NOTES)),
        Err(GONE)
    );
    // Uninstalled a moment ago: its folders are still there, and they are leftovers now.
    // Only the scan, with its proof, speaks about them.
    let removal = removed(&engine, &mac(NOTES));
    assert!(w.exists(&w.leftover(PlaceId::MacCaches, NOTES)));
    assert_eq!(engine.measure_data(&mac(NOTES)), Err(GONE));
    assert_eq!(engine.scan_leftovers(&removal).unwrap().candidates.len(), 8);
    // And the other way round: the scan refuses what the measurement takes.
    assert!(engine.measure_data(&mac(PAINT)).is_ok());
}

#[test]
fn what_is_never_offered_is_not_measured() {
    let builder = FixtureBuilder::new(Platform::Macos)
        .app(mac_app(NOTES, "Notes").blocked(BlockReason::SelfOrRuntime))
        .app(mac_app(PAINT, "Paint").blocked(BlockReason::SecurityProduct))
        .app(mac_app("com.example.kernel", "Kernel").blocked(BlockReason::SystemComponent))
        // SpiderCleaner under its own names, also when an adapter forgot to say so.
        .app(mac_app("io.spidercleaner.desktop", "Anything"))
        .app(mac_app("io.spidercleaner.desktop.dev", "Anything else"))
        .app(mac_app("com.example.cleaner", "SpiderCleaner"))
        // Running now, or of a source that is not uninstalled here: still its data.
        .app(mac_app("com.example.player", "Player").blocked(BlockReason::Running));
    let w = world(builder);
    let engine = w.engine();
    for id in [
        NOTES,
        PAINT,
        "com.example.kernel",
        "io.spidercleaner.desktop",
        "io.spidercleaner.desktop.dev",
        "com.example.cleaner",
    ] {
        assert_eq!(engine.measure_data(&mac(id)).unwrap(), UNSUPPORTED, "{id}");
    }
    let player = engine.measure_data(&mac("com.example.player")).unwrap();
    assert!(player.supported);
    assert_eq!(player.places.len(), 8);
}

#[test]
fn the_engines_own_folder_is_nobodys_data() {
    // The engine's folder under the exact name of an application, in a place of the table.
    let w = world(two_mac_apps());
    let support = w.leftover(PlaceId::MacApplicationSupport, NOTES);
    let engine =
        Engine::open(EngineConfig::new(support), w.adapter(), permit(), w.ports()).unwrap();
    let data = engine.measure_data(&mac(NOTES)).unwrap();
    assert_eq!(data.places.len(), 7);
    assert!(
        data.places
            .iter()
            .all(|p| p.place != PlaceId::MacApplicationSupport)
    );

    // The engine's folder inside such a folder: the folder around it is left out as well.
    let w = world(two_mac_apps());
    let inside = w
        .leftover(PlaceId::MacCaches, NOTES)
        .join("engine")
        .unwrap();
    let engine = Engine::open(EngineConfig::new(inside), w.adapter(), permit(), w.ports()).unwrap();
    let data = engine.measure_data(&mac(NOTES)).unwrap();
    assert_eq!(data.places.len(), 7);
    assert!(data.places.iter().all(|p| p.place != PlaceId::MacCaches));
    // Paint has nothing to do with it.
    assert_eq!(engine.measure_data(&mac(PAINT)).unwrap().places.len(), 8);
}

/// What `tree` tells of one object.
type Object = (String, u64, Option<std::time::SystemTime>, Vec<u8>);
type Tree = BTreeMap<String, Object>;

/// Every object below a folder: what it is, how long, when changed, and what a file holds.
fn tree(dir: &Path) -> Tree {
    fn walk(top: &Path, dir: &Path, out: &mut Tree) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let name = path
                .strip_prefix(top)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let kind = format!("{:?}", meta.file_type());
            let content = if meta.is_file() {
                fs::read(&path).unwrap()
            } else {
                Vec::new()
            };
            out.insert(name, (kind, meta.len(), meta.modified().ok(), content));
            if meta.is_dir() {
                walk(top, &path, out);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

#[test]
fn measuring_writes_nothing_and_keeps_nothing() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    // Something in the recovery folder, the journal and the index, to see it stay as it is.
    clean(&engine, &mac(PAINT));
    // A new engine: it has made no scan yet.
    drop(engine);
    let engine = w.engine();
    let read = |engine: &Engine| {
        (
            engine.history(100).unwrap(),
            engine.recovery_items().unwrap(),
            engine.recovery_index().unwrap(),
            engine.removed_apps().unwrap(),
        )
    };
    let told_before = read(&engine);
    let before = tree(w.tmp.path());
    assert!(before.keys().any(|name| name.contains("journal")));
    assert!(before.keys().any(|name| name.ends_with("spidercleaner.db")));

    let data = engine.measure_data(&mac(NOTES)).unwrap();
    assert_eq!(data.places.len(), 8);
    assert_eq!(engine.measure_data(&mac(NOTES)).unwrap(), data);
    assert_eq!(engine.measure_data(&mac(PAINT)), Err(GONE));

    // Not a byte and not a time differs: sandbox, recovery folder, journal, database, lock.
    assert_eq!(tree(w.tmp.path()), before);
    assert_eq!(read(&engine), told_before);
    w.outside_is_untouched();
    index_matches_journal(&engine);

    // No scan came into being: there is nothing a cleanup could be planned from.
    for id in 0..2000u128 {
        assert_eq!(
            engine.plan_cleanup(ScanId::from_u128(id), &[]),
            Err(EngineError::UnknownScan)
        );
    }
    // And a second engine opened afterwards finds nothing to settle.
    drop(engine);
    let again = w.engine();
    let startup = again.startup();
    assert!(startup.interrupted_jobs.is_empty() && startup.changed.is_empty());
    assert!(!startup.index_rebuilt && !startup.read_only);
}

/// What a scan and its cleanup come to, without what differs from one sandbox to the next.
fn outcome(w: &World, engine: &Engine, app: &AppKey) -> Vec<String> {
    let removal = removed(engine, app);
    let scan = engine.scan_leftovers(&removal).unwrap();
    let mut lines: Vec<String> = scan
        .candidates
        .iter()
        .map(|c| {
            format!(
                "{} {:?} {:?} {:?} {:?} {:?} {:?} {} {} {:?}",
                c.path,
                c.place,
                c.kind,
                c.category,
                c.class,
                c.evidence,
                c.blocked,
                c.selectable(),
                c.preselected(),
                c.fingerprint.as_ref().map(|_| size_of(c)),
            )
        })
        .collect();
    lines.push(format!("unreadable {:?}", scan.unreadable));
    let chosen: Vec<_> = selectable(&scan).iter().map(|c| c.id).collect();
    lines.push(format!("actions {}", chosen.len()));
    match engine.plan_cleanup(scan.id, &chosen) {
        Ok(plan) => {
            let done = apply(engine, &plan);
            lines.push(format!(
                "{:?} done {} bytes {} attention {}",
                done.outcome,
                done.done,
                done.bytes,
                done.needs_attention.len()
            ));
        }
        Err(e) => lines.push(format!("no plan: {e:?}")),
    }
    lines.push(format!("items {}", engine.recovery_items().unwrap().len()));
    lines.push(format!("history {}", engine.history(100).unwrap().len()));
    for place in PlaceId::ALL {
        if is_mac_place(place) {
            lines.push(format!("{place:?} {}", w.exists(&w.leftover(place, NOTES))));
        }
    }
    lines
}

#[test]
fn the_scan_and_the_cleanup_are_the_same_after_a_measurement() {
    // A system with an identifier that starts with another one, a link and a wrong kind.
    let builder = || {
        two_mac_apps().app(
            AppSpec::new(
                InstallSource::AppBundle,
                "com.example.notes.helper",
                "Helper",
            )
            .leftover(PlaceId::MacCaches),
        )
    };
    let odd = |w: &World| {
        let library = w.dir().join("home/Library");
        let logs = library.join("Logs").join(NOTES);
        fs::remove_dir_all(&logs).unwrap();
        symlink(w.outside(), &logs).unwrap();
    };
    let plain = world(builder());
    odd(&plain);
    let measured = world(builder());
    odd(&measured);

    let engine = measured.engine();
    for _ in 0..3 {
        for id in [NOTES, PAINT, "com.example.notes.helper"] {
            engine.measure_data(&mac(id)).unwrap();
        }
    }
    let with = outcome(&measured, &engine, &mac(NOTES));
    let without = outcome(&plain, &plain.engine(), &mac(NOTES));
    assert_eq!(with, without);
    // The helper is installed: the scan lets nothing of Notes be chosen. The measurement
    // changed nothing about that.
    assert!(with.iter().any(|line| line == "actions 0"), "{with:?}");

    // Without the helper everything can be chosen, measured or not.
    let plain = world(two_mac_apps());
    let measured = world(two_mac_apps());
    let engine = measured.engine();
    engine.measure_data(&mac(NOTES)).unwrap();
    let with = outcome(&measured, &engine, &mac(NOTES));
    assert_eq!(with, outcome(&plain, &plain.engine(), &mac(NOTES)));
    assert!(with.iter().any(|line| line == "actions 8"), "{with:?}");
}
