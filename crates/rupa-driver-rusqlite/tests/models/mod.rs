//! The schema, models and helpers the `model_writes` tests share.

use rupa::Json;
use rupa::prelude::*;
use rupa_driver_rusqlite::SqliteExecutor;

pub const SCHEMA: &str = "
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
pub struct Customer {
    #[id(generated)]
    pub id: i64,
    pub name: String,
}

/// A row with a generated key, a renamed column, nullable ones and one the
/// database fills in.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "orders", get, insert, update_columns)]
pub struct Order {
    #[id(generated)]
    pub id: i64,
    pub reference: String,
    #[column(name = "customer_note")]
    pub note: Option<String>,
    pub tags: Option<Json<Vec<String>>>,
    #[column(references = Customer)]
    pub customer_id: Option<i64>,
    #[column(generated)]
    pub revision: i32,
}

/// An order as it is edited: fields of other names than their columns, the
/// key unset until it is stored, and a joined row that is only read.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, insert, update)]
pub struct OrderEdit {
    #[id]
    #[from(id)]
    pub key: Option<i64>,
    pub reference: String,
    #[from(note)]
    pub remark: Option<String>,
    pub tags: Option<Json<Vec<String>>>,
    #[from(Order::customer_id)]
    pub buyer: Option<i64>,
    pub revision: i32,
    #[left_join]
    pub customer: Option<Customer>,
}

/// A row keyed by two fields the application supplies.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "entries", get, insert, update_columns)]
pub struct Entry {
    #[id]
    pub stack: String,
    #[id]
    pub key: String,
    pub value: String,
    pub hits: Option<i64>,
}

/// An entry whose value is any type its column can be read into and written
/// from, and whose key may be unset for an update.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Entry, insert, update)]
pub struct EntryEdit<K, V> {
    #[id]
    pub stack: String,
    #[id]
    pub key: K,
    pub value: V,
    pub hits: Option<i64>,
}

pub fn database() -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("open");

    exec.connection().execute_batch(SCHEMA).expect("schema");

    exec
}

/// Inserts `orders`.
pub fn store(exec: &SqliteExecutor, orders: &[OrderEdit]) {
    insert::<Order>()
        .values(orders)
        .affected()
        .execute(exec)
        .expect("inserts");
}

pub fn order(reference: &str) -> OrderEdit {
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
pub fn stored(order: &OrderEdit, id: i64) -> OrderEdit {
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

pub fn orders(exec: &SqliteExecutor) -> Vec<OrderEdit> {
    select::<OrderEdit>()
        .order_by(|order| order.key.asc())
        .all()
        .execute(exec)
        .expect("reads")
}

pub fn entry(value: &str, hits: Option<i64>) -> EntryEdit<String, String> {
    EntryEdit {
        stack: "main".into(),
        key: "a".into(),
        value: value.into(),
        hits,
    }
}

pub fn main_entry(exec: &SqliteExecutor) -> Option<Entry> {
    get::<Entry>(&("main", "a")).execute(exec).expect("reads")
}
