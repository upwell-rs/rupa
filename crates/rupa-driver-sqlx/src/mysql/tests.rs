use std::error::Error as _;

use super::*;

fn digits(text: &str) -> Cell {
    Cell::Bytes(text.as_bytes().to_vec())
}

#[test]
fn a_decimal_too_precise_for_rust_decimal_is_refused_with_the_reason() {
    let text = "1.50000000000000000000000000001";

    let refused = decode(digits(text), SqlType::Decimal, "NEWDECIMAL", 3)
        .expect_err("too precise for a Decimal");

    let RowError::Invalid {
        index: 3,
        want: SqlType::Decimal,
        found,
        source: Some(reason),
    } = &refused
    else {
        panic!("expected an invalid decimal with a reason, got {refused:?}");
    };
    assert_eq!(found, "NEWDECIMAL");
    assert!(
        reason.is::<rupa_core::decimal::DecimalError>(),
        "the reason is the decimal parser's own error: {reason:?}"
    );
    assert!(
        refused
            .source()
            .is_some_and(|source| source.is::<rupa_core::decimal::DecimalError>()),
        "the parser's own error is the source"
    );
    assert_eq!(
        refused.to_string(),
        format!(
            "column 3: NEWDECIMAL value is not a valid Decimal: `{text}` has more digits than the 28 a `Decimal` holds exactly"
        )
    );
}

#[test]
fn decimal_digits_and_integers_decode_exactly() {
    let cast = "-12.500000000000000000000000000000";

    assert_eq!(
        decode(digits(cast), SqlType::Decimal, "NEWDECIMAL", 0).expect("decodes"),
        Value::Decimal(rust_decimal::Decimal::from_str_exact("-12.5").expect("exact"))
    );
    assert_eq!(
        decode(Cell::UInt(7), SqlType::Decimal, "BIGINT UNSIGNED", 0).expect("decodes"),
        Value::Decimal(7.into())
    );
}

/// A value of a shape `want` is never read from is a mismatch that names
/// the column's type, not the value.
#[test]
fn other_shapes_are_mismatches_naming_the_column_type() {
    let cases = [
        (Cell::Float(1.5), SqlType::Text, "DOUBLE", 2),
        (Cell::Float(1.5), SqlType::Decimal, "DOUBLE", 1),
    ];

    for (cell, want, column_type, index) in cases {
        let refused = decode(cell, want, column_type, index).expect_err("a mismatch");

        assert!(
            matches!(
                &refused,
                RowError::Mismatch { index: i, want: w, found }
                    if *i == index && *w == want && found == column_type
            ),
            "{refused:?}"
        );
        assert_eq!(
            refused.to_string(),
            format!("column {index}: cannot read {column_type} as {want:?}")
        );
    }
}

#[test]
fn integers_narrow_or_are_out_of_range() {
    assert_eq!(
        decode(Cell::Int(5), SqlType::I16, "INT", 0).expect("fits"),
        Value::I16(5)
    );

    let refused = decode(Cell::Int(70_000), SqlType::I16, "INT", 4).expect_err("too big");

    assert!(
        matches!(
            refused,
            RowError::OutOfRange {
                index: 4,
                want: SqlType::I16,
                value: 70_000
            }
        ),
        "{refused:?}"
    );
}

/// Text that is not UTF-8 or JSON is refused with the parser's error as
/// its source.
#[test]
fn malformed_text_is_invalid_with_the_parsers_reason() {
    let not_utf8 =
        decode(Cell::Bytes(vec![0xff]), SqlType::Text, "VARCHAR", 0).expect_err("not UTF-8");
    let not_json = decode(digits("{"), SqlType::Json, "JSON", 1).expect_err("not JSON");

    assert!(
        matches!(&not_utf8, RowError::Invalid { source: Some(reason), .. } if reason.is::<std::string::FromUtf8Error>()),
        "{not_utf8:?}"
    );
    assert!(
        matches!(&not_json, RowError::Invalid { source: Some(reason), .. } if reason.is::<serde_json::Error>()),
        "{not_json:?}"
    );
}
