//! What can go wrong in the index.

use rusqlite::ErrorCode;
use rusqlite::ffi;
use spidercleaner_core::{PlanError, PlanState, TransitionError};

/// Which rule of the schema a write broke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintKind {
    /// The row is there already.
    Duplicate,
    /// The row names a plan or job that is not there.
    ForeignKey,
    /// A value the schema does not allow.
    Check,
    NotNull,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// The file or its folder cannot be opened: missing folder, no rights, or the path is a link.
    #[error("the database cannot be opened: {message}")]
    CannotOpen { message: String },
    #[error("the file is not an SQLite database")]
    NotADatabase,
    #[error("the database is damaged: {detail}")]
    Corrupt { detail: String },
    /// An SQLite database, but not one this program made. It is left as it is.
    #[error("the database was not made by SpiderCleaner")]
    NotOurDatabase,
    #[error("the database has schema version {found}, this program knows up to {supported}")]
    SchemaTooNew { found: u32, supported: u32 },
    #[error("migration {version} failed: {cause}")]
    Migration {
        version: u32,
        cause: Box<StoreError>,
    },
    /// Another connection held the database for longer than the busy timeout.
    #[error("the database is in use by another connection")]
    Busy,
    /// The disk is full, or the user's quota is. The write did not happen.
    #[error("the disk is full")]
    Full,
    #[error("there is no such plan")]
    UnknownPlan,
    #[error("there is no such job")]
    UnknownJob,
    /// The plan cannot be started. `state` is the state it has now.
    #[error("the plan is not ready, it is {state:?}")]
    PlanNotReady { state: PlanState },
    #[error(transparent)]
    Transition(#[from] TransitionError),
    /// The stored plan did not pass the checks of `Plan::from_stored`, or cannot start now.
    #[error("the stored plan was refused: {0}")]
    Plan(#[from] PlanError),
    /// A stored value cannot be read as what its column holds.
    #[error("unreadable value in {table}.{column}")]
    BadRow {
        table: &'static str,
        column: &'static str,
    },
    /// A value given by the caller cannot be stored.
    #[error("cannot store this value: {what}")]
    InvalidInput { what: &'static str },
    #[error("the write breaks a rule of the schema: {0:?}")]
    Constraint(ConstraintKind),
    #[error("SQLite error {code:?}: {message}")]
    Sqlite { code: Option<i32>, message: String },
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        let rusqlite::Error::SqliteFailure(failure, text) = &error else {
            return StoreError::Sqlite {
                code: None,
                message: error.to_string(),
            };
        };
        let message = text.clone().unwrap_or_else(|| failure.to_string());
        let extended = failure.extended_code.get();
        match failure.code {
            ErrorCode::NotADatabase => StoreError::NotADatabase,
            ErrorCode::DatabaseCorrupt => StoreError::Corrupt { detail: message },
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => StoreError::Busy,
            ErrorCode::DiskFull => StoreError::Full,
            // The file SQLite shares between its connections could not be made larger. That
            // is what a start on a disk without a free byte answers, before any write.
            ErrorCode::SystemIoFailure if extended == ffi::SQLITE_IOERR_SHMSIZE => StoreError::Full,
            // The same on Windows, where SQLite makes that file larger by setting its length
            // (`winShmMap` calls `winHandleTruncate`) and answers with the code of a failed
            // truncate. Seen on a full NTFS volume: a start answered 1546. Only on Windows:
            // elsewhere this code is a truncate that failed for another reason.
            ErrorCode::SystemIoFailure
                if cfg!(windows) && extended == ffi::SQLITE_IOERR_TRUNCATE =>
            {
                StoreError::Full
            }
            ErrorCode::CannotOpen => StoreError::CannotOpen { message },
            ErrorCode::ConstraintViolation => StoreError::Constraint(match extended {
                ffi::SQLITE_CONSTRAINT_PRIMARYKEY
                | ffi::SQLITE_CONSTRAINT_UNIQUE
                | ffi::SQLITE_CONSTRAINT_ROWID => ConstraintKind::Duplicate,
                ffi::SQLITE_CONSTRAINT_FOREIGNKEY => ConstraintKind::ForeignKey,
                ffi::SQLITE_CONSTRAINT_CHECK | ffi::SQLITE_CONSTRAINT_DATATYPE => {
                    ConstraintKind::Check
                }
                ffi::SQLITE_CONSTRAINT_NOTNULL => ConstraintKind::NotNull,
                _ => ConstraintKind::Other,
            }),
            _ => StoreError::Sqlite {
                code: Some(extended),
                message,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_has_its_own_error() {
        let full = rusqlite::Error::SqliteFailure(
            ffi::Error::new(ffi::SQLITE_FULL),
            Some("database or disk is full".into()),
        );
        assert_eq!(StoreError::from(full), StoreError::Full);
        // What opening a database answers when the disk has no room for its shared file.
        let no_room = rusqlite::Error::SqliteFailure(
            ffi::Error::new(ffi::SQLITE_IOERR_SHMSIZE),
            Some("disk I/O error".into()),
        );
        assert_eq!(StoreError::from(no_room), StoreError::Full);
        // What the same start answers on Windows: the shared file could not be given its
        // length. On the other systems this code is not a full disk.
        let no_length = rusqlite::Error::SqliteFailure(
            ffi::Error::new(ffi::SQLITE_IOERR_TRUNCATE),
            Some("disk I/O error".into()),
        );
        if cfg!(windows) {
            assert_eq!(StoreError::from(no_length), StoreError::Full);
        } else {
            assert!(matches!(no_length.into(), StoreError::Sqlite { .. }));
        }
        // Another I/O error is not a full disk.
        let other = rusqlite::Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_IOERR_READ), None);
        assert!(matches!(other.into(), StoreError::Sqlite { .. }));
        let busy = rusqlite::Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_BUSY), None);
        assert_eq!(StoreError::from(busy), StoreError::Busy);
    }
}
