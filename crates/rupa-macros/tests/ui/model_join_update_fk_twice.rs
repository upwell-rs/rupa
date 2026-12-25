//! An update that inserts a joined row whose reference column gets a value
//! another way too, or never changes.
use rupa::prelude::*;

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "customers", insert, update, delete)]
pub struct Customer { #[id(generated)] id: i64, name: String }

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "orders", insert, update, delete)]
pub struct Order {
    #[id(generated)]
    id: i64,
    #[column(references = Customer)]
    customer_id: i64,
    #[column(references = Customer)]
    reviewer_id: Option<i64>,
    note: String,
}

#[derive(Model)]
#[model(entity = Customer, insert, update)]
pub struct CustomerEdit { #[id] id: Option<i64>, name: String }

/// A note, keyed by the order it is about.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "remarks", insert, update)]
pub struct Remark {
    #[id]
    #[column(references = Order)]
    order_id: i64,
    text: String,
}

#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct OrderEdit { #[id] id: Option<i64>, note: String, customer_id: i64 }

/// The column is a plain field.
#[derive(Model)]
#[model(entity = Order, update)]
pub struct Held {
    #[id]
    id: i64,
    customer_id: i64,
    #[inner_join(via = Order::customer, insert)]
    customer: CustomerEdit,
}

/// The column is the key.
#[derive(Model)]
#[model(entity = Remark, update)]
pub struct Keyed {
    #[id]
    order_id: i64,
    text: String,
    #[inner_join(insert)]
    order: OrderEdit,
}

/// Two inserted rows fill one column.
#[derive(Model)]
#[model(entity = Order, update)]
pub struct Doubled {
    #[id]
    id: i64,
    #[inner_join(via = Order::customer, insert)]
    buyer: CustomerEdit,
    #[inner_join(via = Order::customer, insert)]
    payer: CustomerEdit,
}

/// A model that is inserted and updated says it once.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct Both {
    #[id]
    id: Option<i64>,
    note: String,
    customer_id: i64,
    #[inner_join(via = Order::customer, insert)]
    customer: CustomerEdit,
}

fn main() {}
