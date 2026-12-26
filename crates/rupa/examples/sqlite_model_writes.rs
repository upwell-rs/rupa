//! An order, the customer it joins and its list of lines, inserted, edited and
//! saved as one model, directly and through a repository.
//!
//! Run: `cargo run -p rupa --example sqlite_model_writes --features sqlite`

#[path = "support/sqlite.rs"]
mod sqlite;

use rupa::prelude::*;

/// Who places orders.
#[derive(Entity)]
#[entity(table = "customers", insert)]
struct Customer {
    #[id(generated)]
    id: i64,
    name: String,
}

/// An order of one customer.
#[derive(Entity)]
#[entity(table = "orders", insert)]
struct Order {
    #[id(generated)]
    id: i64,
    note: String,
    #[column(references = Customer)]
    customer_id: i64,
}

/// A line of an order.
#[derive(Entity)]
#[entity(table = "lines", insert, delete)]
struct Line {
    #[id(generated)]
    id: i64,
    #[column(references = Order)]
    order_id: i64,
    sku: String,
    quantity: i32,
}

/// A customer as written with an order. A `None` id is a row not stored yet.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Customer, insert, update)]
struct CustomerEdit {
    #[id]
    id: Option<i64>,
    name: String,
}

/// A line as written under its order, which supplies `order_id`.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Line, insert(parent = order_id), update)]
struct LineEdit {
    #[id]
    id: Option<i64>,
    sku: String,
    quantity: i32,
}

/// An order read and written with its customer and lines.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, insert, update)]
struct OrderEdit {
    #[id]
    id: Option<i64>,
    note: String,
    #[inner_join(insert, update)]
    customer: CustomerEdit,
    #[loaded(insert, update, delete)]
    lines: Vec<LineEdit>,
}

/// Orders placed and saved through a repository.
#[repository]
trait Orders {
    #[query(insert, returning)]
    fn place(&self, order: &OrderEdit) -> Result<OrderEdit, rupa::DatabaseError>;

    #[query(update)]
    fn save(&self, order: &OrderEdit) -> Result<(), rupa::DatabaseError>;
}

fn line(sku: &str, quantity: i32) -> LineEdit {
    LineEdit {
        id: None,
        sku: sku.into(),
        quantity,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pool = sqlite::open(
        "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
         CREATE TABLE orders (id INTEGER PRIMARY KEY, note TEXT NOT NULL, customer_id INTEGER NOT NULL);
         CREATE TABLE lines (id INTEGER PRIMARY KEY, order_id INTEGER NOT NULL, sku TEXT NOT NULL, quantity INTEGER NOT NULL)",
    )?;
    let order = OrderEdit {
        id: None,
        note: "first".into(),
        customer: CustomerEdit {
            id: None,
            name: "Ada".into(),
        },
        lines: vec![line("apple", 1), line("pear", 2)],
    };

    let id = insert::<Order>().value(&order).execute(&pool)?;

    assert_eq!(id, 1);

    let mut stored = insert::<Order>()
        .value(&order)
        .returning_model()
        .execute(&pool)?;

    assert_eq!((stored.id, stored.customer.id), (Some(2), Some(2)));
    assert_eq!(
        stored.lines.iter().map(|line| line.id).collect::<Vec<_>>(),
        [Some(3), Some(4)]
    );

    stored.customer.name = "Ada L".into();
    stored.lines[0].quantity = 5;
    stored.lines.pop();
    stored.lines.push(line("plum", 3));
    update::<Order>().one(&stored).execute(&pool)?;

    let saved = select::<OrderEdit>()
        .filter(|order| order.id.eq(2))
        .one()
        .execute(&pool)?;

    assert_eq!(saved.customer, stored.customer);
    assert_eq!(saved.lines[0], stored.lines[0]);
    assert_eq!(saved.lines[1].sku, "plum");
    assert_eq!(saved.lines.len(), 2, "the pear was deleted");

    let orders = OrdersRepo::new(&pool);
    let mut placed = orders.place(&order)?;

    assert_eq!(placed.id, Some(3));

    placed.note = "second".into();
    orders.save(&placed)?;

    assert_eq!(
        select::<OrderEdit>()
            .filter(|order| order.id.eq(3))
            .one()
            .execute(&pool)?,
        placed
    );

    println!("nested insert, returned model, edit, save and repository methods passed");

    Ok(())
}
