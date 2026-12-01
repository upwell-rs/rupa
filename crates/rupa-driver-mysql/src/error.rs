//! The driver's error type.

use mysql::DriverError;
use rupa_core::{ConnectionKind, ErrorKind, TimeoutKind};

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
        mysql::Error::MySqlError(e) => rupa_sql::error_kind::mysql(e.code, &e.state),
        mysql::Error::IoError(e) => rupa_sql::error_kind::io(e.kind()),
        mysql::Error::DriverError(e) => driver_kind(e),
        #[cfg(feature = "tls-rustls")]
        mysql::Error::TlsError(_) => ErrorKind::Connection(ConnectionKind::Tls),
        mysql::Error::CodecError(_) => ErrorKind::Connection(ConnectionKind::Any),
        _ => ErrorKind::Other,
    }
}

/// What the client itself saw go wrong.
fn driver_kind(e: &DriverError) -> ErrorKind {
    match e {
        DriverError::ConnectTimeout => ErrorKind::Timeout(TimeoutKind::Connect),
        DriverError::Timeout => ErrorKind::Timeout(TimeoutKind::Pool),
        DriverError::CouldNotConnect(_) => ErrorKind::Connection(ConnectionKind::Refused),
        DriverError::TlsNotSupported => ErrorKind::Connection(ConnectionKind::Tls),
        DriverError::UnknownAuthPlugin(_)
        | DriverError::OldMysqlPasswordDisabled
        | DriverError::CleartextPluginDisabled => ErrorKind::Connection(ConnectionKind::Auth),
        _ => ErrorKind::Other,
    }
}
