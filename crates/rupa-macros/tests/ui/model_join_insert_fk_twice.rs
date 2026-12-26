//! A joined `insert` whose reference column gets a value another way too.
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

/// The column is a plain field.
#[derive(Model)]
#[model(entity = Order, insert)]
pub struct Held {
    note: String,
    customer_id: i64,
    #[inner_join(via = Order::customer, insert)]
    customer: CustomerEdit,
}

/// The column is one the parent supplies.
#[derive(Model)]
#[model(entity = Order, insert(parent = reviewer_id))]
pub struct Supplied {
    note: String,
    #[inner_join(via = Order::customer, insert)]
    customer: CustomerEdit,
    #[left_join(via = Order::reviewer, insert)]
    reviewer: Option<CustomerEdit>,
}

/// Two inserted rows fill one column.
#[derive(Model)]
#[model(entity = Order, insert)]
pub struct Doubled {
    note: String,
    #[inner_join(via = Order::customer, insert)]
    buyer: CustomerEdit,
    #[inner_join(via = Order::customer, insert)]
    payer: CustomerEdit,
}

fn main() {}
