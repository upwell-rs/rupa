use super::*;

fn digits(text: &str) -> Cell {
    Cell::Bytes(text.as_bytes().to_vec())
}

#[test]
fn a_decimal_too_precise_for_rust_decimal_is_refused_with_the_reason() {
    let text = "1.50000000000000000000000000001";

    let refused = decode(&digits(text), SqlType::Decimal, "NEWDECIMAL", 3);

    let Err(RowError::Driver(message)) = refused else {
        panic!("expected a driver error, got {refused:?}");
    };
    assert!(
        message.starts_with("column 3: cannot read NEWDECIMAL value Bytes("),
        "{message}"
    );
    assert!(
        message.ends_with(&format!(
            "as Decimal: `{text}` has more digits than the 28 a `Decimal` holds exactly"
        )),
        "{message}"
    );
}

#[test]
fn decimal_digits_and_integers_decode_exactly() {
    let cast = "-12.500000000000000000000000000000";

    assert_eq!(
        decode(&digits(cast), SqlType::Decimal, "NEWDECIMAL", 0),
        Ok(Value::Decimal(
            rust_decimal::Decimal::from_str_exact("-12.5").expect("exact")
        ))
    );
    assert_eq!(
        decode(&Cell::UInt(7), SqlType::Decimal, "BIGINT UNSIGNED", 0),
        Ok(Value::Decimal(7.into()))
    );
}

/// The other arms refuse and narrow as before, without a reason.
#[test]
fn other_values_decode_and_refuse_as_before() {
    assert_eq!(
        decode(&Cell::Int(5), SqlType::I16, "INT", 0),
        Ok(Value::I16(5))
    );
    assert_eq!(
        decode(&Cell::Float(1.5), SqlType::Text, "DOUBLE", 2),
        Err(RowError::Driver(
            "column 2: cannot read DOUBLE value Float(1.5) as Text".into()
        ))
    );
    assert_eq!(
        decode(&Cell::Float(1.5), SqlType::Decimal, "DOUBLE", 1),
        Err(RowError::Driver(
            "column 1: cannot read DOUBLE value Float(1.5) as Decimal".into()
        ))
    );
}
