//! The [`ErrorKind`] of a database's own error codes, written once per
//! dialect, so the native and the sqlx drivers of one database classify
//! alike.
//!
//! Each table maps the codes it knows to a precise cause, and the rest of a
//! known group to that group's `Any`, so an unknown code still lands in the
//! right group.

use rupa_core::{ConflictKind, ConnectionKind, ConstraintKind, ErrorKind, TimeoutKind};

#[cfg(test)]
mod tests;

/// The kind of a PostgreSQL error, by SQLSTATE. `message` is read only for
/// `57014`, the one code PostgreSQL shares between a statement timeout and
/// a cancel request, and for `21000`, which it shares between a scalar
/// subquery's extra rows and an upsert updating a row twice.
///
/// | SQLSTATE | kind |
/// |---|---|
/// | `23505` unique_violation | `Constraint(Unique)` |
/// | `23503` foreign_key_violation, `23001` restrict_violation | `Constraint(ForeignKey)` |
/// | `23502` not_null_violation | `Constraint(NotNull)` |
/// | `23514` check_violation | `Constraint(Check)` |
/// | `23P01` exclusion_violation | `Constraint(Exclusion)` |
/// | other class `23`, `40002` transaction_integrity_constraint_violation | `Constraint(Any)` |
/// | `40P01` deadlock_detected | `Conflict(Deadlock)` |
/// | `40001` serialization_failure | `Conflict(Serialization)` |
/// | other class `40` | `Conflict(Any)` |
/// | `08001`, `08004` (could not connect, rejected), `57P03` cannot_connect_now | `Connection(Refused)` |
/// | `08003`, `08006` (no or failed connection), `57P01` admin_shutdown, `57P02` crash_shutdown, `57P04` database_dropped | `Connection(Closed)` |
/// | `53300` too_many_connections | `Connection(TooManyConnections)` |
/// | class `28` (invalid authorization, `28P01` invalid_password) | `Connection(Auth)` |
/// | other class `08`, other class `57` | `Connection(Any)` |
/// | `57014` "canceling statement due to statement timeout" | `Timeout(Statement)` |
/// | `57014` "canceling statement due to user request" | `Cancelled` |
/// | `57014` with another message (another cause, or a translated one) | `Timeout(Any)` |
/// | `55P03` lock_not_available (`lock_timeout`, `NOWAIT`) | `Timeout(Lock)` |
/// | `25P04` transaction_timeout (PostgreSQL 17) | `Timeout(Transaction)` |
/// | `25P03` idle_in_transaction_session_timeout | `Timeout(IdleInTransaction)` |
/// | `57P05` idle_session_timeout | `Timeout(IdleSession)` |
/// | `21000` "more than one row returned by a subquery used as an expression" | `TooManyRows` |
/// | anything else, including `40003` statement_completion_unknown | `Other` |
///
/// `40003` is left out of `Conflict` because running a statement whose
/// completion is unknown again may apply it twice.
pub fn postgres(sqlstate: &str, message: &str) -> ErrorKind {
    match sqlstate {
        "23505" => ErrorKind::Constraint(ConstraintKind::Unique),
        "23503" | "23001" => ErrorKind::Constraint(ConstraintKind::ForeignKey),
        "23502" => ErrorKind::Constraint(ConstraintKind::NotNull),
        "23514" => ErrorKind::Constraint(ConstraintKind::Check),
        "23P01" => ErrorKind::Constraint(ConstraintKind::Exclusion),
        "40002" => ErrorKind::Constraint(ConstraintKind::Any),
        "40P01" => ErrorKind::Conflict(ConflictKind::Deadlock),
        "40001" => ErrorKind::Conflict(ConflictKind::Serialization),
        "40003" => ErrorKind::Other,
        "08001" | "08004" | "57P03" => ErrorKind::Connection(ConnectionKind::Refused),
        "08003" | "08006" | "57P01" | "57P02" | "57P04" => {
            ErrorKind::Connection(ConnectionKind::Closed)
        }
        "53300" => ErrorKind::Connection(ConnectionKind::TooManyConnections),
        "57014" => query_canceled(message),
        "55P03" => ErrorKind::Timeout(TimeoutKind::Lock),
        "25P04" => ErrorKind::Timeout(TimeoutKind::Transaction),
        "25P03" => ErrorKind::Timeout(TimeoutKind::IdleInTransaction),
        "57P05" => ErrorKind::Timeout(TimeoutKind::IdleSession),
        "21000" if message == "more than one row returned by a subquery used as an expression" => {
            ErrorKind::TooManyRows
        }
        _ => match sqlstate.get(..2) {
            Some("23") => ErrorKind::Constraint(ConstraintKind::Any),
            Some("40") => ErrorKind::Conflict(ConflictKind::Any),
            Some("28") => ErrorKind::Connection(ConnectionKind::Auth),
            Some("08" | "57") => ErrorKind::Connection(ConnectionKind::Any),
            _ => ErrorKind::Other,
        },
    }
}

/// `57014` query_canceled, told apart by PostgreSQL's English message.
fn query_canceled(message: &str) -> ErrorKind {
    match message {
        "canceling statement due to statement timeout" => {
            ErrorKind::Timeout(TimeoutKind::Statement)
        }
        "canceling statement due to user request" => ErrorKind::Cancelled,
        _ => ErrorKind::Timeout(TimeoutKind::Any),
    }
}

/// The kind of a MySQL (or MariaDB) server error, by error number, with its
/// SQLSTATE for the numbers the two servers use differently and for the
/// group of an unknown number.
///
/// | error | kind |
/// |---|---|
/// | 1022, 1062, 1169, 1586, 1859 (duplicate key or entry) | `Constraint(Unique)` |
/// | 1216, 1217, 1451, 1452, 1834 (no referenced row, row is referenced) | `Constraint(ForeignKey)` |
/// | 1048 bad null, 1263 NULL to NOT NULL, 1364 no default for field | `Constraint(NotNull)` |
/// | 3819 check constraint violated (MySQL), 4025 constraint failed (MariaDB, SQLSTATE `23000`) | `Constraint(Check)` |
/// | 1213 lock deadlock, 1614 XA deadlock, 3058 user-level lock deadlock | `Conflict(Deadlock)` |
/// | 1020 record changed since last read (MariaDB snapshot isolation) | `Conflict(Serialization)` |
/// | other SQLSTATE class `40` (e.g. 3101 rolled back during commit) | `Conflict(Any)` |
/// | 1129 host blocked, 1130 host not allowed | `Connection(Refused)` |
/// | 1053 shutdown, 1080 forcing close, 1152 and 1184 aborted connection, 1927 connection killed (MariaDB, SQLSTATE `70100`), 3169 session killed | `Connection(Closed)` |
/// | 1040 too many connections, 1203 too many user connections | `Connection(TooManyConnections)` |
/// | 1045 access denied, 1251 unsupported authentication protocol | `Connection(Auth)` |
/// | 3159 secure transport required | `Connection(Tls)` |
/// | 1158–1161 network read and write errors, other SQLSTATE class `08` | `Connection(Any)` |
/// | 1317 query execution was interrupted (`KILL QUERY`) | `Cancelled` |
/// | 3024 (MySQL) and 1969 (MariaDB) statement timeout | `Timeout(Statement)` |
/// | 1205 lock wait timeout, 3572 lock `NOWAIT` | `Timeout(Lock)` |
/// | 4031 disconnected for inactivity (MySQL) | `Timeout(IdleSession)` |
/// | 1242 subquery returns more than one row | `TooManyRows` |
/// | anything else | `Other` |
///
/// MariaDB uses 4031 for a missing referenced trigger, with the same
/// SQLSTATE; that DDL error is misread as `Timeout(IdleSession)`.
pub fn mysql(code: u16, sqlstate: &str) -> ErrorKind {
    match code {
        1022 | 1062 | 1169 | 1586 | 1859 => ErrorKind::Constraint(ConstraintKind::Unique),
        1216 | 1217 | 1451 | 1452 | 1834 => ErrorKind::Constraint(ConstraintKind::ForeignKey),
        1048 | 1263 | 1364 => ErrorKind::Constraint(ConstraintKind::NotNull),
        3819 => ErrorKind::Constraint(ConstraintKind::Check),
        4025 if sqlstate == "23000" => ErrorKind::Constraint(ConstraintKind::Check),
        1213 | 1614 | 3058 => ErrorKind::Conflict(ConflictKind::Deadlock),
        1020 => ErrorKind::Conflict(ConflictKind::Serialization),
        1129 | 1130 => ErrorKind::Connection(ConnectionKind::Refused),
        1053 | 1080 | 1152 | 1184 | 3169 => ErrorKind::Connection(ConnectionKind::Closed),
        1927 if sqlstate == "70100" => ErrorKind::Connection(ConnectionKind::Closed),
        1040 | 1203 => ErrorKind::Connection(ConnectionKind::TooManyConnections),
        1045 | 1251 => ErrorKind::Connection(ConnectionKind::Auth),
        3159 => ErrorKind::Connection(ConnectionKind::Tls),
        1158..=1161 => ErrorKind::Connection(ConnectionKind::Any),
        1317 => ErrorKind::Cancelled,
        1969 | 3024 => ErrorKind::Timeout(TimeoutKind::Statement),
        1205 | 3572 => ErrorKind::Timeout(TimeoutKind::Lock),
        4031 => ErrorKind::Timeout(TimeoutKind::IdleSession),
        1242 => ErrorKind::TooManyRows,
        _ => match sqlstate.get(..2) {
            Some("40") => ErrorKind::Conflict(ConflictKind::Any),
            Some("08") => ErrorKind::Connection(ConnectionKind::Any),
            _ => ErrorKind::Other,
        },
    }
}

/// The kind of an SQLite error, by extended result code. A primary result
/// code (the low byte) stands for its whole family.
///
/// | result code | kind |
/// |---|---|
/// | `SQLITE_CONSTRAINT_PRIMARYKEY` (1555), `_UNIQUE` (2067), `_ROWID` (2579) | `Constraint(Unique)` |
/// | `SQLITE_CONSTRAINT_FOREIGNKEY` (787) | `Constraint(ForeignKey)` |
/// | `SQLITE_CONSTRAINT_NOTNULL` (1299) | `Constraint(NotNull)` |
/// | `SQLITE_CONSTRAINT_CHECK` (275) | `Constraint(Check)` |
/// | the rest of `SQLITE_CONSTRAINT` (19): triggers, functions, `STRICT` types, .. | `Constraint(Any)` |
/// | `SQLITE_BUSY_SNAPSHOT` (517): a WAL read snapshot went stale before the write | `Conflict(Serialization)` |
/// | the rest of `SQLITE_BUSY` (5): the busy timeout ran out | `Timeout(Lock)` |
/// | `SQLITE_CANTOPEN` (14) and its extended codes | `Connection(Refused)` |
/// | `SQLITE_INTERRUPT` (9), `sqlite3_interrupt` | `Cancelled` |
/// | anything else | `Other` |
pub fn sqlite(extended_code: i32) -> ErrorKind {
    const CONSTRAINT: i32 = 19;
    const BUSY: i32 = 5;
    const CANTOPEN: i32 = 14;

    match extended_code {
        1555 | 2067 | 2579 => ErrorKind::Constraint(ConstraintKind::Unique),
        787 => ErrorKind::Constraint(ConstraintKind::ForeignKey),
        1299 => ErrorKind::Constraint(ConstraintKind::NotNull),
        275 => ErrorKind::Constraint(ConstraintKind::Check),
        517 => ErrorKind::Conflict(ConflictKind::Serialization),
        9 => ErrorKind::Cancelled,
        code => match code & 0xff {
            CONSTRAINT => ErrorKind::Constraint(ConstraintKind::Any),
            BUSY => ErrorKind::Timeout(TimeoutKind::Lock),
            CANTOPEN => ErrorKind::Connection(ConnectionKind::Refused),
            _ => ErrorKind::Other,
        },
    }
}

/// The kind of an I/O failure on a database connection.
///
/// | `io::ErrorKind` | kind |
/// |---|---|
/// | `TimedOut` | `Timeout(Any)` |
/// | `ConnectionRefused`, `HostUnreachable`, `NetworkUnreachable` | `Connection(Refused)` |
/// | `ConnectionReset`, `ConnectionAborted`, `BrokenPipe`, `UnexpectedEof`, `NotConnected` | `Connection(Closed)` |
/// | anything else | `Connection(Any)` |
pub fn io(kind: std::io::ErrorKind) -> ErrorKind {
    use std::io::ErrorKind as Io;

    match kind {
        Io::TimedOut => ErrorKind::Timeout(TimeoutKind::Any),
        Io::ConnectionRefused | Io::HostUnreachable | Io::NetworkUnreachable => {
            ErrorKind::Connection(ConnectionKind::Refused)
        }
        Io::ConnectionReset
        | Io::ConnectionAborted
        | Io::BrokenPipe
        | Io::UnexpectedEof
        | Io::NotConnected => ErrorKind::Connection(ConnectionKind::Closed),
        _ => ErrorKind::Connection(ConnectionKind::Any),
    }
}
