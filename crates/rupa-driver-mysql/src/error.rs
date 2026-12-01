//! The driver's error type.

use mysql::DriverError;
use rupa_core::ErrorKind;

rupa_sql::driver_error! {
    /// Everything that can go wrong running a statement on MySQL.
    pub enum MySqlError {
        /// MySQL reported an error.
        Db(mysql::Error),
        /// A migration connection was used outside a runner-owned attempt body.
        #[cfg(feature = "migrations")]
        Migration(rupa_migrate::StateError),
    }
    // Only an error the server sent back carries its answer.
    outcome_unknown = |e: &mysql::Error| !matches!(e, mysql::Error::MySqlError(_));
    kind = kind;
}

/// The server's error number, or what the client saw of the connection.
fn kind(e: &mysql::Error) -> ErrorKind {
    match e {
        mysql::Error::MySqlError(e) => rupa_sql::error_kind::mysql(e.code),
        mysql::Error::IoError(e) if e.kind() == std::io::ErrorKind::TimedOut => ErrorKind::Timeout,
        mysql::Error::DriverError(DriverError::ConnectTimeout | DriverError::Timeout) => {
            ErrorKind::Timeout
        }
        mysql::Error::IoError(_)
        | mysql::Error::CodecError(_)
        | mysql::Error::DriverError(DriverError::CouldNotConnect(_)) => ErrorKind::Connection,
        _ => ErrorKind::Other,
    }
}
