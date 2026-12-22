use rupa_core::SqlType;
use rupa_core::custom::CustomType;
use rupa_core::schema::ColumnType;

use super::*;

/// An array of `INTEGER`.
static INTS: CustomType = CustomType::array(SqlType::I32, ColumnType::Int);

/// The header of a one-dimension array of `INTEGER` of `len` elements.
fn header(len: i32) -> Vec<u8> {
    let mut raw = Vec::new();

    raw.extend_from_slice(&1_i32.to_be_bytes());
    raw.extend_from_slice(&0_i32.to_be_bytes());
    raw.extend_from_slice(&Type::INT4.oid().to_be_bytes());
    raw.extend_from_slice(&len.to_be_bytes());
    raw.extend_from_slice(&1_i32.to_be_bytes());

    raw
}

/// An element of `len` bytes, then `bytes`.
fn element(len: i32, bytes: &[u8]) -> Vec<u8> {
    let mut raw = len.to_be_bytes().to_vec();

    raw.extend_from_slice(bytes);

    raw
}

/// The outcome of reading `raw` as an array of `INTEGER`.
fn read_raw(raw: &[u8]) -> Result<Value, ReadError> {
    read(&INTS, &Type::INT4_ARRAY, ArrayBytes(raw))
}

#[test]
fn an_array_written_reads_back() {
    let array = ArrayValue::new(&INTS, vec![Value::I32(7), Value::Null(SqlType::I32)]);
    let mut out = BytesMut::new();

    write(&array, &Type::INT4_ARRAY, &mut out).expect("an array writes as an array type");

    let read = read_raw(&out).expect("what was written reads");

    assert_eq!(read, Value::Array(array));
}

#[test]
fn a_well_formed_array_reads() {
    let mut raw = header(1);

    raw.extend(element(4, &9_i32.to_be_bytes()));

    let read = read_raw(&raw).expect("a well-formed array reads");

    assert_eq!(
        read,
        Value::Array(ArrayValue::new(&INTS, vec![Value::I32(9)]))
    );
}

#[test]
fn a_value_without_its_header_is_truncated() {
    assert!(matches!(
        read_raw(&[0, 0, 0, 1, 0, 0]),
        Err(ReadError::MalformedArray(MalformedArray::Truncated))
    ));
}

#[test]
fn fewer_elements_than_counted_is_truncated() {
    let mut raw = header(2);

    raw.extend(element(4, &9_i32.to_be_bytes()));

    assert!(matches!(
        read_raw(&raw),
        Err(ReadError::MalformedArray(MalformedArray::Truncated))
    ));
}

#[test]
fn an_element_shorter_than_its_length_is_truncated() {
    let mut raw = header(1);

    raw.extend(element(4, &[0, 9]));

    assert!(matches!(
        read_raw(&raw),
        Err(ReadError::MalformedArray(MalformedArray::Truncated))
    ));
}

#[test]
fn a_negative_count_is_a_malformed_length() {
    assert!(matches!(
        read_raw(&header(-1)),
        Err(ReadError::MalformedArray(MalformedArray::Length))
    ));
}

#[test]
fn a_negative_element_length_other_than_null_is_a_malformed_length() {
    let mut raw = header(1);

    raw.extend(element(-2, &[]));

    assert!(matches!(
        read_raw(&raw),
        Err(ReadError::MalformedArray(MalformedArray::Length))
    ));
}

#[test]
fn a_negative_dimension_count_is_a_malformed_length() {
    assert!(matches!(
        read_raw(&(-1_i32).to_be_bytes()),
        Err(ReadError::MalformedArray(MalformedArray::Length))
    ));
}

#[test]
fn an_array_cannot_be_bound_as_a_non_array_type() {
    let array = ArrayValue::new(&INTS, vec![Value::I32(1)]);
    let mut out = BytesMut::new();

    let Err(error) = write(&array, &Type::INT4, &mut out) else {
        panic!("INT4 is no array type");
    };

    assert!(matches!(
        error.downcast_ref::<ArrayWriteError>(),
        Some(ArrayWriteError::NotArray(ty)) if *ty == Type::INT4
    ));
}
