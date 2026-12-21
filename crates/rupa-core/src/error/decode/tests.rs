use super::*;
use crate::binary::VarBinary;
use crate::column::{Codec, JsonCodec};
use crate::value::{Json, ScalarColumn};
use crate::varchar::VarChar;

/// The error `error`'s source is, if it is an `E`.
fn source_of<E: StdError + 'static>(error: &DecodeError) -> Option<&E> {
    error.source().and_then(|source| source.downcast_ref::<E>())
}

#[test]
fn values_of_another_type_keep_only_the_types() {
    let text = i64::from_value(Value::Text("secret".into())).expect_err("text is no integer");
    let null = i64::from_value(Value::Null(SqlType::I64)).expect_err("the field is not optional");

    assert!(matches!(
        text.reason(),
        DecodeReason::Mismatch {
            expected: SqlType::I64,
            found: SqlType::Text
        }
    ));
    assert!(matches!(
        null.reason(),
        DecodeReason::Null {
            expected: SqlType::I64
        }
    ));
    assert!(!text.to_string().contains("secret"), "{text}");
    assert!(text.source().is_none());
}

#[test]
fn bounded_values_keep_the_limit_and_the_length() {
    let text = VarChar::<2>::from_value(Value::Text("abc".into())).expect_err("too long");
    let bytes = VarBinary::<1>::from_value(Value::Bytes(vec![1, 2].into())).expect_err("too long");

    assert!(matches!(
        text.reason(),
        DecodeReason::TextTooLong(TooLong { max: 2, len: 3 })
    ));
    assert_eq!(
        source_of::<TooLong>(&text),
        Some(&TooLong { max: 2, len: 3 })
    );
    assert!(matches!(
        bytes.reason(),
        DecodeReason::BytesTooLong(BytesTooLong { max: 1, len: 2 })
    ));
    assert_eq!(
        source_of::<BytesTooLong>(&bytes),
        Some(&BytesTooLong { max: 1, len: 2 })
    );
}

#[cfg(feature = "decimal")]
#[test]
fn decimals_that_do_not_fit_keep_the_precision_and_scale() {
    use crate::decimal::Decimal;

    let value = rust_decimal::Decimal::new(123_456, 3);

    let error = Decimal::<6, 2>::from_value(Value::Decimal(value)).expect_err("three decimals");

    let DecodeReason::Decimal(DecimalError::TooPrecise {
        precision, scale, ..
    }) = error.reason()
    else {
        panic!("expected a precision error, got {error:?}");
    };
    assert_eq!((*precision, *scale), (6, 2));
    assert!(matches!(
        source_of::<DecimalError>(&error),
        Some(DecimalError::TooPrecise { .. })
    ));
}

#[test]
fn json_that_does_not_fit_keeps_the_deserializers_error() {
    let document = || Value::Json(serde_json::json!({ "name": 1 }));

    let wrapped = Json::<Vec<u8>>::from_value(document()).expect_err("an object is no list");
    let column = JsonCodec::<Vec<u8>>::decode(document()).expect_err("an object is no list");

    for error in [wrapped, column] {
        assert!(matches!(error.reason(), DecodeReason::Json(_)));
        assert!(
            source_of::<serde_json::Error>(&error).is_some_and(serde_json::Error::is_data),
            "{error:?}"
        );
    }
}

#[test]
fn custom_refusals_keep_their_error_or_message() {
    let parsed = "x".parse::<u8>().expect_err("not a number");

    let other = DecodeError::other(parsed.clone()).in_column("level");
    let message = DecodeError::new("unknown level").in_column("level");

    assert_eq!(source_of::<std::num::ParseIntError>(&other), Some(&parsed));
    assert_eq!(other.column(), Some("level"));
    assert_eq!(
        other.to_string(),
        "column `level`: invalid digit found in string"
    );
    assert!(matches!(message.reason(), DecodeReason::Message(text) if text == "unknown level"));
    assert!(message.source().is_none());
    assert_eq!(message.to_string(), "column `level`: unknown level");
}

#[test]
fn the_first_column_named_is_kept() {
    let error = DecodeError::new("bad")
        .in_column("inner")
        .in_column("outer");

    assert_eq!(error.column(), Some("inner"));
}
