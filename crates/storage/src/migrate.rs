//! The schema and how it gets into a database.
//!
//! The schema version is `PRAGMA user_version`. Each migration runs in one write transaction
//! together with the version change and its line in `schema_migration`, so a database is never
//! left between two versions.

use crate::error::StoreError;
use rusqlite::{Connection, TransactionBehavior, params};

/// One step of the schema. Versions start at 1 and grow by one.
pub(crate) struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

pub(crate) const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    name: "initial",
    sql: include_str!("../migrations/0001_initial.sql"),
}];

/// The newest schema this program knows.
pub const SCHEMA_VERSION: u32 = 1;

/// `PRAGMA application_id` of our databases: the letters "SCL1". It tells our file from any
/// other SQLite file that happens to lie at the same path.
pub const APPLICATION_ID: i32 = 0x5343_4C31;

/// The history of the schema: which step ran when. Not part of a numbered migration, because
/// the runner itself writes to it.
const HISTORY_TABLE: &str = "CREATE TABLE IF NOT EXISTS schema_migration (version INTEGER PRIMARY KEY, \
     name TEXT NOT NULL, applied_at_ms INTEGER NOT NULL) STRICT;";

pub(crate) fn user_version(conn: &Connection) -> Result<u32, StoreError> {
    let raw: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    u32::try_from(raw).map_err(|_| StoreError::Corrupt {
        detail: "the schema version is negative".to_owned(),
    })
}

/// Brings the database to the last version of `list`. Steps that are already in are left out,
/// also when another process put them in a moment ago.
pub(crate) fn migrate(conn: &mut Connection, list: &[Migration]) -> Result<(), StoreError> {
    for step in list {
        // A plain read first. A database that is up to date is opened without the write lock,
        // so opening never has to wait for a process that is writing.
        if user_version(conn)? >= step.version {
            continue;
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Read again inside the write transaction: nobody else can change it now.
        let have = user_version(&tx)?;
        if have >= step.version {
            continue;
        }
        // On an error the transaction is dropped, which rolls everything back.
        apply(&tx, step, have).map_err(|cause| StoreError::Migration {
            version: step.version,
            cause: Box::new(cause),
        })?;
        tx.commit()?;
    }
    Ok(())
}

fn apply(tx: &Connection, step: &Migration, have: u32) -> Result<(), StoreError> {
    if have.checked_add(1) != Some(step.version) {
        return Err(StoreError::Corrupt {
            detail: "a schema version is missing between two migrations".to_owned(),
        });
    }
    if have == 0 {
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
    }
    tx.execute_batch(HISTORY_TABLE)?;
    tx.execute_batch(step.sql)?;
    tx.execute(
        "INSERT INTO schema_migration (version, name, applied_at_ms) \
         VALUES (?1, ?2, CAST(unixepoch('subsec') * 1000 AS INTEGER))",
        params![step.version, step.name],
    )?;
    tx.pragma_update(None, "user_version", step.version)?;
    Ok(())
}
