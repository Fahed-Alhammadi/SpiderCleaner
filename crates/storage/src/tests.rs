//! Tests of the index. Every database lies in a temp folder made by the test, or in memory.

use crate::migrate::{MIGRATIONS, Migration, migrate, user_version};
use crate::*;
use rusqlite::Connection;
use spidercleaner_core::{
    AppId, AppKey, Category, Classification, FileIdentity, Fingerprint, InstallSource, ItemId,
    JobEvent, JobId, JobOutcome, JobState, ObjectKind, PLAN_FORMAT, PLAN_TTL_MS, Plan, PlanAction,
    PlanBody, PlanError, PlanEvent, PlanId, PlanKind, PlanState, Platform, RelPath, Scope,
    TransitionError, TreeSummary,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const CREATED: u64 = 1_000;
const EXPIRES: u64 = CREATED + PLAN_TTL_MS;

fn temp() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("spidercleaner.db");
    (dir, path)
}

fn app() -> AppKey {
    AppKey {
        source: InstallSource::AppBundle,
        scope: Scope::CurrentUser,
        id: AppId::new("com.example.notes").unwrap(),
    }
}

fn uninstall_plan(id: u128) -> Plan {
    Plan::seal(PlanBody {
        format: PLAN_FORMAT,
        id: PlanId::from_u128(id),
        kind: PlanKind::Uninstall,
        created_at_ms: CREATED,
        expires_at_ms: EXPIRES,
        platform: Platform::Macos,
        root: FileIdentity { dev: 1, ino: 2 },
        app: Some(app()),
        inventory_generation: Some(7),
        actions: vec![PlanAction::NativeUninstall {
            app: app(),
            version: Some("1.2".to_owned()),
        }],
    })
    .unwrap()
}

fn cleanup_plan(id: u128) -> Plan {
    let folder = Fingerprint {
        identity: FileIdentity { dev: 1, ino: 99 },
        kind: ObjectKind::Directory,
        size: 0,
        mtime_ns: 0,
        tree: Some(TreeSummary {
            digest: "ab".repeat(32),
            entries: 3,
            bytes: 42,
        }),
    };
    Plan::seal(PlanBody {
        format: PLAN_FORMAT,
        id: PlanId::from_u128(id),
        kind: PlanKind::Cleanup,
        created_at_ms: CREATED,
        expires_at_ms: EXPIRES,
        platform: Platform::Macos,
        root: FileIdentity { dev: 1, ino: 2 },
        app: Some(app()),
        inventory_generation: Some(7),
        actions: vec![PlanAction::Quarantine {
            item: ItemId::from_u128(0xb2),
            path: RelPath::parse("home/Library/Caches/com.example.notes").unwrap(),
            category: Category::Cache,
            class: Classification::VerifiedTransient,
            expect: folder,
        }],
    })
    .unwrap()
}

fn pid(n: u128) -> PlanId {
    PlanId::from_u128(n)
}

fn jid(n: u128) -> JobId {
    JobId::from_u128(n)
}

fn item_row(n: u128, at: u64) -> RecoveryItemRow {
    RecoveryItemRow {
        item: ItemId::from_u128(n),
        state: "committed".to_owned(),
        app: app(),
        category: Category::Cache,
        original: RelPath::parse("home/Library/Caches/com.example.notes").unwrap(),
        bytes: 42,
        entries: 3,
        quarantined_at_ms: at,
        plan: pid(1),
    }
}

fn count(store: &Store, table: &str) -> i64 {
    store
        .connection()
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn pragma_text(store: &Store, name: &str) -> String {
    store
        .connection()
        .pragma_query_value(None, name, |r| r.get::<_, String>(0))
        .unwrap()
}

fn pragma_int(store: &Store, name: &str) -> i64 {
    store
        .connection()
        .pragma_query_value(None, name, |r| r.get::<_, i64>(0))
        .unwrap()
}

// ---- opening and migrations ----

#[test]
fn an_empty_file_gets_the_schema() {
    let (_dir, path) = temp();
    let store = Store::open(&path).unwrap();
    assert!(store.created_now());
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(
        pragma_int(&store, "application_id"),
        i64::from(APPLICATION_ID)
    );
    assert_eq!(pragma_text(&store, "journal_mode"), "wal");
    assert_eq!(pragma_int(&store, "synchronous"), 2, "2 is FULL");
    assert_eq!(pragma_int(&store, "foreign_keys"), 1);
    assert_eq!(pragma_int(&store, "busy_timeout"), 5000);
    for table in [
        "plan",
        "job",
        "action_result",
        "recovery_item",
        "removed_app",
    ] {
        assert_eq!(count(&store, table), 0, "{table}");
    }
    let index: i64 = store
        .connection()
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'job_started'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(index, 1);
    let (version, name, at): (i64, String, i64) = store
        .connection()
        .query_row(
            "SELECT version, name, applied_at_ms FROM schema_migration",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((version, name.as_str()), (1, "initial"));
    assert!(at > 1_700_000_000_000, "a time in milliseconds: {at}");
}

#[cfg(unix)]
#[test]
fn a_new_database_is_for_the_user_only() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, path) = temp();
    let mut store = Store::open(&path).unwrap();
    store.insert_plan(&uninstall_plan(1)).unwrap();
    for entry in std::fs::read_dir(dir.path()).unwrap() {
        let entry = entry.unwrap();
        let mode = entry.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{:?}", entry.file_name());
    }
}

#[test]
fn opening_again_changes_nothing() {
    let (_dir, path) = temp();
    {
        let mut store = Store::open(&path).unwrap();
        store.insert_plan(&uninstall_plan(1)).unwrap();
    }
    for _ in 0..3 {
        let store = Store::open(&path).unwrap();
        assert!(!store.created_now());
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(count(&store, "schema_migration"), 1);
        let (plan, state) = store.load_plan(pid(1)).unwrap().unwrap();
        assert_eq!(plan, uninstall_plan(1));
        assert_eq!(state, PlanState::Ready);
    }
}

#[test]
fn the_database_in_memory_works() {
    let mut store = Store::open_in_memory().unwrap();
    assert!(store.created_now());
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(pragma_int(&store, "foreign_keys"), 1);
    store.insert_plan(&uninstall_plan(1)).unwrap();
    assert!(store.load_plan(pid(1)).unwrap().is_some());
}

#[test]
fn the_list_of_migrations_is_in_order() {
    for (index, step) in MIGRATIONS.iter().enumerate() {
        assert_eq!(step.version as usize, index + 1);
        assert!(!step.name.is_empty());
    }
    assert_eq!(MIGRATIONS.last().unwrap().version, SCHEMA_VERSION);
}

#[test]
fn a_newer_database_is_refused_and_left_alone() {
    let (_dir, path) = temp();
    drop(Store::open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        // Back to a rollback journal, to see that a refused open does not switch it.
        let mode: String = conn
            .query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "delete");
    }
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        Store::open(&path).unwrap_err(),
        StoreError::SchemaTooNew {
            found: SCHEMA_VERSION + 1,
            supported: SCHEMA_VERSION
        }
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn a_file_that_is_no_database_is_refused_and_left_alone() {
    let (_dir, path) = temp();
    let junk = b"this is a text file, not a database. ".repeat(200);
    std::fs::write(&path, &junk).unwrap();
    assert_eq!(Store::open(&path).unwrap_err(), StoreError::NotADatabase);
    assert_eq!(std::fs::read(&path).unwrap(), junk);
}

#[test]
fn a_foreign_sqlite_database_is_refused_and_left_alone() {
    let (_dir, path) = temp();
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE notes (text TEXT); INSERT INTO notes VALUES ('mine');")
            .unwrap();
    }
    let before = std::fs::read(&path).unwrap();
    assert_eq!(Store::open(&path).unwrap_err(), StoreError::NotOurDatabase);
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // Our version number but not our mark.
    let (_dir2, other) = temp();
    {
        let conn = Connection::open(&other).unwrap();
        conn.execute_batch("CREATE TABLE plan (id TEXT); PRAGMA user_version = 1;")
            .unwrap();
    }
    assert_eq!(Store::open(&other).unwrap_err(), StoreError::NotOurDatabase);
}

/// Fills a database so that it has many pages, closes it, and returns the page size.
fn filled_database(path: &Path) -> usize {
    let mut store = Store::open(path).unwrap();
    let items: Vec<RecoveryItemRow> = (0..2000).map(|n| item_row(n, 5)).collect();
    store.replace_recovery_index(&items).unwrap();
    let page = pragma_int(&store, "page_size");
    // Bring everything from the write-ahead log into the main file.
    let _: (i64, i64, i64) = store
        .connection()
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    usize::try_from(page).unwrap()
}

#[test]
fn a_damaged_database_gives_corrupt() {
    let (_dir, path) = temp();
    let page = filled_database(&path);
    let mut bytes = std::fs::read(&path).unwrap();
    assert!(bytes.len() > page * 8, "the test needs several pages");
    // Overwrite everything after the first page. The header stays readable.
    for byte in &mut bytes[page..] {
        *byte = 0xA5;
    }
    std::fs::write(&path, &bytes).unwrap();
    let error = Store::open(&path).unwrap_err();
    assert!(matches!(error, StoreError::Corrupt { .. }), "got {error:?}");
}

#[test]
fn a_cut_off_database_gives_a_typed_error() {
    let (_dir, path) = temp();
    let page = filled_database(&path);
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..page * 3]).unwrap();
    let error = Store::open(&path).unwrap_err();
    assert!(
        matches!(error, StoreError::Corrupt { .. } | StoreError::NotADatabase),
        "got {error:?}"
    );
}

#[test]
fn a_deleted_database_comes_back_empty() {
    let (dir, path) = temp();
    {
        let mut store = Store::open(&path).unwrap();
        store.replace_recovery_index(&[item_row(1, 5)]).unwrap();
    }
    for entry in std::fs::read_dir(dir.path()).unwrap() {
        std::fs::remove_file(entry.unwrap().path()).unwrap();
    }
    let store = Store::open(&path).unwrap();
    assert!(store.created_now(), "the caller sees that it must rebuild");
    assert!(store.recovery_items().unwrap().is_empty());
}

#[test]
fn a_missing_folder_gives_cannot_open() {
    let (dir, _path) = temp();
    let path = dir.path().join("not-there").join("spidercleaner.db");
    let error = Store::open(&path).unwrap_err();
    assert!(
        matches!(error, StoreError::CannotOpen { .. }),
        "got {error:?}"
    );
    assert!(!dir.path().join("not-there").exists());
}

#[test]
fn a_folder_in_place_of_the_file_gives_cannot_open() {
    let (_dir, path) = temp();
    std::fs::create_dir(&path).unwrap();
    let error = Store::open(&path).unwrap_err();
    assert!(
        matches!(error, StoreError::CannotOpen { .. }),
        "got {error:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_the_file_is_not_followed() {
    let (dir, path) = temp();
    let real = dir.path().join("elsewhere.db");
    drop(Store::open(&real).unwrap());
    std::os::unix::fs::symlink(&real, &path).unwrap();
    let error = Store::open(&path).unwrap_err();
    assert!(
        matches!(error, StoreError::CannotOpen { .. }),
        "got {error:?}"
    );

    // A link to nothing: no file is created through it.
    let (dir2, path2) = temp();
    let target = dir2.path().join("target.db");
    std::os::unix::fs::symlink(&target, &path2).unwrap();
    let error = Store::open(&path2).unwrap_err();
    assert!(
        matches!(error, StoreError::CannotOpen { .. }),
        "got {error:?}"
    );
    assert!(!target.exists());
}

#[cfg(unix)]
#[test]
fn a_link_in_the_path_of_the_folder_is_resolved() {
    // macOS keeps every temporary folder behind a link (`/var`), and SQLite refuses a link
    // anywhere in the path it is given.
    let (dir, _path) = temp();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let mut store = Store::open(&link.join("spidercleaner.db")).unwrap();
    store.insert_plan(&uninstall_plan(1)).unwrap();
    drop(store);
    assert!(real.join("spidercleaner.db").is_file());
    let again = Store::open(&real.join("spidercleaner.db")).unwrap();
    assert!(again.load_plan(pid(1)).unwrap().is_some());
}

#[test]
fn a_failed_migration_leaves_no_trace() {
    let (_dir, path) = temp();
    drop(Store::open(&path).unwrap());
    let mut conn = Connection::open(&path).unwrap();
    let broken = [
        Migration {
            version: 1,
            name: "initial",
            sql: "",
        },
        Migration {
            version: 2,
            name: "half",
            sql: "CREATE TABLE half_done (x INTEGER) STRICT; \
                  INSERT INTO plan (id) VALUES ('violates not null');",
        },
    ];
    let error = migrate(&mut conn, &broken).unwrap_err();
    assert_eq!(
        error,
        StoreError::Migration {
            version: 2,
            cause: Box::new(StoreError::Constraint(ConstraintKind::NotNull))
        }
    );
    assert_eq!(user_version(&conn).unwrap(), 1);
    let tables: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'half_done'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 0);
    let history: i64 = conn
        .query_row("SELECT count(*) FROM schema_migration", [], |r| r.get(0))
        .unwrap();
    assert_eq!(history, 1);
    drop(conn);
    // The database is still the one of version 1 and opens.
    assert_eq!(Store::open(&path).unwrap().schema_version().unwrap(), 1);
}

#[test]
fn a_second_migration_runs_once_and_is_written_down() {
    let (_dir, path) = temp();
    drop(Store::open(&path).unwrap());
    let mut conn = Connection::open(&path).unwrap();
    let two = [
        Migration {
            version: 1,
            name: "initial",
            sql: "this would fail if it ran again",
        },
        Migration {
            version: 2,
            name: "extra",
            sql: "CREATE TABLE extra (x INTEGER) STRICT;",
        },
    ];
    migrate(&mut conn, &two).unwrap();
    migrate(&mut conn, &two).unwrap();
    assert_eq!(user_version(&conn).unwrap(), 2);
    let names: Vec<String> = conn
        .prepare("SELECT name FROM schema_migration ORDER BY version")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(names, ["initial", "extra"]);
    drop(conn);
    // This program knows version 1 only.
    assert_eq!(
        Store::open(&path).unwrap_err(),
        StoreError::SchemaTooNew {
            found: 2,
            supported: 1
        }
    );
}

#[test]
fn a_gap_in_the_migrations_is_refused() {
    let mut conn = Connection::open_in_memory().unwrap();
    let gap = [Migration {
        version: 2,
        name: "two",
        sql: "CREATE TABLE two (x INTEGER);",
    }];
    assert!(matches!(
        migrate(&mut conn, &gap).unwrap_err(),
        StoreError::Migration { version: 2, .. }
    ));
    assert_eq!(user_version(&conn).unwrap(), 0);
}

#[test]
fn many_first_opens_at_once_make_one_schema() {
    let (_dir, path) = temp();
    let barrier = Arc::new(Barrier::new(6));
    let threads: Vec<_> = (0..6)
        .map(|_| {
            let path = path.clone();
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                Store::open(&path).map(|store| store.created_now())
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap().unwrap();
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(count(&store, "schema_migration"), 1);
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
}

// ---- plans ----

#[test]
fn a_plan_comes_back_as_it_went_in() {
    let mut store = Store::open_in_memory().unwrap();
    for plan in [uninstall_plan(1), cleanup_plan(2)] {
        store.insert_plan(&plan).unwrap();
        let (loaded, state) = store.load_plan(plan.body().id).unwrap().unwrap();
        assert_eq!(loaded, plan);
        assert_eq!(loaded.digest(), plan.digest());
        assert_eq!(loaded.canonical_bytes(), plan.canonical_bytes());
        assert_eq!(state, PlanState::Ready);
        assert_eq!(
            store.plan_status(plan.body().id).unwrap().unwrap(),
            PlanStatus {
                state: PlanState::Ready,
                outcome: None,
                started_at_ms: None,
                finished_at_ms: None,
                job: None
            }
        );
    }
    assert_eq!(store.load_plan(pid(3)).unwrap(), None);
    assert_eq!(store.plan_status(pid(3)).unwrap(), None);
}

#[test]
fn a_plan_is_never_replaced() {
    let mut store = Store::open_in_memory().unwrap();
    store.insert_plan(&uninstall_plan(1)).unwrap();
    store.begin_plan(pid(1), jid(1), CREATED).unwrap();
    // The same ID again, even with other content, does not bring a used plan back.
    assert_eq!(
        store.insert_plan(&cleanup_plan(1)).unwrap_err(),
        StoreError::Constraint(ConstraintKind::Duplicate)
    );
    let (plan, state) = store.load_plan(pid(1)).unwrap().unwrap();
    assert_eq!(plan, uninstall_plan(1));
    assert_eq!(state, PlanState::Executing);
}

#[test]
fn begin_plan_works_once_and_only_from_ready() {
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(
        store.begin_plan(pid(1), jid(1), CREATED).unwrap_err(),
        StoreError::UnknownPlan
    );
    store.insert_plan(&uninstall_plan(1)).unwrap();
    store.begin_plan(pid(1), jid(7), CREATED + 5).unwrap();
    assert_eq!(
        store.plan_status(pid(1)).unwrap().unwrap(),
        PlanStatus {
            state: PlanState::Executing,
            outcome: None,
            started_at_ms: Some(CREATED + 5),
            finished_at_ms: None,
            job: Some(jid(7))
        }
    );
    assert_eq!(
        store.begin_plan(pid(1), jid(8), CREATED + 6).unwrap_err(),
        StoreError::PlanNotReady {
            state: PlanState::Executing
        }
    );
    // The second try changed nothing.
    assert_eq!(
        store.plan_status(pid(1)).unwrap().unwrap().job,
        Some(jid(7))
    );

    store
        .finish_plan(pid(1), JobOutcome::Completed, CREATED + 9)
        .unwrap();
    assert_eq!(
        store.begin_plan(pid(1), jid(9), CREATED + 10).unwrap_err(),
        StoreError::PlanNotReady {
            state: PlanState::Finished
        }
    );

    store.insert_plan(&uninstall_plan(2)).unwrap();
    store.discard_plan(pid(2)).unwrap();
    assert_eq!(
        store.begin_plan(pid(2), jid(9), CREATED).unwrap_err(),
        StoreError::PlanNotReady {
            state: PlanState::Discarded
        }
    );
}

#[test]
fn a_plan_started_too_late_expires() {
    let mut store = Store::open_in_memory().unwrap();
    store.insert_plan(&uninstall_plan(1)).unwrap();
    store.insert_plan(&uninstall_plan(2)).unwrap();
    store.insert_plan(&uninstall_plan(3)).unwrap();

    // The last allowed millisecond.
    store.begin_plan(pid(1), jid(1), EXPIRES - 1).unwrap();

    // One later is too late, and the plan is expired for good.
    let late = StoreError::PlanNotReady {
        state: PlanState::Expired,
    };
    assert_eq!(store.begin_plan(pid(2), jid(2), EXPIRES).unwrap_err(), late);
    assert_eq!(
        store.plan_status(pid(2)).unwrap().unwrap(),
        PlanStatus {
            state: PlanState::Expired,
            outcome: None,
            started_at_ms: None,
            finished_at_ms: None,
            job: None
        }
    );
    assert_eq!(store.begin_plan(pid(2), jid(2), CREATED).unwrap_err(), late);

    // A clock before the creation starts nothing and leaves the plan ready.
    assert_eq!(
        store.begin_plan(pid(3), jid(3), CREATED - 1).unwrap_err(),
        StoreError::Plan(PlanError::ClockWentBack)
    );
    assert_eq!(
        store.plan_status(pid(3)).unwrap().unwrap().state,
        PlanState::Ready
    );
    store.begin_plan(pid(3), jid(3), CREATED).unwrap();
}

#[test]
fn finish_plan_only_from_executing() {
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(
        store
            .finish_plan(pid(1), JobOutcome::Completed, 1)
            .unwrap_err(),
        StoreError::UnknownPlan
    );
    store.insert_plan(&uninstall_plan(1)).unwrap();
    assert_eq!(
        store
            .finish_plan(pid(1), JobOutcome::Completed, CREATED)
            .unwrap_err(),
        StoreError::Transition(TransitionError::Plan {
            from: PlanState::Ready,
            event: PlanEvent::Finish
        })
    );
    store.begin_plan(pid(1), jid(1), CREATED).unwrap();
    store
        .finish_plan(pid(1), JobOutcome::Partial, CREATED + 50)
        .unwrap();
    assert_eq!(
        store.plan_status(pid(1)).unwrap().unwrap(),
        PlanStatus {
            state: PlanState::Finished,
            outcome: Some(JobOutcome::Partial),
            started_at_ms: Some(CREATED),
            finished_at_ms: Some(CREATED + 50),
            job: Some(jid(1))
        }
    );
    // Not twice: the first outcome stays.
    assert_eq!(
        store
            .finish_plan(pid(1), JobOutcome::Failed, CREATED + 60)
            .unwrap_err(),
        StoreError::Transition(TransitionError::Plan {
            from: PlanState::Finished,
            event: PlanEvent::Finish
        })
    );
    assert_eq!(
        store.plan_status(pid(1)).unwrap().unwrap().outcome,
        Some(JobOutcome::Partial)
    );
}

#[test]
fn a_job_and_its_plan_are_closed_together_or_not_at_all() {
    let mut store = Store::open_in_memory().unwrap();
    let start = |store: &mut Store, n: u128| {
        store.insert_plan(&uninstall_plan(n)).unwrap();
        store.begin_plan(pid(n), jid(n), CREATED).unwrap();
        store
            .insert_job(&JobRow::started(
                jid(n),
                JobKind::Uninstall,
                Some(pid(n)),
                CREATED,
            ))
            .unwrap();
    };
    start(&mut store, 1);
    store
        .finish_job_and_plan(jid(1), pid(1), JobOutcome::Partial, CREATED + 5)
        .unwrap();
    let job = store.job(jid(1)).unwrap().unwrap();
    assert_eq!(job.state, JobState::Finished);
    assert_eq!(job.outcome, Some(JobOutcome::Partial));
    let plan = store.plan_status(pid(1)).unwrap().unwrap();
    assert_eq!(plan.state, PlanState::Finished);
    assert_eq!(plan.outcome, Some(JobOutcome::Partial));
    assert_eq!(plan.finished_at_ms, Some(CREATED + 5));
    assert!(store.unfinished_jobs().unwrap().is_empty());
    assert!(
        store
            .plans_in_state(PlanState::Executing)
            .unwrap()
            .is_empty()
    );

    // The plan cannot be closed: the job stays open too.
    start(&mut store, 2);
    store
        .finish_plan(pid(2), JobOutcome::Failed, CREATED + 1)
        .unwrap();
    assert_eq!(
        store
            .finish_job_and_plan(jid(2), pid(2), JobOutcome::Completed, CREATED + 2)
            .unwrap_err(),
        StoreError::Transition(TransitionError::Plan {
            from: PlanState::Finished,
            event: PlanEvent::Finish
        })
    );
    assert_eq!(store.job(jid(2)).unwrap().unwrap().outcome, None);
    assert_eq!(store.unfinished_jobs().unwrap().len(), 1);

    // The job cannot be closed: the plan stays as it is too.
    start(&mut store, 3);
    store
        .finish_job(jid(3), JobOutcome::Failed, CREATED + 1)
        .unwrap();
    assert!(
        store
            .finish_job_and_plan(jid(3), pid(3), JobOutcome::Completed, CREATED + 2)
            .is_err()
    );
    assert_eq!(
        store.plan_status(pid(3)).unwrap().unwrap().state,
        PlanState::Executing
    );
    // No such plan, no such job.
    assert_eq!(
        store
            .finish_job_and_plan(jid(9), pid(1), JobOutcome::Completed, 1)
            .unwrap_err(),
        StoreError::UnknownJob
    );
}

#[test]
fn every_outcome_can_be_stored_and_read() {
    let mut store = Store::open_in_memory().unwrap();
    for (n, outcome) in (1u128..).zip(JobOutcome::ALL) {
        store.insert_plan(&uninstall_plan(n)).unwrap();
        store.begin_plan(pid(n), jid(n), CREATED).unwrap();
        store
            .insert_job(&JobRow::started(
                jid(n),
                JobKind::Uninstall,
                Some(pid(n)),
                CREATED,
            ))
            .unwrap();
        store.finish_plan(pid(n), outcome, CREATED + 1).unwrap();
        store.finish_job(jid(n), outcome, CREATED + 1).unwrap();
        assert_eq!(
            store.plan_status(pid(n)).unwrap().unwrap().outcome,
            Some(outcome)
        );
        assert_eq!(store.job(jid(n)).unwrap().unwrap().outcome, Some(outcome));
    }
}

#[test]
fn discard_plan_only_from_ready() {
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(
        store.discard_plan(pid(1)).unwrap_err(),
        StoreError::UnknownPlan
    );
    store.insert_plan(&uninstall_plan(1)).unwrap();
    store.discard_plan(pid(1)).unwrap();
    assert_eq!(
        store.plan_status(pid(1)).unwrap().unwrap().state,
        PlanState::Discarded
    );
    assert_eq!(
        store.discard_plan(pid(1)).unwrap_err(),
        StoreError::Transition(TransitionError::Plan {
            from: PlanState::Discarded,
            event: PlanEvent::Discard
        })
    );
    store.insert_plan(&uninstall_plan(2)).unwrap();
    store.begin_plan(pid(2), jid(2), CREATED).unwrap();
    assert_eq!(
        store.discard_plan(pid(2)).unwrap_err(),
        StoreError::Transition(TransitionError::Plan {
            from: PlanState::Executing,
            event: PlanEvent::Discard
        })
    );
}

#[test]
fn expire_plans_takes_ready_plans_past_their_time_only() {
    let mut store = Store::open_in_memory().unwrap();
    for n in 1..=4 {
        store.insert_plan(&uninstall_plan(n)).unwrap();
    }
    store.begin_plan(pid(1), jid(1), CREATED).unwrap();
    store.discard_plan(pid(2)).unwrap();

    assert_eq!(store.expire_plans(EXPIRES - 1).unwrap(), 0);
    assert_eq!(
        store.plans_in_state(PlanState::Ready).unwrap(),
        [pid(3), pid(4)]
    );
    assert_eq!(store.expire_plans(EXPIRES).unwrap(), 2);
    assert_eq!(store.expire_plans(EXPIRES + 1).unwrap(), 0);

    assert_eq!(
        store.plans_in_state(PlanState::Expired).unwrap(),
        [pid(3), pid(4)]
    );
    // An executing plan never expires, and a discarded one stays discarded.
    assert_eq!(
        store.plans_in_state(PlanState::Executing).unwrap(),
        [pid(1)]
    );
    assert_eq!(
        store.plans_in_state(PlanState::Discarded).unwrap(),
        [pid(2)]
    );
    assert!(store.plans_in_state(PlanState::Ready).unwrap().is_empty());
    assert!(
        store
            .plans_in_state(PlanState::Finished)
            .unwrap()
            .is_empty()
    );
}

fn tamper(store: &Store, sql: &str) {
    assert_eq!(store.connection().execute(sql, []).unwrap(), 1);
}

#[test]
fn a_stored_plan_with_changed_bytes_is_refused() {
    let mut store = Store::open_in_memory().unwrap();
    store.insert_plan(&cleanup_plan(1)).unwrap();
    // Another folder, same length.
    tamper(
        &store,
        "UPDATE plan SET canonical = CAST(replace(CAST(canonical AS TEXT), 'Caches', 'Cachez') AS BLOB)",
    );
    assert_eq!(
        store.load_plan(pid(1)).unwrap_err(),
        StoreError::Plan(PlanError::DigestMismatch)
    );
}

#[test]
fn a_stored_plan_with_a_changed_digest_is_refused() {
    let mut store = Store::open_in_memory().unwrap();
    store.insert_plan(&uninstall_plan(1)).unwrap();
    let other = uninstall_plan(2);
    tamper(
        &store,
        &format!("UPDATE plan SET digest = '{}'", other.digest()),
    );
    assert_eq!(
        store.load_plan(pid(1)).unwrap_err(),
        StoreError::Plan(PlanError::DigestMismatch)
    );
    tamper(&store, "UPDATE plan SET digest = 'not a digest'");
    assert_eq!(
        store.load_plan(pid(1)).unwrap_err(),
        StoreError::BadRow {
            table: "plan",
            column: "digest"
        }
    );
}

#[test]
fn a_plan_stored_under_another_id_or_kind_is_refused() {
    let mut store = Store::open_in_memory().unwrap();
    store.insert_plan(&uninstall_plan(1)).unwrap();
    // A whole valid plan, bytes and digest, moved under the ID of another one.
    tamper(&store, &format!("UPDATE plan SET id = '{}'", pid(2)));
    assert_eq!(
        store.load_plan(pid(2)).unwrap_err(),
        StoreError::BadRow {
            table: "plan",
            column: "id"
        }
    );
    tamper(
        &store,
        &format!("UPDATE plan SET id = '{}', kind = 'purge'", pid(1)),
    );
    assert_eq!(
        store.load_plan(pid(1)).unwrap_err(),
        StoreError::BadRow {
            table: "plan",
            column: "kind"
        }
    );
}

#[test]
fn the_schema_refuses_an_unknown_state() {
    let mut store = Store::open_in_memory().unwrap();
    store.insert_plan(&uninstall_plan(1)).unwrap();
    let error: StoreError = store
        .connection()
        .execute("UPDATE plan SET state = 'ready again'", [])
        .unwrap_err()
        .into();
    assert_eq!(error, StoreError::Constraint(ConstraintKind::Check));
    // A text where a number belongs is refused by the strict table.
    let error: StoreError = store
        .connection()
        .execute("UPDATE plan SET created_at_ms = 'soon'", [])
        .unwrap_err()
        .into();
    assert_eq!(error, StoreError::Constraint(ConstraintKind::Check));
}

#[test]
fn a_time_too_large_for_the_database_is_refused() {
    let mut store = Store::open_in_memory().unwrap();
    store.insert_plan(&uninstall_plan(1)).unwrap();
    assert_eq!(
        store.begin_plan(pid(1), jid(1), u64::MAX).unwrap_err(),
        StoreError::InvalidInput { what: "now_ms" }
    );
    assert_eq!(
        store.expire_plans(u64::MAX).unwrap_err(),
        StoreError::InvalidInput { what: "now_ms" }
    );
    assert_eq!(
        store.plan_status(pid(1)).unwrap().unwrap().state,
        PlanState::Ready
    );
    let mut item = item_row(1, 5);
    item.bytes = u64::MAX;
    assert_eq!(
        store.replace_recovery_index(&[item]).unwrap_err(),
        StoreError::InvalidInput { what: "bytes" }
    );
}

// ---- jobs ----

#[test]
fn a_job_goes_through_its_states() {
    let mut store = Store::open_in_memory().unwrap();
    store.insert_plan(&cleanup_plan(1)).unwrap();
    let job = JobRow::started(jid(1), JobKind::Cleanup, Some(pid(1)), 500);
    store.insert_job(&job).unwrap();
    assert_eq!(store.job(jid(1)).unwrap().unwrap(), job);
    assert_eq!(store.job(jid(2)).unwrap(), None);

    // The stage alone.
    store
        .set_job_state(jid(1), JobState::Running, Some("moving"))
        .unwrap();
    let row = store.job(jid(1)).unwrap().unwrap();
    assert_eq!(
        (row.state, row.stage.as_deref()),
        (JobState::Running, Some("moving"))
    );

    store
        .set_job_state(jid(1), JobState::CancelRequested, Some("stopping"))
        .unwrap();
    store
        .set_job_state(jid(1), JobState::CancelRequested, None)
        .unwrap();
    let row = store.job(jid(1)).unwrap().unwrap();
    assert_eq!((row.state, row.stage), (JobState::CancelRequested, None));

    // Nothing leads back to running.
    assert_eq!(
        store
            .set_job_state(jid(1), JobState::Running, None)
            .unwrap_err(),
        StoreError::Transition(TransitionError::Job {
            from: JobState::CancelRequested,
            event: JobEvent::RequestCancel
        })
    );
    // Finished needs an outcome.
    assert!(matches!(
        store
            .set_job_state(jid(1), JobState::Finished, None)
            .unwrap_err(),
        StoreError::InvalidInput { .. }
    ));

    store
        .finish_job(jid(1), JobOutcome::Cancelled, 900)
        .unwrap();
    assert_eq!(
        store.job(jid(1)).unwrap().unwrap(),
        JobRow {
            id: jid(1),
            kind: JobKind::Cleanup,
            plan: Some(pid(1)),
            state: JobState::Finished,
            stage: None,
            outcome: Some(JobOutcome::Cancelled),
            started_at_ms: 500,
            finished_at_ms: Some(900)
        }
    );

    // A finished job does not change.
    let finished = TransitionError::Job {
        from: JobState::Finished,
        event: JobEvent::Finish,
    };
    assert_eq!(
        store
            .finish_job(jid(1), JobOutcome::Completed, 950)
            .unwrap_err(),
        StoreError::Transition(finished)
    );
    for state in [JobState::Running, JobState::CancelRequested] {
        assert!(matches!(
            store.set_job_state(jid(1), state, Some("x")).unwrap_err(),
            StoreError::Transition(TransitionError::Job {
                from: JobState::Finished,
                ..
            })
        ));
    }
    assert_eq!(
        store.job(jid(1)).unwrap().unwrap().outcome,
        Some(JobOutcome::Cancelled)
    );
}

#[test]
fn unknown_jobs_and_wrong_new_jobs_are_refused() {
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(
        store
            .set_job_state(jid(1), JobState::Running, None)
            .unwrap_err(),
        StoreError::UnknownJob
    );
    assert_eq!(
        store
            .finish_job(jid(1), JobOutcome::Completed, 1)
            .unwrap_err(),
        StoreError::UnknownJob
    );

    let good = JobRow::started(jid(1), JobKind::Reconcile, None, 5);
    for wrong in [
        JobRow {
            state: JobState::Finished,
            ..good.clone()
        },
        JobRow {
            state: JobState::CancelRequested,
            ..good.clone()
        },
        JobRow {
            outcome: Some(JobOutcome::Completed),
            ..good.clone()
        },
        JobRow {
            finished_at_ms: Some(9),
            ..good.clone()
        },
    ] {
        assert!(matches!(
            store.insert_job(&wrong).unwrap_err(),
            StoreError::InvalidInput { .. }
        ));
    }
    // A job of a plan that is not in the database.
    assert_eq!(
        store
            .insert_job(&JobRow::started(jid(2), JobKind::Purge, Some(pid(9)), 5))
            .unwrap_err(),
        StoreError::Constraint(ConstraintKind::ForeignKey)
    );
    store.insert_job(&good).unwrap();
    assert_eq!(
        store.insert_job(&good).unwrap_err(),
        StoreError::Constraint(ConstraintKind::Duplicate)
    );
    assert_eq!(count(&store, "job"), 1);
}

#[test]
fn unfinished_jobs_are_listed_oldest_first() {
    let mut store = Store::open_in_memory().unwrap();
    assert!(store.unfinished_jobs().unwrap().is_empty());
    for (n, kind) in (1u128..).zip(JobKind::ALL) {
        // Started in the opposite order of their IDs.
        let job = JobRow::started(jid(n), kind, None, 100 - u64::try_from(n).unwrap());
        store.insert_job(&job).unwrap();
    }
    store
        .set_job_state(jid(2), JobState::CancelRequested, None)
        .unwrap();
    store.finish_job(jid(3), JobOutcome::Failed, 200).unwrap();
    let open = store.unfinished_jobs().unwrap();
    let ids: Vec<JobId> = open.iter().map(|job| job.id).collect();
    assert_eq!(ids, [jid(5), jid(4), jid(2), jid(1)]);
    assert_eq!(open[0].kind, JobKind::Reconcile);
    assert_eq!(open[2].state, JobState::CancelRequested);
    assert_eq!(open[3].kind, JobKind::Uninstall);
}

#[test]
fn the_texts_of_the_row_enums_go_both_ways() {
    for kind in JobKind::ALL {
        assert_eq!(JobKind::parse(kind.as_str()), Some(kind));
    }
    for kind in ActionKind::ALL {
        assert_eq!(ActionKind::parse(kind.as_str()), Some(kind));
    }
    for outcome in ActionOutcome::ALL {
        assert_eq!(ActionOutcome::parse(outcome.as_str()), Some(outcome));
    }
    assert_eq!(JobKind::parse("Uninstall"), None);
    for kind in [
        PlanKind::Uninstall,
        PlanKind::Cleanup,
        PlanKind::Restore,
        PlanKind::Purge,
    ] {
        assert_eq!(JobKind::from(kind).as_str(), kind.as_str());
    }
    // The action texts are the tags of the plan's canonical form.
    for plan in [uninstall_plan(1), cleanup_plan(2)] {
        let action = &plan.body().actions[0];
        let json = serde_json::to_value(action).unwrap();
        assert_eq!(json["type"], ActionKind::from(action).as_str());
    }
}

// ---- results of actions ----

#[test]
fn action_results_are_written_once_and_read_in_order() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .insert_job(&JobRow::started(jid(1), JobKind::Cleanup, None, 5))
        .unwrap();
    store
        .insert_job(&JobRow::started(jid(2), JobKind::Cleanup, None, 6))
        .unwrap();
    let done = ActionRow {
        action: ActionKind::Quarantine,
        result: ActionOutcome::Done,
        reason: None,
        item: Some(ItemId::from_u128(0xb2)),
    };
    let skipped = ActionRow {
        action: ActionKind::Quarantine,
        result: ActionOutcome::Skipped,
        reason: Some("cross-volume".to_owned()),
        item: None,
    };
    store.record_action(jid(1), 1, &skipped).unwrap();
    store.record_action(jid(1), 0, &done).unwrap();
    store.record_action(jid(2), 0, &skipped).unwrap();
    assert_eq!(
        store.action_results(jid(1)).unwrap(),
        [(0, done.clone()), (1, skipped.clone())]
    );
    assert_eq!(store.action_results(jid(2)).unwrap(), [(0, skipped)]);
    assert!(store.action_results(jid(3)).unwrap().is_empty());

    // A result is not overwritten.
    let failed = ActionRow {
        result: ActionOutcome::Failed,
        ..done.clone()
    };
    assert_eq!(
        store.record_action(jid(1), 0, &failed).unwrap_err(),
        StoreError::Constraint(ConstraintKind::Duplicate)
    );
    assert_eq!(store.action_results(jid(1)).unwrap()[0], (0, done.clone()));
    // No result without its job.
    assert_eq!(
        store.record_action(jid(9), 0, &done).unwrap_err(),
        StoreError::Constraint(ConstraintKind::ForeignKey)
    );
}

#[test]
fn every_kind_and_outcome_of_an_action_can_be_stored() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .insert_job(&JobRow::started(jid(1), JobKind::Cleanup, None, 5))
        .unwrap();
    let mut expected = Vec::new();
    let mut idx = 0;
    for action in ActionKind::ALL {
        for result in ActionOutcome::ALL {
            let row = ActionRow {
                action,
                result,
                reason: Some(format!("{idx}")),
                item: None,
            };
            store.record_action(jid(1), idx, &row).unwrap();
            expected.push((idx, row));
            idx += 1;
        }
    }
    assert_eq!(store.action_results(jid(1)).unwrap(), expected);
}

// ---- the index of the recovery folder ----

#[test]
fn the_recovery_index_is_replaced_as_a_whole() {
    let mut store = Store::open_in_memory().unwrap();
    assert!(store.recovery_items().unwrap().is_empty());

    let mut other = item_row(3, 10);
    other.app = AppKey {
        source: InstallSource::Flatpak,
        scope: Scope::Machine,
        id: AppId::new("org.example.Paint").unwrap(),
    };
    other.category = Category::Data;
    other.state = "needs-attention".to_owned();
    other.original = RelPath::parse("home/.var/app/org.example.Paint").unwrap();
    other.plan = pid(77);
    let first = vec![item_row(2, 30), other.clone(), item_row(1, 30)];
    store.replace_recovery_index(&first).unwrap();
    // Oldest first, then by ID.
    assert_eq!(
        store.recovery_items().unwrap(),
        [other, item_row(1, 30), item_row(2, 30)]
    );

    store.replace_recovery_index(&[item_row(9, 1)]).unwrap();
    assert_eq!(store.recovery_items().unwrap(), [item_row(9, 1)]);

    store.replace_recovery_index(&[]).unwrap();
    assert!(store.recovery_items().unwrap().is_empty());
}

#[test]
fn every_category_source_and_scope_can_be_stored() {
    let mut store = Store::open_in_memory().unwrap();
    let mut rows = Vec::new();
    let mut n = 0u128;
    for source in InstallSource::ALL {
        for scope in [Scope::CurrentUser, Scope::Machine] {
            for category in Category::ALL {
                n += 1;
                let mut row = item_row(n, 5);
                row.app.source = source;
                row.app.scope = scope;
                row.category = category;
                rows.push(row);
            }
        }
    }
    store.replace_recovery_index(&rows).unwrap();
    assert_eq!(store.recovery_items().unwrap(), rows);
}

#[test]
fn a_failed_replace_keeps_the_old_index() {
    let (_dir, path) = temp();
    let mut store = Store::open(&path).unwrap();
    let old = [item_row(1, 5), item_row(2, 6)];
    store.replace_recovery_index(&old).unwrap();

    // The same item twice.
    assert_eq!(
        store
            .replace_recovery_index(&[item_row(7, 1), item_row(8, 1), item_row(7, 2)])
            .unwrap_err(),
        StoreError::Constraint(ConstraintKind::Duplicate)
    );
    assert_eq!(store.recovery_items().unwrap(), old);

    let mut nameless = item_row(9, 1);
    nameless.state = String::new();
    assert!(matches!(
        store
            .replace_recovery_index(&[item_row(8, 1), nameless])
            .unwrap_err(),
        StoreError::InvalidInput { .. }
    ));
    assert_eq!(store.recovery_items().unwrap(), old);

    // Another connection sees the old list too: nothing of the failed tries was committed.
    assert_eq!(Store::open(&path).unwrap().recovery_items().unwrap(), old);
}

#[test]
fn another_connection_never_sees_a_half_replaced_index() {
    let (_dir, path) = temp();
    let mut writer = Store::open(&path).unwrap();
    let even: Vec<_> = (0..300).map(|n| item_row(n * 2, 5)).collect();
    let odd: Vec<_> = (0..200).map(|n| item_row(n * 2 + 1, 5)).collect();
    writer.replace_recovery_index(&even).unwrap();

    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reader = {
        let path = path.clone();
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let store = Store::open(&path).unwrap();
            let mut reads = 0u32;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let items = store.recovery_items().unwrap();
                let odd_ones = items.iter().filter(|i| i.item.as_u128() % 2 == 1).count();
                // Either list as a whole, never a mix and never the empty moment between.
                assert!(
                    (items.len(), odd_ones) == (300, 0) || (items.len(), odd_ones) == (200, 200),
                    "saw {} items, {odd_ones} odd",
                    items.len()
                );
                reads += 1;
            }
            reads
        })
    };
    for round in 0..40 {
        let list = if round % 2 == 0 { &odd } else { &even };
        writer.replace_recovery_index(list).unwrap();
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(reader.join().unwrap() > 0);
}

#[test]
fn a_stored_item_that_cannot_be_read_gives_bad_row() {
    let mut store = Store::open_in_memory().unwrap();
    for (sql, column) in [
        ("UPDATE recovery_item SET item_id = 'short'", "item_id"),
        (
            "UPDATE recovery_item SET app_source = 'floppy'",
            "app_source",
        ),
        ("UPDATE recovery_item SET app_scope = 'world'", "app_scope"),
        ("UPDATE recovery_item SET app_id = ''", "app_id"),
        ("UPDATE recovery_item SET category = 'junk'", "category"),
        (
            "UPDATE recovery_item SET original_path = 'home/../etc'",
            "original_path",
        ),
        ("UPDATE recovery_item SET bytes = -1", "bytes"),
        ("UPDATE recovery_item SET plan_id = 'XYZ'", "plan_id"),
    ] {
        store.replace_recovery_index(&[item_row(1, 5)]).unwrap();
        tamper(&store, sql);
        assert_eq!(
            store.recovery_items().unwrap_err(),
            StoreError::BadRow {
                table: "recovery_item",
                column
            },
            "{sql}"
        );
    }
}

#[test]
fn a_stored_job_that_cannot_be_read_gives_bad_row() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .insert_job(&JobRow::started(jid(1), JobKind::Purge, None, 5))
        .unwrap();
    tamper(&store, "UPDATE job SET kind = 'dance'");
    let expected = StoreError::BadRow {
        table: "job",
        column: "kind",
    };
    assert_eq!(store.job(jid(1)).unwrap_err(), expected);
    assert_eq!(store.unfinished_jobs().unwrap_err(), expected);
}

// ---- removed applications ----

#[test]
fn removed_apps_are_written_once_per_job() {
    let mut store = Store::open_in_memory().unwrap();
    assert!(store.removed_apps().unwrap().is_empty());
    let first = RemovedAppRow {
        app: app(),
        name: "Notes".to_owned(),
        version: Some("1.2".to_owned()),
        verified_at_ms: 50,
        job: jid(1),
    };
    // The same application removed again later, after it was installed again.
    let again = RemovedAppRow {
        version: None,
        verified_at_ms: 20,
        job: jid(2),
        ..first.clone()
    };
    store.record_removed_app(&first).unwrap();
    store.record_removed_app(&again).unwrap();
    assert_eq!(
        store.record_removed_app(&first).unwrap_err(),
        StoreError::Constraint(ConstraintKind::Duplicate)
    );
    assert_eq!(store.removed_apps().unwrap(), [again, first]);
}

// ---- two connections ----

#[test]
fn of_two_connections_only_one_begins_a_plan() {
    let (_dir, path) = temp();
    let mut setup = Store::open(&path).unwrap();
    const PLANS: u128 = 40;
    const THREADS: u128 = 4;
    for n in 1..=PLANS {
        setup.insert_plan(&uninstall_plan(n)).unwrap();
    }
    let barrier = Arc::new(Barrier::new(THREADS as usize));
    let threads: Vec<_> = (0..THREADS)
        .map(|t| {
            let path = path.clone();
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let mut store = Store::open(&path).unwrap();
                barrier.wait();
                let mut won = Vec::new();
                for n in 1..=PLANS {
                    match store.begin_plan(pid(n), jid(t * 1000 + n), CREATED) {
                        Ok(()) => won.push(n),
                        Err(StoreError::PlanNotReady {
                            state: PlanState::Executing,
                        }) => {}
                        Err(other) => panic!("plan {n}: {other:?}"),
                    }
                }
                (t, won)
            })
        })
        .collect();
    let mut winners = std::collections::BTreeMap::new();
    for thread in threads {
        let (t, won) = thread.join().unwrap();
        for n in won {
            assert_eq!(winners.insert(n, t), None, "plan {n} was begun twice");
        }
    }
    assert_eq!(winners.len(), PLANS as usize, "every plan was begun once");
    // The database names the job of the connection that won.
    for (n, t) in winners {
        assert_eq!(
            setup.plan_status(pid(n)).unwrap().unwrap().job,
            Some(jid(t * 1000 + n))
        );
    }
}

#[test]
fn a_second_connection_sees_what_the_first_committed() {
    let (_dir, path) = temp();
    let mut one = Store::open(&path).unwrap();
    let mut two = Store::open(&path).unwrap();
    one.insert_plan(&uninstall_plan(1)).unwrap();
    assert_eq!(two.load_plan(pid(1)).unwrap().unwrap().1, PlanState::Ready);
    two.begin_plan(pid(1), jid(1), CREATED).unwrap();
    assert_eq!(
        one.begin_plan(pid(1), jid(2), CREATED).unwrap_err(),
        StoreError::PlanNotReady {
            state: PlanState::Executing
        }
    );
    two.insert_job(&JobRow::started(
        jid(1),
        JobKind::Uninstall,
        Some(pid(1)),
        CREATED,
    ))
    .unwrap();
    assert_eq!(one.unfinished_jobs().unwrap().len(), 1);
    one.finish_job(jid(1), JobOutcome::Completed, CREATED + 1)
        .unwrap();
    assert!(two.unfinished_jobs().unwrap().is_empty());
}

#[test]
fn a_writer_waits_for_another_and_then_goes_on() {
    let (_dir, path) = temp();
    let mut store = Store::open(&path).unwrap();
    store.insert_plan(&uninstall_plan(1)).unwrap();
    let holder = Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    holder
        .execute("UPDATE plan SET state = 'discarded'", [])
        .unwrap();

    // Reading goes on while the other one writes, and sees the last committed state.
    assert_eq!(
        store.load_plan(pid(1)).unwrap().unwrap().1,
        PlanState::Ready
    );

    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        holder.execute_batch("COMMIT").unwrap();
    });
    let before = Instant::now();
    // It waited, and then saw what the other one had written.
    assert_eq!(
        store.begin_plan(pid(1), jid(1), CREATED).unwrap_err(),
        StoreError::PlanNotReady {
            state: PlanState::Discarded
        }
    );
    assert!(before.elapsed() >= Duration::from_millis(250));
    release.join().unwrap();
}

#[test]
fn an_up_to_date_database_opens_while_another_one_writes() {
    let (_dir, path) = temp();
    let mut first = Store::open(&path).unwrap();
    first.insert_plan(&uninstall_plan(1)).unwrap();
    let holder = Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    holder
        .execute("UPDATE plan SET state = 'discarded'", [])
        .unwrap();
    // Opening takes no write lock, so it does not wait for the five seconds of the timeout.
    let before = Instant::now();
    let second = Store::open(&path).unwrap();
    assert!(before.elapsed() < Duration::from_secs(2));
    assert!(!second.created_now());
    assert_eq!(
        second.load_plan(pid(1)).unwrap().unwrap().1,
        PlanState::Ready
    );
    holder.execute_batch("COMMIT").unwrap();
    assert_eq!(
        second.load_plan(pid(1)).unwrap().unwrap().1,
        PlanState::Discarded
    );
}

#[test]
fn a_writer_that_waits_too_long_gets_busy() {
    let (_dir, path) = temp();
    let mut store = Store::open(&path).unwrap();
    store.insert_plan(&uninstall_plan(1)).unwrap();
    store
        .insert_job(&JobRow::started(jid(1), JobKind::Cleanup, None, 5))
        .unwrap();
    // The real limit is five seconds. The test does not wait that long.
    store
        .connection()
        .busy_timeout(Duration::from_millis(50))
        .unwrap();
    let holder = Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();

    let action = ActionRow {
        action: ActionKind::Purge,
        result: ActionOutcome::Done,
        reason: None,
        item: None,
    };
    let removed = RemovedAppRow {
        app: app(),
        name: "Notes".to_owned(),
        version: None,
        verified_at_ms: 1,
        job: jid(1),
    };
    assert_eq!(
        store.begin_plan(pid(1), jid(1), CREATED).unwrap_err(),
        StoreError::Busy
    );
    assert_eq!(store.discard_plan(pid(1)).unwrap_err(), StoreError::Busy);
    assert_eq!(
        store
            .finish_plan(pid(1), JobOutcome::Failed, 1)
            .unwrap_err(),
        StoreError::Busy
    );
    assert_eq!(store.expire_plans(EXPIRES).unwrap_err(), StoreError::Busy);
    assert_eq!(
        store.insert_plan(&uninstall_plan(2)).unwrap_err(),
        StoreError::Busy
    );
    assert_eq!(
        store
            .insert_job(&JobRow::started(jid(2), JobKind::Cleanup, None, 5))
            .unwrap_err(),
        StoreError::Busy
    );
    assert_eq!(
        store
            .set_job_state(jid(1), JobState::CancelRequested, None)
            .unwrap_err(),
        StoreError::Busy
    );
    assert_eq!(
        store.finish_job(jid(1), JobOutcome::Failed, 1).unwrap_err(),
        StoreError::Busy
    );
    assert_eq!(
        store.record_action(jid(1), 0, &action).unwrap_err(),
        StoreError::Busy
    );
    assert_eq!(
        store.replace_recovery_index(&[item_row(1, 1)]).unwrap_err(),
        StoreError::Busy
    );
    assert_eq!(
        store.record_removed_app(&removed).unwrap_err(),
        StoreError::Busy
    );

    // Nothing was written, and after the other one is done everything works.
    holder.execute_batch("ROLLBACK").unwrap();
    assert_eq!(
        store.plan_status(pid(1)).unwrap().unwrap().state,
        PlanState::Ready
    );
    assert!(store.action_results(jid(1)).unwrap().is_empty());
    store.begin_plan(pid(1), jid(1), CREATED).unwrap();
    store.record_action(jid(1), 0, &action).unwrap();
}

#[test]
fn what_was_committed_is_there_after_the_connection_is_gone() {
    let (_dir, path) = temp();
    {
        let mut store = Store::open(&path).unwrap();
        store.insert_plan(&cleanup_plan(1)).unwrap();
        store.begin_plan(pid(1), jid(1), CREATED).unwrap();
        store
            .insert_job(&JobRow::started(
                jid(1),
                JobKind::Cleanup,
                Some(pid(1)),
                CREATED,
            ))
            .unwrap();
        // The process "dies" here: no finish, the connection is dropped.
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.plans_in_state(PlanState::Executing).unwrap(),
        [pid(1)]
    );
    let open = store.unfinished_jobs().unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].plan, Some(pid(1)));
}

#[test]
fn a_store_can_move_to_another_thread() {
    fn is_send<T: Send>() {}
    is_send::<Store>();
    is_send::<StoreError>();
}

#[test]
fn the_history_lists_the_newest_jobs_first() {
    let mut store = Store::open_in_memory().unwrap();
    for (n, at) in [(1, 100), (2, 300), (3, 200), (4, 300)] {
        store
            .insert_job(&JobRow::started(jid(n), JobKind::Reconcile, None, at))
            .unwrap();
    }
    store
        .finish_job(jid(3), JobOutcome::Completed, 250)
        .unwrap();
    let ids = |jobs: Vec<JobRow>| jobs.into_iter().map(|job| job.id).collect::<Vec<_>>();
    assert_eq!(
        ids(store.recent_jobs(10).unwrap()),
        [jid(4), jid(2), jid(3), jid(1)]
    );
    assert_eq!(ids(store.recent_jobs(2).unwrap()), [jid(4), jid(2)]);
    assert!(store.recent_jobs(0).unwrap().is_empty());
    let finished = store.recent_jobs(10).unwrap().remove(2);
    assert_eq!(finished.outcome, Some(JobOutcome::Completed));
    assert_eq!(finished.finished_at_ms, Some(250));
}
