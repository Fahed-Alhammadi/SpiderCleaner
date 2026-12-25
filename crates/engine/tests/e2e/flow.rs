//! The whole flow, on both place tables.

use crate::common::*;
use spidercleaner_core::{
    Category, Classification, InstallSource, JobOutcome, JobState, NativeOutcome, PlaceId, Platform,
};
use spidercleaner_engine::{ActionKind, ActionOutcome, EntryState, JobKind};
use spidercleaner_platform::{AppSpec, FixtureBuilder};

#[test]
fn the_whole_flow_on_macos() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    assert!(!engine.startup().read_only);
    let notes = mac(NOTES);
    let paint = mac(PAINT);

    let before = engine.inventory().unwrap();
    assert!(before.complete);
    assert!(before.find(&notes).is_some() && before.find(&paint).is_some());

    // Uninstall with the system's own method, then ask the system again.
    let summary = uninstall(&engine, &notes);
    assert_eq!(summary.outcome, JobOutcome::Completed);
    assert_eq!(summary.native, Some(NativeOutcome::Succeeded));
    assert_eq!(summary.reason, None);
    let removal = summary.removal.unwrap();
    assert_eq!(removal.key(), &notes);
    let after = engine.inventory().unwrap();
    assert!(after.find(&notes).is_none() && after.find(&paint).is_some());

    // What is left: one candidate per place of the table, all owned by the exact name.
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(scan.app, notes);
    assert_eq!(scan.candidates.len(), 8);
    for candidate in &scan.candidates {
        assert!(candidate.selectable(), "{}", candidate.path);
        assert_eq!(candidate.path, w.leftover(candidate.place.unwrap(), NOTES));
        let transient = matches!(candidate.category, Category::Cache | Category::Logs);
        assert_eq!(
            candidate.class,
            if transient {
                Classification::VerifiedTransient
            } else {
                Classification::VerifiedAppData
            }
        );
    }

    // The user approves all of it. Everything is moved, nothing is deleted.
    let plan = plan_all(&engine, &scan);
    let done = apply(&engine, &plan);
    assert_eq!(done.outcome, JobOutcome::Completed);
    assert_eq!(done.done, 8);
    assert!(done.bytes > 0);
    assert!(done.needs_attention.is_empty());
    assert!(
        done.actions
            .iter()
            .all(|a| a.action == ActionKind::Quarantine && a.result == ActionOutcome::Done)
    );
    for candidate in &scan.candidates {
        assert!(
            !w.exists(&candidate.path),
            "{} is still there",
            candidate.path
        );
    }
    let items = engine.recovery_items().unwrap();
    assert_eq!(items.len(), 8);
    assert!(items.iter().all(|i| i.state == EntryState::Committed));
    assert!(
        items
            .iter()
            .all(|i| i.app == notes && i.plan == plan.body().id)
    );
    assert_eq!(w.item_folders().len(), 8);
    index_matches_journal(&engine);

    // The other application and its leftovers were not touched.
    for place in PlaceId::ALL {
        if is_mac_place(place) {
            assert!(w.exists(&w.leftover(place, PAINT)));
        }
    }
    w.outside_is_untouched();

    // The history: the cleanup, then the uninstall.
    let history = engine.history(10).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].job.kind, JobKind::Cleanup);
    assert_eq!(history[0].job.id, done.job);
    assert_eq!(history[0].job.state, JobState::Finished);
    assert_eq!(history[0].job.outcome, Some(JobOutcome::Completed));
    assert_eq!(history[0].actions.len(), 8);
    assert_eq!(history[1].job.kind, JobKind::Uninstall);
    assert_eq!(history[1].actions.len(), 1);
    assert_eq!(history[1].actions[0].1.action, ActionKind::NativeUninstall);
    let removed = engine.removed_apps().unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(
        (&removed[0].app, removed[0].name.as_str()),
        (&notes, "Notes")
    );
    assert_eq!(removed[0].version.as_deref(), Some("1.0"));

    // A second engine opened later finds everything settled.
    drop(engine);
    let again = w.engine();
    let startup = again.startup();
    assert!(startup.interrupted_jobs.is_empty() && startup.changed.is_empty());
    assert!(!startup.index_rebuilt);
    assert_eq!(again.recovery_items().unwrap().len(), 8);
}

#[test]
fn the_whole_flow_on_linux_with_a_flatpak() {
    const SKETCH: &str = "org.example.Sketch";
    let builder = FixtureBuilder::new(Platform::Linux)
        .app(
            AppSpec::new(InstallSource::Flatpak, SKETCH, "Sketch")
                .version("3.2")
                .standard_leftovers(),
        )
        // A package of the system with a folder under the same name form: not in the table.
        .app(
            AppSpec::new(InstallSource::Deb, "org.example.tool", "Tool")
                .leftover(PlaceId::FlatpakAppData),
        );
    let w = world(builder);
    let engine = w.engine();
    let sketch = key(InstallSource::Flatpak, SKETCH);

    let removal = removed(&engine, &sketch);
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(scan.candidates.len(), 1);
    let only = &scan.candidates[0];
    assert_eq!(only.place, Some(PlaceId::FlatpakAppData));
    assert_eq!(only.class, Classification::VerifiedAppData);
    assert!(only.selectable());
    // Data is never chosen for the user.
    assert!(!only.preselected());

    let done = apply(&engine, &plan_all(&engine, &scan));
    assert_eq!(done.outcome, JobOutcome::Completed);
    assert!(!w.exists(&w.leftover(PlaceId::FlatpakAppData, SKETCH)));
    assert_eq!(engine.recovery_items().unwrap().len(), 1);

    // The system package: the Flatpak place is not made for its install source, so its
    // folder is shown and can never be chosen.
    let tool = key(InstallSource::Deb, "org.example.tool");
    let removal = removed(&engine, &tool);
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert_eq!(scan.candidates.len(), 1);
    assert_eq!(scan.candidates[0].class, Classification::Unknown);
    assert!(!scan.candidates[0].selectable());
    assert_eq!(
        engine.plan_cleanup(scan.id, &[scan.candidates[0].id]),
        Err(spidercleaner_engine::EngineError::NotSelectable)
    );
    assert!(w.exists(&w.leftover(PlaceId::FlatpakAppData, "org.example.tool")));
    w.outside_is_untouched();
}

#[test]
fn only_caches_are_preselected() {
    let w = world(two_mac_apps());
    let engine = w.engine();
    let removal = removed(&engine, &mac(NOTES));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let mut preselected: Vec<PlaceId> = scan
        .candidates
        .iter()
        .filter(|c| c.preselected())
        .map(|c| c.place.unwrap())
        .collect();
    preselected.sort_by_key(|p| format!("{p:?}"));
    assert_eq!(preselected, [PlaceId::MacCaches, PlaceId::MacHttpStorages]);
    for candidate in &scan.candidates {
        assert_eq!(
            candidate.preselected(),
            candidate.category == Category::Cache,
            "{}",
            candidate.path
        );
    }
    // Logs, settings and data can be chosen by the user, but are never chosen for the user.
    for category in [Category::Logs, Category::Settings, Category::Data] {
        assert!(
            scan.candidates
                .iter()
                .any(|c| c.category == category && c.selectable() && !c.preselected())
        );
    }
}

#[test]
fn a_windows_fixture_lists_and_uninstalls_but_has_no_place_to_scan() {
    let builder = FixtureBuilder::new(Platform::Windows).app(AppSpec::new(
        InstallSource::UninstallEntry,
        "Example.Editor",
        "Editor",
    ));
    let w = world(builder);
    let engine = w.engine();
    let editor = key(InstallSource::UninstallEntry, "Example.Editor");
    assert!(engine.inventory().unwrap().find(&editor).is_some());
    let removal = removed(&engine, &editor);
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert!(scan.candidates.is_empty());
    // A plan needs at least one action.
    assert_eq!(
        engine.plan_cleanup(scan.id, &[]),
        Err(spidercleaner_engine::EngineError::Plan(
            spidercleaner_core::PlanError::Empty
        ))
    );
}

/// A place that is there and cannot be read is named by the scan. It is never taken for empty.
// Closing a folder with mode bits is a Unix thing.
#[cfg(unix)]
#[test]
fn a_place_that_cannot_be_read_is_reported_and_not_called_clean() {
    use std::os::unix::fs::PermissionsExt;
    let w = world(two_mac_apps());
    let engine = w.engine();
    let notes = mac(NOTES);
    let removal = removed(&engine, &notes);
    // Every place readable: nothing is reported.
    let whole = engine.scan_leftovers(&removal).unwrap();
    assert!(whole.unreadable.is_empty());
    assert_eq!(whole.candidates.len(), 8);

    let containers = w
        .path(&w.leftover(PlaceId::MacContainers, NOTES))
        .parent()
        .unwrap()
        .to_path_buf();
    let before = std::fs::metadata(&containers).unwrap().permissions();
    std::fs::set_permissions(&containers, std::fs::Permissions::from_mode(0o000)).unwrap();
    let locked = std::fs::read_dir(&containers).is_err();
    let scan = engine.scan_leftovers(&removal);
    std::fs::set_permissions(&containers, before).unwrap();
    if !locked {
        // A test that runs as root can read every folder.
        println!("not checked: this user can read a folder without permissions");
        return;
    }
    let scan = scan.unwrap();
    assert_eq!(scan.unreadable, [PlaceId::MacContainers]);
    // The other places were read as before, and nothing of the closed one is offered.
    assert_eq!(scan.candidates.len(), 7);
    assert!(
        scan.candidates
            .iter()
            .all(|c| c.place != Some(PlaceId::MacContainers))
    );
}
