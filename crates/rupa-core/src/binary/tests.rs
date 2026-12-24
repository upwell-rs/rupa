use super::*;

#[test]
fn bytes_within_the_limit_are_accepted() {
    let key = VarBinary::<4>::new([1, 2, 3]).expect("three bytes fit");

    assert_eq!(key.as_bytes(), [1, 2, 3]);
    assert_eq!(&*key, [1, 2, 3]);
    assert_eq!(key, [1u8, 2, 3][..]);
    assert_eq!(key, &[1u8, 2, 3][..]);
    assert_eq!(key.into_vec(), vec![1, 2, 3]);
    assert!(VarBinary::<4>::new([1, 2, 3, 4]).is_ok());
}

#[test]
fn bytes_over_the_limit_are_rejected() {
    assert_eq!(
        VarBinary::<2>::new([1, 2, 3]),
        Err(BytesTooLong { max: 2, len: 3 })
    );
    assert!(VarBinary::<3>::try_from(&[1u8, 2, 3][..]).is_ok());
    assert!(VarBinary::<3>::try_from(vec![1u8, 2, 3, 4]).is_err());
}

#[test]
fn borrowed_bytes_are_checked_without_a_copy() {
    assert_eq!(VarBinary::<2>::check(&[1, 2]), Ok(()));
    assert_eq!(
        VarBinary::<2>::check(&[1, 2, 3]),
        Err(BytesTooLong { max: 2, len: 3 })
    );
}

#[test]
fn the_column_types_carry_the_length() {
    assert_eq!(
        <VarBinary<16> as ScalarColumn>::COLUMN_TYPE,
        ColumnType::VarBinary(16)
    );
    assert_eq!(
        <Option<VarBinary<8>> as ScalarColumn>::COLUMN_TYPE,
        ColumnType::VarBinary(8)
    );
    assert_eq!(
        <[u8; 32] as ScalarColumn>::COLUMN_TYPE,
        ColumnType::Binary(32)
    );
    assert_eq!(
        <Option<[u8; 4]> as ScalarColumn>::COLUMN_TYPE,
        ColumnType::Binary(4)
    );
    assert_eq!(<VarBinary<8> as ScalarColumn>::SQL_TYPE, SqlType::Bytes);
    assert_eq!(<[u8; 8] as ScalarColumn>::SQL_TYPE, SqlType::Bytes);
}

#[test]
fn bounded_values_round_trip_and_oversized_values_fail_to_decode() {
    let key = VarBinary::<4>::new([1, 2]).expect("fits");

    assert_eq!(key.to_value(), Value::Bytes(vec![1, 2].into()));
    assert_eq!(
        VarBinary::<4>::from_value(Value::Bytes(vec![1, 2].into())).expect("decodes"),
        key
    );
    assert!(VarBinary::<1>::from_value(Value::Bytes(vec![1, 2].into())).is_err());
    assert!(VarBinary::<4>::from_value(Value::Text("ab".into())).is_err());
}

#[test]
fn fixed_values_round_trip_and_other_lengths_fail_to_decode() {
    let digest = [7u8; 4];

    assert_eq!(digest.to_value(), Value::Bytes(vec![7; 4].into()));
    assert_eq!(
        <[u8; 4]>::from_value(Value::Bytes(vec![7; 4].into())).expect("decodes"),
        digest
    );

    let short = <[u8; 4]>::from_value(Value::Bytes(vec![7; 3].into())).expect_err("too short");
    let long = <[u8; 4]>::from_value(Value::Bytes(vec![7; 5].into())).expect_err("too long");

    assert!(matches!(
        short.reason(),
        DecodeReason::BytesLength {
            expected: 4,
            len: 3
        }
    ));
    assert!(matches!(
        long.reason(),
        DecodeReason::BytesLength {
            expected: 4,
            len: 5
        }
    ));
    assert_eq!(short.to_string(), "expected exactly 4 bytes, got 3");
    assert!(<[u8; 4]>::from_value(Value::I64(1)).is_err());
}

#[test]
fn serde_writes_bytes_like_a_vec_and_checks_the_length_when_reading() {
    let key = VarBinary::<3>::new([1, 2]).expect("fits");

    assert_eq!(serde_json::to_string(&key).expect("serializes"), "[1,2]");
    assert_eq!(
        serde_json::from_str::<VarBinary<3>>("[1,2]").expect("deserializes"),
        key
    );

    let error = serde_json::from_str::<VarBinary<1>>("[1,2]").expect_err("too long");

    assert!(error.to_string().contains("2 bytes exceed the limit of 1"));
}
