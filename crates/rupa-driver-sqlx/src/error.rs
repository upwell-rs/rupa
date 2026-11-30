use rupa_core::ErrorKind;
use sqlx::error::DatabaseError as SqlxDatabaseError;

rupa_sql::driver_error! {
    /// Everything that can go wrong running a statement through sqlx.
    pub enum SqlxError {
        /// sqlx (or the database) reported an error.
        Db(sqlx::Error),
        /// A migration connection was used outside a runner-owned migration body.
        #[cfg(feature = "migrations")]
        Migration(rupa_migrate::StateError),
    }
    // Only an error the database sent back carries its answer.
    outcome_unknown = |e: &sqlx::Error| e.as_database_error().is_none();
    kind = kind;
}

/// The database's own error code, mapped as the native drivers map it, or
/// what sqlx saw of the connection.
fn kind(e: &sqlx::Error) -> ErrorKind {
    match e {
        sqlx::Error::Database(db) => database_kind(db.as_ref()),
        sqlx::Error::PoolTimedOut => ErrorKind::Timeout,
        sqlx::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => ErrorKind::Timeout,
        sqlx::Error::Io(_)
        | sqlx::Error::Tls(_)
        | sqlx::Error::Protocol(_)
        | sqlx::Error::PoolClosed
        | sqlx::Error::WorkerCrashed => ErrorKind::Connection,
        _ => ErrorKind::Other,
    }
}

/// sqlx exposes SQLite's extended result code only as text, so it is
/// parsed back; the other databases keep theirs typed.
fn database_kind(db: &dyn SqlxDatabaseError) -> ErrorKind {
    #[cfg(feature = "postgres")]
    if let Some(e) = db.try_downcast_ref::<sqlx::postgres::PgDatabaseError>() {
        return rupa_sql::error_kind::postgres(e.code());
    }

    #[cfg(feature = "mysql")]
    if let Some(e) = db.try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>() {
        return rupa_sql::error_kind::mysql(e.number());
    }

    #[cfg(feature = "_sqlite")]
    if db.try_downcast_ref::<sqlx::sqlite::SqliteError>().is_some() {
        return db
            .code()
            .and_then(|code| code.parse().ok())
            .map_or(ErrorKind::Other, rupa_sql::error_kind::sqlite);
    }

    match db.kind() {
        sqlx::error::ErrorKind::UniqueViolation => ErrorKind::UniqueViolation,
        sqlx::error::ErrorKind::ForeignKeyViolation => ErrorKind::ForeignKeyViolation,
        _ => ErrorKind::Other,
    }
}

impl SqlxError {
    /// The sqlx error, if the database or the connection failed.
    pub fn as_sqlx(&self) -> Option<&sqlx::Error> {
        match self {
            SqlxError::Db(e) => Some(e),
            _ => None,
        }
    }

    /// Whether the connection is unusable after this error (I/O, TLS or
    /// protocol failures), so a pool must not hand it out again.
    pub fn is_fatal(&self) -> bool {
        matches!(
            self,
            SqlxError::Db(
                sqlx::Error::Io(_)
                    | sqlx::Error::Tls(_)
                    | sqlx::Error::Protocol(_)
                    | sqlx::Error::WorkerCrashed
            )
        )
    }
}
