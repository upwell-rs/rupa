use super::*;

fn exact(text: &str) -> rust_decimal::Decimal {
    rust_decimal::Decimal::from_str_exact(text).expect("a decimal literal")
}

#[test]
fn values_that_fit_are_kept_at_the_declared_scale() {
    let cases = [
        ("1.5", "1.50"),
        ("1.50", "1.50"),
        ("1.500", "1.50"),
        ("-0.01", "-0.01"),
        ("9999.99", "9999.99"),
        ("-9999.99", "-9999.99"),
        ("0", "0.00"),
        ("-0.000", "0.00"),
        ("42", "42.00"),
    ];

    for (input, stored) in cases {
        let value = Decimal::<6, 2>::new(exact(input)).expect("fits NUMERIC(6,2)");

        assert_eq!(value.to_string(), stored, "{input}");
        assert_eq!(value.scale(), 2, "{input}");
    }

    assert_eq!(
        Decimal::<6, 2>::new(exact("1.5")),
        Decimal::<6, 2>::new(exact("1.50"))
    );
}

#[test]
fn values_that_do_not_fit_are_refused_without_rounding() {
    assert_eq!(
        Decimal::<6, 2>::new(exact("12345.678")),
        Err(DecimalError::OutOfRange {
            value: exact("12345.678"),
            precision: 6,
            scale: 2,
        })
    );
    assert_eq!(
        Decimal::<6, 2>::new(exact("1.234")),
        Err(DecimalError::TooPrecise {
            value: exact("1.234"),
            precision: 6,
            scale: 2,
        })
    );
    assert!(Decimal::<6, 2>::new(exact("10000")).is_err());
    assert!(Decimal::<6, 2>::new(exact("-10000.00")).is_err());
    assert!(Decimal::<3, 3>::new(exact("1")).is_err());
    assert!(Decimal::<3, 3>::new(exact("0.999")).is_ok());
    assert!(Decimal::<4, 0>::new(exact("0.5")).is_err());
}

#[test]
fn errors_name_the_declared_type() {
    let out_of_range = Decimal::<6, 2>::new(exact("12345.678")).expect_err("too large");
    let too_precise = Decimal::<6, 2>::new(exact("1.234")).expect_err("too precise");

    assert_eq!(
        out_of_range.to_string(),
        "12345.678 exceeds NUMERIC(6,2): more than 4 digits before the point"
    );
    assert_eq!(
        too_precise.to_string(),
        "1.234 exceeds NUMERIC(6,2): more than 2 digits after the point"
    );
}

#[test]
fn the_widest_declarations_hold_their_boundaries() {
    let widest = "9999999999999999999999999999";
    let fraction = "0.9999999999999999999999999999";

    assert_eq!(
        Decimal::<28, 0>::new(exact(widest))
            .expect("28 digits")
            .to_string(),
        widest
    );
    assert_eq!(
        Decimal::<28, 28>::new(exact(fraction))
            .expect("28 fractional digits")
            .to_string(),
        fraction
    );
    assert!(Decimal::<28, 0>::new(rust_decimal::Decimal::MAX).is_err());
    assert!(Decimal::<28, 0>::new(rust_decimal::Decimal::MIN).is_err());
}

#[test]
fn text_parses_exactly() {
    assert_eq!(
        "-12.5"
            .parse::<Decimal<6, 2>>()
            .expect("parses")
            .to_string(),
        "-12.50"
    );
    assert!(matches!(
        "12.345".parse::<Decimal<6, 2>>(),
        Err(DecimalError::TooPrecise { .. })
    ));
    assert_eq!(
        "1e3".parse::<Decimal<6, 2>>(),
        Err(DecimalError::Invalid("1e3".into()))
    );
    assert!(
        "0.00000000000000000000000000001"
            .parse::<Decimal<28, 28>>()
            .is_err()
    );
}

#[test]
fn the_column_type_carries_precision_and_scale() {
    assert_eq!(
        <Decimal<10, 2> as ScalarColumn>::COLUMN_TYPE,
        ColumnType::Decimal {
            precision: 10,
            scale: 2,
        }
    );
    assert_eq!(
        <Option<Decimal<18, 4>> as ScalarColumn>::COLUMN_TYPE,
        ColumnType::Decimal {
            precision: 18,
            scale: 4,
        }
    );
    assert_eq!(<Decimal<10, 2> as ScalarColumn>::SQL_TYPE, SqlType::Decimal);
    assert_eq!(
        ColumnType::from_sql(SqlType::Decimal),
        ColumnType::Decimal {
            precision: 0,
            scale: 0,
        }
    );
}

#[test]
fn values_encode_and_decode_from_both_storage_forms() {
    let price = Decimal::<6, 2>::new(exact("-12.5")).expect("fits");

    assert_eq!(price.to_value(), Value::Decimal(exact("-12.50")));
    assert_eq!(
        Decimal::<6, 2>::from_value(Value::Decimal(exact("-12.5"))).expect("decodes"),
        price
    );
    assert_eq!(
        Decimal::<6, 2>::from_value(Value::I64(-1250)).expect("a scaled integer decodes"),
        price
    );
    assert_eq!(
        Decimal::<6, 2>::from_value(Value::Decimal(exact("12345.678")))
            .expect_err("out of range")
            .in_column("price")
            .to_string(),
        "column `price`: 12345.678 exceeds NUMERIC(6,2): more than 4 digits before the point"
    );
    assert_eq!(
        Decimal::<6, 2>::from_value(Value::I64(5))
            .expect("a small integer decodes")
            .to_string(),
        "0.05",
        "every integer is taken as already scaled"
    );
    assert!(Decimal::<6, 2>::from_value(Value::I64(1_000_000)).is_err());
    assert!(Decimal::<6, 2>::from_value(Value::F64(1.5)).is_err());
    assert!(Decimal::<6, 2>::from_value(Value::Text("1.5".into())).is_err());
}

#[test]
fn serde_writes_a_string_and_checks_the_value_when_reading() {
    let price = Decimal::<6, 2>::new(exact("1.5")).expect("fits");

    assert_eq!(
        serde_json::to_string(&price).expect("serializes"),
        "\"1.50\""
    );
    assert_eq!(
        serde_json::from_str::<Decimal<6, 2>>("\"1.5\"").expect("deserializes"),
        price
    );
    assert!(serde_json::from_str::<Decimal<6, 2>>("\"1.555\"").is_err());
    assert!(serde_json::from_str::<Decimal<6, 2>>("1.5").is_err());
}

#[test]
fn database_digits_parse_without_rounding() {
    let cast = "1.500000000000000000000000000000";
    let past_the_cap = "0.000000000000000000000000000001";
    let nonzero_29th = "1.50000000000000000000000000001";
    let too_wide = "99999999999999999999999999999";
    let too_many = |text: &str| Err(DecimalError::TooManyDigits(text.to_owned()));
    let invalid = |text: &str| Err(DecimalError::Invalid(text.to_owned()));

    assert_eq!(parse_digits("-12.50"), Ok(exact("-12.50")));
    assert_eq!(parse_digits("42"), Ok(exact("42")));
    assert_eq!(parse_digits(cast), Ok(exact("1.5")));
    assert_eq!(
        parse_digits("-0.000000000000000000000000000000"),
        Ok(exact("0"))
    );

    assert_eq!(parse_digits(past_the_cap), too_many(past_the_cap));
    assert_eq!(parse_digits(nonzero_29th), too_many(nonzero_29th));
    assert_eq!(parse_digits(too_wide), too_many(too_wide));
    assert_eq!(parse_digits("1e3"), invalid("1e3"));
    assert_eq!(parse_digits("abc"), invalid("abc"));
    assert_eq!(parse_digits("-"), invalid("-"));
    assert_eq!(parse_digits("1.2.3"), invalid("1.2.3"));
    assert_eq!(
        nonzero_29th.parse::<Decimal<28, 28>>().map(Decimal::get),
        too_many(nonzero_29th),
        "FromStr refuses it too"
    );
    assert_eq!(
        DecimalError::TooManyDigits(nonzero_29th.to_owned()).to_string(),
        "`1.50000000000000000000000000001` has more digits than the 28 a `Decimal` holds exactly"
    );
}

#[test]
fn the_wrapped_value_is_available() {
    let price = Decimal::<6, 2>::new(exact("3")).expect("fits");
    let plain: rust_decimal::Decimal = price.into();

    assert_eq!(plain, exact("3.00"));
    assert_eq!(price.get(), plain);
    assert!(price.is_sign_positive());
    assert_eq!(Decimal::<6, 2>::try_from(exact("3")), Ok(price));
}
