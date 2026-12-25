//! The journal as a file: its exact form, torn writes, and damage.

use super::*;
use crate::journal::{self, Actor, Detail, Record};
use sha2::{Digest, Sha256};
use std::io::Write;

/// A recovery folder with one committed file (three journal lines), closed again.
fn three_lines(sb: &Sb) -> Vec<String> {
    sb.file(FILE_OBJ, b"x");
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    let lines = sb.journal_lines();
    assert_eq!(lines.len(), 3);
    lines
}

fn write_journal(sb: &Sb, lines: &[String], tail: &str) {
    let mut text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    text.push_str(tail);
    fs::write(sb.journal(), text).unwrap();
}

fn append_raw(sb: &Sb, bytes: &[u8]) {
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(sb.journal())
        .unwrap();
    file.write_all(bytes).unwrap();
}

/// A whole, well-formed line for a record that the tests make up.
fn line(seq: u64, n: u128, state: EntryState) -> String {
    let record = Record {
        v: 1,
        seq,
        at_ms: 5,
        item: item(n),
        job: Some(job(7)),
        state,
        by: Actor::Job,
        detail: Detail::default(),
    };
    let bytes = journal::encode(&record).unwrap();
    String::from_utf8(bytes).unwrap().trim_end().to_owned()
}

#[test]
fn a_line_is_json_a_tab_the_sum_and_a_line_feed() {
    let sb = sandbox();
    let lines = three_lines(&sb);
    let raw = fs::read(sb.journal()).unwrap();
    assert_eq!(raw.last(), Some(&b'\n'));
    for (index, line) in lines.iter().enumerate() {
        let (json, sum) = line.split_once('\t').unwrap();
        assert_eq!(sum, journal::hex(&Sha256::digest(json.as_bytes())));
        assert_eq!(sum.len(), 64);
        let value: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(value["v"], 1);
        assert_eq!(value["seq"], index as u64 + 1);
        assert_eq!(value["item"], "00000000000000000000000000000001");
        assert_eq!(value["job"], "00000000000000000000000000000007");
        assert_eq!(value["by"], "job");
    }
    // The fields come in a fixed order.
    assert!(lines[1].starts_with(
        r#"{"v":1,"seq":2,"atMs":1002,"item":"00000000000000000000000000000001","job":"00000000000000000000000000000007","state":"moved","by":"job","detail":{}}"#
    ), "{}", lines[1]);
    // The intent carries everything the manifest holds.
    let first: serde_json::Value =
        serde_json::from_str(lines[0].split('\t').next().unwrap()).unwrap();
    let manifest = fs::read(sb.path(&sb.item_dir(1)).join("manifest.json")).unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(first["state"], "intended");
    assert_eq!(first["detail"]["manifest"], manifest);
    assert_eq!(
        manifest["original"],
        serde_json::json!(FILE_OBJ.split('/').collect::<Vec<_>>())
    );
    assert_eq!(manifest["planDigest"], "ab".repeat(32));
}

#[test]
fn a_record_of_the_reconciliation_says_so_and_has_no_job() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    let script = Arc::new(Script::crash_at(FailPoint::AfterRename));
    let mut rec = sb.open_with(&script);
    assert_eq!(
        rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)),
        Err(RecoveryError::InjectedCrash)
    );
    sb.open().reconcile(&sb.permit).unwrap();
    let lines = sb.journal_lines();
    assert_eq!(sb.journal_states(), ["intended", "moved", "committed"]);
    for line in &lines[1..] {
        let value: serde_json::Value =
            serde_json::from_str(line.split('\t').next().unwrap()).unwrap();
        assert_eq!(value["by"], "reconcile");
        assert!(value["job"].is_null());
    }
}

#[test]
fn a_last_line_that_was_cut_off_is_ignored_and_written_past() {
    let sb = sandbox();
    let lines = three_lines(&sb);
    // The `committed` record lost its end.
    let cut = &lines[2][..lines[2].len() / 2];
    write_journal(&sb, &lines[..2], cut);

    let mut rec = sb.open();
    assert_eq!(rec.state(item(1)), Some(EntryState::Moved));
    // Opening gave the cut-off line its line feed, and nothing else.
    assert_eq!(
        fs::read_to_string(sb.journal()).unwrap(),
        format!("{}\n{}\n{cut}\n", lines[0], lines[1])
    );
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(
        report.changed,
        [(item(1), EntryState::Moved, EntryState::Committed)]
    );
    drop(rec);

    // The cut-off line stays in the file, and the journal is still read, again and again.
    let all = sb.journal_lines();
    assert_eq!(all.len(), 4);
    assert_eq!(all[2], cut);
    let value: serde_json::Value =
        serde_json::from_str(all[3].split('\t').next().unwrap()).unwrap();
    assert_eq!(
        value["seq"], 3,
        "the new record takes the number of the torn one"
    );
    for _ in 0..2 {
        let mut rec = sb.open();
        assert_eq!(rec.state(item(1)), Some(EntryState::Committed));
        assert!(rec.reconcile(&sb.permit).unwrap().changed.is_empty());
    }
    assert_eq!(sb.journal_lines(), all);
    let mut rec = sb.open();
    assert_eq!(
        done(rec.restore(&sb.permit, item(1), job(1))).state,
        EntryState::Restored
    );
    assert_eq!(sb.open().state(item(1)), Some(EntryState::Restored));
}

#[test]
fn a_cut_can_fall_anywhere_in_the_last_line() {
    let sb = sandbox();
    let lines = three_lines(&sb);
    let last = &lines[2];
    for keep in 0..last.len() {
        write_journal(&sb, &lines[..2], &last[..keep]);
        let rec = sb.open();
        assert_eq!(rec.state(item(1)), Some(EntryState::Moved), "cut at {keep}");
    }
    // Only the line feed is missing: the record is whole, so it counts.
    write_journal(&sb, &lines[..2], last);
    assert_eq!(sb.open().state(item(1)), Some(EntryState::Committed));
    assert_eq!(sb.journal_lines(), lines);
    // Nothing of the first record but a part of it.
    write_journal(&sb, &[], &lines[0][..20]);
    let rec = sb.open();
    assert_eq!(rec.state(item(1)), None);
    assert!(rec.items().unwrap().is_empty());
}

#[test]
fn a_last_line_with_a_wrong_sum_is_ignored() {
    let sb = sandbox();
    let lines = three_lines(&sb);
    let mut damaged = lines.clone();
    damaged[2] = damaged[2].replace("committed", "committeD");
    write_journal(&sb, &damaged, "");
    let mut rec = sb.open();
    assert_eq!(rec.state(item(1)), Some(EntryState::Moved));
    rec.reconcile(&sb.permit).unwrap();
    assert_eq!(rec.state(item(1)), Some(EntryState::Committed));
    assert_eq!(sb.open().state(item(1)), Some(EntryState::Committed));
    // Two torn lines after each other, then a good one.
    let mut twice = damaged.clone();
    twice.push("half a li".to_owned());
    twice.push(lines[2].clone());
    write_journal(&sb, &twice, "");
    assert_eq!(sb.open().state(item(1)), Some(EntryState::Committed));
}

#[test]
fn a_bad_line_in_the_middle_is_damage() {
    let sb = sandbox();
    let lines = three_lines(&sb);
    let before = sb.id(&sb.object(1));

    // One byte of the second line changed.
    let mut damaged = lines.clone();
    damaged[1] = damaged[1].replace("moved", "moveD");
    write_journal(&sb, &damaged, "");
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 2 }
    );
    // The first line.
    let mut damaged = lines.clone();
    damaged[0].insert(5, ' ');
    write_journal(&sb, &damaged, "");
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 1 }
    );
    // A line without a sum at all.
    let mut damaged = lines.clone();
    damaged[1] = "{}".to_owned();
    write_journal(&sb, &damaged, "");
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 2 }
    );
    // Nothing was changed: no line feed added, no item touched.
    assert_eq!(
        fs::read_to_string(sb.journal()).unwrap(),
        format!("{}\n{{}}\n{}\n", lines[0], lines[2])
    );
    assert_eq!(sb.id(&sb.object(1)), before);
    assert_eq!(
        crate::read_items(&sb.root, &rel(REC)),
        Err(RecoveryError::JournalCorrupt { line: 2 })
    );
}

#[test]
fn a_gap_in_the_numbers_is_damage() {
    let sb = sandbox();
    let lines = three_lines(&sb);
    // The second record is gone.
    write_journal(&sb, &[lines[0].clone(), lines[2].clone()], "");
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 2 }
    );
    // The first record is gone.
    write_journal(&sb, &lines[1..], "");
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 1 }
    );
    // A record twice.
    write_journal(
        &sb,
        &[lines[0].clone(), lines[1].clone(), lines[1].clone()],
        "",
    );
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 3 }
    );
    // A number that jumps ahead.
    write_journal(
        &sb,
        &[
            lines[0].clone(),
            lines[1].clone(),
            line(7, 1, EntryState::Committed),
        ],
        "",
    );
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 3 }
    );
    // The same with a cut-off line at the end: still damage, and still not touched.
    write_journal(&sb, &[lines[0].clone(), lines[2].clone()], "half");
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 2 }
    );
    assert!(fs::read_to_string(sb.journal()).unwrap().ends_with("half"));
}

#[test]
fn a_whole_line_that_makes_no_sense_is_damage() {
    let sb = sandbox();
    let lines = three_lines(&sb);
    let with_sum =
        |json: &str| format!("{json}\t{}", journal::hex(&Sha256::digest(json.as_bytes())));

    // A version this program does not know.
    let json = lines[2]
        .split('\t')
        .next()
        .unwrap()
        .replace(r#""v":1"#, r#""v":2"#);
    write_journal(
        &sb,
        &[lines[0].clone(), lines[1].clone(), with_sum(&json)],
        "",
    );
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 3 }
    );
    // A field this program does not know.
    let json = lines[2]
        .split('\t')
        .next()
        .unwrap()
        .replace(r#""v":1"#, r#""v":1,"extra":true"#);
    write_journal(
        &sb,
        &[lines[0].clone(), lines[1].clone(), with_sum(&json)],
        "",
    );
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 3 }
    );
    // Not JSON, with a right sum.
    write_journal(
        &sb,
        &[lines[0].clone(), lines[1].clone(), with_sum("not json")],
        "",
    );
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 3 }
    );
    // A step the table does not have: purged straight after moved.
    write_journal(
        &sb,
        &[
            lines[0].clone(),
            lines[1].clone(),
            line(3, 1, EntryState::Purged),
        ],
        "",
    );
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 3 }
    );
    // A first record of an item that is not its intent.
    write_journal(
        &sb,
        &[
            lines[0].clone(),
            lines[1].clone(),
            line(3, 2, EntryState::Moved),
        ],
        "",
    );
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 3 }
    );
    // An intent without a manifest.
    write_journal(&sb, &[line(1, 2, EntryState::Intended)], "");
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 1 }
    );
    // An intent whose manifest is for another item.
    let json = lines[0].split('\t').next().unwrap().replacen(
        &item(1).to_string(),
        &item(2).to_string(),
        1,
    );
    write_journal(&sb, &[with_sum(&json)], "");
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 1 }
    );
    // The untouched journal still opens.
    write_journal(&sb, &lines, "");
    assert_eq!(sb.open().state(item(1)), Some(EntryState::Committed));
}

#[test]
fn a_write_that_tears_under_a_running_job_is_found_at_the_next_start() {
    let sb = sandbox();
    sb.file(FILE_OBJ, b"x");
    sb.tree(DIR_OBJ);
    let mut rec = sb.open();
    committed(rec.quarantine(&sb.permit, &sb.request(1, FILE_OBJ)));
    drop(rec);
    // A crash in the middle of writing the intent of a second item.
    append_raw(&sb, br#"{"v":1,"seq":4,"atMs":9,"item":"0000000000"#);
    let mut rec = sb.open();
    assert!(rec.reconcile(&sb.permit).unwrap().changed.is_empty());
    assert_eq!(rec.items().unwrap().len(), 1);
    // The second item was never touched, and can be moved now.
    committed(rec.quarantine(&sb.permit, &sb.request(2, DIR_OBJ)));
    drop(rec);
    let rec = sb.open();
    assert_eq!(rec.items().unwrap().len(), 2);
    assert_eq!(sb.journal_lines().len(), 7);
}

#[test]
fn an_item_recorded_below_another_root_is_not_put_anywhere_here() {
    let sb = sandbox();
    let lines = three_lines(&sb);
    // The same journal, but its path was recorded below a root that is not this one.
    let root = sb.root.identity();
    let ours = format!(r#""root":{{"dev":{},"ino":{}}}"#, root.dev, root.ino);
    let other = format!(r#""root":{{"dev":{},"ino":{}}}"#, root.dev, root.ino + 1);
    let json = lines[0].split('\t').next().unwrap();
    assert!(json.contains(&ours));
    let json = json.replace(&ours, &other);
    let first = format!("{json}\t{}", journal::hex(&Sha256::digest(json.as_bytes())));

    write_journal(
        &sb,
        &[first.clone(), lines[1].clone(), lines[2].clone()],
        "",
    );
    let mut rec = sb.open();
    assert_eq!(
        rec.restore(&sb.permit, item(1), job(1)),
        Ok(ItemOutcome::Skipped(spidercleaner_core::SkipReason::Stale))
    );
    assert!(!sb.present(FILE_OBJ));
    assert_eq!(sb.journal_lines().len(), 3);
    drop(rec);

    // A moved object that changed is not moved "back" to a path of another root either.
    write_journal(&sb, &[first, lines[1].clone()], "");
    fs::write(sb.path(&sb.object(1)), b"changed and longer").unwrap();
    let mut rec = sb.open();
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(
        report.changed,
        [(item(1), EntryState::Moved, EntryState::NeedsAttention)]
    );
    assert!(!sb.present(FILE_OBJ));
    assert!(sb.present(&sb.object(1)));
}

#[test]
fn a_damaged_journal_is_set_aside_and_never_deleted() {
    let sb = sandbox();
    let lines = three_lines(&sb);
    let before = sb.id(&sb.object(1));
    let aside =
        |sb: &Sb| crate::set_damaged_journal_aside(&sb.root, &sb.permit, &rel(REC), &*sb.clock);

    // A journal that can be read is left alone.
    assert_eq!(aside(&sb), Ok(None));
    assert_eq!(sb.journal_lines(), lines);

    let mut damaged = lines.clone();
    damaged[1] = damaged[1].replace("moved", "moveD");
    write_journal(&sb, &damaged, "");
    let bytes = fs::read(sb.journal()).unwrap();
    assert_eq!(
        sb.try_open().unwrap_err(),
        RecoveryError::JournalCorrupt { line: 2 }
    );
    // The manifests still list the item, without the journal and without a permit.
    let index = crate::read_manifest_index(&sb.root, &rel(REC)).unwrap();
    assert_eq!(index.items.len(), 1);
    assert_eq!(index.items[0].state, EntryState::Committed);

    let set_aside = aside(&sb).unwrap().unwrap();
    assert_eq!(set_aside.line, 2);
    assert!(set_aside.kept_as.starts_with("journal.corrupt-"));
    assert!(set_aside.kept_as.ends_with(".jsonl"));
    assert_eq!(
        fs::read(sb.path(REC).join(&set_aside.kept_as)).unwrap(),
        bytes
    );
    assert!(!sb.journal().exists());
    assert_eq!(sb.id(&sb.object(1)), before);
    // Nothing more to set aside.
    assert_eq!(aside(&sb), Ok(None));

    // A new journal starts. The item is an orphan until it is taken back.
    let mut rec = sb.open();
    assert!(rec.items().unwrap().is_empty());
    let report = rec.reconcile(&sb.permit).unwrap();
    assert_eq!(report.orphans, [item(1).to_string()]);
    assert_eq!(
        rec.adopt_orphan(&sb.permit, item(1)).unwrap().state,
        EntryState::Committed
    );
    assert_eq!(
        done(rec.restore(&sb.permit, item(1), job(2))).state,
        EntryState::Restored
    );
    assert_eq!(fs::read(sb.path(FILE_OBJ)).unwrap(), b"x");
    // The damaged file is still there, and it is no item.
    assert!(sb.path(REC).join(&set_aside.kept_as).is_file());
    assert!(rec.reconcile(&sb.permit).unwrap().orphans.is_empty());
}

#[test]
fn a_second_damaged_journal_gets_its_own_name() {
    let sb = sandbox();
    let lines = three_lines(&sb);
    let mut names = Vec::new();
    for _ in 0..2 {
        let mut damaged = lines.clone();
        damaged[0].insert(5, ' ');
        write_journal(&sb, &damaged, "");
        // The clock of the tests stands at the same millisecond for both.
        let clock = TestClock(AtomicU64::new(77));
        let set_aside = crate::set_damaged_journal_aside(&sb.root, &sb.permit, &rel(REC), &clock)
            .unwrap()
            .unwrap();
        assert_eq!(set_aside.line, 1);
        names.push(set_aside.kept_as);
    }
    assert_eq!(
        names,
        ["journal.corrupt-77.jsonl", "journal.corrupt-77-1.jsonl"]
    );
    for name in &names {
        assert!(sb.path(REC).join(name).is_file());
    }
    // A folder that is no recovery folder is not touched.
    assert_eq!(
        crate::set_damaged_journal_aside(
            &sb.root,
            &sb.permit,
            &rel("home"),
            &TestClock(AtomicU64::new(1))
        ),
        Err(RecoveryError::NotRecoveryDir)
    );
}
