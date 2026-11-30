//! The [`ErrorKind`] of a database's own error codes, written once per
//! dialect, so the native and the sqlx drivers of one database classify
//! alike.

use rupa_core::ErrorKind;

#[cfg(test)]
mod tests;

/// The kind of a PostgreSQL error, by SQLSTATE.
///
/// | SQLSTATE | kind |
/// |---|---|
/// | `23505` unique_violation | [`UniqueViolation`](ErrorKind::UniqueViolation) |
/// | `23503` foreign_key_violation | [`ForeignKeyViolation`](ErrorKind::ForeignKeyViolation) |
/// | `55P03` lock_not_available (`lock_timeout`), `57014` query_canceled (`statement_timeout`) | [`Timeout`](ErrorKind::Timeout) |
/// | `25P03` idle_in_transaction_session_timeout, `25P04` transaction_timeout (PostgreSQL 17), `57P05` idle_session_timeout: timeouts that end the session | [`Timeout`](ErrorKind::Timeout) |
/// | class `08` (connection exception), `57P01`–`57P03` (shutdown, cannot connect now), `53300` too_many_connections | [`Connection`](ErrorKind::Connection) |
/// | anything else | [`Other`](ErrorKind::Other) |
pub fn postgres(sqlstate: &str) -> ErrorKind {
    match sqlstate {
        "23505" => ErrorKind::UniqueViolation,
        "23503" => ErrorKind::ForeignKeyViolation,
        "55P03" | "57014" | "25P03" | "25P04" | "57P05" => ErrorKind::Timeout,
        "57P01" | "57P02" | "57P03" | "53300" => ErrorKind::Connection,
        code if code.starts_with("08") => ErrorKind::Connection,
        _ => ErrorKind::Other,
    }
}

/// The kind of a MySQL (or MariaDB) server error, by error number.
///
/// | error | kind |
/// |---|---|
/// | 1022, 1062, 1169, 1586, 1859 (duplicate key or entry) | [`UniqueViolation`](ErrorKind::UniqueViolation) |
/// | 1216, 1217, 1451, 1452, 1834 (no referenced row, row is referenced) | [`ForeignKeyViolation`](ErrorKind::ForeignKeyViolation) |
/// | 1205 lock wait timeout, 3024 (MySQL) and 1969 (MariaDB) statement timeout | [`Timeout`](ErrorKind::Timeout) |
/// | 1040 too many connections, 1053 server shutdown, 1158–1161 network errors, 4031 disconnected for inactivity | [`Connection`](ErrorKind::Connection) |
/// | anything else | [`Other`](ErrorKind::Other) |
pub fn mysql(code: u16) -> ErrorKind {
    match code {
        1022 | 1062 | 1169 | 1586 | 1859 => ErrorKind::UniqueViolation,
        1216 | 1217 | 1451 | 1452 | 1834 => ErrorKind::ForeignKeyViolation,
        1205 | 1969 | 3024 => ErrorKind::Timeout,
        1040 | 1053 | 1158..=1161 | 4031 => ErrorKind::Connection,
        _ => ErrorKind::Other,
    }
}

/// The kind of an SQLite error, by extended result code.
///
/// | result code | kind |
/// |---|---|
/// | `SQLITE_CONSTRAINT_PRIMARYKEY` (1555), `SQLITE_CONSTRAINT_UNIQUE` (2067) | [`UniqueViolation`](ErrorKind::UniqueViolation) |
/// | `SQLITE_CONSTRAINT_FOREIGNKEY` (787) | [`ForeignKeyViolation`](ErrorKind::ForeignKeyViolation) |
/// | `SQLITE_BUSY` (5) and its extended codes (the busy timeout ran out) | [`Timeout`](ErrorKind::Timeout) |
/// | `SQLITE_CANTOPEN` (14) and its extended codes | [`Connection`](ErrorKind::Connection) |
/// | anything else | [`Other`](ErrorKind::Other) |
pub fn sqlite(extended_code: i32) -> ErrorKind {
    const BUSY: i32 = 5;
    const CANTOPEN: i32 = 14;

    match extended_code {
        1555 | 2067 => ErrorKind::UniqueViolation,
        787 => ErrorKind::ForeignKeyViolation,
        code if code & 0xff == BUSY => ErrorKind::Timeout,
        code if code & 0xff == CANTOPEN => ErrorKind::Connection,
        _ => ErrorKind::Other,
    }
}
