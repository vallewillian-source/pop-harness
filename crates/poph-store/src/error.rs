use poph_types::DomainError;
use rusqlite::ffi;
use thiserror::Error;

pub type TransitionOutcome<T> = Result<T, StoreError>;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error(transparent)]
    Domain(#[from] DomainError),

    #[error("database: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("database writer closed: no write is accepted")]
    WriterClosed,

    #[error("could not open the database {path}: {reason}")]
    OpenFailed { path: String, reason: String },

    #[error("internal storage error: {0}")]
    Internal(String),

    #[error(
        "publication operation {operation_id} was already used with a different reviewed input"
    )]
    PublicationKeyReused { operation_id: String },

    #[error("the organization already has {current} flows and the cap is {cap}")]
    FlowLimitPerOrg { current: u64, cap: u64 },
}

impl StoreError {
    pub fn is_version_conflict(&self) -> bool {
        matches!(
            self,
            StoreError::Domain(DomainError::VersionConflict { .. })
        )
    }

    pub fn is_not_found(&self) -> bool {
        matches!(self, StoreError::Domain(DomainError::NotFound { .. }))
    }

    pub(crate) fn from_write_with(
        field: &'static str,
        columns: &[(&str, &'static str)],
        error: rusqlite::Error,
    ) -> Self {
        let rusqlite::Error::SqliteFailure(failure, message) = &error else {
            return StoreError::Sqlite(error);
        };
        let message = message.as_deref().unwrap_or("");
        let (field, reason) = match failure.extended_code {
            ffi::SQLITE_CONSTRAINT_UNIQUE | ffi::SQLITE_CONSTRAINT_PRIMARYKEY => {
                (field, "a record with this value already exists in this org")
            }
            ffi::SQLITE_CONSTRAINT_CHECK => (
                column_field(message, columns).unwrap_or(field),
                "value outside the range or the allowed list for this field",
            ),
            ffi::SQLITE_CONSTRAINT_NOTNULL => (
                column_field(message, columns).unwrap_or(field),
                "required field, it cannot be empty",
            ),
            ffi::SQLITE_CONSTRAINT_FOREIGNKEY => {
                (field, "points to a record that does not exist in this org")
            }
            _ => return StoreError::Sqlite(error),
        };
        StoreError::Domain(DomainError::Validation {
            field,
            reason: reason.to_owned(),
        })
    }

    pub(crate) fn from_write(field: &'static str, error: rusqlite::Error) -> Self {
        Self::from_write_with(field, &[], error)
    }
}

fn column_field(message: &str, columns: &[(&str, &'static str)]) -> Option<&'static str> {
    let words: Vec<&str> = message
        .split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .collect();
    columns
        .iter()
        .find(|(column, _)| words.contains(column))
        .map(|(_, field)| *field)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn database() -> Connection {
        let conn = Connection::open_in_memory().expect("opens the in-memory database");
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE countries (id TEXT PRIMARY KEY NOT NULL);
             CREATE TABLE items (
                 id       TEXT PRIMARY KEY NOT NULL,
                 slug     TEXT NOT NULL,
                 name     TEXT NOT NULL,
                 span     INTEGER NOT NULL CHECK (span BETWEEN 1 AND 50),
                 parent_id TEXT REFERENCES countries (id)
             );
             CREATE UNIQUE INDEX ux_items_slug ON items (slug);",
        )
        .expect("creates the test tables");
        conn
    }

    fn database_error(conn: &Connection, sql: &str) -> rusqlite::Error {
        conn.execute(sql, [])
            .expect_err("the database should refuse the write")
    }

    fn validation(error: StoreError) -> (&'static str, String) {
        match error {
            StoreError::Domain(DomainError::Validation { field, reason }) => (field, reason),
            other => panic!("expected field validation, got {other:?}"),
        }
    }

    #[test]
    fn repeated_unique_stays_duplicate_in_caller_field() {
        let conn = database();
        conn.execute("INSERT INTO items VALUES ('a', 'x', 'A', 1, NULL)", [])
            .unwrap();
        let error = database_error(&conn, "INSERT INTO items VALUES ('b', 'x', 'B', 1, NULL)");
        let (field, reason) = validation(StoreError::from_write_with("slug", &[], error));
        assert_eq!(field, "slug");
        assert_eq!(
            reason,
            "a record with this value already exists in this org"
        );
    }

    #[test]
    fn check_violates_range_and_names_column_field_even_with_other_default_field() {
        let conn = database();
        let error = database_error(&conn, "INSERT INTO items VALUES ('a', 'x', 'A', 99, NULL)");
        let columns = [("span", "response_span")];
        let (field, reason) = validation(StoreError::from_write_with("slug", &columns, error));
        assert_eq!(field, "response_span");
        assert_eq!(
            reason,
            "value outside the range or the allowed list for this field"
        );
    }

    #[test]
    fn check_without_known_column_falls_back_to_caller_field() {
        let conn = database();
        let error = database_error(&conn, "INSERT INTO items VALUES ('a', 'x', 'A', 99, NULL)");
        let (field, _) = validation(StoreError::from_write("slug", error));
        assert_eq!(field, "slug");
    }

    #[test]
    fn not_null_names_column_and_says_it_is_required() {
        let conn = database();
        let error = database_error(
            &conn,
            "INSERT INTO items (id, slug, span) VALUES ('a', 'x', 1)",
        );
        let columns = [("name", "name")];
        let (field, reason) = validation(StoreError::from_write_with("slug", &columns, error));
        assert_eq!(field, "name");
        assert_eq!(reason, "required field, it cannot be empty");
    }

    #[test]
    fn foreign_key_says_record_does_not_exist_in_this_org() {
        let conn = database();
        let error = database_error(
            &conn,
            "INSERT INTO items VALUES ('a', 'x', 'A', 1, 'parent-that-does-not-exist')",
        );
        let (field, reason) = validation(StoreError::from_write("parent", error));
        assert_eq!(field, "parent");
        assert_eq!(reason, "points to a record that does not exist in this org");
    }

    #[test]
    fn other_constraint_keeps_raw_database_error() {
        let conn = database();
        conn.execute_batch(
            "CREATE TRIGGER refuses BEFORE INSERT ON items
             BEGIN SELECT RAISE(ABORT, 'refused by the trigger'); END;",
        )
        .unwrap();
        let error = database_error(&conn, "INSERT INTO items VALUES ('a', 'x', 'A', 1, NULL)");
        assert_eq!(
            error.sqlite_extended_error_code(),
            Some(ffi::SQLITE_CONSTRAINT_TRIGGER)
        );
        assert!(matches!(
            StoreError::from_write("slug", error),
            StoreError::Sqlite(_)
        ));
    }

    #[test]
    fn extended_codes_used_in_mapping_are_the_sqlite_ones() {
        assert_eq!(ffi::SQLITE_CONSTRAINT_CHECK, 275);
        assert_eq!(ffi::SQLITE_CONSTRAINT_NOTNULL, 1299);
        assert_eq!(ffi::SQLITE_CONSTRAINT_FOREIGNKEY, 787);
        assert_eq!(ffi::SQLITE_CONSTRAINT_UNIQUE, 2067);
    }
}
