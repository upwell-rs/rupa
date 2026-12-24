//! Models with `insert` and `update` written by `insert::<E>().model(..)`
//! and `update::<E>().model(..)` on SQLite in memory.

mod models;

use models::{Entry, Order, OrderEdit, database, entry, main_entry, order, orders, store, stored};
use rupa::core::ResultError;
use rupa::prelude::*;
use rupa::{ExecError, WriteError};

#[test]
fn an_inserted_model_gives_its_generated_id() {
    let exec = database();
    let new = order("A-1");

    let id = insert::<Order>()
        .model(&new)
        .execute(&exec)
        .expect("inserts");

    assert_eq!(id, 1);
    assert_eq!(orders(&exec), [stored(&new, id)]);
}

#[test]
fn an_inserted_model_gives_back_a_supplied_id() {
    let exec = database();
    let new = entry("new", None);

    let id = insert::<Entry>()
        .model(&new)
        .execute(&exec)
        .expect("inserts");

    assert_eq!(id, ("main".to_owned(), "a".to_owned()));
    assert_eq!(main_entry(&exec).expect("stored").value, "new");
}

#[test]
fn an_updated_model_changes_its_row() {
    let exec = database();
    let edited = OrderEdit {
        key: Some(1),
        remark: None,
        ..order("A-1b")
    };

    store(&exec, &[order("A-1")]);

    update::<Order>()
        .model(&edited)
        .execute(&exec)
        .expect("updates");

    assert_eq!(orders(&exec), [stored(&edited, 1)]);
}

#[test]
fn a_model_of_a_missing_row_or_without_a_key_is_refused() {
    let exec = database();
    let missing = OrderEdit {
        key: Some(5),
        ..order("A-1")
    };

    let not_found = update::<Order>().model(&missing).execute(&exec);
    let no_key = update::<Order>().model(&order("A-1")).execute(&exec);

    assert!(matches!(
        not_found.expect_err("no row").result_error(),
        Some(ResultError::Write(WriteError::NotFound { .. }))
    ));
    assert!(matches!(
        no_key.expect_err("no key").result_error(),
        Some(ResultError::Write(WriteError::NoKey { .. }))
    ));
}
