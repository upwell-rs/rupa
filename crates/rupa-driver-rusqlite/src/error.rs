//! The driver's error type.

/// SQLite ignores `PRAGMA foreign_keys` while a transaction is open, so the
/// setting the caller asked for did not take effect.
#[derive(Debug, thiserror::Error)]
#[error("foreign key enforcement can't change while a transaction is open on the connection")]
#[must_use]
pub struct ForeignKeysUnchanged;

rupa_sql::driver_error! {
    /// Everything that can go wrong running a statement on SQLite.
    pub enum SqliteError {
        /// SQLite reported an error.
        Db(rusqlite::Error),
        /// A migration connection was used outside a runner-owned artifact transaction.
        #[cfg(feature = "migrations")]
        Migration(rupa_migrate::StateError),
        /// Foreign key enforcement could not change.
        ForeignKeys(ForeignKeysUnchanged),
    }
    kind = |e: &rusqlite::Error| match e {
        rusqlite::Error::SqliteFailure(e, _) => rupa_sql::error_kind::sqlite(e.extended_code),
        _ => rupa_core::ErrorKind::Other,
    };
}
