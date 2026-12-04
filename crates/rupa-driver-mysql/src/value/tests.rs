use std::error::Error as _;

use mysql::Value as M;

use super::*;

/// A protocol value `want` is never read from is a mismatch naming its
/// kind, never the value.
#[test]
fn a_kind_never_read_as_want_is_a_mismatch() {
    let cases = [
        (M::Double(1.5), SqlType::Text, "double"),
        (M::Float(1.5), SqlType::Json, "float"),
        (M::Bytes(b"x".to_vec()), SqlType::F64, "bytes"),
        (M::Double(1.5), SqlType::I64, "double"),
    ];

    for (value, want, kind) in cases {
        let refused = from_mysql(&value, want, 2).expect_err("a mismatch");

        assert!(
            matches!(
                &refused,
                RowError::Mismatch { index: 2, want: w, found } if *w == want && found == kind
            ),
            "{refused:?}"
        );
        assert_eq!(
            refused.to_string(),
            format!("column 2: cannot read {kind} as {want:?}")
        );
    }
}

/// Integers that do not fit the type read are out of range, with the
/// integer read.
#[test]
fn an_integer_that_does_not_fit_is_out_of_range() {
    let cases = [
        (M::Int(70_000), SqlType::I16, 70_000_i128),
        (
            M::Int(i64::from(i32::MIN) - 1),
            SqlType::I32,
            i128::from(i32::MIN) - 1,
        ),
        (M::UInt(u64::MAX), SqlType::I64, i128::from(u64::MAX)),
    ];

    for (value, want, read) in cases {
        let refused = from_mysql(&value, want, 1).expect_err("out of range");

        assert!(
            matches!(
                refused,
                RowError::OutOfRange { index: 1, want: w, value } if w == want && value == read
            ),
            "{refused:?}"
        );
    }

    assert!(matches!(
        from_mysql(&M::Int(5), SqlType::I16, 0),
        Ok(Value::I16(5))
    ));
}

/// Bytes that are not UTF-8, digits or JSON are invalid, with the parser's
/// error as the source.
#[test]
fn malformed_bytes_are_invalid_with_the_parsers_reason() {
    let not_utf8 = from_mysql(&M::Bytes(vec![0xff]), SqlType::Text, 0).expect_err("not UTF-8");
    let not_digits = from_mysql(&M::Bytes(b"x".to_vec()), SqlType::I64, 1).expect_err("not digits");
    let not_json = from_mysql(&M::Bytes(b"{".to_vec()), SqlType::Json, 2).expect_err("not JSON");

    assert!(
        matches!(&not_utf8, RowError::Invalid { index: 0, want: SqlType::Text, found, source: Some(reason) }
            if found == "bytes" && reason.is::<std::str::Utf8Error>()),
        "{not_utf8:?}"
    );
    assert!(
        matches!(&not_digits, RowError::Invalid { index: 1, source: Some(reason), .. }
            if reason.is::<std::num::ParseIntError>()),
        "{not_digits:?}"
    );
    assert!(
        matches!(&not_json, RowError::Invalid { index: 2, source: Some(reason), .. }
            if reason.is::<serde_json::Error>()),
        "{not_json:?}"
    );
    assert!(
        not_json
            .source()
            .is_some_and(|source| source.is::<serde_json::Error>()),
        "the parser's own error is the source"
    );
}

/// A date the protocol sends that the calendar has no day for is invalid,
/// without a reason.
#[cfg(feature = "chrono")]
#[test]
fn an_impossible_date_is_invalid() {
    let refused =
        from_mysql(&M::Date(2024, 2, 30, 0, 0, 0, 0), SqlType::Date, 3).expect_err("no such day");

    assert!(
        matches!(
            &refused,
            RowError::Invalid { index: 3, want: SqlType::Date, found, source: None } if found == "date"
        ),
        "{refused:?}"
    );
}
