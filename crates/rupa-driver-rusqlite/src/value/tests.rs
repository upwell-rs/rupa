use std::error::Error as _;

use super::*;

/// A storage class `want` is never read from is a mismatch naming the
/// class, never the value.
#[test]
fn a_storage_class_never_read_as_want_is_a_mismatch() {
    let cases = [
        (ValueRef::Text(b"x"), SqlType::I64, "TEXT"),
        (ValueRef::Real(1.5), SqlType::Bytes, "REAL"),
        (ValueRef::Blob(b"x"), SqlType::Text, "BLOB"),
    ];

    for (value, want, class) in cases {
        let refused = from_sql(value, want, 4).expect_err("a mismatch");

        assert!(
            matches!(
                &refused,
                RowError::Mismatch { index: 4, want: w, found } if *w == want && found == class
            ),
            "{refused:?}"
        );
    }
}

/// An integer that does not fit the type read is out of range, with the
/// integer read.
#[test]
fn an_integer_that_does_not_fit_is_out_of_range() {
    let refused = from_sql(ValueRef::Integer(1 << 40), SqlType::I32, 0).expect_err("too big");

    assert!(
        matches!(
            refused,
            RowError::OutOfRange {
                index: 0,
                want: SqlType::I32,
                value
            } if value == 1 << 40
        ),
        "{refused:?}"
    );
    assert!(matches!(
        from_sql(ValueRef::Integer(7), SqlType::I32, 0),
        Ok(Value::I32(7))
    ));
}

/// Text that is not UTF-8 or JSON is invalid, with the parser's error as
/// the source.
#[test]
fn malformed_text_is_invalid_with_the_parsers_reason() {
    let not_utf8 = from_sql(ValueRef::Text(&[0xff]), SqlType::Text, 1).expect_err("not UTF-8");
    let not_json = from_sql(ValueRef::Text(b"{"), SqlType::Json, 2).expect_err("not JSON");

    assert!(
        matches!(&not_utf8, RowError::Invalid { index: 1, want: SqlType::Text, found, source: Some(reason) }
            if found == "TEXT" && reason.is::<std::str::Utf8Error>()),
        "{not_utf8:?}"
    );
    assert!(
        matches!(&not_json, RowError::Invalid { index: 2, want: SqlType::Json, source: Some(reason), .. }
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

/// Text that is no date is invalid, without a reason.
#[cfg(feature = "chrono")]
#[test]
fn text_that_is_no_date_is_invalid() {
    let refused = from_sql(ValueRef::Text(b"2024-02-30"), SqlType::Date, 3).expect_err("no day");

    assert!(
        matches!(
            &refused,
            RowError::Invalid { index: 3, want: SqlType::Date, found, source: None } if found == "TEXT"
        ),
        "{refused:?}"
    );
    assert_eq!(
        refused.to_string(),
        "column 3: TEXT value is not a valid Date"
    );
}
