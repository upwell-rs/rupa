//! Models with `insert` and `update` writing their own table on SQLite in
//! memory, through every builder and repository method that takes a write
//! shape. `nested_writes` covers models with nested rows.

mod models;

use models::{
    Entry, EntryEdit, Order, OrderEdit, database, entry, main_entry, order, orders, store, stored,
};
use rupa::core::{KeyError, ResultError};
use rupa::prelude::*;
use rupa::{DatabaseError, ExecError};
use rupa_driver_rusqlite::SqliteExecutor;

/// Orders written through a model as the shape.
#[repository]
trait Orders {
    #[query(insert, entity = Order)]
    fn add(&self, order: &OrderEdit) -> Result<u64, DatabaseError>;

    #[query(update)]
    fn save(&self, order: &OrderEdit) -> Result<u64, DatabaseError>;
}

/// A database that holds the entry `main`, `a`.
fn database_with_entry() -> SqliteExecutor {
    let exec = database();

    insert::<Entry>()
        .values(&entry("old", Some(1)))
        .affected()
        .execute(&exec)
        .expect("inserts");

    exec
}

#[test]
fn an_insert_leaves_generated_columns_to_the_database() {
    let exec = database();
    let new = order("A-1");

    let row = insert::<Order>()
        .values(&new)
        .returning_one()
        .execute(&exec)
        .expect("inserts");

    assert_eq!((row.id, row.revision), (1, 7));
    assert_eq!(orders(&exec), [stored(&new, 1)]);
}

#[test]
fn an_insert_gives_back_a_generated_or_a_supplied_id() {
    let exec = database();

    let generated = insert::<Order>()
        .values(&order("A-1"))
        .returning_id()
        .execute(&exec)
        .expect("inserts");
    let supplied = insert::<Entry>()
        .values(&entry("new", None))
        .returning_id()
        .execute(&exec)
        .expect("inserts");

    assert_eq!(generated, 1);
    assert_eq!(supplied, ("main".to_owned(), "a".to_owned()));
    assert_eq!(main_entry(&exec).expect("stored").value, "new");
}

#[test]
fn a_bulk_insert_writes_none_as_null() {
    let exec = database();
    let bare = OrderEdit {
        remark: None,
        tags: None,
        buyer: None,
        ..order("A-2")
    };
    let rows = [order("A-1"), bare];

    let inserted = insert::<Order>()
        .values(&rows)
        .affected()
        .execute(&exec)
        .expect("inserts");

    assert_eq!(inserted, 2);
    assert_eq!(orders(&exec), [stored(&rows[0], 1), stored(&rows[1], 2)]);
}

#[test]
fn an_upsert_takes_a_model() {
    let exec = database();
    let first = order("A-1");
    let second = OrderEdit {
        remark: Some("paid".into()),
        ..first.clone()
    };

    for order in [&first, &second] {
        insert::<Order>()
            .values(order)
            .on_conflict(Order::REFERENCE)
            .do_update(Order::NOTE)
            .affected()
            .execute(&exec)
            .expect("upserts");
    }

    assert_eq!(orders(&exec), [stored(&second, 1)]);
}

#[test]
fn an_update_writes_every_column_of_its_row_but_generated_ones() {
    let exec = database();
    let rows = [order("A-1"), order("A-2")];
    let edited = OrderEdit {
        key: Some(2),
        remark: None,
        tags: None,
        buyer: None,
        ..order("A-2b")
    };

    store(&exec, &rows);

    let updated = update::<Order>()
        .values(&edited)
        .affected()
        .execute(&exec)
        .expect("updates");

    assert_eq!(updated, 1);
    assert_eq!(orders(&exec), [stored(&rows[0], 1), stored(&edited, 2)]);
}

#[test]
fn an_update_without_a_key_is_refused() {
    let exec = database();
    let rows = [order("A-1")];

    store(&exec, &rows);

    let refused = update::<Order>()
        .values(&order("A-2"))
        .affected()
        .execute(&exec)
        .expect_err("no key");

    assert!(matches!(
        refused.result_error(),
        Some(ResultError::Key(KeyError::Missing))
    ));
    assert_eq!(orders(&exec), [stored(&rows[0], 1)]);
}

#[test]
fn apply_sets_the_columns_of_the_rows_a_filter_matches() {
    let exec = database_with_entry();
    let edit = EntryEdit {
        stack: "ignored".into(),
        key: "ignored".into(),
        ..entry("new", None)
    };
    let expected = Entry {
        stack: "main".into(),
        key: "a".into(),
        value: "new".into(),
        hits: None,
    };

    let updated = update::<Entry>()
        .apply(&edit)
        .filter(Entry::VALUE.eq("old"))
        .affected()
        .execute(&exec)
        .expect("updates");

    assert_eq!(updated, 1);
    assert_eq!(main_entry(&exec), Some(expected));
}

#[test]
fn a_generic_model_with_a_composite_key_is_inserted_and_updated() {
    let exec = database_with_entry();
    let edit = EntryEdit {
        stack: "main".into(),
        key: Some(String::from("a")),
        value: String::from("new"),
        hits: Some(2),
    };

    let updated = update::<Entry>()
        .values(&edit)
        .affected()
        .execute(&exec)
        .expect("updates");
    let read = select::<EntryEdit<Option<String>, String>>()
        .all()
        .execute(&exec)
        .expect("reads");

    assert_eq!(updated, 1);
    assert_eq!(read, [edit]);
}

#[test]
fn a_key_part_that_is_none_is_refused() {
    let exec = database();
    let edit = EntryEdit {
        stack: "main".into(),
        key: None::<String>,
        value: String::from("new"),
        hits: None,
    };

    let refused = update::<Entry>()
        .values(&edit)
        .affected()
        .execute(&exec)
        .expect_err("no key");

    assert!(matches!(
        refused.result_error(),
        Some(ResultError::Key(KeyError::Missing))
    ));
}

#[test]
fn a_repository_takes_a_model_as_a_shape() {
    let exec = database();
    let new = order("A-1");
    let edited = OrderEdit {
        key: Some(1),
        remark: None,
        ..order("A-1b")
    };
    let repo = OrdersRepo::new(&exec);

    let added = repo.add(&new).expect("inserts");
    let saved = repo.save(&edited).expect("updates");

    assert_eq!((added, saved), (1, 1));
    assert_eq!(orders(&exec), [stored(&edited, 1)]);
}
