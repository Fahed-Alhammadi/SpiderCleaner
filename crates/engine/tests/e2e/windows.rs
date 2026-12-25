//! The leftover rules of Windows, on a made-up Windows in a test folder: the install folder
//! that stayed behind, folders named like the application, and a folder for all users.

use crate::common::*;
use spidercleaner_core::exact_id::OutsideReason;
use spidercleaner_core::{
    AppId, AppKey, Classification, Contradiction, InstallSource, JobOutcome, PlaceId, Platform,
    Scope,
};
use spidercleaner_engine::EngineError;
use spidercleaner_platform::{AppSpec, FixtureBuilder};

const NOTES_KEY: &str = "LumavaneNotes";
const NOTES_NAME: &str = "Lumavane Notes";
const NOTES_DIR: &str = "home/AppData/Local/Programs/Lumavane Notes";

fn entry(id: &str) -> AppKey {
    key(InstallSource::UninstallEntry, id)
}

fn notes_app() -> AppSpec {
    AppSpec::new(InstallSource::UninstallEntry, NOTES_KEY, NOTES_NAME)
        .version("4.2.1")
        .publisher("Lumavane Labs")
        .standard_leftovers()
}

fn windows_with_notes() -> FixtureBuilder {
    FixtureBuilder::new(Platform::Windows)
        .app(notes_app())
        .app(
            AppSpec::new(
                InstallSource::UninstallEntry,
                "QuillmoorWriter",
                "Quillmoor Writer",
            )
            .publisher("Quillmoor")
            .standard_leftovers(),
        )
        // A folder of the publisher that more than one program uses.
        .shared_folder("AppData/Roaming/Lumavane Labs", &[("licence.json", 900)])
}

#[test]
fn the_whole_flow_on_windows() {
    let w = world(windows_with_notes());
    let engine = w.engine();
    let notes = entry(NOTES_KEY);
    // Installed: the program files are in the folder.
    assert!(w.exists(&rel(&format!("{NOTES_DIR}/Lumavane Notes.exe"))));

    let removal = removed(&engine, &notes);
    // The made-up uninstaller took its program files and left the folder with what was in it.
    assert!(!w.exists(&rel(&format!("{NOTES_DIR}/Lumavane Notes.exe"))));
    assert!(w.exists(&rel(NOTES_DIR)));
    assert!(engine.remains_outside(&removal).unwrap().is_empty());

    let scan = engine.scan_leftovers(&removal).unwrap();
    assert!(scan.unreadable.is_empty());
    let found: Vec<(String, Option<PlaceId>, Classification, bool)> = scan
        .candidates
        .iter()
        .map(|c| (c.path.to_string(), c.place, c.class, c.selectable()))
        .collect();
    assert_eq!(
        found,
        [
            // Named like the application or its publisher: shown, never to be chosen.
            (
                "home/AppData/Local/Lumavane Notes".to_owned(),
                Some(PlaceId::WinLocalAppData),
                Classification::Uncertain,
                false
            ),
            // The recorded install folder: the one thing that may be chosen.
            (
                NOTES_DIR.to_owned(),
                Some(PlaceId::WinInstallFolder),
                Classification::VerifiedAppData,
                true
            ),
            (
                "home/AppData/Roaming/Lumavane Labs".to_owned(),
                Some(PlaceId::WinRoamingAppData),
                Classification::Uncertain,
                false
            ),
            (
                "home/AppData/Roaming/Lumavane Notes".to_owned(),
                Some(PlaceId::WinRoamingAppData),
                Classification::Uncertain,
                false
            ),
        ]
    );
    // Nothing on Windows is chosen for the user.
    assert!(scan.candidates.iter().all(|c| !c.preselected()));

    // A folder that is only named like the application cannot be planned.
    for candidate in scan.candidates.iter().filter(|c| !c.selectable()) {
        assert_eq!(
            engine.plan_cleanup(scan.id, &[candidate.id]),
            Err(EngineError::NotSelectable)
        );
    }

    // Moved into the recovery folder, restored, moved again, purged.
    let before = w
        .fixture
        .root()
        .fingerprint(&rel(NOTES_DIR), Default::default());
    let before = before.unwrap();
    let done = apply(&engine, &plan_all(&engine, &scan));
    assert_eq!(done.outcome, JobOutcome::Completed);
    assert_eq!(done.done, 1);
    assert!(!w.exists(&rel(NOTES_DIR)));
    // The folder all programs of the user share is still there, and so is the other program.
    assert!(w.exists(&rel("home/AppData/Local/Programs")));
    assert!(w.exists(&rel(
        "home/AppData/Local/Programs/Quillmoor Writer/Quillmoor Writer.exe"
    )));
    assert!(w.exists(&rel("home/AppData/Roaming/Lumavane Notes")));
    let items = item_ids(&engine);
    assert_eq!(items.len(), 1);

    let restored = apply(&engine, &engine.plan_restore(&items).unwrap());
    assert_eq!(restored.outcome, JobOutcome::Completed);
    let after = w
        .fixture
        .root()
        .fingerprint(&rel(NOTES_DIR), Default::default());
    assert_eq!(after.unwrap(), before);
    assert!(engine.recovery_items().unwrap().is_empty());

    let scan = engine.scan_leftovers(&removal).unwrap();
    let done = apply(&engine, &plan_all(&engine, &scan));
    assert_eq!(done.done, 1);
    let items = item_ids(&engine);
    let purged = apply(&engine, &engine.plan_purge(&items).unwrap());
    assert_eq!(purged.outcome, JobOutcome::Completed);
    assert!(engine.recovery_items().unwrap().is_empty());
    assert!(!w.exists(&rel(NOTES_DIR)));
    w.outside_is_untouched();
}

#[test]
fn an_installed_entry_whose_key_starts_with_the_removed_one_protects_the_folder() {
    let builder = FixtureBuilder::new(Platform::Windows).app(notes_app()).app(
        AppSpec::new(
            InstallSource::UninstallEntry,
            "LumavaneNotesHelper",
            "Lumavane Notes Helper",
        )
        .publisher("Lumavane Labs"),
    );
    let w = world(builder);
    let engine = w.engine();
    let removal = removed(&engine, &entry(NOTES_KEY));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let folder = scan
        .candidates
        .iter()
        .find(|c| c.place == Some(PlaceId::WinInstallFolder))
        .expect("the install folder is shown");
    assert_eq!(folder.class, Classification::Protected);
    assert!(
        folder
            .evidence
            .contradictions
            .contains(&Contradiction::OtherOwner)
    );
    assert!(selectable(&scan).is_empty());
    assert_eq!(
        engine.plan_cleanup(scan.id, &[folder.id]),
        Err(EngineError::NotSelectable)
    );
    assert!(w.exists(&rel(NOTES_DIR)));
}

#[test]
fn a_program_that_comes_back_before_the_move_keeps_its_folder() {
    let w = world(windows_with_notes());
    let engine = w.engine();
    let removal = removed(&engine, &entry(NOTES_KEY));
    let scan = engine.scan_leftovers(&removal).unwrap();
    let plan = plan_all(&engine, &scan);
    // The same program is installed again between the review and the move. The made-up
    // registry is the folder `fixture/apps`: a record put there is an installed program.
    let apps = w.dir().join("fixture/apps");
    let other = std::fs::read_to_string(apps.join("0002.json")).unwrap();
    let back = other
        .replace("QuillmoorWriter", NOTES_KEY)
        .replace("Quillmoor Writer", NOTES_NAME);
    std::fs::write(apps.join("0009.json"), back).unwrap();
    let summary = engine.apply(plan.body().id, plan.digest(), &no_cancel());
    // Refused as a whole, or run with nothing done: either way nothing moved.
    if let Ok(summary) = summary {
        assert_eq!(summary.done, 0, "{summary:?}");
    }
    assert!(w.exists(&rel(NOTES_DIR)));
    assert!(engine.recovery_items().unwrap().is_empty());
}

#[test]
fn a_folder_for_all_users_is_only_named() {
    let machine = AppKey {
        source: InstallSource::Msi,
        scope: Scope::Machine,
        id: AppId::new("{C40A7F19-3B6E-4E85-B2D7-6F1E9A0D5C32}").unwrap(),
    };
    let builder = FixtureBuilder::new(Platform::Windows).app(
        AppSpec::new(machine.source, machine.id.as_str(), "Havenreef Sync")
            .scope(Scope::Machine)
            .publisher("Havenreef")
            .standard_leftovers(),
    );
    let w = world(builder);
    let engine = w.engine();
    let removal = removed(&engine, &machine);
    assert!(w.exists(&rel("Program Files/Havenreef Sync")));

    let outside = engine.remains_outside(&removal).unwrap();
    assert_eq!(outside.len(), 1);
    assert_eq!(outside[0].reason, OutsideReason::NeedsAdministrator);
    assert!(outside[0].display_path.ends_with("Havenreef Sync"));

    // Nothing of it can be chosen: the scan offers no install folder at all.
    let scan = engine.scan_leftovers(&removal).unwrap();
    assert!(
        scan.candidates
            .iter()
            .all(|c| c.place != Some(PlaceId::WinInstallFolder))
    );
    assert!(selectable(&scan).is_empty());
    assert!(w.exists(&rel("Program Files/Havenreef Sync")));
}

#[test]
fn without_the_record_of_this_run_nothing_can_be_chosen() {
    // The record lives in the adapter that ran the uninstall. A second engine on the same
    // folders has none, whatever proof it is handed.
    let w = world(windows_with_notes());
    let engine = w.engine();
    let removal = removed(&engine, &entry(NOTES_KEY));
    drop(engine);
    let later = w.engine();
    let scan = later.scan_leftovers(&removal).unwrap();
    assert!(selectable(&scan).is_empty());
    assert!(
        scan.candidates
            .iter()
            .all(|c| c.place != Some(PlaceId::WinInstallFolder))
    );
    assert!(later.remains_outside(&removal).unwrap().is_empty());
    assert!(w.exists(&rel(NOTES_DIR)));
}
