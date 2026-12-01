//! The driver's error type.

rupa_sql::driver_error! {
    /// Everything that can go wrong running a statement on SQLite.
    pub enum SqliteError {
        /// SQLite reported an error.
        Db(rusqlite::Error),
        /// A migration connection was used outside a runner-owned artifact transaction.
        #[cfg(feature = "migrations")]
        Migration(rupa_migrate::StateError),
    }
    kind = |e: &rusqlite::Error| match e {
        rusqlite::Error::SqliteFailure(e, _) => rupa_sql::error_kind::sqlite(e.extended_code),
        _ => rupa_core::ErrorKind::Other,
    };
}
