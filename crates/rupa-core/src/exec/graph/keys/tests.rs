//! Tests of reading an id back from its column values.

use super::*;

#[test]
fn an_id_is_read_from_one_value_per_column() {
    let text = || Value::Text("main".into());

    assert_eq!(i64::from_key(vec![Value::I64(7)]).expect("an id"), 7);
    assert_eq!(
        <(String, i32)>::from_key(vec![text(), Value::I32(2)]).expect("an id"),
        ("main".to_owned(), 2),
    );
    assert_eq!(
        <(i32, String, i64, bool)>::from_key(vec![
            Value::I32(1),
            text(),
            Value::I64(3),
            Value::Bool(true),
        ])
        .expect("an id"),
        (1, "main".to_owned(), 3, true),
    );
}

#[test]
fn an_id_with_other_values_is_refused() {
    assert!(matches!(
        i64::from_key(Vec::new()),
        Err(ResultError::ShapeMismatch)
    ));
    assert!(matches!(
        <(i64, i64)>::from_key(vec![Value::I64(1)]),
        Err(ResultError::ShapeMismatch)
    ));
    assert!(matches!(
        i64::from_key(vec![Value::Bool(true)]),
        Err(ResultError::Decode(_))
    ));
}
