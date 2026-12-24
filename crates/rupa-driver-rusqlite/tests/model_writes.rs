//! Models with `insert` and `update` writing their own table on SQLite in
//! memory, through every builder and repository method that takes a write
//! shape.

use rupa::core::{KeyError, ResultError};
use rupa::prelude::*;
use rupa::{DatabaseError, ExecError, Json, WriteError};
use rupa_driver_rusqlite::SqliteExecutor;

const SCHEMA: &str = "
    CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
    CREATE TABLE orders (
        id INTEGER PRIMARY KEY,
        reference TEXT NOT NULL UNIQUE,
        customer_note TEXT,
        tags TEXT,
        customer_id INTEGER REFERENCES customers (id),
        revision INTEGER NOT NULL DEFAULT 7
    );
    CREATE TABLE entries (
        stack TEXT NOT NULL,
        key TEXT NOT NULL,
        value TEXT NOT NULL,
        hits INTEGER,
        PRIMARY KEY (stack, key)
    );
    INSERT INTO customers VALUES (1, 'Ada');
";

/// The customer an order may refer to.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "customers")]
struct Customer {
    #[id(generated)]
    id: i64,
    name: String,
}

/// A row with a generated key, a renamed column, nullable ones and one the
/// database fills in.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "orders", get, insert, update_columns)]
struct Order {
    #[id(generated)]
    id: i64,
    reference: String,
    #[column(name = "customer_note")]
    note: Option<String>,
    tags: Option<Json<Vec<String>>>,
    #[column(references = Customer)]
    customer_id: Option<i64>,
    #[column(generated)]
    revision: i32,
}

/// An order as it is edited: fields of other names than their columns, the
/// key unset until it is stored, and a joined row that is only read.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, insert, update)]
struct OrderEdit {
    #[id]
    #[from(id)]
    key: Option<i64>,
    reference: String,
    #[from(note)]
    remark: Option<String>,
    tags: Option<Json<Vec<String>>>,
    #[from(Order::customer_id)]
    buyer: Option<i64>,
    revision: i32,
    #[left_join]
    customer: Option<Customer>,
}

/// A row keyed by two fields the application supplies.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "entries", get, insert, update_columns)]
struct Entry {
    #[id]
    stack: String,
    #[id]
    key: String,
    value: String,
    hits: Option<i64>,
}

/// An entry whose value is any type its column can be read into and written
/// from, and whose key may be unset for an update.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Entry, insert, update)]
struct EntryEdit<K, V> {
    #[id]
    stack: String,
    #[id]
    key: K,
    value: V,
    hits: Option<i64>,
}

/// Orders written through a model as the shape.
#[repository]
trait Orders {
    #[query(insert, entity = Order)]
    fn add(&self, order: &OrderEdit) -> Result<u64, DatabaseError>;

    #[query(update)]
    fn save(&self, order: &OrderEdit) -> Result<u64, DatabaseError>;
}

fn database() -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("open");

    exec.connection().execute_batch(SCHEMA).expect("schema");

    exec
}

/// A database that holds the entry `main`, `a`.
fn database_with_entry() -> SqliteExecutor {
    let exec = database();

    insert::<Entry>()
        .value(&entry("old", Some(1)))
        .affected()
        .execute(&exec)
        .expect("inserts");

    exec
}

/// Inserts `orders`.
fn store(exec: &SqliteExecutor, orders: &[OrderEdit]) {
    insert::<Order>()
        .values(orders)
        .affected()
        .execute(exec)
        .expect("inserts");
}

fn order(reference: &str) -> OrderEdit {
    OrderEdit {
        key: None,
        reference: reference.into(),
        remark: Some("call first".into()),
        tags: Some(Json(vec!["new".into()])),
        buyer: Some(1),
        revision: 99,
        customer: None,
    }
}

/// `order` as it reads back once stored under `id`.
fn stored(order: &OrderEdit, id: i64) -> OrderEdit {
    let ada = Customer {
        id: 1,
        name: "Ada".into(),
    };

    OrderEdit {
        key: Some(id),
        revision: 7,
        customer: order.buyer.map(|_| ada),
        ..order.clone()
    }
}

fn orders(exec: &SqliteExecutor) -> Vec<OrderEdit> {
    select::<OrderEdit>()
        .order_by(|order| order.key.asc())
        .all()
        .execute(exec)
        .expect("reads")
}

fn entry(value: &str, hits: Option<i64>) -> EntryEdit<String, String> {
    EntryEdit {
        stack: "main".into(),
        key: "a".into(),
        value: value.into(),
        hits,
    }
}

fn main_entry(exec: &SqliteExecutor) -> Option<Entry> {
    get::<Entry>(&("main", "a")).execute(exec).expect("reads")
}

#[test]
fn an_insert_leaves_generated_columns_to_the_database() {
    let exec = database();
    let new = order("A-1");

    let row = insert::<Order>()
        .value(&new)
        .returning_one()
        .execute(&exec)
        .expect("inserts");

    assert_eq!((row.id, row.revision), (1, 7));
    assert_eq!(orders(&exec), [stored(&new, 1)]);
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
            .value(order)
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
        .one(&edited)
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
        .one(&order("A-2"))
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
        .one(&edit)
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
        .one(&edit)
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
    store(&exec, &[order("A-1")]);
    let edited = OrderEdit {
        key: Some(1),
        remark: None,
        ..order("A-1b")
    };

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
