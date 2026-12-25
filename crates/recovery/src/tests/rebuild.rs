//! The list of items without the journal: from the manifests alone.

use super::*;
use crate::ManifestIndex;

/// Items 1 and 2 committed, 3 restored, 4 purged.
fn four_items(sb: &Sb) -> Recovery {
    let paths: Vec<String> = (1..=4)
        .map(|n| format!("home/Library/Caches/app{n}"))
        .collect();
    let mut rec = sb.open();
    for (n, path) in (1..=4).zip(&paths) {
        if n % 2 == 0 {
            sb.file(path, b"file");
        } else {
            sb.tree(path);
        }
        committed(rec.quarantine(&sb.permit, &sb.request(n, path)));
    }
    done(rec.restore(&sb.permit, item(3), job(1)));
    done(purge(&mut rec, sb, 4, 1));
    rec
}

#[test]
fn the_manifests_alone_give_the_same_list_as_the_journal() {
    let sb = sandbox();
    let rec = four_items(&sb);
    let from_journal = rec.items().unwrap();
    assert_eq!(from_journal.len(), 2);
    let index = rec.items_from_manifests().unwrap();
    assert_eq!(index.items, from_journal);
    assert!(index.unreadable.is_empty());
}

#[test]
fn a_lost_journal_is_rebuilt_from_the_manifests() {
    let sb = sandbox();
    let rec = four_items(&sb);
    let known = rec.items().unwrap();
    drop(rec);
    fs::remove_file(sb.journal()).unwrap();

    // The journal knows nothing now. Nothing is touched because of that.
    let mut rec = sb.open();
    assert!(rec.items().unwrap().is_empty());
    let report = rec.reconcile(&sb.permit).unwrap();
    assert!(report.changed.is_empty());
    assert_eq!(report.orphans, [item(1).to_string(), item(2).to_string()]);
    assert_eq!(
        rec.restore(&sb.permit, item(1), job(1)),
        Err(RecoveryError::UnknownItem)
    );
    // The manifests still say what is there.
    let index = rec.items_from_manifests().unwrap();
    assert_eq!(index.items, known);

    // Each one is taken into a new journal, and can then be restored as before.
    for found in &index.items {
        assert_eq!(&rec.adopt_orphan(&sb.permit, found.item).unwrap(), found);
    }
    assert_eq!(rec.items().unwrap(), known);
    assert_eq!(
        rec.adopt_orphan(&sb.permit, item(1)),
        Err(RecoveryError::WrongState {
            state: EntryState::Committed
        })
    );
    assert!(rec.reconcile(&sb.permit).unwrap().orphans.is_empty());
    drop(rec);
    let mut rec = sb.open();
    assert_eq!(rec.items().unwrap(), known);
    assert_eq!(
        done(rec.restore(&sb.permit, item(1), job(2))).state,
        EntryState::Restored
    );
    assert_eq!(
        done(rec.restore(&sb.permit, item(2), job(2))).state,
        EntryState::Restored
    );
    assert!(sb.path("home/Library/Caches/app1/sub/deeper").is_dir());
    assert_eq!(
        fs::read(sb.path("home/Library/Caches/app2")).unwrap(),
        b"file"
    );
    sb.outside_is_untouched();
}

#[test]
fn a_manifest_that_cannot_be_trusted_is_not_used() {
    let sb = sandbox();
    let mut rec = four_items(&sb);
    let items = sb.path(REC).join("items");
    let manifest_1 = fs::read(sb.path(&sb.item_dir(1)).join("manifest.json")).unwrap();

    // A folder that holds the manifest of another item.
    let copy = item(50).to_string();
    fs::create_dir(items.join(&copy)).unwrap();
    fs::write(items.join(&copy).join("manifest.json"), &manifest_1).unwrap();
    fs::write(items.join(&copy).join("object"), b"bait").unwrap();
    // Not JSON, no manifest, a manifest that is a link, a name that is no item ID, a file.
    for (n, content) in [(51_u128, Some(&b"{ not json"[..])), (52, None)] {
        let dir = items.join(item(n).to_string());
        fs::create_dir(&dir).unwrap();
        if let Some(content) = content {
            fs::write(dir.join("manifest.json"), content).unwrap();
        }
        fs::write(dir.join("object"), b"bait").unwrap();
    }
    let linked = items.join(item(53).to_string());
    fs::create_dir(&linked).unwrap();
    symlink(
        sb.path(&sb.item_dir(1)).join("manifest.json"),
        linked.join("manifest.json"),
    )
    .unwrap();
    fs::create_dir(items.join("notes")).unwrap();
    fs::write(items.join(item(54).to_string()), b"a file").unwrap();
    // A manifest of a later version.
    let later = items.join(item(55).to_string());
    fs::create_dir(&later).unwrap();
    let text = String::from_utf8(manifest_1.clone()).unwrap();
    let text = text
        .replace(r#""v":1"#, r#""v":2"#)
        .replace(&item(1).to_string(), &item(55).to_string());
    fs::write(later.join("manifest.json"), text).unwrap();

    let index: ManifestIndex = rec.items_from_manifests().unwrap();
    assert_eq!(index.items, rec.items().unwrap());
    let mut unreadable: Vec<String> = [50, 51, 52, 53, 54, 55]
        .iter()
        .map(|n| item(*n).to_string())
        .collect();
    unreadable.push("notes".to_owned());
    assert_eq!(index.unreadable, unreadable);
    for n in [50, 51, 52, 53, 54, 55] {
        assert_eq!(
            rec.adopt_orphan(&sb.permit, item(n)),
            Err(RecoveryError::UnknownItem),
            "{n}"
        );
    }
    assert_eq!(
        rec.adopt_orphan(&sb.permit, item(99)),
        Err(RecoveryError::UnknownItem)
    );
    assert_eq!(sb.journal_lines().len(), 16);
}

#[test]
fn an_object_that_is_not_what_its_manifest_says_is_not_offered_as_whole() {
    let sb = sandbox();
    let rec = four_items(&sb);
    drop(rec);
    fs::remove_file(sb.journal()).unwrap();
    // Item 1: something was put into it. Item 2: swapped for another file.
    fs::write(sb.path(&sb.object(1)).join("planted.txt"), b"p").unwrap();
    // The other file exists before the old one goes, so it cannot get the same inode number.
    sb.file("home/another", b"another file");
    fs::remove_file(sb.path(&sb.object(2))).unwrap();
    fs::rename(sb.path("home/another"), sb.path(&sb.object(2))).unwrap();
    // A folder that only holds a manifest: its object went back or was deleted.
    let empty = sb.path(REC).join("items").join(item(60).to_string());
    fs::create_dir(&empty).unwrap();
    let manifest = fs::read_to_string(sb.path(&sb.item_dir(1)).join("manifest.json")).unwrap();
    fs::write(
        empty.join("manifest.json"),
        manifest.replace(&item(1).to_string(), &item(60).to_string()),
    )
    .unwrap();

    let mut rec = sb.open();
    let index = rec.items_from_manifests().unwrap();
    let states: Vec<(ItemId, EntryState)> = index.items.iter().map(|i| (i.item, i.state)).collect();
    // The top folder of item 1 is still the same object: only a full comparison finds the
    // change, and taking it into the journal makes that comparison.
    assert_eq!(
        states,
        [
            (item(1), EntryState::Committed),
            (item(2), EntryState::NeedsAttention)
        ]
    );
    assert!(index.unreadable.is_empty());
    for n in [1, 2, 60] {
        assert_eq!(
            rec.adopt_orphan(&sb.permit, item(n)),
            Err(RecoveryError::UnknownItem),
            "{n}"
        );
    }
    assert!(sb.journal_lines().is_empty());
    fs::remove_file(sb.path(&sb.object(1)).join("planted.txt")).unwrap();
    assert_eq!(
        rec.adopt_orphan(&sb.permit, item(1)).unwrap().state,
        EntryState::Committed
    );
    assert_eq!(sb.journal_states(), ["intended", "moved", "committed"]);
}
