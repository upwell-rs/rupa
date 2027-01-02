//! `update` alone on an inserting model that lacks the reference column.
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

/// The column can be `NULL`, so an insert would leave it so.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct Reviewed {
    #[id]
    id: Option<i64>,
    note: String,
    customer_id: i64,
    #[left_join(via = Order::reviewer, update)]
    reviewer: Option<CustomerEdit>,
}

/// The column can't be `NULL`, so an insert needs it.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct Bought {
    #[id]
    id: Option<i64>,
    note: String,
    #[inner_join(via = Order::customer, update)]
    customer: CustomerEdit,
}

/// A required column no join refers with is still asked for.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct NoNote {
    #[id]
    id: Option<i64>,
    customer_id: i64,
    reviewer_id: Option<i64>,
    #[left_join(via = Order::reviewer, update)]
    reviewer: Option<CustomerEdit>,
}

fn main() {}
