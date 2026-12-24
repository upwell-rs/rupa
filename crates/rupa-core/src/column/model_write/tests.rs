//! Pairing columns with their values.

use super::*;

#[test]
fn each_column_gets_its_value() {
    let pairs: Vec<_> = with_values(["id", "note"], [1, 2]).collect();

    assert_eq!(pairs, [("id", 1), ("note", 2)]);
}

#[test]
#[should_panic(expected = "a value for the column `note`")]
fn a_missing_value_is_a_bug() {
    with_values(["id", "note"], [1]).for_each(drop);
}

#[test]
#[should_panic(expected = "no more values to write than columns")]
fn a_value_without_a_column_is_a_bug() {
    with_values(["id"], [1, 2]).for_each(drop);
}
