//! An order with lists of every kind, and the models that write them.

use rupa::core::model::Part;
use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;

/// An order, whose key the database generates.
#[derive(Entity)]
#[entity(table = "orders", insert)]
pub struct Order {
    #[id(generated)]
    pub id: i64,
    pub note: String,
}

/// A line of an order.
#[derive(Debug, PartialEq, Entity)]
#[entity(table = "lines", insert, delete)]
pub struct Line {
    #[id(generated)]
    pub id: i64,
    #[column(references = Order)]
    pub order_id: i64,
    pub sku: String,
}

/// A mark on a line: the second level under an order.
#[derive(Entity)]
#[entity(table = "marks", insert, delete)]
pub struct Mark {
    #[id(generated)]
    pub id: i64,
    #[column(references = Line)]
    pub line_id: i64,
    pub text: String,
}

/// The invoice of an order, which has at most one.
#[derive(Entity)]
#[entity(table = "invoices", insert, delete)]
pub struct Invoice {
    #[id(generated)]
    pub id: i64,
    #[column(references = Order)]
    pub order_id: i64,
    pub total: i64,
}

/// A row keyed by its order and a position the application supplies.
#[derive(Entity)]
#[entity(table = "items", insert, delete)]
pub struct Item {
    #[id]
    #[column(references = Order)]
    pub order_id: i64,
    #[id]
    pub position: i64,
    pub name: String,
}

/// A mark, whose `line_id` a save takes from its line.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Mark, insert(parent = line_id), update)]
pub struct MarkEdit {
    #[id]
    pub id: Option<i64>,
    pub text: String,
}

/// A line with its marks, saved under its order.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Line, insert(parent = order_id), update)]
pub struct LineEdit {
    #[id]
    pub id: Option<i64>,
    pub sku: String,
    #[loaded(insert, update, delete)]
    pub marks: Vec<MarkEdit>,
}

/// A line that says which it is and nothing else.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Line)]
pub struct LineKey {
    #[id]
    pub id: i64,
}

/// An invoice, saved under its order.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Invoice, insert(parent = order_id), update)]
pub struct InvoiceEdit {
    #[id]
    pub id: Option<i64>,
    pub total: i64,
}

/// An item, whose `order_id` a save takes from the order.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Item, insert, update)]
pub struct ItemEdit {
    #[id]
    pub order_id: i64,
    #[id]
    pub position: i64,
    pub name: String,
}

/// An order with every option on each kind of list.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, insert, update)]
pub struct OrderEdit {
    #[id]
    pub id: Option<i64>,
    pub note: String,
    #[loaded(insert, update, delete)]
    pub lines: Vec<LineEdit>,
    #[loaded(insert, update, delete)]
    pub invoice: Option<InvoiceEdit>,
    #[loaded(insert, update, delete)]
    pub items: Vec<ItemEdit>,
}

/// An order whose save only adds rows to its lists.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct Adding {
    #[id]
    pub id: Option<i64>,
    pub note: String,
    #[loaded(insert)]
    pub lines: Vec<LineEdit>,
    #[loaded(insert)]
    pub items: Vec<ItemEdit>,
}

/// An order whose save only changes the listed lines.
#[derive(Model)]
#[model(entity = Order, update)]
pub struct Editing {
    #[id]
    pub id: i64,
    pub note: String,
    #[loaded(update)]
    pub lines: Vec<LineEdit>,
}

/// An order whose save only deletes the lines not listed, and leaves its
/// invoice alone.
#[derive(Model)]
#[model(entity = Order, update)]
pub struct Pruning {
    #[id]
    pub id: i64,
    pub note: String,
    #[loaded]
    pub invoice: Option<InvoiceEdit>,
    #[loaded(delete)]
    pub lines: Vec<LineKey>,
}

/// An order whose lines are a type of the caller's choice.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct AnyOrder<L: Part<Base = Line>> {
    #[id]
    pub id: Option<i64>,
    pub note: String,
    #[loaded(insert, update, delete)]
    pub lines: Vec<L>,
}

pub fn database() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Order>();
    db.register::<Line>();
    db.register::<Mark>();
    db.register::<Invoice>();
    db.register::<Item>();

    db
}

pub fn line(id: Option<i64>, sku: &str, marks: &[(Option<i64>, &str)]) -> LineEdit {
    let marks = marks
        .iter()
        .map(|&(id, text)| MarkEdit {
            id,
            text: text.into(),
        })
        .collect();

    LineEdit {
        id,
        sku: sku.into(),
        marks,
    }
}

pub fn item(order_id: i64, position: i64, name: &str) -> ItemEdit {
    ItemEdit {
        order_id,
        position,
        name: name.into(),
    }
}

/// An order with two lines, one of them marked, an invoice and an item.
pub fn order() -> OrderEdit {
    OrderEdit {
        id: None,
        note: "first".into(),
        lines: vec![
            line(None, "bolt", &[(None, "urgent")]),
            line(None, "nut", &[]),
        ],
        invoice: Some(InvoiceEdit {
            id: None,
            total: 10,
        }),
        items: vec![item(0, 1, "gift")],
    }
}
