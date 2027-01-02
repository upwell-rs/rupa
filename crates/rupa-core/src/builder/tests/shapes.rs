//! Shapes that break the one-value-per-column contract of
//! [`Insertable`](crate::capability::Insertable) and
//! [`Updatable`](crate::capability::Updatable).

use super::super::{insert, update};
use super::fixtures::{NewOrder, Notes};
use crate::capability::{insert_row, update_row};
use crate::exec::graph::tests::Orders;
use crate::prepared::RowRefs;
use crate::value::ValueRef;

#[test]
#[should_panic(expected = "one value per column of `INSERT_COLUMNS`")]
fn a_shape_with_another_number_of_values_than_columns_is_a_bug() {
    let _ = insert::<Orders>().values(&NewOrder(None)).returning_id();
}

#[test]
#[should_panic(expected = "expected a value for the column `note` to write")]
fn an_update_shape_with_fewer_values_than_columns_is_a_bug() {
    let _ = update::<Orders>().values(&Notes(0));
}

#[test]
#[should_panic(expected = "expected no more values to write than columns")]
fn an_update_shape_with_more_values_than_columns_is_a_bug() {
    let _ = update::<Orders>().apply(&Notes(2));
}

#[test]
#[should_panic(expected = "one value per column of `INSERT_COLUMNS`")]
fn a_row_bound_once_with_fewer_values_than_columns_is_a_bug() {
    let _ = insert_row::<Orders, _>(&Notes(0));
}

#[test]
#[should_panic(expected = "one value per column of `INSERT_COLUMNS`")]
fn a_row_bound_once_with_more_values_than_columns_is_a_bug() {
    let _ = insert_row::<Orders, _>(&Notes(2));
}

#[test]
#[should_panic(expected = "one value per column of `SET_COLUMNS`")]
fn an_update_bound_once_with_fewer_values_than_columns_is_a_bug() {
    let _ = update_row::<Orders, _>(&Notes(0));
}

/// The slot after the assignments is the key's, which an extra value took.
#[test]
#[should_panic(expected = "one value per column of `SET_COLUMNS`")]
fn an_update_bound_once_never_binds_an_extra_value_as_the_key() {
    let row = update_row::<Orders, _>(&Notes(2)).expect("no column is left unchanged");
    let bound = RowRefs::slice(&row).expect("a key");

    assert_eq!(
        bound.get(1),
        Some(&ValueRef::I64(7)),
        "an extra value is bound as the key"
    );
}
