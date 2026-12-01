use super::*;

#[test]
fn postgres_sqlstates_map_to_their_kinds() {
    let cases = [
        ("23505", ErrorKind::UniqueViolation),
        ("23503", ErrorKind::ForeignKeyViolation),
        ("55P03", ErrorKind::Timeout),
        ("57014", ErrorKind::Timeout),
        ("25P03", ErrorKind::Timeout),
        ("25P04", ErrorKind::Timeout),
        ("57P05", ErrorKind::Timeout),
        ("25P02", ErrorKind::Other),
        ("08006", ErrorKind::Connection),
        ("08001", ErrorKind::Connection),
        ("57P01", ErrorKind::Connection),
        ("53300", ErrorKind::Connection),
        ("23502", ErrorKind::Other),
        ("42P01", ErrorKind::Other),
    ];

    for (sqlstate, kind) in cases {
        assert_eq!(postgres(sqlstate), kind, "SQLSTATE {sqlstate}");
    }
}

#[test]
fn mysql_error_numbers_map_to_their_kinds() {
    let cases = [
        (1062, ErrorKind::UniqueViolation),
        (1586, ErrorKind::UniqueViolation),
        (1451, ErrorKind::ForeignKeyViolation),
        (1452, ErrorKind::ForeignKeyViolation),
        (1205, ErrorKind::Timeout),
        (3024, ErrorKind::Timeout),
        (1969, ErrorKind::Timeout),
        (1040, ErrorKind::Connection),
        (1160, ErrorKind::Connection),
        (1048, ErrorKind::Other),
        (1146, ErrorKind::Other),
    ];

    for (code, kind) in cases {
        assert_eq!(mysql(code), kind, "error {code}");
    }
}

#[test]
fn sqlite_result_codes_map_to_their_kinds() {
    let cases = [
        (2067, ErrorKind::UniqueViolation),
        (1555, ErrorKind::UniqueViolation),
        (787, ErrorKind::ForeignKeyViolation),
        (5, ErrorKind::Timeout),
        (517, ErrorKind::Timeout),
        (14, ErrorKind::Connection),
        (19, ErrorKind::Other),
        (1299, ErrorKind::Other),
        (1, ErrorKind::Other),
    ];

    for (code, kind) in cases {
        assert_eq!(sqlite(code), kind, "result code {code}");
    }
}
