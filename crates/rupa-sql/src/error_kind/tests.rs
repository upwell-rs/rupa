use std::io::ErrorKind as Io;

use super::*;

const UNIQUE: ErrorKind = ErrorKind::Constraint(ConstraintKind::Unique);
const FOREIGN_KEY: ErrorKind = ErrorKind::Constraint(ConstraintKind::ForeignKey);
const NOT_NULL: ErrorKind = ErrorKind::Constraint(ConstraintKind::NotNull);
const CHECK: ErrorKind = ErrorKind::Constraint(ConstraintKind::Check);
const CONSTRAINT: ErrorKind = ErrorKind::Constraint(ConstraintKind::Any);
const DEADLOCK: ErrorKind = ErrorKind::Conflict(ConflictKind::Deadlock);
const SERIALIZATION: ErrorKind = ErrorKind::Conflict(ConflictKind::Serialization);
const CONFLICT: ErrorKind = ErrorKind::Conflict(ConflictKind::Any);
const REFUSED: ErrorKind = ErrorKind::Connection(ConnectionKind::Refused);
const CLOSED: ErrorKind = ErrorKind::Connection(ConnectionKind::Closed);
const TOO_MANY: ErrorKind = ErrorKind::Connection(ConnectionKind::TooManyConnections);
const AUTH: ErrorKind = ErrorKind::Connection(ConnectionKind::Auth);
const TLS: ErrorKind = ErrorKind::Connection(ConnectionKind::Tls);
const CONNECTION: ErrorKind = ErrorKind::Connection(ConnectionKind::Any);
const STATEMENT: ErrorKind = ErrorKind::Timeout(TimeoutKind::Statement);
const LOCK: ErrorKind = ErrorKind::Timeout(TimeoutKind::Lock);
const TIMEOUT: ErrorKind = ErrorKind::Timeout(TimeoutKind::Any);

#[test]
fn postgres_sqlstates_map_to_their_kinds() {
    let cases = [
        ("23505", UNIQUE),
        ("23503", FOREIGN_KEY),
        ("23001", FOREIGN_KEY),
        ("23502", NOT_NULL),
        ("23514", CHECK),
        ("23P01", ErrorKind::Constraint(ConstraintKind::Exclusion)),
        ("23000", CONSTRAINT),
        ("40002", CONSTRAINT),
        ("40P01", DEADLOCK),
        ("40001", SERIALIZATION),
        ("40000", CONFLICT),
        ("40003", ErrorKind::Other),
        ("08001", REFUSED),
        ("08004", REFUSED),
        ("57P03", REFUSED),
        ("08003", CLOSED),
        ("08006", CLOSED),
        ("57P01", CLOSED),
        ("57P02", CLOSED),
        ("57P04", CLOSED),
        ("53300", TOO_MANY),
        ("28000", AUTH),
        ("28P01", AUTH),
        ("08000", CONNECTION),
        ("08P01", CONNECTION),
        ("57000", CONNECTION),
        ("55P03", LOCK),
        ("25P04", ErrorKind::Timeout(TimeoutKind::Transaction)),
        ("25P03", ErrorKind::Timeout(TimeoutKind::IdleInTransaction)),
        ("57P05", ErrorKind::Timeout(TimeoutKind::IdleSession)),
        ("25P02", ErrorKind::Other),
        ("53000", ErrorKind::Other),
        ("53200", ErrorKind::Other),
        ("55000", ErrorKind::Other),
        ("42P01", ErrorKind::Other),
        ("", ErrorKind::Other),
    ];

    for (sqlstate, kind) in cases {
        assert_eq!(postgres(sqlstate, ""), kind, "SQLSTATE {sqlstate}");
    }
}

#[test]
fn postgres_query_canceled_is_told_apart_by_its_message() {
    let cases = [
        ("canceling statement due to statement timeout", STATEMENT),
        (
            "canceling statement due to user request",
            ErrorKind::Cancelled,
        ),
        ("canceling autovacuum task", TIMEOUT),
        (
            "Abbruch der Anweisung wegen Zeitüberschreitung der Anweisung",
            TIMEOUT,
        ),
        ("", TIMEOUT),
    ];

    for (message, kind) in cases {
        assert_eq!(postgres("57014", message), kind, "{message:?}");
    }

    assert_eq!(
        postgres("23505", "canceling statement due to user request"),
        UNIQUE,
        "only 57014 and 21000 read their message"
    );
}

#[test]
fn postgres_cardinality_violation_is_told_apart_by_its_message() {
    let cases = [
        (
            "more than one row returned by a subquery used as an expression",
            ErrorKind::TooManyRows,
        ),
        (
            "ON CONFLICT DO UPDATE command cannot affect row a second time",
            ErrorKind::Other,
        ),
        ("", ErrorKind::Other),
    ];

    for (message, kind) in cases {
        assert_eq!(postgres("21000", message), kind, "{message:?}");
    }
}

#[test]
fn mysql_error_numbers_map_to_their_kinds() {
    let cases = [
        (1022, "23000", UNIQUE),
        (1062, "23000", UNIQUE),
        (1169, "23000", UNIQUE),
        (1586, "23000", UNIQUE),
        (1859, "23000", UNIQUE),
        (1216, "23000", FOREIGN_KEY),
        (1217, "23000", FOREIGN_KEY),
        (1451, "23000", FOREIGN_KEY),
        (1452, "23000", FOREIGN_KEY),
        (1834, "HY000", FOREIGN_KEY),
        (1048, "23000", NOT_NULL),
        (1263, "22004", NOT_NULL),
        (1364, "HY000", NOT_NULL),
        (3819, "HY000", CHECK),
        (4025, "23000", CHECK),
        (4025, "HY000", ErrorKind::Other),
        (1213, "40001", DEADLOCK),
        (1614, "XA102", DEADLOCK),
        (3058, "HY000", DEADLOCK),
        (1020, "HY000", SERIALIZATION),
        (3101, "40000", CONFLICT),
        (1129, "HY000", REFUSED),
        (1130, "HY000", REFUSED),
        (1053, "08S01", CLOSED),
        (1080, "08S01", CLOSED),
        (1152, "08S01", CLOSED),
        (1184, "08S01", CLOSED),
        (1927, "70100", CLOSED),
        (1927, "HY000", ErrorKind::Other),
        (3169, "HY000", CLOSED),
        (1040, "08004", TOO_MANY),
        (1203, "42000", TOO_MANY),
        (1045, "28000", AUTH),
        (1251, "08004", AUTH),
        (3159, "HY000", TLS),
        (1158, "08S01", CONNECTION),
        (1161, "08S01", CONNECTION),
        (1043, "08S01", CONNECTION),
        (1317, "70100", ErrorKind::Cancelled),
        (3024, "HY000", STATEMENT),
        (1969, "70100", STATEMENT),
        (1205, "HY000", LOCK),
        (3572, "HY000", LOCK),
        (4031, "HY000", ErrorKind::Timeout(TimeoutKind::IdleSession)),
        (1242, "21000", ErrorKind::TooManyRows),
        (1146, "42S02", ErrorKind::Other),
        (1052, "23000", ErrorKind::Other),
    ];

    for (code, sqlstate, kind) in cases {
        assert_eq!(mysql(code, sqlstate), kind, "error {code} ({sqlstate})");
    }
}

#[test]
fn sqlite_result_codes_map_to_their_kinds() {
    let cases = [
        (1555, UNIQUE),
        (2067, UNIQUE),
        (2579, UNIQUE),
        (787, FOREIGN_KEY),
        (1299, NOT_NULL),
        (275, CHECK),
        (19, CONSTRAINT),
        (531, CONSTRAINT),
        (1811, CONSTRAINT),
        (3091, CONSTRAINT),
        (517, SERIALIZATION),
        (5, LOCK),
        (261, LOCK),
        (773, LOCK),
        (14, REFUSED),
        (526, REFUSED),
        (9, ErrorKind::Cancelled),
        (6, ErrorKind::Other),
        (23, ErrorKind::Other),
        (1, ErrorKind::Other),
    ];

    for (code, kind) in cases {
        assert_eq!(sqlite(code), kind, "result code {code}");
    }
}

#[test]
fn io_failures_map_to_their_kinds() {
    let cases = [
        (Io::TimedOut, TIMEOUT),
        (Io::ConnectionRefused, REFUSED),
        (Io::HostUnreachable, REFUSED),
        (Io::NetworkUnreachable, REFUSED),
        (Io::ConnectionReset, CLOSED),
        (Io::ConnectionAborted, CLOSED),
        (Io::BrokenPipe, CLOSED),
        (Io::UnexpectedEof, CLOSED),
        (Io::NotConnected, CLOSED),
        (Io::InvalidData, CONNECTION),
        (Io::Other, CONNECTION),
    ];

    for (io_kind, kind) in cases {
        assert_eq!(io(io_kind), kind, "{io_kind:?}");
    }
}
