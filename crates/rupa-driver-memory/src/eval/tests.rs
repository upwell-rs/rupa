//! Array order and the array cast.

use rupa_core::custom::{ArrayValue, CustomType};
use rupa_core::schema::ColumnType;

use std::cmp::Ordering;

use rupa_core::{SqlType, Value};

use super::cast::cast;
use super::*;
use crate::MemoryError;

/// An array of `INTEGER`.
static INTS: CustomType = CustomType::array(SqlType::I32, ColumnType::Int);

/// An array of `BIGINT`.
static BIGS: CustomType = CustomType::array(SqlType::I64, ColumnType::BigInt);

/// An array of `INTEGER` holding `items`.
fn ints(items: &[i32]) -> Value {
    Value::Array(ArrayValue::new(
        &INTS,
        items.iter().copied().map(Value::I32).collect(),
    ))
}

#[test]
fn arrays_order_by_their_first_differing_element() {
    let low = ints(&[1, 9]);
    let high = ints(&[2, 0]);

    assert_eq!(compare(&low, &high).expect("same type"), Ordering::Less);
    assert_eq!(compare(&high, &low).expect("same type"), Ordering::Greater);
}

#[test]
fn a_prefix_orders_before_the_longer_array() {
    let short = ints(&[1, 2]);
    let long = ints(&[1, 2, 3]);

    assert_eq!(compare(&short, &long).expect("same type"), Ordering::Less);
    assert_eq!(compare(&short, &short).expect("same type"), Ordering::Equal);
}

#[test]
fn a_null_element_orders_after_a_value() {
    let with_null = Value::Array(ArrayValue::new(
        &INTS,
        vec![Value::I32(1), Value::Null(SqlType::I32)],
    ));
    let without = ints(&[1, 5]);

    assert_eq!(
        compare(&with_null, &without).expect("same type"),
        Ordering::Greater
    );
}

#[test]
fn arrays_of_different_types_do_not_compare() {
    let big = Value::Array(ArrayValue::new(&BIGS, vec![Value::I64(1)]));

    assert!(matches!(
        compare(&ints(&[1]), &big),
        Err(MemoryError::Type(_))
    ));
}

#[test]
fn sorting_puts_arrays_in_element_order() {
    let mut rows = vec![ints(&[2]), ints(&[1, 1]), ints(&[1])];

    rows.sort_by(|a, b| sort_cmp(a, b).expect("same type"));

    assert_eq!(rows, vec![ints(&[1]), ints(&[1, 1]), ints(&[2])]);
}

#[test]
fn an_array_cast_to_its_own_type_is_kept() {
    let array = ints(&[1, 2]);

    let cast = cast(array.clone(), SqlType::Custom(&INTS)).expect("same type");

    assert_eq!(cast, array);
}

#[test]
fn an_array_cast_to_another_type_fails() {
    assert!(matches!(
        cast(ints(&[1]), SqlType::Custom(&BIGS)),
        Err(MemoryError::Type(_))
    ));
    assert!(matches!(
        cast(ints(&[1]), SqlType::I32),
        Err(MemoryError::Type(_))
    ));
}
